# About this demo

This page is an AURIX Lite Kit, with the TC375 or the TC334. The programs are real firmware for the board's processor, and
the simulator runs them here in your browser. Nothing is sent anywhere.

Choose the board in the first list at the top, and a program in the other. Each program is built from
the same source for both boards, and starts again when you change the board. **POT** is the potentiometer, **BUTTON1** and **RESET** are
the buttons (also on the picture), and **LED1** and **LED2** are the green LEDs beside them. The
**vcan0** panel shows the CAN frames; with *Signals* it shows their values. The **XCP** view reads
and changes variables while the program runs. Programs with an XCP server have *[xcp]* after their
name in the list; for the others, **XCP** is grayed out. **IO** lists every LED, button, part and
connector pin of the board, and what its pad does now.

The times below are the board's own. If *actual* at the top is under 1×, your browser runs the board
slower than real time, and everything takes that much longer.

## Hello_World

LED1 blinks once a second. LED2 is on while BUTTON1 is pressed.

- **Try:** press BUTTON1 on the picture. There is no CAN and no XCP.

## Blink6

Six LEDs at the pins X2.28 to X2.38 count in binary, one step every 500 ms. They are plugged into the
connector and not part of the kit, so they are dark with the other programs. CAN frame `4F0` has the raw
value of POT in two bytes, the lowest first.

- **Try:** in XCP, change `X2_28_freq_hz` or `X2_28_duty_pct`. Each LED has its own `enabled`, `freq_hz` and `duty_pct`.

## Multicore_Blink

Each of the three CPUs of the TC375 toggles a pin from its own timer: CPU0 LED1 every 100 ms, CPU1 LED2 every
50 ms, and CPU2 a pin without an LED. It is only for the TC375: the TC334 has one CPU.

- **Try:** set *Speed* to 0.1× to see the two rhythms.

## ADC_Pot

The LEDs show the position of POT. LED1 is on from one third of its range, LED2 from two thirds.

- **Try:** move POT slowly through its range.

## GTM_PWM_Pot

POT dims LED1. A timer makes the signal of 1 kHz, and the CPU only sets its duty cycle.

- **Try:** point at LED1 to read how much of the time it is lit.

## Buttons_Pot_CAN

POT dims LED1, and each press of BUTTON1 switches LED2. CAN frame `120` reports all of it every 10 ms.

- **Try:** press BUTTON1, move POT, and follow both in *Signals*. In XCP, `maxBrightness` limits LED1.

## LED_Blink_XCP

The LEDs blink at rates that XCP sets. A sine, a square and a sawtooth wave go out on CAN every 10 ms,
and so do the LEDs, BUTTON1 and POT.

- **Try:** in XCP, change `led1Rate`, or plot `sine` and change `sineFrequency`.

## SMU_Alarm

LED1 blinks as a sign of life. BUTTON1 raises an alarm in the safety management unit, which answers with
an interrupt, and the interrupt switches LED2.

- **Try:** press BUTTON1 twice. LED2 goes on, then off.

## Watchdog_Reset

LED1 blinks while the program serves its watchdog. BUTTON1 makes it hang. The watchdog then resets the
chip, and the program starts again with LED2 on, because it knows why.

- **Try:** press BUTTON1, then RESET. After RESET, LED2 is off.

## Full_Board_Demo

Most of the board in one program. POT dims LED1, BUTTON1 switches LED2, CPU1 makes a sine wave and CPU2
smooths POT. Three CAN frames report it, with the temperature of the chip and the address in the EEPROM.
On the TC334, CPU0 does all of the work, and there is no EEPROM.

- **Try:** send `152#0001FA00`, which fixes LED1 at 25 %. `152#00000000` gives it back to POT.
- **Try:** on the TC375, in XCP, set `led1Manual` to 1 and `storeRequest` to 1. After RESET, LED1 still has the stored
  brightness. **Reset** in the toolbar starts with a new EEPROM.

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

[OpenDyslexic](https://opendyslexic.org) by Abelardo Gonzalez, licensed under
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) and based on Bitstream Vera.
Liberation Mono by Red Hat, licensed under the SIL Open Font License 1.1.
Hack by Source Foundry, and Ubuntu by Canonical.
