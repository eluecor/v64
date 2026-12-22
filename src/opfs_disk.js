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
// get_buffer(), get_state(), set_state(); mas flush(), close() y save_snapshot().

"use strict";

const DIR_NAME = "v64-discos";

// Instantaneas. Una instantanea es el estado del emulador (fichero "<disco>.snap.<gen>") mas el
// contenido del disco en ese momento, que se conserva con un diario de deshacer ("<disco>.undo"):
// la primera vez que se escribe un bloque de 64 KB despues de la instantanea, su contenido
// anterior se anade al diario ANTES de modificar el disco. Volver a la instantanea = copiar el
// diario de vuelta y cargar el estado; nunca se copia el disco entero.
//
// Diario: cabecera de 16 bytes [magia u32, 0, gen u32, 0] y entradas de 16 + 65536 bytes
// [magia u32, gen u32, bloque u32, 0][datos]. La cabecera de cada entrada se escribe despues de
// sus datos, asi que una entrada a medias (navegador cerrado de golpe) no se tiene en cuenta: el
// disco tampoco habia cambiado aun. `gen` une el diario con su fichero de estado: si no
// coinciden, la instantanea no vale.
const UNDO_SUFFIX = ".undo";
const SNAP_INFIX = ".snap.";

const WORKER_SOURCE = `
"use strict";
const MAGIC = 0x34365655, CL = 65536, ENTRY = 16 + CL;
let handle = null, undo = null;
let gen = 0, undo_end = 16, saved = new Set();
let writes = 0;

async function open_handles(name) {
    const root = await navigator.storage.getDirectory();
    const dir = await root.getDirectoryHandle("${DIR_NAME}", { create: true });
    const fh = await dir.getFileHandle(name, { create: true });
    handle = await fh.createSyncAccessHandle();
    const uh = await dir.getFileHandle(name + "${UNDO_SUFFIX}", { create: true });
    undo = await uh.createSyncAccessHandle();
    load_undo();
}
// Lee el diario: generacion y bloques ya guardados
function load_undo() {
    gen = 0; saved = new Set(); undo_end = 16;
    const h = new Uint32Array(4);
    if (undo.getSize() < 16) return;
    undo.read(h, { at: 0 });
    if (h[0] !== MAGIC) return;
    gen = h[2];
    const size = undo.getSize();
    while (undo_end + ENTRY <= size) {
        undo.read(h, { at: undo_end });
        if (h[0] !== MAGIC || h[1] !== gen) break;
        saved.add(h[2]);
        undo_end += ENTRY;
    }
}
function reset_undo(new_gen) {
    handle.flush();
    undo.truncate(0);
    if (new_gen) undo.write(new Uint32Array([MAGIC, 0, new_gen, 0]), { at: 0 });
    undo.flush();
    load_undo();
}
// Devuelve el disco al momento de la instantanea. Repetible si se interrumpe: el diario no se
// vacia hasta haberlo copiado todo.
function rollback() {
    const h = new Uint32Array(4), buf = new Uint8Array(CL);
    let n = 0;
    for (let at = 16; at < undo_end; at += ENTRY, n++) {
        undo.read(h, { at });
        undo.read(buf, { at: at + 16 });
        handle.write(buf, { at: h[2] * CL });
    }
    reset_undo(gen);
    return n;
}
function save_before_write(offset, len) {
    const last = Math.floor((offset + len - 1) / CL);
    for (let c = Math.floor(offset / CL); c <= last; c++) {
        if (saved.has(c)) continue;
        const buf = new Uint8Array(CL);     // lo que esta mas alla del final del fichero son ceros
        const at = c * CL, size = handle.getSize();
        if (at < size) handle.read(buf.subarray(0, Math.min(CL, size - at)), { at });
        undo.write(buf, { at: undo_end + 16 });
        undo.write(new Uint32Array([MAGIC, gen, c, 0]), { at: undo_end });
        undo_end += ENTRY;
        saved.add(c);
    }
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
        await open_handles(m.name);
        let restored = 0;
        if (m.rollback) {
            if (!gen || gen !== m.rollback) throw new Error("la instantanea no corresponde a este disco");
            restored = rollback();
        }
        postMessage({ op: "open", id: m.id, size: handle.getSize(), gen, restored });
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
        if (gen) save_before_write(m.offset, m.buf.byteLength);
        handle.write(new Uint8Array(m.buf), { at: m.offset });
        if (++writes % 512 === 0) { undo.flush(); handle.flush(); }
    }
    else if (m.op === "snapshot") {
        // gen = 0: dejar de guardar el diario (instantanea borrada)
        reset_undo(m.gen);
        postMessage({ op: "snapshot", id: m.id });
    }
    else if (m.op === "flush") {
        undo.flush(); handle.flush();
        postMessage({ op: "flush", id: m.id });
    }
    else if (m.op === "close") {
        if (handle) { undo.flush(); undo.close(); handle.flush(); handle.close(); handle = undo = null; }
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
 * @param {number=} rollback generacion de la instantanea a la que volver al abrir
 */
export function OPFSBuffer(name, size, rollback)
{
    this.rollback = rollback || 0;
    this.reads = 0;
    this.gen = 0;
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
    this.request({ op: "open", name: this.name, rollback: this.rollback }).then((m) => {
        this.gen = m.gen;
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
    this.reads++;
    this.request({ op: "read", offset, len }).then(m => {
        fn(new Uint8Array(m.buf));
        this.reads--;
    });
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

/**
 * Guarda una instantanea: estado del emulador y contenido de este disco, coherentes entre si.
 * Sustituye a la anterior. El emulador se detiene mientras dura y luego continua.
 * @param {Object} emulator instancia de V86
 * @param {Object} info datos para la interfaz (configuracion de la maquina)
 */
OPFSBuffer.prototype.save_snapshot = async function(emulator, info)
{
    const was_running = emulator.is_running();
    await emulator.stop();
    try
    {
        // Lecturas en curso: sus datos aun no estan en el estado del controlador de disco
        while(this.reads > 0) await new Promise(r => setTimeout(r, 5));
        await this.flush();
        const state = await emulator.save_state();
        const dir = await disk_dir();
        const old = this.gen;
        const gen = (old + 1) >>> 0 || 1;
        await write_file(dir, this.name + SNAP_INFIX + gen, state);
        await write_file(dir, this.name + SNAP_INFIX + gen + META_SUFFIX,
            JSON.stringify({ gen, date: new Date().toISOString(), bytes: state.byteLength, ...info }));
        // A partir de aqui vale la nueva: el diario empieza de cero con su generacion
        await this.request({ op: "snapshot", gen });
        this.gen = gen;
        await remove_snapshot_files(dir, this.name, gen);
        return { gen, bytes: state.byteLength };
    }
    finally
    {
        if(was_running) emulator.run();
    }
};

/**
 * Datos de la instantanea valida de un disco (null si no hay).
 */
export async function opfs_snapshot_info(name)
{
    try
    {
        const dir = await disk_dir();
        const undo = await (await dir.getFileHandle(name + UNDO_SUFFIX)).getFile();
        const h = new Uint32Array(await undo.slice(0, 16).arrayBuffer());
        if(h.length < 4 || !h[2]) return null;
        const text = await (await (await dir.getFileHandle(name + SNAP_INFIX + h[2] + META_SUFFIX)).getFile()).text();
        return { ...JSON.parse(text), gen: h[2], undo_bytes: undo.size };
    }
    catch(e)
    {
        return null;
    }
}

/** Estado del emulador de la instantanea (para `initial_state: { buffer }`). */
export async function opfs_snapshot_state(name, gen)
{
    const dir = await disk_dir();
    return (await (await dir.getFileHandle(name + SNAP_INFIX + gen)).getFile()).arrayBuffer();
}

/** Borra la instantanea de un disco que no este en uso; el disco queda como esta. */
export async function opfs_delete_snapshot(name)
{
    const dir = await disk_dir();
    try { await dir.removeEntry(name + UNDO_SUFFIX); } catch(e) {}
    await remove_snapshot_files(dir, name, 0);
}

async function write_file(dir, name, data)
{
    const w = await (await dir.getFileHandle(name, { create: true })).createWritable();
    await w.write(data);
    await w.close();
}

/** Borra los ficheros de estado de `name` salvo los de la generacion `keep`. */
async function remove_snapshot_files(dir, name, keep)
{
    const prefix = name + SNAP_INFIX;
    const doomed = [];
    for await (const f of dir.keys())
    {
        if(f.startsWith(prefix) && parseInt(f.slice(prefix.length), 10) !== keep) doomed.push(f);
    }
    for(const f of doomed)
    {
        try { await dir.removeEntry(f); } catch(e) {}
    }
}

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
        if(h.kind !== "file" || name.endsWith(META_SUFFIX) || name.endsWith(UNDO_SUFFIX) || name.includes(SNAP_INFIX)) continue;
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
    await opfs_delete_snapshot(name);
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
    await opfs_delete_snapshot(name);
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
