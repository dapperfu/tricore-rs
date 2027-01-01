# Examples for both AURIX Lite Kits

Fifteen programs for the boards KIT_A2G_TC375_LITE and KIT_A2G_TC334_LITE, and two more in [`can`](can), sorted by category as in [DEVKIT-MPC5744P-Examples](https://github.com/dapperfu/DEVKIT-MPC5744P-Examples). They use iLLD and no operating system. The CPUs sleep between the ticks of a 1 ms timer.

Each example has an automatic test on tricore-sim. None of them has run on a real board yet.

The same source is built for both. What differs is in `KitBoard.h` of each kit. [KIT_A2G_TC334_LITE](../KIT_A2G_TC334_LITE/README.md) and [KIT_A2G_TC375_LITE](../KIT_A2G_TC375_LITE/README.md) have the examples for one kit alone.

**Start with [`applications/Full_Board_Demo`](applications/Full_Board_Demo)**, which shows the whole board. The others show one topic each.

| Example | Shows | Wires |
|---|---|---|
| [`basics/Hello_World`](basics/Hello_World) | LED1 blinks, LED2 is on while BUTTON1 is pressed | |
| [`basics/Blink6`](basics/Blink6) | six LEDs at connector X2, with a frequency, a duty cycle and a switch each over XCP, and the raw value of the potentiometer on CAN | six LEDs, see below |
| [`analog/ADC_Pot`](analog/ADC_Pot) | the LEDs show the position of the potentiometer, the UART its voltage | |
| [`analog/Die_Temperature`](analog/Die_Temperature) | the temperature of the chip on the UART, LED2 warns above 100 °C | |
| [`timers/GTM_PWM_Pot`](timers/GTM_PWM_Pot) | the potentiometer dims LED1 | |
| [`timers/GTM_PWM_Measure`](timers/GTM_PWM_Measure) | the GTM measures its own PWM signal, BUTTON1 changes the signal | D5 to D2 |
| [`timers/GPT12_Timer_Interrupt`](timers/GPT12_Timer_Interrupt) | LED1 from a timer that reloads itself | |
| [`communication/UART_Shell`](communication/UART_Shell) | commands on the USB serial port: `help`, `led1 on`, `led1 off`, `led2 on`, `led2 off`, `status` | |
| [`communication/SPI_Loopback`](communication/SPI_Loopback) | QSPI1 as master and QSPI2 as slave exchange 16 bytes | four, see below |
| [`system/DMA_CRC`](system/DMA_CRC) | DMA copies a block and the FCE checks it, BUTTON1 causes an error | |
| [`safety/SMU_Alarm`](safety/SMU_Alarm) | BUTTON1 raises an alarm, which the SMU answers with an interrupt | |
| [`safety/Watchdog_Reset`](safety/Watchdog_Reset) | BUTTON1 makes the program hang, the watchdog resets the chip, and the program names the cause | |
| [`applications/Buttons_Pot_CAN`](applications/Buttons_Pot_CAN) | button, potentiometer and LEDs on CAN and XCP | |
| [`applications/LED_Blink_XCP`](applications/LED_Blink_XCP) | blink rates and waves that an XCP master sets, also on CAN | |
| [`applications/Full_Board_Demo`](applications/Full_Board_Demo) | both LEDs, button, potentiometer, serial port, temperature, EEPROM and all CPUs, on CAN and XCP | |

`SPI_Loopback` needs these wires between the Arduino header and the mikroBUS socket:

| Signal | Arduino | mikroBUS |
|---|---|---|
| clock | D13 (P10.2) | SCK (P15.8) |
| master to slave | D11 (P10.3) | MOSI (P15.6) |
| slave to master | D12 (P10.1) | MISO (P15.7) |
| select | D10 (P10.5) | RX (P15.1) |

`Blink6` needs six LEDs, each with a resistor of 470 ohm, from these pins of X2 to the ground at X2.40. The pins are the same on both boards:

| Pin | Pad | At the start | XCP parameters |
|---|---|---|---|
| X2.28 | P33.0 | 1 Hz | `X2_28_enabled`, `X2_28_freq_hz`, `X2_28_duty_pct` |
| X2.30 | P33.2 | 1/2 Hz | `X2_30_...` |
| X2.32 | P33.4 | 1/4 Hz | `X2_32_...` |
| X2.34 | P33.6 | 1/8 Hz | `X2_34_...` |
| X2.36 | P33.8 | 1/16 Hz | `X2_36_...` |
| X2.38 | P33.10 | 1/32 Hz | `X2_38_...` |

The even pins are the inner row of X2. **X2.39, beside the ground, is 3.3 V.** P33.8 is also RX of Shield2Go 1, which must stay empty. CAN frame 0x4F0 has the result of the converter, 0 to 4095, in two bytes every 10 ms, the lowest byte first.

The serial port has 115200 bit/s.

## The whole board

`Full_Board_Demo` needs no wires except the CAN bus:

| Part | What it does |
|---|---|
| LED1 | has the brightness of the potentiometer, or a fixed one from CAN or XCP |
| LED2 | is switched by BUTTON1, by a CAN frame, over XCP, or by the key `t` on the serial port |
| LED3 | is the reset lamp. The chip drives it, not the program |
| Serial port | a line with all values every second |
| EEPROM, only on the TC375 kit | holds the address of the board (EUI-48), the number of starts, and the settings of LED1 and the wave. The key `s` or XCP stores the settings, and the next start has them again |
| CPU1, CPU2, or CPU0 on the TC334 | a sine wave, whose frequency is an XCP parameter, and a filter for the potentiometer |
| CAN | `Inputs` (0x150) every 10 ms, `Health` (0x151) every 100 ms, `Board` (0x153) every second, `Command` (0x152) from outside |
| XCP | fifteen measurements and five parameters |

```sh
make -C examples/shared/applications/Full_Board_Demo -j4 tc375 TRICORE_GCC=/path/to/bin/tricore-elf-
# LED2 off, and LED1 fixed at 25 %
tricore-sim run examples/shared/applications/Full_Board_Demo/Full_Board_Demo_TC375.elf --can-rate 500k --set POT=1.65V --press BUTTON1@300ms --can-send 152#0101FA00@600ms --time 1100ms
```

The settings survive a reset. Here LED1 is fixed at 25 %, stored, and has 25 % again after the reset:

```sh
tricore-sim run examples/shared/applications/Full_Board_Demo/Full_Board_Demo_TC375.elf --can-rate 500k --can-send 152#0001FA00@100ms --uart-in s@150ms --press RESET@300ms..310ms --time 400ms
```

In the simulator, each run begins with a new EEPROM and the address 00-04-A3-12-34-56, the example of its data sheet. A real board has its own.

## Build and test

The commands start in the root of the project. [The README of all examples](../README.md) names the tools that the build needs.

```sh
make -C examples Hello_World TRICORE_GCC=/path/to/bin/tricore-elf-
tricore-sim run examples/shared/basics/Hello_World/Hello_World_TC375.elf --press BUTTON1@300ms --time 1s
make -C examples test-Hello_World test-xcp-LED_Blink_XCP TRICORE_GCC=/path/to/bin/tricore-elf- TRICORE_SIM=/path/to/tricore-sim
```

`test-NAME` runs `scenarios/NAME.toml`, which also turns the potentiometer, presses the button and places the wires. `test-xcp-NAME` runs `sil_test.py` of an application: it connects, measures and calibrates over XCP with frames that are planned in advance. Neither needs a CAN interface.

Each example also has its own Makefile and `CMakeLists.txt`. `make` in its folder builds `NAME_TC375.elf` and `NAME_TC334.elf` there, the second for the TC334 Lite Kit, and for `Blink6` and the three applications the A2L and DBC files. `make tc375` builds only the first, and `make cmake-tc375` does it with CMake. `make test` runs all tests of the example, and `make help` shows the other goals.

## CAN and XCP

`Blink6` and the three applications use classic CAN with 500 kbit/s. XCP commands have the identifier 0x7E0, responses and measurements 0x7E1. The time of a measurement is the time at which its frame arrives, because the packets carry no time stamp.

The DBC file of an example describes its frames. The build copies it to `NAME_TC375.dbc` next to the ELF file. The A2L file describes its parameters and measurements, but has no addresses. The build writes the addresses of the program into a copy, `NAME_TC375.a2l`. **Use this copy in an XCP tool, and load it again after each build.**

With a SocketCAN interface, an XCP tool connects to the simulated board. This is a session with `xcp-client` of [xcp-tools-rs](https://github.com/dapperfu/xcp-tools-rs):

```sh
tricore-sim run examples/shared/applications/LED_Blink_XCP/LED_Blink_XCP_TC375.elf --can CAN=vcan0 --time 60s

# in another terminal
xcp-client --a2l examples/shared/applications/LED_Blink_XCP/LED_Blink_XCP_TC375.a2l --transport socketcan --target vcan0 --cto-id 0x7E0 --dto-id 0x7E1 --connect
```

## Not covered

- Ethernet: tricore-sim has no model of it, so an example could not be tested.
- LIN: the board has no LIN transceiver.

## Add an example

`common` has the code that the examples share: `board`, `idle`, `uart`, `pot`, `pwm`, `eeprom`, `can`, `signal` and `xcp`. Create a folder in a category, and add a line to [`examples.mk`](examples.mk) with its boards and the folders of `common` that it needs. An example for one board goes into the folder of its kit, which has such a file too. Copy the `Makefile` and the `CMakeLists.txt` of another example into the folder, and change the name in the second. Then write `scenarios/NAME.toml`, or `scenarios/NAME_TC334.toml` for an example that only the TC334 has.
