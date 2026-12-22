// Red para el sistema invitado sin permisos de administrador: NAT en espacio de usuario.
//
// El invitado ve una red 10.0.2.0/24 con DHCP: el, 10.0.2.15; la puerta de enlace, 10.0.2.2; y el
// DNS, 10.0.2.3. Cada conexion TCP o UDP suya se convierte en un socket normal de este equipo, asi
// que llega a donde llegue el usuario (VPN, cortafuegos y permisos incluidos). Desde fuera no se
// puede entrar en el invitado salvo por los puertos que se abran con `ports`.
//
// La direccion 10.0.2.2 da acceso a los servicios de este equipo (127.0.0.1) solo con `host: true`.
import net from "node:net";
import dgram from "node:dgram";
import dns from "node:dns";

const GUEST = [10, 0, 2, 15], GATEWAY = [10, 0, 2, 2], DNS = [10, 0, 2, 3];
const MAC = [0x52, 0x54, 0, 0x64, 0x64, 1], BROADCAST = [255, 255, 255, 255, 255, 255];
const MSS = 1460, QUEUE_MAX = 1 << 20;
const FIN = 1, SYN = 2, RST = 4, PSH = 8, ACK = 16;
const ip_str = b => b[0] + "." + b[1] + "." + b[2] + "." + b[3];
const lt = (a, b) => (a - b | 0) < 0; // comparacion de numeros de secuencia (modulo 2^32)

function checksum(b, from, to, sum = 0)
{
    let i = from;
    for(; i + 1 < to; i += 2) sum += b[i] << 8 | b[i + 1];
    if(i < to) sum += b[i] << 8;
    while(sum >>> 16) sum = (sum & 0xFFFF) + (sum >>> 16);
    return ~sum & 0xFFFF;
}

