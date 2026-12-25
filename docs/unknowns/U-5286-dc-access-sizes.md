---
system: dc
component: "Board access"
question: "What does an access do whose size the target does not support?"
impact: low
impact_note: "programs that read or write registers with the wrong size by mistake"
filed_from: "[board access](../../crates/top-dc/src/board/access.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5286 — Board: accesses of an unsupported size

- **Question** — (a) What does a 1-byte or 2-byte access to a register do that takes only 4 bytes? (b) What does a write of fewer than 32 bytes to the inputs of the tile accelerator do, and what does a read there give? (c) What does a write of 2 or 4 bytes to the flash ROM do, which has a bus of 8 bits?
- **Why it matters** — A program that does it by mistake works on the console in one of these ways.
- **What the references say** — Sega, *Dreamcast / Dev.Box System Architecture* (*official*): the system registers, the bus control registers and the sound chip take only 4-byte accesses (§2.2.2, §4.1, §4.2); the drive takes 1 or 2 bytes at 4-byte boundaries (§4.1); the tile accelerator takes only 32-byte writes and cannot be read (§2.2.2, §3.4); the ROMs can be accessed with 1, 2, 4 or 32 bytes (§4.1). It does not say what other accesses do.
- **How it could be settled** — A test program on a console that makes these accesses and reads the registers and memories afterwards.
- **Current implementation choice** — `top_dc::board` touches a register once per access. A narrower read gives the bytes of its place; a narrower write has zeros in the others. Writes to the tile accelerator that are not bursts are lost and reads give 0. A wide write to the flash ROM is one write for each byte, in address order.
