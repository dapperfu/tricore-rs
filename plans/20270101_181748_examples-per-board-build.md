# Both boards from the folder of each example, with make and with CMake

`make` in the folder of an example builds it for both Lite Kits and puts two ELF files next to the Makefile. Objects go to `build_tc334` and `build_tc375`. Each folder also has a `CMakeLists.txt`.

## Findings

- `mk/example.mk` builds one board at a time, selected with `BOARD`, into `target/examples/gcc`.
- `heartbeat`, `heartbeat_fd` and `Multicore_Blink` have no program for the TC334. The first two only need the standby pin of the transceiver from `KitBoard.h`. In the third, the files of CPU1 and CPU2 must be empty on a chip with one CPU.
- Sources are found with `find`, which would also find the C files that CMake writes into a build folder.
- Two `make` at the same time write the same temporary file of `tools.txt`.
- Scenarios, `benchmarks/run.py` and the Makefile of the project have the old paths.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | The request says `build_tc334` and `build_tc374`. Which chip is the second? | TC375. There is no TC374 kit here, and the goal is called `tc375`. The folder is `build_tc375` |
| 2 | What are the ELF files called? | `NAME_TC334.elf` and `NAME_TC375.elf`, next to the Makefile |
| 3 | Where do the A2L and DBC files go? | Next to the ELF file with the same name, where the windows look for them |
| 4 | Is anything of this in Git? | No. `examples/.gitignore` has the build folders and the files with the name of a board |
| 5 | What does "recursively" mean? | `make -C examples` builds all examples for both boards, each into its own folder |
| 6 | Must every example have two ELF files? | Yes, so the three above get one for the TC334. `Multicore_Blink` blinks with one CPU there |
| 7 | Where do the programs of iLLD go? | They stay in `target/examples`, because their submodule is never changed |
| 8 | Where is the iLLD library? | Also there, once for each board. A copy for each example would compile it 34 times |
| 9 | Does CMake have its own lists of sources and flags? | No. It asks `examples/Makefile` when it configures, so the two builds cannot differ |
| 10 | Do both use the same build folder? | Yes. make puts its objects into the subfolder `gcc`, which CMake does not use |
| 11 | How does CMake know the board? | From the name of the build folder, or from `-DBOARD=TC334` |
| 12 | What does `make cmake-tc334` do? | It configures and builds with CMake in `build_tc334`. `cmake-tc375` does the same for the other board |
| 13 | What happens to `BOARD=TC334` of make? | It goes away. `make tc334` replaces it |

## TODO

- [x] Save and commit this plan
- [x] `heartbeat`, `heartbeat_fd` and `Multicore_Blink` compile for the TC334
- [x] Goals `all`, `tc334` and `tc375`, build folders, and ELF files next to the Makefile, with scenarios for both boards
- [x] CMake in each folder, and the goals `cmake-tc334` and `cmake-tc375`
- [x] `check` fails when an example has no `CMakeLists.txt`, with tests
- [ ] The Makefile of the project and `benchmarks/run.py` use the new paths
- [ ] READMEs
- [ ] Build every example with make and with CMake, compare the programs, and run all tests
