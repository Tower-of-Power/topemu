---
system: jaguar
component: "CD EEPROM signaling and defaults"
question: "What host select polarity, ready/busy timing and factory-programmed data appear on retail CD boards? Scope register writes against CS, SK, DI and DO. Collect read-only hashes from untouched units by revision and record ready/busy timing on a sacrificial replacement chip."
impact: high
impact_note: "BIOS startup and persistent unit settings"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2865 — CD EEPROM signaling and defaults

- **Question** — What host select polarity, ready/busy timing and factory-programmed data appear on retail CD boards?
- **Why it matters** — The BIOS reads the unit EEPROM during startup, and reset must preserve previously written data.
- **What the references say** — The schematic specifies a 93C46. MAME and MiSTer differ on host select polarity. Virtual Jaguar initializes a factory stand-in and only partially models commands. See note 10. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Scope register writes against CS, SK, DI and DO. Collect read-only hashes from untouched units by revision and record ready/busy timing on a sacrificial replacement chip.
- **Current implementation choice** — Use the 64 × 16 Microwire protocol and an independently persistent CD-unit image. Prefer the FPGA mapping pending board confirmation.
