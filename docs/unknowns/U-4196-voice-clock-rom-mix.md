---
system: odyssey2
component: "The Voice"
question: "What crystal clocks the speech chip in the module, which serial ROM part holds the module's phrases, and at what level is speech mixed with the console sound?"
impact: medium
impact_note: "pitch and loudness of speech"
filed_from: "[Odyssey² research note](../research/odyssey2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4196 — The Voice: crystal, serial ROM part and mix level

- **Question** — What crystal clocks the speech chip in the module, which serial ROM part holds the module's phrases, and at what level is speech mixed with the console sound?
- **Why it matters** — The crystal sets pitch and speed of every phrase. The ROM part decides how the dump is addressed.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) documents the bus side: the write addresses, the reset bit, the bank selection and the load-request line on T0 (`single-source`). The speech chip's data sheet gives 3.12 MHz as its nominal crystal (`official` for the chip, `unverified` for the module). Speech ROM hashes are not published in any documentation-class source; [MAME's software list](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/hash/videopac.xml) has them, with a 2 KiB ROM inside the chip, a 16 KiB serial ROM in the module, and another in one cartridge. [MAME's module source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/bus/odyssey2/voice.cpp) uses a 3.12 MHz crystal, a 32 KiB internal bank and a cartridge bank of up to 32 KiB, address bits 0–6 as the phrase, data bit 5 low as reset, and inverts the load request for T0. It calls the mix level subjective, because the module has its own speaker and volume control.
- **How it could be settled** — The module's service manual or a board photograph for the crystal and the ROM part; a recording of a known phrase for pitch and level.
- **Current implementation choice** — `top-odyssey2` follows the reference (`voice.rs`): crystal, serial address map and reset. Like the reference it starts with the reset released; the state of that latch at power-on is not known either. `top-machine-odyssey2` (note 9) adds speech to the chip's sound at a level of our choice: the full swing of the converter is about that of the chip.
