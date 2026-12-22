---
system: ngcd
component: "Neo Geo CD sound-mailbox edge and Z80 RAM protection"
question: "Does a masked or bus-held command remain pending, what clears it, and can executing Z80 code write all 64 KiB?"
impact: medium
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0707 — Neo Geo CD sound-mailbox edge and Z80 RAM protection

- **Question** — Does a masked or bus-held command remain pending, what clears it, and can executing Z80 code write all 64 KiB?
- **Why it matters** — Sound boot and low-latency playback depend on command loss or replay at reset, NMI enable and upload release boundaries.
- **What the references say** — Geolith pulses NMI on an enabled 68000 write, ignores reads for clearing command, and accepts extra Z80 aliases. NeoCD schedules a command one master tick later. MAME gates the pending latch line. All three expose writable 64 KiB, while the [Z80 wiki](https://wiki.neogeodev.org/index.php/Z80) suggests a possible real-hardware write-protection split. Emulator RAM behavior is consensus and I/O details are single-source per emulator. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Trace two commands while masked, read/write port $00, then unmask or release BUSREQ and record NMI and mailbox contents. Repeat at each reset edge and probe writes across $F800.
- **Current implementation choice** — Use Geolith port behavior and NMI eligibility at the command strobe. Expose a full 64 KiB writable array.
