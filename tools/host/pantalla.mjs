// Pantalla, teclado y raton de v64-node.mjs en una pestana del navegador. La maquina se ejecuta en
// su propio proceso; la pestana solo dibuja lo que cambia y envia las pulsaciones, asi que se puede
// cerrar, dejar en segundo plano o abrir de nuevo sin afectar a la maquina.
//
// Solo escucha en 127.0.0.1 y exige la clave aleatoria de la direccion que se muestra al arrancar.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import zlib from "node:zlib";

const VIEWER_FILES = new Set(["src/browser/screen.js", "src/browser/keyboard.js", "src/browser/mouse.js", "src/browser/webgl_screen.js",
    "src/bus.js", "src/lib.js", "src/log.js", "src/const.js"]);

// vga.js solo crea su imagen si existe ImageData
globalThis.ImageData ||= class { constructor(data, width, height) { this.data = data; this.width = width; this.height = height; this.offset = data.byteOffset; } };

/** Sustituye al ScreenAdapter: retransmite cada llamada y recuerda lo necesario para quien se conecte despues */
export class RemoteScreen
{
    constructor()
    {
        this.FLAG_BLINKING = 1;
        this.FLAG_FONT_PAGE_B = 2;
        this.clients = new Set();
        this.last = new Map();      // ultima llamada de cada tipo
        this.cells = new Map();
        this.cols = 80;
        this.rows = 25;
    }
    call(name, ...args)
    {
        this.last.set(name, args);
        this.broadcast(0, Buffer.from(JSON.stringify([name, args])));
    }
    broadcast(type, body)
    {
        for(const c of this.clients) c.send(type, body);
    }
    set_mode(graphical) { this.call("set_mode", graphical); }
    clear_text_state() { this.cells.clear(); this.call("clear_text_state"); }
    set_size_text(cols, rows) { if(cols !== this.cols || rows !== this.rows) this.cells.clear(); this.cols = cols; this.rows = rows; this.call("set_size_text", cols, rows); }
    set_size_graphical(...a) { this.call("set_size_graphical", ...a); }
    set_font_page(a, b) { this.call("set_font_page", a, b); }
    clear_screen() { this.call("clear_screen"); }
    set_scale() {}
    update_cursor_scanline(...a) { this.call("update_cursor_scanline", ...a); }
    update_cursor(row, col) { this.call("update_cursor", row, col); }
    put_char(row, col, ...rest)
    {
        this.cells.set(row * 1000 + col, [row, col, ...rest]);
        if(!this.clients.size) return;
        (this.pending_cells ||= []).push([row, col, ...rest]);
    }
    flush_cells()
    {
        if(this.pending_cells) { this.broadcast(0, Buffer.from(JSON.stringify(["put_chars", [this.pending_cells]]))); this.pending_cells = undefined; }
    }
    set_font_bitmap(height, w9, dbl, copy, bitmap, changed)
    {
        // vga.js pasa una vista de la memoria del emulador: guardar una copia
        this.font = [height, w9, dbl, copy, Buffer.from(bitmap).toString("base64"), true];
        if(changed || !this.font_sent) this.broadcast(0, Buffer.from(JSON.stringify(["set_font_bitmap", this.font])));
        this.font_sent = true;
    }
    update_buffer(layers)
    {
        if(!this.clients.size && !this.sink) return;
        for(const l of layers)
        {
            const img = l.image_data, w = l.buffer_width, h = l.buffer_height;
            if(!img || w <= 0 || h <= 0) continue;
            if(this.sink) this.sink(l);
            if(!this.clients.size) continue;
            const mem = new Uint8Array(this.memory().buffer, img.offset, img.width * img.height * 4);
            const body = Buffer.allocUnsafe(16 + w * h * 4);
            [l.screen_x, l.screen_y, w, h].forEach((x, i) => body.writeUInt32LE(x, i * 4));
            for(let y = 0; y < h; y++)
            {
                const from = ((l.buffer_y + y) * img.width + l.buffer_x) * 4;
                body.set(mem.subarray(from, from + w * 4), 16 + y * w * 4);
            }
            this.broadcast(1, body);
        }
    }
    /** Pone al dia a un cliente recien conectado */
    replay(client)
    {
        const send = (n, a) => client.send(0, Buffer.from(JSON.stringify([n, a])));
        for(const n of ["set_size_text", "set_size_graphical", "set_mode"]) if(this.last.has(n)) send(n, this.last.get(n));
        if(this.font) send("set_font_bitmap", this.font);
        for(const n of ["set_font_page", "update_cursor_scanline", "update_cursor"]) if(this.last.has(n)) send(n, this.last.get(n));
        send("put_chars", [[...this.cells.values()]]);
    }
    get_text_screen()
    {
        const out = [];
        for(let r = 0; r < this.rows; r++)
        {
            let s = "";
            for(let c = 0; c < this.cols; c++) { const x = this.cells.get(r * 1000 + c); s += x && x[2] >= 32 && x[2] < 127 ? String.fromCharCode(x[2]) : " "; }
            out.push(s);
        }
        return out;
    }
    get_text_row(y) { return this.get_text_screen()[y]; }
    make_screenshot() {}
    pause() {}
    continue() {}
    destroy() {}
}

