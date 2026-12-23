---
system: md
component: "Activator command write"
question: "Do retail Activators accept a command from the console, and what does it change?"
impact: low
impact_note: "one demonstration ROM"
filed_from: "[Activator specification](../../crates/top-io/src/activator.rs) (issue #158)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3657 — Activator command write

- **Question** — Does the ring accept a 4-bit command on D2, D3, TL and TR, and what does each
  value do?
- **Why it matters** — Only an official demonstration ROM is known to send it.
- **What the references say** — Notes from a disassembly of that ROM describe the write: after the
  ID the console drives D2 to TR, raises D0, waits for D1, then presents the command with D0 low and
  waits again. Values 0 to 7 seem to move the boundary between low and high beams in 2-inch steps
  (`single-source`, never confirmed on a unit).
- **How it could be settled** — Send the command to a real unit and measure the beam boundary.
- **Current implementation choice** — The handshake completes and the command is ignored. Host input
  names the beam directly, so a boundary would have no effect.
