---
system: wswan
component: "Handy Sonar (SWJ-BAN00F)"
question: "How does the Handy Sonar cartridge decode its 74HCT373A latch and Hondex sonar hardware on the WonderSwan cartridge bus, and how is the sonar module powered?"
impact: medium
impact_note: "blocks emulation of the Handy Sonar fish-finder cartridge"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4413 — Handy Sonar cartridge bus decode, echo protocol, and power supply

- **Question** — On the *WonderSwan Handy Sonar* (`SWJ-BAN00F`, PCB `04041009EAC0003`), how are the `74HCT373A` octal latch and the Hondex 200 kHz sonar circuitry decoded in cartridge memory (`0x10000–0xFFFFF`) or I/O space (`$C0–$FF`), how does software trigger ultrasonic pings and read digitized echo samples (bit width, timing, `/IRQ` usage), and is the sonar hardware powered by separate AAA batteries in the cartridge shell or from the console supply?
- **Why it matters** — Without the bus decode and sample format, both dumped ROM revisions (`2AB9852D` and `D4188811`) can only run their UI/encyclopedia menus and cannot display simulated sonar depth charts.
- **What the references say** — MAME (`43299ee9`, `hash/wswan.xml:1149-1184` `handsonr`/`handsonra`, `single-source`) documents PCB `04041009EAC0003` carrying `BANDAI 2001` (which has no GPO ports), 1 MiB ROM, and a `74HCT373A` latch, but maps the cartridge to the plain `ws_rom` slot with no sonar emulation. WSdev has no Handy Sonar page, and Mesen2 (`b9fa69dd`), ares (`99a40a48`), Mednafen/Beetle (`77d26500`), and MiSTer (`c964245d`) do not emulate it. Secondary descriptions conflict on whether the cartridge houses its own AAA batteries or runs solely off the console's AA cell.
- **How it could be settled** — Trace the `04041009EAC0003` PCB (including the Hondex analog/ADC daughterboard and battery contacts), inspect the `SWJ-BAN00F` ROM's polling and port/memory access routines, and capture bus transactions while the transducer is submerged in water versus disconnected/powered off.
- **Current implementation choice** — Not implemented. Both ROMs load as standard Bandai 2001 ROM cartridges without sonar hardware responses.
