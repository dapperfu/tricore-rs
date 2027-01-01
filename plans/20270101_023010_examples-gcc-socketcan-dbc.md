# Examples with GCC, SocketCAN link, DBC and A2L files

Builds every example in `examples/` with the GCC from the reference folder, links the emulated CAN nodes to any SocketCAN interface as e200-rs does, and gives each example the description files that SIL tools need. The instruction semantics are checked against volume 2 of the architecture manual, which is now available.

## Findings

- `examples/illd_release_tc3x` is iLLD 1.23.0: eight base frameworks (TC33A, TC33AED, TC35A, TC36A, TC37A, TC37AED, TC38A, TC39B) and BlinkyLed for TC39x. None of them uses CAN or XCP.
- The reference folder has GCC only as source: 11.3.0 complete, 9.4.0 in `package_940`, and 13.4.1 with empty submodules. Building needs GMP, MPFR, MPC, bison and flex, which are not installed.
- Volume 2 of the TC1.6.2 manual (instruction set) is readable. Volume 1 is still an empty file.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which GCC? | 11.3.0, the newest one with complete sources |
| 2 | Where is GCC installed? | Outside the repository. The build takes its path from `TRICORE_GCC`, so the LLVM toolchain can replace it |
| 3 | What does "all modules should build" mean? | Every driver module of iLLD compiles for each of the eight devices, used or not |
| 4 | May files in the iLLD submodule change? | No. Builds run out of tree and overlay what they need |
| 5 | No example has CAN. Is one added? | Yes, two for KIT_A2G_TC375_LITE: classic CAN and CAN FD. Without them the SocketCAN link has no firmware to test |
| 6 | No example has XCP. Is one added? | Not now. The check demands an A2L file from the first example that uses XCP |
| 7 | How is the DBC rule kept? | A check fails when an example uses CAN without a DBC file, LIN without an LDF file or XCP without an A2L file |
| 8 | Which SocketCAN interfaces? | Any: virtual or real, classic and FD. The interface name comes from the command line |
| 9 | May the emulator send on a real bus without asking? | No. A real interface needs an extra option, as in e200-rs |
| 10 | How does time run with a live bus? | Paced to real time. Received frames can be recorded and replayed, so a run can be repeated |
| 11 | What happens when the interface is missing or goes down? | A clear error with the command that creates it. Nothing is dropped silently |
| 12 | Are built ELF files committed? | No, because they come from third-party sources. The sources and the build are |
| 13 | Devices without a model (TC33AED, TC35A, TC36A, TC37AED, TC38A)? | They must build. They run only where the emulator has a device model |

## TODO

- [x] Save and commit this plan
- [x] Toolchain: build GCC 11.3.0 from the reference folder
- [x] Examples: build all iLLD modules and all examples
- [ ] Examples: CAN and CAN FD examples with DBC files, and the check for description files
- [x] SocketCAN: host adapter crate
- [x] SocketCAN: command line options, pacing, record and replay
- [x] Semantics: check integer, bit and MAC instructions against volume 2
- [x] Semantics: check memory, flow and FPU instructions against volume 2
- [ ] Run the examples on the emulator and the CAN examples on vcan0
