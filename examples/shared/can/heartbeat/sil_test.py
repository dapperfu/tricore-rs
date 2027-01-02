"""SIL test of heartbeat over XCP, run by `make test`: XCP next to the Status and Command frames.

Requirements: None
Plans: 35@plans/20270101_150600_full-board-demo.md
"""

from xcp_sil import OK, Checks, Master

master = Master.from_arguments()
check = Checks("heartbeat")

master.connect()
period = master.read("statusPeriodMs")
led2_early = master.read("led2")
master.option("--can-send", "200#02")
master.option("--press", "BUTTON1")
written = master.write("statusPeriodMs", 20)

# The first Status frames are due at 0 ms and 50 ms, and the new period counts from there: 70 ms, 90 ms and so
# on. The measurement starts later than 50 ms, so the counter shows when the frames before it were sent.
daq = master.measure(["statusCounter", "led1", "led2", "button1", "uptimeMs"])
master.wait(300 - master.now)
master.stop_measuring()
commands = master.read("commandCounter")
master.run()

check("period after a reset", period.value, 50)
check("LED2 after a reset", led2_early.value, 0)
check("write is accepted", written.status, OK)
check("received Command frames", commands.value, 1)

samples = [sample for _, sample in daq.samples]
first, last = samples[0], samples[-1]
check("LED2 and BUTTON1", (last["led2"], last["button1"]), (1, 1))
check("time between samples in ms", last["uptimeMs"] - first["uptimeMs"], 10 * (len(samples) - 1), 1)
changes = [b["uptimeMs"] for a, b in zip(samples, samples[1:]) if b["statusCounter"] != a["statusCounter"]]
check("Status frames until each sample", [s["statusCounter"] for s in samples],
      [2 + (s["uptimeMs"] - 50) // 20 for s in samples])
gaps = [b - a for a, b in zip(changes, changes[1:])]
check("longest time between Status frames in ms", max(gaps), 20, 1)
check("shortest time between Status frames in ms", min(gaps), 20, 1)
# LED1 is on from 0 ms to 250 ms. The period of the Status frame does not matter.
check("LED1 in each sample", [s["led1"] for s in samples], [int(s["uptimeMs"] < 250) for s in samples])
check.finish()
