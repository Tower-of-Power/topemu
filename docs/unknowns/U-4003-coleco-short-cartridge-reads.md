---
system: coleco
component: "standard cartridge"
question: "What does a read return from a cartridge select that has no ROM chip, for example `$A000` on an 8 KiB cartridge?"
impact: low
impact_note: "software that reads past its own ROM"
filed_from: "[top-coleco](../../crates/top-coleco/src/cart.rs) (ColecoVision skeleton)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4003 — Reads of a standard cartridge above the end of its ROM

- **Question** — What does a read return from a cartridge select that has no ROM chip, for example `$A000` on an 8 KiB cartridge?
- **Why it matters** — An image shorter than 32 KiB could be mirrored or left undriven.
- **What the references say** — The console gives each 8 KiB its own select, so an absent chip should leave the bus undriven. No document read addresses it, and original boards differ in how they wire chips to selects.
- **How it could be settled** — A read test on hardware with an 8 KiB and a 16 KiB cartridge.
- **Current implementation choice** — The read is not driven by the cartridge; the machine assembly supplies the undriven value.
