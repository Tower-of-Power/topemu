---
system: saturn
component: "VDP2 VRAM access"
question: "Which illegal VDP2 schedules shift, suppress or repeat data, and how long can a CPU request wait without a legal grant?"
impact: high
impact_note: "planes shown shifted or blank; homebrew and several commercial titles"
filed_from: "[VDP2](../../crates/top-vdp2/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4820 — VDP2 display result of illegal VRAM cycle patterns

- **Question** — What does silicon supply after a missed read, a short or
  duplicate schedule, a forbidden command or a rotation bank conflict?
  Which phases displace cells or bitmap data? How are writes buffered,
  and what happens without a valid CPU grant?
- **Why it matters** — A zero name can select a visible tile. A one-cell
  delay and a missing plane need different fixes.
- **What the references say** — [R-06, cycle patterns](../research/saturn/vdp2.md#u-4820--vram-cycle-patterns)
  gives the legal schedules and source locations. Sega specifies no fetch
  on a bank mismatch and a wait for a CPU read (official pp. 32, 35–37).
  Both references check the addressed bank. Mednafen accepts one matching
  slot and shifts selected configurations. Ymir can deny all data on a
  short count, shift cells by phase or offset high-resolution bitmap reads
  by eight bytes. The general displacement rule remains unknown.
- **How it could be settled** — Use numbered 1×1 and 2×2 tiles with a
  distinctive tile zero. Sweep the name and data slots separately, starting
  with the T4/T5 pair in R-06. Repeat with split banks, rotation ownership
  and transparency disabled. Time reads and verify successive writes by
  readback across blanking with paired and mismatched CPU slots.
- **Current implementation choice** — [Bank selection](../../crates/top-vdp2/src/access.rs)
  and [plane reads](../../crates/top-vdp2/src/plane.rs) follow Mednafen's
  general rule. Missing reads supply zero. Diagnostics do not shift or
  disable the plane. CPU delay is an occupancy estimate.
