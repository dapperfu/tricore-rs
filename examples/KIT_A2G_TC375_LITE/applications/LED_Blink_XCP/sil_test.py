"""SIL test of LED_Blink_XCP over XCP, run by `make test`: every parameter has its effect on the
measurements and on the CAN frames.

Requirements: None
Plans: 49@plans/20270101_134256_tc375-lite-kit-examples.md
"""

import math
import re
from pathlib import Path

from xcp_sil import Checks, Master

WAVES_ID = 0x170
BOARD_ID = 0x171

master = Master.from_arguments()
check = Checks("LED_Blink_XCP")

master.option("--set", "POT=1.65V")
master.option("--press", "BUTTON1")
master.connect()
defaults = {n: master.read(n) for n in ("led1Rate", "led2Rate", "led1Enabled", "sineFrequency")}
master.write("led1Rate", 10.0)
master.write("led2Enabled", 0)
master.write("sineFrequency", 5.0)
master.write("squareFrequency", 10.0)
master.write("sawtoothFrequency", 2.5)
changed = master.read("led1Rate")
daq = master.measure(["sine", "square", "sawtooth", "led1", "led2", "button1", "potentiometer"])
start = master.now
master.wait(820)
stop = master.now

# A wave stands still at 0 Hz, and with a value that is no frequency.
still = []
for wrong in (0.0, -3.0, math.nan):
    master.write("sawtoothFrequency", wrong)
    master.wait(30)
    still.append([master.read("sawtooth"), master.wait(30), master.read("sawtooth")])
# More than half a period in each cycle is not possible.
master.write("sawtoothFrequency", math.inf)
master.wait(30)
fastest = master.read("sawtooth"), master.read("sawtooth")
master.run()

check("parameters after the reset", [v.value for v in defaults.values()], [1.0, 2.0, 1, 1.0])
check("parameter after the change", changed.value, 10.0)

samples = [values for _, values in daq.samples if values]
part = samples[:80]
check("samples", len(samples) >= 80, True)


def rises(name, limit=0):
    """Times per 800 ms at which the value goes above the limit."""
    return sum(a[name] <= limit < b[name] for a, b in zip(part, part[1:]))


check("periods of LED1 at 10 Hz", rises("led1"), 8, 1)
check("share of LED1", sum(v["led1"] for v in part) / 80, 0.5, 0.02)
check("LED2 is off", {v["led2"] for v in part}, {0})
check("periods of the sine at 5 Hz", rises("sine"), 4, 1)
check("periods of the square wave at 10 Hz", rises("square"), 8, 1)
check("periods of the sawtooth at 2.5 Hz", rises("sawtooth"), 2, 1)
# With 20 samples in a period, the highest one is at most 9 degrees from the top.
check("top of the sine", max(v["sine"] for v in part), 1.0, 0.0124)
check("bottom of the sine", min(v["sine"] for v in part), -1.0, 0.0124)
check("mean of the squares of the sine", sum(v["sine"] ** 2 for v in part) / 80, 0.5, 0.001)
check("values of the square wave", {v["square"] for v in part}, {-1.0, 1.0})
steps = [(b["sawtooth"] - a["sawtooth"]) % 2 for a, b in zip(part, part[1:])]
check("largest step of the sawtooth", max(steps), 0.05, 1e-5)
check("smallest step of the sawtooth", min(steps), 0.05, 1e-5)
check("button and potentiometer", {(v["button1"], v["potentiometer"]) for v in part}, {(1, 2048)})

for before, _, after in still:
    check("sawtooth without a frequency", after.value, before.value)
check("sawtooth at the highest frequency", -1.0 <= fastest[0].value <= 1.0, True)

# The frames have the same values as the measurements, in the layout of the DBC file.
dbc = (Path(__file__).parent / "LED_Blink_XCP.dbc").read_text()
layout = {n: (int(b), int(s), sign) for n, b, s, sign in re.findall(r"SG_ (\w+) : (\d+)\|(\d+)@1([+-])", dbc)}


def signal(data, name):
    first, size, sign = layout[name]
    value = int.from_bytes(data, "little") >> first & (1 << size) - 1
    return value - (1 << size) if sign == "-" and value >> size - 1 else value


window = [(number, data) for time, number, data in master.frames if start <= time < stop]
waves = [data for number, data in window if number == WAVES_ID]
board = [data for number, data in window if number == BOARD_ID]
check("frames with waves", len(waves), 82, 1)
check("frames with the board", len(board), 82, 1)
sent = [tuple(signal(data, n) for n in ("Sine", "Square", "Sawtooth")) for data in waves]
measured = {tuple(round(v[n] * 10000) for n in ("sine", "square", "sawtooth")) for v in samples}
differences = [s for s in sent if not any(all(abs(a - b) <= 1 for a, b in zip(s, m)) for m in measured)]
check("waves on CAN that were not measured", len(differences) <= 2, True)
check("board on CAN", {tuple(signal(d, n) for n in ("Led2", "Button1", "Potentiometer")) for d in board}, {(0, 1, 2048)})
check("LED1 on CAN", sum(signal(d, "Led1") for d in board) / len(board), 0.5, 0.03)
check("length of both frames", {len(d) for d in waves} | {len(d) for d in board}, {6, 3})
check.finish()
