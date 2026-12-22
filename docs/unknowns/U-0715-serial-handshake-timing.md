---
system: ngcd
component: "Serial handshake"
question: "What are the per-revision CDCK/HOCK delays, command timeout, checksum-error reply and idle-phase change on entering play?"
impact: medium
impact_note: boot and transfer polling
filed_from: "Neo Geo CD drive and media spec (the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`), crates/top-core/src/ngcd/drive.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0715 — serial handshake timing

- **Question** — What are the per-revision CDCK/HOCK delays, command timeout and checksum-error response, and how does the idle request phase change on entering play?
- **Why it matters** — Early boot and transfer progress depend on software polling and the next communication interrupt.
- **What the references say** — The [top-loader trace](https://wiki.neogeodev.org/index.php?title=CD_drive_control&oldid=8312) shows the edge order and roughly 64 Hz (hw-measured for its setup). `ref: geolith@b165a0d:src/geo_cd.c:329-355,1149-1194,1759-1815` models instantaneous edges and current status on a bad checksum (single-source (Geolith)).
- **How it could be settled** — Capture HOCK, CDCK, nibble bus and /IRQ on each mechanism while a synthetic guest stalls each half of a packet and submits a bad checksum.
- **Current implementation choice** — Use Geolith pointer and strobe transitions and its nominal idle and active periods.

See the NGCD drive spec (`crates/top-core/src/ngcd/drive.rs`) for the behaviour contract and pinned references.
