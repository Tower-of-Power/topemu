---
system: pyuta
component: "ROM and I/O decode"
question: "Does A13 alias on 8 KiB boards, do E108 and E10C switch ROMs, and what drives empty or odd addresses?"
impact: high
filed_from: "[Pyūta Jr. board](../../crates/top-pyuta/src/lib.rs) ([Q5](../research/pyuta-jr/README.md#9-open-hardware-questions))"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5824 — Pyūta Jr. slot select and undriven bytes

- **Question** — Does A13 alias on 8 KiB boards, do E108 and E10C switch ROMs, and what drives empty or odd addresses?
- **Why it matters** — The wrong mapping changes cartridge fetches. An unintended odd-byte alias can double a destructive port operation.
- **What the references say** — ePyuTa [E1] repeats 8 KiB images and returns FF for holes (single-source). MAME [M2, M3] applies computer selects to the Jr. MiSTer [F1] keeps the slot mapped, consistent with ePyuTa without BASIC. The E110 model value does not prove a physical device.
- **How it could be settled** — CART1 should sweep address patterns on each geometry before and after the select writes. Trace enables at both byte lanes of each I/O address and vary the previously driven data with an empty slot.
- **Current implementation choice** — Mirror 8 KiB in the upper window, keep 16 and 32 KiB linear and ignore both select writes. Use only the listed even port addresses. Read zero at E110 and FF for memory holes.