/** PNG (RGB, sin filtros) a partir de RGBA */
function png(width, height, rgba)
{
    const raw = Buffer.alloc((width * 3 + 1) * height);
    for(let y = 0, o = 0, i = 0; y < height; y++)
    {
        o++;
        for(let x = 0; x < width; x++, i += 4) { raw[o++] = rgba[i]; raw[o++] = rgba[i + 1]; raw[o++] = rgba[i + 2]; }
    }
    const chunk = (type, data) => {
        const b = Buffer.alloc(12 + data.length);
        b.writeUInt32BE(data.length, 0); b.write(type, 4, "latin1"); data.copy(b, 8);
        b.writeUInt32BE(crc32(b.subarray(4, 8 + data.length)), 8 + data.length);
        return b;
    };
    const head = Buffer.alloc(13);
    head.writeUInt32BE(width, 0); head.writeUInt32BE(height, 4); head[8] = 8; head[9] = 2;
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(raw, { level: 3 })), chunk("IEND", Buffer.alloc(0))]);
}
const CRC = new Int32Array(256).map((_, n) => { for(let k = 0; k < 8; k++) n = n & 1 ? n >>> 1 ^ 0xEDB88320 : n >>> 1; return n; });
function crc32(b) { let c = -1; for(const x of b) c = CRC[(c ^ x) & 255] ^ c >>> 8; return (c ^ -1) >>> 0; }

/**
 * Guarda lo que hay en pantalla: `file`.png en modo grafico o `file`.txt en modo texto (y borra el
 * otro). Escribe aparte y renombra, para que nadie lea un fichero a medias.
 */
export function capture(emulator, screen, file)
{
    screen.memory ||= () => emulator.v86.cpu.wasm_memory;
    const vga = emulator.v86.cpu.devices.vga, graphical = !!(screen.last.get("set_mode") || [])[0];
    const base = file.replace(/\.(png|txt)$/i, "");
    const save = (ext, other, data) => { fs.writeFileSync(base + ".tmp", data); fs.renameSync(base + ".tmp", base + ext); fs.rmSync(base + other, { force: true }); };
    if(!graphical) { save(".txt", ".png", screen.get_text_screen().map(l => l.trimEnd()).join("\n") + "\n"); return; }
    const [w, h] = screen.last.get("set_size_graphical") || [];
    if(!w || !h) return;
    const out = new Uint8Array(w * h * 4);
    screen.sink = l => {
        const img = l.image_data, mem = new Uint8Array(screen.memory().buffer, img.offset, img.width * img.height * 4);
        const cols = Math.min(l.buffer_width, w - l.screen_x), rows = Math.min(l.buffer_height, h - l.screen_y);
        for(let y = 0; y < rows; y++)
        {
            const from = ((l.buffer_y + y) * img.width + l.buffer_x) * 4;
            if(cols > 0) out.set(mem.subarray(from, from + cols * 4), ((l.screen_y + y) * w + l.screen_x) * 4);
        }
    };
    try { vga.complete_redraw(); if(vga.svga_enabled) emulator.v86.cpu.svga_mark_dirty(); vga.screen_fill_buffer(); }
    finally { screen.sink = undefined; }
    save(".png", ".txt", png(w, h, out));
}

