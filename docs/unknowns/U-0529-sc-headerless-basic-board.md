---
system: sc3000
component: "SC BASIC RAM board"
question: "Which BASIC RAM board belongs to a headerless SC image?"
impact: unrated
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0529 · Which BASIC RAM board belongs to a headerless SC image?

**Question and impact.** A bare 32 KiB image specifies ROM contents. Which RAM pack accompanied it? Choosing the wrong pack changes writable memory at $8000 and can hide internal RAM.

**Evidence.** The [SC service manual](https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf) §2-8 lists four BASIC pack layouts with 32 KiB of ROM (`official`). The intended board for an image with no wiring provenance is `unknown`.

**Current choice.** Use the `plain SC profile` (`crates/top-core/src/sms/mod.rs`) with a $FF hole at $8000–BFFF and mirrored internal RAM at $C000–FFFF. This is a loader choice. Explicit board selection takes precedence over a manifest, then a documented full-payload hash exception, then the default.

**How to settle it.** Pair full-payload hashes with identified pack revisions and trace RAM selects on those boards. If the same bytes occur on different boards, retain explicit selection for that payload.
