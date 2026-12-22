// Carpeta del equipo compartida con un Linux invitado: servidor 9P2000.L sobre virtio.
// En el invitado:  mount -t 9p -o trans=virtio,version=9p2000.L host9p /mnt
//
// Todo se resuelve dentro de la carpeta compartida: los enlaces simbolicos se muestran como tales
// (los interpreta el invitado), y nunca se sigue uno que lleve fuera.
import fs from "node:fs";
import path from "node:path";
import { FolderISO } from "../../src/iso_folder.js";

const E = { EPERM: 1, ENOENT: 2, EIO: 5, EBADF: 9, EACCES: 13, EEXIST: 17, EXDEV: 18, ENOTDIR: 20, EISDIR: 21, EINVAL: 22, EMFILE: 24, EFBIG: 27, ENOSPC: 28, EROFS: 30, ENAMETOOLONG: 36, ENOTEMPTY: 39, ELOOP: 40, EOPNOTSUPP: 95 };
const fail = code => { throw Object.assign(new Error(code), { code }); };

class Reader
{
    constructor(b) { this.b = b; this.v = new DataView(b.buffer, b.byteOffset, b.byteLength); this.o = 7; }
    u8() { return this.b[this.o++]; }
    u16() { this.o += 2; return this.v.getUint16(this.o - 2, true); }
    u32() { this.o += 4; return this.v.getUint32(this.o - 4, true); }
    u64() { this.o += 8; return Number(this.v.getBigUint64(this.o - 8, true)); }
    str() { const n = this.u16(); this.o += n; return Buffer.from(this.b.subarray(this.o - n, this.o)).toString(); }
    bytes(n) { this.o += n; return this.b.subarray(this.o - n, this.o); }
}
class Writer
{
    constructor(cap) { this.b = Buffer.alloc(cap); this.o = 7; }
    u8(x) { this.b[this.o++] = x; return this; }
    u16(x) { this.o = this.b.writeUInt16LE(x & 0xFFFF, this.o); return this; }
    u32(x) { this.o = this.b.writeUInt32LE(x >>> 0, this.o); return this; }
    u64(x) { this.o = this.b.writeBigUInt64LE(BigInt.asUintN(64, BigInt(Math.floor(x))), this.o); return this; }
    str(s) { const n = Buffer.byteLength(s); this.u16(n); this.b.write(s, this.o); this.o += n; return this; }
    qid(st) { return this.u8(st.isDirectory() ? 0x80 : st.isSymbolicLink() ? 2 : 0).u32(st.mtimeMs | 0).u64(st.ino); }
    time(ms) { return this.u64(ms / 1000).u64(ms % 1000 * 1e6); }
}

