// Pruebas de extremo a extremo de v64 sobre Bun o Node: arranca Linux de verdad y comprueba
// resultados. Antes: bash tests/v64/smoke/preparar.sh y make build/v86_64.wasm.
//
//   node tests/v64/smoke/prueba.mjs [filtro]        bun tests/v64/smoke/prueba.mjs
import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import url from "node:url";
import { FileDisk, LayerDisk } from "../../../tools/host/discos.mjs";

const ROOT = path.join(path.dirname(url.fileURLToPath(import.meta.url)), "../../..");
const TMP = fs.mkdtempSync(path.join(os.tmpdir(), "v64-prueba-"));
const md5 = b => crypto.createHash("md5").update(b).digest("hex");
const ok = (c, m) => { if(!c) throw new Error(m); };

class Machine
{
    static all = [];
    constructor(...extra)
    {
        this.out = ""; this.n = 0;
        // "disco" como primer argumento: sin nucleo, arranca de lo que diga el resto
        const linux = extra[0] === "disco" ? (extra.shift(), []) : ["--kernel", path.join(ROOT, "build/smoke/vmlinuz"),
            "--initrd", path.join(ROOT, "build/smoke/initrd.gz"), "--cmdline", "console=ttyS0 nokaslr tsc=reliable quiet"];
        this.p = spawn(process.env.V64_EXE || process.execPath, [...(process.env.V64_EXE ? [] : [path.join(ROOT, "tools/v64-node.mjs")]), "--mem", "512", ...linux, ...extra], { stdio: ["pipe", "pipe", "pipe"] });
        Machine.all.push(this);
        this.p.stdout.on("data", d => { this.out += d; });
        this.p.stderr.on("data", d => { this.err = (this.err || "") + d; });
        this.done = new Promise(r => this.p.on("exit", c => { this.code = c; r(c); }));
    }
    async wait(text, secs = 90, from = 0)
    {
        const t0 = Date.now();
        while(!this.out.includes(text, from))
        {
            if(this.code !== undefined || Date.now() - t0 > secs * 1e3)
            {
                this.p.kill("SIGKILL");
                throw new Error(`no llega "${text.trim()}" (salida ${this.code})\n${this.out.slice(-1200)}\n${this.err || ""}`);
            }
            await new Promise(r => setTimeout(r, 50));
        }
    }
    async boot() { await this.wait("~ # "); return this; }
    /** Ejecuta una orden y devuelve lo que escribe */
    async run(cmd, secs)
    {
        const k = ++this.n, from = this.out.length;
        this.p.stdin.write(`stty -echo; echo I$((${k}+0))N; ${cmd}; echo F$((${k}+0))N; stty echo\n`);
        await this.wait(`F${k}N\r\n`, secs, from);
        const o = this.out.slice(from).replace(/\r/g, "");
        return o.slice(o.indexOf(`I${k}N\n`) + `I${k}N\n`.length, o.indexOf(`F${k}N\n`)).trim();
    }
    async off() { this.p.stdin.write("poweroff -f\n"); const t = setTimeout(() => this.p.kill("SIGKILL"), 20000); await this.done; clearTimeout(t); ok(this.code === 0, "no se apago por ACPI"); }
}

process.on("SIGTERM", () => { for(const m of Machine.all) m.p.kill("SIGKILL"); process.exit(1); });

/** Escribe 20 MB al azar en el disco, vacia la cache y los relee */
async function disk_check(m, modules, dev)
{
    const r = await m.run(`(${modules}) 2>/dev/null; for i in 1 2 3 4 5 6 7 8 9 10; do [ -b ${dev} ] || sleep 1; done; [ -b ${dev} ] || echo SIN-DISCO; ` +
        `dd if=/dev/urandom of=/tmp/r bs=1M count=20 2>/dev/null; dd if=/tmp/r of=${dev} bs=1M conv=notrunc 2>/dev/null; sync; ` +
        `echo 3 > /proc/sys/vm/drop_caches; dd if=${dev} bs=1M count=20 2>/dev/null | cmp - /tmp/r && echo IGUAL; rm /tmp/r`, 120);
    ok(r === "IGUAL", `${dev}: ${r}`);
}

