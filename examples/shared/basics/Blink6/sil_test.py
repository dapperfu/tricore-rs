"""SIL test of Blink6, run by `make test`: the six LEDs count at their pins, every parameter has its
effect over XCP, and the potentiometer is in frame 0x4F0.

Requirements: None
Plans: 37@plans/20270101_183709_blink6-header-leds-xcp.md
"""

import math
import re
import subprocess
from itertools import groupby

from xcp_sil import Checks, Master

PINS = range(28, 40, 2)
PADS = [f"P33.{pin - 28}" for pin in PINS]
EDGE = re.compile(r"^ *([\d.]+)  (P33\.\d+) +(low|high)", re.M)
POTENTIOMETER_ID = 0x4F0

check = Checks("Blink6")


def edges(text):
    """(time in ms, pad, level) of each change at the pins of the LEDs."""
    return [(float(t) * 1000, pad, level == "high") for t, pad, level in EDGE.findall(text) if pad in PADS]


# The counter at the pins, over two periods of the slowest LED, without an XCP master.
master = Master.from_arguments()
watch = ["--watch", ",".join(PADS), "--changes", "100000"]
command = [master.simulator, "run", master.program, "--board", master.board, "--can-rate", master.rate]
done = subprocess.run(command + ["--time", "65s"] + watch, capture_output=True, text=True, timeout=120)
check("run of 65 s without a trap", (done.returncode, "  trap class " in done.stdout), (0, False))
levels, states = dict.fromkeys(PADS, False), []
# The pull-ups hold the pins high until the program drives them, all at different times.
for time, group in groupby(edges(done.stdout), key=lambda edge: edge[0]):
    levels |= {pad: high for _, pad, high in group}
    states.append((time, sum(levels[pad] << n for n, pad in enumerate(PADS))))
first = next(i for i, (_, pattern) in enumerate(states) if pattern == 1)
counted = states[first:]
check("LEDs before the first step", {p for t, p in states[:first] if t > 2}, set())
# A change that needs more than one write would show here as a pattern in between.
check("patterns in order", [p for _, p in counted], [n % 64 for n in range(1, len(counted) + 1)])
check("number of patterns", len(counted), 129)
steps = [b - a for (a, _), (b, _) in zip(counted, counted[1:])]
check("shortest step", min(steps), 500, 0.1)
check("longest step", max(steps), 500, 0.1)

# The parameters.
master.option("--set", "POT=1.65V")
master.connect()
defaults = {(pin, end): master.read(f"X2_{pin}_{end}") for pin in PINS for end in ("enabled", "freq_hz", "duty_pct")}
for n, pin in enumerate(PINS):
    master.write(f"X2_{pin}_freq_hz", 10.0 * (n + 1))
    master.write(f"X2_{pin}_duty_pct", 10.0 * (n + 1))
changed = master.read("X2_38_duty_pct")
raw = master.read("potentiometer")
master.option("--set", "POT=3.3V")
start = master.now
master.wait(1000)
stop = master.now
full = master.read("potentiometer")

windows = {}


def window(name, milliseconds=100):
    """What the pins do from now on, a few milliseconds after the last command."""
    master.wait(5)
    windows[name] = master.now, master.now + milliseconds
    master.wait(milliseconds)


for n, pin in enumerate(PINS):
    master.write(f"X2_{pin}_enabled", 0)
    window(f"off {n}")
    master.write(f"X2_{pin}_enabled", 1)
# The limits, one for each LED: dark, always lit, beyond both ends, not a number, and too fast.
for pin, duty in zip(PINS, (0.0, 100.0, -5.0, 250.0, math.nan)):
    master.write(f"X2_{pin}_duty_pct", duty)
master.write("X2_38_duty_pct", 50.0)
master.write("X2_38_freq_hz", math.inf)
window("limits")
pattern = master.read("pattern")
# At 0 Hz and at a frequency that is none, an LED stays as it is.
for pin in PINS:
    master.write(f"X2_{pin}_duty_pct", 50.0)
for pin, frequency in zip(PINS, (0.0, -3.0, math.nan, 0.0, 0.0, 0.0)):
    master.write(f"X2_{pin}_freq_hz", frequency)
window("still")
master.options += watch

master.run()
found = edges(master.output)


def lit(pad, begin, end):
    """The share of the time in which a pad is high, and how often it rises."""
    before = [high for t, p, high in found if p == pad and t <= begin]
    level, since, total, rises = before[-1], begin, 0, 0
    for t, _, high in (e for e in found if e[1] == pad and begin < e[0] < end):
        total += (t - since) * level
        level, since, rises = high, t, rises + high
    return (total + (end - since) * level) / (end - begin), rises


for n, pin in enumerate(PINS):
    values = [defaults[pin, end].value for end in ("enabled", "freq_hz", "duty_pct")]
    check(f"parameters of X2.{pin} after the reset", values, [1, 2.0**-n, 50.0])
    share, rises = lit(PADS[n], start, stop)
    check(f"frequency of X2.{pin}", rises, 10 * (n + 1), 1)
    # A tick of 1 ms is up to 6 % of a period, but the error does not add up.
    check(f"duty cycle of X2.{pin}", share, 0.1 * (n + 1), 0.02)
    for other, pad in enumerate(PADS):
        share, rises = lit(pad, *windows[f"off {n}"])
        check(f"{pad} while X2.{pin} is disabled", (share, rises) == (0, 0), other == n)
check("parameter after the change", changed.value, 60.0)

limits = [lit(pad, *windows["limits"]) for pad in PADS]
check("duty cycles at and beyond the limits", limits[:5], [(0, 0), (1, 0), (0, 0), (1, 0), (0, 0)])
check("rises at the highest frequency", limits[5][1], 50, 1)
check("pattern over XCP", pattern.value & 0x1F, 0b01010)
check("edges without a frequency", [lit(pad, *windows["still"])[1] for pad in PADS], [0] * 6)

frames = [(t, data) for t, number, data in master.frames if number == POTENTIOMETER_ID]
check("frames of the potentiometer in a second", sum(start <= t < stop for t, _ in frames), 100, 1)
check("length of the frame", {len(data) for _, data in frames}, {2})
check("half of the potentiometer", ({d for t, d in frames if 40 < t < start}, raw.value), ({b"\x00\x08"}, 2048))
check("end of the potentiometer", ({d for t, d in frames if t > start + 20}, full.value), ({b"\xff\x0f"}, 4095))
check.finish()
