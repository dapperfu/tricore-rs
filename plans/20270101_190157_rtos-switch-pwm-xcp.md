# SwitchPwmXCP: a switch, six PWM LEDs, CAN and XCP with FreeRTOS, ChibiOS and Trampoline

A second example for the three systems and both Lite Kits. BUTTON1 switches LED1 if an XCP flag allows it, the GTM dims the six LEDs of Blink6, and a CAN frame has the potentiometer and the button in two bytes.

## Findings

- Each kit has one switch for programs, BUTTON1 at P00.7 (section 2.2 of both board manuals). The other button is the reset.
- The LEDs of Blink6 are at X2.28 to X2.38, which are P33.0, .2, .4, .6, .8 and .10 on both kits (figure 5, page 15 of the TC334 manual and page 16 of the TC375 manual).
- All six pins are GTM outputs: TOUT22, 24, 26, 28, 30 and 32 in the port tables of both device manuals. The pin maps of iLLD and the device files of tricore-rs give the same TOM channels for both chips. So the wiring of Blink6 stays, and the brightness needs no CPU:

| Pin | Pad | Output | Channel |
|---|---|---|---|
| X2.28 | P33.0 | TOUT22 | TOM0 channel 4 |
| X2.30 | P33.2 | TOUT24 | TOM0 channel 6 |
| X2.32 | P33.4 | TOUT26 | TOM0 channel 0 |
| X2.34 | P33.6 | TOUT28 | TOM0 channel 2 |
| X2.36 | P33.8 | TOUT30 | TOM1 channel 4 |
| X2.38 | P33.10 | TOUT32 | TOM1 channel 0 |

- More LEDs fit on the Arduino connector. Figure 7 of both board manuals calls the same pins PWM2, 3 and 5 to 13. Only PWM4 differs: P02.2 on the TC334 kit, P10.4 on the TC375 kit.
- Two tasks now send on CAN: the one with the inputs and the XCP server. `KitCan_send` is not made for that, so each system has to protect it. `KitXcp_start` takes the function that sends, so the drivers stay as they are.
- `Kit.c` has an interrupt at the priority of the tick of the systems, so it cannot be used.
- The FreeRTOS example needs `queue.c` for a mutex, and the Trampoline example `tpl_os_event_kernel.c`, which only compiles with an event in the OIL file.

## Design

- Four tasks: Button (5 ms), Lights (at a press, and every 10 ms), Inputs (10 ms, CAN) and Xcp (1 ms), from high to low priority. The code of the tasks is in `common`, as in SimpleXCPBlink.
- Each system uses its own means to pass the press on and to protect CAN:

| | Press | CAN |
|---|---|---|
| FreeRTOS | task notification | mutex with priority inheritance |
| ChibiOS | event flags of the thread | mutex with priority inheritance |
| Trampoline | OSEK event of an extended task, and an alarm that sets another one | resource with a ceiling priority |

- `examples/rtos/common` gets what SimpleXCPBlink and this example share: the start of the CPU and the settings of the kernels.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | What does "per switch" mean with one switch? | Each press of BUTTON1 switches LED1 |
| 2 | What does the flag do? | `led1Enabled` 0 switches LED1 off, and presses have no effect. After enabling, LED1 stays off until the next press |
| 3 | What can XCP set for the six LEDs? | `X2_28_enabled` and `X2_28_duty_pct`, and so on, with the names of Blink6. The frequency is not one of them, because it is that of the PWM |
| 4 | Which brightness after a reset? | 100 %, then half of it at each next pin down to 3.125 %, so that all six differ |
| 5 | Which PWM frequency? | 1 kHz, as the other PWM examples |
| 6 | What about duty cycles below 0, above 100 or NaN? | 0, 100 and 0 |
| 7 | How is the frame packed? | `Inputs`, 0x121, two bytes: potentiometer in bits 0 to 11, then one bit each for BUTTON1, LED1 and `led1Enabled`. Bit 15 is free for a second button |
| 8 | How often? | Every 10 ms |
| 9 | Is the button in the frame filtered? | No, it is the level of the pin. Only the press for LED1 is filtered, with two equal samples |
| 10 | Who makes the DBC file? | As in all examples: the DBC file in `common` is the source, and the build makes the C header and the DBC file for each ELF file from it |
| 11 | Are LEDs on the Arduino connector driven too? | No, a shield may be there. The README lists the pins, and a line in a table adds one |
| 12 | May SimpleXCPBlink change? | Only to use the shared files. Its tests must still pass |
| 13 | How is it tested? | On tricore-sim for both boards: duty cycles at the pads, the frame, a press with and without the flag, and each parameter over XCP. Not on a real board |

## TODO

- [x] Save and commit this plan
- [x] `examples/rtos/common`: start and kernel settings, used by SimpleXCPBlink
- [x] The build: more parts for an example, mutexes of FreeRTOS and events of Trampoline
- [x] `examples/rtos/SwitchPwmXCP/common`: the code in common, its DBC and A2L file and its test
- [x] `examples/rtos/SwitchPwmXCP/FreeRTOS`
- [x] `examples/rtos/SwitchPwmXCP/ChibiOS`
- [x] `examples/rtos/SwitchPwmXCP/Trampoline`
- [x] READMEs
- [x] Build with make and CMake, and run all tests
