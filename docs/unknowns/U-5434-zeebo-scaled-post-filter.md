---
system: zeebo
component: "Video"
question: "With which filter does the display processor scale a posted surface, and what does the display show around a destination smaller than itself?"
impact: medium
impact_note: "every pixel of a game that draws a smaller surface and lets the console scale it"
filed_from: "[ADR-0063](../adr/0063-video-frame-contract-views-interlace-rasters.md) §12.6"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5434 — Video: filter and surroundings of a scaled post

- **Question** — With which filter does the display processor scale a posted surface, and what does the display show around a destination smaller than itself?
- **Why it matters** — A game can draw a small surface and have it scaled to the display, which costs it less time. The filter then decides every pixel of the picture, and with it the digest of the field.
- **What the references say** — The developer guide describes the scale extension and its two rectangles (§8.3). Our notes from it record neither a filter nor a colour for the rest.
- **How it could be settled** — A capture of a console that posts a surface with single bright pixels, scaled up and down, into a part of the display.
- **Current implementation choice** — The surface pixel below the centre of each display pixel, and black around the destination (`PostedFrame::compose` in `crates/top-zeebo/src/video.rs`). A change raises the behaviour epoch of the family.
