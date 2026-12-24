#!/usr/bin/env python3
"""Times the sorta command on made-up files, so the numbers can be repeated.

    cargo build --release -p sorta-cli
    python3 scripts/benchmark.py target/release/sorta

Everything happens in a temporary folder with its own SORTA_DIR, so your files and settings aren't
touched. Each number is the median of several runs with the files already in the system's cache.
"""

import json
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

RUNS = 5
FILES = 10_000
PAIRS = 120
SIZE = 8 * 1024 * 1024
ENDINGS = "jpg png pdf docx txt zip mp4 mp3 dmg csv".split()
RULES = """top_rule_wins: true
rules:
  - folder: Images
    keywords: [.jpg, .png]
  - folder: Documents
    keywords: [.pdf, .docx, .txt, .csv]
  - folder: Archives
    keywords: [.zip, .dmg]
  - folder: Media
    keywords: [.mp4, .mp3]
"""


def mixed(folder):
    os.makedirs(os.path.join(folder, ".sorta"))
    with open(os.path.join(folder, ".sorta", "config"), "w") as file:
        file.write(RULES)
    pick = random.Random(1)
    for number in range(FILES):
        with open(os.path.join(folder, f"file {number}.{pick.choice(ENDINGS)}"), "wb") as file:
            file.write(f"{number}\n".encode() * pick.choice([20, 400, 800, 4000]))


def copies(folder):
    os.makedirs(folder)
    pick = random.Random(2)
    for number in range(PAIRS):
        block = pick.randbytes(SIZE)
        for side in "ab":
            with open(os.path.join(folder, f"{side}{number}.bin"), "wb") as file:
                file.write(block)


def run(sorta, data, *args):
    """Seconds and peak memory in MB of one run."""
    start = time.perf_counter()
    process = subprocess.Popen([sorta, *args], stdout=subprocess.DEVNULL, env={**os.environ, "SORTA_DIR": data})
    _, status, usage = os.wait4(process.pid, 0)
    seconds = time.perf_counter() - start
    process.returncode = os.waitstatus_to_exitcode(status)
    if process.returncode:
        sys.exit(f"sorta {' '.join(args)} failed")
    return seconds, usage.ru_maxrss / (1 << 20 if sys.platform == "darwin" else 1 << 10)


def report(name, results):
    seconds, memory = zip(*results)
    print(f"{name}: {statistics.median(seconds):.3f} s, {statistics.median(memory):.0f} MB peak memory "
          f"(times: {', '.join(f'{one:.3f}' for one in seconds)})")


def computer():
    name = platform.platform()
    if sys.platform == "darwin":
        keys = ["hw.model", "machdep.cpu.brand_string", "hw.ncpu", "hw.memsize"]
        model, chip, cores, memory = subprocess.check_output(["sysctl", "-n", *keys], text=True).splitlines()
        name += f", {model}, {chip}, {cores} cores, {int(memory) >> 30} GB"
    return name


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sorta = os.path.abspath(sys.argv[1])
    with tempfile.TemporaryDirectory() as temp:
        files, pairs = os.path.join(temp, "files"), os.path.join(temp, "pairs")
        mixed(files)
        copies(pairs)
        data = os.path.join(temp, "data")

        print(computer())
        print(json.dumps(subprocess.check_output([sorta, "--version"], text=True).strip()))
        run(sorta, data, "--version")
        report("Start", [run(sorta, data, "--version") for _ in range(RUNS)])
        run(sorta, data, "sort", files, "--json")
        report(f"Preview of {FILES:,} files", [run(sorta, data, "sort", files, "--json") for _ in range(RUNS)])

        sorting, undoing = [], []
        for number in range(RUNS):
            one, own = os.path.join(temp, f"sort{number}"), os.path.join(temp, f"data{number}")
            shutil.copytree(files, one)
            os.sync()
            sorting.append(run(sorta, own, "sort", one, "--yes"))
            os.sync()
            undoing.append(run(sorta, own, "undo", one, "--yes"))
            shutil.rmtree(one)
        report(f"Sort {FILES:,} files", sorting)
        report("Undo it", undoing)

        total = 2 * PAIRS * SIZE / 1e9
        find = ["do", pairs, "--extra-copy", "--trash", "--dry-run", "--json"]
        # A fresh data folder each time, so no run goes by what the one before read.
        run(sorta, os.path.join(temp, "warm"), *find)
        report(f"Find {PAIRS} copies in {total:.1f} GB",
               [run(sorta, os.path.join(temp, f"find{number}"), *find) for number in range(RUNS)])


if __name__ == "__main__":
    main()
