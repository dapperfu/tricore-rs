# Faster pins and wires

A level change goes from a module through the pads and nets to the parts of the board and back. This plan makes each step cheaper. No result changes.

## Findings

- The profile (callgrind) shows 20.9 % of the time of `LED_Blink_XCP` in the handling of board levels, including the models that receive them, and 11.2 % in the net graph alone.
- Each drive change builds several maps, sets and lists, although mostly one endpoint on one net has changed.
- A change of one signal updates each pad that could select it, also those that select another signal.
- The pads and modules copy sets and allocate lists for each event.
- The board looks up the name of a changed net twice.
- A timer of a module that is set again is searched in the timer table twice.

## Questions and assumed answers

| # | Question | Assumed answer |
|---|---|---|
| 1 | May results change? | No. Levels, events, their order, reports and the saved state stay equal |
| 2 | Are short pulses or equal levels left out? | No. Observers see each change as before |
| 3 | Do faults, shorts and wires keep their effect? | Yes. The short path handles faults, and a change of connections takes the general path |
| 4 | What about an endpoint without a net or with a broken wire? | It takes the general path |
| 5 | What if a drive is set to the value that it has? | Nothing is resolved, because the nets already show it |
| 6 | Which pads skip an update? | Those that select another signal than the changed one |
| 7 | How is a wrong skip found? | Debug builds check that a skipped pad would not change, and random tests compare nets, pads and inputs with a full update |
| 8 | Is the saved state still valid? | Yes, its format does not change |
| 9 | Does the interface of observers change? | No |
| 10 | Do time errors stay? | Yes. A change in the past is rejected before anything changes |
| 11 | Are EVADC and CAN bits part of this plan? | No |

## TODO

- [x] Save and commit this plan
- [x] Resolve a drive change in the net graph without maps and sets
- [x] Update only pads that select a changed signal, and pass net changes to pads without sets, with a test of random changes
- [x] Reuse the list of effects of a model call
- [x] Reuse the list of notices, and search the timer table once
- [x] Look up a changed net once on the board
- [x] Run all tests, and compare firmware and random changes with the old version
