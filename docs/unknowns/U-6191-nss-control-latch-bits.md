---
system: arcade
component: "NSS Z80 control latches"
question: "What hardware signals connect to the unresolved bits of NSS Z80 OUT ports $00/$80, $01/$81 and $03/$83?"
impact: high
impact_note: "Controls SNES pause/reset, player-2 routing, layer enable and possible watchdog reload."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6191 — NSS Z80 control latches

## Question

What physical signals connect to `port $00/$80.W` bits 3 and 1 (`IC40`
`74HC161`), `port $01/$81.W` bits 4 and 1 (`IC39` `74HC377`), and
`port $03/$83.W` bits 7 and 6 (`IC47` `74HC377`)?

## Why it matters

Those bits are suspected of driving a separate SNES reset or pause line,
routing player-2 controls between `CN4` and standard joypad 2, gating the
SNES and OSD video layers into `IR3P32A`, and possibly reloading a
PlayChoice-10-style hardware watchdog.

## What the references say

- `single-source` (MAME `nss.cpp:544–615`): implements only `$00.W` bits 2
  (WRAM write-protect) and 0 (NMI enable), `$01.W` bits 7, 5, 3–2, 1 (`HALT`)
  and 0 (`RESET`), and leaves `$03.W` empty (ignoring LEDs and bits 7–6).
- `single-source` (`fullsnes.htm:23055–23086`): documents `$00.W` bit 3 as a
  possible SNES reset and bit 1 as NMI/watchdog-related; `$01.W` bit 4 as
  `INST ROM` flag routing P2 to `CN4` vs joypad 2; `$03.W` bits 7–6 as
  possible SNES/OSD video layer enables alongside bits 3–0 LEDs.

## How it could be settled

Continuity-trace `IC40`, `IC39` and `IC47` outputs on `NSS-01-CPU` and capture
power-on/menu/demo transitions with a logic analyzer, toggling each bit
individually with test Z80 code.

## Current implementation choice

No NSS driver yet. Model only the settled bits (`$00.W` 2/0, `$01.W` 7/5/3–2/1/0,
`$03.W` LEDs latched) and record unresolved bits without inventing effects.
