---
system: md
component: "XBAND patch import"
question: "What patch import format does the USA XBAND image accept?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0603 — What patch import format does the USA XBAND image accept?

- **Question** — Can a user-supplied Genesis service patch record be loaded
  by the USA XBAND image through its normal resource path? Which database
  metadata and mapping transitions does this retail image require?
- **Why it matters** — The built-in game list identifies games, while a
  downloaded game patch supplies the code and comparator configuration
  used to play them on the service.
- **Evidence** — The archived Genesis client documents the record shape,
  persistent resource cache, resident integrity checks and activation.
  The existing trace verifies the USA image's game table lookup using
  SRAM initialized by that image. No run in the current research has
  verified an imported patch or measured comparator priority. See
  [service game patches](../../crates/top-cart/src/xband.rs) (behaviour notes 16–18).
- **How to settle it** — Use an original, synthetic test patch and a
  named user-supplied client image. Observe database insertion, reload
  after reset, checksum handling, fetch substitution and a return to
  the OS. Use a hardware capture to verify comparator and mapping timing.
- **Current implementation** — The cartridge exposes battery SRAM.
  Tower has no XBAND service-patch loader or Fred vector model.
