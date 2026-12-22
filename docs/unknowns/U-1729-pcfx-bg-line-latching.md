---
system: pcfx
component: "KING scroll and affine"
question: "Which accumulator widths, negative-coordinate boundaries and register sampling edges apply during each line?"
impact: medium
impact_note: "Raster effects and rotating images expose one-dot shifts, bad clipping, or the wrong sub-screen tile."
filed_from: "[KING specification](../../crates/top-huc6272/src/lib.rs) for #655"
---
# U-1729 — KING scroll and affine

**Question**

Which accumulator widths, negative-coordinate boundaries and register sampling edges apply during each line?

**Why it matters**

Raster effects and rotating images expose one-dot shifts, bad clipping, or the wrong sub-screen tile.

**What the references say**

Hudson defines signed 8.8 coefficients, inverse mapping and next-HSYNC updates. Mednafen uses a 32-bit accumulator, arithmetic shift, 16-bit converted coordinates, and active-start rendering. Its affine wrapping repeats the main screen. See the numbered evidence and confidence in the [KING specification](../../crates/top-huc6272/src/lib.rs).

**How it could be settled**

Sweep fixed-point fractions around zero, force accumulator carries, change BG state at successive clocks around HSYNC, and distinguish main/sub screens with separate colors.

**Current implementation choice**

Use the header's integer transform and the reference line boundary for baseline rendering. Use the documented main/sub mapping for the expected valid coordinate range.

Part A numbers clocks from the raster counter change, treated as HSYNC.
It latches the line inputs and evaluates raster compare at that edge,
with active output 293 clocks later. It exposes the first visible
pixel at raster 22 in either field length.
