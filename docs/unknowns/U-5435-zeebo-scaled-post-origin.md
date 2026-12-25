---
system: zeebo
component: "Video"
question: "From which corner are the two rectangles of a scaled post measured?"
impact: medium
impact_note: "a picture in the wrong half of the display, or the wrong part of a surface"
filed_from: "[ADR-0063](../adr/0063-video-frame-contract-views-interlace-rasters.md) §12.6"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5435 — Video: origin of the scale rectangles

- **Question** — From which corner are the two rectangles of a scaled post measured?
- **Why it matters** — OpenGL ES counts rows from the bottom and the display from the top. A rectangle that does not cover the whole height is in another place, depending on the corner.
- **What the references say** — The developer guide gives the rectangles as x, y, width and height (§8.3); our notes from it record no corner.
- **How it could be settled** — A capture of a console that posts to the upper half of the display only, from a surface with different halves.
- **Current implementation choice** — The upper left corner, for the surface and for the display (`Rect` in `crates/top-zeebo/src/video.rs`).
