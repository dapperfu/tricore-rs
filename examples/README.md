# Examples

Firmware for tricore-sim and for SIL tests. Everything is built from source, out of tree, into `target/examples`.

- `illd_release_tc3x` is the iLLD 1.23.0 release of Infineon as a submodule. It is never changed.
- `KIT_A2G_TC375_LITE` has fifteen examples for the AURIX TC375 Lite Kit. [`Full_Board_Demo`](KIT_A2G_TC375_LITE/applications/Full_Board_Demo) shows the whole board, and [the README](KIT_A2G_TC375_LITE/README.md) lists the others.
- `can` has two more for the same board, with interrupts: a heartbeat on classic CAN and one on CAN FD, both with XCP.
- `mk` has the build: the toolchain, the devices of iLLD, the list of examples and the rules.

## Build

The build needs GNU make, Python 3 and GCC 11.3.0 for TriCore. `TRICORE_GCC` is the prefix of its tools.

```sh
git submodule update --init examples/illd_release_tc3x
make -C examples -j4 all TRICORE_GCC=/path/to/bin/tricore-elf-
```

| Target | Result |
|---|---|
| `all` | everything below |
| `illd` | `target/examples/gcc/lib/DEVICE/libilld.a` with every iLLD module, for each of the eight devices |
| `examples` | all ELF files, `target/examples/gcc/NAME.elf`, with the A2L and DBC files of those that have a bus |
| `NAME` | one example, for example `make -C examples heartbeat` |
| `check` | the check for description files and Makefiles, and its tests. It needs no compiler for TriCore |
| `test` | runs the ELF files on tricore-sim and compares them with `scenarios`, and tests those with XCP over XCP |
| `clean-NAME` | removes the files of one example |
| `list`, `clean`, `help` | |

Each example in `can` and `KIT_A2G_TC375_LITE` also has a Makefile in its own folder:

```sh
make -C examples/can/heartbeat -j4 TRICORE_GCC=/path/to/bin/tricore-elf-
```

| Target | Result |
|---|---|
| none | `NAME.elf` in `target/examples/gcc`, `NAME.dbc` if the example uses CAN, `NAME.a2l` if it uses XCP |
| `a2l`, `dbc` | only this file. `dbc` needs no compiler for TriCore |
| `test` | the tests of this example |
| `clean`, `help` | |

These Makefiles call `examples/Makefile`, so the rules are in one place. Paths in variables must be absolute.

Another toolchain is another file `mk/toolchain-NAME.mk`, selected with `TOOLCHAIN=NAME`. It sets the tools, the flags and the linker script.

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
| `heartbeat` | TC37x | `KIT_A2G_TC375_LITE` | `heartbeat.dbc` and `heartbeat.a2l` in `can/heartbeat` |
| `heartbeat_fd` | TC37x | `KIT_A2G_TC375_LITE` | `heartbeat_fd.dbc` and `heartbeat_fd.a2l` in `can/heartbeat_fd` |
| `Full_Board_Demo`, `Buttons_Pot_CAN`, `LED_Blink_XCP` | TC37x | `KIT_A2G_TC375_LITE` | `NAME.dbc` and `NAME.a2l` in `KIT_A2G_TC375_LITE/applications/NAME` |
| the other twelve of `KIT_A2G_TC375_LITE` | TC37x | `KIT_A2G_TC375_LITE` | none needed |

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

Each file in `scenarios` runs the ELF file of the same name and states what must happen: all CPUs start, the LEDs change, and the CAN frames have these bytes. `test-NAME` runs one of them. BlinkyLed needs more than a minute, because its six CPUs write to the ports without a pause. The others need a few seconds.

### CAN

Both CAN examples send a `Status` frame (0x100) every 100 ms and toggle LED1. A `Command` frame (0x200) switches LED2: 0 off, 1 on, 2 toggle. In `heartbeat_fd` the next `Status` frame also returns the two tokens of the command. `heartbeat` uses classic CAN with 500 kbit/s. `heartbeat_fd` uses CAN FD with 500 kbit/s and 2 Mbit/s.

Both also speak XCP in classic frames, with the commands on 0x7E0 and the responses on 0x7E1. The parameter `statusPeriodMs` sets the period of the `Status` frame.

Without an interface, `--can-rate` joins the bus as a node that acknowledges the frames:

```sh
tricore-sim run $E/heartbeat.elf --can-rate 500k --can-send 200#01@250ms --press BUTTON1@400ms --time 1s
tricore-sim run $E/heartbeat_fd.elf --can-rate 500k/2M --can-send 200##1020000000DF0FECA40302010@250ms --time 1s
```

With a SocketCAN interface, other programs take part. `CAN` is the name of the CAN network of the board.

```sh
sudo ip link add dev vcan0 type vcan
sudo ip link set vcan0 mtu 72 up
tricore-sim run $E/heartbeat.elf --can CAN=vcan0 --time 60s

# in other terminals, with can-utils and cantools
candump vcan0 | cantools decode examples/can/heartbeat/heartbeat.dbc
cansend vcan0 200#01
```

For `heartbeat_fd`, use its own DBC file and `cansend vcan0 200##1020000000DF0FECA40302010`. An MTU of 72 lets CAN FD frames through.

## Description files

Every example that uses a bus has its description next to the source: CAN a `.dbc`, LIN an `.ldf`, XCP or CCP an `.a2l`, FlexRay a FIBEX `.xml` or `.arxml`. `make check` fails when one is missing. It reads the own sources of the examples, not the driver library.

The DBC file is the only place for identifiers, lengths and signal positions. The build makes a C header from it with `tools/dbc_header.py`, so the firmware cannot differ from the database. Then it copies the DBC file next to the ELF file, where aurix-tc375-sil finds it.

The A2L file has the names, types and limits of the values, but no addresses. The build writes the addresses of the ELF file into a copy in `target/examples` with `tools/a2l_addresses.py`. It stops when a name is missing or a type has another size.

## Add an example

1. Create a folder with the sources. A file named as in the base framework of the device, such as `Cpu0_Main.c`, replaces that file. The rest comes from the base framework.
2. Add the example to `mk/examples.mk`. `make check` reports an example that is not in this list. It skips `AURIX_code_examples`, which has programs of Infineon.
3. Add the description files of its buses.
4. Add a `Makefile` to the folder, which includes `mk/example.mk` by its relative path, as in `can/heartbeat/Makefile`. The folder must have the name of the example. `make check` reports an example without a Makefile.
