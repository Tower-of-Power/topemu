---
system: saturn
component: "VDP1 rasteriser"
question: "Which dot order, RGB and solid-colour transparency tests and overflow rules match silicon?"
impact: high
impact_note: "every 3D title; half transparency and mesh artefacts"
filed_from: "[VDP1](../../crates/top-vdp1/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4810 — VDP1 edge stepping and plotting rule

- **Question** — Which visit wins at a clipped diagonal, how do extreme
  coordinates wrap, and how do RGB markers, high-speed shrink and solid
  colours interact with ECD and SPD on hardware?
- **Why it matters** — Repeated writes change half transparency. A missed
  end code can expose the rest of a texture row.
- **What the references say** — [R-05, ordered pixel visits](../research/saturn/vdp1.md#u-4810-ordered-pixel-visits)
  gives the two-stage edge rounding, directed line ties, extra corner and
  texture samples (consensus M1–M5, Y1–Y3 for ordinary coverage). Mednafen
  visits the extra dot first, accepts 4000h–7FFFh as RGB markers and tests
  the final VRAM word for solid parts (single-source). Ymir reverses the
  visits, recognises only 7FFFh and draws the supplied solid colour.
  Sega specifies 7FFFh and requires SPD on solids. Its HSS guidance
  differs between pp. 81 and 86 (official S pp. 81, 86–88).
- **How it could be settled** — Read back a clipped diagonal in both
  directions and a half-transparent polygon with a repeated corner.
  Sweep coordinates across 2048, test 3FFFh, 4000h, 7FFEh and 7FFFh with
  both ECD settings and EOS parities, then vary only the last VRAM word
  for a solid line with SPD clear.
- **Current implementation choice** — The extra dot goes first and RGB
  follows Mednafen. Solid parts use the supplied colour regardless of the
  final VRAM word (`crates/top-vdp1/src/shape.rs:313–340`,
  `pattern.rs:60–83`, `draw.rs:217–244`).
