---
system: odyssey2
component: "Thomson EF9341"
question: "Are all 2,560 bytes of the EF9341 internal character ROM (128 alphanumeric + 128 semigraphic 8x10 glyphs) verified against a silicon dump?"
impact: low
impact_note: "built-in text and semigraphic glyph shapes on Videopac+ G7400"
filed_from: "[EF9340/EF9341 specification](../../crates/top-ef934x/src/lib.rs) (issue #2882)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4207 — EF9341: internal character ROM verification

- **Question** — Does the 2,560-byte character generator table transcribed from the EF9340/EF9341 data sheet match the mask ROM inside real EF9341 parts used on Videopac+ G7400 and Jopac consoles?
- **Why it matters** — Minor pixel differences in internal alphanumeric or semigraphic glyphs would show up on screens that use the built-in character set rather than redefined characters in extended RAM.
- **What the references say** — [MAME's `ef9340_1.cpp`](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/video/ef9340_1.cpp) loads a 2,560-byte ROM (`charset_ef9340_1.rom`, CRC-32 `8de85988`, SHA-1 `f8e3892234da6626eb4302e171179ada5a51fca8`) flagged `BAD_DUMP` with a note that it was taken from the data sheet (`single-source (MAME)`).
- **How it could be settled** — Reading all 256 glyphs slice-by-slice through the EF9341 `READ_SLICE` command on real hardware (G7400, Jopac or Minitel) and comparing the SHA-1 against `f8e3892234da6626eb4302e171179ada5a51fca8`.
- **Current implementation choice** — `top-ef934x` bundles no ROM bytes; the host supplies `CharacterRom` (2,560 bytes) and records `CHARACTER_ROM_SHA1` as the unverified reference digest.
