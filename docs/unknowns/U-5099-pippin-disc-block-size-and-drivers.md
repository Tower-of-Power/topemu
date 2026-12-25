---
system: pippin
component: "Pippin disc layout"
question: "What logical block size (sbBlkSize) and driver partition types/flags do retail Pippin CD-ROMs use in Block 0 and the Apple Partition Map?"
impact: medium
impact_note: "S-8 reader in top-disc"
filed_from: "[Pippin disc layout spec](../research/pippin/disc-layout.md) (issue #2859)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5099 — Pippin CD-ROM block size and driver partitions

- **Question** — Do retail Pippin CD-ROMs record `sbBlkSize = 512` or `sbBlkSize = 2048` in Block 0 (`Block0`), and which driver partition types (`Apple_Driver`, `Apple_Driver43`, etc.), `ddSize` / `ddType` values, and `pmPartStatus` bits appear across retail pressings?
- **Why it matters** — `S-8` (Apple Partition Map + HFS reader in `crates/top-disc`) must correctly convert `pmPyPartStart` and `pmMapBlkCnt` into CD-ROM 2048-byte sector offsets and locate the bootable `Apple_HFS` partition reliably across all retail and hybrid discs.
- **What the references say** — Standard Apple documentation (*Inside Macintosh: Devices*, ch. 3) and generic APM parsers (NetBSD, Linux, macOS `IOApplePartitionScheme`) handle both `512` and `2048` byte `sbBlkSize` values (`consensus`). No Pippin Technical Note read in [disc-layout.md](../research/pippin/disc-layout.md) specifies whether retail pressings mastered with Toast CD-ROM Pro 2.5.6+ always write `sbBlkSize = 2048` or `512`, or which specific driver partition entries are required for the ROM to mount the disc. No retail disc image was opened for this research.
- **How it could be settled** — Inspect Block 0 and APM entries (`pmParType`, `pmPartStatus`, `sbBlkSize`, `ddBlock`, `ddSize`, `ddType`) of verified retail Pippin disc dumps locally when media is available, and record the observed distribution (without committing disc data or titles).
- **Current implementation choice** — `disc-layout.md` specifies that `S-8` must read `sbBlkSize` from Block 0 (supporting both `512` and `2048`) rather than assuming a fixed block size.
