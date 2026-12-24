---
system: psx
component: "bus decode"
question: "What do reads of unused addresses return, and which of them raise a bus error?"
impact: medium
impact_note: "firmware and titles that probe hardware"
filed_from: "[Memory map specification](../../crates/top-psx/src/map.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4582 — Read values of unused addresses

- **Question** — What do reads of unused addresses return, and which of them raise a bus error? This covers unused offsets inside the I/O page, the scratchpad address seen through KSEG1, KSEG2 addresses other than the cache control register, and the unused upper bits of narrow registers.
- **Why it matters** — The firmware probes expansion hardware at start-up, and some titles read undefined addresses by accident and depend on the value.
- **What the references say** — `psx-spx` ("Memory Map", "I/O Map") says the scratchpad is not mapped in KSEG1 and marks several ranges as garbage or unknown. The memory map page also says that unused regions, "including gaps in I/O region", raise a bus error, which does not fit the garbage ranges. `doc (psx-spx)`.
- **How it could be settled** — A test program that reads each range with a bus-error handler installed and prints the value or the fault.
- **Current implementation choice** — `translate` reports a fault for the scratchpad through KSEG1 and for unknown KSEG2 addresses. `decode` reports `IoUnused` for holes in the I/O page and leaves the value to the board.
