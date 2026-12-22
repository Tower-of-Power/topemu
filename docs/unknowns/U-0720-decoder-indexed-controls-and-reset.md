---
system: ngcd
component: "LC89513 extended registers"
question: "Which LC89513 extended registers hold CDIF0/1 and speed, and how do CTRL2, AR wrap and reset differ?"
impact: medium
impact_note: register walks and soft reset
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0720 — decoder indexed controls and reset

- **Question** — Which LC89513 extended registers hold CDIF0/1 and speed controls? How do CTRL2, AR wrap and reset differ on both parts, including CTRL0 bit 6 and the app-visible SRAM contents?
- **Why it matters** — A register walk, unusual input setup or a soft reset can change the next sector and guest polling.
- **What the references say** — [Sanyo LC89513K](https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf) p. 1 promises LC8951-compatible access and names CDIF0/1 without a map (official). [LC89515K](https://dtsheet.com/doc/309863/sanyo-lc89515k) pp. 4–5 lists CTRL2. `ref: geolith@b165a0d:src/geo_lc8951.c:120-179,228-233` wraps read F to 1 (single-source (Geolith)). `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:251-265` wraps to 0 (single-source (NeoCD)).
- **How it could be settled** — Find the detailed programming manual or run a minimal firmware-independent register walk and reset test on both chips.
- **Current implementation choice** — Match Geolith register walk/reset for common accesses and ignore unverified extension effects in the demo.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
