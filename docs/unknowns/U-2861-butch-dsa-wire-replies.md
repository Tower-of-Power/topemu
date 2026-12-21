<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2861 — DSA wire replies and timing

- **Question** — What are the boot-time mode and status replies, the long TOC control/address and terminator payloads, and DSA/seek timing on a retail mechanism?
- **Why it matters** — The BIOS polls TX and RX, then uses per-session lead-out and track starts to read the disc.
- **What the references say** — Philips documents the family protocol. Virtual Jaguar, MAME and MiSTer differ on portions of the reply sequence and modeled timing. See notes 2–4. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Capture DATA, STROBE and ACK with guest bus cycles on stock units. Compare short/long seeks, both speeds, pause/resume, status, short/long TOCs and a multi-session disc.
- **Current implementation choice** — Keep Virtual Jaguar's BIOS-facing reply order where sources disagree. Derive transfer cadence from the selected speed and keep mechanical timing independently replaceable.
