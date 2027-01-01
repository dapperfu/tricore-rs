"""SIL test of Buttons_Pot_CAN over XCP, run by `make test`: identification, measurements, the
parameter, and what a master must not do.

Requirements: None
Plans: 48@plans/20270101_134256_tc375-lite-kit-examples.md
"""

from xcp_sil import ERROR, OK, SILENT, Checks, Master

FLASH = 0x80000000
NOTHING = 0x10000000

master = Master.from_arguments()
check = Checks("Buttons_Pot_CAN")

master.option("--set", "POT=1.65V")
early = master.read("button1")
master.connect()
identifier = master.command(0xFA, 1)
name = [master.command(0xF5, 7), master.command(0xF5, 7), master.command(0xF5, 1)]

full = master.read("brightness")
limit = master.read("maxBrightness")
written = master.write("maxBrightness", 400)
master.wait(20)
limited = master.read("brightness")
master.write("maxBrightness", 5000)
master.wait(20)
too_high = master.read("brightness")
master.write("maxBrightness", 1000)

flash = master.read_memory(FLASH, 4)
write_flash = master.write_memory(FLASH, b"\0")
read_nothing = master.read_memory(NOTHING, 4)
write_nothing = master.write_memory(NOTHING, b"\0")
unknown = master.command(0x01)

daq = master.measure(["potentiometer", "brightness", "button1", "led2"])
master.wait(30)
master.option("--press", "BUTTON1")
master.wait(40)
master.option("--set", "POT=3.3V")
master.wait(40)
master.stop_measuring()
master.wait(30)
master.disconnect()
late = master.read("button1")
master.run()

check("the board is silent before CONNECT", early.status, SILENT)
check("length of the identification", identifier.data[4], len("Buttons_Pot_CAN"))
check("identification", b"".join(part.value for part in name)[:15], b"Buttons_Pot_CAN")

check("brightness", full.value, 500)
check("parameter", limit.value, 1000)
check("write is accepted", written.status, OK)
check("brightness with a limit of 40 %", limited.value, 200)
check("a limit above 100 % counts as 100 %", too_high.value, 500)

check("flash can be read", flash.status, OK)
check("flash cannot be written", write_flash.status, ERROR)
check("no read where no memory is", read_nothing.status, ERROR)
check("no write where no memory is", write_nothing.status, ERROR)
check("unknown command", unknown.status, ERROR)

times = [time for time, _ in daq.samples]
check("samples in 110 ms", len(times), 11, 1)
check("longest gap in ms", max(b - a for a, b in zip(times, times[1:])), 10, 0.5)
check("shortest gap in ms", min(b - a for a, b in zip(times, times[1:])), 10, 0.5)
check("first sample", daq.samples[0][1], {"potentiometer": 2048, "brightness": 500, "button1": 0, "led2": 0})
check("last sample", daq.samples[-1][1], {"potentiometer": 4095, "brightness": 1000, "button1": 1, "led2": 1})
check("the board is silent after DISCONNECT", late.status, SILENT)
check.finish()
