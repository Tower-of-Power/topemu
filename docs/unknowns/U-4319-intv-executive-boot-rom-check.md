---
system: intv
component: "Executive boot ROM check"
question: "What does the Executive accept as boot ROM at $4800 and $7000, in which order, and in what machine state does it start it?"
impact: low
impact_note: "Homebrew with its own boot ROM on the open boot firmware"
filed_from: "[Open Intellivision firmware](../../crates/top-intv/src/open_firmware.rs) (#2861)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4319 — Boot ROM check of the Executive

- **Question** — Before its own start-up the Executive looks for boot ROM at `$4800` and `$7000`. Which contents does it accept, which address does it try first, and what are the stack pointer, the interrupt enable and the other registers when it starts the program there?
- **Why it matters** — A cartridge that starts this way depends on the state it is entered in. The open boot stub has to make the same choice for a cartridge that answers at one of the addresses with data, RAM or nothing.
- **What the references say** — The Intellivision Wiki says that the Executive checks both addresses for viable ROM ("Executive ROM"). Its memory map says that RAM at `$7000` confuses the start-up, that ROM there is fine without the ECS, and that RAM at `$4800` is fine only with boot ROM at `$7000`. It gives neither the test nor the entry state. No Executive image or disassembly was read.
- **How it could be settled** — Run a test cartridge on a console with the stock Executive. Give it one word at `$4800` or `$7000`, step that word through its values, and let the program there store the registers in RAM.
- **Current implementation choice** — The open stub tries `$7000` first and then `$4800`. It accepts a first word from `$0001` to `$03FF`, which leaves out `HLT`, cleared RAM, wider data and the floating bus. It enters the program with interrupts off, R6 at `$02F1`, cleared RAM and the default interrupt handler installed. Stock launches are not affected, because the stock Executive makes its own check.
