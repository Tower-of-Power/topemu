---
system: md
component: "MD VDP sprites"
question: "What does the VDP draw for a sprite with an index of 80 or more?"
impact: low
impact_note: past the walk limit only
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0128 — Sprites with an index of 80 or more

- System: `md`
- Component: MD VDP sprites
- Impact: **low** — past the 80-sprite walk limit; a malformed or adversarial sprite list only
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What does the VDP draw for a sprite whose phase-1 index is 80 or more? Phase 1 can enqueue such an index, but there is no cache row for it.

## Why it matters

A sprite list whose link chain runs past the walk limit, or left-over H40 cache entries followed in H32 (sprites 64–79), can put an out-of-range index into the line's sprite list. What appears on screen for that entry — and whether it is stable enough to test against — is not known. H32 masking is [U-0110](U-0110-md-vdp-h32-sprite-mask.md); H32 cached entries for sprites 64–79 are specified separately in the spec.

## What the references say

- **crates/top-vdp/src/lib.rs, sprite caps** — "Sprites with an index ≥ 80 have no cache row: phase 1 reuses the previous sprite's Y/size/link with bits falling to 0, and can enqueue an index ≥ 80. Kabuto could not make the resulting picture repeatable. `unknown` past 'indices ≥ 80 are not ordinary sprites'." Confidence: the reuse-with-bits-falling-to-0 behaviour is Kabuto's report (`hw-measured`, one author); the resulting picture is `unknown` because it was not repeatable in his tests.
- **crates/top-vdp/src/lib.rs, sprite phases** — Phase 3 fetching past slot 20 reads addresses that are not a real cache entry, and slots 32–39 alias onto slots 0–7 because the index is 5 bits (Kabuto). That alias is about pattern-fetch slots, not about a phase-1 index of 80 or more, and does not settle this question.

## How it could be settled

Self-measuring ROM: build a sprite list whose link chain enqueues an index of 80 or more on a known line, capture the resulting columns (or store a CRAM/line-buffer probe result) in save RAM, and repeat across power cycles and boards to test whether the picture is repeatable at all. If it is not repeatable on hardware, record that as the answer and keep the entry's interim choice.

## Current implementation choice

`top-vdp` (prior discussion): phase 1 stops at a link of 80 or more, so no index of 80 or more is enqueued. This is a stop, not a model of the undefined rows.

Spec interim (`crates/top-vdp/src/lib.rs`, sprite caps): indices ≥ 80 are not ordinary sprites; phase 1 reuses the previous sprite's Y/size/link with bits falling to 0. No picture is specified past that.
