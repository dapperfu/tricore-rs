"""SIL test of SwitchPwmXCP, run by `make test` for each operating system: BUTTON1 switches LED1 only while
XCP allows it, each of the six LEDs at X2 has its own brightness, and frame 0x121 has the inputs in two bytes.

Requirements: None
Plans: 61@plans/20270101_190157_rtos-switch-pwm-xcp.md
"""

import math
import re
import sys
from pathlib import Path

from xcp_sil import Checks, Master

PINS = range(28, 40, 2)
PADS = [f"P33.{pin - 28}" for pin in PINS]
LED1 = "P00.5"
DUTY = [100, 50, 25, 12.5, 6.25, 3.125]
INPUTS_ID = 0x121
EDGE = re.compile(r"^ *([\d.]+)  (P\d+\.\d+) +(low|high)", re.M)

master = Master.from_arguments()
check = Checks(Path(sys.argv[2]).stem)
master.options += ["--watch", ",".join([LED1, *PADS]), "--changes", "1000000"]
windows = {}


def window(name, milliseconds=50):
    """What happens from now on, when the last command has had its effect."""
    master.wait(25)
    windows[name] = master.now, master.now + milliseconds
    master.wait(milliseconds)


master.option("--set", "POT=1.65V")
master.connect()
defaults = [master.read(f"X2_{pin}_{end}") for pin in PINS for end in ("enabled", "duty_pct")]
allowed = master.read("led1Enabled")
window("start")

# A contact that closes for less than two samples is no press.
master.press("BUTTON1", 2)
window("bounce")
pressed = master.now
master.press("BUTTON1", 60)
window("on")
half = master.read("potentiometer"), master.read("button1"), master.read("led1")
master.press("BUTTON1", 60)
window("off again")
master.press("BUTTON1", 60)
window("on again")
master.write("led1Enabled", 0)
window("forbidden")
master.press("BUTTON1", 60)
window("press while forbidden")
master.write("led1Enabled", 1)
window("allowed")
master.press("BUTTON1", 60)
window("press while allowed")

# The button is down while the potentiometer is at its end, so that all bits of the frame change.
master.option("--set", "POT=3.3V")
down = master.now
master.press("BUTTON1", 100)
full = down + 50, down + 95

for n, pin in enumerate(PINS):
    master.write(f"X2_{pin}_enabled", 0)
    window(f"off {n}", 20)
    master.write(f"X2_{pin}_enabled", 1)
for pin, duty in zip(PINS, (10.0, 0.0, 150.0, -5.0, math.nan, 99.0)):
    master.write(f"X2_{pin}_duty_pct", duty)
window("limits")

# Both tasks send as much as they can.
daq = master.measure(["potentiometer", "led1", "button1"])
window("busy", 300)
master.run()

edges = [(float(t) * 1000, pad, level == "high") for t, pad, level in EDGE.findall(master.output)]


def high(pad, name):
    """Percent of the time in which a pad is high, and how often it rises."""
    begin, end = windows[name]
    # Before its first change, the pull-up of the reset holds a pad high.
    level = ([True] + [up for t, p, up in edges if p == pad and t <= begin])[-1]
    since, total, rises = begin, 0, 0
    for time, _, up in (e for e in edges if e[1] == pad and begin < e[0] < end):
        total += (time - since) * level
        level, since, rises = up, time, rises + up
    return 100 * (total + (end - since) * level) / (end - begin), rises


def led1(name):
    """1 or 0 when LED1 stays on or off in this time. It is on while its pad is low."""
    return {100: 0, 0: 1}.get(high(LED1, name)[0])


def inputs(begin, end):
    return [data for time, number, data in master.frames if number == INPUTS_ID and begin <= time < end]


check("parameters after the reset", [v.value for v in defaults], [v for duty in DUTY for v in (1, duty)])
check("led1Enabled after the reset", allowed.value, 1)

expected = {"start": 0, "bounce": 0, "on": 1, "off again": 0, "on again": 1, "forbidden": 0}
expected |= {"press while forbidden": 0, "allowed": 0, "press while allowed": 1}
for name, state in expected.items():
    check(f"LED1, {name}", led1(name), state)
reaction = next(t for t, pad, up in edges if pad == LED1 and not up and t > pressed) - pressed
check("LED1 within 11 ms after the press", 0 < reaction < 11, True)

for n, pad in enumerate(PADS):
    share, rises = high(pad, "start")
    check(f"brightness at {pad}", share, DUTY[n], 0.1)
    check(f"periods at {pad} in 50 ms", rises, 0 if DUTY[n] == 100 else 50, 1 if DUTY[n] < 100 else 0)
    for other, name in enumerate(PADS):
        check(f"{name} while {pad} is disabled", high(name, f"off {n}")[0], 0 if other == n else DUTY[other], 0.1)
for pad, share in zip(PADS, (10, 0, 100, 0, 0, 99)):
    check(f"brightness at {pad} at the limits", high(pad, "limits")[0], share, 0.1)

# Potentiometer in bits 0 to 11, then Button1, Led1 and Led1Enabled.
check("potentiometer, button and LED1 over XCP", [v.value for v in half], [2048, 0, 1])
packed = {"start": 0x4800, "on": 0x6800, "forbidden": 0x0800, "press while allowed": 0x6800}
for name, value in packed.items():
    check(f"frame, {name}", set(inputs(*windows[name])), {value.to_bytes(2, "little")})
check("frame with the button down", set(inputs(*full)), {(0x5FFF).to_bytes(2, "little")})

begin, end = windows["busy"]
check("frames in 300 ms, with measurements", len(inputs(begin, end)), 30, 1)
times = [time for time, _ in daq.samples if begin <= time < end]
check("measurements in 300 ms", len(times), 30, 1)
check("their values", {tuple(v.values()) for _, v in daq.samples[1:]}, {(4095, 0, 0)})
check.finish()
