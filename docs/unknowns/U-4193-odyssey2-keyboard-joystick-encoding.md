---
system: odyssey2
component: "Console board"
question: "Which joystick does each row-select value put on the bus, which of port 2 bits 5–7 is the low bit of the column number, and which key does the encoder report when several keys of a row are down?"
impact: low
impact_note: "player order and multi-key presses"
filed_from: "[board specification](../../crates/top-odyssey2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4193 — Joystick select values and keyboard encoder output

- **Question** — Which joystick does each row-select value put on the bus, which of port 2 bits 5–7 is the low bit of the column number, and which key does the encoder report when several keys of a row are down?
- **Why it matters** — A swapped select swaps the players; a wrong bit order makes every key read as another. Both are found at the first boot, so the impact is low.
- **What the references say** — [Odyssey² technical specs](https://atarihq.com/danb/files/o2doc.pdf) (Boris, 1998) §1.2 says row value 0 enables joystick 2 and value 1 joystick 1; §5 of the same document says the right joystick is selected with bits 0–2 at 0 and the left with bit 2 at 1. It gives bits 5–7 as the column number without a bit order, and the contacts as up, right, down, left, button on bits 0–4 without stating that they are active low. Some titles expect the first player on the other joystick. [MAME's driver](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/mame/philips/odyssey2.cpp) puts the left joystick on row select 0, and models the encoder as a priority encoder with active-low outputs: 7 minus the column, highest column first. It notes that titles disagree on which joystick is player 1.
- **How it could be settled** — Booting the firmware with a known key held and comparing with the documented key codes; the schematic of the keyboard encoder.
- **Current implementation choice** — The same as the reference; the host offers a joystick swap.
