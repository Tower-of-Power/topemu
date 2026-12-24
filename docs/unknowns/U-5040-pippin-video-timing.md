---
system: pippin
component: "Pippin video"
question: "What are the dot clocks, line and frame totals and active windows of the VGA, NTSC and PAL outputs?"
impact: high
impact_note: "frame rate, blanking interrupt time, time base of the whole machine"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5040 — Video timing

- **Question** — What are the dot clocks, line and frame totals and active windows of the VGA, NTSC and PAL outputs?
- **Why it matters** — Frame rate, blanking interrupt time, time base of the whole machine.
- **What the references say** — Secondary sources give 640x480 and the three outputs. The broadcast standards fix lines per frame and field rates only. The two emulators disagree on the setting of the clock generator that passes a crystal straight through: 31.3344 MHz in MAME `43299ee9` (`src/mame/apple/athensprime.cpp`), 20 MHz in DingusPPC `82aa59be` (`devices/common/clockgen/athens.cpp`). ClassicMac `980eb68d` (derived from DingusPPC, see section 5 of the [research note](../research/pippin/README.md)) has 20 MHz too, which is not a second vote. It names a PAL picture of 640x512, where the other sources say 640x480 for all outputs, and gives no source; it replaces a refresh rate outside 25 to 75 Hz by 50 or 60 Hz, so it is no evidence for the timing. Apple's technical notes, as reproduced on a wiki, give 640x480 for VGA only. The emulators also read the timing registers in different ways: MAME takes the whole line from `0x40` and the lines of a frame from `0x64`, and DingusPPC adds the active part and the blank parts around it. For the clock generator, MAME keeps six bits of each factor and ignores bit 7 of register 3; DingusPPC keeps the whole byte and turns the clock off with that bit. The value at power on is a guess in both.
- **How it could be settled** — Research ticket R-CLK; measurements published by owners.
- **Current implementation choice** — `TvStandard` carries the standard line counts and field rates. The size of the frame comes from the registers and the pixel clock from the generator, both read as in MAME (`crates/top-pippin/src/video.rs` and `clock.rs`); no numbers for an output are built in. The pass-through setting is 31.3344 MHz, as in MAME, the reference ([ADR-0058](../adr/0058-pippin-family.md)).
