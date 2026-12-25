---
system: cd32
component: "Akiko registers and CD protocol"
question: "Which details of the Akiko registers and buffers, taken from emulators, differ on hardware?"
impact: medium
impact_note: "the CD path; the main contract is common to three emulators"
filed_from: "[Akiko specification](../../crates/top-akiko/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4910 — Akiko register map and CD protocol

- **Question** — The register map, the clearing rules and the buffer layout are now taken from three emulators. Open are the points where they differ or are silent: whether `$B80000` reads `$C0CA`; the value of the subcode position after reset (`$C2` or 0); whether the sector base keeps bits 15 to 12, since a comment in WinUAE asks for 64 KiB alignment and its code keeps them; what `$10` and `$14` return; the effect of control bits 28, 25 and 24; whether bit 23 selects the rate of the vertical count (WinUAE) or resets the CD side (the driver of AROS pulses it at start); the 146 bytes at `+$C00` of a sector slot; when request 25 rises; and what happens to a sector that finds no free slot.
- **Why it matters** — This is the only path from the disc to the machine.
- **What the references say** — WinUAE, MAME and Minimig-AGA, at the revisions of the [reference note](../research/cd32/references.md). None names its sources, so agreement is not independent evidence. The CD driver of AROS uses the same registers, request bits, clearing rules and buffer layout, and gives `+$C00` to `+$FFF` of a slot as the error status of the sector. The header of `crates/top-akiko` marks who says what.
- **How it could be settled** — A project test disc on a console. Comparison with the traffic of the original firmware shows what software relies on.
- **Current implementation choice** — The header of `crates/top-akiko` holds the specification, with WinUAE binding. The names are in `src/cd.rs`. The interface itself is tickets K-4 to K-8.
