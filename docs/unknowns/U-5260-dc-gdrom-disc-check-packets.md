---
system: dc
component: "GD-ROM drive"
question: "How do the length and contents of the 71 reply vary, and what do the flags of packets 70 and 71 mean?"
impact: low
impact_note: "the boot ROM and GD-ROM syscall GDCC_INIT decode one byte from the first framed record and test bit 4 (0x10); any program inspecting other records or bits would see synthetic data"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5260 — GD-ROM drive: the disc check packets

- **Question** — Which parts of the reply depend on the drive, medium or request? Does bit 7 of the first parameter trigger a fresh check? What do the low five bits select?
- **Why it matters** — The boot ROM's GD-ROM syscall library decodes the `71` reply with a variable-length record parser and tests bit 4 (`0x10`) of the first decoded byte; programs calling `GDCC_INIT` fail with disc-check error `0x10` if that bit is clear. What the remaining bytes and flags mean on hardware is still unknown.
- **What the references say** — [Drive specification, quirk 17](../../crates/top-gdrom/src/lib.rs) lists the source revisions. Sega SPI p. 39 omits the pair, but appendix I lists a check in progress under `2/04/01` (`official`). Flycast and MAME agree on no payload for `70` and data for `71` (`consensus` on direction). The 1012-byte size is Flycast's fixed response (`single-source`). MAME's notes suggest variable length, a recheck flag and distinct results for GD and MIL-CD, based in part on MIL-CD observations. Its fixed reply cannot establish those hardware rules (`single-source`).
- **What was observed** — In boot ROM revision 1.01d (SHA-1 in the boot ROM list of `top-dc`), the disc-check routine sends `70` with byte 1 set to `0x1F` (or `0x9F`) and then `71` with byte 1 set to `0x1F`, reads up to 1024 bytes, and decodes one byte from record 0: byte 0 is skipped, byte 1 gives the record length `L`, and byte `L - 1` is the decoded byte. The routine requires bit 4 (`0x10`) of that decoded byte to be set; an all-zero reply caused `L = 0` and an out-of-bounds read at offset `-1`, which accidentally passed during initial boot in one layout but failed when a retail program re-ran `GDCC_INIT` (2026-12-25).
- **How it could be settled** — A bus capture from a console with several discs (GD-ROM, CD-ROM XA, audio CD) and different byte 1 flags.
- **Current implementation choice** — `top-gdrom` ends `70` without data, answers `71` with 1012 bytes whose first record has length 3 (`reply[1] = 3`) and payload `0x1F` for GD-ROM or CD-ROM XA discs (and `0x00` for other discs), and preserves the drive state for GD-ROM/CD-ROM XA or stops it otherwise. Flycast explicitly selects pause for the former.
