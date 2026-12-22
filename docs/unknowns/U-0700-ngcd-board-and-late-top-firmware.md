---
system: ngcd
component: "Neo Geo CD PCB assignments and late top-loader ROMs"
question: "What implements DMA/IRQ on CDZ and the CDROM-1 prototype board, and which original hashes and regions go with TOP-SP1-2 and TOP-SP1-3?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0700 — Neo Geo CD PCB assignments and late top-loader ROMs

- **Question** — What implements DMA/IRQ on CDZ and the CDROM-1 prototype board, and which original hashes and regions go with TOP-SP1-2 and TOP-SP1-3?
- **Why it matters** — Board detection and a native late-top boot need a PCB-to-ROM association.
- **What the references say** — The [board list](https://wiki.neogeodev.org/index.php/CD_hardware_versions) assigns CDROM-1/2 to front-loading, and NEO-CDM3-2 to early top-loading. Its [CDROM-2 inventory](https://wiki.neogeodev.org/index.php/CDROM-2_board) names LC8953. Its [chip survey](https://wiki.neogeodev.org/index.php/Category:Chips) leaves both LC8953 and LC98000 CDZ assignments open, although the documented CDZ DMA programs are compatible at the bus level. [System ROM](https://wiki.neogeodev.org/index.php/System_ROM) photographs TOP-SP1-2 on NEO-CDM4-2 and a TOP-SP1-3 chip. The [dump report](https://github.com/libretro/neocd_libretro/issues/96) has no verified late firmware identity. The pinned MAME and NeoCD manifests and the private System ZIP yielded no validated SHA-1 for either late revision. Board photos are hw-measured for the markings shown. Source mappings are single-source per report. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Record physical PCB/controller and ROM markings together, hash two independent reads of each original ROM and compare the startup/transfer signatures by hash.
- **Current implementation choice** — Identify front and early top separately. Keep the late top profile distinct with the shared board interface and require an explicit override when supplying early TOP-SP1 for it.
