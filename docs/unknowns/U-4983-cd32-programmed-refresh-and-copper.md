---
system: cd32
component: "Alice programmed beam"
question: "Which slots carry refresh and Copper retry when HTOTAL changes the parity or shortens the line into the fixed DMA slots?"
impact: low
impact_note: "Nonstandard displays and beam diagnostics"
filed_from: "[Alice slots](../../crates/top-aga/src/slot.rs) (#2967)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4983 — Refresh and Copper at a programmed line end

The Amiga Hardware Reference Manual, chapter 6, documents the fixed DMA
positions. The AA chipset specification gives the programmed terminal count.
Neither establishes the winner if the final refresh overlaps a disk, sound
or sprite slot. The timing matters for both DMA data and the vertical
interrupt derived from the first line strobe.

The [beam specification](../../crates/top-aga/src/beam.rs) records single-source
evidence for the refresh relative to the line boundary. The
[allocator specification](../../crates/top-aga/src/slot.rs) records agreement
on the Copper retry for the fixed 227-clock line. Extending those observations
to programmed counts is unverified.

The model gives the final refresh priority. When the last position is even,
the counter wraps from even to even and the Copper loses the access two slots
before the last one. On hardware, compare register-address and memory traces
with a Copper list running across alternating even and odd terminal counts,
then repeat at a terminal count of $0D with channel zero requesting a word.
