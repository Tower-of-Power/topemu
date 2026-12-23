---
system: odyssey
component: "English flip-flop and controls"
question: "After the ball touches a player, which player controls the ball height with the ENGLISH knob, and how fast does the height follow the knob?"
impact: medium
impact_note: "the central skill of the ball games"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4245 — English ownership

- **Question** — After the ball touches a player, which player controls the ball height with the ENGLISH knob, and how fast does the height follow the knob? The English flip-flop powers one ENGLISH control at a time through four germanium diodes; the selected wiper reaches the ball vertical control through 8.2 kΩ (10 kΩ on BK12) and 47 µF.
- **Why it matters** — If the ownership is inverted the game plays backwards: the receiver, not the hitter, would steer the ball.
- **What the references say** — Service manual 6500-7: the English flip-flop "changes ball direction and control when it touches player" (`official`). The polarity of the diodes was not confirmed on the scan (`inferred`).
- **How it could be settled** — Read the diode polarity on the large schematic sheet; confirm on a real unit or in period film.
- **Current implementation choice** — The flip-flop state names the player who owns English. The code path takes the owner from one function, which follows the block description (the player who hit the ball last) and cites this entry.
