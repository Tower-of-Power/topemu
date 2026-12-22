---
system: pce
component: "Super RAM"
question: "Which addresses and mirrors identify each Super provider, and how does an onboard RAM-enable latch interact with a card in the same machine?"
impact: high
impact_note: "System 3 RAM detection and boot."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1670: Super RAM provider signatures and power-on enable

## Question

Which addresses and mirrors identify each Super provider, and how does an onboard RAM-enable latch interact with a card in the same machine?

## Why it matters

Onboard Super RAM and card expansion share $68..$7F but their probes distinguish hardware combinations.

## What the references say

Ares splits onboard and card probes and gates Duo RAM behind $AA then $55 at $18C0. MAME independently models card signatures and also shows the onboard-style prefix with zero size on a card alone. Mesen2 and Mednafen flatten the model. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Run an I/O and memory-map witness following device power-on on the original IFU with JP/US cards, Super add-on and each Duo. Repeat with Arcade Duo/Pro and a reset between attempts.

## Current implementation choice

Model the separate signature ranges and sizes in the CD contract, including the ares onboard enable. Select one supported Super RAM provider per configuration.
