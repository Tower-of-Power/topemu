---
system: md
component: "MD VDP registers"
question: "What does register $00 bit 0 do in Mode 5?"
impact: low
impact_note: latched and unused in the only core that was read
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0107 — What register $00 bit 0 does in Mode 5

- System: `md`
- Component: MD VDP registers
- Impact: **low** — one bit, latched and unused in the only core that was read
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In Mode 5, what does register `$00` bit 0 change? ares latches the bit and never reads it back for a decision. No effect was found in the sources.

## Why it matters

A bit the hardware ignores can stay ignored. A bit that selects a diagnostic path, a blanking variant, or an address-line option will show up the first time a test ROM sets it. Inventing an effect is worse than leaving it unused until that ROM exists.

## What the references say

- **crates/top-vdp/src/lib.rs, new unknowns item 9** — "ares latches it and never uses it. Effect is unknown." Confidence: `single-source` that ares stores the bit. The effect is `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md** — "No problems found in the Mode-5 register bit maps (`$00–$17` as scoped in §3)" apart from the items that review filed separately. That clean bill does not include a measured effect for this bit. The manual's OCR, where a bit was unclear, was taken from Plutiedev and checked against ares; this bit was not given a function by that check.

## How it could be settled

A self-measuring ROM that sets and clears the bit in Mode 5 and records HV timing, status, a sprite-free checksum of one line, and whether DMA and the planes still match the bit-clear run. Store the diff in save RAM. One MD1 and one MD2. An empty diff is a result: the bit is then "no observed effect on those boards", which is still not a proof for every die.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, new unknowns item 9): latch the bit if the register is latched as a whole. Do not attach an effect. No function is specified.
