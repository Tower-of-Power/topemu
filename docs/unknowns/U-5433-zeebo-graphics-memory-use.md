---
system: zeebo
component: "Graphics driver"
question: "How does the console's graphics driver divide its memory among textures, buffer objects and the surfaces, and at which request does it run out?"
impact: low
impact_note: "a title that fills the graphics memory and reacts to the error"
filed_from: "[ADR-0062](../adr/0062-zeebo-family.md) §10"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5433 — Graphics driver: use of its memory

- **Question** — How does the console's graphics driver divide its memory among textures, buffer objects and the surfaces, and at which request does it run out?
- **Why it matters** — A title that asks for more than there is gets `GL_OUT_OF_MEMORY` or `EGL_BAD_ALLOC`. It can react to that, for example with smaller textures. An emulated driver that fails earlier than the console loses pictures; one that fails later hides an error that the title met.
- **What the references say** — The Zeebo developer guide 0.97 (§3.1.1) gives 2 MB of the memory inside the chip's package and 6 MB of the main memory as set aside for 3D graphics in the software it describes. It calls the colour buffer two buffers in main memory (§7.4.1). Confidence: official for these figures. Not said:
  - whether buffer objects, the depth buffer and the command buffers come from the same 8 MB
  - how a texture is stored: rows or tiles, their alignment, whether 24-bit texels take 32 bits, and whether a paletted image is expanded
  - how many names and objects there can be
  - whether the driver takes other memory when its own is full, and when it reuses the memory of a deleted object that queued drawing still needs
- **How it could be settled** — A probe applet on a console: make textures of one size and format until the call fails, count them, and repeat for each format, for buffer objects, and with and without a surface.
- **Current implementation choice** — One arena of 8 MB for textures, buffer objects and the surface, first fit in units of 32 bytes, with 16,384 records (`crates/top-gles1/src/heap.rs`; rule 23 of the crate header). An image takes the bytes it was given, without row padding, and a paletted one those of its texels in the format of its palette. The surface has one colour buffer, not two, and takes 5 bytes for each pixel.
