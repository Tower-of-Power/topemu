---
system: pippin
component: "Pippin video interrupt"
question: "Which bit of the video controller is the vertical blank, and how is it cleared?"
impact: medium
impact_note: "vertical-blank interrupt"
filed_from: "[Pippin board specification](../../crates/top-pippin/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5023 — Interrupt of the video controller

- **Question** — Which bit of the interrupt registers of the video controller is the vertical blank, and what clears it?
- **Why it matters** — The system software counts time and moves the pointer in the vertical-blank interrupt.
- **What the references say** — The line is settled (confidence high): the Open Firmware of two consoles, with ROM 1.2 and with ROM 1.3, gives the video controller the interrupt `0x1C` (<https://blitter.net/blog/2018/09/24/exploring-the-pippin-roms-part-5-open-firmware/>, read 2026-12-24), and ClassicMac `980eb68d` uses the same input of the I/O controller (`pippin/hw_ppc_mac_pippin.c`). The bit has one source (confidence medium): ClassicMac sets bit 21 of the levels at `0x78` for each vertical blank (`pippin/hw_display_pippin_taos.c:22,296-306`). DingusPPC `82aa59be` reads the same registers in another way: a message in its source calls bit 29 the vertical blank, and gives bit 27 minus `n` to pin `n` (`devices/video/taos.cpp:164-173`). Bit 21 is then the interrupt of pin 6, the vertical sync. Both bits can exist, with two moments of the same blank. ClassicMac's first version used bit 29 and input `0x1E`. The change, in commit `a0526b1a57`, is reported to have cured opening videos that stopped without input, but the same commit also corrected the timers of the VIA. The clear has the same single source: a one written to the bit at `0x80` clears it, a one at `0x90` sets it, and neither a read nor the end of the blank does anything. DingusPPC names the two registers in the same way and models neither. MAME `43299ee9` and DingusPPC raise no interrupt.
- **How it could be settled** — The interrupt mask that the ROM and the system software write when they install the vertical-blank handler, and what the handler writes; a program on a console.
- **Current implementation choice** — Bit 21 and the clear as ClassicMac, but at the first line of the blank and not on a timer. The level is set in every blank, whether enabled or not, so an enable after it asks at once. The blank with which a frame starts when the output is turned on sets nothing. Bit 29 can be enabled and is never raised. `map::VIDEO_INTERRUPT` names the input.
