"""SIL test of Full_Board_Demo over XCP, run by `make test`: the values of all three CPUs, both LEDs
from the master, the Health frame, and settings that the EEPROM keeps over a reset. The TC334 Lite Kit has
one CPU, which does the work of all, and no EEPROM.

Requirements: None
Plans: 34@plans/20270101_150600_full-board-demo.md
Plans: 38@plans/20270101_151936_i2c-eeprom.md
Plans: 40@plans/20270101_180222_tc334-lite-kit-sil.md
"""

import math
import struct

from xcp_sil import OK, Checks, Master

HEALTH = 0x151

master = Master.from_arguments()
check = Checks("Full_Board_Demo")
eeprom = master.board == "KIT_A2G_TC375_LITE"

master.option("--set", "POT=1.65V")
master.connect()
temperature_early = master.read("dieTemperature")
frequency = master.read("waveFrequency")
faster = master.write("waveFrequency", 5.0)

master.write("led1Request", 250)
manual = master.write("led1Manual", 1)
toggled = master.write("led2Request", 3)
master.wait(20)
brightness = master.read("led1Brightness")
led2 = master.read("led2")
request_done = master.read("led2Request")
master.write("led1Request", 5000)
master.wait(20)
too_high = master.read("led1Brightness")
master.write("led1Manual", 0)
master.write("led2Request", 1)
master.wait(20)
automatic = master.read("led1Brightness")
led2_off = master.read("led2")

daq = master.measure(["wave", "cpu1Cycles", "cpu2Cycles", "potentiometerSmooth", "button1", "led2"])
master.wait(50)
master.option("--press", "BUTTON1")
master.wait(250)
master.stop_measuring()
temperature = master.read("dieTemperature")
presses = master.read("buttonPresses")

eui48 = [master.read(name) for name in ("eui48Vendor", "eui48Serial")]
starts = master.read("starts")
stored = master.write("storeRequest", 1)
master.wait(30)
store_done = master.read("storeRequest")
state = master.read("eepromState")
master.write("waveFrequency", 7.0)
master.press("RESET", 2)
master.wait(20)
master.connect()
restored = master.read("waveFrequency")
starts_later = master.read("starts")
master.run()

check("first temperature is not there before 100 ms", temperature_early.value, 0.0)
check("frequency after a reset", frequency.value, 1.0)
check("writes are accepted", [a.status for a in (faster, manual, toggled)], [OK] * 3)
check("fixed brightness", brightness.value, 250)
check("LED2 toggled", led2.value, 1)
check("the request for LED2 is done once", request_done.value, 0)
check("a brightness above 100 % counts as 100 %", too_high.value, 1000)
check("brightness from the potentiometer", automatic.value, 500)
check("LED2 off", led2_off.value, 0)
check("temperature", temperature.value, 25.0, 0.5)
check("presses of BUTTON1", presses.value, 1)

address = [0x0004A3, 0x123456] if eeprom else [0, 0]
check("address of the board", [half.value for half in eui48], address)
check("starts before and after the reset", (starts.value, starts_later.value), (1, 2 if eeprom else 1))
check("request to store is done once", (stored.status, store_done.value), (OK, 0))
check("state of the EEPROM", state.value, 1 if eeprom else 0)
check("frequency after the reset", restored.value, 5.0 if eeprom else 1.0)

samples = [sample for _, sample in daq.samples]
first, last = samples[0], samples[-1]
check("samples in 300 ms", len(samples), 30, 2)
for cpu in ("cpu1Cycles", "cpu2Cycles"):
    check(f"{cpu} in each sample", last[cpu] - first[cpu], len(samples) - 1, 1)
waves = [sample["wave"] for sample in samples]
check("highest value of the wave", max(waves), 1.0, 0.01)
check("lowest value of the wave", min(waves), -1.0, 0.01)
# At 5 Hz, each cycle of CPU1 is a 20th of a period.
step = 2 * math.pi / 20
largest = max(abs(b - a) for a, b in zip(waves, waves[1:]))
check("largest step of the wave", largest, 2 * math.sin(step / 2), 0.01)
check("smooth potentiometer", last["potentiometerSmooth"], 2048, 1)
check("LED2 before and after BUTTON1", (first["led2"], last["led2"], last["button1"]), (0, 1, 1))

health = [(time, struct.unpack("<hhHB", data)) for time, number, data in master.frames if number == HEALTH]
check("time between Health frames in ms", health[1][0] - health[0][0], 100, 0.5)
check("temperature in Health", health[-1][1][0], 250, 5)
check("smooth potentiometer in Health", health[-1][1][2], 2048, 1)
check.finish()
