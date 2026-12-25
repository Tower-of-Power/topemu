---
system: n64
component: RDP texture memory
question: "Which load commands stop the RDP on the console: loads from a 4-bit image, and palette loads of more than one row?"
impact: low
impact_note: "a program that did this on a console that stops would not run; a console that does not stop would show a picture where we show none"
filed_from: "[RDP load commands](../../crates/top-rdp/src/load.rs) (ticket R-SPEC-RDP-PIPE)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5143 — RDP loads that stop the chip

## What is known

The software reference renderer (angrylion-rdp-plus, commit
`9c8b9ed3e7d7f00dff8bc872ccdd3fba1a3673fc`, `tex.c`) marks the chip as crashed
and ignores all later commands after any load from a 4-bit image, and after a
palette load of more than one row. It does not say whether that was seen on a
console or is a case that it does not implement.

A second source covers a part of it: the command validator of libdragon, commit
`e356bf3f56f7afbf7e5246329562f145965cfdfc`, `src/rdpq/rdpq_debug.c`, read
2026-12-24. It has a class of findings for commands that freeze the hardware.
It gives no test result for them.

| Load | Reference renderer | libdragon validator |
|---|---|---|
| `LoadTile`, 4-bit image | stops | stops |
| `LoadTlut`, 4-bit image | stops | stops |
| `LoadBlock`, 4-bit image | stops | not reported; a comment names only `LoadTile` as always stopping |
| `LoadTlut`, more than one row | stops | not reported |

The same validator also reports two cases that the reference does not stop at:
a palette load whose last index is below its first, and a long load from some
misaligned addresses.

The N64brew wiki pages on the commands and the hazards do not mention any of
these (read 2026-12-24).

## Current code path

`Attributes::load_stops` in `crates/top-rdp/src/load.rs` is the only place that
decides. It stops in the four cases of the table, as the reference does, and
in no other.

## How to settle

A program on the console that runs each load alone after a reset, followed by
a fill rectangle and `SyncFull`, and reports whether the interrupt comes and
the rectangle is in memory. For a load that does not stop the chip it also
copies texture memory out. A second description of the load pipeline that
gives a reason for the stop would do as well.
