# tricore-rs

`tricore-sim` runs firmware for Infineon AURIX TC3xx microcontrollers (TriCore TC1.6.2P) on a PC, for development and SIL tests. It is written in Rust, without `unsafe` code of its own.

Pads are a central part of it. Each pad has its driver, pull resistor, input buffer and package pin, and is part of a net together with the LEDs, buttons, transceivers and wires of the board. You can press a button, short a pad or break its driver, and see what the firmware reads.

**[Run it in the browser](https://dapperfu.github.io/tricore-rs/sil/)**: the AURIX TC375 Lite Kit with ten programs in one HTML file. See [Web page](#web-page).

Nothing here was ever compared with real hardware. Read [Limits](#limits) before you rely on a result.

## Start

```sh
cargo build --release -p tricore-cli
target/release/tricore-sim run crates/tricore-firmware/elf/blinky.elf --time 1500ms
```

```
  0.000000000  reset   PowerOn
  0.500002480  P00.5   low  LED1 on
  0.999997460  P00.5   high  LED1 off
  1.499992470  P00.5   low  LED1 on

stopped at 1.5 s: time limit
CPU0    150000000 instructions, at 0x80000442 <wait+0x4>
```

Rust 1.90 or later is required. `make deb` and `make win` build packages, see [Makefile](Makefile).

`make guided` builds `target/guided/tricore-sim`, which is about 20 % faster and gives the same results. It records runs of the test programs and lets the compiler optimize for them. It takes two release builds and needs `rustup component add llvm-tools`. The packages contain this build.

| Command | Purpose |
|---|---|
| `run` | Run firmware and report pads, LEDs, serial text, CAN frames and traps |
| `test` | Run scenario files and compare the result with them |
| `pads` | Show how every pad is configured and driven |
| `gdb` | Let GDB control the firmware |
| `disasm`, `inspect` | Show the code, memory, boot headers and symbols of a file |
| `devices`, `boards`, `capabilities` | List what is modeled, and what is not |

`tricore-sim COMMAND --help` lists the options. Firmware can be ELF, Intel HEX or S-record.

## Devices and boards

| Device | CPUs | State |
|---|---|---|
| TC33x | 1 | runs |
| TC36x | 2 | runs, no board |
| TC37x | 3 | runs, tested most |
| TC38x | 4 | runs, no board |
| TC39x | 6 | runs |
| TC35x, TC33x ED, TC37x ED | | no definition |

Boards: `KIT_A2G_TC375_LITE` (default), `KIT_A2G_TC334_LITE`, `KIT_A2G_TC397_TFT` and `ShieldBuddy_TC375`. `--device TC37x --package LQFP176` takes a bare device instead.

Modeled peripherals: ports, SCU with clocks, watchdogs and external requests, STM, interrupt router, DMA, ASCLIN, QSPI, I2C, MCMCAN, CCU6, GPT12, GTM (TOM, ATOM, TIM), EVADC, SMU, MTU, FCE and flash programming. Many are partial: `tricore-sim capabilities --limits` says where.

Firmware that uses something without a model stops with exit status 4 and the name of the register. It does not run on with a wrong value, unless `--allow-unsupported` is given.

## Pads

Names are pads (`P00.5`, `AN0`) or parts of the board (`LED1`, `BUTTON1`, `POT`, `X1.3`).

```sh
F=crates/tricore-firmware/elf
tricore-sim run $F/button.elf --press BUTTON1@20ms..40ms --time 60ms
tricore-sim run $F/blinky.elf --fault LED1=short:VDD@200ms --time 600ms
tricore-sim run $F/adc_led.elf --set POT=1.5V --time 20ms
tricore-sim run $F/blinky.elf --watch P00.5 --vcd blinky.vcd
tricore-sim pads $F/can_pads.elf --time 20ms
```

```
PAD    PIN  MODE            FUNCTION         CHIP       NET     READS   FROM            BOARD
AN0    67   analog          EVADC.G0CH0      -          1.65 V  1.65 V  POT             POT
P00.5  16   push-pull       GPIO             high       high    1                       LED1
P14.1  143  input, pull-up                   weak high  high    1       USB_UART        USB_UART.RXA
P20.8  126  push-pull       ALT5 CAN0.TXD00  high       high    1                       CAN.TXD00
```

Two drivers that disagree give `contention`, and an LED there is `unknown`.

## CAN and SocketCAN

`--can NETWORK=INTERFACE` links a CAN network of the board to any SocketCAN interface. The network of each board is named `CAN`. This needs Linux.

```sh
sudo ip link add dev vcan0 type vcan
sudo ip link set vcan0 mtu 72 up
tricore-sim run examples/shared/can/heartbeat/heartbeat_TC375.elf --can CAN=vcan0 --time 60s
candump vcan0        # in another terminal
```

- The link is a node on the simulated bus. It acknowledges frames even if nobody listens on the host, unless `--can-rate CAN=500k,silent` is given.
- With a live interface the simulation keeps to real time. `--pace fast` turns this off.
- An interface of a real bus needs `--allow-physical-can`, because its frames reach real devices.
- `--can-record` keeps the frames from the host. `--can-replay` repeats the same run without an interface.
- `--can-rate 500k --can-send 200#01@250ms` works without any interface.

## Scenarios

A scenario is a TOML file with firmware, steps in time and expectations. The files in [scenarios](scenarios) cover the firmware of this project, those in [examples/scenarios](examples/scenarios) the examples.

```sh
tricore-sim test scenarios/*.toml
```

Exit status: 0 success, 1 an expectation is not met, 2 wrong command line or scenario, 3 the firmware cannot be loaded, 4 no model, 5 the simulation failed.

## GDB

```sh
tricore-sim gdb crates/tricore-firmware/elf/blinky.elf --port 1234
tricore-elf-gdb -ex 'target remote 127.0.0.1:1234' crates/tricore-firmware/elf/blinky.elf
```

Breakpoints, watchpoints, single steps, registers and memory work in the tests of this project, which speak the protocol directly. No TriCore GDB was tried.

## Examples

All examples run on the AURIX TC375 and the TC334 Lite Kit, unless a table says otherwise. They are built with GCC 11.3.0 for TriCore and the drivers of iLLD 1.23.0. Each has an automatic test on tricore-sim, and none has run on a real board yet.

### With CAN and XCP

Each has a DBC file for its CAN frames and an A2L file for XCP. Those marked **web** are in the [web page](#web-page).

| Example | System | What it does | On CAN | Over XCP | |
|---|---|---|---|---|---|
| [`Full_Board_Demo`](examples/shared/applications/Full_Board_Demo) | none | Both LEDs, button, potentiometer, serial port, temperature, EEPROM and all CPUs. **Start here** | inputs, health, board address; takes commands | brightness of LED1, wave, store in the EEPROM | web |
| [`Blink6`](examples/shared/basics/Blink6) | none | Six LEDs at connector X2 count in binary | potentiometer | switch, frequency and duty cycle of each LED | web |
| [`Buttons_Pot_CAN`](examples/shared/applications/Buttons_Pot_CAN) | none | The potentiometer dims LED1, the button switches LED2 | button, potentiometer and LEDs | highest brightness | web |
| [`LED_Blink_XCP`](examples/shared/applications/LED_Blink_XCP) | none | LEDs blink, and a sine, a square and a sawtooth wave run | waves, LEDs, button, potentiometer | each rate and each wave | web |
| [`heartbeat`](examples/shared/can/heartbeat) | none | LED1 toggles every 250 ms, and a command switches LED2, with CAN interrupts | status; takes commands | period of the status | |
| [`heartbeat_fd`](examples/shared/can/heartbeat_fd) | none | The same on CAN FD, with 500 kbit/s and 2 Mbit/s, but LED1 toggles with each frame | status; takes commands | period of the status | |
| [`SimpleXCPBlink`](examples/rtos/SimpleXCPBlink/README.md) | FreeRTOS, ChibiOS, Trampoline | LED1 blinks with 1 Hz | only XCP | blinking on or off | web |
| [`SwitchPwmXCP`](examples/rtos/SwitchPwmXCP/README.md) | FreeRTOS, ChibiOS, Trampoline | The button switches LED1, and the GTM dims six LEDs at X2 | potentiometer, button and LED1 in two bytes | LED1 allowed, switch and brightness of each LED | web |

### One topic each

Small programs without CAN and XCP, which also test the simulator. They are not in the web page.

| Example | Board | What it does |
|---|---|---|
| [`Hello_World`](examples/shared/basics/Hello_World) | both | LED1 blinks, and LED2 is on while the button is pressed |
| [`ADC_Pot`](examples/shared/analog/ADC_Pot) | both | The LEDs show the position of the potentiometer |
| [`Die_Temperature`](examples/shared/analog/Die_Temperature) | both | Temperature of the chip on the serial port |
| [`GTM_PWM_Pot`](examples/shared/timers/GTM_PWM_Pot) | both | The potentiometer dims LED1 |
| [`GTM_PWM_Measure`](examples/shared/timers/GTM_PWM_Measure) | both | The GTM measures its own PWM signal |
| [`GPT12_Timer_Interrupt`](examples/shared/timers/GPT12_Timer_Interrupt) | both | LED1 from a timer that reloads itself |
| [`UART_Shell`](examples/shared/communication/UART_Shell) | both | Commands on the serial port |
| [`SPI_Loopback`](examples/shared/communication/SPI_Loopback) | both | One QSPI module is the master of another |
| [`DMA_CRC`](examples/shared/system/DMA_CRC) | both | DMA copies a block, and the FCE checks it |
| [`SMU_Alarm`](examples/shared/safety/SMU_Alarm) | both | The button raises a safety alarm |
| [`Watchdog_Reset`](examples/shared/safety/Watchdog_Reset) | both | The program hangs, and the watchdog resets the chip |
| [`Multicore_Blink`](examples/KIT_A2G_TC375_LITE/basics/Multicore_Blink) | TC375 | Three CPUs, each with its own timer |
| [`Task_Scheduler`](examples/KIT_A2G_TC334_LITE/basics/Task_Scheduler) | TC334 | A table of periodic jobs, and the load of the CPU |
| [`Stack_Monitor`](examples/KIT_A2G_TC334_LITE/system/Stack_Monitor) | TC334 | The most that was ever used of the stacks |
| [`Flash_Settings`](examples/KIT_A2G_TC334_LITE/system/Flash_Settings) | TC334 | A setting in the data flash that survives a reset |

The base framework of iLLD for eight devices and its BlinkyLed for the TC39x are built too.

### Build and test

```sh
git submodule update --init examples/illd_release_tc3x
make -C examples Blink6 TRICORE_GCC=/path/to/bin/tricore-elf-
make -C examples test-Blink6 TRICORE_GCC=/path/to/bin/tricore-elf- TRICORE_SIM=$PWD/target/release/tricore-sim
```

Each folder also has a `Makefile` and a `CMakeLists.txt` of its own. Those with an operating system need [three more submodules and goil](examples/rtos/SimpleXCPBlink/README.md#build). The build takes CAN identifiers and signal positions from the DBC file, and writes the addresses into the A2L file. [The README of the examples](examples/README.md) has all goals. There is no LIN or FlexRay example yet.

## Operating systems

`SimpleXCPBlink` and `SwitchPwmXCP` exist three times, with the same application code. Only the file that says when it runs differs, so you can compare the systems side by side. All three are preemptive with fixed priorities, and here have a tick of 1 ms.

| | FreeRTOS | ChibiOS | Trampoline |
|---|---|---|---|
| Kind | the kernel V11, a small and widely used RTOS | ChibiOS/RT 8, a compact RTOS with many services | OSEK/VDX, the standard of car control units |
| Configured in | `FreeRTOSConfig.h` and calls in C | `chconf.h` and calls in C | an OIL file, from which goil makes C files before the build |
| Tasks are made | while the program runs, `xTaskCreateStatic` | while the program runs, `chThdCreateStatic` | before the build. None can be added later |
| `main` | makes the tasks, and ends when the scheduler starts | becomes a thread itself | starts the system, and ends there |
| A periodic task | never ends: a loop with `vTaskDelayUntil` | never ends: a loop with `chThdSleepUntilWindowed` | runs once and ends. An alarm activates it each time |
| One task wakes another with | a task notification | an event flag | an OSEK event, which only an extended task can wait for |
| Two tasks share CAN with | a mutex. Its owner inherits the priority of a task that waits | a mutex, the same way | a resource. Its owner gets the highest priority of its users at once, so no task ever waits for it |
| A switch on TriCore is | a system call (trap) | a function call | a system call (trap), as is every service |
| License | MIT | GPL 3, or commercial | GPL 2 |

**Which one?**

- **FreeRTOS** if you want the best known one, or a license that lets you keep your source closed.
- **ChibiOS** if switches must be cheap. It needs no trap for them.
- **Trampoline** if you want to see how an OSEK system works: all tasks and resources are known before the build, and a resource cannot deadlock.

The [ports](ports/README.md) for the TC3xx are part of this project. They run on CPU0 alone, interrupts do not nest, and they ran only on tricore-sim. An ELF file that contains ChibiOS or Trampoline is under its GPL when you pass it on.

## Board window

[aurix-tc375-sil](aurix-tc375-sil/README.md) and [aurix-tc334-sil](aurix-tc334-sil/README.md) show the AURIX TC375 and TC334 Lite Kit in a window while the firmware runs, with LEDs, buttons, CAN, XCP, a plot and a list of all IO. Both use the same source, [aurix-sil](aurix-sil/README.md), which is a separate Cargo project:

```sh
cd aurix-tc375-sil && cargo run --release
cd aurix-tc334-sil && cargo run --release
```

## Web page

[The web page](https://dapperfu.github.io/tricore-rs/sil/) is the whole simulator in one HTML file: the TC375 and the TC334 Lite Kit, tricore-rs as WebAssembly, ten of the [examples](examples/README.md) and a CAN bus of its own. A saved copy of `docs/sil/index.html` also works from disk. [The start page](https://dapperfu.github.io/tricore-rs/) has a link to each program.

- **Board**: the first list at the top. Each program is there for both boards.
- **Programs**: the second list. It has a line for each operating system, which opens to its programs:

  | Line | Programs |
  |---|---|
  | No RTOS | `Full_Board_Demo`, `Blink6`, `Buttons_Pot_CAN`, `LED_Blink_XCP` |
  | FreeRTOS | `SimpleXCPBlink`, `SwitchPwmXCP` |
  | ChibiOS | `SimpleXCPBlink`, `SwitchPwmXCP` |
  | Trampoline | `SimpleXCPBlink`, `SwitchPwmXCP` |

  **About Demo** in the page says what to try with each. None is an example of Infineon, but all contain drivers of iLLD. **Load file…** runs your own ELF, with its DBC and A2L files.
- **Controls**: POT, BUTTON1 and RESET, a CAN bus to watch and send on, an XCP client, and a list of all IO.
- **Links**: [`sil/?view=Both&can=signals#Full_Board_Demo`](https://dapperfu.github.io/tricore-rs/sil/?view=Both&can=signals#Full_Board_Demo) opens a program, a view (`Board`, `XCP` or `Both`) and a tab of the CAN panel (`frames` or `signals`). `board=TC334` selects that board. The name of a program with an operating system ends with it: `#SwitchPwmXCP_FreeRTOS`.
- Programs that wait for interrupts, such as these, run at about real time. One whose CPUs poll without a pause is much slower.
- There is no serial port, GDB server or recording. The board window has the last two.

The source is in [docs/wasm](docs/wasm). The built page is in Git as `docs/sil/index.html`, and GitHub Pages serves the folder `docs` of `main`. Build it again after a change to the simulator:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked
make web
cd docs/wasm && cargo test --release
```

`make web-programs TRICORE_GCC=/path/to/bin/tricore-elf-` builds its programs again, and `make sil-programs` those of the board windows.

## Benchmarks

[The benchmarks](https://dapperfu.github.io/tricore-rs/benchmarks.html) compare `tricore-sim` with QEMU, and show whole boards against real time, a single step and the read of one pad. In short, on the development PC:

- The examples for the TC375 Lite Kit run 9 to 2,000 times as fast as real time. `heartbeat`, whose CPUs poll a timer, is 16 times slower than real time.
- QEMU is 2 to 14 times faster at plain computation, and 4 times slower at calls. It has no ports, timers, ADC or CAN of AURIX.
- A turn of a loop that polls a pad takes 37 ns, a single step with the library 58 ns, and a step with GDB 15 µs.

[benchmarks](benchmarks) has the programs, which run unchanged on both, and the script. It needs `qemu-system-tricore`, and `heartbeat` from `make -C examples`:

```sh
cargo build --release -p tricore-cli
cargo build --release -p sim-mcu --example benchmark
QEMU=/path/to/qemu-system-tricore benchmarks/run.py
```

### GCC and LLVM

How much time of the TC375 Lite Kit `tricore-sim run --pace fast` covers in 10 s on the development PC, for the same programs from two compilers at `-O2`:

| Program | GCC 13.4.1 | LLVM 24 | LLVM against GCC |
|---|---|---|---|
| `LED_Blink_XCP` | 132 s | 132 s | 0.0 % |
| `Full_Board_Demo` | 124 s | 126 s | +1.0 % |
| `SwitchPwmXCP_FreeRTOS` | 114 s | 111 s | −3.0 % |
| `Hello_World` | 4,659 s (1.3 h) | 4,786 s (1.3 h) | +2.7 % |
| `Multicore_Blink` | 32,885 s (9.1 h) | 33,577 s (9.3 h) | +2.1 % |
| `heartbeat` | 1.46 s | 1.47 s | +1.1 % |

- The compiler hardly matters for the speed of the simulation. The same program differs by 1 to 5 % from run to run, about as much as the compilers do. Only `SwitchPwmXCP_FreeRTOS` was slower with LLVM in all runs. The cause is not known.
- The code of LLVM runs 5 to 11 % fewer instructions in the first three programs, but instructions are a small part of the work. At the rate of `heartbeat`, 175 million instructions per second, they take about 2 to 4 % of the 10 s. The rest is the timers, CAN, ADC and the other models.
- The CPUs of `heartbeat` never wait, so they run one instruction in each clock with any compiler. It is the only one slower than real time.
- This is the speed of the simulator, not of the chip.

Each value is the best of three runs, in turns, on one core of an Intel Core Ultra 7 355. Other programs were running on the PC. LLVM is a development version with a TriCore backend, and its programs link its own runtime library.

Build the examples once with each compiler, copy the `_TC375.elf` files to a folder for each, and measure. This takes about 7 minutes and writes `benchmarks/compilers.json`:

```sh
make -C examples examples TRICORE_GCC=$GCC/bin/tricore-elf-
GCC=$GCC LLVM=/path/to/llvm make -C examples examples TRICORE_GCC=$GCC/bin/tricore-elf- CC=$PWD/benchmarks/clang-cc
benchmarks/compilers.py --gcc DIR --llvm DIR
```

## Structure

| Crates | Content |
|---|---|
| `tricore-base`, `tricore-isa*`, `tricore-core`, `tricore-memory` | instruction set, CPU, memory |
| `sim-nets`, `sim-pads`, `sim-kernel` | nets, pads, time |
| `sim-periph`, `periph-*` | interface of the peripheral models, and the models |
| `sim-definition`, [definitions](definitions) | devices, packages and boards as TOML data |
| `sim-mcu`, `sim-board` | the assembled device, and the board around it |
| `sim-native` | SocketCAN |
| `tricore-debug`, `tricore-cli` | firmware files, GDB server, command line |
| `tricore-firmware` | test firmware in assembly, with its [specification](crates/tricore-firmware/README.md) |

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Limits

**Sources.** The TC3xx family manual and volume 1 of the architecture manual were not available. The models follow the device manuals, data sheets, volume 2, the headers and drivers of iLLD, and published examples. Where these are silent, behavior and some reset values come from general knowledge. `capabilities` marks such places.

**Time**
- One instruction takes one clock cycle. There are no caches, pipelines or wait states, so do not measure execution time with it.
- CPUs run in turns and can be up to 100 ns apart.
- Delays of the pads are off unless `--pad-delays` is given.
- A busy CPU runs 50 to 250 million instructions per second on the development PC, see [Benchmarks](#benchmarks). Much CAN or PWM makes it slower.

**CPU**
- Reading `CPU_ID` is not supported, because its value is not known.
- `QSEED.F` is not bit exact.
- A few undefined or contradictory cases of the manual stop as unsupported, such as `SWAP.W` with `[P+i]`.

**Peripherals**
- No model: HSM, standby controller, Ethernet, EDSADC, FlexRay, MSC, SENT, PSI5, HSSL, sleep and standby.
- GTM has no ARU, BRC, MCS, FIFO, DPLL, SPE, CMP or MON.
- MCMCAN has no TTCAN.
- I2C works as a master up to 400 kbit/s. There is no slave and no high speed mode. Of the I2C parts on the boards, only the EEPROM 24AA02E48 of the TC375 Lite Kit has a model. It keeps its content over a reset, but not after the end of a run.
- SMU: no alarms from external requests, ENDINIT time-outs or SRI bus errors. Flash ECC errors are not recorded. The time from a watchdog overflow to the reset is an assumption.
- A DMA write to a protected register is refused, even when the global ENDINIT is open.
- An analog input that nothing drives converts to 0.
- CBS says that no debugger is connected, also while GDB is.

**CAN.** An interface of a real bus was never tried. Frames pass between the bus and the host once per simulated millisecond. Scenario files cannot use a live interface.

**Hardly tested.** CPU3 to CPU5 of the TC39x run only the base framework and BlinkyLed. Capture and hall inputs of CCU6 and GPT12 were not tested through pads, nor DMA across a change of its clock.

## License

[The Boilermaker License](LICENSE).
