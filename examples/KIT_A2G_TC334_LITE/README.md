# Examples for the AURIX TC334 Lite Kit alone

[The examples for both Lite Kits](../shared/README.md) run on this board too: it has the same LEDs, button, potentiometer, serial port and CAN pins as that of the TC375. These three are about what is smaller here:

| Example | The TC334 kit has | Shows |
|---|---|---|
| [`basics/Task_Scheduler`](basics/Task_Scheduler) | one CPU | A table of jobs with periods from 1 ms to 1 s, and the load of the CPU on the serial port. BUTTON1 switches on a job that needs 60 % of the time. The others lose no call, and LED2 warns |
| [`system/Stack_Monitor`](system/Stack_Monitor) | 2 KiB of stack | The most that was ever used of both stacks and of the contexts for calls. BUTTON1 uses more, and LED2 warns above 75 % |
| [`system/Flash_Settings`](system/Flash_Settings) | no EEPROM | A setting in the data flash that survives a reset. BUTTON1 changes the brightness of LED1. The key `f` fills the sector, and the next press moves the setting to the other one |

```sh
make -C examples/KIT_A2G_TC334_LITE/system/Stack_Monitor TRICORE_GCC=/path/to/bin/tricore-elf-
tricore-sim run examples/KIT_A2G_TC334_LITE/system/Stack_Monitor/Stack_Monitor_TC334.elf --board KIT_A2G_TC334_LITE --press BUTTON1@50ms --time 100ms
```

Each has a test on tricore-sim. None has run on a real board yet. `Flash_Settings` keeps the old value if a reset stops a write. In the simulator it does, but reading the damaged cells also raises traps there, although the program turns them off in `HF_ECCC`. So the automatic test leaves this case out.

`Full_Board_Demo` of the shared examples reports `no EEPROM` here and stores nothing. CPU0 also makes the wave and smooths the potentiometer.

| File here | Contents |
|---|---|
| `board/KitBoard.h` | What differs for the sources: standby pin of the CAN transceiver, EEPROM, sizes of the memories |
| `board/Ifx_Cfg.h` | Device, package and crystal for iLLD |
| `examples.mk` | The list of the examples above |

[aurix-tc334-sil](../../aurix-tc334-sil/README.md) shows the board in a window while the firmware runs.
