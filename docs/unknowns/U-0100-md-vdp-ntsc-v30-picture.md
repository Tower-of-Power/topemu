---
system: md
component: "MD VDP vertical timing"
question: "In NTSC V30, what picture does a television show? (VDP outputs settled on the die model 2026-11-30: no VSYNC, no vertical blanking.)"
impact: medium
impact_note: "the counter and the ~30.7 Hz interrupt are specified; the picture is not"
filed_from: "MD specs and ADR-0002 on 2026-11-29"
---
# U-0100 — NTSC V30: what picture a television shows

- System: `md`
- Component: MD VDP vertical timing
- Impact: **medium** — NTSC 240-line mode's picture lock and vertical sync
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

In NTSC V30, the VDP's vertical counter runs `0x000`–`0x1FF` with no jump, so the vertical interrupt is raised once per 512 lines (about 30.7 Hz). That period is not the question. What does a television show: Kabuto's stable 262-line frame with a taller active area, or Exodus's desynchronised 240-line picture with no vertical sync? Does vertical sync assert at all?

## Why it matters

An emulator that emits a 59.92 Hz vertical interrupt in this mode contradicts the counter both sources agree on. An emulator that also invents a 262-line jump, or that blanks the picture, is guessing the half neither source settled. PAL-versus-NTSC scaling in general is [U-0015](U-0015-md-pal-ntsc-timing-equivalence.md). PAL interlace field length is [U-0115](U-0115-md-vdp-pal-interlace-field-length.md).

## What the references say

- **crates/top-vdp/src/lib.rs, vertical counter, NTSC V30** — Kabuto and Exodus agree the counter runs `0x000`–`0x1FF` with no jump (512 values). Kabuto also describes a stable picture whose active area grew by 8 lines at each border, a 262-line frame with 240 active lines. Exodus says no border, blanking, or sync is generated, only 240 lines are sent, the rendered row loses lock with the counter, and Exodus marks that desync as not confirmed on hardware. Confidence: `hw-measured` for the counter progression (two sources). The picture is `unknown`.
- **Same spec, claim 30** — Vertical blank sets on `0x0EF`→`0x0F0` and clears on `0x1FE`→`0x1FF`. The line rate 53,693,175 / 3420 ≈ 15,700.34 Hz divided by 512 is about 30.66 Hz. "An implementation must not emit a 59.92 Hz vertical interrupt in NTSC V30." Confidence: the period follows from the counter, so it is `hw-measured` to the extent the counter is.
- **docs/research/reviews/spec-vdp-review-muse.md** — Lists the NTSC-V30 picture among the divergences a test ROM still has to arbitrate. The review did not run one.
- **Nuked-MD sim, 2026-11-30 (VDP-Q)** — with NTSC V30 selected and the display on, the die model's counter runs `0x000`–`0x1FF` with no jump, the VSYNC output never asserts, and no line is blanked. Lines `0x000`–`0x0EF` draw the planes, and `0x0F0`–`0x1FF` output the backdrop. The same harness in V28 blanks and syncs exactly where `crates/top-vdp/src/lib.rs` says. This settles the **VDP outputs** on the die model as Exodus describes them (`hw-measured` by die analysis). What remains open is the analogue half: what a television or capture device shows when fed 512-line fields with no vertical sync, and whether any board circuit adds sync.

## How it could be settled

Self-measuring ROM: confirm one pending edge per 512 lines against the HV counter, stored in save RAM. Separately, a capture of the video output on an NTSC console in V30, looking for vertical sync and for whether the active area is 240 lines inside a 262-line frame or a free-running 240. The interrupt period and the picture are scored separately.

## Current implementation choice

The VDP follows the 512-line NTSC V30 raster (`crates/top-vdp/src/lib.rs`) with 240 picture lines and 272 backdrop lines. Display-side lock and presentation remain open.
