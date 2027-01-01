# aurix-sil

The window of [aurix-tc375-sil](../aurix-tc375-sil/README.md) and [aurix-tc334-sil](../aurix-tc334-sil/README.md). Each of them is a few lines that name a board. Everything else is here, so both have the same views and settings.

| Folder | Contents |
|---|---|
| `src` | The window: controls, CAN view, XCP pane, plot, recording, captures, settings file, GDB server |
| `kit` | The boards: simulation, picture with LEDs and buttons, list of all IO. The [web page](../docs/wasm) uses it too |

This folder is the Cargo workspace of all of them. They are built into `aurix-sil/target`. `cargo test --workspace` here runs the tests, those of the boards on both.

To add a board, describe it in [kit/src/kit.rs](kit/src/kit.rs): its name in tricore-rs, a picture, and where the LEDs and buttons are on it. Then copy one of the two programs.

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

`examples/full.toml` of each program has every setting. The other files there take screenshots and videos, record signals as MDF4 and HDF5, and open two boards on one bus. Videos need `ffmpeg`.

Signals for the plot and the recording are `LED1`, `LED2`, `LED3` (% of the time lit), `BUTTON1` and `POT`. The LEDs at X2 are only in the picture.

## IO list

**IO** in the toolbar lists all LEDs, buttons, parts and connector pins of the board, with the level and the configuration of each pad. Point at a net to see what the chip can connect to it. `[panes] io = true` opens it at the start. `make io-lists` in the root folder writes the same list to `docs/io.md` of each program.

## Limits

- The [limits of tricore-rs](../README.md#limits) hold here too. A register without a model ends the simulation, and the line at the bottom names it.
- LED3 stays dark during a reset. tricore-rs has no model of the reset output at ESR0.
- The LEDs at X2 are no load for their pads, and P33.8 is also RX of Shield2Go 1.
- LED5 and LED6 belong to the debugger chip of the kit, which has no model.
- Serial output is not shown. `tricore-sim run` prints it.
- Unlike `devkit-mpc5744p-sil` there is no Debugger pane, because it needs an LLDB for TriCore, and no connection to a simulation in another process.
