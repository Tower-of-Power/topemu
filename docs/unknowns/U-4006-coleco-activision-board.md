---
system: coleco
component: "Activision cartridge board"
question: "Does `$FF80` also select bank 0, which data bit carries the EEPROM line on a read, do reads trigger the latches, and which EEPROM part does each title use?"
impact: medium
impact_note: "saves of the homebrew titles on this board"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4006 — Activision board: `$FF80`, the EEPROM read bit and the parts

- **Question** — Does `$FF80` also select bank 0, which data bit carries the EEPROM line on a read, do reads trigger the latches, and which EEPROM part does each title use?
- **Why it matters** — Saves fail if the data line is read on the wrong bit or the part has the wrong size.
- **What the references say** — Forum excerpts give the bank and EEPROM addresses as writes and `$FF80` as the read address. Another thread lists `$FF80` as the fourth bank address. One title is associated with a 24C08.
- **How it could be settled** — The forum threads read by a person, the reference emulators, the board's schematic.
- **Current implementation choice** — Only writes move the latches. Reading `$FF80` leaves the bank unchanged and returns the ROM byte with bit 0 replaced by the data line. The header alone selects no EEPROM. A board override can specify the part. The address pins are low and a page write takes 5 ms, rounded up to a tick.
