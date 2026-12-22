---
system: ngcd
component: "Decoder buffer layout"
question: "Where are sync and parity relative to PT/WA, and what is readable across the cache boundary?"
impact: low
impact_note: custom readers and protection checks
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0719 — decoder sector buffer layout

- **Question** — Where are sync and parity relative to PT and WA, and what block is readable as WA/PT cross the installed cache boundary?
- **Why it matters** — Custom readers and protection checks can use original headers, stale bytes or parity outside an ordinary BIOS payload transfer.
- **What the references say** — [Sanyo LC89515K](https://dtsheet.com/doc/309863/sanyo-lc89515k) p. 3 and [LC89513K](https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf) p. 1 document complete ordered blocks (official). `ref: geolith@b165a0d:src/geo_lc8951.c:80-103` publishes synthetic header and payload at old WA (single-source (Geolith)). `ref: mame@7713cf7:src/mame/shared/megacdcd.cpp:1304-1375` uses a different ring mask (single-source (MAME)).
- **How it could be settled** — Read full cross-boundary buffers while advancing known sectors, with separate monitor and capture modes and independently initialized PT/WA.
- **Current implementation choice** — Keep the Geolith PT and stride convention, extending original-sector placement from PT at raw offset 12 in the evidence path.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
