# Examples for the AURIX TC375 Lite Kit alone

[The examples for both Lite Kits](../shared/README.md) run on this board too. Only this one needs more than one CPU:

| Example | Shows |
|---|---|
| [`basics/Multicore_Blink`](basics/Multicore_Blink) | each of the three CPUs toggles a pin from its own timer, and all increment one counter |

`board` has what differs from the other kit: `KitBoard.h` for the sources, and `Ifx_Cfg.h` for iLLD.

```sh
make -C examples/KIT_A2G_TC375_LITE/basics/Multicore_Blink TRICORE_GCC=/path/to/bin/tricore-elf-
tricore-sim run examples/KIT_A2G_TC375_LITE/basics/Multicore_Blink/Multicore_Blink_TC375.elf --time 500ms
```