/** Una conexion TCP entre el invitado y un socket de este equipo */
class Tcp
{
    constructor(nat, key, remote, rport, gport)
    {
        Object.assign(this, { nat, key, remote, rport, gport });
        this.queue = [];        // datos para el invitado aun sin confirmar
        this.queued = 0;
        this.una = this.nxt = this.max = Math.random() * 0x100000000 >>> 0; // max: lo mas alto enviado
        this.rcv = 0;           // siguiente byte que se espera del invitado
        this.gwin = 0;          // ventana del invitado
        this.cwnd = 4 * MSS;    // limite en vuelo: crece con cada confirmacion, baja si hay perdidas
        this.state = "syn";
        this.fin_queued = this.fin_sent = this.guest_fin = false;
        this.retries = 0;
        this.window_closed = false;
    }
    window() { return Math.max(0, Math.min(65535, QUEUE_MAX - (this.sock ? this.sock.writableLength : 0))); }
    send(flags, seq, data, syn_options)
    {
        const w = this.window();
        this.window_closed = w < MSS;
        this.nat.send_tcp(this.remote, this.rport, this.gport, seq, flags & ACK ? this.rcv : 0, flags, w, data, syn_options);
    }
    attach(sock)
    {
        this.sock = sock;
        sock.on("data", d => {
            this.queue.push(d); this.queued += d.length;
            if(this.queued > QUEUE_MAX) sock.pause();
            this.pump();
        });
        sock.on("end", () => { this.fin_queued = true; this.pump(); });
        sock.on("drain", () => { if(this.window_closed) this.send(ACK, this.nxt); });
        sock.on("error", () => this.reset());
        sock.on("close", () => { if(!this.fin_queued) this.reset(); });
    }
    /** Copia `n` bytes de la cola a partir del desplazamiento `at` */
    slice(at, n)
    {
        const out = new Uint8Array(n);
        let o = 0;
        for(const d of this.queue)
        {
            if(at >= d.length) { at -= d.length; continue; }
            const part = d.subarray(at, Math.min(d.length, at + n - o));
            out.set(part, o); o += part.length; at = 0;
            if(o === n) break;
        }
        return out;
    }
    pump()
    {
        if(this.state !== "open" || !this.acked) return;
        for(;;)
        {
            const sent = this.nxt - this.una >>> 0, room = Math.min(this.gwin, this.cwnd) - sent;
            const n = Math.min(MSS, this.queued - sent, room);
            if(n <= 0 || this.fin_sent) break;
            this.send(ACK | PSH, this.nxt, this.slice(sent, n));
            this.advance(n);
        }
        if(this.fin_queued && !this.fin_sent && (this.nxt - this.una >>> 0) === this.queued)
        {
            this.send(FIN | ACK, this.nxt);
            this.advance(1);
            this.fin_sent = true;
        }
        // sin nada en vuelo pero con la ventana del invitado cerrada, el temporizador la sondea
        if((this.nxt !== this.una || this.queued) && !this.timer) this.arm();
    }
    advance(n)
    {
        this.nxt = this.nxt + n >>> 0;
        if(lt(this.max, this.nxt)) this.max = this.nxt;
    }
    arm()
    {
        clearTimeout(this.timer);
        this.timer = setTimeout(() => { this.timer = undefined; this.timeout(); }, Math.min(300 << this.retries, 10000));
        this.timer.unref?.();
    }
    timeout()
    {
        if(++this.retries > 12) { this.reset(); return; }
        if(this.state === "syn-sent") { this.send(SYN, this.una, undefined, true); this.arm(); return; }
        if(this.state !== "open") return;
        if(!this.acked) { this.send(SYN | ACK, this.una - 1 >>> 0, undefined, true); this.arm(); return; }
        if(!this.gwin && this.queued) { this.send(ACK, this.una - 1 >>> 0); this.arm(); return; } // sondeo de ventana
        this.rewind(2 * MSS);
        if(!this.timer) this.arm();
    }
    /** Perdida: reenviar desde lo ultimo confirmado. El invitado guarda lo que llego suelto, asi
     *  que su confirmacion salta de golpe hasta el siguiente hueco. */
    rewind(cwnd)
    {
        this.cwnd = cwnd;
        this.nxt = this.una;
        this.fin_sent = false;
        this.pump();
    }
    reset()
    {
        if(this.state === "closed") return;
        this.send(RST | ACK, this.nxt);
        this.close();
    }
    close(flush)
    {
        this.state = "closed";
        clearTimeout(this.timer);
        this.nat.tcp.delete(this.key);
        const sock = this.sock;
        if(!sock) return;
        if(!flush) { sock.destroy(); return; }
        // Lo que el invitado ya envio tiene que llegar aunque despues corte: cerrar solo nuestro
        // lado y soltar el socket cuando el otro extremo cierre el suyo
        sock.removeAllListeners("data");
        sock.on("data", () => {});
        sock.resume();
        sock.end();
        if(sock.readableEnded) sock.once("finish", () => sock.destroy());
        else sock.once("end", () => sock.destroy());
        setTimeout(() => sock.destroy(), 5000).unref?.();
    }
    /** Segmento del invitado */
    receive(flags, seq, ack, win, data)
    {
        if(flags & RST) { this.close(this.state === "open"); return; }
        this.gwin = win;
        if(this.state === "syn-sent")
        {
            if((flags & (SYN | ACK)) !== (SYN | ACK)) return;
            this.rcv = seq + 1 >>> 0;
            this.una = this.nxt = this.max = ack;
            this.state = "open"; this.acked = true; this.retries = 0;
            clearTimeout(this.timer); this.timer = undefined;
            this.send(ACK, this.nxt);
            this.sock.resume();
            this.pump();
            return;
        }
        if(flags & SYN)
        {
            if(this.state === "open") this.send(SYN | ACK, this.una - 1 >>> 0, undefined, true); // se perdio el SYN+ACK
            return;
        }
        if(this.state !== "open") return;
        if(!this.acked && flags & ACK) { this.acked = true; clearTimeout(this.timer); this.timer = undefined; }
        if(flags & ACK && lt(this.una, ack) && !lt(this.max, ack))
        {
            let n = ack - this.una >>> 0;
            this.una = ack; this.dup = 0; this.retries = 0;
            if(lt(this.nxt, ack)) this.nxt = ack;
            this.cwnd = Math.min(this.cwnd + n, 65535);
            if(n > this.queued) { n = this.queued; this.fin_sent = this.fin_acked = true; } // confirma el FIN
            this.queued -= n;
            while(n > 0)
            {
                const d = this.queue[0];
                if(d.length <= n) { n -= d.length; this.queue.shift(); } else { this.queue[0] = d.subarray(n); n = 0; }
            }
            clearTimeout(this.timer); this.timer = undefined;
            if(this.queued < QUEUE_MAX >> 2 && this.sock.isPaused()) this.sock.resume();
        }
        else if(flags & ACK && ack === this.una && this.nxt !== this.una && !data.length && !(flags & FIN))
        {
            this.dup = (this.dup || 0) + 1;
            if(this.dup === 3) this.rewind(Math.max(2 * MSS, this.cwnd >> 1));
        }
        let answer = false;
        if(data.length || flags & FIN)
        {
            answer = true;
            const old = this.rcv - seq >>> 0; // bytes repetidos al principio del segmento
            if(seq === this.rcv || lt(seq, this.rcv) && old <= data.length)
            {
                const fresh = data.subarray(seq === this.rcv ? 0 : old);
                if(fresh.length && !this.guest_fin)
                {
                    this.rcv = this.rcv + fresh.length >>> 0;
                    this.sock.write(Buffer.from(fresh)); // copia: el marco se reutiliza
                }
                if(flags & FIN && !this.guest_fin && this.rcv === (seq + data.length >>> 0))
                {
                    this.rcv = this.rcv + 1 >>> 0;
                    this.guest_fin = true;
                    this.sock.end();
                }
            }
        }
        if(answer) this.send(ACK, this.nxt);
        this.pump();
        if(this.guest_fin && this.fin_acked) this.close(true);
    }
}