/** @return funcion (mensaje, respuesta) para la opcion filesystem.handle9p de v86 */
export function share9p(dir, readonly)
{
    const root = fs.realpathSync(dir);
    let fids = new Map(), msize = 8192;
    const O = fs.constants;

    const inside = p => p === root || p.startsWith(root + path.sep);
    const child = (d, name) => {
        if(name === "..") return d === root ? root : path.dirname(d);
        if(name === "." || name === "") return d;
        if(name.includes("/") || name.includes("\0") || path.sep === "\\" && /[\\:]/.test(name)) fail("EINVAL");
        return path.join(d, name);
    };
    // El directorio que contiene `p` no puede salir de la carpeta a traves de un enlace
    const check = p => {
        if(!inside(p) || p !== root && !inside(fs.realpathSync(path.dirname(p)))) fail("EACCES");
        return p;
    };
    const fid = n => fids.get(n) || fail("EBADF");
    const rw = () => { if(readonly) fail("EROFS"); };
    const close = f => { if(f.fd !== undefined) fs.closeSync(f.fd); f.fd = undefined; f.list = undefined; };
    // Indicadores de Linux -> los de este sistema
    const flags = l => {
        let f = [O.O_RDONLY, O.O_WRONLY, O.O_RDWR][l & 3];
        for(const [bit, x] of [[0o100, O.O_CREAT], [0o200, O.O_EXCL], [0o1000, O.O_TRUNC]]) if(l & bit) f |= x;
        return f | (O.O_NOFOLLOW || 0);  // O_APPEND lo aplica el invitado: manda la posicion de cada escritura
    };

    const ops = {
        100(r, w) { msize = Math.min(r.u32(), 1 << 17); const v = r.str(); for(const f of fids.values()) close(f); fids.clear(); w.u32(msize).str(v === "9P2000.L" ? v : "unknown"); },
        102() { fail("EOPNOTSUPP"); },
        104(r, w) { const n = r.u32(); fids.set(n, { p: root }); w.qid(fs.lstatSync(root)); },
        108() {},
        110(r, w) {
            const f = fid(r.u32()), nn = r.u32(), n = r.u16(), q = [];
            let p = f.p;
            for(let i = 0; i < n; i++)
            {
                try { const x = check(child(p, r.str())); q.push(fs.lstatSync(x)); p = x; }
                catch(e) { if(i === 0) throw e; break; }
            }
            if(q.length === n) fids.set(nn, { p });
            w.u16(q.length); q.forEach(s => w.qid(s));
        },
        12(r, w) {
            const f = fid(r.u32()), l = r.u32(), st = fs.lstatSync(check(f.p));
            if((l & 3) !== 0 || l & 0o1000) rw();
            if(st.isSymbolicLink()) fail("ELOOP"); // en Windows no existe O_NOFOLLOW
            if(!st.isDirectory()) f.fd = fs.openSync(f.p, flags(l & ~0o300));
            w.qid(st).u32(0);
        },
        14(r, w) {
            const f = fid(r.u32()), name = r.str(), l = r.u32(), mode = r.u32();
            rw();
            const p = check(child(f.p, name));
            f.fd = fs.openSync(p, flags(l | 0o100), mode & 0o777); f.p = p;
            w.qid(fs.lstatSync(p)).u32(0);
        },
        116(r, w) {
            const f = fid(r.u32()), off = r.u64(), n = Math.min(r.u32(), msize - 11);
            if(f.fd === undefined) fail("EBADF");
            const got = fs.readSync(f.fd, w.b, 11, n, off);
            w.u32(got); w.o += got;
        },
        118(r, w) { const f = fid(r.u32()), off = r.u64(), n = r.u32(); rw(); if(f.fd === undefined) fail("EBADF"); w.u32(fs.writeSync(f.fd, r.bytes(n), 0, n, off)); },
        120(r) { const n = r.u32(); close(fid(n)); fids.delete(n); },
        122(r) { const n = r.u32(), f = fid(n); close(f); fids.delete(n); rw(); remove(f.p); },
        8(r, w) {
            fid(r.u32());
            const s = fs.statfsSync ? fs.statfsSync(root) : { type: 0, bsize: 4096, blocks: 0, bfree: 0, bavail: 0, files: 0, ffree: 0 };
            w.u32(0x01021997).u32(s.bsize).u64(s.blocks).u64(s.bfree).u64(s.bavail).u64(s.files).u64(s.ffree).u64(0).u32(255);
        },
        24(r, w) {
            const s = fs.lstatSync(check(fid(r.u32()).p));
            w.u64(0x7FF).qid(s).u32(s.mode).u32(s.uid).u32(s.gid).u64(s.nlink).u64(s.rdev).u64(s.size).u64(4096).u64(s.blocks || Math.ceil(s.size / 512));
            w.time(s.atimeMs).time(s.mtimeMs).time(s.ctimeMs).time(0).u64(0).u64(0);
        },
        26(r) {
            const f = fid(r.u32()), valid = r.u32(), mode = r.u32(), uid = r.u32(), gid = r.u32(), size = r.u64();
            const t = [0, 1].map(() => r.u64() + r.u64() / 1e9);
            rw();
            const p = check(f.p), st = fs.lstatSync(p);
            if(st.isSymbolicLink()) return;
            if(valid & 1) fs.chmodSync(p, mode & 0o7777);
            if(valid & 6) try { fs.chownSync(p, valid & 2 ? uid : st.uid, valid & 4 ? gid : st.gid); } catch(e) { if(e.code !== "EPERM") throw e; }
            if(valid & 8) f.fd !== undefined && process.platform !== "win32" ? truncate(f, size) : fs.truncateSync(p, size);
            if(valid & 0x30)
            {
                const now = Date.now() / 1000;
                fs.utimesSync(p, valid & 0x10 ? valid & 0x80 ? t[0] : now : st.atimeMs / 1000, valid & 0x20 ? valid & 0x100 ? t[1] : now : st.mtimeMs / 1000);
            }
        },
        40(r, w) {
            const f = fid(r.u32()), off = r.u64(), max = Math.min(r.u32(), msize - 11), p = check(f.p);
            if(off === 0 || !f.list) f.list = [".", "..", ...fs.readdirSync(p)];
            w.o = 11;
            for(let i = off; i < f.list.length; i++)
            {
                const n = f.list[i];
                if(w.o - 11 + 24 + Buffer.byteLength(n) > max) break;
                let s; try { s = fs.lstatSync(child(p, n)); } catch(e) { continue; }
                w.qid(s).u64(i + 1).u8(s.isDirectory() ? 4 : s.isSymbolicLink() ? 10 : 8).str(n);
            }
            w.b.writeUInt32LE(w.o - 11, 7);
        },
        50(r) { const f = fid(r.u32()); if(f.fd !== undefined && !readonly) fs.fsyncSync(f.fd); },
        52(r, w) { w.u8(0); },
        54(r, w) { r.u32(); r.u8(); const s = r.u64(), l = r.u64(), pid = r.u32(); w.u8(2).u64(s).u64(l).u32(pid).str(r.str()); },
        72(r, w) { const f = fid(r.u32()), p = check(child(f.p, r.str())); rw(); fs.mkdirSync(p, r.u32() & 0o777); w.qid(fs.lstatSync(p)); },
        74(r) { const a = check(child(fid(r.u32()).p, r.str())), b = check(child(fid(r.u32()).p, r.str())); rw(); move(a, b); },
        20(r) { const f = fid(r.u32()), b = check(child(fid(r.u32()).p, r.str())); rw(); move(f.p, b); },
        76(r) { const p = check(child(fid(r.u32()).p, r.str())); rw(); remove(p); },
        16(r, w) { const p = check(child(fid(r.u32()).p, r.str())), t = r.str(); rw(); fs.symlinkSync(t, p); w.qid(fs.lstatSync(p)); },
        22(r, w) { w.str(fs.readlinkSync(check(fid(r.u32()).p))); },
        70(r) { const d = fid(r.u32()), f = fid(r.u32()), p = check(child(d.p, r.str())); rw(); fs.linkSync(check(f.p), p); },
        18() { fail("EPERM"); }, 30() { fail("EOPNOTSUPP"); }, 32() { fail("EOPNOTSUPP"); },
    };
    const truncate = (f, size) => { try { fs.ftruncateSync(f.fd, size); } catch(e) { fs.truncateSync(f.p, size); } };
    const remove = p => { if(p === root) fail("EPERM"); if(fs.lstatSync(p).isDirectory()) fs.rmdirSync(p); else fs.unlinkSync(p); };
    const move = (a, b) => {
        if(a === root) fail("EPERM");
        fs.renameSync(a, b);
        for(const f of fids.values()) if(f.p === a || f.p.startsWith(a + path.sep)) f.p = b + f.p.slice(a.length);
    };

    return (msg, reply) => {
        const id = msg[4], tag = msg[5] | msg[6] << 8;
        let w = new Writer(Math.max(msize, 8192) + 32), rid = id + 1;
        try { (ops[id] || (() => fail("EOPNOTSUPP")))(new Reader(msg), w); }
        catch(e)
        {
            if(!e.code) console.error("carpeta compartida: " + e.stack);
            w = new Writer(16); rid = 7;
            w.u32(E[e.code] || E.EIO);
        }
        w.b.writeUInt32LE(w.o, 0); w.b[4] = rid; w.b.writeUInt16LE(tag, 5);
        reply(new Uint8Array(w.b.buffer, w.b.byteOffset, w.o));
    };
}

/** CD de solo lectura con el contenido de una carpeta */
export function folder_cd(dir)
{
    const root = fs.realpathSync(dir), files = [];
    const walk = rel => {
        for(const e of fs.readdirSync(path.join(root, rel), { withFileTypes: true }))
        {
            const p = rel ? rel + "/" + e.name : e.name, full = path.join(root, p);
            if(e.isDirectory()) walk(p);
            else if(e.isFile())
            {
                const st = fs.statSync(full);
                files.push({ path: p, size: st.size, mtime: st.mtimeMs, read: (at, n) => {
                    const b = new Uint8Array(n), fd = fs.openSync(full, "r");
                    try { fs.readSync(fd, b, 0, n, at); } finally { fs.closeSync(fd); }
                    return b;
                } });
            }
        }
    };
    walk("");
    return new FolderISO(files, path.basename(root).toUpperCase().replace(/[^A-Z0-9_]/g, "_"));
}
