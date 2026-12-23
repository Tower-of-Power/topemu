---
system: dc
component: "Flash ROM"
question: "What are the fields of the flash factory partition beyond region, language and broadcast standard, and which of them does the boot ROM validate?"
impact: medium
impact_note: "the generated flash image must be accepted by the boot ROM"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5282 — Flash ROM: factory partition fields

- **Question** — The full layout of the factory partition (identification bytes, serial number, checksums if any), of the system-settings blocks (date offset, sound mode, automatic start) and of the block-allocation bitmap, and which fields make the boot ROM reject an image.
- **Why it matters** — The family generates the flash image instead of asking for a dump (decision D11).
- **What the references say** — Public write-ups document the five partitions, the three one-digit fields at the start of the factory partition, and the 64-byte logical blocks with a 16-bit check value in the settings partitions.
- **Conflict on the size** — One public memory-map page gives the flash ROM as 256K; the partition layout programs use and the homebrew library documentation give 128 KiB (five partitions of 64, 32, 8, 8 and 16 KiB). Whether the part is larger than the range programs see, and what the upper half holds if so, is not known.
- **How it could be settled** — Re-reading the public flash documentation (plan ticket R-07); booting generated images on the reference emulator.
- **Current implementation choice** — `top-dc` only maps the three one-digit fields (`flash_digit`). No generator exists yet.
