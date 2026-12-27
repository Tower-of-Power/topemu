---
system: saturn
component: "SCU DMA"
question: "How does the SCU handle forbidden DMA routes and adds, misaligned tables and invalid first or later entries?"
impact: high
impact_note: "transfers to the video and sound chips at boot and every frame"
filed_from: "[SCU](../../crates/top-scu/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4830 — Legal SCU DMA setups and the result of illegal ones

- **Question** — Which invalid requests touch either device, write back addresses, stop the list, skip an entry or hang? Does a level 1 or 2 descriptor really use all 20 count bits?
- **Why it matters** — A lost end interrupt can stall boot. A wrong B-bus stride changes which video or sound words reach the device.
- **What the references say** — [R-07, DMA legality](../research/saturn/scu.md#dma-legality) gives the official route, add and update rules. Direct same-bus or undecoded endpoints produce DMA-illegal in all three models (consensus M1–M2, Y1, F1). A forbidden device access can still pass that check. ST-210 item 24 rules out relying on DMA-illegal during indirect execution (official). Mednafen declines a bad first entry silently. Ymir raises illegal there and can skip a later bad entry. MiSTer requests illegal on a route error (single-source per model, M2, M4, Y1–Y2, F1). All load 20 count bits from a descriptor (consensus M2, Y1, F2).
- **How it could be settled** — Compare a direct same-bus request with the same route first, middle and last in a high-RAM list. Give each valid entry a different destination sentinel. Record changed bytes, end and illegal vectors, DnW and timeout independently. Vary table alignment, B write stride and update one at a time. Compare a level 1 count of `1004` hex in direct and list mode with room for the longer transfer.
- **Current implementation choice** — `crates/top-scu/src/dma.rs` validates 27-bit endpoints against A (`0200_0000..=058F_FFFF`), B (`05A0_0000..=05FB_FFFF`) and C (`0600_0000..=07FF_FFFF`). Direct same-bus or non-A/B/C requests are rejected before any payload access and raise `Source::DmaIllegal` (`4Ch`). Indirect descriptors load 20-bit counts (zero expanding to 1 MiB) on all three levels, step by `read_add()`, and never raise `Source::DmaIllegal` (undecodable table pointers and bad first entries decline silently; bad middle entries skip payload; bad last entries stop without normal end). Cross-bus B→C and B/C→A routes pass the bus check, and B writes align down to a word.
