---
system: md
component: "MD VDP sprites"
question: "Does H32 sprite masking use the same X = 0 rule as H40? (Die model: yes, 2026-11-30; console pending.)"
impact: medium
impact_note: "Kabuto did not test H32"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0110 — H32 sprite masking

- System: `md`
- Component: MD VDP sprites
- Impact: **medium** — H32 games use the mask; Kabuto did not test that width
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Does the H32 sprite mask follow the same X = 0 rule as H40? Kabuto explicitly did not test H32. The only statement on record is that ares uses the same rule.

## Why it matters

The H40 rule is specified: a phase-3 slot with X = 0, after a slot that had X ≠ 0, stops compositing further sprite pixels on that line, and fetches still happen. A line of X = 0 sprites is masked only when the previous line filled every pattern slot and the last of those belonged to a sprite with X ≠ 0. Applying that unchanged to H32 is an assumption. The count and pixel caps are a different question; pixel-cap SOVR is [U-0117](U-0117-md-vdp-pixel-cap-sovr.md).

## What the references say

- **crates/top-vdp/src/lib.rs, sprite mask** — The H40 rule above is Kabuto's, and the spec adopts it for H40. "Kabuto did not test H32. H32 masking is `unknown` beyond 'ares uses the same X = 0 rule'." Confidence: H40 `hw-measured` (Kabuto). H32 `single-source` (ares) and otherwise `unknown`.
- **docs/research/reviews/spec-vdp-review-muse.md** — "H32 masking left `unknown` (Kabuto: 'didn't test'; cores reuse the H40 rule)." The review treated that as correctly left open.
- **Nuked-MD sim, 2026-11-30 (VDP-Q)** — the same scene in H40 and H32. An X = 0 sprite after an X ≠ 0 sprite hid the following sprite on those lines. An X = 0 sprite that was first on its lines hid nothing. X = 1 behaved as an ordinary off-screen sprite. H32 and H40 matched. `hw-measured` by die analysis; consistent with ares.

## How it could be settled

Nemesis's Sprite Masking and Overflow Test ROM, run in H32 as well as H40, on hardware. If that ROM is H40-only, a self-measuring H32 variant that places an X = 0 sprite after an X ≠ 0 sprite and stores which columns still show sprite pixels. The test expectations table says the mask is `hw-measured` where the ROM has been run; H32 has not.

## Current implementation choice

Both widths use the sprite masking rule (`crates/top-vdp/src/ports/render.rs`) confirmed by die analysis. Console confirmation remains open in [U-0303](U-0303-md-vdp-die-model-console-confirmation.md).
