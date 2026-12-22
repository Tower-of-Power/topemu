---
system: md
component: "VDP fill and CPU port arbitration"
question: "Does clearing DMA enable stop an active VRAM fill, and how long does the CPU data-port write wait?"
impact: low
impact_note: "timing only; the XBAND hang is our VDP gap (reference 685, U-0101)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0602 — Does clearing DMA enable stop an active VRAM fill, and when does the CPU get /DTACK?

- **Question** — While a VRAM fill still has a nonzero length, software clears register `$01`'s DMA-enable bit, sets the increment to two, selects CRAM and writes the data port. Does clearing DMA enable stop the fill on hardware, and how long does the CPU's data-port write wait?
- **Why it matters** — This sequence is the XBAND USA image's first cold-boot step on an early NTSC MD. [Measured sequence](../../crates/top-cart/src/xband.rs) (behaviour note 8).
- **BlastEm contract** — Clearing M1 preserves CD5 and the running fill. The new command supplies a live address and the register write supplies a live increment. The fill beats keep the last FIFO push's target until the CPU pushes under the new command. With CD5 still set, the CPU data-port write pauses the fill and waits only for FIFO room. Once the CRAM entry drains, the remaining fill beats target CRAM. Confidence is `single-source (BlastEm)`. VDP fill contract and pinned citations (`crates/top-vdp/src/ports.rs`).
- **Hardware evidence** — The official programming sequence requires waiting for completion before clearing DMA enable. The hardware result of clearing it mid-fill and the exact /DTACK timing remain `unknown`. [Genesis manual, VRAM fill](https://nemesis.hacking-cult.org/MegaDrive/Documentation/GenesisSoftwareManual.pdf#page=35).
- **How to settle it** — Write an independent test ROM that starts a long fill, applies those control writes and records status and an execution marker after the data-port write. Compare a control that waits for completion and a run that changes destination while keeping DMA enabled. Probe /DTACK and the control/data strobes. Record VDP revision.
- **Current implementation choice** — Adopt the BlastEm contract under the 2026-12-09 [CLEAN-ROOM rule](../process/CLEAN-ROOM.md). Tower implements it since reference 688 (prior discussion); the indefinite wait is gone. [U-0101](U-0101-md-vdp-cram-vsram-fill-source.md) tracks hardware confirmation of the fill word source.
