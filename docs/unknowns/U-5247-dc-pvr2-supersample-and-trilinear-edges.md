---
system: dc
component: "PowerVR2 renderer"
question: "How do TSP SuperSample (anisotropic filtering), mipmap_d_adjust = 0, and trilinear pass weighting / alpha override behave in silicon?"
impact: low
impact_note: "anisotropic, illegal D-adjust, and trilinear-filtered polygons"
filed_from: "[texture reads and filtering](../../crates/top-pvr2/src/texture.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5247 — PowerVR2: SuperSample, illegal D-adjust, and trilinear edge cases

## Question

Three filtering details in the TSP texture unit are not settled by the available documentation:

1. **`TSP[12]` (`SuperSample` / anisotropic filtering):** The exact tap count, sub-pixel or directional tap offsets along the UV Jacobian, whether `SuperSample` alters the mip-map `D` equation (e.g. choosing a finer level along the minor axis), and the fixed-point averaging weights of the taps.
2. **`TSP[11:8] = 0` (`mipmap_d_adjust = 0`):** Sega's register table marks `0000` as illegal (`0001..1111` represent `0.25..3.75`). It is not confirmed whether silicon multiplies `D` by `0.0` (forcing level 0), treats `0000` as `0.25`, or produces another result.
3. **Trilinear pass weighting and `ignore_texture_alpha` stage order:** Whether Pass A and Pass B scale the 8-bit bilinear output by `(256 - fraction) / 256` and `fraction / 256` (truncating each pass separately) or weight inside a wider pre-shift bilinear accumulator, and whether `TSP[19]` (`ignore_texture_alpha`) forces alpha to `255` before or after the per-pass trilinear weight is applied.

## Why it matters

Polygons that enable `SuperSample` on oblique surfaces, accidentally submit `mipmap_d_adjust = 0` on a mip-mapped polygon, or combine two-pass trilinear filtering with `ignore_texture_alpha` and additive blending (`One + One`) could differ in sharpness, selected mip level, or final alpha by 1 LSB or more.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §§3.4.7.1, 3.4.7.2.3, 3.4.7.2.4, 3.7.9.2: defines `SuperSample` (bit 12), the 2.2 `mipmap_d_adjust` table (`0000` = illegal, `0100` = `1.00`), two-pass trilinear filtering (`TrilinearA` / `TrilinearB`), and `ignore_texture_alpha` (bit 19), without publishing the tap geometry, illegal-zero behaviour, or internal trilinear bit width (official).
- `refsw-offline` (`cd4551565257e3f567e9d87f3d518be6b45d05b2`, `src/refsw_pixel.cpp:72-147`): ignores `SuperSample`, always samples the largest mip level, and implements neither `TrilinearA` nor `TrilinearB` (`single-source`).
- Flycast (`6c97987589022eb883dcdc02c02ed69f1c44d247`, `core/rend/gles/gldraw.cpp:124-133,214-234`): maps `mipmap_d_adjust` to a GL LOD bias and approximates trilinear passes in the GL path by weighting pass B with the fractional adjustment and pass A with its complement; does not model the silicon `SuperSample` tap kernel (`single-source`).

## How it could be settled

Render to texture on console hardware with: (a) an oblique checkerboard with `SuperSample = 0` vs `SuperSample = 1`, (b) a minified mip-mapped colour-coded chain with `mipmap_d_adjust = 0` vs `1` vs `4`, and (c) two-pass trilinear (`One + One` into primary and secondary accumulation buffers) with `ignore_texture_alpha = 1` and varying `mipmap_d_adjust` (`5`, `6`, `7`).

## Current implementation choice

- `TSP[12]` (`SuperSample`) is decoded in `top-pvr2-format` and left as a single isotropic lookup in `crates/top-pvr2/src/texture.rs` rather than guessing an unverified tap pattern.
- `mipmap_d_adjust = 0` scales `D` by `0.0`, clamping to base level `0` with `fraction = 0`.
- `ignore_texture_alpha` applies to the bilinear texel before per-pass trilinear scaling `(256 - fraction) / 256` and `fraction / 256` (truncating `>> 8`), so additive two-pass recombination (`One + One`) yields alpha `255` (or `254` on half-steps) instead of saturating at `255` on both passes.
