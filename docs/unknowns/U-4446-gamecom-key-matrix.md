---
system: gamecom
component: "Keys"
question: "Which port and bit does each Game.com key drive, and which of Power, Reset, Sound, Volume and Contrast reach the microcomputer?"
impact: high
impact_note: "all input"
filed_from: "[Game.com board](../../crates/top-gamecom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4446 — Key matrix

- **Question** — Which port and bit does each Game.com key drive, and which of Power, Reset, Sound, Volume and Contrast reach the microcomputer?
- **Why it matters** — No key works until the mapping is known.
- **What the references say** — Community sources list the keys. None gives a port or a bit, and none says whether the reset button, the power switch or the wheels are visible to the program.
- **How it could be settled** — A research read of the reference emulator, then a board inspection.
- **Current implementation choice** — `input::Key` names eleven keys and `Inputs::keys` holds them as host-side bits. No port is driven yet.
