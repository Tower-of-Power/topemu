---
system: marty
component: "CD"
question: "What are the seek time by distance, the spin-up time and the read latency of the console's drive?"
impact: medium
impact_note: "loading times, and titles that race the drive"
filed_from: "[research note](../research/marty/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4708 — CD seek, spin-up and stop times

**Question** — What are the seek time by distance, the spin-up time and the read latency of the console's drive?

**Why it matters** — Loading times, and titles that race the drive.

**What the references say** — Geartowns (`ref: Geartowns@c2fcd462ea2c471ac5675fb8b00b38a5607a2acc`) fits a model to measurements of one Marty 2, whose drive its author reports as misreading. the public hardware tests (`ref: fmtowns-tests@248c37a0385aa92ca4736249ea8e3d1bfe500ee0`) publishes ranges for the end of a stop, pause and read, not a seek curve.

**How it could be settled** — The CD timing test of the public discs on more consoles.

**Current implementation choice** — The reference emulator's model of the seek, the spin-up and the rotation, with its constants in one table, `crates/top-marty/src/cd/drive.rs` (quirk 71). The fixed times are in `crates/top-marty/src/cd.rs`: a stop takes 850 ms, or 150 ms if the disc already stands, a pause 77 ms, and the entries of the table of contents after a stop come 40 ms apart. The rotation is followed from the last seek or read. A stop, a spin-up or a pause of the sound does not change it.
