---
system: a5200
component: "Nominal vertical sync"
question: "Which ANTIC line and colour-clock edges delimit sync on NTSC 5200 boards?"
impact: low
impact_note: provisional interval only
filed_from: "[5200 board](../../crates/top-core/src/a5200/mod.rs)"
---
# U-1959 — 5200 nominal vertical sync lines

## Question

At which ANTIC line and colour-clock edges does an NTSC 5200 assert and release ordinary vertical sync?

## Why it matters

The board supplies this interval to ANTIC for the logical AN stream. The exclusive field cut stays at (248,0).

## Evidence

ADR-0036 and the ANTIC board interface specify the sync code, field length and presentation edge. The exact nominal sync interval remains unconfirmed in the board specification. U-1913 covers the distinct disturbance when a hires line crosses the blanking boundary.

## Current choice

Use the half-open line interval 251–254 as the provisional CORE1 profile, with 251, 252 and 253 in sync. Confirm the edges from a stock console with DMA disabled before qualifying the interval as hardware evidence.
