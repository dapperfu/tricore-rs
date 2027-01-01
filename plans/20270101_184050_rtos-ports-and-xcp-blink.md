# FreeRTOS, ChibiOS and Trampoline on the AURIX Lite Kits, with one blinking LED over XCP

Each of the three systems in `third-party` gets a port for the TC3xx, and the same small program: LED1 blinks with 1 Hz, and an XCP master sees the LED and can switch the blinking off.

## Findings

- FreeRTOS has a port for the TC1782, which needs the headers of another compiler and other timer and interrupt registers. ChibiOS and Trampoline have none for TriCore.
- The FreeRTOS kernel is a submodule inside the submodule, and has to be fetched too.
- A TriCore CPU keeps the registers of a call, interrupt or trap in a linked list of context save areas. So in all three systems a stopped task is one word, the link to its list, and the code that makes, frees and resumes such a list can be shared.
- Trampoline is configured with an OIL file. The compiler for it, goil 3.1.16, writes C files from templates. The README of Trampoline links a program for Linux and gives its MD5, and the template folder is an option of goil.
- `Kit.c` has its own tick in STM0, so the systems cannot use it. The CAN and XCP code of the examples works without interrupts and can be used as it is.
- tricore-sim counts SYSCALL as a trap, and the XCP test stops at any trap. FreeRTOS and Trampoline use SYSCALL all the time.

## Design

- `ports/common` has what all three need: make, free and read a context, the entries of interrupts and system calls, and the tick in STM0. An interrupt or system call is a function that gets the context it stopped and returns the one to go on with.
- FreeRTOS: `portYIELD` is a system call, and the tick switches tasks when it has to. Two tasks, `vTaskDelayUntil` for the LED.
- ChibiOS: a switch is a function call that changes the list, without a trap. After an interrupt the stopped thread itself calls the scheduler. Two threads, `chThdSleepUntilWindowed` for the LED.
- Trampoline: each service is a system call, and a task that ends gives its context back. Two alarms in the OIL file activate two tasks that run to their end.
- Interrupts do not nest, and a critical section turns all of them off. Only CPU0 runs a system.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which boards? | Both Lite Kits, as the other shared examples |
| 2 | Which LED? | LED1, P00.5: 500 ms on and 500 ms off |
| 3 | What does the LED do when it is not enabled? | It is off. After enabling it starts with a full on phase |
| 4 | What does XCP show? | `led` as a measurement, `ledEnabled` as a parameter that starts with 1 |
| 5 | Are the submodules changed? | No. All port files are in `ports/ChibiOS`, `ports/FreeRTOS` and `ports/trampolineos`, which exist already |
| 6 | Is goil kept in Git? | No. `make -C examples goil` fetches it from the link in the README, checks the MD5 and puts it in `target`. `GOIL=` selects another one |
| 7 | What about builds without the new submodules or goil? | Only the goals of these examples need them, and they say what to run. `make all` needs them too |
| 8 | More than one CPU? | No. CPU1 and CPU2 of the TC375 sleep |
| 9 | Which tick? | 1 ms, from STM0 compare 0, in each system |
| 10 | Which task talks to CAN? | One alone, with the lowest priority, so the XCP server needs no lock |
| 11 | What about interrupts of Trampoline applications (ISR objects)? | Not in this port yet. goil stops with an error |
| 12 | What about the licenses? | FreeRTOS is MIT, ChibiOS GPL 3 and Trampoline GPL 2. This matters for who passes on the ELF files, so the README says it |
| 13 | How is it tested? | On tricore-sim for both boards: 1 Hz on the pad, then enable and disable over XCP. Not on a real board |

## TODO

- [x] Save and commit this plan
- [x] `ports/common`: contexts, entries and tick
- [x] `ports/FreeRTOS`
- [x] `ports/ChibiOS`
- [x] `ports/trampolineos` with the templates for goil
- [x] The build: lists of other sources, goil, and examples with files in common
- [x] `examples/rtos/SimpleXCPBlink`: the code in common, its A2L and DBC file and its tests
- [x] `examples/rtos/SimpleXCPBlink/FreeRTOS`
- [ ] `examples/rtos/SimpleXCPBlink/ChibiOS`
- [ ] `examples/rtos/SimpleXCPBlink/Trampoline`
- [ ] READMEs
- [ ] Build with make and CMake, and run all tests
