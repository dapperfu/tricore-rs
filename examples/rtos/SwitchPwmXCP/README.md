# SwitchPwmXCP

The second example with three operating systems, for both AURIX Lite Kits. [SimpleXCPBlink](../SimpleXCPBlink/README.md) is the small one, and has the steps to fetch the systems and goil.

- Each press of BUTTON1 switches LED1, if the XCP parameter `led1Enabled` allows it.
- The GTM dims six LEDs at connector X2, the ones of [Blink6](../../shared/README.md). Each has a switch and a brightness in XCP.
- A CAN frame has the potentiometer and the button in two bytes.

## LEDs

Each LED connects its pin through a resistor of 470 ohm to the ground at X2.40, and is lit while the pin is high. The wiring is that of Blink6, because all six pins are also PWM outputs of the GTM, on the same channels in both chips:

| Pin | Pad | Output | Channel | Brightness after a reset |
|---|---|---|---|---|
| X2.28 | P33.0 | TOUT22 | TOM0 channel 4 | 100 % |
| X2.30 | P33.2 | TOUT24 | TOM0 channel 6 | 50 % |
| X2.32 | P33.4 | TOUT26 | TOM0 channel 0 | 25 % |
| X2.34 | P33.6 | TOUT28 | TOM0 channel 2 | 12.5 % |
| X2.36 | P33.8 | TOUT30 | TOM1 channel 4 | 6.25 % |
| X2.38 | P33.10 | TOUT32 | TOM1 channel 0 | 3.125 % |

P33.8 is also RX of Shield2Go 1, so leave that slot empty.

### Pins for more LEDs

These pins of the Arduino connector are PWM outputs on both kits too, with channels that are still free. The program does not drive them, because a shield may be there. To use one, add a line to the table in [`common/LedPwm.c`](common/LedPwm.c), raise `LED_PWM_COUNT`, and give it its parameters in `App.c` and the A2L file.

| Arduino | Pad | Pin in iLLD |
|---|---|---|
| D2 | P02.0 | `IfxGtm_TOM0_8_TOUT0_P02_0_OUT` |
| D3 | P02.1 | `IfxGtm_TOM0_9_TOUT1_P02_1_OUT` |
| D5 | P02.3 | `IfxGtm_TOM0_11_TOUT3_P02_3_OUT` |
| D6 | P02.5 | `IfxGtm_TOM0_13_TOUT5_P02_5_OUT` |
| D7 | P02.4 | `IfxGtm_TOM0_12_TOUT4_P02_4_OUT` |
| D8 | P02.6 | `IfxGtm_TOM0_14_TOUT6_P02_6_OUT` |
| D9 | P02.7 | `IfxGtm_TOM0_15_TOUT7_P02_7_OUT` |
| D11 | P10.3 | `IfxGtm_TOM0_3_TOUT105_P10_3_OUT` |
| D12 | P10.1 | `IfxGtm_TOM0_1_TOUT103_P10_1_OUT` |

D4 is not in the list, because it is P02.2 on the TC334 kit and P10.4 on the TC375 kit.

Sources: figures 5 (X2) and 7 (Arduino) of the [TC334](https://www.infineon.com/assets/row/public/documents/10/44/infineon-aurix-tc334-lite-kit-usermanual-en.pdf) and the [TC375](https://www.infineon.com/assets/row/public/documents/10/44/infineon-aurix-tc375-lite-kit-usermanual-en.pdf) board manual, the port tables of the device manuals, and the pin maps of iLLD.

## CAN

Classic CAN with 500 kbit/s. `Inputs` is frame 0x121, every 10 ms, two bytes, lowest byte first:

| Bits | Signal | |
|---|---|---|
| 0 to 11 | `Potentiometer` | 4095 is 3.3 V |
| 12 | `Button1` | 1 while BUTTON1 is pressed, not filtered |
| 13 | `Led1` | 1 while LED1 is on |
| 14 | `Led1Enabled` | the XCP parameter |
| 15 | | free |

With the potentiometer in the middle, the button down and LED1 on, the frame is `121#0078`. Each kit has only one button for programs, the other one is the reset.

The source is [`common/SwitchPwmXCP.dbc`](common/SwitchPwmXCP.dbc). The build makes the C header with the signal positions from it, and writes a DBC file next to each ELF file.

## XCP

| Name | Kind | Meaning |
|---|---|---|
| `led1Enabled` | parameter, 1 after a reset | 0 switches LED1 off, and presses have no effect. After 1, LED1 stays off until the next press |
| `X2_28_enabled` to `X2_38_enabled` | parameter, 1 after a reset | 0 switches this LED off |
| `X2_28_duty_pct` to `X2_38_duty_pct` | parameter | brightness, 0 to 100 % |
| `led1`, `button1`, `potentiometer` | measurement | as in the frame |

## The same program, three ways

`common` has the code of the four tasks, and calls no operating system. They are, from high to low priority: the button every 5 ms, the lights at a press and every 10 ms, the inputs on CAN every 10 ms, and XCP every 1 ms.

| | [FreeRTOS](FreeRTOS/Cpu0_Main.c) | [ChibiOS](ChibiOS/Cpu0_Main.c) | [Trampoline](Trampoline/Cpu0_Main.c) |
|---|---|---|---|
| The press wakes the lights with | a task notification | an event flag of the thread | an OSEK event |
| The lights wait 10 ms with | the timeout of `ulTaskNotifyTake` | the timeout of `chEvtWaitAnyTimeout` | an alarm that sets a second event |
| Two tasks share CAN with | a mutex, priority inheritance | a mutex, priority inheritance | a resource, priority ceiling |
| Tasks are made | in `core0_main` | in `core0_main`, which becomes the XCP thread | in the [OIL file](Trampoline/SwitchPwmXCP.oil) |

[`../common`](../common) has what this example shares with SimpleXCPBlink: the start of CPU0 and the settings of the kernels.

## Build and run

```sh
make -C examples/rtos/SwitchPwmXCP -j4 TRICORE_GCC=/path/to/bin/tricore-elf-
make -C examples/rtos/SwitchPwmXCP test TRICORE_GCC=/path/to/bin/tricore-elf- TRICORE_SIM=/path/to/tricore-sim
tricore-sim run examples/rtos/SwitchPwmXCP/FreeRTOS/SwitchPwmXCP_FreeRTOS_TC375.elf --can-rate 500k --set POT=1.65V --press BUTTON1@100ms..150ms --watch P33.2,P33.4 --changes 4 --time 300ms
```

The folder of each system has the same goals, and a `CMakeLists.txt`. The program ran on tricore-sim, not on a real board.
