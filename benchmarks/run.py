#!/usr/bin/env python3
"""Measures tricore-sim and QEMU, and writes results.json and docs/benchmarks.html.

    cargo build --release -p tricore-cli && cargo build --release -p sim-mcu --example benchmark
    QEMU=/path/to/qemu-system-tricore benchmarks/run.py

`benchmarks/run.py page` only writes the page again, from results.json.

Requirements: None
Plans: 36@plans/20270101_173157_benchmarks-and-style.md
"""
import html
import json
import os
import platform
import socket
import statistics
import subprocess
import sys
import time
from datetime import date
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOP = HERE.parent
ELF = HERE / "firmware/elf"
RESULTS = HERE / "results.json"
PAGE = TOP / "docs/benchmarks.html"
SIM = TOP / "target/release/tricore-sim"
LIBRARY = TOP / "target/release/examples/benchmark"
QEMU = os.environ.get("QEMU", "qemu-system-tricore")
QEMU_BOARD = ["-M", "tricore_testboard", "-cpu", "tc37x", "-display", "none",
              "-monitor", "none", "-serial", "none"]

REPEAT = 5
CPU_HZ = 300e6
PAD_READS = 5_000_000  # rounds of the pad programs
GDB_BLOCKS = 80
GDB_ROUNDS = 300  # packets in a block
KERNELS = {
    "integer": ("Integer arithmetic", "shifts, xor and multiply-add in registers"),
    "branches": ("Branches", "insertion sort of 64 words"),
    "memory": ("Memory", "a load and a store for each of 1024 words"),
    "calls": ("Calls", "recursive Fibonacci; each call saves 16 words"),
    "float": ("Floating point", "single precision multiply and add"),
}
# Programs for the TC375, and the worst case: a program that polls.
PROGRAMS = {
    "Hello_World": "blinks from a timer and reads a button",
    "Multicore_Blink": "three CPUs, a timer each",
    "ADC_Pot": "converts the potentiometer",
    "GTM_PWM_Pot": "PWM of 1 kHz",
    "Buttons_Pot_CAN": "CAN frame every 10 ms, and XCP",
    "LED_Blink_XCP": "CAN frames and XCP",
    "SMU_Alarm": "blinks, alarm on a button",
    "Watchdog_Reset": "serves the watchdog",
    "Full_Board_Demo": "all three CPUs, ADC, PWM, I2C, CAN and XCP",
    "heartbeat": "CPUs that poll a timer and never wait",
}


def sim(elf):
    """Runs a program to its end. Returns its instructions, seconds and result."""
    return json.loads(subprocess.check_output([LIBRARY, elf], timeout=60))


def qemu(elf):
    """Returns the seconds from the start of QEMU to its end, and the result of the program."""
    start = time.perf_counter()
    done = subprocess.run([QEMU, *QEMU_BOARD, "-kernel", elf], timeout=60,
                          stderr=subprocess.PIPE, text=True)
    seconds = time.perf_counter() - start
    if done.stderr:
        sys.exit(f"QEMU: {done.stderr}")
    return seconds, done.returncode


def summary(seconds):
    return {"best": min(seconds), "median": statistics.median(seconds)}


def kernels():
    """Runs both in turns, so that other load on the PC hits both."""
    names = [*KERNELS, "pad"]
    ours, theirs, instructions = ({name: [] for name in names} for _ in range(3))
    starts = []
    for _ in range(REPEAT):
        starts.append(qemu(ELF / "empty.elf")[0])
        for name in names:
            pad = name == "pad"
            run = sim(ELF / ("pad_tc375.elf" if pad else f"{name}.elf"))
            seconds, result = qemu(ELF / ("pad_qemu.elf" if pad else f"{name}.elf"))
            if result != run["result"] & 127:
                sys.exit(f"{name}: tricore-sim has {run['result'] & 127}, QEMU has {result}")
            ours[name].append(run["seconds"])
            theirs[name].append(seconds)
            instructions[name] = run["instructions"]
    start = min(starts)
    return {name: {
        "instructions": instructions[name],
        "sim": summary(ours[name]),
        "qemu": summary([s - start for s in theirs[name]]),
    } for name in names}, start


# Purpose: Find the program for the TC375 in the web page, or where the build of the examples writes it.
# Requirements: None
# Plans: 38@plans/20270101_181748_examples-per-board-build.md
def program(name):
    found = [*TOP.glob(f"docs/wasm/programs/TC375/{name}.elf"),
             *TOP.glob(f"examples/shared/*/{name}/{name}_TC375.elf"),
             *TOP.glob(f"examples/KIT_A2G_TC375_LITE/*/{name}/{name}_TC375.elf")]
    if not found:
        sys.exit(f"{name}_TC375.elf is missing: build it with make -C examples {name}")
    return found[0]


