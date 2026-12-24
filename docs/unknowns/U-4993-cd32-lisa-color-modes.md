---
system: cd32
component: "Lisa colour modes"
question: "How do the BPLAM mask, extra-half-brite, BYPASS and one-word writes to BPLxDAT behave in the rare combinations?"
impact: low
impact_note: "wrong colours in screens that combine BPLAM with hold-and-modify, or that use BYPASS"
filed_from: "[Lisa colour modes](../../crates/top-aga/src/lisa/color.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4993 — Corner cases of Lisa's colour modes

- **Question** — Four points: which parts of a hold-and-modify pixel the `BPLAM` mask changes; whether extra-half-brite works above low resolution; what the three colour outputs carry with `BYPASS` set; and what a data register holds after a write of one word when `FMODE` selects 32 or 64 bits.
- **Why it matters** — A program that moves its colours with `BPLAM` in hold-and-modify mode shows wrong colours if the first point is wrong. The others are rarer.
- **What the references say** — The AA specification says that the mask changes the colour address (official), and does not name hold-and-modify. At the revisions of the [reference note](../research/cd32/references.md), Minimig-AGA applies the mask before it splits the pixel into code and data; WinUAE applies it to the code and the table number, not to the data; vAmiga applies it to the data and the table number, not to the code. The specification limits extra-half-brite to low resolution in one place and does not in another; the three implementations have no limit. For `BYPASS` it says that the eight bits appear on the red output, and not what green and blue carry. WinUAE and vAmiga repeat a word written to a wide data register; WinUAE puts the last word of the bus first for 64 bits and for one of the two 32-bit settings.
- **How it could be settled** — Test programs with a picture taken from an AGA machine, one for each point.
- **Current implementation choice** — The mask changes the whole pixel value before anything else, in every mode. Extra-half-brite works in all resolutions. `BYPASS` has no effect. A written word is repeated over the width.
