---
system: odyssey
component: "English flip-flop and controls"
question: "After the ball touches a player, which player controls the ball height with the ENGLISH knob, and how fast does the height follow the knob?"
impact: resolved
impact_note: "the central skill of the ball games"
filed_from: "[Odyssey hardware inventory](../research/odyssey/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4245 — English ownership

- **Question** — After the ball touches a player, which player controls the ball height with the ENGLISH knob, and how fast does the height follow the knob? The English flip-flop powers one ENGLISH control at a time through four germanium diodes; the selected wiper reaches the ball vertical control through 8.2 kΩ (10 kΩ on BK12) and 47 µF.
- **Why it matters** — If the ownership is inverted the game plays backwards: the receiver, not the hitter, would steer the ball.
- **What the references say** — Service manual 6500-7: the English flip-flop "changes ball direction and control when it touches player" (`official`). Sheets 6500-9 and 6500-10 (`inferred` from the drawing): ball with player 2 is gate matrix pin 1, which pulses flip-flop pin 3 and drives the output high, the direction to the left. The diodes D8 and D5 then put the control of player 2 across the supply; D6 and D7 do the same for player 1 while the output is low. The hitter steers.
- **How it could be settled** — Only a console check remains: touch the ball with one player and turn both ENGLISH knobs.
- **Current implementation choice** — The hitter, or the player who served with RESET, owns English. The time the height takes to follow the knob is part of U-4244.
