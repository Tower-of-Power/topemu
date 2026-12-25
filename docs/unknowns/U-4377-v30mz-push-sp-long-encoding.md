---
system: wswan
component: "PUSH SP, long encoding"
question: "Does PUSH SP through 0xFF /6 (FF F4) store the stack pointer before or after the decrement?"
impact: low
impact_note: "assemblers use the one-byte encoding"
filed_from: "[V30MZ core](../../crates/top-v30mz/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4377 — `PUSH SP` through the group encoding

- **Question** — Does `PUSH SP` through `0xFF /6` (`FF F4`) store the stack pointer before or after the decrement?
- **Why it matters** — The two encodings may store different values. Assemblers emit the one-byte form, so only hand-made code would notice.
- **What the references say** — The one-byte form `0x54` stores the decremented value on the V30MZ (`WSCpuTest`, test-measured). The program does not try `FF F4`. On an NEC V20 both forms store the decremented value (SingleStepTests/v20 at `ac81c1125c0450da88b5bb420f015584afee58c9`, files `54` and `FF.6`, test-measured on that chip).
- **What the reference emulator does** — `single-source (Mesen2)`. It reads the operand first, so the long form stores the value before the decrement `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:1046-1048`, while the short form stores the decremented one `ref: Mesen2@b9fa69dd:Core/WS/WsCpu.cpp:202-206`.
- **How it could be settled** — Run `FF F4` on a console and read the word at the top of the stack.
- **Current implementation choice** — As the reference (`crates/top-v30mz/src/cpu.rs`). The V20 vector test leaves the case out.
