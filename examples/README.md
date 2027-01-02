# Examples

Firmware for tricore-sim and for SIL tests. Everything is built from source. The examples of this project are built in their own folders, and the programs and libraries of iLLD in `target/examples`.

- `illd_release_tc3x` is the iLLD 1.23.0 release of Infineon as a submodule. It is never changed.
- `shared` has seventeen examples for both the AURIX TC375 and the TC334 Lite Kit. [`Full_Board_Demo`](shared/applications/Full_Board_Demo) shows the whole board, and [the README](shared/README.md) lists the others. Two in `shared/can` use interrupts: a heartbeat on classic CAN and one on CAN FD.
- `KIT_A2G_TC334_LITE` has [three examples](KIT_A2G_TC334_LITE/README.md) for the TC334 Lite Kit alone, and `KIT_A2G_TC375_LITE` has [one](KIT_A2G_TC375_LITE/README.md) for the TC375 Lite Kit.
- `rtos` has two programs with three operating systems each, FreeRTOS, ChibiOS and Trampoline: [a blinking LED](rtos/SimpleXCPBlink/README.md), and [a switch, six PWM LEDs, CAN and XCP](rtos/SwitchPwmXCP/README.md). Their sources are in `third-party` and their ports in [`ports`](../ports/README.md).
- `mk` has the build: the toolchain, the devices of iLLD, the list of examples and the rules. `cmake` has what the `CMakeLists.txt` of each example shares.

## Build

The build needs GNU make, Python 3 and GCC 11.3.0 for TriCore. CMake 3.20 is optional. `TRICORE_GCC` is the prefix of its tools.

```sh
git submodule update --init examples/illd_release_tc3x
make -C examples -j4 TRICORE_GCC=/path/to/bin/tricore-elf-
```

