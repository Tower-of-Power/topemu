---
system: jaguar
component: "Lid, media change and reset"
question: "Which lid, disc-presence and cartridge-removal transitions drive mechanism/console reset, clear the TOC, and report DSA status or errors? Trace the lid switch, reset pins, FIFO, DSA traffic and TOC validity during empty boot, close-empty, insert, open during playback, and a stock BIOS 4.x disc swap."
impact: high
impact_note: "empty boot, eject and in-game disc swaps"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-2863 — Lid, media change and reset

- **Question** — Which lid, disc-presence and cartridge-removal transitions drive mechanism/console reset, clear the TOC, and report DSA status or errors?
- **Why it matters** — CD_switch must see a real media change without resetting the running game.
- **What the references say** — Atari documents the lid switch, mechanism reset and CD_switch. Virtual Jaguar uses a frontend reload, while MiSTer models presence and settling. See notes 2 and 8. [Butch specification](../../crates/top-butch/src/lib.rs).
- **How it could be settled** — Trace the lid switch, reset pins, FIFO, DSA traffic and TOC validity during empty boot, close-empty, insert, open during playback, and a stock BIOS 4.x disc swap.
- **Current implementation choice** — Keep lid, presence and controller state distinct. Flush the old transfer/TOC on removal and let guest firmware drive the rest of the sequence. The console reset restores the expansion ROM select. Asserting then releasing drive reset clears transport and restarts readiness. Lid opening with lid reset enabled schedules a console reset. All media changes cancel transport before another drive event; the selected replacement becomes ready after one 1× sector period.
