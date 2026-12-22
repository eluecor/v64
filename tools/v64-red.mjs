#!/usr/bin/env node
// Puente de red para v64 en el navegador: una pagina web no puede abrir conexiones TCP o UDP, asi
// que envia sus tramas de red a este programa, que hace de NAT (ver host/red.mjs). No necesita
// permisos de administrador.
//
//   node tools/v64-red.mjs [--port 8086] [--host-access] [--forward 8080:80] [--origin https://mi-web]
//
// En v64.html: tarjeta de red "Virtio-net" (Linux) y puente "ws://127.0.0.1:8086".
//
// Solo escucha en 127.0.0.1 y solo acepta paginas servidas desde este equipo (o las de --origin): si
// no, cualquier web abierta en el navegador podria usar tu red a traves de el.
import http from "node:http";
import crypto from "node:crypto";
import { Nat } from "./host/red.mjs";

const opts = { port: 8086, host: false, ports: [], origins: [] };
for(let i = 2; i < process.argv.length; i++)
{
    const a = process.argv[i], v = process.argv[i + 1];
    if(a === "--host-access") opts.host = true;
    else if(a === "--port" && v > 0) { opts.port = +v; i++; }
    else if(a === "--origin" && v) { opts.origins.push(v); i++; }
    else if(a === "--forward" && /^\d+:\d+$/.test(v || "")) { opts.ports.push(v.split(":").map(Number)); i++; }
    else { console.error("Uso: node tools/v64-red.mjs [--port 8086] [--host-access] [--forward PUERTO:PUERTO_INVITADO] [--origin URL]"); process.exit(1); }
}
const allowed = o => /^https?:\/\/(localhost|127\.0\.0\.1)(:\d+)?$/.test(o || "") || opts.origins.includes(o);

/** WebSocket minimo (RFC 6455): mensajes binarios sin comprimir */
function websocket(socket, head, on_message)
{
    let buf = head, parts = [];
    const send = (op, data) => {
        const n = data.length, h = Buffer.alloc(n < 126 ? 2 : n < 65536 ? 4 : 10);
        h[0] = 0x80 | op;
        if(n < 126) h[1] = n; else if(n < 65536) { h[1] = 126; h.writeUInt16BE(n, 2); } else { h[1] = 127; h.writeBigUInt64BE(BigInt(n), 2); }
        socket.write(Buffer.concat([h, data]));
    };
    const parse = () => {
        for(;;)
        {
            if(buf.length < 2) return;
            let n = buf[1] & 127, o = 2;
            if(n === 126) { if(buf.length < 4) return; n = buf.readUInt16BE(2); o = 4; }
            else if(n === 127) { if(buf.length < 10) return; n = Number(buf.readBigUInt64BE(2)); o = 10; }
            if(!(buf[1] & 128) || n > 1 << 20) { socket.destroy(); return; }
            if(buf.length < o + 4 + n) return;
            const mask = buf.subarray(o, o + 4), data = Buffer.from(buf.subarray(o + 4, o + 4 + n)), op = buf[0] & 15, fin = buf[0] & 128;
            for(let i = 0; i < n; i++) data[i] ^= mask[i & 3];
            buf = buf.subarray(o + 4 + n);
            if(op === 8) { send(8, data); socket.end(); return; }
            if(op === 9) { send(10, data); continue; }
            if(op === 10) continue;
            parts.push(data);
            if(fin) { const m = parts.length === 1 ? parts[0] : Buffer.concat(parts); parts = []; on_message(m); }
        }
    };
    socket.on("data", d => { buf = buf.length ? Buffer.concat([buf, d]) : d; parse(); });
    socket.on("error", () => socket.destroy());
    setImmediate(parse);
    return data => { if(!socket.destroyed) send(2, Buffer.from(data)); };
}

let current;
const server = http.createServer((req, res) => res.writeHead(426, { "Content-Type": "text/plain; charset=utf-8" }).end("Puente de red de v64: conéctalo desde v64.html."));
server.on("upgrade", (req, socket, head) => {
    if(!allowed(req.headers.origin))
    {
        console.error(`Rechazada una conexion desde ${req.headers.origin || "origen desconocido"}`);
        socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
        return;
    }
    const accept = crypto.createHash("sha1").update(req.headers["sec-websocket-key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest("base64");
    socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
    socket.setNoDelay && socket.setNoDelay(true);
    if(current) current(); // los puertos abiertos son de una sola maquina: la ultima
    const nat = new Nat(f => send(f), { host: opts.host, ports: opts.ports });
    const send = websocket(socket, head, m => nat.receive(new Uint8Array(m.buffer, m.byteOffset, m.length)));
    const stop = () => { if(current === stop) current = undefined; nat.destroy(); socket.destroy(); };
    current = stop;
    socket.on("close", stop);
    console.log("Maquina conectada");
});
server.on("error", e => { console.error(e.message); process.exit(1); });
server.listen(opts.port, "127.0.0.1", () => console.log(`Puente de red en ws://127.0.0.1:${opts.port}`));