export class Nat
{
    /**
     * @param {function(Uint8Array)} output recibe cada trama Ethernet para el invitado
     * @param {{host: boolean, ports: Array<[number, number]>, log: function(string)}} options
     */
    constructor(output, options = {})
    {
        this.output = output;
        this.host = !!options.host;
        this.log = options.log || (() => {});
        this.tcp = new Map();
        this.udp = new Map();
        this.guest_mac = undefined;
        this.next_port = 49152;
        this.servers = (options.ports || []).map(([outer, inner]) => {
            const s = net.createServer({ pauseOnConnect: true, allowHalfOpen: true }, sock => this.incoming(sock, inner));
            s.on("error", e => console.error(`No se puede abrir el puerto ${outer}: ${e.message}`));
            s.listen(outer, "127.0.0.1");
            return s;
        });
    }
    destroy()
    {
        for(const s of this.servers) s.close();
        for(const c of [...this.tcp.values()]) c.close();
        for(const u of this.udp.values()) u.sock.close();
        this.udp.clear();
    }

    // --- salida hacia el invitado
    eth(type, size)
    {
        const f = new Uint8Array(Math.max(60, 14 + size));
        f.set(this.guest_mac || BROADCAST); f.set(MAC, 6);
        f[12] = type >> 8; f[13] = type;
        return f;
    }
    send_ip(proto, src, dst, payload, broadcast)
    {
        this.ip_id = (this.ip_id || 0) + 1 & 0xFFFF;
        const max = 1480;
        for(let at = 0; at === 0 || at < payload.length; at += max) // fragmenta los UDP grandes
        {
            const part = payload.subarray(at, at + max), f = this.eth(0x0800, 20 + part.length);
            if(broadcast) f.set(BROADCAST);
            const v = new DataView(f.buffer), len = 20 + part.length;
            f[14] = 0x45;
            v.setUint16(16, len); v.setUint16(18, this.ip_id);
            v.setUint16(20, at >> 3 | (at + max < payload.length ? 0x2000 : 0));
            f[22] = 64; f[23] = proto;
            f.set(src, 26); f.set(dst, 30);
            v.setUint16(24, checksum(f, 14, 34));
            f.set(part, 34);
            this.output(f);
        }
    }
    l4_sum(src, dst, proto, b)
    {
        return checksum(b, 0, b.length, (src[0] << 8 | src[1]) + (src[2] << 8 | src[3]) + (dst[0] << 8 | dst[1]) + (dst[2] << 8 | dst[3]) + proto + b.length);
    }
    send_udp(src, sport, dport, data, dst = GUEST, broadcast = false)
    {
        const b = new Uint8Array(8 + data.length), v = new DataView(b.buffer);
        v.setUint16(0, sport); v.setUint16(2, dport); v.setUint16(4, b.length);
        b.set(data, 8);
        v.setUint16(6, this.l4_sum(src, dst, 17, b) || 0xFFFF);
        this.send_ip(17, src, dst, b, broadcast);
    }
    send_tcp(src, sport, dport, seq, ack, flags, win, data, syn_options)
    {
        const h = syn_options ? 24 : 20, b = new Uint8Array(h + (data ? data.length : 0)), v = new DataView(b.buffer);
        v.setUint16(0, sport); v.setUint16(2, dport); v.setUint32(4, seq); v.setUint32(8, ack);
        b[12] = h << 2; b[13] = flags; v.setUint16(14, win);
        if(syn_options) { b[20] = 2; b[21] = 4; v.setUint16(22, MSS); }
        if(data) b.set(data, h);
        v.setUint16(16, this.l4_sum(src, GUEST, 6, b));
        this.send_ip(6, src, GUEST, b);
    }

