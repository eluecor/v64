"""Arranca v64 en Chrome sin ventana, captura serie + consola + pantalla.

Uso: python3 run.py <wasm> <imagen_hda> [segundos] [captura.png]
Sirve el repo en http://localhost:8064 (lanzado aparte).
"""
import sys, json
from playwright.sync_api import sync_playwright

wasm, hda = sys.argv[1], sys.argv[2]
secs = float(sys.argv[3]) if len(sys.argv) > 3 else 8
shot = sys.argv[4] if len(sys.argv) > 4 else "/home/claude/v64tests/shot.png"

page_js = """
async ([wasm, hda]) => {
  const { V86 } = await import('/src/browser/starter.js');
  window.__serial = '';
  const emu = new V86({
    wasm_path: wasm,
    memory_size: 64 * 1024 * 1024,
    vga_memory_size: 8 * 1024 * 1024,
    bios: { url: '/bios/seabios.bin' },
    vga_bios: { url: '/bios/vgabios.bin' },
    hda: { url: hda },
    screen_container: document.getElementById('sc'),
    autostart: true,
  });
  emu.add_listener('serial0-output-byte', b => { window.__serial += String.fromCharCode(b); });
  window.__emu = emu;
}
"""

with sync_playwright() as p:
    b = p.chromium.launch(executable_path="/usr/bin/google-chrome")
    pg = b.new_page(viewport={"width": 900, "height": 600})
    logs = []
    pg.on("console", lambda m: logs.append(f"[{m.type}] {m.text}"))
    pg.on("pageerror", lambda e: logs.append(f"[pageerror] {e}"))
    pg.goto("http://localhost:8064/tests/v64/page.html")
    pg.evaluate(page_js, [wasm, hda])
    pg.wait_for_timeout(int(secs * 1000))
    serial = pg.evaluate("window.__serial")
    pg.screenshot(path=shot)
    b.close()

print("===== SERIE =====")
print(serial)
print("===== CONSOLA (ultimas 40) =====")
for l in logs:
    print(l[:300])
