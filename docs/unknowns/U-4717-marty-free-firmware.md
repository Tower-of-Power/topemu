---
system: marty
component: "Firmware"
question: "Can the replacement ROMs of the Free FM Towns Project boot software on the console's memory map?"
impact: medium
impact_note: "without them the console needs the original firmware"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4717 — Free firmware on the console configuration

**Question** — Can the replacement ROMs of the Free FM Towns Project boot software on the console's memory map?

**Why it matters** — Without them the console needs the original firmware.

**What the references say** — The project (`ref: TOWNSROM@7c0aa28be7a75d632564dc356cc5672cc16e7f20`) replaces the computers' system, operating system, font and dictionary ROMs. Its files do not mention the Marty and it has no replacement for the 2 MiB extension ROM.

**How it could be settled** — Try it on the reference emulator with the console profile, then read which addresses it uses.

**Current implementation choice** — The original firmware is required.
