# Examples for the AURIX TC334 Lite Kit

The board is `KIT_A2G_TC334_LITE`. Its examples are built from the sources of [KIT_A2G_TC375_LITE](../KIT_A2G_TC375_LITE/README.md), which describes each of them: the two kits have the same LEDs, button, potentiometer, serial port and CAN pins.

| File here | Contents |
|---|---|
| `board/KitBoard.h` | What differs for the sources: standby pin of the CAN transceiver, EEPROM, sizes of the memories |
| `board/Ifx_Cfg.h` | Device, package and crystal for iLLD |
| `examples.mk` | The list of the examples |

The TC334 has one CPU and no EEPROM:

- `Multicore_Blink` only blinks LED1.
- In `Full_Board_Demo`, CPU0 also makes the wave and smooths the potentiometer. It reports `no EEPROM` and stores nothing.

[aurix-tc334-sil](../../aurix-tc334-sil/README.md) shows the board in a window while the firmware runs.
