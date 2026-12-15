#!/usr/bin/env python3
"""Servidor HTTP estatico con soporte de peticiones Range (para discos asincronos de v64).

Uso: python3 tests/v64/serve.py [puerto]   (sirve la raiz del repositorio)
"""
import os
import re
import sys
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


class RangeHandler(SimpleHTTPRequestHandler):
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=ROOT, **kw)

    def log_message(self, fmt, *args):
        pass

    def end_headers(self):
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def do_PUT(self):
        # Solo para guardar estados de la maquina en build/states/
        path = self.translate_path(self.path)
        states = os.path.join(ROOT, "build", "states")
        if not os.path.abspath(path).startswith(states + os.sep):
            self.send_error(403)
            return
        os.makedirs(states, exist_ok=True)
        n = int(self.headers.get("Content-Length", "0"))
        with open(path + ".tmp", "wb") as f:
            while n > 0:
                buf = self.rfile.read(min(n, 1 << 20))
                if not buf:
                    break
                f.write(buf)
                n -= len(buf)
        os.replace(path + ".tmp", path)
        self.send_response(201)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def send_head(self):
        rng = self.headers.get("Range")
        path = self.translate_path(self.path)
        if not rng or not os.path.isfile(path):
            return super().send_head()
        m = re.match(r"bytes=(\d+)-(\d*)$", rng.strip())
        if not m:
            return super().send_head()
        size = os.path.getsize(path)
        start = int(m.group(1))
        end = int(m.group(2)) if m.group(2) else size - 1
        end = min(end, size - 1)
        if start > end:
            self.send_error(416)
            return None
        f = open(path, "rb")
        f.seek(start)
        self.send_response(206)
        self.send_header("Content-Type", self.guess_type(path))
        self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.send_header("Content-Length", str(end - start + 1))
        self.end_headers()
        self._range_left = end - start + 1
        return f

    def copyfile(self, source, outputfile):
        left = getattr(self, "_range_left", None)
        if left is None:
            return super().copyfile(source, outputfile)
        while left > 0:
            buf = source.read(min(left, 1 << 20))
            if not buf:
                break
            outputfile.write(buf)
            left -= len(buf)
        self._range_left = None


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8064
    ThreadingHTTPServer(("", port), RangeHandler).serve_forever()
