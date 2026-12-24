---
system: dc
component: "GD-ROM drive"
question: "Which packets report a unit attention after a reset or a closed lid, and which sense codes go with refused play, scan and seek requests?"
impact: medium
impact_note: "programs watch for a disc change through this error"
filed_from: "[GD-ROM drive](../../crates/top-gdrom/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5263 — GD-ROM drive: unit attention and refused requests

- **Question** — After a reset or a closed lid the drive has a unit attention to report (codes `28` and `29`). Which packets fail with it, and what ends it? Which additional code comes with an "abnormal request": going on without a range, scanning without playing, an unknown parameter type, a session that does not exist? Are packets with non-zero reserved bytes refused?
- **Why it matters** — A program learns of a changed disc from this error. If a packet fails that succeeds on a console, or the other way round, a disc change is missed or a start fails.
- **What the references say** — Sega's packet specification (version 1.30) lists the codes and their causes. It says that the drive passes through the unit attention state, and does not say which packets report it. It calls the requests abnormal and names no code for them.
- **How it could be settled** — Sending each packet after a lid change on a console, and each bad request, and reading the error block.
- **Current implementation choice** — The first packet that needs a disc fails once with the attention, also when no disc is inside; while the drive spins up it fails as busy and the attention stays. The status, mode, error and open tray packets never report it. Requests that the state of the drive forbids give code `24`, bad parameters `26`, bad addresses `21`, the high-density table of an ordinary CD `2C`. Reserved bytes are ignored.
