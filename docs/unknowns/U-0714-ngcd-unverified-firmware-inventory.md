---
system: ngcd
component: "Neo Geo CD uncataloged firmware variants"
question: "Are original SMKDan 0.07 release images or hash-verified late top-loader ROMs in the owner corpus under other names or containers?"
impact: low
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0714 — Neo Geo CD uncataloged firmware variants

- **Question** — Are original SMKDan 0.07 release images or hash-verified late top-loader ROMs in the owner corpus under other names or containers?
- **Why it matters** — Catalog recognition or an enclosure label alone cannot qualify a specific local boot.
- **What the references say** — Thirteen distinct relevant SHA-1 values were verified across the RetroArch System ZIP and the merged MAME and FBNeo CDZ ZIPs, including Universe CD 3.2 and 3.3, the prototype and the zoom ROM. NeoCD recognizes release SMKDan top/CDZ signatures with no SHA-1 in its manifest. The inspected inventories had neither those release images nor named late-top ROMs. These are single-source observations for the paths inspected. The system specification (`crates/top-core/src/ngcd/board.rs`) records the verified locations.
- **How it could be settled** — Check any additional owner-supplied sets or acquisition metadata and verify the corresponding file hashes and known board or author provenance.
- **Current implementation choice** — Associate verified hashes with their evidence rows. Keep missing late-top and release-mod images unqualified independently of board implementation.
