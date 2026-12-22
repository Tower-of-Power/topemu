---
system: a2600
component: "RIOT PA7 edge flag"
question: "Through what synchroniser/latency does a PA7 pin transition reach TIMINT bit 6, what pulse widths register, and what level does the detector start from at power-on?"
impact: low
impact_note: "only software polling the edge flag (or peripherals pulsing the line) depends on it"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1432 — PA7 edge sampling latency and flag visibility cycle

Reference numbers below refer to the numbered list in `crates/top-riot/src/lib.rs`.

- **Question** — Through what sampling structure does the PA7 line reach the edge detector, and in which cycle does a pin transition become visible in TIMINT bit 6? Does a transition shorter than one or two CPU cycles register at all, and what previous level does the detector start from at power-on?
- **Why it matters** — PA7 is the left controller port's pin-4 line, active when that direction (or a peripheral driving the line) is engaged. Software that polls TIMINT bit 6, or a peripheral that pulses the line, depends on whether brief transitions are seen and when the flag appears relative to the poll.
- **What the references say** — The datasheet states that the flag is set on an active transition of either selected polarity and warns it can also be set by changing the polarity, recommending the flag be cleared before enabling PA7 interrupting (official [1] p. 7); it does not give a synchroniser or latency. Stella samples the raw line (pin, or the latch bit when the bit is an output) through a two-stage synchroniser: at each new cycle timestamp (RAM accesses included, same-cycle repeats excluded) it compares the previously captured sample with the previous stable level under the polarity in effect before the access, then captures the current raw level, all before the bus operation (single-source (Stella) [2]). MAME compares against a single previous-level sample, evaluated when port A data/direction writes or pin changes occur (single-source (MAME) [4]). Gopher2600 does not model PA7 edges: its flag bit powers on set and is only cleared by TIMINT reads (single-source (Gopher2600) [3]).
- **How it could be settled** — A test ROM polling TIMINT bit 6 every few cycles while a rig (a modified controller cable driven by a pulse generator) pulses the PA7 line with widths swept from sub-cycle to several cycles; record the first visibility cycle and the minimum registered pulse width on hardware.
- **Current implementation choice** — The Stella synchroniser rule exactly as specified in behaviour 11 (`crates/top-riot/src/lib.rs`), with both the capture register and the stable level initialised high; the hardware latency and the initial sampled level remain the open part.
