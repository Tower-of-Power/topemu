---
system: dc
component: "PowerVR2 renderer"
question: "By which equations does the chip choose the mip-map level and compute the brightness of a bump map?"
impact: medium
impact_note: "mip-mapped, trilinear and bump-mapped polygons"
filed_from: "[texture reads](../../crates/top-pvr2/src/texture.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5239 — PowerVR2: mip-map level and bump map equations

## Question

The two equations for the value D that selects a mip-map level (the "Dcalc Ctrl" bit chooses one), how D is rounded and used as the trilinear weight, and the equation that gives the brightness of a bump map texel from `K1`, `K2`, `K3`, `Q`, `S` and `R`, with its rounding.

## Why it matters

Without the level, mip-mapped surfaces far away flicker, and a two-pass trilinear polygon shows only its first pass. Without the brightness, bump-mapped surfaces are flat.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §3.4.7.1, §3.4.7.3.1, and §3.6.1.3: describe mip-map level adjustment (`D = 1` at full resolution, `D = 2` at half resolution, §3.7.9.2) and 16-bit bump-map polar angles `(S, R)` combined with offset colour `(K1, K2, K3, Q)` (official). The text copy used here omits the inline equation figures.
- [R-03](../research/dc/pvr2.md#texture-levels-and-filtering) pins the evidence (`single-source` each). `refsw-offline` always uses the largest level and implements neither trilinear filtering nor bump maps. Flycast (`6c97987589022eb883dcdc02c02ed69f1c44d247`, `core/rend/gles/gles.cpp`) evaluates `clamp(K1 + K2 * sin(S) + K3 * cos(S) * cos(R - Q), 0, 1)` into texture alpha with white RGB, and KallistiOS's `pvr_pack_bump` packs `K1, K2, K3, Q` into the 32-bit offset colour accordingly. Neither settles the silicon sine/cosine table bit width, angle scaling (`255` vs `256`), or rounding mode, nor the hardware mip-level `D` equations.

## How it could be settled

Read the equations from an illustrated copy of the document and verify both mip-level selection and bump-map LUT quantization/rounding with a render-to-texture gradient test on console hardware.

## Current implementation choice

- Mip-map level selection (`PVR-17`): computes the per-pixel perspective-correct UV Jacobian `(du/dx, du/dy, dv/dx, dv/dy)` in base-level texels, evaluates `D² = |det(J)|` (`ISP/TSP.dcalc_ctrl = 0`) or `D² = max(du/dx² + dv/dx², du/dy² + dv/dy²)` (`ISP/TSP.dcalc_ctrl = 1`), scales `D²` by `(TSP.mipmap_d_adjust / 4)²`, clamps `D_adj` to `[1, 2^(levels - 1)]`, selects `level = floor(log2(D_adj))`, and extracts the linear 8-bit trilinear fraction `floor((D_adj / 2^level - 1) * 256)` via exact integer square root (`crates/top-pvr2/src/texture.rs`, `crates/top-pvr2/src/shade.rs`). Trilinear pass A weights bilinear `level` by `(256 - fraction) / 256` and pass B weights bilinear `(level + 1).min(max_level)` by `fraction / 256`. See also U-5247 for `SuperSample`, `mipmap_d_adjust = 0`, and trilinear stage-ordering edge cases.
- Bump-map brightness (`PVR-16`): evaluates `clamp(round(K1 + K2 * sin(S) + K3 * cos(S) * cos(R - Q)), 0, 255)` deterministically in Q15 integer arithmetic (`SIN_ELEV` over `S / 255` and quarter-wave `COS_Q64` over `(R - Q) mod 256`), outputting `[I, 255, 255, 255]`. See also U-5246 for bump-map pipeline interactions.