    // --- entrada desde el invitado
    /** @param {Uint8Array} f trama Ethernet */
    receive(f)
    {
        if(f.length < 34) return;
        const v = new DataView(f.buffer, f.byteOffset, f.byteLength), type = v.getUint16(12);
        this.guest_mac = f.slice(6, 12);
        if(type === 0x0806) this.arp(f, v);
        if(type !== 0x0800 || f[14] >> 4 !== 4) return;
        const ihl = (f[14] & 15) * 4, len = v.getUint16(16);
        if(ihl < 20 || len < ihl || 14 + len > f.length || v.getUint16(20) & 0x3FFF) return; // sin fragmentos
        const dst = f.slice(30, 34), p = f.subarray(14 + ihl, 14 + len);
        if(f[23] === 6 && p.length >= 20) this.on_tcp(dst, p);
        else if(f[23] === 17 && p.length >= 8) this.on_udp(dst, p);
        else if(f[23] === 1 && p[0] === 8 && [ip_str(GATEWAY), ip_str(DNS)].includes(ip_str(dst)))
        {
            const r = p.slice(); r[0] = 0; r[2] = r[3] = 0;
            const c = checksum(r, 0, r.length); r[2] = c >> 8; r[3] = c;
            this.send_ip(1, dst, GUEST, r);
        }
    }
    arp(f, v)
    {
        if(v.getUint16(20) !== 1 || f[38] !== 10 || f[39] !== 0 || f[40] !== 2 || ![2, 3].includes(f[41])) return;
        const r = this.eth(0x0806, 28), w = new DataView(r.buffer);
        w.setUint16(14, 1); w.setUint16(16, 0x0800); r[18] = 6; r[19] = 4; w.setUint16(20, 2);
        r.set(MAC, 22); r.set(f.subarray(38, 42), 28); r.set(f.subarray(22, 32), 32);
        this.output(r);
    }
    /** Direccion real de un destino del invitado, o undefined si no se permite */
    target(dst)
    {
        if(ip_str(dst) === ip_str(GATEWAY)) return this.host ? "127.0.0.1" : undefined;
        if(dst[0] === 127 || dst[0] === 0 || dst[0] >= 224 || dst[0] === 10 && dst[1] === 0 && dst[2] === 2) return undefined;
        return ip_str(dst);
    }
    on_tcp(dst, p)
    {
        const v = new DataView(p.buffer, p.byteOffset, p.byteLength);
        const gport = v.getUint16(0), rport = v.getUint16(2), seq = v.getUint32(4), ack = v.getUint32(8), flags = p[13];
        const key = `${gport}:${ip_str(dst)}:${rport}`, data = p.subarray((p[12] >> 4) * 4);
        let c = this.tcp.get(key);
        if(c) { c.receive(flags, seq, ack, v.getUint16(14), data); return; }
        const refuse = () => { if(!(flags & RST)) this.send_tcp(dst, rport, gport, flags & ACK ? ack : 0, seq + data.length + (flags & (SYN | FIN) ? 1 : 0) >>> 0, RST | ACK, 0); };
        const dns_server = ip_str(dst) === ip_str(DNS) && rport === 53 ? resolver() : undefined;
        const to = dns_server ? dns_server.host : this.target(dst);
        if((flags & (SYN | ACK)) !== SYN || !to) { refuse(); return; }
        c = new Tcp(this, key, dst, rport, gport);
        c.rcv = seq + 1 >>> 0; c.gwin = v.getUint16(14);
        this.tcp.set(key, c);
        const sock = net.connect({ host: to, port: dns_server ? dns_server.port : rport, allowHalfOpen: true, noDelay: true });
        c.attach(sock);
        sock.on("connect", () => {
            if(c.state !== "syn") return;
            c.state = "open";
            c.send(SYN | ACK, c.nxt, undefined, true);
            c.una = c.nxt = c.max = c.nxt + 1 >>> 0;
            c.arm();
        });
    }
    incoming(sock, gport)
    {
        if(!this.guest_mac) { sock.destroy(); return; }
        const rport = this.next_port = this.next_port >= 65535 ? 49152 : this.next_port + 1;
        const c = new Tcp(this, `${gport}:${ip_str(GATEWAY)}:${rport}`, GATEWAY, rport, gport);
        this.tcp.set(c.key, c);
        c.attach(sock); sock.pause();
        c.state = "syn-sent";
        c.send(SYN, c.una, undefined, true);
        c.arm();
    }
    on_udp(dst, p)
    {
        const v = new DataView(p.buffer, p.byteOffset, p.byteLength), gport = v.getUint16(0), rport = v.getUint16(2);
        const data = p.slice(8, v.getUint16(4)), to_dns = ip_str(dst) === ip_str(DNS) && rport === 53;
        if(rport === 67) { this.dhcp(data); return; }
        if(to_dns) { this.dns(gport, data); return; }
        const to = this.target(dst);
        if(!to) return;
        let u = this.udp.get(gport);
        if(!u)
        {
            const sock = dgram.createSocket("udp4");
            u = { sock, peers: new Map() };
            this.udp.set(gport, u);
            sock.on("message", (m, from) => { const src = u.peers.get(from.address); if(src) this.send_udp(src, from.port, gport, m); });
            sock.on("error", () => this.drop_udp(gport));
        }
        u.peers.set(to, dst);
        clearTimeout(u.timer);
        u.timer = setTimeout(() => this.drop_udp(gport), 60000);
        u.timer.unref?.();
        u.sock.send(data, rport, to, () => {});
    }
    drop_udp(gport) { const u = this.udp.get(gport); if(u) { this.udp.delete(gport); try { u.sock.close(); } catch(e) {} } }

