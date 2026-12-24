---
system: coleco
component: "Z80 wait logic"
question: "For how many clocks does a sound-chip write stall the processor?"
impact: medium
impact_note: "sample playback pitch and music tempo"
filed_from: "[top-coleco](../../crates/top-coleco/src/lib.rs) (issue #2818)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-4001 — Length of the sound chip READY stall

- **Question** — For how many clocks does a sound-chip write stall the processor?
- **Why it matters** — Software that plays samples writes the sound chip in a tight loop, so the stall sets the pitch.
- **What the references say** — The wait state in every opcode fetch is settled: Gearcoleco (`src/Processor_inline.h:233`) and MAME (`coleco.cpp:567`) add one clock per M1 cycle and a community schematic redraw shows the flip-flop (`consensus`); JollyCV adds none. For the stall, Gearcoleco charges 32 clocks (`src/ColecoVisionIOPorts.h:178`), MAME holds the wait line for 32 chip clocks (`src/devices/sound/sn76496.cpp:398`) and TI's data sheet gives about 32; JollyCV charges 48 and says no definitive figure exists (`src/jcv_coleco.c:251`). Pins: Gearcoleco `b67899a6`, JollyCV `2f2d8569`, openMSX `4a718ba5`, MAME `43299ee9` (see CLEAN-ROOM.md).
- **How it could be settled** — A cycle-counting test cartridge on hardware.
- **Current implementation choice** — Not charged yet: the processor core has no wait entry. The contract is one clock per opcode fetch and 32 per sound chip write.
