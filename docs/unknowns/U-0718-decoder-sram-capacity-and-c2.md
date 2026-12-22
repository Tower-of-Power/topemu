---
system: ngcd
component: "Decoder SRAM / C2"
question: "Which SRAM and address lines are fitted per LC89513/LC89515 board, and is C2 wired?"
impact: medium
impact_note: buffer wrap and error status
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0718 — decoder sram capacity and c2

- **Question** — Which SRAM and address lines are fitted to each LC89513/LC89515 board, and is C2 ever wired into the decoder?
- **Why it matters** — Buffer wrap controls how long a busy guest can recover the previous block. C2 changes erasure repair and error status.
- **What the references say** — [Sanyo LC89515K](https://dtsheet.com/doc/309863/sanyo-lc89515k) pp. 2–3 describes 64 KiB with optional ninth bit (official). [NeoGeoDev](https://wiki.neogeodev.org/index.php?title=LC89515&oldid=5416) reports 64 KiB and no C2 on the LC89515 console setup (single-source (NeoGeoDev)). [Sanyo LC89513K](https://www.bitsavers.org/components/sanyo/_dataSheets/LC89513K.pdf) pp. 2–4 lists RA0–RA13, RA13B and C2PO (official). `ref: geolith@b165a0d:src/geo_lc8951.h:37-66` uses one 64 KiB model (single-source (Geolith)).
- **How it could be settled** — Identify SRAM package and trace RA13B and C2PO on CDZ and earlier revisions. Seed distinguishable buffer bytes and test DAC alias points with a homebrew disc.
- **Current implementation choice** — Use a profile-specific mask with Geolith 64 KiB logical wrap at bring-up. Treat C2 erasures as unknown unless supplied by a fixture.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
