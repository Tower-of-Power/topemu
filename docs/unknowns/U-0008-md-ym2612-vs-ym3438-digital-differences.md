---
system: md
component: "YM2612 / YM3438"
question: "What are the documented digital-domain differences between the discrete YM2612 (NMOS) and the YM3438 (CMOS OPN2C): timers, busy flag, test register..."
impact: medium
impact_note: "chip-variant selection must be more than a filter"
---
# U-0008 — YM2612 vs YM3438 digital-domain differences as prose

- System: `md`
- Component: YM2612 / YM3438
- Impact: **medium** — chip-variant selection must be more than a filter
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What are the documented digital-domain differences between the discrete YM2612 (NMOS) and the YM3438 (CMOS OPN2C): timers, busy flag, test register, DAC mux timing?

## Why it matters

Tower of Power offers YM2612/YM3438 selection per VISION and OWNER-QUESTIONS Q3. The ladder-effect difference is consensus, but the digital differences currently exist only as code inside Nuked-OPN2, not as a citable spec.

## What the references say

- **docs/research/docs-census.md, §12** — `partial`: Nuked-OPN2 code and SpritesMind t=386 only; no prose spec.
- **docs/research/docs-census.md, §9.2** — ladder effect 'greatly reduced' on YM3438 (`consensus`); Sauraen resistor-string DAC explanation `single-source` (t=386); digital-domain differences documented only implicitly in Nuked-OPN2 modes (`single-source`, evidence is code).
- **docs/research/emulator-census.md, §2.3 (Nuked-OPN2)** — cycle-accurate die-derived model with selectable chip type (`hw-measured` via die decap); the prose extraction is what is missing.
- **docs/research/docs-census.md, §11 items 6-7** — YM3438 Application Manual link is dead; the 'FM sound generation and PSG' manual has never been located.

## How it could be settled

Document route first: extract a claim-by-claim prose table from Nuked-OPN2 behaviour and SpritesMind t=386, each row tagged, then verify the discriminating rows with a self-measuring ROM (E1.7) that sweeps busy-flag/test-register timing on a discrete-YM2612 board (MD1 VA0-VA6) versus an FC1004/YM3438 board (VA7), storing timing words in save RAM. Owner-acquire: YM3438 Application Manual (docs-census §11 item 6).

## Current implementation choice

`crates/top-opn2` implements both parts as `Config::YM2612` and `Config::YM3438`. They differ in status ports, status hold time, CSM trigger and DAC output. The Mega Drive composition uses `YM2612` (`crates/top-audio/src/md.rs`), and no hack is registered.
