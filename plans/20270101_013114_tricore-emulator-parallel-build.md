# TriCore emulator, parallel build

Builds `tricore-sim`, a pure Rust emulator for Infineon AURIX TC3xx (TriCore TC1.6.2P), on the architecture of e200-rs. It runs the ELF file that you would flash. Pads are part of the design: peripheral signals reach the board only through the pads that the firmware configured.

## Questions and assumed answers

The request asked for the result directly, so these are answered with defaults. Each can be changed.

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which devices first? | TC37x is the lead device. TC33x and TC39x come from the same generator |
| 2 | Which boards? | KIT_A2G_TC375_LITE, KIT_A2G_TC334_LITE, ShieldBuddy TC375, KIT_A2G_TC397 |
| 3 | Which ISA version? | TC1.6.2. A TC1.8 instruction is an illegal opcode trap |
| 4 | What does "embedded pads" mean? | The `sim-pads` model of e200-rs: mode, pull, open drain, alternate function, contention, faults |
| 5 | Copy the neutral e200-rs crates or depend on them? | Copy `sim-kernel`, `sim-nets`, `sim-pads` at 4cbdd7a4, so this repository builds alone |
| 6 | What happens on an access without a model? | Stop with a diagnostic that names the register. Nothing is guessed |
| 7 | How do multiple cores advance? | One virtual time, in a fixed order, so a run repeats exactly |
| 8 | How exact is timing? | Nominal and unqualified. Cycle counts are not the chip's |
| 9 | Where does the boot start? | ELF entry by default. Boot mode header search on request |
| 10 | May GPL sources be used? | No. binutils runs as a black box to check encodings. QEMU source is not opened |
| 11 | Which debugger protocol? | GDB remote serial protocol |
| 12 | License? | The Boilermaker License, as in e200-rs |
| 13 | HSM, SCR, GETH, EDSADC, ERAY? | Out of this build. Accesses are reported as unsupported |
| 14 | Browser build? | Portable crates stay free of host I/O, so WebAssembly stays possible. No web page in this build |

## Rules for every worker

- Edit only the crates the worker owns. A needed change to a shared interface is reported, not made.
- Behavior comes from a document or header in `reference/` or from `illd_release_tc3x`. The TriCore architecture manuals, volumes 1 and 2, are empty files there, so instruction semantics without a local source are marked as such in the capability list.
- An unimplemented instruction, register or field gives an explicit unsupported result.
- Expected test values are derived independently from the implementation.
- No `unsafe`, no host clock, no host I/O and no unordered iteration in portable crates.
- Every edit is its own commit.

## Subsystems

| Wave | Worker | Owns |
|---|---|---|
| 1 | isa-alu | `tricore-isa-alu`: register and immediate arithmetic, logic, compare, packed arithmetic |
| 1 | isa-bits | `tricore-isa-bits`: shifts, bit fields, bit logic, division, CRC, packing |
| 1 | isa-mac | `tricore-isa-mac`: multiply, multiply-accumulate, Q formats |
| 1 | isa-mem | `tricore-isa-mem`: load, store, address arithmetic, atomic and cache operations |
| 1 | isa-flow | `tricore-isa-flow`: branches, calls, context save areas, system instructions |
| 1 | isa-fpu | `tricore-isa-fpu`: single precision floating point |
| 1 | core | `tricore-core`, `tricore-memory`, `tricore-isa`: fetch, traps, interrupts, CSFRs, protection |
| 1 | pads | `periph-port`, `sim-pads`, `sim-nets`: port modules and the pad fabric |
| 1 | system | `periph-system`: SCU, clocks, watchdogs, ENDINIT, STM, PMS |
| 1 | irq | `periph-irq`: interrupt router, DMA |
| 1 | serial | `periph-serial`: ASCLIN, QSPI |
| 1 | can | `periph-can`: MCMCAN |
| 1 | timer | `periph-timer`: GTM, CCU6, GPT12 |
| 1 | analog | `periph-analog`: EVADC |
| 1 | flash | `periph-flash`: DMU, PFI, FSI, FCE, MTU, SMU |
| 1 | definitions | `definitions/`, `sim-definition`: devices, pads, packages, boards |
| 1 | debug | `tricore-debug`: ELF loader, symbols, GDB protocol |
| 1 | firmware | `tricore-firmware`: test firmware in assembler, linked to ELF files |
| 2 | mcu | `sim-mcu`, `sim-board` |
| 2 | cli | `tricore-cli` |
| 2 | verification | differential decode check, acceptance tests, capability list |

## TODO

- [x] Save this plan in `plans/`
- [x] Copy the neutral crates from e200-rs
- [x] Create the workspace and shared interfaces
- [x] Wave 1: isa-alu
- [x] Wave 1: isa-bits
- [x] Wave 1: isa-mac
- [x] Wave 1: isa-mem
- [x] Wave 1: isa-flow
- [x] Wave 1: isa-fpu
- [ ] Wave 1: core
- [x] Wave 1: pads
- [ ] Wave 1: system
- [x] Wave 1: irq
- [ ] Wave 1: serial
- [ ] Wave 1: can
- [ ] Wave 1: timer
- [ ] Wave 1: analog
- [ ] Wave 1: flash
- [ ] Wave 1: definitions
- [x] Wave 1: debug
- [x] Wave 1: firmware
- [ ] Wave 2: mcu and board
- [ ] Wave 2: cli
- [ ] Wave 2: verification
- [ ] Independent review, fixes and README
