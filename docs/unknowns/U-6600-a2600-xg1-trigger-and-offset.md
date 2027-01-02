---
system: a2600
component: "XG-1 trigger level and aim offset on the Atari 2600"
question: "Which level does a pulled XG-1 trigger put on pin 1 of a 2600 jack, and where does the first lit read of Sentinel land compared with the point that the gun aims at?"
impact: medium
filed_from: "[Atari 2600 I/O specification](../../crates/top-a2600/src/io.rs) §15 (#5364) on 2027-01-01"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6600 — XG-1 trigger level and aim offset on the Atari 2600

- System — `a2600`
- Impact — medium
- Source keys and contract — Atari 2600 I/O specification (`crates/top-a2600/src/io.rs` §15), ADR-0020, issue #5364

## Question

Which level does a pulled XG-1 trigger put on pin 1 of a 2600 jack, and where does the first lit read of Sentinel land compared with the point that the gun aims at?

## Why it matters

The level decides whether a shot is fired on the press or on the release. The offset decides whether a shot hits what the player aims at.

## What the references say

Stella (commit `d3b63f664e7a9ea77f19bd7d568ac2fef88d0137`, `Lightgun.cxx`) pulls pin 1 low while the button is down. The Atari 7800 emulators A7800 and js7800 put it high. Sentinel (SHA-1 `fcf5f8a7d6e59a339c2002e3d4084d87deb670fe`) fires when the bit of pin 1 rises.

Stella moves the aim 24 columns to the left and 5 lines up for Sentinel. Light then starts 24 to 38 columns to the right of the aim and 5 lines below it, and lasts to the end of the frame. U-1843 has what the 7800 emulators do.

## What the games expect

One optical model for the 2600 and the 7800 does not put the mark on the aim in every game. This was checked on 2027-01-02.

Each game turns the screen white, polls the sensor 11 or 15 times per line, and keeps the column and the line count of the first lit read. It then applies its own constants. The constants below were read from the cartridges:

| Game | SHA-1 | Column | Line count |
|---|---|---|---|
| Sentinel, 2600 | `fcf5f8a7…` | + `$0A` | − `$20` (counts from the bottom) |
| Shooting Arcade, 2600 prototype | `6e6daa34…` | + 3 | + 5 |
| Sentinel, 7800 | `6d85a73a…` (PAL), `bd7de03a…` (NTSC prototype) | − `$06` | − `$3C` |
| Barnyard Blaster, 7800 | `a5797cf7…`, `cbcde3d8…` | − `$08` | − `$26` |
| Alien Brigade, 7800 | `a8629fac…` (NTSC), `990711ae…` (PAL) | − `$08` | − `$26` (NTSC), − `$32` (PAL) |
| Crossbow, 7800 | `d5e47da8…`, `f26d2922…` | − `$07` | − `$1E` (counts from the bottom) |
| Meltdown, 7800 | `e601c45a…`, `ac448f36…` | − `$09` | − `$27` |
| Barnyard Blaster, XEGS | `e4b22790…` | `PENH` − `$58` | `PENV` − `$0C` |

The line count also depends on when a game starts to count, so the constants alone do not compare. For four games the whole path was measured. A chosen poll was made to take its "lit" branch, and the mark that the game drew was compared with the beam position of that poll:

| Game | First lit line, from the mark | First lit poll, columns after the mark |
|---|---|---|
| Sentinel, 2600 | 4 below | 24 |
| Sentinel, 7800 NTSC prototype | 2 to 3 above | 31 |
| Barnyard Blaster, 7800 NTSC | 13 above | 36 |
| Meltdown, 7800 NTSC | 16 to 18 above | 36 to 39 |

The offset was the same at every point measured in a game, except near the bottom, where the 7800 Sentinel limits the line of its mark. The PAL Sentinel for the 7800 draws its mark 25 lines lower than the NTSC prototype for the same poll.

Sentinel and Barnyard Blaster on the 7800 run the same routine before the same white screen, and still disagree by more than 10 lines. A window and a delay that depend only on the picture give both the same first lit read for the same aim. They cannot satisfy both games. The per-title offsets of the other emulators cover this difference. The disc of U-1843 stays as it is.

Not measured: Shooting Arcade drew no mark on its title screen, Crossbow did not reach its polling routine, and no mark of Alien Brigade was found. The XEGS has its own sensor model and was not run.

## How it could be settled

Measure pin 1 of an XG-1 with a meter, open and pulled. Aim a fixed XG-1 at a test pattern on a real 2600 and record which INPT4 read sees light first. The calibration screen of Sentinel on a console then gives the offset of that game.

## Current implementation choice

Pin 1 is high while the trigger is pulled. The sensor uses the disc of radius 8 and the delay of 28 colour clocks of U-1843, with no offset for a title. The first lit read of Sentinel is then about 21 to 35 columns to the right of the aim and starts 4 to 7 lines above it: about 3 columns and 9 lines from Stella.