def program_speeds():
    """Seconds of the PC for a second of the board, without the start of tricore-sim."""
    def run(elf, ms):
        start = time.perf_counter()
        subprocess.run([SIM, "run", elf, "--time", f"{ms}ms", "--can-rate", "500k",
                        "--pace", "fast"], check=True, timeout=120, stdout=subprocess.DEVNULL)
        return time.perf_counter() - start

    speeds = {}
    for name in PROGRAMS:
        elf = program(name)
        # After 100 ms every program has started. The run gets longer until the start of
        # tricore-sim, which takes a little more or less each time, no longer matters.
        short = min(run(elf, 100) for _ in range(5))
        ms = 100
        while run(elf, 100 + ms) - short < 0.3:
            ms *= 4
        long = min(run(elf, 100 + ms) for _ in range(3))
        speeds[name] = {"board_ms": ms, "seconds_per_second": (long - short) / ms * 1000}
    return speeds


class Gdb:
    """The few packets of the GDB remote protocol that the measurement needs."""

    def __init__(self, command, port):
        self.server = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(100):
            try:
                self.socket = socket.create_connection(("127.0.0.1", port))
                break
            except ConnectionRefusedError:
                time.sleep(0.05)
        else:
            self.server.kill()
            sys.exit(f"no GDB server: {command}")
        self.socket.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.socket.settimeout(5)
        self.data = b""
        self.ask("qSupported")
        self.ask("?")

    def ask(self, text):
        body = text.encode()
        self.socket.sendall(b"$%s#%02x" % (body, sum(body) % 256))
        while True:
            start = self.data.find(b"$")
            end = self.data.find(b"#", start)
            if start >= 0 and 0 <= end <= len(self.data) - 3:
                answer, self.data = self.data[start + 1:end], self.data[end + 3:]
                self.socket.sendall(b"+")
                return answer.decode("latin-1")
            more = self.socket.recv(4096)
            if not more:
                sys.exit("the GDB server closed the connection")
            self.data += more

    def measure(self, packet, good):
        start = time.perf_counter()
        for _ in range(GDB_ROUNDS):
            answer = self.ask(packet)
            if not good(answer):
                sys.exit(f"GDB server: {packet} gives {answer}")
        return (time.perf_counter() - start) / GDB_ROUNDS * 1e9

    def close(self):
        self.socket.close()
        self.server.terminate()
        self.server.wait()


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def gdb():
    """Many short blocks in turns. The PC often moves one of the two programs to another core or
    lets it wait, which takes longer than the work. The fastest block has the least of that."""
    def step(server):
        return server.measure("s", lambda a: a[:1] in "ST")

    def read(server, register):
        return server.measure(f"m{register:x},4", lambda a: len(a) == 8)

    port = free_port()
    ours = Gdb([SIM, "gdb", ELF / "pad_tc375.elf", "--port", str(port)], port)
    port = free_port()
    theirs = Gdb([QEMU, *QEMU_BOARD, "-kernel", ELF / "pad_qemu.elf", "-S",
                  "-gdb", f"tcp:127.0.0.1:{port}"], port)
    servers = {"sim": (ours, 0xF003A024), "qemu": (theirs, 0xF0000000)}
    times = {name: {"step_ns": [], "read_ns": []} for name in servers}
    for _ in range(GDB_BLOCKS):
        for name, (server, register) in servers.items():
            times[name]["step_ns"].append(step(server))
            times[name]["read_ns"].append(read(server, register))
    ours.close()
    theirs.close()
    return {name: {key: min(t) for key, t in both.items()} for name, both in times.items()}


def start_of_sim():
    def run():
        start = time.perf_counter()
        subprocess.run([SIM, "run", TOP / "crates/tricore-firmware/elf/blinky.elf", "--time", "1us"],
                       check=True, stdout=subprocess.DEVNULL)
        return time.perf_counter() - start
    return min(run() for _ in range(REPEAT))


def cpu_name():
    try:
        lines = Path("/proc/cpuinfo").read_text().splitlines()
        return next(l.split(":", 1)[1].strip() for l in lines if l.startswith("model name"))
    except (OSError, StopIteration):
        return platform.processor() or platform.machine()


def measure():
    steps = [json.loads(subprocess.check_output([LIBRARY, ELF / "pad_tc375.elf", "steps"]))
             for _ in range(REPEAT)]
    both, qemu_start = kernels()
    return {
        "date": date.today().isoformat(),
        "cpu": cpu_name(),
        "load": os.getloadavg()[0],
        "commit": subprocess.check_output(["git", "-C", TOP, "rev-parse", "--short=12", "HEAD"],
                                          text=True).strip(),
        "qemu_version": subprocess.check_output([QEMU, "--version"], text=True)
                                  .splitlines()[0].split("version ")[1],
        "kernels": both,
        "start": {"sim": start_of_sim(), "qemu": qemu_start},
        "library": {key: min(s[key] for s in steps) for key in steps[0]},
        "gdb": gdb(),
        "programs": program_speeds(),
    }


