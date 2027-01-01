# SimpleXCPBlink

LED1 (P00.5) blinks with 1 Hz on both AURIX Lite Kits, with three operating systems. An XCP master sees the LED and can switch the blinking off.

| XCP name | Kind | Meaning |
|---|---|---|
| `led` | measurement | 1 while the LED is on |
| `ledEnabled` | parameter, 1 after a reset | 0 switches the LED off, at the next half period at the latest |

Commands are on CAN identifier 0x7E0 and responses on 0x7E1, with 500 kbit/s. The DAQ event comes every 10 ms.

## The same program, three ways

`common` has the program: `App_init`, `App_blink` every 500 ms and `App_poll` every 1 ms, which answers the XCP master. It calls no operating system. The A2L file, the DBC file and the test over XCP are there too. Each folder only says when the two functions run.

| | How LED1 gets its time | Files |
|---|---|---|
| [`FreeRTOS`](FreeRTOS/Cpu0_Main.c) | a task with a loop and `vTaskDelayUntil` | `Cpu0_Main.c`, `FreeRTOSConfig.h` |
| [`ChibiOS`](ChibiOS/Cpu0_Main.c) | a thread with a loop and `chThdSleepUntilWindowed`. `main` becomes the XCP thread | `Cpu0_Main.c`, `chconf.h` |
| [`Trampoline`](Trampoline/Cpu0_Main.c) | an alarm in the [OIL file](Trampoline/SimpleXCPBlink.oil) activates a task, which has no loop and ends | `Cpu0_Main.c`, `SimpleXCPBlink.oil` |

The ports are in [`ports`](../../../ports/README.md), with their limits and the licenses of the systems.

## Build

Once, for the systems and for goil, which makes C files from the OIL file:

```sh
git submodule update --init examples/illd_release_tc3x third-party/FreeRTOS third-party/ChibiOS third-party/trampoline
git -C third-party/FreeRTOS submodule update --init FreeRTOS/Source
make -C examples goil
```

`make goil` loads goil 3.1.16 from the link in the README of Trampoline, checks the MD5 that is given there, and puts it into `target/goil`. It needs curl and unzip, and works on Linux with 64 bits. On another computer, set `GOIL=/path/to/goil`.

```sh
make -C examples/rtos/SimpleXCPBlink -j4 TRICORE_GCC=/path/to/bin/tricore-elf-
make -C examples/rtos/SimpleXCPBlink test TRICORE_GCC=/path/to/bin/tricore-elf- TRICORE_SIM=/path/to/tricore-sim
```

The folder of each system has the same goals, and a `CMakeLists.txt`. The files are `SimpleXCPBlink_SYSTEM_TC334` and `SimpleXCPBlink_SYSTEM_TC375` with `.elf`, `.a2l` and `.dbc`.

## Run

```sh
tricore-sim run examples/rtos/SimpleXCPBlink/FreeRTOS/SimpleXCPBlink_FreeRTOS_TC375.elf --time 3s
```

With `--can CAN=vcan0`, an XCP master connects over SocketCAN with the A2L file next to the ELF file. FreeRTOS and Trampoline make system calls all the time, and tricore-sim counts them as traps of class 6.
