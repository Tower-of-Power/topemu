---
system: ngcd
component: "In-game protection"
question: "Which pressings and BIOS combinations take in-game protection paths, and what do they depend on?"
impact: medium
impact_note: "per-title playability"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0728 — in game checks and pressings

- **Question** — Which title pressings and BIOS combinations take in-game protection paths, and which depend on Q index, extra sector contents, firmware state or other checks?
- **Why it matters** — Successful boot alone does not establish that a game remains playable. A global workaround can change unprotected or homebrew timing and position reports.
- **What the references say** — [Copy protection](https://wiki.neogeodev.org/index.php?title=Copy_protection&oldid=5847) and [Strider](https://neogeocdworld.info/html/aide/protections.htm) share a historical title list and disagree on the Metal Slug entry (single-source historical reports). `ref: geolith@b165a0d:src/geo_cd.c:404-430` synthesizes a position index (single-source (Geolith)). `ref: mame@7713cf7:hash/neocd.xml:530-555` reports two Fatal Fury 3 demo failures (single-source (MAME)).
- **How it could be settled** — On each affected pressing, compare BIOS/drive traces at boot and through long attract or scripted play with captured Q, authored index points and control fixtures.
- **Current implementation choice** — Use the protected-title list and Redump catalogue for hash-scoped position-index candidates on stock firmware. A catalogue row records `verified: false` until the bypass is verified against a failing control on that board and BIOS. CDZ boot-record overlays still require an observed protection probe and a verified record extent and digest.

**Real Bout Fatal Fury (World), TOP-SP1.** With the USA strap at Native speed, the Redump track-1 SHA-1 `53c6f85b735af36b24b20eb25358748872e812a8` triggers position-index substitutions under Off and missing subcode Q diagnostics under On. Both runs reach the first fight and continue through field 6199. The reported copy warning remains unreproduced in this input sequence and the TOP-SP1 row remains unverified. Single-source (Tower of Power headless trace and field captures).

**Fatal Fury 3 (Japan), TOP-SP1.** With the Japan strap at Native speed, the Redump track-1 SHA-1 `4172348c5033cd3b05f5d98b8568b55d030a2601` triggers position-index substitutions under Off and missing subcode Q diagnostics under On. Both runs reach active fighting and continue through field 6599. Both Title Demo runs proceed through field 5099 without a copy warning. The TOP-SP1 rule remains unverified for this pressing. Single-source (Tower of Power headless trace and field captures).

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
