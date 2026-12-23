---
system: tdo
component: "Open boot ROM, resident services"
question: "In what form does the resident system-information service return a value for a tag, and what must the three ROM-component services return when the ROM holds no components?"
impact: medium
impact_note: "without it the open ROM answers every tag with the kernel default, which reports a 50 Hz field frequency and a ROM filesystem that does not exist"
filed_from: "open boot ROM, [firmware/tdo-open](../../firmware/tdo-open/README.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3889 — Reply form of the resident services

- System — `tdo`
- Impact — medium
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md) §6, #905, M-3DO epic #422

## Question

In what form does the resident system-information service (slot 3 of the table at `0x200`) return a value for a tag, and what must the three ROM-component services (slots 7 to 9) return when the ROM holds no components?

## Why it matters

The specification says that the open ROM should answer 60 for tag `0x10001` and "not supported, 0" for tag `0x30002`. It gives the arguments (tag, buffer, size) and two error replies, but not where a value goes: in R0, in the buffer, or both, and which status then means success. For slots 7 to 9 it names the services and gives no result for a ROM without components.

## What the references say

The [boot specification](../specs/3do-open-firmware-boot.md) §6 is the only text the implementer may read, and it does not say. Its author read the vendor source and can amend it.

## How it could be settled

An amendment of §6 with the reply form of slot 3 for a word value and for the platform answer, and with the result of slots 7 to 9 that the kernel takes as "no such component".

## Current implementation choice

Slots 3 and 4 return `0xFFFFFFFF` for every tag, which selects the kernel's defaults. Slots 7 to 9 return 0.
