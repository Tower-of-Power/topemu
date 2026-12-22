---
system: pcfx
component: "HuC6261"
question: "Which analog levels and colour-difference coefficients turn the HuC6261's Y, U and V outputs into the picture a television shows?"
impact: medium
impact_note: every colour on screen
filed_from: "[HuC6271 specification](../../crates/top-huc6271/src/lib.rs) and the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs) (issue #660) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1744 — HuC6261 analog YUV output

- **Question** — Which analog levels and colour-difference coefficients turn the HuC6261's Y, U and V outputs into the picture a television shows?
- **Why it matters** — It sets the hue and saturation of every pixel of every title.
- **What the references say** — The manual gives only 8-bit Y, U and V converters with 0x80 as neutral (official). The reference uses a fixed conventional YUV matrix (ref); the second emulator changed from JPEG coefficients to the same family and calls it an approximation. Pinned citations are in the [HuC6261 specification](../../crates/top-core/src/pcfx/huc6261.rs).
- **How it could be settled** — Measure the analog outputs, or a calibrated capture, of a palette sweep.
- **Current implementation choice** — The reference matrix, in the integer form of the specification.
