---
system: ngcd
component: "Neo Geo CD ordered boot traces by firmware revision"
question: "What are the exact conditional paths, transfer modes and register strobes through player entry and game handoff for each firmware row?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0712 — Neo Geo CD ordered boot traces by firmware revision

- **Question** — What are the exact conditional paths, transfer modes and register strobes through player entry and game handoff for each firmware row?
- **Why it matters** — A boot failure needs to be attributable to a missing board service, unsupported profile or bad guest media.
- **What the references say** — The wiki documents an early TOP-SP1 prefix and firmware-local uploads. The hash-identified corpus static inspection establishes early board accesses for front, top, top prototype, CDZ, Universe 3.2/3.3 and SMKDan beta. The owner's FMV and Hong Kong 97 material documents the MAME CDZ disc path. These are single-source firmware and emulator observations. No complete revision-matched cold-boot traces or native late-top dumps were located. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Capture reset through menu using no media, then a purpose-built data disc reaching the first USER call for each row. Pin ROM hashes, board revision, region, watchdog/reset route and emulator options in each trace.
- **Current implementation choice** — Use the §6.2 outline and implement the board services it exercises. Qualify firmware rows with the BIOS-driven fixtures before claiming boot compatibility.

## Universe BIOS CD on CDZ (reference 747)

The §6.2 trace (`crates/top-core/src/ngcd/board.rs`)
isolates a fresh-card setup requirement for both 3.2 and 3.3. The default
TOPLOAD setting inverts the CDZ lid interpretation. Selecting CDZ in the
guest player restores reads and USER dispatch (single-source, local emulator).
The qualification harness prepares a disposable card through that menu.
Confirm the fresh-card default and lid polarity on a physical CDZ as part of
[U-0711](U-0711-ngcd-empty-drive-and-lid.md).
