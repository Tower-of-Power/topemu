---
system: pippin
component: "Pippin interrupts"
question: "Does an event of the interrupt controller stay latched in native mode when its source falls before software clears it?"
impact: medium
impact_note: "short interrupt pulses"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5026 — Latched interrupt events

- **Question** — Does an event of the interrupt controller stay latched in native mode when its source falls before software clears it?
- **Why it matters** — A source that pulses is lost if its event ends with it.
- **What the references say** — Two operating systems drive this controller on Power Macintosh machines, and both were written without the emulators. Linux `19ccdec18fd3` (`arch/powerpc/platforms/powermac/pic.c`) has separate event, enable, acknowledge and level registers. It acknowledges by writing the source's bit, and when an edge source is first used it clears an earlier event of it. It looks at the event and the level registers together, and its comment says that enabling a source whose line is already active sets no event. NetBSD `4133890626cf` (`sys/arch/macppc/macppc/pic_ohare.c`) takes edge sources from the event register alone and level sources from the level register, then clears what it read. Both fit events that are kept until software clears them and levels that follow the line. Neither states in words that an event outlives its source. DingusPPC `82aa59be` and ClassicMac `980eb68d` keep the event, and ClassicMac reports lost interrupts when it did not (pull request 52). MAME `43299ee9` drops the event when the source falls (`src/mame/apple/heathrow.cpp`, `set_irq_line`).
- **How it could be settled** — A program on a console that raises and lowers a masked source and then reads the event register.
- **Current implementation choice** — The event stays until software clears it. This departs from MAME, the reference, because of the two drivers. The rule is one function, `events_after_edge` in `crates/top-pippin/src/interrupt.rs`.
