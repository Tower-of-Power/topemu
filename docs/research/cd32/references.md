<!-- SPDX-License-Identifier: MPL-2.0 -->
# Amiga CD32: which reference decides what

Plan ticket R-1 ([#2979](https://github.com/Tower-of-Power/topemu/issues/2979)). It
applies the baseline rule of the [knowledge policy](../../process/CLEAN-ROOM.md)
to this console, one component at a time.

## Order of authority

1. A manufacturer's document that states the behaviour: R1, R2, R3, R4, R9, R12
   and R14 of the [research note](README.md).
2. A measurement on hardware with a named method, such as the reference pictures
   of vAmigaTS.
3. The binding reference of the table below.
4. The second opinion. It never overrides the binding reference by itself. A
   disagreement is recorded as described at the end.

## Pinned versions

Read on 2026-12-24. A later revision may be read, but the citation names the
commit that was read.

| Name | Commit | Licence |
| --- | --- | --- |
| [WinUAE](https://github.com/tonioni/WinUAE) | [`07491870b61a20a4b6febf977dacbc2bec25437e`](https://github.com/tonioni/WinUAE/commit/07491870b61a20a4b6febf977dacbc2bec25437e) | GPL-2.0 |
| [vAmiga](https://github.com/dirkwhoffmann/vAmiga) | [`6691bdd8687f3762bad7cab25feca662964dfb01`](https://github.com/dirkwhoffmann/vAmiga/commit/6691bdd8687f3762bad7cab25feca662964dfb01) | MPL-2.0 (core), MIT (Moira processor), GPL-3.0 (application) |
| [vAmigaTS](https://github.com/dirkwhoffmann/vAmigaTS) | [`119af0adc097a93ce5b6d3bfd30f72efd44f0fa8`](https://github.com/dirkwhoffmann/vAmigaTS/commit/119af0adc097a93ce5b6d3bfd30f72efd44f0fa8) | GPL-3.0 |
| [MAME](https://github.com/mamedev/mame) | [`3bb9f4c7386c6b67e9a929e66a16f8b823b94c42`](https://github.com/mamedev/mame/commit/3bb9f4c7386c6b67e9a929e66a16f8b823b94c42) | BSD-3-Clause for the files used here |
| [Minimig-AGA for MiSTer](https://github.com/MiSTer-devel/Minimig-AGA_MiSTer) | [`375e34427c1076298454fb553680e5c1afa62f77`](https://github.com/MiSTer-devel/Minimig-AGA_MiSTer/commit/375e34427c1076298454fb553680e5c1afa62f77) | GPL-3.0 |
| [AROS](https://github.com/aros-development-team/AROS) | [`8ccf1f68268d68287c432f438a67c98fde200d74`](https://github.com/aros-development-team/AROS/commit/8ccf1f68268d68287c432f438a67c98fde200d74) | AROS Public License 1.1 |

A licence never limits reading. No code is copied from any of them.

FS-UAE, Amiberry and the libretro port share WinUAE's core, so they are never a
second opinion on it.

## What binds what

| Component | Binding reference | Second opinion | Not trusted for |
| --- | --- | --- | --- |
| 68EC020 instructions, flags, frames | WinUAE (`newcpu.cpp` and its generated cores), after R3 and R4 | Moira in vAmiga, which has a 68020 core; the data of WinUAE's `cputest` run on real processors, under ticket T-1 | `cputest` is generated from the same core. It is evidence only where a run on hardware is reported |
| 68EC020 timing | R3 section 8, then WinUAE's cycle-exact 68020 mode | none that is independent | The author's test tool counts cycles only for the 68000 and 68010, so the 68020 counts have no published check |
| Alice in OCS and ECS use: beam, slots, Copper, Blitter | R1, then vAmiga, backed by the vAmigaTS pictures | WinUAE (`custom.cpp`, `blitter.cpp`); Minimig-AGA (`agnus*.v`) | vAmiga has no AGA mode. vAmigaTS was recorded on machines with a 68000 |
| Lisa in OCS and ECS use | R1, then vAmiga (Denise) | WinUAE (`drawing.cpp`); Minimig-AGA (`denise*.v`) | the same. A delay measured on Denise is not assumed for Lisa |
| AGA additions: `FMODE` fetches, wide sprites, 24-bit colours, HAM8, banks | R2, then WinUAE | Minimig-AGA; MAME (`amigaaga.cpp`) | MAME marks its CD32 as not working, with imperfect graphics, so its picture is only a hint |
| Paula: sound, interrupts, pots, UART | R1, then vAmiga | WinUAE (`audio.cpp`) | the level and the filter of this board's output (U-4906) |
| 8520 interface adapters | R9, then vAmiga | WinUAE (`cia.cpp`) | wiring: both model the computers unless told otherwise |
| Board wiring of the console | WinUAE with its CD32 preset | MAME (`cd32_state` in `amiga.cpp`); Minimig-AGA | anything about a unit that the board does not have |
| Akiko: registers, converter, serial lines, buffers | R14 for the converter, then WinUAE (`akiko.cpp`) | MAME (`akiko.cpp`), Minimig-AGA (`akiko.v`) | times between a command and its answer: WinUAE uses round counts of lines |
| Drive: commands and replies | WinUAE (`akiko.cpp`) | the CD driver of AROS (`cd32.c`, `chinon.h`); MAME, Minimig-AGA | seek and spin-up times. See below |
| Save EEPROM | R12, then WinUAE | MAME | — |
| FMV module | R10, then WinUAE (`cd32_fmv.cpp`) | none at these commits | Out of the plan until the owner decides |

## Settings of the binding reference

WinUAE counts as a reference only when it runs as follows:

- the CD32 preset at its most compatible level, which selects the cycle-exact
  processor, memory and Blitter modes
- processor speed at the real rate, no compiled code, no immediate Blitter
- disc speed at 100 percent and no warp mode
- all collisions on

With a faster processor setting or compiled code it patches a delay loop in the
extended ROM, so it no longer runs the original program.

## Known weak points

1. **Drive times.** WinUAE counts disc time in video lines. Its seek time is a
   short formula of the distance with an upper limit, not a measurement. It has
   the right order of events, and its times are a `choice`. Ticket R-3 takes the
   times from a drive document or a measurement if one is found, and files them
   under U-4912 otherwise.
2. **AGA has one deep reference.** Minimig-AGA is a separate implementation of
   the slot logic, but we found no published set of AGA pictures from
   hardware like vAmigaTS for the older chips. If the two agree, the claim is `consensus`
   and stays open to a hardware test.
3. **Akiko may have one source.** The implementations in MAME and Minimig-AGA do
   not name their sources. Agreement between them and WinUAE is recorded with
   all three names, and does not count as independent evidence.
4. **AROS is software, not a model.** It shows what a driver sends and expects.
   It does not show what the hardware does when a driver does something else, and
   its source does not say on which machine each part was tried.

## How a disagreement is recorded

1. The module header of the unit gets a numbered quirk. It states the behaviour
   in our words, then each source with its version and place, and the one that was
   chosen: `single-source (WinUAE)` and so on.
2. If the binding reference is chosen, that is all. No unknown is filed.
3. If the second opinion is chosen, the quirk says why. The only accepted reasons
   are a manufacturer's document, a hardware measurement, or a program that runs
   on the console and fails with the binding behaviour.
4. An unknown is filed when no source settles the point, or when the choice
   changes what software sees and only a test on hardware can confirm it. The file
   lists all the answers.
5. A `choice` that is easy to change later lives in one constant, with the quirk
   number in its comment.
