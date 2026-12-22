---
system: sms / gg / sg1000
component: "TopSound VBlank playback on physical 8-bit Sega boards"
question: "Do the engine's VBlank, bank-latch and sound strobe timings hold on named physical boards, including cartridges launched through export firmware?"
impact: medium
impact_note: physical qualification of the native cartridge
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0925 — TopSound VBlank playback on physical 8-bit Sega boards

- Systems — `sms`, `gg`, `sg1000`
- Impact — medium — physical qualification of the native cartridge
- Contract — [TopSound driver](../specs/music/topsound-driver.md#sms-game-gear-and-sg-1000)

## Question

Do the engine's VBlank, bank-latch and sound strobe timings hold on named
physical boards, including cartridges launched through export firmware?

## Current implementation

TopEmu's headless core verifies SMS NTSC/PAL, GG and SG-1000 from direct
boot. The cartridge uses documented Sega header checks, YM2413 bus waits
and page register addresses. The player vectors Pause through RETN and
does not qualify VBlank timing when Pause interrupts playback.

## How to settle it

Run the authored one-shot and banked loop fixtures on a named board and
mapper, capture the VDP IRQ and sound port strobes, and compare the
first-effect time and slot spacing to the emulator measurements. Record
BIOS revision by digest and test its header acceptance separately.
