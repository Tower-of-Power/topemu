---
system: dc
component: "Maple controller"
question: "Which byte order do the two current fields have, how is the free status padded, and what does a controller answer to a malformed request?"
impact: low
impact_note: "programs that show the device status or send wrong requests"
filed_from: "[Maple controller](../../crates/top-maple/src/controller.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5274 — Maple controller: status details and malformed requests

- **Question** — (a) Are the standby and maximum current stored low byte first or high byte first? (b) How are the two texts of the free status laid out? (c) What is the reply to a get-condition request without a function word, or to a write?
- **What the references say** — Sega, *Peripheral Hardware Specifications: Dreamcast Controller*, revision 1.00 (official): §4.4 prints the currents as `01 AE` and `01 F4`, which is high byte first; §4.5 prints two texts of 36 and 37 characters and calls them 40 bytes of data. Comstedt, "Maple Bus": both currents are little-endian. Sega, *FT0: Controller Function*, revision 0.90 (official) §5: a command that is not in its list gets the unknown-command reply. Sega, *System Architecture* §5.2 (official): writing data to the controller gives no response.
- **Current implementation choice** — `top_maple::controller` stores the currents low byte first, pads each text with spaces to 40 bytes, answers a missing function word with "function not supported", and a write with "unknown command", as the document of the function itself says.
- **How it could be settled** — A console test that dumps the reply to an all status request, and the replies to a get-condition request without payload and to a set-condition request.
