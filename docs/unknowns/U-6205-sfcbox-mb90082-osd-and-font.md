---
system: arcade
component: "Super Famicom Box MB90082 OSD"
question: "What dot clock, unimplemented commands, S-ENC A overlay mixing and real character ROM contents belong to MB90082-001?"
impact: medium
impact_note: "MAME's MB90082 font is an LLM-generated placeholder BAD_DUMP and only 4 of 16 commands are stubbed."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6205 — Super Famicom Box MB90082 OSD

## Question

What dot clock drives Fujitsu `MB90082-001` (`IC72` on `MAIN 0871-100A`,
oscillator `X4` + trimmer `TC3`), how do commands `98h–E8h` (screen/line/
offset/sprite control), blink, solid/transparent character background and
fill timing (~1 ms) behave, how does it superimpose via `S-ENC A`, and what
are the genuine dumped bytes of its internal character ROM?

## Why it matters

`mb90082.cpp` explicitly uses an LLM-generated `BAD_DUMP` character ROM
derived from a related `MB90098A` datasheet, stubs only commands `80h`,
`88h`, `90h` and `D0h`, and outputs to a separate 288×216 screen instead of
superimposing over SNES video.

## What the references say

- `single-source` (MAME `sfcbox.cpp:58,481,500–507`, `mb90082.cpp:7–9,39–43,
  141–258`): clocks `MB90082` at `12 MHz / 2` (`TODO: correct clock`), marks
  `mb90082_char.bin` `BAD_DUMP` (`"LLM generated from MB90098A datasheet"`),
  implements `80h/88h/90h/D0h` only, and leaves `BG`/`FG` brightness and
  overlay unverified.
- `single-source` (`fullsnes.htm:24355,24466–24530,24970–24973`): notes `X4`
  `14.31818 MHz` (`D143A4`) + `TC3`, documents all 16 commands (noting
  `MB90082`-specific `AT` solid bg and blink bits, `1 ms` VRAM fill delay,
  and HSync write blackout ~3 µs), and estimates 12 OSD pixels ≈ 8 SNES
  pixels.

## How it could be settled

Dump the internal character ROM from a physical `MB90082-001`, obtain the
Fujitsu `MB90082` datasheet, and capture `CSI/O` command streams alongside
`S-ENC A` RGB/sync outputs on `MAIN 0871-100A`.

## Current implementation choice

No SFC Box driver yet. Keep `MB90082` isolated as a device with separate
overlay output, refusing to commit or bundle any synthesized font ROM.