const INPUT = new Set(["keyboard-code", "mouse-click", "mouse-delta", "mouse-absolute", "mouse-wheel"]);
const is_input = m => Array.isArray(m) && INPUT.has(m[0]) &&
    (typeof m[1] === "number" || Array.isArray(m[1]) && m[1].length <= 4 && m[1].every(x => ["number", "boolean"].includes(typeof x)));

/** @return {Promise<string>} direccion que hay que abrir */
export function serve_screen(emulator, screen, port, root)
{
    const key = crypto.randomBytes(16).toString("hex");
    const vga = () => emulator.v86.cpu.devices.vga;
    screen.memory = () => emulator.v86.cpu.wasm_memory;
    let absolute = false, mouse = false;
    emulator.add_listener("vmware-absolute-mouse", on => { absolute = !!on; screen.broadcast(0, Buffer.from(JSON.stringify(["bus", ["vmware-absolute-mouse", absolute]]))); });
    emulator.add_listener("mouse-enable", on => { mouse = !!on; screen.broadcast(0, Buffer.from(JSON.stringify(["bus", ["mouse-enable", mouse]]))); });

    let ticking;
    const tick = () => {
        ticking = undefined;
        if(!screen.clients.size) return;
        // si un cliente no da abasto, esperar: lo que cambie mientras tanto sigue marcado como sucio
        if(vga() && ![...screen.clients].some(c => c.res.writableLength > 1 << 23)) { vga().screen_fill_buffer(); screen.flush_cells(); }
        ticking = setTimeout(tick, 33);
    };

    const server = http.createServer((req, res) => {
        const u = new URL(req.url, "http://127.0.0.1"), file = u.pathname.slice(1);
        // El Host fijo impide que otra web llegue aqui con un nombre que apunte a 127.0.0.1
        if(!/^(127\.0\.0\.1|localhost):\d+$/.test(req.headers.host || "")) { res.writeHead(403).end(); return; }
        if(VIEWER_FILES.has(file) && req.method === "GET")
        {
            res.writeHead(200, { "Content-Type": "text/javascript", "Cache-Control": "no-store" }).end(fs.readFileSync(path.join(root, file)));
            return;
        }
        if(u.searchParams.get("clave") !== key) { res.writeHead(403, { "Content-Type": "text/plain; charset=utf-8" }).end("Abre la dirección completa que muestra v64 al arrancar."); return; }
        if(u.pathname === "/" && req.method === "GET")
        {
            res.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store", "Referrer-Policy": "no-referrer" })
                .end(fs.readFileSync(path.join(root, "tools/host/visor.html")));
        }
        else if(u.pathname === "/pantalla" && req.method === "GET")
        {
            res.writeHead(200, { "Content-Type": "application/octet-stream", "Cache-Control": "no-store", "X-Accel-Buffering": "no" });
            const client = { res, send(type, body) {
                const h = Buffer.allocUnsafe(5);
                h.writeUInt32LE(body.length, 0); h[4] = type;
                res.write(h); res.write(body);
            } };
            screen.replay(client);
            client.send(0, Buffer.from(JSON.stringify(["bus", ["mouse-enable", mouse]])));
            client.send(0, Buffer.from(JSON.stringify(["bus", ["vmware-absolute-mouse", absolute]])));
            screen.clients.add(client);
            if(vga()) { vga().complete_redraw(); if(vga().svga_enabled) emulator.v86.cpu.svga_mark_dirty(); }
            if(!ticking) tick();
            res.on("close", () => screen.clients.delete(client));
        }
        else if(u.pathname === "/entrada" && req.method === "POST")
        {
            let body = "";
            req.on("data", d => { body += d; if(body.length > 1e6) req.destroy(); });
            req.on("end", () => {
                try { for(const m of JSON.parse(body)) if(is_input(m)) emulator.bus.send(m[0], m[1]); }
                catch(e) { res.writeHead(400).end(); return; }
                res.writeHead(204).end();
            });
        }
        else res.writeHead(404).end();
    });
    return new Promise((ok, bad) => {
        server.on("error", bad);
        server.listen(port, "127.0.0.1", () => ok(`http://127.0.0.1:${server.address().port}/?clave=${key}`));
    });
}