# The page

def digits(value, unit=""):
    """Three digits, or all of a larger number."""
    if value >= 100:
        text = f"{value:,.0f}"
    elif value >= 10:
        text = f"{value:.1f}"
    else:
        text = f"{value:.2g}" if value < 1 else f"{value:.2f}"
    return f"{text}{unit}"


def duration(seconds):
    for size, unit in ((1, "s"), (1e-3, "ms"), (1e-6, "µs")):
        if seconds >= size:
            return digits(seconds / size, f" {unit}")
    return digits(seconds * 1e9, " ns")


def times(factor):
    return digits(factor, "×")


def faster(ours, theirs):
    return f"tricore-rs {times(theirs / ours)}" if ours < theirs else f"QEMU {times(ours / theirs)}"


def row(*cells):
    """The first cell is text, the others are numbers."""
    first, *rest = cells
    return f"<tr><td>{first}</td>" + "".join(f'<td class="number">{c}</td>' for c in rest) + "</tr>"


def page(r):
    speed = {name: {who: k["instructions"] / k[who]["best"] / 1e6 for who in ("sim", "qemu")}
             for name, k in r["kernels"].items()}
    top = max(max(speed[name].values()) for name in KERNELS)
    bars, work = [], []
    for name, (title, what) in KERNELS.items():
        k = r["kernels"][name]
        group = "".join(
            f'<div class="bar {color}" style="--value:{speed[name][who] / top * 100:.1f}" '
            f'title="{label}, {title}: {speed[name][who]:,.0f} million instructions per second">'
            f"{speed[name][who]:,.0f}</div>"
            for who, label, color in (("sim", "tricore-rs", "s1"), ("qemu", "QEMU", "s2")))
        bars.append(f'<div>{title}</div><div class="group">{group}</div>')
        real = k["instructions"] / CPU_HZ
        work.append(row(f"{title}<br><span class=\"note\">{what}</span>",
                        f"{k['instructions'] / 1e6:,.0f} M", duration(real),
                        duration(k["sim"]["best"]), duration(k["qemu"]["best"]),
                        faster(k["sim"]["best"], k["qemu"]["best"])))
    programs = []
    for name, what in PROGRAMS.items():
        cost = r["programs"][name]["seconds_per_second"]
        in_page = (TOP / f"docs/wasm/programs/TC375/{name}.elf").exists()
        link = f'<a href="sil/index.html#{name}">{name}</a>' if in_page else name
        programs.append(row(f"{link}<br><span class=\"note\">{html.escape(what)}</span>",
                            duration(cost), times(1 / cost)))
    pad = r["kernels"]["pad"]
    g = r["gdb"]
    reads = [
        row("The firmware polls it, for each turn of the loop (4 instructions)",
            duration(pad["sim"]["best"] / PAD_READS), duration(pad["qemu"]["best"] / PAD_READS)),
        row("A Rust program asks the library for the state of the pad",
            duration(r["library"]["pad_ns"] / 1e9), "–"),
        row("GDB reads the register", duration(g["sim"]["read_ns"] / 1e9), duration(g["qemu"]["read_ns"] / 1e9)),
    ]
    steps = [
        row("A Rust program steps with the library", duration(r["library"]["step_ns"] / 1e9), "–"),
        row("GDB steps", duration(g["sim"]["step_ns"] / 1e9), duration(g["qemu"]["step_ns"] / 1e9)),
        row("GDB steps, then reads the pad",
            duration((g["sim"]["step_ns"] + g["sim"]["read_ns"]) / 1e9),
            duration((g["qemu"]["step_ns"] + g["qemu"]["read_ns"]) / 1e9)),
    ]
    values = {
        "bars": "\n".join(bars), "work": "\n".join(work), "programs": "\n".join(programs),
        "reads": "\n".join(reads), "steps": "\n".join(steps),
        "start_sim": duration(r["start"]["sim"]), "start_qemu": duration(r["start"]["qemu"]),
        "cpu": html.escape(r["cpu"]), "date": r["date"], "commit": r["commit"],
        "qemu": html.escape(r["qemu_version"]), "load": f"{r['load']:.0f}", "repeat": str(REPEAT),
    }
    text = (HERE / "page.html").read_text()
    for name, value in values.items():
        if f"@{name}@" not in text:
            sys.exit(f"page.html has no @{name}@")
        text = text.replace(f"@{name}@", value)
    PAGE.write_text(text)


if __name__ == "__main__":
    if sys.argv[1:] == []:
        RESULTS.write_text(json.dumps(measure(), indent=2) + "\n")
    elif sys.argv[1:] != ["page"]:
        sys.exit(__doc__)
    page(json.loads(RESULTS.read_text()))
