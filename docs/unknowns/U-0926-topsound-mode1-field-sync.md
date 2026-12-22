---
system: mcd
component: "TopSound Mode 1 field sync"
question: "Main VBlank to Sub PCM strobe skew on boards"
impact: medium
impact_note: "physical PCM timing"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-0926 — TopSound Mode 1 field synchronization on hardware

- Systems — `md`, `mcd`
- Impact — medium — repeatability of stereo PCM timing on physical boards
- Contract — [TopSound driver](../specs/music/topsound-driver.md#mega-cd-mode-1-cartridge)

## Question

How much does a cartridge's Main-to-Sub field signal move the first RF5C164
write relative to the MD sound strobes on nominal NTSC and PAL boards?

## Current implementation

The Main 68000 toggles a communication flag once per VBlank. The Sub CPU
polls the flag and times its register writes from the observed change.
The Sub 68000 and RF5C164 are clocked by the Mega CD oscillator. The MD
VBlank and sound ports follow the Mega Drive oscillator.

## How to settle it

Run an authored multi-channel song with a repeating marker pattern on
named Model 1 and Model 2 boards. Capture Main VBlank IRQ, the flag write,
Sub PCM CS and the FM data strobe. Compare the distribution of first
PCM effect times and the spacing of subsequent writes with the TopEmu
fixture. Record the board revisions, region and BIOS hash.
