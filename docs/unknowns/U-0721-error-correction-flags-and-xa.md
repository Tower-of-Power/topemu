---
system: ngcd
component: "Decoder EDAC / XA"
question: "What are the correction/bypass controls, startup blocks, XA subheader choice and error flags of each decoder?"
impact: medium
impact_note: protection and homebrew reads
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0721 — error correction flags and xa

- **Question** — What are the exact correction/bypass controls, startup blocks, duplicated XA subheader selection and error flag results of each fitted decoder?
- **Why it matters** — Homebrew and copy-protection reads can intentionally observe a failed checksum, original bytes or monitor-only headers.
- **What the references say** — [Sanyo LC89515K](https://dtsheet.com/doc/309863/sanyo-lc89515k) pp. 3–5 and [LC89513K](https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf) p. 1 show the pipeline (official). `ref: geolith@b165a0d:src/geo_lc8951.c:76-118` and `ref: neocd_libretro@b1e04c7:src/lc8951.cpp:339-373` report successful Mode 1 reads without modelling P/Q correction (consensus for that software preset).
- **How it could be settled** — Trace EDAC register writes and status before/after bad sync, valid and malformed Mode 1, conflicting subheaders and P/Q-correctable sectors. Use authored fixtures and the same pressing on each decoder.
- **Current implementation choice** — Use Geolith for ordinary Mode 1 and preserve raw bytes for bypass reads. Derive error results only for supported controls and authored inputs, with Mode 2 outside the initial importer. An absent sync pattern sets NOSYNC. An EDC failure with a P/Q correction request sets UCEBLK if it remains after the supported check. CBLK is set when correction succeeds, following the LC8951 definition in [S-MCD-CD](../../crates/top-core/src/mcd/cdc.rs) (official for LC8951). These are model choices for the normalized Mode 1 path.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
