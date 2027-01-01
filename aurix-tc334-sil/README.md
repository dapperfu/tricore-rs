# aurix-tc334-sil

A window that shows the AURIX TC334 Lite Kit (`KIT_A2G_TC334_LITE`) and runs its firmware on tricore-rs. It has the layout of `devkit-mpc5744p-sil`. [aurix-tc375-sil](../aurix-tc375-sil/README.md) is the same for the TC375.

![The window with LED_Blink_XCP](docs/window.png)

## Start

```sh
cd aurix-tc334-sil
cargo run --release                               # the Hello_World demo
cargo run --release -- programs/Buttons_Pot_CAN.elf
cargo run --release -- examples/calibration.toml
```

Rust 1.95 or later, a C compiler and CMake are required. The first build takes several minutes, because it builds HDF5. Cargo fetches the XCP client from <https://github.com/dapperfu/xcp-tools-rs>.

## The board

The picture stands upright, with the potentiometer, the buttons, LED1, LED2 and USB at the top. **Rotate** turns it.

| Part | In the window |
|---|---|
| LED1 (P00.5), LED2 (P00.6), LED3 (ESR0) | On the picture, as bright as the share of time in which they are lit. Point at one to read it |
| LEDs at X2.28 to X2.38 (P33.0 to P33.10) | On the pins, for `Blink6`. They are plugged in and not part of the kit. Each lights while its pad drives high |
| LED4 (+3.3 V) | Lit while the simulation has power |
| BUTTON1 (P00.7) | Hold the mouse on the picture, or use the switch above it, which stays pressed |
| RESET (/PORST) | The same. The chip stands still until you let go, and virtual time goes on |
| Potentiometer (AN0) | The slider above the picture. 4095 is 3.3 V |
| CAN | Below the picture: all frames, or the signals of a DBC file |

[docs/io.md](docs/io.md) lists all IO of the board, and **IO** in the toolbar shows it with the state of each pad.

A click counts as at least 50 ms of virtual time, so that firmware with a filter for its button sees it.

**Reset** in the toolbar loads the ELF file again. RESET on the board resets only the chip.

## Programs

| File | What to see |
|---|---|
| `programs/Hello_World.elf` | LED1 blinks, and LED2 is on while BUTTON1 is pressed |
| `programs/Blink6.elf` | Six LEDs at X2 count in binary. XCP sets the frequency, the duty cycle and the switch of each |
| `programs/Buttons_Pot_CAN.elf` | The potentiometer dims LED1, BUTTON1 switches LED2, and all of it is on CAN |
| `programs/LED_Blink_XCP.elf` | Waves to measure, and rates of the LEDs to calibrate over XCP |

They are built from [the examples for both kits](../examples/shared/README.md). **Select ELF…** loads any other program, with the DBC and A2L files in its folder.

## More

[aurix-sil](../aurix-sil/README.md) describes CAN, XCP, GDB, the settings files and the limits, which are the same for both boards. [examples/full.toml](examples/full.toml) has every setting.

## Differences from the TC375 Lite Kit

- The TC334 has one CPU.
- There is no EEPROM and no Ethernet.
- The standby pin of the CAN transceiver is P20.9 instead of P20.6.

Build firmware for the board on which it runs. A program for the other one usually stops with the name of what is missing.

## Origin of the picture

[`tc334.png`](../aurix-sil/kit/assets/tc334.png) is `LiteKit_TCxx4_V1_Top.png` of the example `Blinky_LED_1_KIT_TC334_LK` in [AURIX_code_examples](https://github.com/Infineon/AURIX_code_examples) of Infineon, on a white background. That repository has no licence file, and the sources of the example are under the Boost Software License 1.0. Nothing there says which licence the pictures have.
