"""Serves dist/ without any special header, packed with Brotli like a real server would.

  python serve.py [--port 8092] [--mbit 20]     --mbit: no faster than this, for all connections together
"""
import argparse
import http.server
import mimetypes
import subprocess
import threading
import time
from pathlib import Path

DIST = Path(__file__).resolve().parent / "dist"
TYPES = {".wasm": "application/wasm", ".js": "text/javascript", ".html": "text/html; charset=utf-8", ".jpg": "image/jpeg"}


def packed(file):
    small = file.with_name(file.name + ".br")
    # brotli gives the new file the time of the old one, but only in whole seconds.
    if not small.exists() or int(small.stat().st_mtime) < int(file.stat().st_mtime):
        subprocess.run(["brotli", "-q", "11", "-f", "-k", "-o", str(small), str(file)], check=True)
    return small


class Pipe:
    """One bucket for everybody, because a phone has one connection."""

    def __init__(self, mbit):
        self.rate, self.free_at, self.lock = mbit * 125_000, 0.0, threading.Lock()

    def wait(self, size):
        if not self.rate:
            return
        with self.lock:
            now = time.monotonic()
            self.free_at = max(self.free_at, now) + size / self.rate
            pause = self.free_at - now
        time.sleep(pause)


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True  # else Windows holds back every small packet for up to 0.2 s

    def do_GET(self):
        name = self.path.split("?")[0].lstrip("/") or "index.html"
        file = (DIST / name).resolve()
        if DIST not in file.parents or not file.is_file():
            self.send_error(404)
            return
        small = file.suffix in (".wasm", ".js", ".html") and "br" in self.headers.get("Accept-Encoding", "")
        body = (packed(file) if small else file).read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", TYPES.get(file.suffix) or mimetypes.guess_type(name)[0] or "application/octet-stream")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        if small:
            self.send_header("Content-Encoding", "br")
        self.end_headers()
        for at in range(0, len(body), 16_384):
            part = body[at : at + 16_384]
            self.server.pipe.wait(len(part))
            self.wfile.write(part)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("--port", type=int, default=8092)
    args.add_argument("--mbit", type=float, default=0)
    args = args.parse_args()
    total = 0
    for file in sorted(DIST.iterdir()):
        if file.suffix in (".wasm", ".js", ".html"):
            size = packed(file).stat().st_size
            total += size
            print(f"{file.name:24} {file.stat().st_size / 1e6:7.2f} MB  as Brotli {size / 1e6:6.2f} MB")
    print(f"{'together':24} {'':10}  as Brotli {total / 1e6:6.2f} MB", flush=True)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    server.pipe = Pipe(args.mbit)
    print(f"http://localhost:{args.port}/", flush=True)
    server.serve_forever()
