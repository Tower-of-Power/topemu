---
system: cd32
component: "Alice Copper"
question: "Do the slots the Copper uses to wait, skip, jump and restart, and the slot it loses at the end of a line, match the hardware?"
impact: high
impact_note: "position of every mid-line register change"
filed_from: "[Copper instruction model](../../crates/top-aga/src/copper.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4909 — Copper comparator offset and wake-up cost

- **Question** — The comparison of a `WAIT` or `SKIP` is documented; the exact beam value the comparator sees in a given colour clock, the number of slots between a satisfied `WAIT` and the next fetch, and the behaviour in the last slots of a line (where the horizontal counter wraps) are not. Emulators agree on most of it; no measurement is cited.
- **Why it matters** — A register write placed by the Copper lands a fixed number of colour clocks after the awaited position. An error of one slot moves every colour split and mid-line scroll change by four low-resolution pixels.
- **What the references say** — The Amiga Hardware Reference Manual, chapter 2, gives the instruction formats, the two-colour-clock resolution and the rule that the Copper uses every second slot (official). It counts two slots for `MOVE` and `SKIP` and three for `WAIT`. WinUAE and vAmiga, at the pinned commits of the [reference note](../research/cd32/references.md), agree with each other on the following, once their different slot numbers are aligned on the refresh slots (consensus; neither cites a measurement, and only WinUAE covers Alice):
  - The comparator sees the beam counter three clocks ahead of the slot being decided.
  - A `WAIT` that is already satisfied and a `SKIP` take four slots, two of them without the bus.
  - A `COPJMP` by the Copper costs one dropped word and one dummy slot.
  - The list of a new field has its dummy access in slot 0 and its first word in slot 2 of line 0.
  - In a line of 227 clocks an access in slot `$E0` is lost and repeated in `$E1`.
- **Where they differ** — In vAmiga an internal step of the Copper also takes slot `$E0`, and the dummy slot of a jump stays free for others. WinUAE has rules that vAmiga lacks for a location register written in the clock before its use, for two strobes less than three clocks apart, and for Copper DMA switched off between the decision and the access.
- **Related: register access to the counters** — WinUAE returns from `VHPOSR` the position one colour clock after the access. vAmiga returns a position five clocks ahead of its own bus position. With the alignment above these are the same count. WinUAE lets a write to `VHPOSW` or `VPOSW` take effect two clocks late.
- **How it could be settled** — The published Copper timing tests of the external OCS test suite on the compatible subset, and a project test on a real CD32 that moves a colour write one slot at a time and jumps at the end of a line.
- **Current implementation choice** — `crates/top-aga/src/copper.rs` has what the two agree on and follows WinUAE where they differ, without the three rules for coincident writes. `crates/top-aga/src/slot.rs` has the lost slot.
