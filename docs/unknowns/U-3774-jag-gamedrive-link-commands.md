---
system: jag
component: "GameDrive microcontroller link"
question: "Which commands besides 12 and $80 does the GameDrive microcontroller accept, and how long do an exchange and the handshake take?"
impact: medium
impact_note: "running an unmodified GDBIOS block, and realistic load times"
filed_from: "[GameDrive](../../crates/top-cart/src/gamedrive.rs) (issue #797)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3774 — GameDrive link commands and response times

- **Question** — Which commands besides 12 and $80 does the GameDrive microcontroller accept, and how long do an exchange and the handshake take?
- **Why it matters** — File access in the real block goes through commands that are not published. Load times decide how streaming programs behave.
- **What the references say** — The bindings contain commands 12 and `$80` (`official`). Virtual Jaguar answers at once and uses measured card times in its file functions: about 1.03 ms per read call plus 3.27 microseconds per byte, 3.7 ms for a seek and 7.3 ms to open (`single-source`).
- **How it could be settled** — Documentation from the maker, or a logic capture of the link on a board.
- **Current implementation choice** — In `gamedrive`: an unknown command returns zeros, an exchange takes 2 microseconds and the handshake 10.
