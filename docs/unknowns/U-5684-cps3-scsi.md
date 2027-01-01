---
system: arcade
component: "CPS-3 SCSI installation"
question: "Which controller signals, target responses, sector layouts and transfer times does the original installer require?"
impact: high
impact_note: "Wrong phase transitions or an early interrupt can stall an otherwise valid installation."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5684 — CPS-3 SCSI installation

## Question

Which controller signals, target responses, sector layouts and transfer times does the original installer require?

## Why it matters

Wrong phase transitions or an early interrupt can stall an otherwise valid installation.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 190–207, 296, 311–312, 2163, 2481–2483] (single-source) names a 4× drive and models two SCSI IDs. [W 497–663] and [L 35–90] support the register interface. Neither establishes the board clock, DREQ or target profile.

## How it could be settled

Record phase edges, controller status, IRQ, DREQ, command names, counts and timing for cold install, cancel, restart and missing disc. Compare track metadata and header digests by revision without retaining payloads.

## Current implementation choice

The controller is [`top-wd33c93`](../../crates/top-wd33c93/src/lib.rs). The board connects it with a 4× drive in [`disc.rs`](../../crates/top-arcade-cps3/src/disc.rs), at 10 MHz, polled, without an interrupt or DMA pin. The reset button does not reach it. The drive has the general times of [`top-scsi-cdrom`](../../crates/top-scsi-cdrom/src/profile.rs) and an identity text without a version. Do not declare a drive or unsupported track layout compatible on header identity alone.

These choices of the controller wait for a measurement. Its data sheet, reference 4 in the module header, does not answer them:

- Bytes that the program has not taken from the FIFO hold back the next phase and the interrupt. The boot ROM stops reading when it sees the interrupt, so the chip or the board must do something like this.
- Arbitration takes 42 clocks, the answer to a target 10 and a byte 4.
- A command from 05 on is ignored while another runs. The data sheet promises nothing there.
- The "command ignored" bit stays until the next command. The data sheet says when it is set, and that a reset clears it.
- An abort of a transfer ends when the FIFO is empty. It does not wait for a request of the target.
- An abort without a command does nothing.
