// Discos persistentes de v64 en el sistema de archivos privado del navegador (OPFS).
//
// - El contenido vive en un fichero de OPFS ("v64-discos/<nombre>"), no en memoria: un disco de
//   decenas de GB (p. ej. para instalar Windows 7) no ocupa RAM y los cambios se conservan entre
//   sesiones.
// - Las lecturas y escrituras van a un Worker con FileSystemSyncAccessHandle (la unica API de
//   OPFS rapida para acceso aleatorio). El Worker atiende los mensajes en orden, asi que una
//   lectura posterior a una escritura siempre ve el dato nuevo.
// - El fichero crece segun se escribe; lo que no se ha escrito se lee como ceros.
//
// Interfaz de buffer de v86 (como AsyncFileBuffer): byteLength, load(), get(), set(),
// get_buffer(), get_state(), set_state(); mas flush() y close().

"use strict";

const DIR_NAME = "v64-discos";

const WORKER_SOURCE = `
"use strict";
let handle = null;
let writes = 0;
async function open_handle(name) {
    const root = await navigator.storage.getDirectory();
    const dir = await root.getDirectoryHandle("${DIR_NAME}", { create: true });
    const fh = await dir.getFileHandle(name, { create: true });
    return fh.createSyncAccessHandle();
}
let queue = Promise.resolve();
onmessage = (e) => {
    // Encadenar: "open" es asincrono y los mensajes siguientes deben esperar a que acabe
    queue = queue.then(() => handle_message(e.data)).catch(err => {
        postMessage({ op: "error", id: e.data.id, message: String(err && err.message || err) });
    });
};
async function handle_message(m) {
    if (m.op === "open") {
        handle = await open_handle(m.name);
        postMessage({ op: "open", id: m.id, size: handle.getSize() });
    }
    else if (m.op === "read") {
        const buf = new Uint8Array(m.len);
        const size = handle.getSize();
        if (m.offset < size) {
            handle.read(buf.subarray(0, Math.min(m.len, size - m.offset)), { at: m.offset });
        }
        postMessage({ op: "read", id: m.id, buf: buf.buffer }, [buf.buffer]);
    }
    else if (m.op === "write") {
        handle.write(new Uint8Array(m.buf), { at: m.offset });
        if (++writes % 512 === 0) handle.flush();
    }
    else if (m.op === "flush") {
        handle.flush();
        postMessage({ op: "flush", id: m.id });
    }
    else if (m.op === "close") {
        if (handle) { handle.flush(); handle.close(); handle = null; }
        postMessage({ op: "close", id: m.id });
    }
}
`;

let worker_url = null;

function new_worker()
{
    if(!worker_url)
    {
        worker_url = URL.createObjectURL(new Blob([WORKER_SOURCE], { type: "text/javascript" }));
    }
    return new Worker(worker_url);
}

/**
 * Disco persistente en OPFS con la interfaz de buffer de v86.
 * @constructor
 * @param {string} name nombre del fichero en OPFS
 * @param {number} size tamano del disco en bytes (multiplo de 512)
 */
export function OPFSBuffer(name, size)
{
    this.name = name;
    this.byteLength = size;
    this.onload = undefined;
    this.onprogress = undefined;
    this.worker = null;
    this.next_id = 1;
    this.pending = new Map();
}

OPFSBuffer.prototype.request = function(msg, transfer)
{
    const id = this.next_id++;
    msg.id = id;
    return new Promise((resolve, reject) => {
        this.pending.set(id, { resolve, reject });
        this.worker.postMessage(msg, transfer || []);
    });
};

OPFSBuffer.prototype.load = function()
{
    this.worker = new_worker();
    this.worker.onmessage = (e) => {
        const m = e.data;
        const p = this.pending.get(m.id);
        if(!p) return;
        this.pending.delete(m.id);
        if(m.op === "error") p.reject(new Error(m.message));
        else p.resolve(m);
    };
    this.request({ op: "open", name: this.name }).then(() => {
        // Guardar al cerrar la pestana (flush + close del fichero)
        if(typeof window !== "undefined")
        {
            window.addEventListener("pagehide", () => this.close());
        }
        this.onload && this.onload(Object.create(null));
    }, (err) => {
        console.error("v64: no se pudo abrir el disco persistente " + this.name + ": " + err.message);
        throw err;
    });
};

/**
 * @param {number} offset
 * @param {number} len
 * @param {function(!Uint8Array)} fn
 */
OPFSBuffer.prototype.get = function(offset, len, fn)
{
    this.request({ op: "read", offset, len }).then(m => fn(new Uint8Array(m.buf)));
};

/**
 * @param {number} start
 * @param {!Uint8Array} data
 * @param {function()} fn
 */
