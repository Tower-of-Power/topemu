---
system: coleco
component: "MegaCart"
question: "Which addresses select a bank on boards smaller than 1 MiB, does a write select too, and does a read of a hot address return the old or the new bank?"
impact: medium
impact_note: "banked homebrew"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4004 — MegaCart hot range per ROM size, write triggers and select order

- **Question** — Which addresses select a bank on boards smaller than 1 MiB, does a write select too, and does a read of a hot address return the old or the new bank?
- **Why it matters** — A wrong hot range switches banks when software only meant to read data, or fails to switch.
- **What the references say** — A compatible board documents `$FFE0–FFFF` for 512 KiB and switching on a read. Forum excerpts give `$FFF8` for 128 KiB and `$FFF0` for 256 KiB, and say the last 64 bytes of every bank are reserved. A flash cart's description says only that an access switches.
- **How it could be settled** — The MegaCart FAQ document from its forum thread, read by a person; the reference emulators; a board on hardware.
- **Current implementation choice** — Any access to `$FFC0–FFFF` selects the bank given by the low address bits masked with the bank count, and a read returns the newly selected bank.
