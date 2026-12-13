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
ap.add_argument("--frames", default=None, help="carpeta para capturas periodicas de la pantalla")
ap.add_argument("--every", type=float, default=10, help="segundos entre capturas")
a = ap.parse_args()

NOISE = re.compile(r"\[(PCI |IO  |RTC |DMA |PIT |VGA |PS2 )\]|cpuid: unimplemented")

page_js = """
async ([wasm, bz, rd, cmdline, extra]) => {
  const { V86 } = await import('/src/browser/starter.js');
  window.__serial = '';
  const opts = Object.assign({
    wasm_path: wasm,
    memory_size: 512 * 1024 * 1024,
    vga_memory_size: 8 * 1024 * 1024,
    bios: { url: '/bios/seabios.bin' },
    vga_bios: { url: '/bios/vgabios.bin' },
    bzimage: { url: bz },
    initrd: { url: rd },
    cmdline: cmdline,
    screen_container: document.getElementById('sc'),
    autostart: true,
  }, extra);
  const emu = new V86(opts);
  emu.add_listener('serial0-output-byte', b => { window.__serial += String.fromCharCode(b); });
  window.__emu = emu;
}
"""

t0 = time.time()
with sync_playwright() as p:
    b = p.chromium.launch(executable_path="/usr/bin/google-chrome")
    pg = b.new_page(viewport={"width": 900, "height": 600})
    logf = open(a.log_out, "w")
    def on_console(m):
        if not NOISE.search(m.text):
            logf.write(f"{time.time()-t0:7.1f} [{m.type}] {m.text}\n")
    pg.on("console", on_console)
    pg.on("pageerror", lambda e: logf.write(f"{time.time()-t0:7.1f} [pageerror] {e}\n"))
    pg.goto("http://localhost:8064/tests/v64/page.html")
    pg.evaluate(page_js, [a.wasm, a.bzimage, a.initrd, a.cmdline, json.loads(a.opts)])

    seen_at, last_len, last_change, typed = None, 0, time.time(), False
    import os
    if a.frames:
        os.makedirs(a.frames, exist_ok=True)
    next_frame, nframe = 0.0, 0
    while time.time() - t0 < a.secs:
        pg.wait_for_timeout(2000)
        if a.frames and time.time() - t0 >= next_frame:
            pg.screenshot(path=f"{a.frames}/f{nframe:03d}_{int(time.time()-t0):04d}s.png")
            nframe += 1
            next_frame += a.every
        s = pg.evaluate("window.__serial")
        open(a.serial_out, "w").write(s)
        if len(s) != last_len:
            last_len, last_change = len(s), time.time()
        if seen_at is None and a.marker in s:
            seen_at = time.time()
            if a.type:
                pg.evaluate("t => window.__emu.serial0_send(t)", a.type + "\n")
                typed = True
        if seen_at and time.time() - seen_at > a.after:
            break
    s = pg.evaluate("window.__serial")
    open(a.serial_out, "w").write(s)
    try:
        pg.screenshot(path=a.shot)
    except Exception:
        pass
    logf.close()
    b.close()

el = time.time() - t0
print(f"tiempo={el:.0f}s marcador={'SI' if a.marker in s else 'NO'} bytes_serie={len(s)} "
      f"sin_cambios_desde={time.time()-last_change:.0f}s")
print("----- ultimas lineas serie -----")
print("\n".join(s.replace("\r", "").splitlines()[-25:]))