OPFSBuffer.prototype.set = function(start, data, fn)
{
    // Copia: el emulador puede reutilizar el buffer del sector en cuanto vuelve fn()
    const copy = data.slice();
    if(this.small_cache)
    {
        for(const [off, c] of this.small_cache)
        {
            const lo = Math.max(off, start), hi = Math.min(off + c.length, start + data.length);
            if(lo < hi) c.set(data.subarray(lo - start, hi - start), lo - off);
        }
    }
    this.worker.postMessage({ op: "write", offset: start, buf: copy.buffer }, [copy.buffer]);
    fn();
};

// starter.js lee el MBR con get_and_cache y ide.js lo recoge con get_from_cache para calcular la
// geometria: se guarda solo lo leido por get_and_cache (y se mantiene al dia en set)
OPFSBuffer.prototype.get_and_cache = function(offset, len, fn)
{
    this.get(offset, len, (data) => {
        if(!this.small_cache) this.small_cache = new Map();
        this.small_cache.set(offset, data.slice());
        fn(data);
    });
};

OPFSBuffer.prototype.get_from_cache = function(offset, len)
{
    const c = this.small_cache && this.small_cache.get(offset);
    return c && c.length >= len ? c.subarray(0, len) : undefined;
};

OPFSBuffer.prototype.get_buffer = function(fn)
{
    // Demasiado grande para cargarlo entero
    fn();
};

// El disco persiste por si mismo: no se guarda en los estados del emulador.
OPFSBuffer.prototype.get_state = function() { return []; };
OPFSBuffer.prototype.set_state = function(state) {};

OPFSBuffer.prototype.flush = function()
{
    return this.worker ? this.request({ op: "flush" }) : Promise.resolve();
};

OPFSBuffer.prototype.close = function()
{
    if(!this.worker) return Promise.resolve();
    const w = this.worker;
    return this.request({ op: "close" }).then(() => { w.terminate(); if(this.worker === w) this.worker = null; });
};

async function disk_dir()
{
    const root = await navigator.storage.getDirectory();
    return root.getDirectoryHandle(DIR_NAME, { create: true });
}

const META_SUFFIX = ".json";

/**
 * Lista los discos persistentes: [{ name, size (tamano anunciado), used (bytes en OPFS) }]
 */
export async function opfs_list_disks()
{
    const dir = await disk_dir();
    const out = [];
    for await (const [name, h] of dir.entries())
    {
        if(h.kind !== "file" || name.endsWith(META_SUFFIX)) continue;
        const file = await h.getFile();
        let size = file.size;
        try
        {
            const meta = await (await (await dir.getFileHandle(name + META_SUFFIX)).getFile()).text();
            size = JSON.parse(meta).size || size;
        }
        catch(e) {}
        out.push({ name, size, used: file.size });
    }
    out.sort((a, b) => a.name.localeCompare(b.name));
    return out;
}

async function write_meta(dir, name, size)
{
    const mh = await dir.getFileHandle(name + META_SUFFIX, { create: true });
    const w = await mh.createWritable();
    await w.write(JSON.stringify({ size, created: new Date().toISOString() }));
    await w.close();
}

/**
 * Crea un disco vacio. No reserva espacio: el fichero crece al escribir.
 * @param {string} name
 * @param {number} size bytes
 */
export async function opfs_create_disk(name, size)
{
    size = Math.floor(size / 512) * 512;
    const dir = await disk_dir();
    await dir.getFileHandle(name, { create: true });
    await write_meta(dir, name, size);
    if(navigator.storage.persist)
    {
        // Pedir almacenamiento persistente para que el navegador no lo borre por falta de espacio
        try { await navigator.storage.persist(); } catch(e) {}
    }
    return { name, size };
}

export async function opfs_delete_disk(name)
{
    const dir = await disk_dir();
    await dir.removeEntry(name);
    try { await dir.removeEntry(name + META_SUFFIX); } catch(e) {}
}

/** Devuelve el disco como File (para descargarlo como imagen .img). */
export async function opfs_export_disk(name)
{
    const dir = await disk_dir();
    return (await dir.getFileHandle(name)).getFile();
}

/**
 * Copia una imagen de disco (File) a un disco persistente nuevo.
 * @param {File} file
 * @param {string} name
 * @param {function(number)=} on_progress fraccion copiada (0..1)
 */
export async function opfs_import_disk(file, name, on_progress)
{
    const dir = await disk_dir();
    const fh = await dir.getFileHandle(name, { create: true });
    const w = await fh.createWritable();
    const CHUNK = 16 << 20;
    for(let off = 0; off < file.size; off += CHUNK)
    {
        await w.write(await file.slice(off, off + CHUNK).arrayBuffer());
        on_progress && on_progress(Math.min(1, (off + CHUNK) / file.size));
    }
    await w.close();
    await write_meta(dir, name, Math.ceil(file.size / 512) * 512);
}

/** { usage, quota } en bytes, si el navegador lo dice */
export async function opfs_estimate()
{
    if(navigator.storage && navigator.storage.estimate)
    {
        return navigator.storage.estimate();
    }
    return { usage: 0, quota: 0 };
}
