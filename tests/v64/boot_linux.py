"""Arranca un kernel Linux (bzImage + initrd) en v64 dentro de Chrome sin ventana.

Uso:
  python3 tests/v64/boot_linux.py [--wasm /build/v86_64.wasm] [--secs 300]
      [--opts '{"acpi": true}'] [--cmdline "..."] [--marker TEXTO]
      [--serial-out salida.txt] [--log-out consola.txt] [--shot captura.png]
      [--type "comando"]

Requiere un servidor HTTP en la raiz del repo (python3 -m http.server 8064) con
build/bzImage, build/initrd.gz, bios/seabios.bin y bios/vgabios.bin.
"""
import argparse, json, re, time
from playwright.sync_api import sync_playwright

ap = argparse.ArgumentParser()
ap.add_argument("--wasm", default="/build/v86_64.wasm")
ap.add_argument("--secs", type=float, default=300)
ap.add_argument("--opts", default="{}")
ap.add_argument("--cmdline", default="console=tty0 console=ttyS0 earlyprintk=serial,ttyS0 nokaslr tsc=reliable")
ap.add_argument("--marker", default="V64-LINUX-USERSPACE-OK")
ap.add_argument("--bzimage", default="/build/bzImage")
ap.add_argument("--initrd", default="/build/initrd.gz")
ap.add_argument("--serial-out", default="/tmp/v64_serial.txt")
ap.add_argument("--log-out", default="/tmp/v64_console.txt")
ap.add_argument("--shot", default="/tmp/v64_shot.png")
ap.add_argument("--type", default=None, help="texto a escribir por el puerto serie tras el marcador")
ap.add_argument("--after", type=float, default=5, help="segundos a esperar tras el marcador")
ap.add_argument("--profile", type=float, default=0, help="perfilar la CPU N segundos tras --profile-at")
ap.add_argument("--profile-at", type=float, default=8)
ap.add_argument("--browser-profile", default=None, help="carpeta de perfil de Chrome persistente (OPFS entre ejecuciones)")
ap.add_argument("--ophist-late", action="store_true", help="con --ripsamp-on, activa tambien ophist")
ap.add_argument("--ripsamp-on", default=None, help="activa el muestreo de RIP cuando aparece este texto en la serie")
ap.add_argument("--eval", default=None, help="expresion JS a evaluar al final (se imprime)")
ap.add_argument("--stop-on", default=None, help="detener la prueba al ver este texto en la salida serie")
ap.add_argument("--kbd", default=None, help="texto a teclear con el teclado emulado")
ap.add_argument("--kbd-after", type=float, default=60, help="segundos tras los que se teclea --kbd")
ap.add_argument("--frames", default=None, help="carpeta para capturas periodicas de la pantalla")
ap.add_argument("--every", type=float, default=10, help="segundos entre capturas")
ap.add_argument("--save-state", default=None, help="al terminar, guardar el estado de la maquina en esta ruta del servidor (/build/states/...)")
ap.add_argument("--restore-state", default=None, help="arrancar desde un estado guardado (/build/states/...)")
a = ap.parse_args()
if a.restore_state:
    _o = json.loads(a.opts)
    _o["initial_state"] = {"url": a.restore_state}
    a.opts = json.dumps(_o)

NOISE = re.compile(r"\[(PCI |IO  |RTC |DMA |PIT |VGA )\]|cpuid: unimplemented")

page_js = r"""
async ([wasm, bz, rd, cmdline, extra]) => {
  const { V86 } = await import('/src/browser/starter.js');
  window.__serial = '';
  // La consola se guarda en la pagina (bufer circular + contador por mensaje) para no
  // inundar el canal con el driver de Playwright si el emulador emite rafagas.
  window.__log = []; window.__logcount = new Map();
  const keep = (kind) => (...args) => {
    const t = args.map(String).join(' ');
    const k = t.replace(/^\d\d:\d\d:\d\d\+\d+ /, '').slice(0, 160);
    window.__logcount.set(k, (window.__logcount.get(k) || 0) + 1);
    if (window.__logcount.get(k) <= 20) {
      window.__log.push('[' + kind + '] ' + t);
      if (window.__log.length > 200000) window.__log.length = 200000;
    }
  };
  console.log = keep('log'); console.warn = keep('warn'); console.error = keep('error');
  const opts = Object.assign({
    wasm_path: wasm,
    memory_size: 512 * 1024 * 1024,
    vga_memory_size: 8 * 1024 * 1024,
    bios: { url: '/bios/seabios.bin' },
    vga_bios: { url: '/bios/vgabios.bin' },
    bzimage: { url: bz },
    initrd: rd ? { url: rd } : undefined,
    cmdline: cmdline,
    screen_container: document.getElementById('sc'),
    autostart: true,
  }, extra);
  const emu = new V86(opts);
  emu.add_listener('serial0-output-byte', b => { window.__serial += String.fromCharCode(b); });
  window.__emu = emu;
  window.__started = false;
  emu.add_listener('emulator-started', () => { window.__started = true; });
  if (extra && extra.jit64_disable) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.jit64_set_disable_mask(extra.jit64_disable));
  }
  if (extra && extra.jit64_stats) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.jit64_set_stats(1));
  }
  if (extra && extra.jit64_cap) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.jit64_set_table_cap(extra.jit64_cap));
  }
  if (extra && extra.ripsamp) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.ripsamp_enable(1));
  }
  if (extra && extra.ophist) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.ophist_enable(1));
  }
  if (extra && extra.jit64_verify) {
    emu.add_listener('emulator-ready', () => emu.v86.cpu.wm.exports.jit64_set_verify(1));
  }
}
"""

