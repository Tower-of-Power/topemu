---
system: wswan
component: "WonderBorg / Robot Works (PTS-0123)"
question: "How is the Robot Works cartridge IR emitter wired to Bandai 2003, what is the IR carrier and bytecode protocol, and what firmware runs on the WonderBorg Elan EM78P451AQ MCU?"
impact: medium
impact_note: "blocks emulation of Robot Works IR transmission and virtual WonderBorg execution"
filed_from: "[WonderSwan accessories research](../research/wswan/accessories.md) (epic #2951)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4414 — WonderBorg cartridge IR wiring, bytecode protocol, and MCU firmware

- **Question** — On the *Robot Works* cartridges (`PTS-0123` Ver 1.0 and `PTS-0123A` Ver 1.5, `SWJ-BAN033`/`034`), which `BANDAI 2003` GPO pins (ports `$CC`/`$CD`) or other cartridge lines drive the integrated IR emitter, is the carrier modulated in hardware (e.g., ~38 kHz oscillator) or software bit-banged, what are the IR pulse encoding and compiled rule-table bytecode format, and what firmware is programmed into the WonderBorg's OTP Elan `EM78P451AQ` microcontroller?
- **Why it matters** — Emulating *Robot Works* program downloads — or attaching a virtual WonderBorg simulator to test user rule tables — requires knowing both the cartridge-side IR trigger mechanism and the robot-side packet/bytecode semantics.
- **What the references say** — MAME (`43299ee9`, `hash/wswan.xml:2212-2269` `robworks`/`robworks1`, `single-source`) documents `BANDAI 2003`, `GIZA`, 1 MiB ROM (`6ADF0E32` / `BE6BE690`, serials `SWJ-BAN033` / `SWJ-BAN034` "Ver.1.5"), 32 KiB SRAM, RTC, an integrated IR port on the cartridge, and an undumped Elan `EM78P451AQ` MCU inside the robot, marking both sets `supported="partial"`. `remy/ws-pcb-db` (`1c56a2a9`, `Sheet1.csv:117,126` and `Sheet2.csv:117,126`) independently confirms PCBs `PTS-0123` / `PTS-0123A`, SRAM save, and both ROM CRC32s. WSdev documents `BANDAI 2003` GPO registers `$CC`/`$CD` (`single-source`) without specifying *Robot Works* pin assignments. Mesen2 (`b9fa69dd`), ares (`99a40a48`), MAME, Mednafen/Beetle (`77d26500`), and MiSTer (`c964245d`) do not emulate the cartridge IR port or the WonderBorg.
- **How it could be settled** — Trace the `PTS-0123` / `PTS-0123A` PCB between `BANDAI 2003` pins 2–5 (`GPO 3..0`) and the IR LED driver, capture the optical IR waveform during *Robot Works* program downloads with controlled rule-panel inputs (and compare against the PC *Robot Works* serial-IR puck), and decapsulate/read an `EM78P451AQ` from a WonderBorg unit.
- **Current implementation choice** — Not implemented. *Robot Works* runs only as a standard Bandai 2003 + SRAM + RTC cartridge with GPO writes latched per `U-4380`.
