# aurix-tc375-sil

A window that shows the AURIX TC375 Lite Kit (`KIT_A2G_TC375_LITE`) and runs its firmware on tricore-rs. It has the layout of `devkit-mpc5744p-sil`.

![The window with LED_Blink_XCP](docs/window.png)

## Start

```sh
cd aurix-tc375-sil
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
| LED4 (+3.3 V) | Lit while the simulation has power |
| BUTTON1 (P00.7) | Hold the mouse on the picture, or use the switch above it, which stays pressed |
| RESET (/PORST) | The same. The chip stands still until you let go, and virtual time goes on |
| Potentiometer (AN0) | The slider above the picture. 4095 is 3.3 V |
| CAN | Below the picture: all frames, or the signals of a DBC file |

A click counts as at least 50 ms of virtual time, so that firmware with a filter for its button sees it.

**Reset** in the toolbar loads the ELF file again. RESET on the board resets only the chip.

## Programs

| File | What to see |
|---|---|
| `programs/Hello_World.elf` | LED1 blinks, and LED2 is on while BUTTON1 is pressed |
| `programs/Buttons_Pot_CAN.elf` | The potentiometer dims LED1, BUTTON1 switches LED2, and all of it is on CAN |
| `programs/LED_Blink_XCP.elf` | Waves to measure, and rates of the LEDs to calibrate over XCP |

They are built from [the examples for this kit](../examples/KIT_A2G_TC375_LITE/README.md). **Select ELF…** loads any other program, with the DBC and A2L files in its folder.

## CAN, XCP and GDB

The CAN bus of the board is joined to `vcan0` of the host, if it exists:

```sh
sudo modprobe vcan && sudo ip link add dev vcan0 type vcan && sudo ip link set up vcan0
candump vcan0
```

**Settings** or `[sim] can` selects another interface. A real one, such as `can0`, is only used if you name it. Frames then reach real devices.

**XCP** opens xcp-client on the simulated bus. It needs no interface of the host.

**GDB server** restarts the program with a server on port 1234 of this computer. The CPUs wait for commands once a debugger connects:

```sh
tricore-elf-gdb -ex 'target remote 127.0.0.1:1234' programs/Hello_World.elf
```

## Settings in a file

[examples/full.toml](examples/full.toml) has every setting. The other files there take screenshots and videos, record signals as MDF4 and HDF5, and open two boards on one bus. Videos need `ffmpeg`.

Signals for the plot and the recording are `LED1`, `LED2`, `LED3` (% of the time lit), `BUTTON1` and `POT`.

## Limits

- The [limits of tricore-rs](../README.md#limits) hold here too. A register without a model ends the simulation, and the line at the bottom names it.
- LED3 stays dark during a reset. tricore-rs has no model of the reset output at ESR0.
- LED5 and LED6 belong to the debugger chip of the kit, which has no model.
- Serial output is not shown. `tricore-sim run` prints it.
- Unlike `devkit-mpc5744p-sil` there is no Debugger pane, because it needs an LLDB for TriCore, and no connection to a simulation in another process.

## Origin of the picture

[`tc375.png`](../aurix-sil/kit/assets/tc375.png) is `LiteKit_V2_Top.png` of the example `OneEye_UART_Mux_1_KIT_TC375_LK` in [AURIX_code_examples](https://github.com/Infineon/AURIX_code_examples) of Infineon, on a white background. That repository has no licence file, and the sources of the example are under the Boost Software License 1.0. Nothing there says which licence the pictures have.