The examples in `rtos` are part of `all`, `tc334` and `tc375`. They need three more submodules and goil, see [their README](rtos/SimpleXCPBlink/README.md#build). To build without them, name the examples you want.

| Target | Result |
|---|---|
| none, `all` | the next two, and `check` |
| `illd` | `target/examples/gcc/lib/DEVICE/libilld.a` with every iLLD module, for each of the eight devices |
| `examples` | all ELF files, with the A2L and DBC files of those that have a bus |
| `tc334`, `tc375` | the shared examples for this board and its own, each in its own folder |
| `cmake-tc334`, `cmake-tc375` | the same with CMake |
| `NAME`, `NAME_TC334` | one example for the TC375 or the TC334, for example `make -C examples heartbeat_TC334` |
| `goil` | fetches goil for the examples with Trampoline |
| `check` | the check for description and build files, and its tests. It needs no compiler for TriCore |
| `test` | runs the ELF files on tricore-sim and compares them with `scenarios`, and tests those with XCP over XCP |
| `clean-NAME` | removes the files of one example |
| `list`, `clean`, `help` | |

### One example

Each example in `shared` and in the folder of a kit also has a Makefile in its own folder:

```sh
make -C examples/shared/can/heartbeat -j4 TRICORE_GCC=/path/to/bin/tricore-elf-
```

| Target | Result |
|---|---|
| none, `all` | `NAME_TC334.elf` and `NAME_TC375.elf` next to the Makefile, or one of them in the folder of a kit, with a DBC file of the same name if the example uses CAN, and an A2L file if it uses XCP |
| `tc334`, `tc375` | the files for this board |
| `cmake-tc334`, `cmake-tc375` | the same with CMake |
| `a2l`, `dbc` | only these files. `dbc` needs no compiler for TriCore |
| `test`, `test-tc334`, `test-tc375` | the tests of this example |
| `clean`, `help` | |

Objects are in `build_tc334` and `build_tc375`. Git ignores both folders and the files that are built.

These Makefiles call `examples/Makefile`, so the rules are in one place. Paths in variables must be absolute.

### CMake

The `CMakeLists.txt` of an example builds it for one board. The name of the build folder selects the board. Another folder needs `-DBOARD=TC334` or `-DBOARD=TC375`.

```sh
cd examples/shared/can/heartbeat
cmake -B build_tc334 -DTRICORE_GCC=/path/to/bin/tricore-elf-
cmake --build build_tc334
```

CMake asks `examples/Makefile` for the sources and the flags when it configures, and lets it build the iLLD library, so it needs GNU make with every generator. After a new source file, run `cmake -B` again. `make cmake-tc334` always does. Both builds write the same ELF file.

Another toolchain is another file `mk/toolchain-NAME.mk`, selected with `TOOLCHAIN=NAME`. It sets the tools, the flags and the linker script. CMake also needs `cmake/toolchain-NAME.cmake`.

## Examples

| Name | Device | Runs on | Description files |
|---|---|---|---|
| `BaseFramework_TC33A` | TC33x | `KIT_A2G_TC334_LITE` | none needed |
| `BaseFramework_TC33AED` | TC33x ED | no model | none needed |
| `BaseFramework_TC35A` | TC35x | no model | none needed |
| `BaseFramework_TC36A` | TC36x | `--device TC36x`, no board | none needed |
| `BaseFramework_TC37A` | TC37x | `KIT_A2G_TC375_LITE` | none needed |
| `BaseFramework_TC37AED` | TC37x ED | no model | none needed |
| `BaseFramework_TC38A` | TC38x | `--device TC38x`, no board | none needed |
| `BaseFramework_TC39B` | TC39x B | `KIT_A2G_TC397_TFT` | none needed |
| `BlinkyLed_TC39x` | TC39x B | `KIT_A2G_TC397_TFT` | none needed |
| `heartbeat`, `heartbeat_fd` | TC37x, TC33x | both Lite Kits | `NAME.dbc` and `NAME.a2l` in `shared/can/NAME` |
| `Blink6` | TC37x, TC33x | both Lite Kits | `NAME.dbc` and `NAME.a2l` in `shared/basics/NAME` |
| `Full_Board_Demo`, `Buttons_Pot_CAN`, `LED_Blink_XCP` | TC37x, TC33x | both Lite Kits | `NAME.dbc` and `NAME.a2l` in `shared/applications/NAME` |
| the other eleven in `shared` | TC37x, TC33x | both Lite Kits | none needed |
| `SimpleXCPBlink_FreeRTOS`, `SimpleXCPBlink_ChibiOS`, `SimpleXCPBlink_Trampoline` | TC37x, TC33x | both Lite Kits | `SimpleXCPBlink.dbc` and `SimpleXCPBlink.a2l` in `rtos/SimpleXCPBlink/common` |
| `SwitchPwmXCP_FreeRTOS`, `SwitchPwmXCP_ChibiOS`, `SwitchPwmXCP_Trampoline` | TC37x, TC33x | both Lite Kits | `SwitchPwmXCP.dbc` and `SwitchPwmXCP.a2l` in `rtos/SwitchPwmXCP/common` |
| `Multicore_Blink` | TC37x | `KIT_A2G_TC375_LITE` | none needed |
| `Task_Scheduler`, `Stack_Monitor`, `Flash_Settings` | TC33x | `KIT_A2G_TC334_LITE` | none needed |

tricore-sim has no model of TC33x ED, TC35x and TC37x ED. Firmware for these three devices builds, but does not run. TC36x and TC38x have a model but no board definition, so `--device` selects them.

## Run

The commands start in the root of the project, with `tricore-sim` in the path.

```sh
E=target/examples/gcc
tricore-sim run $E/BaseFramework_TC33A.elf --board KIT_A2G_TC334_LITE --time 20ms
tricore-sim run $E/BaseFramework_TC36A.elf --device TC36x --time 20ms
tricore-sim run $E/BaseFramework_TC37A.elf --time 20ms
tricore-sim run $E/BaseFramework_TC38A.elf --device TC38x --time 20ms
tricore-sim run $E/BaseFramework_TC39B.elf --board KIT_A2G_TC397_TFT --time 20ms
tricore-sim run $E/BlinkyLed_TC39x.elf --board KIT_A2G_TC397_TFT --time 3s --watch P33.4,P33.5,P33.6,P33.7,P20.11,P20.12
```

A base framework starts all cores, synchronizes them and then loops. BlinkyLed toggles one pin for each core every second. The LEDs of the TC397 kit are on other pins, so `--watch` shows these.

### Test

```sh
make -C examples -j4 test TRICORE_GCC=/path/to/bin/tricore-elf- TRICORE_SIM=/path/to/tricore-sim
```

Each file in `scenarios` runs an ELF file and states what must happen: all CPUs start, the LEDs change, and the CAN frames have these bytes. `test-NAME` runs one of them, and `test-NAME_TC334` the same on the TC334 Lite Kit. BlinkyLed needs more than a minute, because its six CPUs write to the ports without a pause. The others need a few seconds.

### CAN

Both CAN examples send a `Status` frame (0x100), `heartbeat` every 50 ms and `heartbeat_fd` every 100 ms. LED1 toggles every 250 ms in `heartbeat`, and with each frame in `heartbeat_fd`. A `Command` frame (0x200) switches LED2: 0 off, 1 on, 2 toggle. In `heartbeat_fd` the next `Status` frame also returns the two tokens of the command. `heartbeat` uses classic CAN with 500 kbit/s. `heartbeat_fd` uses CAN FD with 500 kbit/s and 2 Mbit/s.

Both also speak XCP in classic frames, with the commands on 0x7E0 and the responses on 0x7E1. The parameter `statusPeriodMs` sets the period of the `Status` frame.

On the TC334 Lite Kit, take `NAME_TC334.elf` and add `--board KIT_A2G_TC334_LITE`.

Without an interface, `--can-rate` joins the bus as a node that acknowledges the frames:

```sh
tricore-sim run examples/shared/can/heartbeat/heartbeat_TC375.elf --can-rate 500k --can-send 200#01@250ms --press BUTTON1@400ms --time 1s
tricore-sim run examples/shared/can/heartbeat_fd/heartbeat_fd_TC375.elf --can-rate 500k/2M --can-send 200##1020000000DF0FECA40302010@250ms --time 1s
```

With a SocketCAN interface, other programs take part. `CAN` is the name of the CAN network of the board.

```sh
sudo ip link add dev vcan0 type vcan
sudo ip link set vcan0 mtu 72 up
tricore-sim run examples/shared/can/heartbeat/heartbeat_TC375.elf --can CAN=vcan0 --time 60s

# in other terminals, with can-utils and cantools
candump vcan0 | cantools decode examples/shared/can/heartbeat/heartbeat.dbc
cansend vcan0 200#01
```

For `heartbeat_fd`, use its own DBC file and `cansend vcan0 200##1020000000DF0FECA40302010`. An MTU of 72 lets CAN FD frames through.

## Description files

Every example that uses a bus has its description next to the source: CAN a `.dbc`, LIN an `.ldf`, XCP or CCP an `.a2l`, FlexRay a FIBEX `.xml` or `.arxml`. `make check` fails when one is missing. It reads the own sources of the examples, not the driver library.

The DBC file is the only place for identifiers, lengths and signal positions. The build makes a C header from it with `tools/dbc_header.py`, so the firmware cannot differ from the database. Then it copies the DBC file next to the ELF file, where aurix-tc375-sil finds it.

The A2L file has the names, types and limits of the values, but no addresses. The build writes the addresses of the ELF file into a copy next to the ELF file with `tools/a2l_addresses.py`. It stops when a name is missing or a type has another size.

## Add an example

1. Create a folder with the sources. A file named as in the base framework of the device, such as `Cpu0_Main.c`, replaces that file. The rest comes from the base framework.
2. Add a line to `examples.mk` in `shared` or in the folder of the kit, with the boards and the parts of `shared/common` that it needs. `make check` reports an example that is not in this list. It skips `AURIX_code_examples`, which has programs of Infineon.
3. Add the description files of its buses.
4. Add a `Makefile` to the folder, which includes `mk/example.mk` by its relative path, as in `shared/can/heartbeat/Makefile`. The folder must have the name of the example. Copy `shared/can/heartbeat/CMakeLists.txt` too, and change the name and the path in it. `make check` reports an example without one of them.
