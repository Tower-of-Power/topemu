---
system: jaguar
component: "Subcode and Butch interrupts"
question: "How are full subcode channels packed, which bits arm/ack frame-time and time-match, and when do CIRC errors and cleared interrupt sources reassert? Capture both SUBDATA registers, SBCNTRL, SB_TIME and Jerry external IRQ around known audio and CD+G subcode, time matches and a recoverable read error."
impact: medium
impact_note: "CD+G, audio display and interrupt timing"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2862 — Subcode and Butch interrupts

- **Question** — How are full subcode channels packed, which bits arm/ack frame-time and time-match, and when do CIRC errors and cleared interrupt sources reassert?
- **Why it matters** — VLM needs Q position and track type. CD+G and guest interrupt handlers can depend on the remaining latches.
- **What the references say** — Virtual Jaguar supplies the Q byte latch that VLM uses. MiSTer also models other subcode channels and IRQs, with discrepant bit assignments. See notes 1, 5 and 12. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Capture both SUBDATA registers, SBCNTRL, SB_TIME and Jerry external IRQ around known audio and CD+G subcode, time matches and a recoverable read error.
- **Current implementation choice** — Serve the VLM Q format at stream cadence and use the BIOS-facing FIFO/DSA service behavior. Leave the unresolved status bits unqualified. Expose the Q byte latch with 12 equally spaced slots per sector when SBCNTRL is armed with 00F2. Compare SB_TIME with absolute BCD MSF, clear frame/match/error on SBCNTRL writes, and report a failed media read as an error while stopping delivery. Preserve the final serial bit from a previously delivered sector. Hardware error recovery and clock behavior at that boundary remain unmeasured.
