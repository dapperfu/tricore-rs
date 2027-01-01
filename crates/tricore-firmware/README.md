# tricore-firmware

Test programs in assembler for the KIT_A2G_TC375_LITE (TC375, 20 MHz crystal), linked to ELF
files in `elf/`. The crate exports each file as a constant and all of them as `ALL`.

Make the ELF files anew after a change of a source:

    TRICORE_AS=/path/to/tricore-as cargo run -p tricore-firmware --bin mkfw

With `TRICORE_OBJDUMP` set, the tests also check the calls in the disassembly.

## What an observer must see

This table is the specification of the acceptance tests. It is derived from the sources and
the register descriptions, not from a run. T is the moment the program sets up its pins or
timer, shortly after reset. Programs marked PLL start the 300 MHz clock first; that alone
waits 450 us, plus the lock times of the PLLs. LEDs light when the pin is low, and the button
reads low when pressed. Names in code style are symbols in RAM.

`blinky`, `multicore` and `open_drain` run from the 100 MHz back-up clock with STM at a third of
it. They count 33 333 ticks as 1 ms, rounded down, so their STM times are 0.001 % shorter than
the table says: 500 ms is 16 666 500 ticks or 499.995 ms. The programs marked PLL have a
100 MHz STM and no such error.

| Program | Pads | Must be seen |
| --- | --- | --- |
| `blinky` | P00.5 | High from T, low at T + 500 ms, then an edge every 500 ms without drift. `led_toggles` counts the edges, `blinky_ticks` is the STM clock times 0.5 s. |
| `blinky_irq` (PLL) | P00.5 | High before the PLL start, first falling edge 500 ms after the timer setup, then an edge every 500 ms (50 000 000 STM ticks). `led_toggles` counts them. CPU0 is in WAIT in between. |
| `button` | P00.7 in, P00.6 out | P00.6 follows P00.7 within a few microseconds: open pad gives high (pull-up), a low pad gives low. `button_level` is the level read last. |
| `uart_hello` (PLL) | P14.0 out, P14.1 in | P14.0 idles high, then sends the 15 bytes `Hello TriCore\r\n` at 115207 baud 8N1 (bit 8.68 us, all 1.30 ms). Then every byte received on P14.1 comes back on P14.0, and `echoed` counts them. |
| `pwm` (PLL) | P00.5 | Period 1.000 ms, high for 249.9 us (24.99 %), without end. `pwm_period` = 6250 and `pwm_duty` = 1562 ticks of 160 ns when GTM cluster 0 runs at 100 MHz, its reset setting. |
| `adc_led` (PLL) | AN0 in, P00.5 and P00.6 out | Reference 3.3 V. Below 1.1 V (`adc_result` < 0x555): P00.5 low, P00.6 high. Above 2.2 V (> 0xAAA): P00.5 high, P00.6 low. Between: both low. A new voltage shows after the next conversion. `adc_samples` counts on. |
| `can_loop` (PLL) | P00.5 | One frame at 500 kbit/s inside the module, no edge on a CAN pin. Less than 1 ms after the setup P00.5 goes low and stays: `can_ok` = 1, `can_rx_id` = 0x777, `can_rx_dlc` = 8, `can_rx_data` = C0CAC01A, BA5EBA11. |
| `can_pads` (PLL) | P20.8, P14.0 out, P20.7, P14.1 in, P20.6, P00.5 | As `can_loop`, through pads. Outside, P20.7 and P14.1 must both see P20.8 AND P14.0. P20.8 sends the frame with 2 us per bit, P14.0 pulls low only for the acknowledge bit, P20.6 is low. Without the wiring P00.5 stays high. |
| `multicore` | P00.5, P00.6, P02.0 | All high at first. P00.5 has an edge every 400 ms (CPU0), P00.6 every 200 ms (CPU1), P02.0 every 100 ms (CPU2), each first after its own interval. CPU1 starts after CPU0, CPU2 another 100 us later. `core_cpu0..2` = 0, 1, 2; `toggles_cpu0..2` count. |
| `traps` | P00.5 | Goes low at once and stays. `traps_done` = 1, `trap_count` = 12, `trap_missed` = 0, `trap_log` as below. |
| `selftest` | P00.5 | Goes low at once and stays. `test_result` = 0. Otherwise it is the number of the failed check in `selftest.s`, `test_actual` is the wrong value and P00.5 stays high. |
| `open_drain` | P02.1, P00.5 | Needs a pull-up on P02.1. The line is high for 510 us and low for 500 us, in turn. `od_read_released` = 1, `od_read_low` = 0, `od_cycles` counts. If another driver keeps the line low after the release, P00.5 goes low, `od_held` counts one, and the 500 us high time starts when the line is let go. |
| `bench` | P00.5 | Low when the work is done: `bench_done` = 1, `bench_result` = 0x7208D9AA for the 2000 rounds in `bench_rounds`. The loop from `bench_start` to `bench_end` executes 1801 instructions per round, 3 602 000 in all. |

In every program except `traps`, `trap_class` stays 0xFFFFFFFF. Another value means an
unexpected trap, with `trap_tin` and the return address `trap_pc`.

### Log of `traps`

Entries of three words: class, TIN, return address (A11).

| No. | Cause | Class | TIN | A11 |
| --- | --- | --- | --- | --- |
| 1 | write to A0 with PSW.GW = 0 | 1 | 7 | `cause_grwp` |
| 2 | MTCR in user mode | 1 | 1 | `cause_priv` |
| 3 | word load from an odd address | 2 | 4 | `cause_aln` |
| 4 | illegal opcode | 2 | 1 | `cause_iopc` |
| 5 | TRAPV with V | 5 | 1 | not specified here |
| 6 | TRAPSV with SV only | 5 | 2 | not specified here |
| 7 | SYSCALL 5 | 6 | 5 | `cause_sys` + 4 |
| 8 | load from a reserved address | 4 | 2 | `cause_dse` |
| 9 | store to a reserved address | 4 | 3 | asynchronous, not specified |
| 10 | RET at call depth 0 | 3 | 3 | not specified here |
| 11 | CALL at the greatest call depth | 3 | 2 | not specified here |
| 12 | RET with PCXI = 0 | 3 | 5 | not specified here |

The classes and TINs are those of `IfxCpu_Trap.h`. The architecture manual was not available
when this was written. So the choice of TIN 1 over TIN 2 for entry 4 and the return addresses
come from general knowledge of the architecture and need a check against the manual.
