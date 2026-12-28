"""Measure resident processes in isolated Rune sessions. Run from the repository root."""
import argparse
import ctypes
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile


def summary(data):
    rows = data["sample_us"]
    def quantiles(key):
        ordered = sorted(row[key] for row in rows)
        return {"median": statistics.median(ordered),
                "p90": ordered[math.ceil(0.90 * len(rows))-1],
                "p95": ordered[math.ceil(0.95 * len(rows))-1]}

    return {"input_sha256": data["input_sha256"], "first_frame_us": data["first_frame_us"], "n": len(rows),
            "peak_kib": data.get("win_peak_kib") or max((r["peak_kib"] or 0) for r in rows),
            "stats": {key: quantiles(key) for key in rows[0]
                      if key != "peak_kib" and all(row[key] is not None for row in rows)}}


def windows_peak(proc):
    from ctypes import wintypes
    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD),
                    ("peak", ctypes.c_size_t), ("working", ctypes.c_size_t),
                    ("other", ctypes.c_size_t * 6)]
    data = Counters()
    data.cb = ctypes.sizeof(data)
    if not ctypes.windll.psapi.GetProcessMemoryInfo(
            wintypes.HANDLE(int(proc._handle)), ctypes.byref(data), data.cb):
        raise ctypes.WinError()
    return data.peak // 1024


def probe(exe, output, iterations, sizes=(0, 200, 1000, 5000)):
    output.mkdir(parents=True, exist_ok=False)
    report = {}
    for count in sizes:
        env = dict(os.environ, RDGEN_BENCH_CHILDREN=str(count), RDGEN_SAMPLES=str(iterations))
        with tempfile.TemporaryDirectory() as work, (output / f"{count}.log").open("wb") as log:
            with subprocess.Popen([exe, "--ignored", "rune_session", "--nocapture"],
                                  stdout=log, stderr=subprocess.STDOUT, cwd=work, env=env) as proc:
                peak = 0
                while True:
                    try:
                        proc.wait(timeout=0.1)
                        break
                    except subprocess.TimeoutExpired:
                        if os.name == "nt" and proc.poll() is None:
                            peak = max(peak, windows_peak(proc))
        text = (output / f"{count}.log").read_text(encoding="utf-8", errors="replace")
        if proc.returncode:
            raise RuntimeError(text[-3000:])
        item, = [json.loads(row.removeprefix("RDGEN_TIMING ")) for row in text.splitlines()
                 if row.startswith("RDGEN_TIMING ")]
        if len(item["sample_us"]) != iterations or item["extra_children"] != count:
            raise RuntimeError("Unexpected sample count or fixture size")
        item["win_peak_kib"] = peak
        report[count] = summary(item)
        (output / f"{count}.json").write_text(json.dumps(item, indent=2))
        print(count, report[count], flush=True)
    (output / "summary.json").write_text(json.dumps(report, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--bench", type=Path, required=True)
    parser.add_argument("--samples", type=int, default=20)
    args = parser.parse_args()
    if args.bench:
        probe(args.bench.resolve(), args.destination / "performance", args.samples)


if __name__ == "__main__":
    main()
