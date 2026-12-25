---
system: dc
component: "Flash ROM"
question: "What are the fields of the flash factory partition beyond region, language and broadcast standard, and which of them does the boot ROM validate?"
impact: low
impact_note: "the generated flash image must be accepted by the boot ROM"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5282 — Flash ROM: factory partition fields

- **Question** — The full layout of the factory partition (identification bytes, serial number, checksums if any), of the system-settings blocks (date offset, sound mode, automatic start) and of the block-allocation bitmap, and which fields make the boot ROM reject an image.
- **Why it matters** — The family generates the flash image instead of asking for a dump (decision D11).
- **What the references say** — Public write-ups document the five partitions, the three one-digit fields at the start of the factory partition, and the 64-byte logical blocks with a 16-bit check value in the settings partitions.
- **Size** — Settled: MAME (`src/mame/sega/dccons.cpp`) names a 256 KiB part whose top address line is tied high, and the sector table of that part gives the five partitions exactly. Programs see the upper 128 KiB.
- **Factory sector, as MAME describes it** (single source, from dumps; offsets from `1_A000`) — Two copies of one record. ASCII digits first: machine code (2), country, language, broadcast standard; then a name of 32 characters padded with spaces, tool number (4), tool version (2), tool type (2), year (4), month, day, hour and minute (2 each), serial number (8), factory code (4) and a running number (16). Then in binary: the byte sum of all that, the inverted and the plain byte sum of a 6-byte machine identifier, the identifier, the machine type `FF`, a version byte (`FF`, `FE` or `FD` for the three board revisions, in the first copy only) and 64 bytes `FF`. A version byte, a list of names and pseudo-random filler follow. The system-settings partition starts with a record of type 0 that repeats the serial number and the date, with a 16-bit check value.
- **Settings partition, as the homebrew system library reads it** — A 16-character mark and the partition number, 64-byte blocks, a bitmap of used blocks at the end, and a 16-bit CRC in each block. Block 5 has the time of the last clock setting, the language, the sound mode and the automatic start.
- **Checked against one dump** (2026-12-25) — A 128 KiB image with SHA-1 `94d44d7f9529ec1642ba3771ed3c5f756d5bc872` agrees with both descriptions: the five partitions, the order of the fields, the two sums of the machine identifier, and the check values of all 224 used blocks. Its two factory records differ in the region digit, and only the second one has the right byte sum, so the first was edited after it left the factory.
- **Seen in boot ROM 1.01d** (2026-12-25) — It starts from the generated image as it does from the dump. It reads the region digits and the settings block. It asks for the date when the clock is before the time in that block or more than 30 days after it, and takes the date in the factory record when the block cannot be read (`crates/top-dc/src/flash_image.rs`, quirks 2 and 3).
- **Still open** — Whether a boot ROM checks any other of these fields, and the bytes of block 5 that the library calls unknown.
- **How it could be settled** — Re-reading the public flash documentation (plan ticket R-07); booting generated images on the reference emulator.
- **Current implementation choice** — `crates/top-dc/src/flash_image.rs` generates an image with all the fields above, zeros for the serial number and the identifiers, and `FF` for the list of names and the filler. Boot ROM 1.01d accepts it.
