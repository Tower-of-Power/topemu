---
system: pce
component: "Automatic CD hardware"
question: "Which discs need other hardware than a Super CD-ROM² unit or Duo with System Card 3.0?"
impact: medium
impact_note: "such a disc needs a manual choice."
filed_from: "issue #570"
---
# U-1677: discs that need other hardware than the desktop's Auto choice

## Question

Which PC Engine CD discs fail, or behave differently, on a Super CD-ROM² unit or Duo booted by System Card 3.0, and need the original drive or an older card?

## Why it matters

The desktop has no per-disc hardware database. With Console, CD drive and CD System Card on Auto it must pick one machine for every disc.

## What the references say

The [CD interface specification](../../crates/top-core/src/pce/cd.rs) lists the units and firmware roles but gives no per-title compatibility. No list with a checkable source has been collected. Confidence: none.

## How it could be settled

Run the catalogued discs on each unit and card, and record the exceptions by disc identity in the games repository.

## Current implementation choice

Auto takes a Duo for a TurboGrafx-16 and a Super CD-ROM² unit otherwise, with System Card 3.0. A disc with Games Express boot data and no licensed data gets a Games Express card. The player changes the drive and the card per game.