/** Volumen FAT16 vacio, sin particiones, en un disco de 128 MB */
function format_fat16(file)
{
    const sectors = 262144, fat = 256, b = Buffer.alloc((1 + 2 * fat + 32) * 512);
    b.set([0xEB, 0x3C, 0x90]); b.write("V64     ", 3, "latin1");
    b.writeUInt16LE(512, 11); b[13] = 4; b.writeUInt16LE(1, 14); b[16] = 2; b.writeUInt16LE(512, 17); b[21] = 0xF8;
    b.writeUInt16LE(fat, 22); b.writeUInt16LE(63, 24); b.writeUInt16LE(255, 26); b.writeUInt32LE(sectors, 32);
    b[36] = 0x80; b[38] = 0x29; b.write("V64        FAT16   ", 43, "latin1"); b.set([0x55, 0xAA], 510);
    for(const at of [512, 512 * (1 + fat)]) b.set([0xF8, 0xFF, 0xFF, 0xFF], at);
    const f = fs.openSync(file, "r+"); fs.writeSync(f, b, 0, b.length, 0); fs.closeSync(f);
}

async function cpu(program, expected)
{
    const m = await new Machine().boot();
    const got = await m.run(program, 600);
    const parse = t => new Map(t.split("\n").map(l => l.trim().split(/\s+/)).filter(a => a.length > 1).map(a => [a[0], a.slice(1).join(" ")]));
    const want = parse(fs.readFileSync(path.join(ROOT, "tests/v64/difftest", expected), "utf8")), have = parse(got);
    const bad = [...want].filter(([k, v]) => have.get(k) !== v).map(([k]) => k);
    ok(!bad.length, `${bad.length} distintos: ${bad.slice(0, 400).map(k => `${k} ${have.get(k)} (esperado ${want.get(k)})`).join("; ")}`);
    await m.off();
}

