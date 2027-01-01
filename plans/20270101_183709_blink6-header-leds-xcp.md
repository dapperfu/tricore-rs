# Blink6: six LEDs at connector X2, set over XCP, and the same LEDs in the SIL

One program for both Lite Kits blinks six LEDs at X2.28 to X2.38. An XCP master sets the frequency, the duty cycle and the switch of each. The raw value of the potentiometer goes out on CAN. The board windows and the web page show the six LEDs on the pins.

[Blink6_TC334_TC375.md](Blink6_TC334_TC375.md) has the wiring and the pin tables. The request changes two things in it: the LEDs are set one by one over XCP, and the potentiometer is on CAN.

## Findings

- `Blink5` in DEVKIT-MPC5744P-Examples does the same at header J1, with `J1_04_enabled`, `J1_04_freq_hz` and `J1_04_duty_pct` for each LED. `devkit-mpc5744p-sil` draws its LEDs on the pads of J1.
- The even pins of X2 are the inner row on both boards. Pin 1 has the square pad, and pin 40 the connection to the ground plane. Figure 5 of both manuals agrees.
- The drawing in section 2.1 of the design has the two rows of X2 swapped. Its pin numbers and tables are right.
- After a reset the pull-ups of the chip hold P33 high. They do not light an LED, and `LedState::of` already knows that.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | What is a "duty cycle in Hz"? | Both are parameters, as in Blink5: a frequency in Hz and a duty cycle in percent |
| 2 | What are the parameters called? | `X2_28_enabled`, `X2_28_freq_hz`, `X2_28_duty_pct`, and so on. LED1 and LED2 are already on the board |
| 3 | What do the LEDs do without an XCP master? | The binary counter of the design: 1 Hz at X2.28, then half as fast at each next pin, down to 1/32 Hz, with 50 % |
| 4 | When in its period is an LED lit? | In the last part, as in Blink5, so that the counter starts at 0 |
| 5 | Do the edges stay together for hours? | Yes. The phase is a whole number of 1/10^9 periods and moves by the frequency in µHz every ms, so nothing is rounded at these frequencies |
| 6 | How are the pins written? | With one masked write to `P33_OMR`, and only when the pattern changes |
| 7 | What is the highest frequency? | 500 Hz, one change per tick of 1 ms. Above that it stays there. 0, a negative number or NaN keeps the LED as it is |
| 8 | What does a disabled LED do? | It is off, and starts a new period when it is enabled |
| 9 | What is the proper byte order at 0x4F0? | That of the chip, the lowest byte first (Intel). The DBC file says the same, and all other examples here have it |
| 10 | What is in the frame? | Two bytes with the result of the converter, 0 to 4095, every 10 ms |
| 11 | Is `BLINK6_STEP_MS` of the design needed? | No. XCP sets the frequencies without a new build |
| 12 | Do the LEDs belong to the board definition? | No. They are plugged in from outside, so they are in the kits of the window, by the name of the pad |
| 13 | When are they in the picture? | Always, as in `devkit-mpc5744p-sil`. They are dark unless a pad drives high |
| 14 | Are they signals for the plot and the recording? | No. The plot can show the parameters, and XCP measures `pattern` |

## TODO

- [x] Save and commit this plan
- [x] The example `shared/basics/Blink6` with its DBC and A2L file, for both boards
- [x] A scenario, and a test over XCP with every parameter, the frame 0x4F0, and the counter over two full periods of 32 s
- [ ] The kits of the window measure and draw the six LEDs, and tests compare their pins with the board definitions
- [ ] Blink6 is a program of both board windows
- [ ] Blink6 is a program of the web page, and the page is built again
- [ ] READMEs and the start page
- [ ] Build with make and CMake, and run all tests
