---
system: tdo
component: "Play execution profile / MADAM bus arbitration"
question: "How long do ARM60 and the CEL engine wait for each other on hardware, and how close are the averages that Play uses?"
impact: medium
impact_note: "Play charges average waits instead of arbitrating each cycle. A guest whose frame ends close to a field edge can show it one field earlier or later than on hardware."
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1023 — Bus waits between ARM60 and DMA in the Play profile

- **System** — `tdo`
- **Impact** — frame pacing under Play. Exact is not affected.
- **Contract** — ADR-0026, "Opt-in Play execution profile", "Bus stealing"; `crates/top-machine-tdo/src/machine/play.rs` rule 4

## Question

How long do ARM60 and the CEL engine wait for each other on hardware when both want the bus, and how close to that are the averages used by Play?

## Why it matters

Under Exact each side waits for the granted cycle of the other. Under Play ARM60 runs a whole turn before the DMA beats of that turn are placed, so the waits have to be charged. Most games wait for the CEL engine to finish a frame. If its waits are left out, they draw more frames than the hardware could.

## What the references say

- The reference emulator charges neither side (ADR-0026, reference R1).
- Exact arbitrates one grant at a time from the documented cycle lengths. Its totals have not been compared with a hardware trace. Confidence: medium.

## What was measured

Under Exact, over 640 fields of three scenes from two different games, the time from one CEL pixel step to the next was:

| Step | Start line | Race | Fighting |
|---|---|---|---|
| after a pause of 1 tick | 2.76 ticks | 2.78 ticks | 2.77 ticks |
| after a pause of 2 ticks | 2.96 ticks | 2.96 ticks | 2.96 ticks |

## Current implementation choice

The constants are averages of our Exact schedule, not of hardware. The test `cel_waits_for_arm60_as_long_as_under_exact` in `crates/top-machine-tdo/src/play_tests.rs` guards them with a synthetic CEL list: if Exact's arbitration changes, it fails and they have to be derived again.

An ARM60 cycle of 3 ticks, and ARM60 off the bus in one pause out of five. Play then gives 2.77 and 2.95 ticks in the same scenes. DMA time is charged to ARM60 per service.

The averages depend on what the program does with the bus. In the synthetic list of that test, whose program works from a few DRAM words, Exact waits 2.48 and 2.72 ticks and Play 2.66 and 2.81: the engine is up to 0.17 ticks slower per pause under Play. A program with long runs without bus access would differ more.

## How it could be settled

1. On hardware, time a CEL list of known size with ARM60 in a DRAM loop, and again with ARM60 waiting on a register.
2. On hardware, time the same DRAM loop with and without that list running.
3. Repeat the comparison above with games that use packed or coded CELs heavily.
