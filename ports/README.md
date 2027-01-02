# Ports

Three operating systems from `third-party` on the AURIX TC3xx, with GCC and iLLD. The submodules are not changed. [SimpleXCPBlink](../examples/rtos/SimpleXCPBlink/README.md) is the same program with each of them, and [SwitchPwmXCP](../examples/rtos/SwitchPwmXCP/README.md) a larger one with mutexes and events.

| Folder | System | Files |
|---|---|---|
| `common` | all three | contexts of tasks, entries of interrupts and system calls, the tick |
| `FreeRTOS` | FreeRTOS kernel V11 | `portmacro.h`, `port.c` |
| `ChibiOS` | ChibiOS/RT 8 | `chtypes.h`, `chcore.h`, `chcore.c` |
| `trampolineos` | Trampoline, OSEK/VDX | `machines/tricore`, `templates` for goil, and `get-goil`, which fetches goil |

## What the systems share

A TriCore CPU does not save registers on the stack. A call, interrupt or trap puts them into context save areas, which are a linked list. So a stopped task is one word: the link to its list. `common/TcContext.c` makes such a list for a new task and gives it back when the task has ended. `TC_ENTRY` in `common/TcEntry.h` writes the entry of an interrupt: the handler gets the context that was stopped, and returns the one to go on with.

## What is different

| | FreeRTOS | ChibiOS | Trampoline |
|---|---|---|---|
| A task gives up the CPU | with a system call, `portYIELD` | with a function call, `_port_switch` | with a system call for each service |
| An interrupt changes the task | at its end | not itself: the stopped thread calls the scheduler when the interrupt is over | at its end |
| The kernel runs | in the task, with interrupts off where needed | in the thread, with interrupts off where needed | in the trap, on the interrupt stack |
| The link of a stopped task is | in the top word of its stack | in `thread_t.ctx` | in a variable that goil makes |
| A task that ends | needs `vTaskDelete` | may return | ends with `TerminateTask`, and its context is made again for the next activation |
| Tasks come from | `xTaskCreateStatic` | `chThdCreateStatic` | the OIL file |

## Limits

- Only CPU0 runs a system.
- Interrupts do not nest, and a critical section turns all of them off.
- The tick is compare 0 of STM0 with interrupt priority 1. A program must not use them for something else.
- FreeRTOS and Trampoline replace the trap table of CPU0, because they use SYSCALL. All other traps still go to iLLD.
- iLLD reserves 128 context save areas for a CPU. A task needs two, and one more for each function that it is in.
- FreeRTOS: no MPU, and the stack check must be method 2.
- ChibiOS: a periodic tick only, `CH_CFG_ST_TIMEDELTA` is 0. `port_start_tick` starts it after `chSysInit`.
- Trampoline: no `ISR` objects, and no memory or timing protection.
- The ports ran on tricore-sim, not on a real board.

## Licenses

A program that is linked with a system also has its license. This matters when you pass on the ELF file.

| System | License |
|---|---|
| FreeRTOS kernel | MIT |
| ChibiOS/RT | GPL 3, or a commercial license |
| Trampoline | GPL 2 |
