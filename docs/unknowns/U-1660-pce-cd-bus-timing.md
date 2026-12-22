---
system: pce
component: "CD bus"
question: "Which CD port mirrors, reset levels and SEL/re-SEL timings are visible on the original dock, Super add-on and Duo?"
impact: high
impact_note: "command selection and reset recovery."
filed_from: "[PC Engine CD-ROM² interface specification](../../crates/top-core/src/pce/cd.rs) (#493)"
---
# U-1660: CD interface decode, reset pins and phase timing

## Question

Which CD port mirrors, reset levels and SEL/re-SEL timings are visible on the original dock, Super add-on and Duo?

## Why it matters

Firmware wait loops and an interrupted READ can distinguish a new selection, a held BSY pin and pending status bytes.

## What the references say

Mesen2 uses exact addresses and delayed phase events including the eight-byte READ interruption response. Mednafen decodes the low nibble widely and selects from Bus Free immediately. Both are single-source timing models for the disputed paths. The revisions and source locations are listed in the [CD interface specification](../../crates/top-core/src/pce/cd.rs).

## How it could be settled

Trace SEL, RST, ACK and the five status lines with a synthetic System Card app issuing each selection while the bus is idle, busy, in Command and with a byte in Data In. Probe mirrored offsets before and during transfers.

## Current implementation choice

Use the primary decode and phase deadlines. Cancel stale bus deadlines when accepting reset, and retain the documented reset pin behaviour pending measurements.