    /** Reenvia la consulta al DNS del equipo; si no contesta, usa su resolucion de nombres (hosts, VPN...) */
    dns(gport, query)
    {
        let done = false;
        const answer = m => { if(!done) { done = true; clearTimeout(timer); this.send_udp(DNS, 53, gport, m); } if(sock) { sock.close(); sock = undefined; } };
        const system = () => dns_lookup(query).then(m => m && answer(m));
        const server = resolver();
        let sock, timer;
        if(!server) { system(); return; }
        sock = dgram.createSocket(net.isIPv6(server.host) ? "udp6" : "udp4");
        sock.on("message", answer);
        sock.on("error", system);
        sock.send(query, server.port, server.host, e => e && system());
        timer = setTimeout(() => { system(); setTimeout(() => { if(sock) { sock.close(); sock = undefined; } }, 5000).unref?.(); }, 1500);
    }
    dhcp(q)
    {
        if(q.length < 244 || q[0] !== 1) return;
        let kind = 0;
        for(let i = 240; i < q.length && q[i] !== 255; i += q[i] ? 2 + q[i + 1] : 1) if(q[i] === 53) kind = q[i + 2];
        const reply = kind === 1 ? 2 : kind === 3 ? 5 : 0;
        if(!reply) return;
        const r = new Uint8Array(300);
        r.set([2, 1, 6, 0]); r.set(q.subarray(4, 8), 4);
        r.set(GUEST, 16); r.set(GATEWAY, 20); r.set(q.subarray(28, 44), 28);
        r.set([99, 130, 83, 99, 53, 1, reply, 54, 4, ...GATEWAY, 51, 4, 0, 1, 81, 128, 1, 4, 255, 255, 255, 0, 3, 4, ...GATEWAY, 6, 4, ...DNS, 255], 236);
        this.send_udp(GATEWAY, 67, 68, r, [255, 255, 255, 255], true);
    }
}

function resolver()
{
    const s = dns.getServers()[0];
    if(!s) return undefined;
    const m = s.match(/^\[(.*)\]:(\d+)$/) || s.match(/^([^:]+):(\d+)$/);
    return m ? { host: m[1], port: +m[2] } : { host: s, port: 53 };
}

/** Respuesta DNS (solo A; vacia para lo demas) con la resolucion del sistema */
async function dns_lookup(q)
{
    if(q.length < 17) return undefined;
    const labels = [];
    let i = 12;
    while(q[i]) { labels.push(Buffer.from(q.subarray(i + 1, i + 1 + q[i])).toString("latin1")); i += 1 + q[i]; if(i >= q.length) return undefined; }
    const end = i + 5, type = q[i + 1] << 8 | q[i + 2];
    let addrs = [], code = 0;
    try { addrs = (await dns.promises.lookup(labels.join("."), { all: true, family: 4 })).map(a => a.address); }
    catch(e) { code = e.code === "ENOTFOUND" ? 3 : 2; }
    if(type !== 1) addrs = [];
    const r = new Uint8Array(end + 16 * addrs.length);
    r.set(q.subarray(0, end));
    r[2] = 0x81; r[3] = 0x80 | code; r[6] = 0; r[7] = addrs.length; r[8] = r[9] = r[10] = r[11] = 0;
    addrs.forEach((a, k) => r.set([0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, ...a.split(".").map(Number)], end + 16 * k));
    return r;
}
