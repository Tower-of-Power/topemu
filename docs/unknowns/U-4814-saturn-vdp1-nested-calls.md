---
system: saturn
component: "VDP1 command list"
question: "What does VDP1 do with a call inside a subroutine and with a return without a call?"
impact: low
impact_note: "malformed command lists"
filed_from: "[VDP1 drawing](../../crates/top-vdp1/src/draw.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4814 — VDP1 nested calls and returns without a call

- **Question** — Which address does a return use after two calls, and where does the list go on after a return with no call before it?
- **Why it matters** — A list with such a jump draws other parts or never ends.
- **What the references say** — The VDP1 manual (ST-013-R3, p. 72) gives one level of nesting and prohibits a call inside a subroutine. It does not describe a return without a call (official for the rule, unknown for the result).
- **What the reference emulator does** — It keeps the first return address and takes a return without a call as a jump to the following table (medium).
- **How it could be settled** — A console program with both lists that reads COPR.
- **Current implementation choice** — The first return address is kept, and a return without a call goes to the following table.
