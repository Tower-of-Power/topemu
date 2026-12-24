---
system: dc
component: "PowerVR2 renderer"
question: "What do the accumulation buffers hold when the renderer starts a new tile?"
impact: low
impact_note: "programs that read the secondary buffer, or blend the background, before they write the buffer in that tile"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5243 — PowerVR2: accumulation buffers at the start of a tile

- **Question** — After a tile is written to the frame buffer, does the next one start with cleared accumulation buffers, or with the colours of the tile before it? The same question holds for the depth when the first entry of a render has the "do not clear" bit.
- **Why it matters** — A polygon can take its colour from the secondary buffer, and the background can be blended with the primary one. If a program does this before it writes the buffer in that tile, the picture shows what was there. If the content comes from the tile before, tiles cannot be drawn independently of each other.
- **What the references say** — The system architecture document has a bit in the region array that clears the depth and one that writes the tile out (§3.7.7), and none for the accumulation buffers. For the secondary buffer it says that a program must draw to it first at the pixels that it reads (§3.4.6.1). The offline reference renderer clears depth and tags at a new tile and leaves both colour buffers as they are.
- **How it could be settled** — A console probe with two tiles: the first fills the secondary buffer, the second copies it to the primary buffer without a write of its own.
- **Current implementation choice** — A new tile starts with 0 in the depth and in both buffers. A new tile is an entry that clears the depth, after an entry that was written out. All other entries go on with the buffers as they are.
