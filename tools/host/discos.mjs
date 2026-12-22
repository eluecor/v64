// Discos en ficheros para v64-node.mjs, con la interfaz de buffer de v86.
import fs from "node:fs";

/** Partes comunes: respuesta asincrona y lectura/escritura por read()/write() */
class Disk
{
    load() { this.onload && this.onload({}); }
    // La respuesta no puede llegar dentro de la propia orden: el controlador aun la esta procesando
    get(offset, len, fn) { const b = this.read(offset, len); setImmediate(() => fn(b)); }
    get_and_cache(offset, len, fn) { fn(this.read(offset, len)); }
    get_from_cache(offset, len) { return this.read(offset, len); }
    set(offset, data, fn) { this.write(offset, data); fn(); }
    get_buffer(fn) { fn(); }
    get_state() { return []; }
    set_state() {}
    sync() {}
}

/** Fichero RAW. Sin `writable`, las escrituras se quedan en memoria. */
export class FileDisk extends Disk
{
    constructor(file, writable)
    {
        super();
        this.fd = fs.openSync(file, writable ? "r+" : "r");
        this.byteLength = Math.floor(fs.fstatSync(this.fd).size / 512) * 512;
        this.overlay = writable ? null : new Map();
    }
    read(offset, len)
    {
        const b = new Uint8Array(len);
        fs.readSync(this.fd, b, 0, len, offset);
        if(this.overlay && this.overlay.size) for(let i = 0; i < len; i += 512)
        {
            const s = this.overlay.get(offset + i);
            if(s) b.set(s, i);
        }
        return b;
    }
    write(offset, data)
    {
        if(this.overlay) for(let i = 0; i < data.length; i += 512) this.overlay.set(offset + i, data.slice(i, i + 512));
        else fs.writeSync(this.fd, data, 0, data.length, offset);
    }
    get_state() { return this.overlay ? [...this.overlay].flat() : []; }
    set_state(s)
    {
        if(!this.overlay) return;
        this.overlay = new Map();
        for(let i = 0; i < s.length; i += 2) this.overlay.set(s[i], s[i + 1]);
    }
    sync() { if(!this.overlay) fs.fsyncSync(this.fd); }
}

/**
 * Capa: fichero que solo guarda los bloques cambiados sobre un disco base que no se modifica.
 *
 * Formato (enteros de 32 bits, little endian): cabecera de 4096 bytes
 *   [magia "v64L", version 1, tamano de bloque, numero de bloques, mtime del base (f64 ms),
 *    longitud de la ruta, ruta del base en UTF-8]
 * tabla de `numero de bloques` enteros (0 = sin cambios; n = datos en la posicion n) alineada a un
 * bloque, y los datos. Al crear un bloque se escriben antes sus datos y luego su entrada: si el
 * proceso muere en medio, el bloque sigue siendo el del base.
 */
const MAGIC = 0x4C343676, CLUSTER = 65536;
export class LayerDisk extends Disk
{
    constructor(layer, base_file)
    {
        super();
        this.fd = fs.openSync(layer, "r+");
        const head = Buffer.alloc(4096);
        fs.readSync(this.fd, head, 0, 4096, 0);
        if(head.readUInt32LE(0) !== MAGIC || head.readUInt32LE(4) !== 1) throw new Error(`${layer} no es una capa de v64`);
        const cluster = head.readUInt32LE(8), n = head.readUInt32LE(12);
        const saved = head.toString("utf8", 28, 28 + head.readUInt32LE(24));
        const base = base_file || saved;
        const st = fs.statSync(base);
        if(Math.abs(st.mtimeMs - head.readDoubleLE(16)) > 2000)
        {
            throw new Error(`El disco base ${base} ha cambiado desde que se creo la capa ${layer}: juntos ya no son coherentes. ` +
                "Los discos con capas no se pueden usar directamente.");
        }
        this.base = fs.openSync(base, "r");
        this.byteLength = Math.floor(st.size / 512) * 512;
        this.cluster = cluster;
        this.table = new Uint32Array(n);
        fs.readSync(this.fd, new Uint8Array(this.table.buffer), 0, n * 4, 4096);
        this.data_start = Math.ceil((4096 + n * 4) / cluster);
        const size = fs.fstatSync(this.fd).size;
        this.next = Math.max(this.data_start, Math.ceil(size / cluster));
    }
    static create(layer, base)
    {
        const st = fs.statSync(base), n = Math.ceil(st.size / CLUSTER);
        const path = Buffer.from(fs.realpathSync(base));
        if(path.length > 4000) throw new Error("La ruta del disco base es demasiado larga");
        const head = Buffer.alloc(4096);
        head.writeUInt32LE(MAGIC, 0); head.writeUInt32LE(1, 4); head.writeUInt32LE(CLUSTER, 8);
        head.writeUInt32LE(n, 12); head.writeDoubleLE(st.mtimeMs, 16); head.writeUInt32LE(path.length, 24);
        path.copy(head, 28);
        const fd = fs.openSync(layer, "wx");
        fs.writeSync(fd, head, 0, 4096, 0);
        fs.ftruncateSync(fd, Math.ceil((4096 + n * 4) / CLUSTER) * CLUSTER);
        fs.closeSync(fd);
    }
    each(offset, len, fn)
    {
        for(let i = 0; i < len;)
        {
            const c = Math.floor((offset + i) / this.cluster), at = (offset + i) % this.cluster;
            const n = Math.min(len - i, this.cluster - at);
            fn(c, at, i, n);
            i += n;
        }
    }
    read(offset, len)
    {
        const b = new Uint8Array(len);
        this.each(offset, len, (c, at, i, n) => {
            const t = this.table[c];
            fs.readSync(t ? this.fd : this.base, b, i, n, (t || c) * this.cluster + at);
        });
        return b;
    }
    write(offset, data)
    {
        this.each(offset, data.length, (c, at, i, n) => {
            let t = this.table[c];
            if(t)
            {
                fs.writeSync(this.fd, data, i, n, t * this.cluster + at);
                return;
            }
            const block = new Uint8Array(this.cluster);
            fs.readSync(this.base, block, 0, this.cluster, c * this.cluster);
            block.set(data.subarray(i, i + n), at);
            t = this.next++;
            fs.writeSync(this.fd, block, 0, this.cluster, t * this.cluster);
            this.table[c] = t;
            fs.writeSync(this.fd, Uint32Array.of(t), 0, 4, 4096 + c * 4);
        });
    }
    /** Escribe en `out` el disco completo (base mas cambios) */
    flatten(out)
    {
        const fd = fs.openSync(out, "wx");
        fs.ftruncateSync(fd, this.byteLength);
        for(let c = 0; c < this.table.length; c++)
        {
            const at = c * this.cluster, b = this.read(at, Math.min(this.cluster, this.byteLength - at));
            if(b.some(x => x)) fs.writeSync(fd, b, 0, b.length, at);
        }
        fs.closeSync(fd);
    }
    sync() { fs.fsyncSync(this.fd); }
}
