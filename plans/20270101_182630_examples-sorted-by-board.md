# Examples sorted by board, and three for the TC334 Lite Kit alone

A board can have examples of its own. The folder of an example says for which board it is, and three new examples show what matters on the smaller TC334.

## Findings

- Sixteen of the seventeen examples work on both boards, but fourteen of them are in `KIT_A2G_TC375_LITE`. `Multicore_Blink` is about three CPUs, and the TC334 has one.
- The iLLD configuration of the TC375 is in `can/common`, where that of the TC334 is in its board folder. This needs two workarounds in the flags.
- The TC334 Lite Kit has no EEPROM. tricore-sim models programming and erasing of the data flash, which keeps its content over a reset. It also models cells that a reset damages during a write.
- The linker script of iLLD gives the TC334 a stack of 2 KiB, an interrupt stack of 1 KiB and 8 KiB for the contexts of calls.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which folders are there? | `shared` for both boards, `KIT_A2G_TC334_LITE` and `KIT_A2G_TC375_LITE` for one |
| 2 | Is the source of a shared example copied into both? | No. There is one source, and `make` builds it for both boards as before |
| 3 | Where do `can` and `common` go? | Into `shared` too |
| 4 | Which existing example is for one board? | `Multicore_Blink` for the TC375. Its program for the TC334, with one blinking LED, goes away |
| 5 | What does `make` do in the folder of an example for one board? | It builds this one ELF file |
| 6 | What does `make tc375` do for an example of the TC334? | It stops and says for which board the example is |
| 7 | Do the goals and the names of the ELF files change? | No |
| 8 | Which new examples? | `basics/Task_Scheduler`: one CPU does several jobs and measures its load. `system/Stack_Monitor`: how much of the small stacks is used. `system/Flash_Settings`: settings in the data flash, as the board has no EEPROM |
| 9 | Would these run on the TC375 too? | In principle. They are for the TC334 because there they answer a need |
| 10 | What if power fails while `Flash_Settings` writes? | The older record stays valid. Damaged cells are found by a check value, and errors of the flash cause no trap while it reads |
| 11 | How are they tested? | With a scenario each, as the others. None runs on a real board yet |
| 12 | Do they use CAN or XCP? | No, so they need no DBC or A2L file |
| 13 | Do the web page and the windows get them? | Not now. They keep their programs, except `Multicore_Blink` for the TC334 |

## TODO

- [x] Save and commit this plan
- [ ] Move the shared examples, with the build, the scenarios and everything that names their paths
- [ ] Take `Multicore_Blink` for the TC334 out of the web page
- [ ] `Task_Scheduler` with its scenario
- [ ] `Stack_Monitor` with its scenario
- [ ] `Flash_Settings` with its scenario
- [ ] READMEs
- [ ] Build everything with make and CMake, and run all tests
