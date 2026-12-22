---
system: ngcd
component: "Drive mechanism states"
question: "What is the real no-disc, lid, reset and tray state machine, including bad-address and invalid-track replies?"
impact: medium
impact_note: "BIOS CD player with no game"
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0716 — mechanism states and boot

- **Question** — What is the real no-disc, lid, reset and front-tray command/response state machine, including bad address and invalid track replies? What happens when Scan is issued without a selected stream after Stop or Seek? Which minimal ISO boot checks differ by board?
- **Why it matters** — The BIOS should still open its CD player with no game, and reject malformed media cleanly.
- **What the references say** — [Drive commands](https://wiki.neogeodev.org/index.php?title=CD_drive_commands&oldid=8456) lists front tray commands (single-source (NeoGeoDev)). `ref: geolith@b165a0d:src/geo_cd.c:318-327,360-488,589-637` provides the basic state and fallback (single-source (Geolith)). Desk `neo-geo-cd.md:26-43` and Hong Kong 97 `docs/verification.md:26-29` document the three ancillary ISO files on MAME CDZ (single-source (owner, emulator-measured)).
- **How it could be settled** — Record repeated cold starts and lid/tray cycles on each original BIOS. Vary ISO descriptors and root directory entries independently on authored test discs.
- **Current implementation choice** — See also [U-0711](U-0711-ngcd-empty-drive-and-lid.md) for the board-side lid/empty responses. Keep no-media transport idle and use status-only replies for unsupported commands. A mount has no data delivery without a valid target. Treat the three files as user-facing boot diagnostics and leave actual boot recognition to the guest. The demo retains the prior stream selection on Scan, as specified in CD §1.2. After Stop or Seek, an interior scan therefore reports active on the next Status while leaving both streams disabled and communication at 64/s. The physical mechanism behavior is unverified.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
