#!/usr/bin/env python3
"""Measures how much time of the board tricore-sim covers in 10 s on the PC, for two compilers.

    benchmarks/compilers.py --gcc DIR --llvm DIR

Each DIR has the programs of one compiler, such as LED_Blink_XCP_TC375.elf.
Writes compilers.json. Takes about 7 minutes.

Other programs on the PC make the wall time longer. The time that the simulator had
a core of the PC is recorded too. Without other load both are nearly the same.
All runs use one core, because some PCs have fast and slow ones.

Requirements: None
Plans: None
"""
import argparse
import json
import os
import resource
import statistics
import subprocess
import time
from datetime import date
from pathlib import Path

HERE = Path(__file__).resolve().parent
SIM = HERE.parent / "target/release/tricore-sim"
WALL = 10.0  # seconds on the PC
REPEAT = 3
PROGRAMS = ["LED_Blink_XCP", "Full_Board_Demo", "SwitchPwmXCP_FreeRTOS",
            "Hello_World", "Multicore_Blink", "heartbeat"]


def run(sim, elf, board):
    """Simulates some seconds of the board. Returns the wall time, the CPU time of the PC and the instructions."""
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    start = time.perf_counter()
    done = subprocess.run([sim, "run", elf, "--time", f"{round(board * 1e6)}us", "--can-rate", "500k",
                           "--pace", "fast", "--json"],
                          check=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
    seconds = time.perf_counter() - start
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    result = json.loads(done.stdout)
    # FreeRTOS changes tasks with system calls, class 6.
    traps = [t["name"] for t in result["traps"] if t["class"] != 6]
    if result["stop"] != "time limit" or traps:
        raise SystemExit(f"{elf}: {result['stop']}, traps: {traps}")
    return seconds, cpu, sum(core["instructions"] for core in result["cores"])


def length(sim, elf):
    """The seconds of the board that take about WALL."""
    board = 0.01
    while (seconds := run(sim, elf, board)[0]) < 0.5:
        board *= 4
    return board * WALL / seconds


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--gcc", type=Path, required=True)
    p.add_argument("--llvm", type=Path, required=True)
    p.add_argument("--simulator", type=Path, default=SIM)
    p.add_argument("--output", type=Path, default=HERE / "compilers.json")
    p.add_argument("--core", type=int, default=0, help="of the PC, for all runs")
    o = p.parse_args()
    os.sched_setaffinity(0, {o.core})  # the simulator inherits it
    programs = {}
    for name in PROGRAMS:
        elfs = {c: getattr(o, c) / f"{name}_TC375.elf" for c in ("gcc", "llvm")}
        boards = {c: length(o.simulator, elf) for c, elf in elfs.items()}
        runs = {c: [] for c in elfs}
        for turn in range(REPEAT):
            # In turns, so that other load on the PC hits both.
            for c in sorted(elfs, reverse=turn % 2 == 1):
                seconds, cpu, instructions = run(o.simulator, elfs[c], boards[c])
                runs[c].append({"simulated": boards[c], "wall": seconds, "cpu": cpu,
                                "instructions_per_board_second": instructions / boards[c],
                                "load": os.getloadavg()[0]})
        programs[name] = {c: {"runs": r} for c, r in runs.items()}
        for c, r in runs.items():
            for clock in ("wall", "cpu"):
                # The seconds of the board in WALL seconds.
                covered = [x["simulated"] * WALL / x[clock] for x in r]
                programs[name][c][clock] = {"best": max(covered), "median": statistics.median(covered)}
        g, l = programs[name]["gcc"], programs[name]["llvm"]
        print(name, *(f"{clock} {key}: gcc {g[clock][key]:.3f} llvm {l[clock][key]:.3f} "
                      f"({(l[clock][key] / g[clock][key] - 1) * 100:+.1f} %)"
                      for clock in ("wall", "cpu") for key in ("best", "median")), sep="\n  ", flush=True)
    cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "")
    o.output.write_text(json.dumps({"date": date.today().isoformat(), "cpu": cpu, "core": o.core, "wall": WALL,
                                    "programs": programs}, indent=2) + "\n")


if __name__ == "__main__":
    main()
