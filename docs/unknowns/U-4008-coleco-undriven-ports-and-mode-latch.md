---
system: coleco
component: "port decode"
question: "Can an interrupt acknowledge raise a port strobe, and do undriven reads and the power-on latch match the emulators on hardware?"
impact: low
impact_note: "software that reads a port before setting the mode"
filed_from: "[top-coleco](../../crates/top-coleco/src/io.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4008 — Strobes during interrupt acknowledge; undriven reads and latch at power-on

- **Question** — Can an interrupt acknowledge raise a port strobe, and do undriven reads and the power-on latch match the emulators on hardware?
- **Why it matters** — They decide what unusual software sees; the firmware sets the mode before every read.
- **What the references say** — All four emulators return `$FF` for an unconnected port (for example Gearcoleco `src/ColecoVisionIOPorts.h:115`, JollyCV `src/jcv_coleco.c:219`; MAME `coleco.cpp:182` adds that some software relies on it) and all start in keypad mode (Gearcoleco `src/Input.cpp:37`, JollyCV `src/jcv_coleco.c:532`, openMSX `src/input/ColecoJoystickIO.cc:40`, MAME by its zero initial value). `consensus`, although a shared zero start may be a habit and not a measurement. None models a strobe during interrupt acknowledge; the schematic redraw does not gate the decoder with M1. Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — A probe program on hardware.
- **Current implementation choice** — Undriven reads return `$FF`, the latch starts in keypad mode, and an interrupt acknowledge raises no strobe.
