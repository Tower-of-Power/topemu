---
system: odyssey2
component: "Intel 8048 (MCS-48)"
question: "Do `ANL` and `ORL` on port 1 and port 2 combine the mask with the output latch or with the pin levels, and what is on port 2 bits 0–3 after an expander access?"
impact: low
impact_note: "boards where a port line is pulled low from outside while the program masks other bits"
filed_from: "[MCS-48 specification](../../crates/top-mcs48/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4202 — Source of `ANL`/`ORL` on ports and port 2 after an expander access

- **Question** — Do `ANL` and `ORL` on port 1 and port 2 combine the mask with the output latch or with the pin levels, and what is on port 2 bits 0–3 after an expander access?
- **Why it matters** — On the Odyssey² all port 1 lines are outputs, but port 2 bits 4–7 are keyboard inputs, so a pin-based read-modify-write would write zeros into those latch bits.
- **What the references say** — The manual describes the result as remaining on the port. A later compilation says the port is read and then masked (`single-source`). For the expander the 1978 edition says the previous contents of port 2 bits 0–3 are lost: after a read the lines are left in input mode, after a write, AND or OR they hold the value written (`official`, ambiguous about which value). [MAME's processor source](https://github.com/mamedev/mame/blob/43299ee947b34307404b8c726a19cefd1357d1ad/src/devices/cpu/mcs48/mcs48.cpp) uses the latch for `ANL` and `ORL`, and an expander access leaves its data, or ones after a read, in the low nibble of the port 2 latch.
- **How it could be settled** — A test with one port line held low from outside: execute `ORL P2,#0`, release the line, read the port.
- **Current implementation choice** — The same as the reference.
