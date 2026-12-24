<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey (1972): implementation plan

- Date: 2026-12-23
- Status: executing. Epic
  [#2854](https://github.com/Tower-of-Power/topemu/issues/2854) carries the
  ticket checklist. The first milestone (R1 to R3, T2 to T4, T6 to T8, T11
  and T12) has issues; the later tickets get theirs when their milestone
  opens.
- Inputs: the [hardware inventory](README.md), unknowns U-4240 to U-4250
  (range U-4240..U-4299), [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md),
  ADR-0002 (time), ADR-0003 (state), ADR-0005 (presentation), ADR-0031
  (video spans), ADR-0039 and `top-machine-a8` (the newest family pattern),
  ADR-0043 (packs).
- Slug: `odyssey`. Machine tag `ODY1`; the family record is
  [ADR-0047](../../adr/0047-magnavox-odyssey-family.md).

## 1. What is different about this system

The other families emulate a processor running a program. The Odyssey has
neither. It is about forty transistors on twelve small modules: two
oscillators, four rectangle generators, two flip-flops, a diode gate
matrix, a mixer and one thyristor. The "game" is a card that links
connector pins, a plastic sheet on the screen, and rules the players apply
themselves. The machine keeps no score.

Three consequences shape the plan:

1. The model is a **signal model**, not an instruction interpreter. Each
   sub-circuit is reduced to a closed form in integer time, evaluated once
   per scan line.
2. The **content is not a file**. The twelve cards are twelve rows of a
   table of pin links printed in the service manual.
3. Half of every game is **outside the machine**: the overlay and the
   accessories. The desktop has to give the overlay a place without ever
   shipping one.

## 2. Decisions

**D1. The service manual is the behavioural reference; no emulator is.**
The simulators that exist (inventory §9) do not claim signal accuracy and
most carry no licence. Rejected: adopting one of them as the contract
under the "reference emulator decides" rule. Where the manual is silent,
the value comes from a circuit simulation of the manual's own part values
(D3), then from a capture of a real console when one exists. Simulators
may be run for a sanity check and read as evidence, by anyone; no code is
copied or transliterated.

**D2. Closed-form sub-circuits, not a general circuit simulator.** Each
module becomes a small state machine or formula: an oscillator is a
period; a spot generator is two delays and two sizes; the ball drive is a
first-order lag; a flip-flop is a latch; the gate matrix is an interval
intersection; the crowbar is a latch with a victim mask. Rejected: a
netlist solver in the core. It would be the first floating-point,
iterative component in the kernel, far slower than needed, hard to make
bit-identical across hosts, and it would model tolerances nobody can
specify. The price of D2 is that second-order effects (supply sag as the
battery drains, coupling between modules) are not modelled; they are
listed as non-goals.

**D3. Derivation happens offline, and its result is data.** The curve
from control voltage to delay, the spot sizes and the ball time constants
are computed once by a research tool (a SPICE-class simulation of modules
703491 to 703496 with the printed values) and enter the source as integer
tables with a provenance comment. The tool and its netlists live under
`tools/`, outside the shipped crates. Rejected: computing the curves at
run time with floating point.

**D4. Time is integer ticks on the existing reference grid.** The console
has no crystal; the manual's 15,734 Hz and 60 Hz are alignment targets
for two RC oscillators with 10 % parts. The model uses the grid the
project already has (161,079,525 ticks per second) with a nominal line of
10,238 ticks (15,733.5 Hz, 0.003 % from the target). Rejected: a new grid
in which 15,734 Hz is exact (for instance 241,674,240 Hz): it buys
nothing for an oscillator with no exact frequency and costs a new domain.
The machine uses `DomainId::Md` and adds no domain (ADR-0047 §2).

**D5. Two timing profiles for the vertical oscillator.** *Locked* (the
default): a field is exactly 262 lines, which is 2,682,356 ticks or
60.05 Hz, and gives a steady picture. *Free* (an option of the Exact
profile): the vertical period is its own integer, 2,684,659 ticks for
60.000 Hz, so a field has about 262.2 lines and the vertical edges of the
spots slide against the line structure, as two unlocked oscillators do.
Both periods are also the two factory trimmers and can be detuned in the
debugger. Rejected: only the locked form (it hides a real property of
the BLAK board) and only the free form (it makes every capture and test
depend on a drifting phase). U-4243.

**D6. The picture leaves the machine as spans, not pixels.** A line is
described by at most a dozen edges at tick resolution: sync, background,
and the union of the visible spots. The machine emits those spans with
three levels (sync, background grey, spot white) through the span
interface of ADR-0031; the front end rasterises them at any width.
Rejected: a fixed pixel grid inside the machine, which would invent a
horizontal resolution the hardware does not have.

**D7. A card is a link set, and effects are derived from pins.** The
crate stores the twelve link sets exactly as printed and a table of what
each connector pin carries. What a card does (which spots are powered,
what drives the ball, what the crowbar extinguishes) is computed from the
two tables. A pin whose function is not established is `Untraced`, and
nothing is derived from it. Rejected: a hand-written behaviour table per
card. It would be faster to write and would hide every tracing mistake;
it would also make a user-defined card impossible. A custom link set (the
double-ended card, an experiment) is then free.

**D8. Board profiles are named, and only one is implemented first.**
`Blak1972Run1`, `BlakRun2` (default), `Bk12`, and `Export50Hz`. Only
`BlakRun2` got parameters in the first pass. T19 added `Blak1972Run1` and
`Bk12`; `Export50Hz` refuses to start until a schematic exists (U-4249). Rejected: one "generic" Odyssey that
mixes values of several runs.

**D9. Knobs are absolute positions with a stored value.** A real knob
stays where it was left. Each player has three 16-bit positions
(horizontal, vertical, English) and RESET; the console has SPEED and
CENTER. The default mapping for a modern pad: left stick or pointer moves
the spot (horizontal and vertical together), the right stick's vertical
axis or the triggers turn English, one button is RESET. Relative devices
(mouse, stick) integrate into the stored position; absolute devices
(paddle controllers, a touch surface, MIDI-style knobs) set it. SPEED and
CENTER are console panel controls in the session, changeable while
running. Rejected: mapping the knobs to digital directions only.

**D10. The rifle is a light level, not a screen coordinate.** The
hardware cannot tell where it points; it sees light. The machine input is
"trigger pulled, with this light level". The front end computes the level
from the picture under the pointer, and offers "aim at a lamp" because
the manual documents that it works. Rejected: a coordinate hit test in
the machine. U-4248.

**D11. Overlays are user artwork in a slot; nothing is bundled.** The
desktop offers one overlay slot per game entry. The user points it at an
image of their own; the desktop composites it over the picture with the
opacity of a translucent sheet, and the grey background of the console
lights it as it did on a tube. The overlay is presentation only: it is
not machine state, not in a savestate, and not in a movie. The project
ships no overlay art, no scan, and no tracing of one. A later, separate
decision may allow overlays drawn from scratch by the project. Rejected:
bundling scans (copyright), and treating the overlay as content that
changes the machine (ADR-0043's overlay is a different thing: it changes
what the machine boots; the word is kept apart as "screen overlay").

**D12. The library lists cards and games without files.** The Odyssey
appears in the library with built-in entries: twelve cards, and under
each the games that use it, as names with their card and accessory list.
Nothing has to be imported. Identity for states, movies and achievements
is the board profile plus the link set, hashed as text. KERNEL-GAP K1.

**D13. Accessories stay on the table.** Dice, chips, paper money, score
boards and printed cards are not emulated. The game page lists what the
original box contained so the players know what to bring. Rejected for
now: a virtual table with dice and score.

## 3. Crate map

| Crate | Layer | Contents |
|---|---|---|
| `top-odyssey` | family | `timing` (grid, line and field periods, sync), `spot` (delay curve, windows), `ball` (horizontal and vertical lags), `logic` (flip-flops, gate matrix, crowbar), `card` (link sets, pin functions, derived wiring), `controls` (player unit, console panel), `rifle`, `video` (levels and line edges), `profile` (board runs). Depends on `top-state` only. |
| `top-machine-odyssey` | machine | The assembly: `Machine` (modules wired by the card), `Config`, the composition the kernel runs, the per-line step, state description and identity, inputs, span output. Depends on `top-odyssey`, `top-core`, `top-bus`, `top-state`, `top-time`. |
| `tools/odyssey-derive` | tool | Netlists of the modules in our own notation and the script that produces the tables of D3. Not shipped. |

No chip crate is new and none is reused: there is no chip.

## 4. Tickets, in dependency order

Sizes: S up to half a day of a thread, M one day, L two to three days.

| # | Ticket | Size | Depends on |
|---|---|---|---|
| R1 | Net list of the master board: trace the large BLAK sheet and the BK12 sheets pin by pin into a table; settle U-4240 | L | — |
| R2 | Module netlists and derivation tool (`tools/odyssey-derive`): oscillators, spot generator, ball drive, rifle; produce delay curve, sizes, time constants; settle U-4241, U-4242, U-4244, U-4248 as far as simulation can | L | — |
| R3 | Card behaviour sheet: for each card, the expected picture and reactions, from R1 and the user manual; the acceptance list for T12 | M | R1 |
| T1 | `top-odyssey` skeleton: modules, state structs, link sets, pin table (this run) | M | — |
| T2 | `top-machine-odyssey` skeleton: `Machine`, `Config`, state description, identity (this run if time allows) | M | T1 |
| K0 | Integration numbers (ADR-0047): machine tag, `SourceId`, domain, workspace membership, schema lock | S | T1, T2 |
| T3 | Timing and sync: line and field periods, locked and free profiles, sync spans | M | T1 |
| T4 | Spot generators: windows per line from the control voltages, with the provisional curve | M | T3 |
| T5 | Video output: line edges to spans, three levels, field cut | M | T4, K0, K4 |
| T6 | Ball drive and English: the two lags, the SPEED control, end stops | M | T4 |
| T7 | Gate matrix, flip-flops and crowbar: interval coincidence, latches, RESET | M | T6 |
| T8 | Card wiring: derive power, drive, triggers and victims from the link set; custom link sets | M | T7, R1 |
| T9 | Composition without a processor: the kernel runs a machine with no bus master | M | K2 |
| T10 | Inputs: knob positions, RESET, console panel, mapping defaults | M | T2, K3 |
| T11 | Derived tables in: replace the provisional curve and constants with R2's tables | S | R2, T4, T6 |
| T12 | Card acceptance tests: one synthetic test per card against R3 | M | T8, R3 |
| T13 | Rifle: light-level input, window, cards 9 and 10; front-end light probe. Done (ADR-0047 §9, ADR-0065 step 7) | M | T8, K6 |
| T14 | Library entries without files: twelve cards and their games. Done as built-in entries (ADR-0066 step 5) | M | K1 |
| T15 | Screen overlay slot in the desktop: user image, geometry, opacity. Done (ADR-0074) | M | K7 |
| T16 | Desktop page: knobs, SPEED and CENTER, card picker, game notes (what the box contained). Done: the Controls page (ADR-0065 step 4a), the card picker, the game notes and the Console controls window | M | T10, T14 |
| T17 | Debugger: signal view (per-line windows, control voltages, flip-flop and crowbar state, coincidences), trimmer panel | M | T8 |
| T18 | States, rewind and movies: state round trip, movie input rows for knobs. Done through the shared history and the container of ADR-0042 (ADR-0047 §9) | S | T10 |
| T19 | Board runs: BK12 and run 1 tables, 50 Hz profile | M | R2, T11 |
| T20 | Play profile and cost: one profile is enough. Done: up to 1.8 million host instructions for each field (ADR-0047 §8) | S | T8 |
| T21 | Documentation: user guide page, known differences, unknowns closed or queued for the hardware lab | S | T12 |

Twenty-five items with R1 to R3 and K0. T1 and T2 are the only ones that
need no decision from outside.

## 5. Foundations needed from the shared architecture

An open one is marked KERNEL-GAP for the guardian.

- **K1, KERNEL-GAP: content that is not a file.** The library, the
  launch path and the identity of a session assume a medium with bytes
  and a hash. The Odyssey needs a built-in catalogue entry (card number
  and board profile) that launches with no file, and an identity made of
  the profile and the link set.
- **K2, done in T9 (#3092, ADR-0047 §4): one nominal master and an empty
  processor list.** The text below is the original request.
  `ResourceTable::exact` asserts at least one master, and the run loop,
  the debugger and the profiler assume a processor. The Odyssey has none.
  Either the kernel admits zero masters, or the machine declares one
  nominal master (the line stepper) and the debugger learns that it has
  no registers, no trace and no code/data log.
- **K3, decided (ADR-0065, ADR-0047 §9): declared device controls.** Done in
  T10. The original request was: analogue inputs with three axes per player
  and machine panel knobs. The host API has a two-paddle input and a
  light-gun input per family. The Odyssey needs three absolute axes and a
  button per player, two console knobs that change during play, and a
  place in the input mapping for "knob from a relative device". A shared
  analogue-control description would serve the later systems with dials
  and analogue sticks too.
- **K4, decided (ADR-0063 §§6–7, ADR-0047 §6): the span contract, one
  code per level.** The original request was: a
  new `SourceId`, a pixel code of three levels, lines whose spans are
  given in ticks with no dot clock, and (free profile) fields whose
  length is not a whole number of lines. Done in T5 with
  `SourceId::OdysseySummer`.
- **K5, decided (ADR-0047 §2): `DomainId::Md`.** The question was: reuse of the existing reference
  grid (D4) or a new `DomainId`; either way a number from the guardian.
- **K6, KERNEL-GAP: a light probe for light guns that see light.** The
  front end reports the luminance under the pointer over a short window,
  with an "off-screen bright source" case. Today's light-gun input is a
  coordinate.
- **K7, done (ADR-0074): a screen overlay slot.** A user-supplied image
  composited over the machine picture, per library entry, with geometry
  and opacity, excluded from state and movies. It is not the overlay of
  ADR-0043.

## 6. Execution profiles

Exact only. The whole machine is a few integer operations per scan line,
about sixteen thousand lines per second; there is nothing for a Play
profile to speed up (T20 confirms it with a number). "Exact" here means
exact to the closed-form model of D2, with the locked or the free
vertical oscillator (D5). Determinism: no floating point, no host time;
the power-on state of the flip-flops comes from the power-on record.

## 7. Debugger and desktop

Debugger: no processor view. A signal page with the four spot windows of
the current line and field, the control voltages in millivolts, the two
flip-flops, the crowbar, the coincidences of the last field, the card's
derived wiring next to its link set, and the factory trimmers as live
controls. A scope-style line view is a natural second step.

Desktop: a card picker in place of a file dialog; the game list under
each card; knob mapping with sensitivity; SPEED and CENTER on screen; the
overlay slot of D11; the rifle through the pointer. Two players on one
keyboard are impractical with six knobs, so the page says which devices
work well.

## 8. Risks

1. **The net list (R1).** Every card effect depends on reading a 1970s
   schematic scan correctly. Two readings already disagree with a
   secondary source on whether one card shows the wall. Mitigation: D7
   keeps the link sets as data and derives nothing from an untraced pin;
   R1 is the first ticket and a real board or a capture settles it.
2. **No measurement of a real console.** Spot sizes, sync widths, the
   delay curve and the ball's time constants are not published. The
   circuit simulation of D3 gives values within the part tolerances, not
   the feel of one specific unit. Mitigation: all of them are parameters
   in one place; a capture of composite video would settle most of them
   and is queued for the hardware lab.
3. **The product is only half emulable.** Without overlays and
   accessories most of the 28 games are two squares on a grey screen, and
   the overlays cannot be shipped. Mitigation: the overlay slot, clear
   game notes, and an honest product page. The foundations K1, K3 and K7
   are the larger cost of this system, not its core.

Non-goals: battery sag, RF modulation and channel choice, tolerance
spread between units, the clones, the later Odyssey series, the
accessories of D13.
