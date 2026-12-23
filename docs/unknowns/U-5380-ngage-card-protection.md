---
system: ngage
component: "Game card"
question: "What does the protection library check on the card (identifier, size, read-only state), and how is the encrypted part of a retail executable decrypted?"
impact: high
impact_note: "running unmodified retail cards"
filed_from: "[N-Gage research](../research/ngage/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5380 — Game card

- **Question** — What does the protection library check on the card (identifier, size, read-only state), and how is the encrypted part of a retail executable decrypted?
- **Why it matters** — Running unmodified retail cards.
- **What the references say** — An emulator's documentation says protected titles need the identifier of a real card. An article shows that cracks neutralise one call into a system library. A 2003 press report says the first crack decrypted titles on the card.
- **How it could be settled** — Research on the system library by an agent that does not implement, with card images identified by hash.
- **Current implementation choice** — Not implemented. The card image format keeps the identity registers beside the sectors so that the check can be answered from the medium.
