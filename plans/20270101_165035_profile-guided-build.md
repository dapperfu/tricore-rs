# Release build with a profile

The compiler can use a record of a run to decide which code is hot. This plan adds such a build of `tricore-sim`. The source code of the emulator does not change, and neither does any result.

## Findings

- An early trial made busy CPU code 15 to 30 % faster. The current code was not measured.
- Only the test programs in `crates/tricore-firmware/elf` and their scenarios are in Git. The examples need a compiler for TriCore.
- The tool that joins the records, `llvm-profdata`, has to fit the version of `rustc`. It is in the component `llvm-tools` of rustup.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Does `cargo build --release` change? | No. The new build is a separate target, `make guided` |
| 2 | Where does the program go? | `target/guided/tricore-sim`, so that it never replaces the normal one |
| 3 | Is the record kept in Git? | No. It fits only one compiler and one state of the source, so each build makes it anew |
| 4 | What is recorded? | The scenarios of the test programs and the benchmark, which are in Git. Each build records the same |
| 5 | Are the examples recorded when they exist? | No. The build would depend on what was built before |
| 6 | What if `llvm-profdata` is missing? | The build stops before it compiles and names the command that installs it |
| 7 | Can another `llvm-profdata` be used? | Yes, with the variable `LLVM_PROFDATA` |
| 8 | What if a scenario fails while it is recorded? | The build stops |
| 9 | Does the program run on other PCs of the same kind? | Yes. No instructions of a newer CPU are used |
| 10 | Do `make deb` and `make win` use it? | Not yet. It takes two builds, and the servers need another component |
| 11 | Which code counts as hot? | That for 99.99 % of the recorded counts. With the 99 % of LLVM, waiting loops hide the models of the peripherals, and the gain is 8 % instead of 20 % |
| 12 | Does Windows work? | The script uses only what MSYS2 has, but it was not tried there |

## TODO

- [x] Save and commit this plan
- [x] Add a script that builds, records and builds again
- [ ] Add `make guided`
- [ ] Describe the build in the README
- [ ] Measure it, and compare its results with the normal build
