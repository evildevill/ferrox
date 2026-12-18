#!/usr/bin/env python3
"""Measures how a program opens a folder: time to settle, CPU, memory and threads.

Usage:
    bench/measure.py SECONDS LABEL -- COMMAND [ARGS...]

Example, the comparison in the README (run each line twice: the first run warms the caches):
    bench/measure.py 8 "ferrox /usr/bin"   -- target/release/ferrox /usr/bin
    bench/measure.py 8 "nautilus /usr/bin" -- nautilus /usr/bin

The program is started, sampled from /proc every 50 ms for SECONDS, then asked to quit.

settle   seconds from launch until the last moment it used more than 20% of a core
cpu      CPU seconds it used in total
rss/pss  resident memory; PSS splits shared libraries fairly between the processes using them
own      anonymous memory: what the program itself allocated, without libraries and drivers
idle     CPU use over the last 4 seconds, when nothing should be happening
threads  threads at the end

Keep the mouse away from the window while it runs: hovering makes any app redraw.
For Nautilus, quit any running instance first (`nautilus -q`), or the new one hands the folder
to it and exits.
"""
import os
import subprocess
import sys
import time

HZ = os.sysconf("SC_CLK_TCK")


def cpu(pid):
    f = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return (int(f[11]) + int(f[12])) / HZ


def mem(pid):
    d = {}
    for line in open(f"/proc/{pid}/smaps_rollup"):
        k, *v = line.split()
        if k in ("Rss:", "Pss:", "Anonymous:"):
            d[k[:-1]] = int(v[0]) / 1024
    return d


def main():
    if "--" not in sys.argv or len(sys.argv) < 5:
        sys.exit(__doc__)
    secs, label = float(sys.argv[1]), sys.argv[2]
    cmd = sys.argv[sys.argv.index("--") + 1 :]
    t0 = time.monotonic()
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    samples, peak, last_busy = [], 0.0, t0
    while time.monotonic() - t0 < secs and p.poll() is None:
        time.sleep(0.05)
        try:
            c, m = cpu(p.pid), mem(p.pid)
        except (OSError, ValueError):
            continue
        now = time.monotonic()
        if samples and c - samples[-1][1] > 0.01:
            last_busy = now
        samples.append((now, c, m))
        peak = max(peak, m["Rss"])
    if not samples:
        sys.exit("the program exited before it could be measured")
    end = samples[-1]
    idle = [s for s in samples if s[0] >= end[0] - 4.0]
    idle_cpu = (idle[-1][1] - idle[0][1]) / max(idle[-1][0] - idle[0][0], 1e-9) * 100
    threads = len(os.listdir(f"/proc/{p.pid}/task")) if p.poll() is None else 0
    m = end[2]
    print(
        f"{label:28} settle {last_busy - t0:5.2f}s  cpu {end[1]:5.2f}s  rss {m['Rss']:6.1f} MB "
        f"(peak {peak:6.1f})  pss {m['Pss']:6.1f} MB  own {m['Anonymous']:5.1f} MB  "
        f"idle {idle_cpu:4.1f}%  threads {threads}"
    )
    p.terminate()
    try:
        p.wait(5)
    except subprocess.TimeoutExpired:
        p.kill()


if __name__ == "__main__":
    main()
