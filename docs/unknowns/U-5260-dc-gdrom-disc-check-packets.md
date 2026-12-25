---
system: dc
component: "GD-ROM drive"
question: "Which full 1012-byte payload does a real drive return for packet 71, and what do all five flag bits in byte 1 of packets 70 and 71 mean?"
impact: low
impact_note: "the boot ROM and GD-ROM syscall GDCC_INIT decode one byte from the first framed record and test bit 4 (0x10); any program inspecting other records or bits would see synthetic data"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5260 — GD-ROM drive: the disc check packets

- **Question** — The full 1012 bytes that a real drive returns for packet code `71`, whether the extra bytes vary by disc or drive, and the meaning of all five bits (`0x1F`) in byte 1 of packets `70` and `71`.
- **Why it matters** — The boot ROM's GD-ROM syscall library decodes the `71` reply with a variable-length record parser and tests bit 4 (`0x10`) of the first decoded byte; programs calling `GDCC_INIT` fail with disc-check error `0x10` if that bit is clear. What the remaining bytes and flags mean on hardware is still unknown.
- **What the references say** — Sega's packet specification (version 1.30, read in full on 2026-12-24) does not list these codes. Flycast sends no data for `70`, sends a recorded 1012-byte table for `71`, and leaves the drive in pause for a GD-ROM or CD-ROM XA disc and in standby for any other.
- **What was observed** — In boot ROM revision 1.01d (SHA-1 in the boot ROM list of `top-dc`), the disc-check routine sends `70` with byte 1 set to `0x1F` (or `0x9F`) and then `71` with byte 1 set to `0x1F`, reads up to 1024 bytes, and decodes one byte from record 0: byte 0 is skipped, byte 1 gives the record length `L`, and byte `L - 1` is the decoded byte. The routine requires bit 4 (`0x10`) of that decoded byte to be set; an all-zero reply caused `L = 0` and an out-of-bounds read at offset `-1`, which accidentally passed during initial boot in one layout but failed when a retail program re-ran `GDCC_INIT` (2026-12-25).
- **How it could be settled** — A bus capture from a console with several discs (GD-ROM, CD-ROM XA, audio CD) and different byte 1 flags.
- **Current implementation choice** — `top-gdrom` ends `70` without data, answers `71` with 1012 bytes whose first record has length 3 (`reply[1] = 3`) and payload `0x1F` for GD-ROM or CD-ROM XA discs (and `0x00` for other discs), and leaves the drive in pause for GD-ROM/CD-ROM XA or standby otherwise.
