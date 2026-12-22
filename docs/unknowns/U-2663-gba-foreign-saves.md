---
system: gba
component: "Foreign save padding and byte order"
question: "Which oversized raw files are padded payloads, and what identifies their EEPROM order?"
impact: unrated
filed_from: "S-GBA-CART (#471)"
---
# U-2663 — GBA Foreign save padding and byte order

**Question.** Which oversized raw files are padded payloads, and what identifies their EEPROM order?

**Why it matters.** The extension and byte count may fit two incompatible device or format choices.

**Evidence.** mGBA SaveConverter.cpp 203–227 identifies both EEPROM orders and optional RTC trailer lengths. Mesen2 GbaEeprom.h 59–73 and 114–125 uses the reversed order. NanoBoyAdvance backup_file.hh 29–48 allows short unknown tails. See the format table in the header. Source pins and confidence are in the [cartridge spec](../../crates/top-core/src/gba/cart/backup.rs).

**How to settle it.** Obtain identified exports from each relevant producer and compare a synthetic asymmetric page and padding region.

**Current choice.** Export exact-sized canonical payload. Require known import layout or report ambiguity without replacing the input.
