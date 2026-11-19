#!/usr/bin/env python3
"""Measure process CPU and RSS using ps, without elevated privileges."""
import argparse
import subprocess
import time


def processes(pids=None):
    cmd = ["ps", "-axo" if pids is None else "-o", "pid=,time=,rss=,command="]
    if pids is not None:
        cmd += ["-p", ",".join(map(str, pids))]
    try:
        result = subprocess.run(cmd, capture_output=True, text=True, check=False)
    except OSError as error:
        raise SystemExit(f"cannot run ps: {error}") from error
    rows = {}
    for line in result.stdout.splitlines():
        pid, elapsed, rss, command = line.split(None, 3)
        days, sep, clock = elapsed.partition("-")
        seconds = int(days) * 86400 if sep else 0.0
        for index, part in enumerate((clock if sep else days).split(":")):
            seconds += float(part) * 60 ** (len((clock if sep else days).split(":")) - 1 - index)
        rows[int(pid)] = (seconds, int(rss), command)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pids", nargs="*", type=int)
    parser.add_argument("--app", action="store_true", help="find Polterware app and core processes")
    parser.add_argument("--seconds", type=float, default=60)
    args = parser.parse_args()
    if args.seconds <= 0 or (not args.pids and not args.app):
        parser.error("provide PIDs or --app and a positive --seconds")
    pids = set(args.pids)
    if args.app:
        for pid, (_, _, command) in processes().items():
            executable = command.split()[0]
            if executable.endswith("/Polterware.app/Contents/MacOS/Polterware") or (executable.endswith("/polterware") and " serve" in command):
                pids.add(pid)
    if not pids:
        parser.error("no matching processes found")
    before = processes(sorted(pids))
    start = time.monotonic()
    time.sleep(args.seconds)
    after = processes(sorted(pids))
    elapsed = time.monotonic() - start
    for pid in sorted(pids):
        if pid not in before or pid not in after:
            print(f"{pid}: process unavailable in one of the snapshots")
            continue
        cpu = after[pid][0] - before[pid][0]
        print(f"{pid:>6} {after[pid][2]}: {cpu:.2f}s CPU / {elapsed:.2f}s = {100 * cpu / elapsed:.2f}%, RSS {after[pid][1] / 1024:.1f} MiB")


if __name__ == "__main__":
    main()
