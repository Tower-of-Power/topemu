---
system: a7800
component: "INPTCTRL / TIA"
question: "Which TIA-window writes reach the TIA in 7800 mode, and does `WSYNC` stall?"
impact: medium
impact_note: audio and timing before the lock
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1823 — TIA writes and `WSYNC` in 7800 mode

- **Question** — Which writes in `$0000-$001F` reach the TIA while the latch is unlocked and after it is locked with MARIA on, does a TIA `WSYNC` stall SALLY in 7800 mode, and does the latch widen to every TIA select while MARIA is off?
- **Why it matters** — It decides whether audio and paddle dumping work before a game locks the latch, and the timing of code that strobes `$02`.
- **What the references say** — A7800 passes TIA audio writes only when the latch holds lock and MARIA, and always handles `VBLANK`. MAME, ProSystem, js7800 and the MiSTer core forward writes regardless. The MiSTer core also lets TIA `RDY` stall the CPU in 7800 mode, and selects the latch with any TIA address of the 2600 decode while MARIA is off. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — On hardware: program an audio voice before and after writing the lock bit and record the output; time a store to `$0002`; with MARIA off, write `$FD` to a mirror above `$001F` and observe whether the latch locks.
- **Current implementation choice** — A7800 gate on audio registers in 7800 mode only; `VBLANK` always; no TIA `WSYNC` stall in 7800 mode; the latch window stays `$0000-$001F` and its mirrors in every state.
