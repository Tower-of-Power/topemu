---
system: cd32
component: "Alice Copper"
question: "What beam position does the Copper comparator see relative to VHPOSR, how many slots does a satisfied WAIT take to wake, and in which slots at the end of a line can the Copper not fetch?"
impact: high
impact_note: "position of every mid-line register change"
filed_from: "[Copper instruction model](../../crates/top-aga/src/copper.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4909 — Copper comparator offset and wake-up cost

- **Question** — The comparison of a `WAIT` or `SKIP` is documented; the exact beam value the comparator sees in a given colour clock, the number of slots between a satisfied `WAIT` and the next fetch, and the behaviour in the last slots of a line (where the horizontal counter wraps) are not.
- **Why it matters** — A register write placed by the Copper lands a fixed number of colour clocks after the awaited position. An error of one slot moves every colour split and mid-line scroll change by four low-resolution pixels.
- **What the references say** — The Amiga Hardware Reference Manual, chapter 2, gives the instruction formats, the two-colour-clock resolution and the rule that the Copper uses even slots (official). Community cycle diagrams give a wake-up cost of one extra slot and describe a blocked slot at the end of the line for the original chipset (consensus). No source read for the research note states whether Alice differs from the earlier chips.
- **Related: register access to the counters** — At the pinned commits of the [reference note](../research/cd32/references.md), WinUAE returns from `VHPOSR` the position one colour clock after the access and lets a write to `VHPOSW` or `VPOSW` take effect two clocks late. vAmiga returns a position five clocks ahead of its own bus position. Both change the line number at colour clock 2. The two offsets may be the same fact counted from different starting points; that has not been checked.
- **How it could be settled** — Research pass over the reference emulator for the AGA case, checked with the published Copper timing tests of the external OCS test suite on the compatible subset, and a project test that moves a colour write one slot at a time.
- **Current implementation choice** — `Compare::reached` in `crates/top-aga/src/copper.rs` is the pure comparison; the caller supplies the beam value. No engine exists yet.
