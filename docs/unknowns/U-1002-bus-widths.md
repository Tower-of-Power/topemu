---
system: tdo
component: "MMIO subword access and SlowBus lanes"
question: "Which byte lanes and side effects are defined for byte reads of MADAM, CLIO, ROM and NVRAM, and which hardware writes respond to a byte strobe?"
impact: medium
impact_note: "a wrong lane or accidental FIFO access changes code and peripheral behavior"
filed_from: "[board spec](../../crates/top-machine-tdo/src/board.rs) for #433"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1002 — MMIO subword access and SlowBus lanes

- **Question** — Which byte lanes and side effects are defined for byte reads of MADAM, CLIO, ROM and NVRAM, and which hardware writes respond to a byte strobe?
- **Why it matters** — A wrong lane or accidental FIFO access changes code and peripheral behavior.
- **What the references say** — The period specification permits ASIC byte reads and calls SlowBus word-only (official). Opera has a restricted byte read path and aliases SRAM byte lanes. MAME models NVRAM through the low-byte mask. ARM60 has no native halfword single-transfer instruction (official). Pinned citations are in the [board spec](../../crates/top-machine-tdo/src/board.rs).
- **How it could be settled** — Use aligned byte and word cycles on RAM, ROM, NVRAM and benign ASIC readback registers. Separate register contents from lane ordering and capture any wait or abort.
- **Current implementation choice** — The board module is a documentation stub. Support documented word transfers. Track narrow MMIO behavior beyond the reference explicitly.
