---
system: dc
component: "PowerVR2 renderer"
question: "How do bilinear filtering, ignore_texture_alpha, and FPU_SHAD_SCALE interact with bump-map and YUV422 textures?"
impact: low
impact_note: "filtered or shadowed bump-map and YUV422 polygons"
filed_from: "[texture reads](../../crates/top-pvr2/src/texture.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5246 — PowerVR2: bump-map and YUV422 pipeline interactions

## Question

Four hardware edge cases in the TSP texture and shading pipeline are not settled by the available documentation:

1. **Bump-map bilinear filtering order:** Whether silicon evaluates the bump-map brightness `I(S, R; K1, K2, K3, Q)` per texel before bilinear blending, or filters `(S, R)` angles before evaluation (which would produce a wrap-around discontinuity across `R = 255 -> 0`).
2. **Bump-map `ignore_texture_alpha` (`TSP[19]`):** Whether setting `ignore_texture_alpha` on a bump-map polygon leaves the computed bump alpha `I` intact or forces alpha to `255`.
3. **Bump-map `FPU_SHAD_SCALE` intensity shadow volumes:** Whether cheap-shadow scaling (`FPU_SHAD_SCALE[8] = 1`) leaves bump-map offset parameters `[K1, K2, K3, Q]` untouched (preserving light azimuth `Q`) or scales the RGB bytes `[K2, K3, Q]` as it does for normal specular offset colours.
4. **YUV422 bilinear filtering order:** Whether silicon converts each of the four YUV422 neighbour texels to RGB before bilinear blending, or filters Y/U/V channels before colour-space conversion.

## Why it matters

Polygons using bump maps with bilinear filtering, intensity modifier volumes, or non-zero `ignore_texture_alpha`, and bilinearly filtered YUV422 video surfaces, can differ by visible seam artefacts or channel values depending on stage order.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*, §§3.4.7.3.1, 3.6.1.2, 3.6.1.3, 3.7.9.2: defines the YUV422 and bump-map texel layouts and offset repurposing, without stating the four interaction edge cases above (official).
- Flycast (`6c97987589022eb883dcdc02c02ed69f1c44d247`, `core/rend/gles/gles.cpp`): skips `ignore_texture_alpha`, specular offset RGB addition, and per-vertex fog when `pp_BumpMap == 1`; converts YUV422 textures to RGB before GPU bilinear filtering (`single-source`).
- `refsw-offline` (`cd4551565257e3f567e9d87f3d518be6b45d05b2`, `src/TexConv.h`, `src/refsw_pixel.cpp`): converts YUV422 to RGB prior to bilinear sampling; does not implement bump maps (`single-source`).

## How it could be settled

Render to texture on console hardware with: (a) a bilinear bump map straddling `R = 255` and `R = 0`, (b) a bump map with `TSP[19] = 1`, (c) a bump map inside a cheap-shadow modifier volume (`FPU_SHAD_SCALE = 0x180`), and (d) a bilinear YUV422 pair spanning extreme chroma clamping boundaries.

## Current implementation choice

- Bump-map brightness `I` is evaluated per texel before bilinear blending (`crates/top-pvr2/src/texture.rs`), avoiding wrap-around seams across `R = 255 -> 0`.
- `ignore_texture_alpha` does not overwrite bump-map alpha (`crates/top-pvr2/src/texture.rs`, matching Flycast).
- `FPU_SHAD_SCALE` scales `base` RGBA normally while passing bump offset `[K1, K2, K3, Q]` unscaled (`crates/top-pvr2/src/shade.rs`), preserving light azimuth `Q`.
- YUV422 texels are converted to RGB per texel before bilinear blending (`crates/top-pvr2/src/texture.rs`, matching `refsw-offline` and Flycast).
