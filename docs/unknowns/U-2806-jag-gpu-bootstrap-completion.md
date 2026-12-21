<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2806 — GPU bootstrap completion

- System — `jaguar`
- Impact — high
- Source and contract — [Jaguar system specification](../../crates/top-core/src/jag/mod.rs), note 5

## Question

Which board-visible effect signals completion of the stock GPU bootstrap?

## Evidence

The [Jaguar Technical Reference Manual, revision 8](https://www.hillsoftware.com/files/atari/jaguar/jag_v8.pdf)
p. 133 specifies GO, the fixed ROM address and the independent release
event. It leaves the trigger unspecified.

## Current implementation choice

Model the locked host aperture and bootstrap entry. Ordinary execution
leaves the latch set until a verified completion input is available.
The synthetic board fixture exercises completion as a distinct board event.
Reset re-arms the latch. A retail boot milestone requires a qualified trace.
