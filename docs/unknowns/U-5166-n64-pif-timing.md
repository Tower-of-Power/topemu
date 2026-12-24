---
system: n64
component: PIF
question: "How long do a joybus frame, each transfer and the boot-phase window of the PIF take, in RCP clocks?"
impact: medium
impact_note: "input latency and the serial interrupt time; the boot window decides when a console without the terminate command halts"
filed_from: "[Joybus specification](../../crates/top-joybus/src/lib.rs) (family plan, ticket S0-JOY)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5166 — PIF and joybus timing

## What is known

From the N64brew wiki pages *Joybus Protocol* and *PIF-NUS* (read 2026-12-24,
community documentation):

- a bit lasts 4 microseconds, the console's stop bit 3 and a device's 4;
- the PIF listens for an answer about 7 microseconds after the stop bit, or
  about 520 when bit 2 of the command byte is set;
- a pak must start its answer within about 62.5 microseconds;
- a reset signal lasts 1 millisecond;
- software must end the boot phase within about 5 seconds, and a reset
  follows its warning interrupt by 500 milliseconds.

Open are the time the PIF needs to parse a frame, the gap between channels,
the timeout for a silent device, and the time to move the 64 bytes between
the PIF and the RCP.

## Current code path

`top-joybus` parses frames and has no timing. `crates/top-n64/src/pif.rs` has
the boot phase window of 5 seconds and the 500 milliseconds of the reset. Its
commands take no time.

## How to settle

Ticket R-SPEC-PIF reads the firmware disassembly the page cites, which bounds
the processing time; plan ticket JOY-12 implements the result.
