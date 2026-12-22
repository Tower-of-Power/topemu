---
system: a7800
component: "HALT / DMA"
question: "Corner cases of the `HALT` gate, DMA reads of I/O and the MARIA-enable clock stall"
impact: low
impact_note: "start-up corners"
filed_from: "[Atari 7800 board specification](../../crates/top-core/src/a7800/board.rs) (S-A78-BUS #577) on 2026-12-21"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1825 — `HALT` gate, DMA view of I/O and clock stall

- **Question** — Which writes count toward the two that release `HALT`, what happens if the lock is set by the first one, what does MARIA DMA read from TIA, RIOT and MARIA addresses, and is the CPU clock held when MARIA is first enabled?
- **Why it matters** — These are corner cases of start-up and of display lists that point into I/O.
- **What the references say** — The Software Guide, Dan Boris and the MiSTer core agree that two latch writes must happen before `HALT` works; the core counts accepted writes and saturates. No emulator read models the gate. For DMA, A7800 reads through the CPU map and returns 0 below `$0020`; the MiSTer core deselects TIA, RIOT and MARIA, leaving open bus. The core also holds the CPU clock for five master periods when MARIA is enabled. Pinned citations are in the [board spec](../../crates/top-core/src/a7800/board.rs).
- **How it could be settled** — Hardware tests: enable DMA after one write (with and without the lock bit), and display graphics fetched from I/O addresses.
- **Current implementation choice** — `HALT` reaches SALLY only after two accepted latch writes since power-on. DMA reads use the CPU map, with 0 below `$0020`. No clock stall at MARIA enable.
