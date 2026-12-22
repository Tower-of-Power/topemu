---
system: jaguar
component: "Pregap and lead-in data"
question: "Which regions omitted by the audited dumps are required for an unmodified BIOS boot?"
impact: high
impact_note: "LLE qualification and choice of input image"
---
# U-2869 — Missing pregap and lead-in bytes during Jaguar CD boot

## Question

Which omitted pregap or lead-in sectors does unmodified Jaguar CD firmware
need from the exact pressings being qualified for LLE?

## Why it matters

Restored session geometry can match the TOC even when the image lacks required
main-channel bytes.

## What the references say

The [P0 media audit](https://github.com/Tower-of-Power/topemu/issues/533#issuecomment-7927308833)
records five pressings with separately reported pregap data, two with lead-in
data, and an open first-pregap question for BrainDead 13. It does not contain
boot results or establish where the separately reported pregaps belong.

## How it could be settled

Capture and place those regions from matching original pressings. Record
unmodified BIOS boot outcomes and read positions on a retail console with
known-good media, then compare with the LLE traces using the complete capture
and the verified restored image for the same pressing. Record hashes and
boot observations.

## Current implementation choice

The retail BIOS seeks six frames before the first track of the second session
and reads through the pause. When a dump omits that pause the drive plays it
as digital silence. Keep other missing bytes marked as unavailable. Qualify boot by pressing and input
representation. See the [media spec](../../crates/top-content/src/disc/model.rs)
and [CD unit spec issue](https://github.com/Tower-of-Power/topemu/issues/562).
