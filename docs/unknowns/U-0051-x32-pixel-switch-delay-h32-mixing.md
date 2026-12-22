---
system: 32x
component: "32X/MD video mixing"
question: "What is the exact MD/32X pixel-switch delay and H32 horizontal alignment between the base VDP and the 32X VDP, and how do priority/backdrop modes m..."
impact: high
impact_note: "visible seam on every 32X title"
---
# U-0051 — MD-to-32X pixel-switch delay, H32 centring, and layer mixing

- System: `32x`
- Component: 32X/MD video mixing
- Impact: **high** — visible seam on every 32X title
- Source keys: see *What the references say* (confidence per `docs/process/CLEAN-ROOM.md`).

## Question

What is the exact MD/32X pixel-switch delay and H32 horizontal alignment between the base VDP and the 32X VDP, and how do priority/backdrop modes mix the layers per pixel?

## Why it matters

H32 titles show a misaligned seam column whose size emulators have repeatedly re-tuned (PicoDrive, jgenesis reference 584, ares successive fixes with a residual exposed column). Priority composition with nonzero backdrop also diverges across cores. Homebrew mixing MD and 32X layers per-line cannot be validated today.

## What the references say

- **docs/research/emulator-census.md, §3.2 item 3** — jgenesis reference 584 and ares fixes (2026-01-08 class) disagree on H32 offset and switch delay (`single-source`/`unknown`).
- **docs/research/known-bugs.md, rows 32X-005 to 32X-012** — H32 alignment (`hw-measured` for 32X-005), possible switch delay, mode-switch scanlines, RLE one-pixel shift and link=$FF shift exception (`hw-measured`), priority/backdrop divergence (`single-source` to `hw-measured` mix).
- **docs/research/docs-census.md, §12 (32X row)** — MD-side/32X-side video mixing is `partial` (manual/bulletins at register level, 32XDK wiki, SpritesMind threads).

## How it could be settled

Self-measuring ROM plus capture (E1.7 hybrid): generate per-line alternating MD/32X patterns in H32 and H40, packed/direct/RLE, and record the seam position from console video capture; the ROM stores its pattern descriptors in save RAM so capture and descriptor can be paired automatically. Backdrop/priority matrix runs as additional patterns in the same ROM.

## Current implementation choice

The 4g-2a native MARS capture timestamps active dots on the nominal progressive H40 grid from the video mux spec. When the MD timing no longer supplies this phase, the capture omits active bitmap spans and reports U-0051. Board-specific mux delay and active H32 overlays remain open.

V is raised on the nominal progressive raster grid while the video registers report an unsynchronised phase.
