"""Compare fresh release processes on Windows and Linux. See tools/README.md."""

import argparse
import json
import os
from pathlib import Path
import platform
import shutil
from statistics import median
import subprocess
import sys
import tempfile
import time


def build(directory, name):
    cmd = ["cargo", "build", "--release", "--locked", "-p", "au-library", "--example", "allocator",
           "--message-format=json-render-diagnostics"]
    if name == "mimalloc":
        cmd.extend(["--features", "bench-mimalloc"])
    output = subprocess.check_output(cmd)
    for line in output.splitlines():
        obj = json.loads(line)
        if obj.get("executable") and obj["target"]["name"] == "allocator":
            src = Path(obj["executable"])
            return shutil.copy2(src, directory / (name + src.suffix))
    raise RuntimeError("Cargo did not report the example executable")


def windows_peak(process):
    import ctypes as c
    from ctypes import wintypes as w

    class Counters(c.Structure):
        # PROCESS_MEMORY_COUNTERS, including its seven trailing SIZE_T fields.
        _fields_ = [("cb", w.DWORD), ("faults", w.DWORD), ("peak", c.c_size_t),
                    ("rest", c.c_size_t * 7)]

    kernel = c.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.restype = w.HANDLE
    handle = kernel.OpenProcess(0x1010, False, process.pid)  # QUERY_LIMITED_INFORMATION | VM_READ
    if not handle:
        raise c.WinError(c.get_last_error())
    try:
        counters = Counters()
        counters.cb = c.sizeof(counters)
        peak = 0
        while process.poll() is None:
            if kernel.K32GetProcessMemoryInfo(w.HANDLE(handle), c.byref(counters), counters.cb):
                peak = max(peak, counters.peak)
            elif process.poll() is None:
                raise c.WinError(c.get_last_error())
            time.sleep(0.02)
        return peak
    finally:
        kernel.CloseHandle(w.HANDLE(handle))


def linux_peak(process):
    status = Path(f"/proc/{process.pid}/status")
    peak = 0
    while process.poll() is None:
        try:
            for line in status.read_bytes().splitlines():
                if line.startswith(b"VmHWM:"):
                    peak = max(peak, int(line.split()[1]) * 1024)
                    break
        except (ProcessLookupError, FileNotFoundError):
            break
        time.sleep(0.02)
    return peak


def measure(exe):
    # The child writes one short line at exit. Exclude Cargo and the driver from peak memory.
    with subprocess.Popen([exe], stdout=subprocess.PIPE) as process:
        peak = windows_peak(process) if os.name == "nt" else linux_peak(process)
        output, _ = process.communicate()
        if process.returncode:
            raise subprocess.CalledProcessError(process.returncode, exe)
    if not peak:
        raise RuntimeError("No peak memory sample")
    result = json.loads(output)
    if result.pop("allocator") != exe.stem:
        raise RuntimeError("Allocator does not match the requested build")
    result["peak_mib"] = peak / 2**20
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pairs", type=int, default=6)
    args = parser.parse_args()
    if args.pairs < 1 or sys.platform not in ("win32", "linux"):
        parser.error("Use at least one pair on Windows or Linux")
    print(platform.system(), platform.release(), platform.machine(), *platform.libc_ver())
    scratch = None
    if os.name == "nt" and "CARGO_TARGET_DIR" in os.environ:
        scratch = Path(os.environ["CARGO_TARGET_DIR"]).parent / "au-tmp"
        scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="allocator-", dir=scratch) as tmp:
        os.environ.update(TMP=tmp, TEMP=tmp, TMPDIR=tmp)
        names = ("system", "mimalloc")
        binaries = {name: build(Path(tmp), name) for name in names}
        results = {name: [] for name in names}
        for pair in range(args.pairs):
            for name in names[::1 if pair % 2 == 0 else -1]:
                row = measure(binaries[name])
                results[name].append(row)
                print(json.dumps(dict(pair=pair + 1, allocator=name, **row)), flush=True)
    for name, rows in results.items():
        summary = {k: round(median(r[k] for r in rows), 3) for k in rows[0]}
        print(name, "medians", json.dumps(summary))


if __name__ == "__main__":
    main()
