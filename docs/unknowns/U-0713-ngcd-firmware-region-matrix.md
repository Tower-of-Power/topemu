---
system: ngcd
component: "Neo Geo CD nationality straps and guest overrides"
question: "Which stock regions shipped with each PCB and BIOS revision, and which guest-region values are emitted by stock, Universe and SMKDan firmware?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0713 — Neo Geo CD nationality straps and guest overrides

- **Question** — Which stock regions shipped with each PCB and BIOS revision, and which guest-region values are emitted by stock, Universe and SMKDan firmware?
- **Why it matters** — Board nationality, guest menu choice and PAL/NTSC timing need independent identities and reproducible defaults.
- **What the references say** — Geolith describes top-loader strap values and aliases Asia to Europe. MAME and FBNeo provide emulated export CDZ choices. The [Universe BIOS install/usage summary](https://consolemods.org/wiki/Neo_Geo:UNIVERSE_BIOS_(UniBIOS)) documents CD use across model families without a complete PCB/region matrix. These are single-source source and catalog claims. A regional CDZ emulator choice does not establish a shipped board variant. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Inventory stock region jumpers and PCB model markings by console and ROM hash. Record guest region values from BIOS menus and program-visible RAM with each installed firmware.
- **Current implementation choice** — Use §8 supported and override rows. Preserve the modeled timebase under region overrides until a timing-specific PCB is established, and let guest firmware persist its own settings.
