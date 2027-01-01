"""SIL test of heartbeat_fd over XCP, run by `make test`: XCP in classic frames next to CAN FD.

Requirements: None
Plans: 35@plans/20270101_150600_full-board-demo.md
"""

from xcp_sil import OK, Checks, Master

master = Master.from_arguments(rate="500k/2M")
check = Checks("heartbeat_fd")

master.connect()
period = master.read("statusPeriodMs")
led2_early = master.read("led2")
master.option("--can-send", "200##1020000000DF0FECA40302010")
master.option("--press", "BUTTON1")
written = master.write("statusPeriodMs", 20)

# The next Status frame is due at 100 ms, and the new period counts from there.
daq = master.measure(["statusCounter", "led1", "led2", "button1", "uptimeMs"])
master.wait(200 - master.now)
master.stop_measuring()
commands = master.read("commandCounter")
token_a, token_b = master.read("tokenA"), master.read("tokenB")
master.run()

check("period after a reset", period.value, 100)
check("LED2 after a reset", led2_early.value, 0)
check("write is accepted", written.status, OK)
check("received Command frames", commands.value, 1)
check("tokens of the Command frame", (token_a.value, token_b.value), (0xCAFEF00D, 0x10203040))

samples = [sample for _, sample in daq.samples]
first, last = samples[0], samples[-1]
check("LED2 and BUTTON1", (last["led2"], last["button1"]), (1, 1))
check("time between samples in ms", last["uptimeMs"] - first["uptimeMs"], 10 * (len(samples) - 1), 1)
changes = [b["uptimeMs"] for a, b in zip(samples, samples[1:]) if b["statusCounter"] != a["statusCounter"]]
check("first Status frame with the new period, in ms", changes[0], 100, 11)
check("Status frames until 200 ms", last["statusCounter"] - first["statusCounter"], 5, 1)
gaps = [b - a for a, b in zip(changes, changes[1:])]
check("longest time between Status frames in ms", max(gaps), 20, 1)
check("shortest time between Status frames in ms", min(gaps), 20, 1)
check("LED1 changes with each Status frame", last["led1"], (last["statusCounter"]) % 2)
check.finish()
