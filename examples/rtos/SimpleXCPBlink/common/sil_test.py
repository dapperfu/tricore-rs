"""SIL test of SimpleXCPBlink over XCP, run by `make test` for each operating system: the LED blinks with
1 Hz, stays off while it is not enabled, and blinks again after that.

Requirements: None
Plans: 48@plans/20270101_184050_rtos-ports-and-xcp-blink.md
"""

import sys
from pathlib import Path

from xcp_sil import Checks, Master

master = Master.from_arguments()
check = Checks(Path(sys.argv[2]).stem)

master.connect()
enabled = master.read("ledEnabled")
daq = master.measure(["led"])
start = master.now
master.wait(3000)
off = master.now
master.write("ledEnabled", 0)
disabled = master.read("ledEnabled")
master.wait(1500)
on = master.now
master.write("ledEnabled", 1)
master.wait(2600)
master.run()

check("ledEnabled after the reset", enabled.value, 1)
check("ledEnabled after the change", disabled.value, 0)


def levels(begin, end):
    """[value, number of samples] of each level in this time."""
    found = []
    for time, values in daq.samples:
        if begin <= time < end:
            if not found or found[-1][0] != values["led"]:
                found.append([values["led"], 0])
            found[-1][1] += 1
    return found


# A sample every 10 ms. The first and the last level of a window are cut off.
check("samples in 3 s", sum(n for _, n in levels(start, off)), 300, 2)
blinking = levels(start, off)[1:-1]
check("whole levels in 3 s", len(blinking), 5, 1)
check("shortest level", min(n for _, n in blinking), 50, 1)
check("longest level", max(n for _, n in blinking), 50, 1)
# A change has its effect at the next half period.
while_disabled = levels(off + 510, on)
check("levels while it is not enabled", [value for value, _ in while_disabled], [0])
check("their samples", sum(n for _, n in while_disabled), (on - off - 510) // 10, 1)
again = levels(on + 510, master.now)[1:-1]
check("whole levels after enabling", len(again), 3, 1)
check("their length", {n for _, n in again} <= {49, 50, 51}, True)
check.finish()
