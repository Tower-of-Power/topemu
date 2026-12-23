---
system: wswan
component: "Firmware"
question: "What are the SHA-1 hashes of the three boot ROMs in a citable catalogue, and does any boot ROM verify the footer checksum?"
impact: medium
impact_note: "identification of user-supplied firmware; refusal of a cartridge with a bad checksum"
filed_from: "[top-wswan](../../crates/top-wswan/src/cart.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4370 — Boot ROM hashes and the checksum check

**Question** — What are the SHA-1 hashes of the three boot ROMs in a citable catalogue, and does any boot ROM verify the footer checksum?

**Why it matters** — Firmware is identified by hash only, and a boot ROM that rejects a bad checksum changes which images start.

**What the references say** — The WSdev wiki ("Boot ROM", https://ws.nesdev.org/wiki/Boot_ROM, single-source) gives sizes (4 KiB, 8 KiB), mapping and the state left behind, and prints no hash; it does not describe the SPHINX2 image separately. The "ROM header" page (https://ws.nesdev.org/wiki/ROM_header) marks which footer bytes the boot ROM uses and does not mark the checksum. The community list (https://github.com/WonderfulToolchain/awesome-wsdev) names no free replacement.

**How it could be settled** — Take the hashes from a preservation catalogue; start an image with a wrong checksum on each console.

**Current implementation choice** — `Footer::passes_boot_check` applies only the two documented refusals. No hash is pinned.
