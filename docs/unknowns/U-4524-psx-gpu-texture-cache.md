---
system: psx
component: "graphics"
question: "Which texels and palette entries does the graphics chip still hold after video memory under them changed?"
impact: low
impact_note: "effects that draw into the texture they read, and programs that forget the cache flush"
filed_from: "[graphics specification](../../crates/top-psx-gpu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4524 — Contents of the texture cache

- **Question** — Which texels and palette entries does the graphics chip still hold after video memory under them changed?
- **Why it matters** — A primitive that reads a texture area changed since the last flush can show the old texels. The hit rate also decides the drawing time (U-4521).
- **What the references say** — The community hardware specification gives a 2 KiB cache that covers 64 x 64, 32 x 64 or 32 x 32 texels by depth, a palette cache kept between commands, and command `01` that flushes both. It says that visible effects are known from demos only (`doc (psx-spx)`). The reference emulator models a cache of 256 entries and reloads the palette when the palette word changes (`single-source (Mednafen)`).
- **How it could be settled** — A hardware test that draws from a texture, changes it without a flush, draws again and reads the picture back, for each depth and for steps of one texel.
- **Current implementation choice** — Every texel and palette entry is read from video memory. Command `01` does nothing. The cache comes with the drawing time ticket, because both need the same model.
