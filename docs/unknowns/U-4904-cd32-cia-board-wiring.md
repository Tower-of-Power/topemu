---
system: cd32
component: "CIA ports on the console board"
question: "Which level of CIA-A port A bit 0 mutes CD audio on the CD32, and what do the unused port bits read?"
impact: medium
impact_note: "CD music silent or never muted"
filed_from: "[8520 specification](../../crates/top-cia8520/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4904 — CIA wiring on the CD32 board

- **Question** — The wiring is known from emulators except for two points. CIA-A port A bit 0 mutes CD audio on this board, but the sources give opposite levels. What port A bits 2 to 5 and the ports of CIA-B read, with no floppy drive and no parallel port, is not stated for this console.
- **Why it matters** — The pad protocol drives a fire line as a clock, the boot depends on the overlay bit, and software reads the unused inputs.
- **What the references say** — WinUAE and MAME, at the revisions of the [reference note](../research/cd32/references.md), agree that bit 0 controls CD audio and not the ROM overlay, that bit 1 low lights the power light, and that bits 6 and 7 carry the fire lines and the pad clocks. WinUAE mutes while bit 0 is low, and an undriven bit counts as high; MAME mutes while it is high. The CD driver of AROS sets the bit to unmute, as WinUAE expects. In WinUAE the overlay ends at the first write to any CIA-A register, an address selects one adapter by A13 alone, and the event counter of CIA-A counts pulses that Akiko makes every 313 or 262 lines. MAME says in a comment that Akiko contains both adapters.
- **How it could be settled** — A test disc that plays CD audio and toggles the bit settles the level. The service manual schematics would settle the unused inputs.
- **Current implementation choice** — The header of `crates/top-cd32` states the wiring with WinUAE's level. `decode` in `map.rs` selects one adapter per address. `connect` in `port.rs` gives the levels of bits 6 and 7; the other bits belong to the machine.
