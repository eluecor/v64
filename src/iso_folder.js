// ISO 9660 + Joliet de una carpeta, generada al vuelo: solo los directorios estan en memoria; el
// contenido de cada fichero se lee cuando el sistema invitado lo pide. Sirve para pasar archivos
// a cualquier sistema (tambien Windows) como un CD de solo lectura.
//
// Interfaz de buffer de v86: byteLength, load(), get()...

const S = 2048;

/** Nombre 8.3 unico para los sistemas que no leen Joliet */
function short_name(name, dir, used)
{
    const dot = dir ? -1 : name.lastIndexOf(".");
    const clean = s => s.toUpperCase().normalize("NFD").replace(/[^A-Z0-9_]/g, "") || "_";
    const base = clean(dot > 0 ? name.slice(0, dot) : name), ext = dot > 0 ? clean(name.slice(dot + 1)).slice(0, 3) : "";
    for(let n = 0; ; n++)
    {
        const tail = n ? String(n) : "";
        const r = base.slice(0, 8 - tail.length) + tail + (dir ? "" : "." + ext + ";1");
        if(!used.has(r)) { used.add(r); return r; }
    }
}

/** Nombre Joliet: UCS-2, hasta 64 caracteres, sin los que no admite; conserva la extension */
function long_name(name, used)
{
    name = name.replace(/[*/:;?\\]/g, "_").replace(/[\u0000-\u001f]/g, "_");
    for(let n = 0; ; n++)
    {
        const dot = name.lastIndexOf("."), ext = dot > 0 && name.length - dot <= 10 ? name.slice(dot) : "";
        const tail = n ? "~" + n : "";
        const max = 64 - ext.length - tail.length;
        const r = name.slice(0, name.length - ext.length).slice(0, max) + tail + ext;
        if(!used.has(r.toLowerCase())) { used.add(r.toLowerCase()); return r; }
    }
}

/**
 * @constructor
 * @param {Array<{path: string, size: number, mtime: (number|undefined), read: function(number, number): (Uint8Array|Promise<Uint8Array>)}>} files
 *     path con "/" como separador
 * @param {string=} label
 */
