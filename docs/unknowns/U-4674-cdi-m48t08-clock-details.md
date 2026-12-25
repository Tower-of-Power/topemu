---
system: cdi
component: "M48T08 timekeeper RAM"
question: "What are the timekeeper's calendar rules, and what does it do with flag bits across updates, out-of-range values and the frequency test bit?"
impact: low
impact_note: "date rollover at month and year ends; behaviour of software that writes the clock cells in an unusual order"
filed_from: "[M48T08 timekeeper RAM](../../crates/top-m48t08/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4674 — Timekeeper RAM: calendar rules, flag bits and out-of-range values

## Question

What are the timekeeper's calendar rules, and what does it do with flag bits across updates,
out-of-range values and the frequency test bit?

## Why it matters

The player's clock and any title that reads the date depend on the rollover at the end of a
month and of February. System software sets the clock through the write-halt sequence; a
sequence outside the documented one (a time cell written without the write bit, a stop bit
written alone) must behave as the part does or the stored time differs after a restart.

## What the references say

STMicroelectronics, *M48T08, M48T08Y, M48T18*, Doc ID 2411 rev 11, 2011, §3.1 to §3.4 and
Table 5 give the cell layout, the read and write halts, the stop bit, the calibration field and
the 512 Hz frequency test output (official). The pages read (1 and 11 to 16) do not state: the
month lengths and the leap-year rule; whether the stop bit acts at once or only through the
write sequence; whether the once-per-second update keeps the stop and frequency-test bits of
the cells; what the counters do with digits above 9 or values outside the ranges; what
must-be-zero bits read back; what happens to a time cell written while the write bit is 0. The
rest of the datasheet and the application notes it names (AN923, AN934) were not read.

## Current behaviour

`Time::advance` and `Time::advance_by` use the usual month lengths and treat a year divisible by four as a leap
year. `M48t08` reads the stop bit from the seconds cell at each tick, keeps the stop and
frequency-test bits across updates, stores every written byte, masks the fields when loading
the counters, and lets the next update overwrite a time cell written without the write bit.
The frequency test output and the calibration have no effect.

## How to resolve

Read the remaining datasheet pages and the two application notes; for what they leave open,
run the sequences on a real part, or take the reference emulator's behaviour as the contract.
