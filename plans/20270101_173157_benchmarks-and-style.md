# Benchmarks against QEMU, and a style sheet for the web pages

Adds `docs/style.css` in the colors of Infineon, and `benchmarks/`, which measures tricore-sim and QEMU with the same programs. The results go to `docs/benchmarks.html`.

## Findings

- `docs/index.html` has its styles inside the page. The iLLD in this repository has the colors of Infineon in `doc/doxygen/infineon-modern.css`: teal `#0a8276`, and grays from `#f7f7f7` to `#1d1d1d`.
- QEMU models the TriCore CPU and memory, but no port, timer, CAN or ADC of AURIX. So only programs that compute can run on both.
- `tricore_testboard` of QEMU has RAM at 0x80000000 and 0xD0000000. The TC375 has its flash and the RAM of CPU0 there, so one ELF file runs on both.
- A write to 0xF0000000 ends that board with the written value as exit status. A run can therefore check its result.
- Both programs have a GDB server, so one client can measure single steps and reads of memory on both.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | Which colors? | Those of `infineon-modern.css`. Only the colors are taken, no logo, font or code |
| 2 | Does the page look like one of Infineon? | No. The foot of each page says that the project is not one of Infineon |
| 3 | Does the web simulator get the style sheet? | No. It is one file, looks like the page of devkit-mpc5744p-sil, and draws itself without CSS |
| 4 | Which QEMU? | Any `qemu-system-tricore`, named by `QEMU`. The page names the version that was measured |
| 5 | What is compared? | The same ELF file, whose result has to be equal on both |
| 6 | What does "real time" mean? | The time a CPU at 300 MHz needs with one instruction per clock, which is the time model of tricore-sim. It is no measurement of hardware |
| 7 | What does "stepping through reading 1 pad" mean? | The time for one step, for one read of a pad by the firmware, by a program that uses the library, and by GDB |
| 8 | What does QEMU read instead of a pad? | The register of its test device, the only one it has |
| 9 | Is the start of a program part of the time? | No, it is listed on its own |
| 10 | Which of several runs counts? | The fastest, because other programs on the PC can only slow a run down. The median is in the results file |
| 11 | Are the slow cases shown? | Yes, also those where QEMU is faster and firmware that polls |
| 12 | Do the benchmarks run in CI? | No. Shared machines give no stable times |

## TODO

- [x] Save and commit this plan
- [x] Style sheet `docs/style.css`, used by `docs/index.html`
- [x] Programs for the benchmarks in `benchmarks/`
- [x] Measurement of the library: speed, single steps and reads of a pad
- [ ] `benchmarks/run.py`, which measures both and writes the results and the page
- [ ] Results and `docs/benchmarks.html`
- [ ] Links from the start page and the README
- [ ] Check the pages in a browser
