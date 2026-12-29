---
system: arcade
component: "NSS watchdog and joypad gate"
question: "What clears and sets the NSS SNES joypad watchdog ($00.R bit 7), and how does $01.W bit 7 gate the SNES controller bitstream?"
impact: high
impact_note: "If the watchdog fires falsely, the BIOS ejects the cartridge and refunds credits; bit-17 gating differentiates demo from play."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6192 — NSS watchdog and joypad gate

## Question

Which SNES bus event clears the joypad watchdog latch (`IC23` `74HC109`,
Z80 `port $00.R` bit 7), which Z80 accesses set/acknowledge it (`$07.W`,
`$07.R`, `$00.R`), how does `$01.W` bit 7 disconnect the joypad bitstream, and
is `$4016.W` bit 2 (game-over flag) latched or level-driven?

## Why it matters

If the watchdog stays asserted, the NSS BIOS flags the slot as faulty and
returns credits. Conversely, homebrew/test ROMs (e.g. *Magic Floor*) probe
bit 17 of the serial joypad stream to detect whether credits are active.

## What the references say

- `consensus` on existence of watchdog bit (`port $00.R` bit 7), `$07.W` ack
  and `$4016.W` bit 2 game-over flag (MAME `nss.cpp:524,623–626`,
  `snes_m.cpp:490–491,952–953`; `fullsnes.htm:23030–23034,23094–23125`).
- `single-source` (`fullsnes.htm:23099–23104,23117–23125`): notes hardware tests
  imply `$07.R` (and possibly `$00.R`) also acknowledge the flag, and reports
  that joypad disable disconnects the entire serial stream (17th bit behaviour,
  unlike PlayChoice-10).
- `single-source` (MAME `snes_m.cpp:418–419,952–953`): gates reads in software
  via `m_input_disabled` and clears `m_joy_flag` on `$4016` strobe.

## How it could be settled

Run a diagnostic ROM pair (Z80 + 5A22) on real `NSS-01-CPU` hardware toggling
`$01.W.7`, issuing `$4016.W.0` strobes vs `$4016/$4017` reads vs auto-joypad
reads, and testing `$07.R`, `$07.W` and `$00.R` individually.

## Current implementation choice

No NSS driver yet. Gate the entire pad serial line on `$01.W.7` (disconnected
pull-up level), latch `$4016.W.2` live into `$01.R.7`, clear watchdog on
`$4016` strobe and set on `$07.W` until measured.
