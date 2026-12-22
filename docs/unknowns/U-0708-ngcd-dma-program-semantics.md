---
system: ngcd
component: "Neo Geo CD DMA program decoding and operands"
question: "What is the full 9-bit instruction set, including zero count, changed extension words, second fill value, operand writeback and out-of-range addresses?"
impact: high
impact_note: "DMA semantics stall boot"
filed_from: "Neo Geo CD system spec (the NGCD board spec (`crates/top-core/src/ngcd/board.rs`), crates/top-core/src/ngcd/board.rs) on 2026-12-11"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0708 — Neo Geo CD DMA program decoding and operands

- **Question** — What is the full 9-bit instruction set, including zero count, changed extension words, second fill value, operand writeback and out-of-range addresses?
- **Why it matters** — Firmware self-tests and homebrew may use legal programs outside the known first-word dispatch.
- **What the references say** — Sanyo ENN3411B describes programmable transfer, logic and branch operations (official). The [LC8953 wiki](https://wiki.neogeodev.org/index.php/LC8953) identifies some BIOS operations. Geolith dispatches on the first word and ignores extension words. NeoCD captures all nine words, and MAME/FBNeo have partial first-word tables and different source/target paths. No inspected source implements the general ISA. Emulator behavior is single-source or consensus per §5. The pinned source locations are in the system specification (`crates/top-core/src/ngcd/board.rs`).
- **How it could be settled** — Exercise known programs with deliberately changed extension words, range/overlap/zero-count inputs and nonidentical fill halves, then capture address and data cycles. Seek detailed Sanyo documentation or a verified hardware decode.
- **Current implementation choice** — Geolith's unconditional blank-vector RAM-copy suppression is excluded; Geolith names Double Dragon as crashing without it, so expect that regression until the real DMA/vector behaviour is settled. Implement the known mode observations in §5. Unsupported nonzero-count starts warn and return idle with no writes or completion IRQ. Preserve the Geolith zero-count busy behavior.

DMA1 resolves DMA apertures using the low 24 address bits with A0 clear.
The address-fill programs use the raw 32-bit A1 as data and advance it by
four or eight with 32-bit wrap. A control write of $00 clears the operands
and busy state while keeping the nine program words. Target validation
precedes the decoder armed check, so an unarmed start with an invalid
target reports a rejection.

The atomic implementation bounds host work for large counts. A transfer
whose source cannot see destination writes needs only the final lap over
the destination. A transfer from program RAM back into that RAM composes
the repeated forward source-to-destination mappings, including byte swaps,
before executing the remainder. The original accepted iteration count
still determines the bus release deadline and decoder completion.

For large overlapping program copies, the two u32 maps and one byte
image require at most 10 MiB of temporary storage on the 2 MiB program
RAM. The temporary size does not grow with the iteration count.
