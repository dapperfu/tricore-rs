# About this demo

This page is an AURIX Lite Kit, with the TC375 or the TC334. The programs are real firmware for the board's processor, and
the simulator runs them here in your browser. Nothing is sent anywhere.

Choose the board in the first list at the top, and a program in the other. That one has a line for each
operating system, which opens to its programs. Each program is built from
the same source for both boards, and starts again when you change the board. **POT** is the potentiometer, **BUTTON1** and **RESET** are
the buttons (also on the picture), and **LED1** and **LED2** are the green LEDs beside them. The
**vcan0** panel shows the CAN frames; with *Signals* it shows their values. The **XCP** view reads
and changes variables while the program runs. Programs with an XCP server have *[xcp]* after their
name in the list. **IO** lists every LED, button, part and
connector pin of the board, and what its pad does now.

The times below are the board's own. If *actual* at the top is under 1×, your browser runs the board
slower than real time, and everything takes that much longer.

## Programs without an operating system

### Full_Board_Demo

Most of the board in one program. POT dims LED1, BUTTON1 switches LED2, CPU1 makes a sine wave and CPU2
smooths POT. Three CAN frames report it, with the temperature of the chip and the address in the EEPROM.
On the TC334, CPU0 does all of the work, and there is no EEPROM.

- **Try:** send `152#0001FA00`, which fixes LED1 at 25 %. `152#00000000` gives it back to POT.
- **Try:** on the TC375, in XCP, set `led1Manual` to 1 and `storeRequest` to 1. After RESET, LED1 still has the stored
  brightness. **Reset** in the toolbar starts with a new EEPROM.

### Blink6

Six LEDs at the pins X2.28 to X2.38 count in binary, one step every 500 ms. They are plugged into the
connector and not part of the kit, and only SwitchPwmXCP lights them too. CAN frame `4F0` has the raw
value of POT in two bytes, the lowest first.

- **Try:** in XCP, change `X2_28_freq_hz` or `X2_28_duty_pct`. Each LED has its own `enabled`, `freq_hz` and `duty_pct`.

### Buttons_Pot_CAN

POT dims LED1, and each press of BUTTON1 switches LED2. CAN frame `120` reports all of it every 10 ms.

- **Try:** press BUTTON1, move POT, and follow both in *Signals*. In XCP, `maxBrightness` limits LED1.

### LED_Blink_XCP

The LEDs blink at rates that XCP sets. A sine, a square and a sawtooth wave go out on CAN every 10 ms,
and so do the LEDs, BUTTON1 and POT.

- **Try:** in XCP, change `led1Rate`, or plot `sine` and change `sineFrequency`.

## Programs with an operating system

Each of these two programs is there three times, with the same code for what it does. Only who decides
when it runs is different:

- **FreeRTOS**: tasks that loop and wait. The program makes them when it starts.
- **ChibiOS**: threads that loop and wait. The step from one to another is a function call, not a trap.
- **Trampoline**: OSEK/VDX, as in cars. A file lists all tasks and alarms before the build. An alarm starts a
  task, which does its work once and ends.

They run on CPU0 alone, with a tick of 1 ms. You should see no difference between them on the board.

### SimpleXCPBlink

LED1 blinks once a second. It sends nothing on CAN until an XCP master connects.

- **Try:** in XCP, set `ledEnabled` to 0. LED1 goes off, at the next half second at the latest.

### SwitchPwmXCP

Each press of BUTTON1 switches LED1. The six LEDs at X2 have a brightness each, from 100 % down to 3 %. CAN
frame `121` has POT, BUTTON1 and LED1 in two bytes, every 10 ms.

- **Try:** in XCP, change `X2_28_duty_pct`, or set `led1Enabled` to 0. Then BUTTON1 has no effect.

## Your own program

A program whose CPUs never wait for an interrupt is much slower than real time here.

**Load file…** takes an `.elf` built for the chosen board, with a `.dbc` for its CAN frames and an `.a2l`
for XCP. You can also drop the files on the page. `vcan0` has 500 kbit/s, and 2 Mbit/s for the data of
CAN FD.

## Links

The address of this page is a link to what it shows: the program after `#`, the board after `?board=`
(`TC334`; without it, the TC375), the view after `view=` (`Board`, `XCP` or `Both`), and the tab of **vcan0** after `can=` (`frames` or `signals`). For
example, `?board=TC334&view=Both&can=signals#Full_Board_Demo`. Your own files are not in it.

## Limits

Nothing here was ever compared with real hardware. One instruction takes one clock cycle, so do not
measure execution time. The serial port is not shown. Firmware that uses something without a model
stops, and the line at the bottom names it.

## Origin

The programs are examples of this project. They contain drivers and startup code of iLLD by Infineon,
under the [Boost Software License 1.0](https://www.boost.org/LICENSE_1_0.txt). The pictures of the boards
are by Infineon.

The programs under **FreeRTOS**, **ChibiOS** and **Trampoline** also contain that system, so its license holds for
them: MIT for [FreeRTOS](https://github.com/FreeRTOS/FreeRTOS-Kernel), the GNU GPL 3 for
[ChibiOS](https://www.chibios.org), and the GNU GPL 2 for
[Trampoline](https://github.com/TrampolineRTOS/trampoline). Their complete source, with the ports and the
build, is in [the repository of this page](https://github.com/dapperfu/tricore-rs/tree/main/examples/rtos).

[OpenDyslexic](https://opendyslexic.org) by Abelardo Gonzalez, licensed under
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) and based on Bitstream Vera.
Liberation Mono by Red Hat, licensed under the SIL Open Font License 1.1.
Hack by Source Foundry, and Ubuntu by Canonical.
