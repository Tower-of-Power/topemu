---
system: psx
component: "graphics chip"
question: "How does the graphics chip widen a 15-bit colour to its 24-bit digital output?"
impact: low
impact_note: "brightness of the shown picture; no effect on what software can read"
filed_from: "[Graphics chip](../../crates/top-psx-gpu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4526 — 15-bit colours at the 24-bit output

- **Question** — How does the graphics chip widen a 15-bit colour to its 24-bit digital output?
- **Why it matters** — It sets the brightest white of a 15-bit picture: 248 of 255 if the low bits are zero, 255 if the high bits are repeated. A program that switches between the two depths would show a step in brightness.
- **What the references say** — Mednafen shifts each part up by three and leaves the low bits at zero (`single-source (Mednafen)`). `psx-spx` gives the 24-bit output pins and no rule.
- **How it could be settled** — Record the digital video pins of the chip, or compare the analogue level of a white 15-bit picture with a 24-bit one at 248 and at 255.
- **Current implementation choice** — The low three bits are zero.
