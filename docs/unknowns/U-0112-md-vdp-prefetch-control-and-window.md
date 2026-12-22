---
system: md
component: "MD VDP command port"
question: "How wide is the window where a control write is ANDed with a VRAM prefetch address?"
impact: medium
impact_note: "the effect is measured; the width is not"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0112 — How wide is the control-write window during a VRAM prefetch

- System: `md`
- Component: MD VDP command port
- Impact: **medium** — the effect is measured; a raster write that lands in the window corrupts the address
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

After a VRAM data read, and before the VDP has finished the next prefetch and the increment, a 68000 control-port write is combined (AND) with the address. How many cycles wide is that window, and is the AND applied before or after the increment?

## Why it matters

The effect is real: the register write still happens, because the top two bits already selected it, and the mangled value is what gets written as the register number and data. Code that writes the control port in that window, including FIFO-timing tests, will hit it. The width is the part a cycle-accurate core cannot yet place.

## What the references say

- **crates/top-vdp/src/lib.rs, control port** — Kabuto measured the collision. A register-shaped write is ANDed with the address, either before or after the increment. Confidence: `hw-measured` for the effect, one author. "The exact cycle window is" open. The FIFO test ROM is the oracle named by the spec.
- **docs/research/reviews/spec-vdp-review-muse.md** — Mid-line effects, including the control-write-during-prefetch AND window, "were only checked for internal consistency and against Kabuto's prose; no source settles them."

## How it could be settled

Nemesis's VDP FIFO Testing ROM on hardware, with the control write swept against the HV counter and the resulting register number and data stored in save RAM. The before-versus-after increment split is part of the same sweep: two patterns that differ only in the low bits of the address.

## Current implementation choice

none yet (no emulation code exists in this repository; no hack is registered for this behaviour).

Spec interim (`crates/top-vdp/src/lib.rs`, control port): the AND is a real hazard. The register write still happens. The window width, and whether the AND is before or after the increment, are not chosen.
