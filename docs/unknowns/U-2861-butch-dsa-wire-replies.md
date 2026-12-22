---
system: jaguar
component: "DSA wire replies and timing"
question: "What are the boot-time mode and status replies, the long TOC control/address and terminator payloads, and DSA/seek timing on a retail mechanism? Capture DATA, STROBE and ACK with guest bus cycles on stock units. Compare short/long seeks, both speeds, pause/resume, status, short/long TOCs and a multi-session disc."
impact: high
impact_note: "CD transport, multisession and streaming"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2861 — DSA wire replies and timing

- **Question** — What are the boot-time mode and status replies, the long TOC control/address and terminator payloads, and DSA/seek timing on a retail mechanism?
- **Why it matters** — The BIOS polls TX and RX, then uses per-session lead-out and track starts to read the disc.
- **What the references say** — Philips documents the family protocol. Virtual Jaguar, MAME and MiSTer differ on portions of the reply sequence and modeled timing. See notes 2–4. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Capture DATA, STROBE and ACK with guest bus cycles on stock units. Compare short/long seeks, both speeds, pause/resume, status, short/long TOCs and a multi-session disc.
- **Current implementation choice** — Keep Virtual Jaguar's BIOS-facing reply order where sources disagree. Derive transfer cadence from the selected speed and keep mechanical timing independently replaceable. Use a 1 ms emulated command/reply turnaround and a 1× sector period for initial media readiness and seek. Writes that strobe DS_DATA before TX-empty are ignored. The baseline uses binary MSF, the track number in long TOC tag 61, and the 03nn query reply with the count of ready sessions. Unknown and out-of-range commands return error 01.