const tests = {
    async "CPU de 64 bits: 1535 casos frente a una CPU real"() { await cpu("/bin/difftest", "esperado.txt"); },
    async "programas de 32 bits en un nucleo de 64: 424 casos"() { await cpu("/bin/difftest32", "esperado32.txt"); },
    async "varias vCPU y estado guardado a mitad de trabajo"()
    {
        const state = path.join(TMP, "estado.bin"), a = await new Machine("--cpus", "3", "--state", state).boot();
        ok(await a.run("grep -c ^processor /proc/cpuinfo") === "3", "no se ven 3 CPU");
        await a.run("for j in 1 2 3; do (for i in 1 2 3 4 5 6 7 8; do md5sum /bin/busybox; done > /tmp/s$j; echo listo > /tmp/f$j) & done");
        a.p.stdin.write("\x01s"); await a.wait("estado guardado");
        a.p.stdin.write("\x01x"); await a.done;
        const b = new Machine("--cpus", "3", "--state", state);
        const o = await b.run("while [ ! -e /tmp/f1 -o ! -e /tmp/f2 -o ! -e /tmp/f3 ]; do sleep 1; done; cat /tmp/s1 /tmp/s2 /tmp/s3 | sort | uniq -c; md5sum /bin/busybox", 120);
        const sum = o.match(/([0-9a-f]{32})  \/bin\/busybox$/)[1];
        ok(o.split("\n")[0].trim() === `24 ${sum}  /bin/busybox`, "sumas distintas tras reanudar:\n" + o);
        await b.off();
    },
    async "memoria: 2 GB, tambien con UEFI, y mas de lo admitido"()
    {
        for(const extra of [["--mem", "2048"], ["--mem", "4096"], ["--mem", "2048", "--uefi"]])
        {
            const m = await new Machine(...extra).boot();
            const mb = parseInt(await m.run("free -m | awk '/Mem:/ { print $2 }'"), 10);
            ok(mb > 1850 && mb < 2048, `${extra.join(" ")}: ${mb} MB`);
            await m.off();
        }
    },
    async "disco con capa: el base no cambia"()
    {
        const base = path.join(TMP, "base.img"), layer = path.join(TMP, "d.capa"), flat = path.join(TMP, "junto.img");
        const data = crypto.randomBytes(24 << 20); fs.writeFileSync(base, data);
        const m = await new Machine("--disk", base, "--layer", layer).boot();
        ok((await m.run("md5sum < /dev/sda")).startsWith(md5(data)), "lectura distinta");
        await m.run("head -c 3000000 /dev/urandom > /tmp/x; dd if=/tmp/x of=/dev/sda bs=4096 seek=777 2>/dev/null; dd if=/tmp/x of=/dev/sda bs=512 seek=3 count=9 2>/dev/null; sync; echo 3 > /proc/sys/vm/drop_caches");
        const want = (await m.run("md5sum < /dev/sda")).slice(0, 32);
        await m.off();
        ok(md5(fs.readFileSync(base)) === md5(data), "el disco base ha cambiado");
        const l = new LayerDisk(layer); l.flatten(flat);
        ok(md5(fs.readFileSync(flat)) === want, "la imagen junta no coincide con lo que veia el invitado");
        ok(fs.statSync(layer).size < 8 << 20, "la capa guarda demasiado");
        ok(new FileDisk(flat, false).byteLength === data.length, "tamano");
    },
    async "disco SATA (AHCI): escritura, lectura y arranque desde la BIOS"()
    {
        const disk = path.join(TMP, "sata.img");
        const m = await new Machine("--disk", disk, "--size", "64M", "--disk-bus", "ahci").boot();
        await disk_check(m, "for k in libahci ahci; do insmod /mod/$k.ko; done", "/dev/sda");
        await m.off();
        // sector de arranque que escribe "OK!" por el puerto serie
        const code = [0xBA, 0xF8, 0x03, ...[..."OK!"].flatMap(c => [0xB0, c.charCodeAt(0), 0xEE]), 0xF4, 0xEB, 0xFD];
        const sector = Buffer.alloc(512); sector.set(code); sector.set([0x55, 0xAA], 510);
        const f = fs.openSync(disk, "r+"); fs.writeSync(f, sector, 0, 512, 0); fs.closeSync(f);
        const b = new Machine("disco", "--disk", disk, "--disk-bus", "ahci");
        await b.wait("OK!", 60);
        b.p.kill("SIGKILL");
    },
    async "UEFI y disco NVMe: arranca Linux desde el disco"()
    {
        const disk = path.join(TMP, "nvme.img"), vars = path.join(TMP, "vars.fd");
        const nvme = ["--uefi", "--uefi-vars", vars, "--disk", disk, "--size", "128M", "--disk-bus", "nvme"];
        let m = await new Machine(...nvme, "--share", path.join(ROOT, "build/smoke"), "--cpus", "2").boot();
        ok(await m.run("[ -d /sys/firmware/efi ] && nproc") === "2", "no arranco por UEFI con 2 CPU");
        await disk_check(m, "for k in nvme-auth nvme-core nvme netfs 9pnet 9pnet_virtio 9p; do insmod /mod/$k.ko; done", "/dev/nvme0n1");
        await m.off();
        format_fat16(disk);
        m = await new Machine(...nvme, "--share", path.join(ROOT, "build/smoke")).boot();
        const copy = await m.run("(for k in nvme-auth nvme-core nvme netfs 9pnet 9pnet_virtio 9p; do insmod /mod/$k.ko; done) 2>/dev/null; sleep 2; mkdir -p /d /c && mount -t vfat -o iocharset=cp437 /dev/nvme0n1 /d && mount -t 9p -o trans=virtio,version=9p2000.L host9p /c && " +
            "cp /c/vmlinuz /d/linux.efi && cp /c/initrd.gz /d/ && " +
            "echo 'fs0:\\linux.efi initrd=\\initrd.gz console=ttyS0 nokaslr tsc=reliable quiet' > /d/startup.nsh; umount /d && echo LISTO", 120);
        ok(copy === "LISTO", copy);
        await m.off();
        ok(fs.existsSync(vars) && fs.statSync(vars).size === 0x84000, "no se guardan las variables de UEFI");
        const d = new Machine("disco", ...nvme);
        await d.wait("~ # ", 200);
        ok(await d.run("[ -d /sys/firmware/efi ] && echo efi") === "efi", "sin UEFI");
        await d.off();
    },
    async "teclado y raton USB"()
    {
        const keys = path.join(TMP, "teclas.txt");
        const m = await new Machine("--usb", "--keys", keys).boot();
        const r = await m.run("for k in xhci-pci-renesas xhci-pci hid usbhid hid-generic; do insmod /mod/$k.ko; done 2>/dev/null; sleep 5; " +
            "for e in /sys/class/input/event*; do echo ${e##*/} $(cat $e/device/name) $(cat $e/device/id/bustype); done");
        const usb = r.split("\n").filter(l => l.endsWith(" 0003")).map(l => l.split(" ")[0]);
        ok(usb.length === 2, "dispositivos USB: " + r);
        const events = m.run(`for e in ${usb.join(" ")}; do timeout 12 cat /dev/input/$e > /tmp/$e & done; sleep 13; wc -c ${usb.map(e => "/tmp/" + e).join(" ")}`, 60);
        await new Promise(r => setTimeout(r, 5000));
        fs.appendFileSync(keys, "texto abc\nraton 20 -5\nclic\n");
        const sizes = (await events).split("\n").slice(0, 2).map(l => parseInt(l, 10));
        ok(sizes.length === 2 && sizes.every(n => n >= 24 * 3), "eventos recibidos: " + sizes);
        await m.off();
    },
    async "E1000: segmentacion, sumas, VLAN y EEPROM"()
    {
        const { E1000 } = await import(new URL("../../../src/e1000.js", import.meta.url));
        const mem = new Uint8Array(1 << 20), mv = new DataView(mem.buffer), sent = [], port = {};
        const cpu = { read_blob: (a, n) => mem.subarray(a, a + n), write_blob: (b, a) => mem.set(b, a),
            io: { mmap_register() {}, register_read() {}, register_write() {} },
            devices: { pci: { register_device() {}, raise_irq() { port.irq = true; }, lower_irq() { port.irq = false; } } } };
        const nic = new E1000(cpu, { register() {}, send: (n, d) => { if(n === "net0-send") sent.push(d); } });
        const sum = (b, extra = 0) => { let t = extra; for(let i = 0; i < b.length; i++) t += i & 1 ? b[i] : b[i] << 8; while(t > 65535) t = (t & 65535) + (t >> 16); return t; };

        // EEPROM: por registro y bit a bit, y suma total
        const word = i => { nic.write32(0x14, i << 8 | 1); return nic.read32(0x14) >>> 16; };
        const bits = i =>
        {
            const clock = di => { nic.write32(0x10, 0x42 | di << 2); nic.write32(0x10, 0x43 | di << 2); return nic.read32(0x10) >> 3 & 1; };
            nic.write32(0x10, 0x40); nic.write32(0x10, 0x42);
            for(let k = 8, v = 6 << 6 | i; k >= 0; k--) clock(v >> k & 1);
            let v = 0; for(let k = 0; k < 16; k++) v = v << 1 | clock(0);
            nic.write32(0x10, 0);
            return v;
        };
        let total = 0;
        for(let i = 0; i < 64; i++) { total += word(i); ok(word(i) === bits(i), "EEPROM, palabra " + i); }
        ok((total & 0xFFFF) === 0xBABA, "suma de la EEPROM");

        // envio: descriptores en 0x1000, datos en 0x10000
        nic.write32(0x3800, 0x1000); nic.write32(0x3808, 0x800); nic.write32(0x400, 2); nic.write32(0xD0, 0x81);
        let tail = 0;
        const desc = (lo, hi, cmd, up) => [lo, hi, cmd, up].forEach((v, i) => mv.setUint32(0x1000 + tail % 128 * 16 + i * 4, v >>> 0, true));
        const push = (...d) => { desc(...d); tail++; };
        const go = () => { sent.length = 0; nic.write32(0x3818, tail % 128); };
        for(const v6 of [false, true])
        {
            const ip = 14, l4 = ip + (v6 ? 40 : 20), header = l4 + 20, size = 4000, mss = 1400;
            const f = new Uint8Array(header + size), v = new DataView(f.buffer);
            for(let i = header; i < f.length; i++) f[i] = i * 7;
            v.setUint16(12, v6 ? 0x86DD : 0x0800);
            if(v6) { f[ip] = 0x60; f[ip + 6] = 6; for(let i = 8; i < 40; i++) f[ip + i] = i * 5; }
            else { f[ip] = 0x45; f[ip + 8] = 64; f[ip + 9] = 6; v.setUint16(ip + 4, 65535); v.setUint32(ip + 12, 0x0A00020F); v.setUint32(ip + 16, 0x0A000202); }
            const addresses = f.slice(ip + (v6 ? 8 : 12), l4);
            v.setUint32(l4 + 4, 0xFFFFFF00); f[l4 + 12] = 0x50; f[l4 + 13] = 0x19;
            v.setUint16(l4 + 16, sum(addresses, 6)); // pseudocabecera sin longitud
            mem.set(f, 0x10000);
            push(ip | ip + 10 << 8 | l4 - 1 << 16, l4 | l4 + 16 << 8, size | 0x25000000 | (v6 ? 0 : 0x02000000), header << 8 | mss << 16);
            push(0x10000, 0, header | 0x26100000, 0x300);                    // cabecera y datos, en dos descriptores
            push(0x10000 + header, 0, size | 0x2F100000, 0x300);
            go();
            ok(sent.length === 3, `segmentos: ${sent.length}`);
            let at = 0;
            sent.forEach((g, n) =>
            {
                const w = new DataView(g.buffer), len = g.length - l4;
                ok(sum(g.subarray(l4), sum(addresses, 6 + len)) === 0xFFFF, `suma TCP del segmento ${n}, IPv${v6 ? 6 : 4}`);
                if(v6) ok(w.getUint16(ip + 4) === len, "longitud IPv6");
                else ok(sum(g.subarray(ip, l4)) === 0xFFFF && w.getUint16(ip + 2) === len + 20 && w.getUint16(ip + 4) === (65535 + n & 65535), "cabecera IPv4");
                ok(w.getUint32(l4 + 4) === (0xFFFFFF00 + at) >>> 0 && g[l4 + 13] === (n === 2 ? 0x19 : 0x10), "secuencia o indicadores");
                ok(md5(g.subarray(header)) === md5(f.subarray(header + at, header + at + mss)), "datos");
                at += g.length - header;
            });
            ok(at === size && port.irq && mem[0x1000 + (tail - 1) * 16 + 12] & 1, "descriptor sin terminar");
            nic.read32(0xC0);
            ok(!port.irq, "ICR no se borra al leerlo");
        }
        // VLAN: se pone al enviar y se quita al recibir; la trama ocupa dos bufers
        nic.write32(0, 0x40140240);
        push(0x10000, 0, 1000 | 0x4B000000, 0x01230000);
        go();
        ok(sent.length === 1 && sent[0].length === 1004 && Buffer.from(sent[0].subarray(12, 16)).toString("hex") === "81000123", "etiqueta VLAN");
        nic.write32(0x2800, 0x2000); nic.write32(0x2808, 0x80); nic.write32(0x100, 0x0403800A); // bufers de 256 bytes, sin CRC
        for(let i = 0; i < 8; i++) mv.setUint32(0x2000 + i * 16, 0x20000 + i * 2048, true);
        nic.receive(sent[0]);                                           // sin descriptores: espera en la tarjeta
        ok(!mem[0x200C], "recibe sin descriptores");
        nic.write32(0x2818, 7);
        const got = [], tags = [];
        for(let i = 0; i < 4; i++) { ok(mem[0x200C + i * 16] & 1, "descriptor " + i); got.push(mem.slice(0x20000 + i * 2048, 0x20000 + i * 2048 + mv.getUint16(0x2008 + i * 16, true))); tags.push(mv.getUint16(0x200E + i * 16, true)); }
        ok(Buffer.concat(got).equals(Buffer.from(mem.subarray(0x10000, 0x10000 + 1000))) && tags[3] === 0x123 && (mem[0x203C] & 0xA) === 0xA, "trama recibida");
        // filtro: ni otra direccion ni un grupo desconocido
        nic.write32(0x100, 0x04008002);
        const rdh = nic.read32(0x2810), to = m => { const b = new Uint8Array(100); b.set(m); nic.receive(b); };
        to([2, 0, 0, 0, 0, 9]); to([1, 0, 0x5E, 0, 0, 1]);
        ok(nic.read32(0x2810) === rdh, "acepta tramas ajenas");
        to(nic.mac); to([255, 255, 255, 255, 255, 255]);
        ok(nic.read32(0x2810) === rdh + 2, "no recibe las suyas");
    },
    async "red: descarga, subida, puerto abierto y accesos denegados"()
    {
        const file = crypto.randomBytes(6e6);
        const srv = http.createServer((q, r) => {
            if(q.method === "POST") { const h = crypto.createHash("md5"); q.on("data", d => h.update(d)); q.on("end", () => r.end(h.digest("hex"))); }
            else r.end(file);
        });
        await new Promise(r => srv.listen(0, "127.0.0.1", r));
        const port = srv.address().port, net = "ip link set eth0 up; udhcpc -i eth0 -n -q -s /tmp/u >/dev/null 2>&1; ip -4 addr show eth0 | grep -o 'inet [0-9.]*'";
        const dhcp = "printf '#!/bin/sh\\n[ \"$1\" = bound ] && ip addr add $ip/24 dev $interface && ip route add default via $router\\nexit 0\\n' > /tmp/u; chmod +x /tmp/u; ";
        const fwd = 20000 + Math.floor(Math.random() * 20000);
        for(const nic of ["virtio", "ne2k", "e1000"])
        {
            const m = await new Machine("--net", nic, "--host-access", "--forward", `${fwd}:7777`).boot();
            await m.run("for k in 8390 ne2k-pci e1000; do insmod /mod/$k.ko; done 2>/dev/null");
            ok((await m.run(dhcp + net)).includes("10.0.2.15"), nic + ": sin DHCP");
            ok((await m.run("ping -c 1 10.0.2.2")).includes("1 packets received"), nic + ": ping");
            ok((await m.run(`wget -q -O - http://10.0.2.2:${port}/ | md5sum`, 120)).startsWith(md5(file)), nic + ": descarga distinta");
            const up = await m.run(`head -c 700000 /dev/urandom | base64 > /tmp/s; md5sum < /tmp/s; wget -q -O - --post-file=/tmp/s http://10.0.2.2:${port}/`, 60);
            ok(up.split("\n")[0].slice(0, 32) === up.split("\n")[1], nic + ": subida distinta\n" + up);
            await m.run("mkdir /w; echo hola > /w/index.html; httpd -p 7777 -h /w; sleep 1");
            for(let k = 0; k < 20; k++)
            {
                ok(await (await fetch(`http://127.0.0.1:${fwd}/`, { headers: { connection: "close" } })).text() === "hola\n", nic + ": puerto abierto");
            }
            await m.off();
        }
        const m = await new Machine().boot();
        await m.run(dhcp + net);
        ok(await m.run(`(wget -T 5 -q -O - http://10.0.2.2:${port}/; wget -T 5 -q -O - http://127.0.0.1:${port}/) 2>/dev/null | wc -c`) === "0", "el invitado llega a este equipo sin --host-access");
        await m.off();
        srv.close();
    },
    async "carpeta compartida y carpeta como CD"()
    {
        const dir = path.join(TMP, "comun"), secret = path.join(TMP, "secreto.txt"), big = crypto.randomBytes(3e6);
        fs.mkdirSync(path.join(dir, "sub dir/otro"), { recursive: true });
        fs.writeFileSync(path.join(dir, "sub dir/año ñ.txt"), "hola"); fs.writeFileSync(path.join(dir, "g.bin"), big); fs.writeFileSync(secret, "NO SE DEBE VER");
        if(process.platform !== "win32") { fs.symlinkSync(secret, path.join(dir, "escape")); fs.symlinkSync(TMP, path.join(dir, "escapedir")); }
        const m = await new Machine("--share", dir, "--cd", dir).boot();
        const mount = "for k in netfs 9pnet 9pnet_virtio 9p isofs; do insmod /mod/$k.ko; done 2>/dev/null; mkdir -p /c /i; mount -t 9p -o trans=virtio,version=9p2000.L host9p /c && mount -t iso9660 -o ro /dev/sr0 /i; ";
        const sums = await m.run(mount + "md5sum < /c/g.bin; md5sum < /i/g.bin; ls /i; cat '/c/sub dir/'*.txt");
        ok(sums.split(md5(big)).length === 3 && sums.includes("hola") && sums.includes("sub dir"), "contenido distinto:\n" + sums);
        const w = await m.run("cd /c; cp g.bin 'sub dir/copia.bin'; echo b >> 'sub dir/copia.bin'; mkdir n; mv 'sub dir/copia.bin' n/; ls n; rm g.bin; cd /; sync");
        ok(w === "copia.bin", w);
        ok(md5(fs.readFileSync(path.join(dir, "n/copia.bin"))) === md5(Buffer.concat([big, Buffer.from("b\n")])) && !fs.existsSync(path.join(dir, "g.bin")), "los cambios no llegan a este equipo");
        // Salir de la carpeta por un enlace o por ".."
        const esc = await m.run("cat /c/escape /c/escapedir/secreto.txt /c/../secreto.txt 2>/dev/null; echo x > /c/escapedir/nuevo 2>/dev/null; true");
        ok(!esc.includes("NO SE") && !fs.existsSync(path.join(TMP, "nuevo")), "el invitado sale de la carpeta compartida");
        await m.off();
        const r = await new Machine("--share", dir, "--share-ro").boot();
        await r.run(mount + "echo mal > /c/nuevo; rm -rf /c/n");
        ok(!fs.existsSync(path.join(dir, "nuevo")) && fs.existsSync(path.join(dir, "n/copia.bin")), "--share-ro permite escribir");
        await r.off();
    },
};

let failed = 0;
for(const [name, fn] of Object.entries(tests))
{
    if(process.argv[2] && !name.includes(process.argv[2])) continue;
    const t0 = Date.now();
    try { await fn(); console.log(`ok     ${name} (${((Date.now() - t0) / 1e3).toFixed(0)} s)`); }
    catch(e) { failed++; for(const m of Machine.all) m.p.kill("SIGKILL"); console.log(`FALLO  ${name}: ${e.message}`); }
}
fs.rmSync(TMP, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
