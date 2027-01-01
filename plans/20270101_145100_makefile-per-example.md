# A Makefile for each example

Every example of this project gets a Makefile in its own folder. It builds the program, and writes the A2L and the DBC file next to the ELF file when the example has such a bus.

## Findings

- `examples/Makefile` builds every example by name, but nothing can be built from the folder of an example.
- The build writes the A2L file with the addresses of the program. The DBC file is only turned into a C header, and never reaches the output.
- aurix-tc375-sil looks for the DBC and A2L files beside the ELF file, so both belong there.
- `make check` finds missing description files, but would not notice a missing Makefile.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which examples are meant? | The sixteen of this project: fourteen in `KIT_A2G_TC375_LITE` and two in `can` |
| 2 | What about the programs of Infineon? | The submodules are never changed. `examples/Makefile` still builds those of iLLD |
| 3 | Does each Makefile have its own rules? | No. It includes `mk/example.mk`, which calls `examples/Makefile`, so there is one set of rules |
| 4 | Where do the files go? | Into `target/examples/gcc` as before, not into the source folder |
| 5 | What is the DBC file made from? | From the one next to the source. It is the source of the C header too, so it is checked and copied |
| 6 | What is the A2L file made from? | From the one next to the source, with the addresses of the ELF file |
| 7 | When is a file needed? | DBC for CAN, A2L for XCP. `make check` decides this from the source |
| 8 | What do `make a2l` and `make dbc` do without such a bus? | They say so and succeed |
| 9 | Does `make dbc` need the compiler for TriCore? | No |
| 10 | What does `make clean` in an example remove? | Only the files of this example. The iLLD library stays, because others share it |
| 11 | How does the folder know the name of the example? | The name is that of the folder |
| 12 | How do new examples get a Makefile? | `make check` fails without one, and the README says so |

## TODO

- [x] Save and commit this plan
- [x] `examples/Makefile` and `mk/rules.mk`: DBC file in the output, goals for one example
- [x] `mk/example.mk`, which the Makefile of an example includes
- [x] A Makefile in each of the sixteen folders
- [x] `check` fails when an example has no Makefile, with tests
- [ ] READMEs
- [ ] Build and test every example from its own folder
