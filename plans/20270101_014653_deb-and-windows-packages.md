# Debian and Windows packages

Adds `make deb` and `make win`, and a GitHub Actions workflow that runs them for Ubuntu 26.04, Ubuntu 24.04 and Windows. The packages hold `tricore-sim`, the command of this repository.

## Questions and assumed answers

The request asked for the result directly, so these are answered with defaults. Each can be changed.

| # | Question | Assumed answer |
|---|---|---|
| 1 | What is the package called? | `tricore-rs`, the folder name, per `project-naming.md` |
| 2 | What does it contain? | `tricore-sim` and the license. `mkfw` is a developer tool and stays out |
| 3 | Where does the .deb install? | `/usr/bin`. Only the Windows path was given |
| 4 | Where does the .exe extract? | `C:\tricore_toolchain` by default. The user can change it, and `/S` runs it without a window |
| 5 | Does the .exe change `PATH` or register an uninstaller? | No. It is an archive that extracts itself |
| 6 | Does the .exe ask for administrator rights? | No. Windows lets a normal user create a folder in `C:\` |
| 7 | How is the .exe named? | As the .deb, with the other extension |
| 8 | How are the two Ubuntu packages told apart? | The workflow puts the release in the artifact stem: `tricore-rs-ubuntu24.04` |
| 9 | What is the Debian `Version`? | `<cargo version>~git<date>.<commit>[.dirty]` |
| 10 | What if several tags are on the commit? | The build fails until `PACKAGE_TAG` names one of them |
| 11 | Which Windows toolchain? | MSYS2 UCRT64 with its own Rust. The .exe may not need an MSYS2 DLL |
| 12 | Are packages published as GitHub releases? | No. They are workflow artifacts |
| 13 | Is the .exe signed? | No. There is no certificate, so SmartScreen can warn |

## Design

`packaging/package-name.sh` is the only place that reads Git and makes the name. `packaging/build-deb.sh` and `packaging/build-win.sh` each build one package into `target/package`, which Git ignores, so a build does not make its own tree dirty. The Makefile only calls them.

## TODO

- [x] Save this plan in `plans/`
- [x] Stop Git from converting line endings, which would mark a Windows checkout dirty
- [x] Name packages from Git, with tests for every rule in `packaging.md`
- [x] Build the .deb
- [ ] Build the self-extracting .exe
- [ ] Add the Makefile
- [ ] Add the GitHub Actions workflow