export function FolderISO(files, label = "V64")
{
    const root = { name: "", dirs: new Map(), files: [] };
    for(const f of files)
    {
        const parts = f.path.split("/").filter(Boolean);
        const name = parts.pop();
        let d = root;
        for(const p of parts)
        {
            if(!d.dirs.has(p)) d.dirs.set(p, { name: p, dirs: new Map(), files: [] });
            d = d.dirs.get(p);
        }
        if(f.size >= 0xFFFFF800) throw new Error(`${f.path}: el limite por fichero es de 4 GB`);
        d.files.push({ name, size: f.size, mtime: f.mtime || Date.now(), read: f.read });
    }

    const enc = { [0]: s => Uint8Array.from(s, c => c.charCodeAt(0)), [1]: s => {
        const b = new Uint8Array(s.length * 2);
        for(let i = 0; i < s.length; i++) { b[2 * i] = s.charCodeAt(i) >> 8; b[2 * i + 1] = s.charCodeAt(i); }
        return b;
    } };

    // Directorios en anchura (orden que exige la tabla de rutas), con sus nombres en ambos arboles
    const dirs = [root];
    root.parent = root;
    for(let i = 0; i < dirs.length; i++)
    {
        const d = dirs[i], used = [new Set(), new Set()];
        d.number = i + 1;
        const entries = [...d.dirs.values()].map(x => ({ node: x, dir: true })).concat(d.files.map(x => ({ node: x, dir: false })));
        for(const e of entries)
        {
            e.names = [enc[0](short_name(e.node.name, e.dir, used[0])), enc[1](long_name(e.node.name, used[1]) + (e.dir ? "" : ";1"))];
            if(e.dir) { e.node.names = e.names; e.node.parent = d; }
        }
        const cmp = (a, b) => { for(let k = 0; k < Math.min(a.length, b.length); k++) if(a[k] !== b[k]) return a[k] - b[k]; return a.length - b.length; };
        d.sorted = [0, 1].map(t => [...entries].sort((a, b) => cmp(a.names[t], b.names[t])));
        dirs.push(...d.sorted[0].filter(e => e.dir).map(e => e.node));
    }

    const rec_len = n => 33 + n + (n & 1 ^ 1);
    let lba = 19; // 16 PVD, 17 SVD, 18 fin
    const place = bytes => { const at = lba; lba += Math.max(1, Math.ceil(bytes / S)); return at; };
    const tables = [0, 1].map(t => {
        const size = dirs.reduce((n, d) => { const l = d === root ? 1 : d.names[t].length; return n + 8 + l + (l & 1); }, 0);
        return { size, le: place(size), be: place(size) };
    });
    for(const t of [0, 1]) for(const d of dirs)
    {
        let size = 68; // "." y ".."
        for(const e of d.sorted[t])
        {
            const l = rec_len(e.names[t].length);
            if(size % S + l > S) size = Math.ceil(size / S) * S; // una entrada no cruza de sector
            size += l;
        }
        d["size" + t] = Math.ceil(size / S) * S;
        d["lba" + t] = place(size);
    }
    const meta_end = lba;
    const extents = [];
    for(const d of dirs) for(const f of d.files)
    {
        f.lba = f.size ? place(f.size) : 0;
        if(f.size) extents.push(f);
    }

    const meta = new Uint8Array(meta_end * S), v = new DataView(meta.buffer);
    const both32 = (o, x) => { v.setUint32(o, x, true); v.setUint32(o + 4, x, false); };
    const both16 = (o, x) => { v.setUint16(o, x, true); v.setUint16(o + 2, x, false); };
    const record = (o, name, at, size, dir, mtime) => {
        const l = rec_len(name.length), t = new Date(mtime);
        meta[o] = l;
        both32(o + 2, at); both32(o + 10, size);
        meta.set([t.getUTCFullYear() - 1900, t.getUTCMonth() + 1, t.getUTCDate(), t.getUTCHours(), t.getUTCMinutes(), t.getUTCSeconds(), 0], o + 18);
        meta[o + 25] = dir ? 2 : 0;
        both16(o + 28, 1);
        meta[o + 32] = name.length;
        meta.set(name, o + 33);
        return l;
    };
    const now = Date.now();
    for(const t of [0, 1])
    {
        const o = (16 + t) * S;
        const text = (at, len, s) => { const b = enc[t](s.padEnd(t ? len >> 1 : len)); meta.set(b.subarray(0, len), o + at); };
        meta[o] = t ? 2 : 1;
        meta.set(enc[0]("CD001"), o + 1);
        meta[o + 6] = 1;
        text(8, 32, ""); text(40, 32, label.slice(0, 16));
        both32(o + 80, lba);
        if(t) meta.set([0x25, 0x2F, 0x45], o + 88); // Joliet nivel 3
        both16(o + 120, 1); both16(o + 124, 1); both16(o + 128, S);
        both32(o + 132, tables[t].size);
        v.setUint32(o + 140, tables[t].le, true);
        v.setUint32(o + 148, tables[t].be, false);
        record(o + 156, Uint8Array.of(0), root["lba" + t], root["size" + t], true, now);
        for(const [at, len] of [[190, 128], [318, 128], [446, 128], [574, 128], [702, 37], [739, 37], [776, 37]]) text(at, len & ~1, "");
        const stamp = enc[0](new Date(now).toISOString().replace(/\D/g, "").slice(0, 16));
        for(const at of [813, 830]) meta.set(stamp, o + at);
        meta.set(enc[0]("0".repeat(16)), o + 847); meta.set(enc[0]("0".repeat(16)), o + 864);
        meta[o + 881] = 1;

        for(const [at, le] of [[tables[t].le, true], [tables[t].be, false]])
        {
            let p = at * S;
            for(const d of dirs)
            {
                const name = d === root ? Uint8Array.of(0) : d.names[t];
                meta[p] = name.length;
                v.setUint32(p + 2, d["lba" + t], le); v.setUint16(p + 6, d.parent.number, le);
                meta.set(name, p + 8);
                p += 8 + name.length + (name.length & 1);
            }
        }
        for(const d of dirs)
        {
            let p = d["lba" + t] * S;
            p += record(p, Uint8Array.of(0), d["lba" + t], d["size" + t], true, now);
            p += record(p, Uint8Array.of(1), d.parent["lba" + t], d.parent["size" + t], true, now);
            for(const e of d.sorted[t])
            {
                const l = rec_len(e.names[t].length);
                if(p % S + l > S) p = Math.ceil(p / S) * S;
                p += e.dir ? record(p, e.names[t], e.node["lba" + t], e.node["size" + t], true, now)
                    : record(p, e.names[t], e.node.lba, e.node.size, false, e.node.mtime);
            }
        }
    }
    meta[18 * S] = 255;
    meta.set(enc[0]("CD001"), 18 * S + 1);
    meta[18 * S + 6] = 1;

    this.meta = meta;
    this.extents = extents;
    this.byteLength = lba * S;
    this.onload = undefined;
    this.onprogress = undefined;
}

FolderISO.prototype.load = function() { this.onload && this.onload(Object.create(null)); };

FolderISO.prototype.read = async function(start, len)
{
    const out = new Uint8Array(len), end = start + len;
    if(start < this.meta.length) out.set(this.meta.subarray(start, Math.min(end, this.meta.length)));
    // primer fichero que llega mas alla de `start`
    let lo = 0, hi = this.extents.length;
    while(lo < hi)
    {
        const m = lo + hi >> 1, f = this.extents[m];
        if(f.lba * S + f.size <= start) lo = m + 1; else hi = m;
    }
    for(let i = lo; i < this.extents.length; i++)
    {
        const f = this.extents[i], at = f.lba * S;
        if(at >= end) break;
        const a = Math.max(start, at), b = Math.min(end, at + f.size);
        out.set(await f.read(a - at, b - a), a - start);
    }
    return out;
};

FolderISO.prototype.get = function(start, len, fn)
{
    this.read(start, len).then(fn, e => { console.error("CD de carpeta: " + e); fn(new Uint8Array(len)); });
};
FolderISO.prototype.get_from_cache = function() { return undefined; };
FolderISO.prototype.set = function() {};
FolderISO.prototype.get_buffer = function(fn) { fn(); };
FolderISO.prototype.get_state = function() { return []; };
FolderISO.prototype.set_state = function() {};
