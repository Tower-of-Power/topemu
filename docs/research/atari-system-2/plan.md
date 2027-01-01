<!-- SPDX-License-Identifier: MPL-2.0 -->
# Atari System 2 Implementation Plan

- Date: 2027-01-01
- Ticket: #5293
- Hardware specification: [README.md](README.md)
- Unknown range: `U-6540..U-6579` in [RANGES.md](../../unknowns/RANGES.md)
- Status: this document reserves no `BoardId` and no schema entry. Each pull request below does that for
  its own part.

## 1. Goal

*Paperboy*, *720 Degrees*, *Super Sprint*, *Championship Sprint* and *APB* start from the desktop, and a
script plays each one past its first level or race. Picture, music, speech, controls, DIP switches,
EEPROM, savestates and input recordings work. An Intel N100 draws each field within 16.683 ms.

## 2. Decisions

| # | Decision | Reason |
|---|---|---|
| D1 | Three new chip crates, `top-t11`, `top-tms5220` and `top-slapstic`. None depends on another chip. | Other Atari boards use the same slapstic and speech chip. |
| D2 | One board crate, `top-arcade-atarisy2`, and one `BoardId`. A profile holds what differs between games: slapstic part, speech chip fitted or not, and control wiring. | The five games share one board. |
| D3 | The T-11 executes one instruction and returns its clocks. | No instruction can be interrupted ([README §3](README.md#3-main-processor)). This is the exact model for everything that the manuals define, and it is also fast. |
| D4 | The slapstic sees every main bus access, fetches included. | One of its unlock sequences breaks on any access in between. |
| D5 | The processor that is behind runs next. There is no fixed interleave. | The two processors talk through latches. The cost is one comparison per step. |
| D6 | Build the picture one line at a time. A write that changes the picture first finishes the lines already passed. | Scroll and window changes act within a field. A line is the finest step that the reference supports. |
| D7 | Start with *Paperboy*. | See [§5](#5-order-of-the-games). |
| D8 | No high-level speech or sound. | [VISION.md](../../VISION.md) |

## 3. Time

One grid fits every clock without a remainder when the 14.318 MHz crystal is taken as 315/22 MHz, which is
its nominal value. The grid has **5,040,000,000** ticks per second. A 64-bit counter lasts 116 years.

| Clock | Ticks |
|---|---:|
| T-11, 10 MHz | 504 |
| Dot, 16 MHz | 315 |
| Line, 640 dots | 201,600 |
| Field, 416 lines | 83,865,600 |
| 6502 and POKEY cycle | 2,816 |
| YM2151 clock | 1,408 |
| TMS5220C clock, 625 kHz and 833.3 kHz | 8,064 and 6,048 |
| ADC0809 clock | 8,064 |
| Periodic sound interrupt | 20,643,840 |
| Host sample, 48 kHz | 105,000 |

Events at one tick run in this order: line events, sound side, T-11.

## 4. Crates and files

| Crate or file | Layer | Work |
|---|---|---|
| `crates/top-t11` | chip | Instruction set, published timing, coded interrupts, trace trap, state `DT11` |
| `crates/top-slapstic` | chip | Parts 105, 107, 108, 109 and 110, state `SLAP` |
| `crates/top-tms5220` | chip | TMS5220C: FIFO, Speak External, interpolation, lattice filter, handshake, state `T522` |
| `crates/top-arcade-atarisy2` | family | Maps, windows, interrupts, video, mixer, ADC, LETA counters, EEPROM, state `AAS2` |
| `crates/top-arcade/src/romset/atarisy2.rs` | family | ROM sets |
| `crates/top-machine-arcade/src/drivers/atarisy2.rs` | machine | Cabinets, DIP switches, kept EEPROM, savestates |
| `crates/top-session/src/arcade/` | host | Yoke, pedals, wheels and the rotary stick |
| `crates/top-host-api/src/debug/family/arcade.rs` | host | Registers and memory for the debugger |
| `schemas/shared.lock` | | Rows for `DT11`, `SLAP` and `T522` |
| `schemas/arcade.lock` | | Row for `AAS2` |

The board state has the chips at paths of their own, as on the other arcade boards: board 1, EEPROM 3,
T-11 5, 6502 6, YM2151 7, POKEYs 8, speech 9, slapstic 10.

## 5. Order of the games

1. ***Paperboy***. Its yoke is a pair of absolute axes, which the host already has. It is the only game
   without a free-turning control, its program is the smallest, and it still uses every part of the board,
   speech included. The other games then add only a slapstic part, controls and ROM sets.
2. ***Super Sprint*** and ***Championship Sprint***. They need the wheel input. They have no speech.
3. ***APB***. It uses the same wheel, a turned screen and the full ROM size.
4. ***720 Degrees***. It needs the rotary stick and the default EEPROM.

## 6. Host controls

The input layer has absolute axes and actions. The games of this board need two more forms.

- **A wheel without an end.** The host gives a turning speed: an axis that springs back to the centre. The
  board turns it into counts at a fixed number of ticks, so a recording plays back the same. The saved state
  has the counter and its remainder.
- **The rotary stick of *720*.** The host gives the two axes of a stick. Outside a dead zone their direction
  is the angle of the handle. The model moves towards that angle at a limited speed along the shorter way and
  drives both counters. Integer arithmetic only.

Both live in the cabinet, not in the chip model. The cabinet can later take a real spinner without a change
to the board.

## 7. Pull requests

| # | Content | Needs |
|---|---|---|
| 1 | This research note, the plan and the unknowns | |
| 2 | `top-t11` | |
| 3 | `top-slapstic` | |
| 4 | `top-tms5220` | |
| 5 | `top-arcade-atarisy2` with a synthetic program in its tests | 2, 3, 4 |
| 6 | *Paperboy*: ROM set, cabinet, desktop, savestates, recording | 5 |
| 7 | Both Sprint games and the wheel | 6 |
| 8 | *APB* | 7 |
| 9 | *720 Degrees* and the rotary stick. Closes the ticket | 7 |

## 8. Tests

All automated tests run without game media.

- **T-11**: each addressing mode, flags of each operation, the published time of each instruction, vectors,
  trap order, trace trap, and the read before each write.
- **Slapstic**: each of the three unlock sequences on each part, the sequences that must fail, and the start
  bank.
- **Speech**: silent, voiced and unvoiced frames, interpolation points, stop code, empty FIFO and handshake
  times.
- **Board**: a program written for the test sets the picture and sends a command to the other processor.
  A state saved in the middle of a field continues to the same picture and sound.

Runs with the real games use the executables from CI, on the machine that has the media:

1. Each game passes its own self-test.
2. Each game plays from a script past the first level or race.
3. Pictures are compared with the reference at the same point of the attract mode.
4. `top-bench` measures the field time of each game. The N100 is the limit, not the machine that runs it.

## 9. Speed

The two processors need about a million steps per second together, or 17,000 per field. The picture needs
384 lines of 512 dots. Both fit in the field time with a plain implementation, so no fast path is planned.
If a measurement shows otherwise, [FAST-PATHS.md](../../process/FAST-PATHS.md) applies. The first measurement is
part of pull request 6.
