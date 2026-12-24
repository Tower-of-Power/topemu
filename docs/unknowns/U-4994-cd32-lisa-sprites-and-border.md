---
system: cd32
component: "Lisa sprites and border"
question: "How do sprites, collisions and the blanked border behave in the combinations the manuals do not describe?"
impact: low
impact_note: "a sprite in front of or behind the wrong playfield, or a missed collision, in rare screens"
filed_from: "[Lisa sprite priority](../../crates/top-aga/src/lisa/priority.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4994 — Corner cases of Lisa's sprites and border

- **Question** — Six points: whether a playfield that is itself hidden by the other playfield hides a sprite; whether the planes count for collisions in the border; whether `BRDSPRT` works together with `BRDRBLNK`; at which pixel the blanked border begins and ends; what a sprite data register holds after a write of one word when `FMODE` selects 32 or 64 bits; and what happens to a sprite of 64 pixels when `FMODE` changes while it is shown.
- **Why it matters** — A game that puts sprites between two playfields shows them in the wrong place if the first point is wrong. The others are rarer, or one pixel of 35 ns.
- **What the references say** — The Hardware Reference Manual describes the order of the objects with an example, and does not say what happens where both playfields overlap a sprite that is between them in the wrong order (official, unclear). At the revisions of the [reference note](../research/cd32/references.md), WinUAE and vAmiga use the place of the playfield that is seen; in Minimig-AGA either playfield hides the sprite. In the border WinUAE compares the sprites with planes of zero and does not compare the planes with each other, vAmiga does neither, and Minimig-AGA does both. vAmiga also lets two sprites collide where the window hides them, and the other two do not. WinUAE and vAmiga turn `BRDSPRT` off while the border is blanked and Minimig-AGA does not. Only WinUAE moves the blanked border by one super-high-resolution pixel. WinUAE repeats a word written to a wide register for one of the 32-bit settings and puts the last word of the bus first for the others; vAmiga fills with zeros. Only WinUAE cuts a wide sprite after a change of `FMODE`.
- **How it could be settled** — Test programs with a picture taken from an AGA machine, and a read of `CLXDAT` for the second point.
- **Current implementation choice** — The place of the playfield that is seen counts. In the border the sprites collide with planes of zero, and the planes not with each other; sprites that the window hides do not collide. `BRDSPRT` has no effect with `BRDRBLNK`. The blanked border is moved by one pixel. A written word is repeated over the width. A sprite keeps the width of its data.
