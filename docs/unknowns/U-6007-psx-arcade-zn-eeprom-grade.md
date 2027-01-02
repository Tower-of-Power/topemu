---
system: arcade
component: "ZN AT28C16 speed grade"
question: "Is the EEPROM of the ZN boards the plain AT28C16 (1 ms for a byte) or the AT28C16E (200 µs)?"
impact: low
filed_from: "[PlayStation arcade study](../research/psx-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6007 — ZN AT28C16 speed grade

- **Question** — Is the EEPROM of the ZN boards the plain AT28C16 (1 ms for a byte) or the AT28C16E (200 µs)?
- **Why it matters** — Programs poll I/O7 until the write ends. The time sets how long the settings screen and the first start with an empty EEPROM take. A program that waits a fixed time could read a poll result as data.
- **What the references say** — The board list in MAME names only "AT28C16" in an SOP24 package (`single-source`) and its device takes 200 µs for every board. The data sheet gives 0.5 ms typical and 1 ms maximum for the plain part, and 100 µs typical and 200 µs maximum for the E part (`official`, <https://ww1.microchip.com/downloads/en/DeviceDoc/doc0540.pdf>).
- **How it could be settled** — Read the full marking on a board, or time the polling loop after one write on hardware.
- **Current implementation choice** — No driver yet. `top-eeprom-at28c16` takes the time from the board, which starts with 200 µs, the value that MAME uses for these games.
