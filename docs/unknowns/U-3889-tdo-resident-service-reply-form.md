---
system: tdo
component: "Open boot ROM, resident services"
question: "In what form does the resident system-information service return a value for a tag, and what must the three ROM-component services return when the ROM holds no components?"
impact: resolved
impact_note: "answered in the boot specification, sections 4.2 and 6"
filed_from: "open boot ROM, [firmware/tdo-open](../../firmware/tdo-open/README.md) (issue #905)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3889 — Reply form of the resident services

- System — `tdo`
- Impact — resolved
- Source and contract — [boot specification](../specs/3do-open-firmware-boot.md) §6, #905, M-3DO epic #422

## Question

In what form does the resident system-information service (slot 3 of the table at `0x200`) return a value for a tag, and what must the three ROM-component services (slots 7 to 9) return when the ROM holds no components?

## Why it matters

The specification says that the open ROM should answer 60 for tag `0x10001` and "not supported, 0" for tag `0x30002`. It gives the arguments (tag, buffer, size) and two error replies, but not where a value goes: in R0, in the buffer, or both, and which status then means success. For slots 7 to 9 it names the services and gives no result for a ROM without components.

## What the references say

Answered. The [boot specification](../specs/3do-open-firmware-boot.md) §6 now gives the reply form of slot 3 (the answer is in R0, the buffer is extra data for some tags) and the results of slots 7 to 9 (0 when there is no such component). §4.2 confirms the version bytes at `0x94` and `0x95`. The basis is the vendor source, cited there.

## How it was settled

By reading the vendor source on the specification side. No console measurement was made.

## Current implementation choice

Slots 3 and 4 return `0xFFFFFFFF` for every tag, which selects the kernel's defaults. Slots 7 to 9 return 0. The second is what the specification asks for. The first remains valid but keeps the defaults for `0x10001` and `0x30002` until the ROM follows §6.
