---
system: md
component: "MD VDP interlace"
question: "What does register $0C interlace code 10 select?"
impact: low
impact_note: not one of the defined interlace modes
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0108 — Register $0C interlace code 10

- System: `md`
- Component: MD VDP interlace
- Impact: **low** — not one of the defined interlace modes
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

Register `$0C` bits 2–1 equal to `10` have no interlace mapping in the sources. Does the VDP treat that code as progressive, as interlace mode 1, as mode 2, or as something neither mode does?

## Why it matters

A test that walks the two bits will hit this code. Two emulators that both "treat it as progressive" may be right, or they may be sharing an assumption. The legal codes (`00` progressive, `01` interlace mode 1, `11` interlace mode 2) are specified. PAL field length inside the legal interlace modes is [U-0115](U-0115-md-vdp-pal-interlace-field-length.md).

## What the references say

- **crates/top-vdp/src/lib.rs, register $0C** — "`10` not a defined mode; treat as progressive unless a test says otherwise (`unknown`)." Later: "Mode `10` has no mapping in either source." Confidence: `unknown`. The "treat as progressive" sentence is the interim, not a measurement.
- **docs/research/reviews/spec-vdp-review-muse.md** — The interlace finding (V-08) is about PAL field length in the *enabled* modes, not about code `10`. No source in that review mapped code `10`.

## How it could be settled

A self-measuring ROM that sets bits 2–1 to `10`, in both V28 and V30, NTSC and PAL, and counts internal-V steps per field the same way as the U-0115 ROM. Store the step count and whether the odd flag toggles. A capture shows whether the picture interleaves.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, register `$0C`): treat code `10` as progressive unless a test says otherwise. Do not call that `hw-measured`.
