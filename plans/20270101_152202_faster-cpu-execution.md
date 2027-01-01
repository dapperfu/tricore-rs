# Faster execution of CPU instructions

A busy CPU runs at 35 to 46 million instructions per second. This plan makes it about three times faster without a change of any result.

## Findings

- The profile (callgrind) shows 415 to 525 instructions of the PC for each TriCore instruction. No single place dominates.
- After every instruction the loop looks for interrupts, halts, timers, watchpoints and effects, which only few instructions can cause.
- The operation is selected again at each execution, in nested tables.
- A store takes about 300 instructions of the PC, and the save of a context about 5400, because each word is a transaction of its own.
- SIMD fits only the save areas. A build for AVX2 (x86-64-v3) is not faster.
- A build with a profile (PGO) gains 15 to 30 % more.
- Programs with much CAN or PWM spend their time in the peripheral models, which this plan does not change.
- A branch to itself at the vector of the context traps was reported as a new trap in every round, although no context was saved.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | May results change? | No. Registers, memory, times and instruction counts stay equal |
| 2 | May the project use `unsafe`? | No, it stays forbidden |
| 3 | A compiler to machine code (JIT)? | No. It needs `unsafe` and is much harder to test |
| 4 | Are the semantics written twice for speed? | No. The fast handlers are the same functions with a constant operation |
| 5 | What about breakpoints, watchpoints, traces and single steps? | They use `step` or the usual bus access, as before |
| 6 | What about memory protection and the temporal protection timers? | While one is on, `step` runs every instruction |
| 7 | What about code that changes itself? | Each write still removes decoded instructions, for all CPUs |
| 8 | Do CPUs run in threads of their own? | No. The order of their accesses has to stay repeatable |
| 9 | May CPUs run further ahead of each other? | No, 100 ns stay |
| 10 | Is the build made for AVX2 or with a profile? | No. AVX2 gains nothing, and a profile needs a second build. It can follow |
| 11 | Does the saved state change? | No. Decoded instructions were never part of it |
| 12 | Are the wrong trap reports kept? | No. A report needs a saved context now |

## TODO

- [x] Save and commit this plan
- [x] Report a context trap only when a context was saved
- [ ] Cheaper flags, additions and multiplications of words
- [ ] A short way to plain memory, for single accesses and for whole save areas
- [ ] A loop in the core for instructions that need no look at the device, and a test against `step`
- [ ] Use the loop and the short way in the device
- [ ] New speed in the README
- [ ] Run all tests, and compare firmware and random instructions with the old version