t0 = time.time()
with sync_playwright() as p:
    if a.browser_profile:
        # perfil persistente: conserva OPFS (discos persistentes) entre ejecuciones
        b = p.chromium.launch_persistent_context(a.browser_profile, executable_path="/usr/bin/google-chrome",
                                                 viewport={"width": 900, "height": 600})
        pg = b.new_page()
    else:
        b = p.chromium.launch(executable_path="/usr/bin/google-chrome")
        pg = b.new_page(viewport={"width": 900, "height": 600})
    pg.on("crash", lambda *_: print("PAGE CRASH (renderer murio)", flush=True))
    logf = open(a.log_out, "w")
    def on_console(m):
        if not NOISE.search(m.text):
            logf.write(f"{time.time()-t0:7.1f} [{m.type}] {m.text}\n")
    pg.on("pageerror", lambda e: logf.write(f"{time.time()-t0:7.1f} [pageerror] {e}\n"))
    pg.on("crash", lambda: logf.write(f"{time.time()-t0:7.1f} [harness] CHROME: la pestana se ha caido\n"))
    pg.goto("http://localhost:8064/tests/v64/page.html")
    pg.evaluate(page_js, [a.wasm, a.bzimage, (None if a.initrd == 'none' else a.initrd), a.cmdline, json.loads(a.opts)])

    seen_at, last_len, last_change, typed = None, 0, time.time(), False
    import os
    if a.frames:
        os.makedirs(a.frames, exist_ok=True)
    next_frame, nframe = 0.0, 0
    s = ""
    prof_state = [0, None, 0.0]  # 0 pendiente, 1 en curso, 2 hecho
    def poll_profile():
        # --profile N --profile-at T: T segundos despues del marcador (con la carga ya lanzada)
        if not a.profile or prof_state[0] == 2 or seen_at is None:
            return
        if prof_state[0] == 0 and time.time() - seen_at >= a.profile_at:
            cdp = pg.context.new_cdp_session(pg)
            cdp.send("Profiler.enable")
            cdp.send("Profiler.start")
            prof_state[:] = [1, cdp, time.time()]
        elif prof_state[0] == 1 and time.time() - prof_state[2] >= a.profile:
            prof = prof_state[1].send("Profiler.stop")["profile"]
            prof_state[0] = 2
            nodes = {n["id"]: n for n in prof["nodes"]}
            counts = {}
            for sid in prof.get("samples", []):
                cf = nodes[sid]["callFrame"]
                key = cf["functionName"] or "(anon)"
                url = cf["url"].split("/")[-1]
                if key.startswith("wasm-function") and not url.startswith("v86"):
                    key = "JIT-GENERADO"
                else:
                    key += " " + url[:30]
                counts[key] = counts.get(key, 0) + 1
            tot = sum(counts.values()) or 1
            print("PROFILE total muestras", tot)
            for k, v in sorted(counts.items(), key=lambda x: -x[1])[:35]:
                print(f"PROFILE {100.0*v/tot:5.1f}% {k}")
            sys.stdout.flush()
    while time.time() - t0 < a.secs:
        pg.wait_for_timeout(2000)
        poll_profile()
        # Volcado incremental de la consola de la pagina (por si la prueba se interrumpe)
        if time.time() - getattr(a, "_last_dump", 0) > 30:
            a._last_dump = time.time()
            try:
                n0 = getattr(a, "_log_n", 0)
                new = pg.evaluate("n => window.__log.slice(n)", n0)
                a._log_n = n0 + len(new)
                for line in new:
                    if not NOISE.search(line):
                        logf.write(line[:1500] + "\n")
                logf.flush()
            except Exception:
                pass
        if a.frames and time.time() - t0 >= next_frame:
            try:
                pg.screenshot(path=f"{a.frames}/f{nframe:03d}_{int(time.time()-t0):04d}s.png", timeout=20000)
            except Exception as e:
                logf.write(f"{time.time()-t0:7.1f} [harness] captura fallida: {e}\n")
            nframe += 1
            next_frame += a.every
        try:
            s = pg.evaluate("window.__serial")
        except Exception as e:
            logf.write(f"{time.time()-t0:7.1f} [harness] pagina no responde: {e}\n")
            break
        open(a.serial_out, "w").write(s)
        if len(s) != last_len:
            last_len, last_change = len(s), time.time()
        if a.kbd and not getattr(a, "_kbd_done", False) and time.time() - t0 > a.kbd_after:
            pg.evaluate("t => window.__emu.keyboard_send_text(t)", a.kbd + "\n")
            a._kbd_done = True
        if seen_at is None and a.restore_state and a.marker == "RESTAURADO":
            try:
                if pg.evaluate("window.__started"):
                    s += "RESTAURADO"
                    print(f"restaurado y en marcha a los {time.time()-t0:.1f}s", flush=True)
            except Exception:
                pass
        if seen_at is None and a.marker in s:
            seen_at = time.time()
            if a.type:
                pg.evaluate("t => window.__emu.serial0_send(t)", a.type + "\n")
                typed = True
        if seen_at and time.time() - seen_at > a.after:
            break
        if a.ripsamp_on and a.ripsamp_on in s and not getattr(a, "_rs_on", False):
            a._rs_on = True
            pg.evaluate("() => window.__emu.v86.cpu.wm.exports.ripsamp_enable(1)")
            if getattr(a, "ophist_late", False):
                pg.evaluate("() => window.__emu.v86.cpu.wm.exports.ophist_enable(1)")
            try:
                st = pg.evaluate("""() => {const c=__emu.v86.cpu;const p=c.wm.exports.dbg_cpu_text();const m=c.wasm_memory.buffer;const n=new DataView(m).getUint32(p,true);return new TextDecoder().decode(new Uint8Array(m).slice(p+4,p+4+n))}""")
                logf.write("STATS0 " + st.replace("\n", "\nSTATS0 ") + "\n")
            except Exception as e:
                logf.write(f"STATS0 error {e}\n")
            logf.write(f"{time.time()-t0:7.1f} [harness] ripsamp activado\n")
        if a.stop_on and a.stop_on in s:
            pg.wait_for_timeout(1000)
            break
        if "end Kernel panic" in s:
            pg.wait_for_timeout(2000)
            logf.write(f"{time.time()-t0:7.1f} [harness] kernel panic: fin de la prueba\n")
            break
        if "Run /init" in s and getattr(a, "_init_mark", None) is None:
            try:
                a._init_mark = pg.evaluate("window.__log.length")
            except Exception:
                pass
        try:
            mark = getattr(a, "_init_mark", None)
            js = ("m => window.__log.some(l => /TRIPLE FAULT/.test(l)) || window.__log.slice(m).some(l => /reboot via/i.test(l))"
                  if mark is not None else "m => window.__log.some(l => l.includes('TRIPLE FAULT'))")
            if pg.evaluate(js, mark or 0):
                pg.wait_for_timeout(3000)
                logf.write(f"{time.time()-t0:7.1f} [harness] triple fault detectado: fin de la prueba\n")
                break
        except Exception:
            pass
    try:
        for line in pg.evaluate("n => window.__log.slice(n)", getattr(a, "_log_n", 0)):
            if not NOISE.search(line):
                logf.write(line[:1500] + "\n")
        top = pg.evaluate("[...window.__logcount.entries()].sort((a,b)=>b[1]-a[1]).slice(0,15)")
        logf.write("---- mensajes mas repetidos ----\n")
        for k, n in top:
            logf.write(f"{n:9d} x {k}\n")
    except Exception as e:
        logf.write(f"[harness] no se pudo leer la consola: {e}\n")
    try:
        s = pg.evaluate("window.__serial")
        open(a.serial_out, "w").write(s)
        pg.screenshot(path=a.shot, timeout=20000)
        if a.save_state:
            t1 = time.time()
            r = pg.evaluate("""async (url) => {
                const st = await window.__emu.save_state();
                const resp = await fetch(url, { method: 'PUT', body: st });
                return [st.byteLength, resp.status];
            }""", a.save_state)
            print(f"ESTADO guardado en {a.save_state}: {r[0]/1e6:.1f} MB (http {r[1]}) en {time.time()-t1:.1f}s", flush=True)
        if a.eval:
            print("EVAL:", pg.evaluate(a.eval), flush=True)
    except Exception as e:
        logf.write(f"[harness] final: {e}\n")
    logf.close()
    try:
        b.close()
    except Exception:
        pass

el = time.time() - t0
print(f"tiempo={el:.0f}s marcador={'SI' if a.marker in s else 'NO'} t_marcador={(seen_at - t0) if seen_at else -1:.0f}s bytes_serie={len(s)} "
      f"sin_cambios_desde={time.time()-last_change:.0f}s")
print("----- ultimas lineas serie -----")
print("\n".join(s.replace("\r", "").splitlines()[-25:]))
