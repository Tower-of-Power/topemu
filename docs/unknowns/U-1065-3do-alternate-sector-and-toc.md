---
system: tdo
component: "Sector and TOC variants"
question: "Which alternate sector wire layouts and TOC/lead-out/session replies occur on real drives?"
impact: medium
impact_note: "extended reads and mixed-mode media"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1065 — alternate sector layouts and TOC/session queries

- **Question** — Which native mechanisms expose raw Mode 1, nondefault sector lengths, delivered subcode/error appendices, and alternate TOC, lead-out and session response forms?
- **Why it matters** — The main channel in an image, a mechanism's wire data and the bytes returned by a guest driver can have different layouts. Wrong TOC/control/status fields break mixed-mode reads and audio playback.
- **What the references say** — [ECMA-130](https://ecma-international.org/publications-and-standards/standards/ecma-130/) defines disc sector bytes (official). Portfolio describes mode pages and consumes TOC fields (official, vendor source). Opera and MAME disagree on optional block sizes, lead-out and session queries, and the drive survey reports a different capacity reply length from Opera (single-source for each). See drive note 5.
- **How it could be settled** — Blocked on hardware. Use a known mixed-mode disc and a suitable multisession disc for command and data captures on named MEI and LCCD revisions. Compare exact response lengths and bytes, and record rejection as well as support.
- **Current implementation choice** — Model ordinary cooked Mode 1 and digital CD-DA reads first, follow Opera for native TOC/query replies, and return `[0x8D, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, S]` for single-session discs so stock `cdromdipir` does not reject the disc as multisession (Stage 2 contract settled in `drive.rs` note 5; see `U-1078`). Preserve supplied raw and subcode provenance at the media layer.
