<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey (1972): hardware inventory

- Date: 2026-12-23
- Scope: the first-generation Magnavox Odyssey, model 1TL200 (master board
  runs BLAK and BK12), its game cards, its two player control units and the
  1TL950 rifle. The later Odyssey 100 to 5000 series and the Odyssey² are
  different machines and are not covered.
- Method: documentation-class sources only (the manufacturer's service
  manual with its schematics, patents, the maintained FAQ and hardware
  write-ups). No emulator, simulator or HDL source was opened. Every claim
  is in our own words, with a source key and a confidence level as defined
  in [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md): `official` (printed in the
  service manual or a patent), `single-source`, or `inferred` (our reading
  of the schematic topology or our arithmetic; to be checked).
- Plan: [plan.md](plan.md). Open questions: U-4240 to U-4250 in
  [`docs/unknowns/`](../../unknowns/README.md).

## Sources

| Key | Document |
|---|---|
| [SM] | Magnavox Service Manual No. 6500, "1TL200 BLAK & BK12 Odyssey Game Simulator", file 1974 "D" series, second issue May 1975, pages 6500-1 to 6500-16 (the public scan has 14 images; 6500-5 and 6500-6 are not in it). <http://www.pong-story.com/pics/odyssey/MagnavoxOdysseyServiceManual.zip> |
| [SCH] | "1TL200 BLAK Odyssey schematic diagram", single large sheet. <http://www.pong-story.com/1tl200blak_sch.pdf> (downloaded, not traced in this pass) |
| [FAQ] | "Magnavox Odyssey FAQ", version 3.0.1, 2015-01-08, S. Gegan, maintained by D. Winter. <https://pong-story.com/o1faq.txt> |
| [ODY] | D. Winter, "Magnavox Odyssey" and "The Odyssey modules". <https://pong-story.com/odyssey.htm>, <https://pong-story.com/odymodul.htm> |
| [P480] | US 3,728,480, R. H. Baer, "Television gaming and training apparatus", filed 1971-03-22, issued 1973-04-17. <https://patents.google.com/patent/US3728480A/en> |
| [P284] | US 3,659,284, W. T. Rusch, "Television gaming apparatus", filed 1969-05-27, issued 1972-04-25. <https://patents.google.com/patent/US3659284A/en> |
| [P285] | US 3,659,285, Baer, Rusch and Harrison, "Television gaming apparatus and method", filed 1969-08-21, issued 1972-04-25. <https://patents.google.com/patent/US3659285A/en> |

The patents describe the Sanders Associates prototypes, not the production
console. Their numbers are design intent and are used only where the
service manual is silent, always marked as prototype values.

## 1. What the machine is

The Odyssey has no processor, no memory, no ROM, no sound and no colour.
One master board carries **12 plug-in modules** and a few discrete circuits
of its own ([SM] 6500-1, 6500-3; `official`):

| Module | Part (BLAK) | Part (BK12) | Count |
|---|---|---|---|
| Horizontal sync generator | 703491-3 | 703491-3 | 1 |
| Vertical sync generator | 703492-3 | 703492-5 | 1 |
| Spot generator (player 1, player 2, ball, wall) | 703493-2 | 703493-3 | 4 |
| Flip-flop (English, ball) | 703494-2 | 703494-2 | 2 |
| Gate matrix | 703495-2 | 703495-4 | 1 |
| Summer | 703496-2 | 703496-2 | 1 |
| RF oscillator | 703497-3 | 703497-3 | 1 |
| RF filter | 703498-2 | 703498-2 | 1 |

The voltage regulator and the "crowbar reset" circuit are soldered on the
master board ([SM] 6500-7; `official`). The four spot generators are the
same module and may be swapped; so are the two flip-flops ([SM] 6500-14;
`official`).

Semiconductors: the published figure is "about 40 transistors and 40
diodes" ([ODY], [FAQ]; `single-source`). A count on the service-manual
schematic gives 34 transistors, one thyristor and 35 diodes on the BLAK
board, one transistor and one diode more on BK12 (`inferred`). The logic is
diode gates and saturating transistors; positions, speed and "English" are
analogue voltages.

Power: six C cells (9 V) or an external 9 V supply through jack J1
(adaptor 2A9179). A series regulator makes +5.6 V on BLAK (6.2 V zener)
and +6.2 V on BK12 (6.8 V zener) ([SM] 6500-3, -4, -8, -14; `official`).
There is no power switch: every game card links connector pins 2 and 4,
which connects the battery to the regulator ([SM] 6500-2, 6500-8; [FAQ]
§9.2; `official`).

## 2. Video

| Item | Value | Source, confidence |
|---|---|---|
| Horizontal sync | 15,734 Hz, 5 V pulses | [SM] 6500-7, `official` |
| Vertical sync | 60 Hz, 5 V pulses | [SM] 6500-7, `official` |
| Lines per field | about 262.2 (15,734 / 60); not an integer by construction | `inferred` |
| Composite video | about 0.8 V at the summer output; 1.0 V "to modulator" | [SM] 6500-1, 6500-8, `official` |
| RF output | VHF channel 3 or 4, slide switch in the battery compartment | [SM] 6500-2, 6500-3, `official` |
| Picture | white spots on a dark grey background; monochrome | [SM] 6500-2, `official` |

Both sync generators are free-running RC oscillators of three transistors
each, with one factory trimmer per frequency (R38 horizontal, R39
vertical) ([SM] 6500-4, 6500-9, 6500-10; `official` for the parts,
`inferred` for the topology). There is no crystal and therefore no exact
clock tree: the two frequencies above are alignment targets. On the BLAK
schematic the two oscillators are not coupled, so the number of lines in a
field and the phase between them drift (`inferred`). The BK12 schematic
adds a small network between them (R60, D9, C22, D10) that looks like a
lock of the vertical oscillator to the horizontal one (`inferred`, U-4243).
Nothing makes a half line, so the picture is not interlaced (`inferred`).

The summer joins the two sync pulses and the four spot signals with
diodes. No equalising pulses, serrations, or separate blanking generator
were found on the schematic (`inferred`). The production pulse widths are
not printed in the manual; the prototype used a 4 to 5 µs horizontal pulse
and a vertical pulse of about 1 ms ([P480] Figs. 5A and 5B, [P284]
description of Fig. 3; `official` for the prototype only, U-4241). The
voltmeter readings on the sync lines, 0.3 V and 0.1 V ([SM] 6500-9;
`official`), are the means of 4.85 V pulses of 3.9 µs and 0.34 ms
(`inferred`).

Timing parts of the oscillators (BLAK, [SM] 6500-9 and 6500-10,
`official`): horizontal C1 470 pF with R2 150 kΩ, C2 680 pF, R5 300 kΩ;
vertical C1 0.1 µF with R2 180 kΩ, C2 0.1 µF, R5 300 kΩ. Run 1 boards
have other values (R2 130 kΩ, R4 1.5 kΩ, R5 150 kΩ in the horizontal
module; the parts beside the two frequency trimmers), listed in the run
table on 6500-8. After the trimmers are set, only the length of the
horizontal pulse differs: about 2.9 µs by an estimate (`inferred`, U-4249).

**NTSC and PAL.** The console is a 525-line, 60 Hz monochrome source. The
units sold in the United Kingdom were United States units with "the video
signals adjusted to the 50 Hz frame rate" by the importer; the 1974 export
model went to eleven more countries ([FAQ] §3.4; `single-source`). No
schematic of a 50 Hz unit was found (U-4249).

## 3. Spot generators

Each of the four spots is a rectangle made by one module with two inputs
("HORIZ IN", "VERT IN") and one output ([SM] 6500-8 to 6500-10). Reading
the schematic (`inferred`): on each axis a sync pulse starts a **delay
one-shot** whose length depends on a control voltage, and the end of the
delay starts a **size one-shot** (width or height). The output is high
only while both size one-shots are active, which is the AND of a
horizontal window and a vertical window.

| Function | Parts, BLAK | Parts, BK12 |
|---|---|---|
| Horizontal delay | R1 10 kΩ, C1 1500 pF, R2 100 kΩ | R1 4.7 kΩ |
| Width | C2 120 pF, 50 kΩ trimmer in series with 27 kΩ | in series: 15 kΩ (player 1, wall), 22 kΩ (player 2, with 220 kΩ beside), 12 kΩ (ball) |
| Vertical delay | C3 0.15 µF, R6 270 kΩ, R8 10 kΩ | R6 300 kΩ, R8 4.7 kΩ |
| Height | C4 0.1 µF, C5 0.01 µF, 10 kΩ, 15 kΩ trimmer | no C5; 4.7 kΩ for the ball |

(`official` for the values.) Control voltages printed on the schematic:
horizontal about 3.6 V at the left edge and 1.8 V at the right; vertical
about 4 V at the top and 2 V at the bottom, so a higher voltage is a
shorter delay ([SM] 6500-9; `official`). The prototype delay ranges were
9 to 57 µs and 1.5 to 15.5 ms ([P480]; prototype). The transfer curve
from knob angle to delay on the production module is not published.
`tools/odyssey_derive.py` derives it from the parts above: a logarithm of
the control voltage that puts the printed voltages at 8.6 and 54.6 µs and
at 0.9 and 14.6 ms (`inferred`, U-4242).

Size is set by factory trimmers: width and height for player 1 (R26,
R28), player 2 (R32, R31) and ball (R6, R4), width only for the wall (R17)
([SM] 6500-4, 6500-7; `official`). No nominal size is printed. An RC
derivation from the parts gives 2.4 to 6.9 µs of width and 0.8 to 1.9 ms
(12 to 30 lines) of height over the travel of the trimmers (`inferred`, U-4242).

The **wall** is the fourth spot generator. Its height network has a fixed
120 kΩ resistor where the others have a trimmer, which makes the vertical
window long: the manual describes "a white vertical line from the top to
bottom" moved by the CENTER control ([SM] 6500-2; `official`). The cards
can shorten or move it ([FAQ] §3.3; `single-source`, pins not traced,
U-4240).

All four spots reach the summer through the same resistor value (the
manual marks the four input resistors as wire links), so their nominal
brightness is equal, and the diodes make overlapping spots no brighter
than one ([SM] 6500-8; `inferred`, U-4250).

## 4. Ball motion, flip-flops, coincidence and the crowbar

**Horizontal motion.** One flip-flop output (about 0.4 V or 5.4 V on BLAK)
charges a 220 µF capacitor through 2.7 kΩ (1 kΩ on BK12) and the SPEED
control (9 kΩ), with 33 kΩ to ground. The capacitor voltage, 1.5 to 4.5 V,
is the ball's horizontal control voltage ([SM] 6500-8; `official` for the
parts). The ball therefore moves on an exponential curve, fast at first
and slower near the end stop, with a time constant of roughly 0.6 to 2.6 s
on BLAK (`inferred`, U-4244). No circuit detects the screen edge: the ball
runs to its end stop and stays there until a flip-flop changes state
(`inferred`).

**Which flip-flop drives the ball** is chosen by the card: a link 30-34
connects the English flip-flop, a link 34-36 connects the ball flip-flop
([SM] 6500-8 pin labels; `official`). The manual says the English
flip-flop "changes ball's direction and control when it touches player"
and the ball flip-flop "makes ball bounce when it touches wall" ([SM]
6500-7; `official`).

**English.** The English flip-flop also selects, through four germanium
diodes, which player's ENGLISH control is live. The selected wiper feeds
the ball's vertical control voltage through 8.2 kΩ (10 kΩ on BK12) and a
47 µF capacitor ([SM] 6500-8, 6500-10; `inferred`). English is therefore
the ball's vertical position, smoothed, and it changes hands when the
ball changes direction. The diodes put player 2's control across the
flip-flop while its output is high and player 1's while it is low, and
the output is high after player 2 touches the ball ([SM] 6500-9, 6500-10,
gate matrix pin 1 to flip-flop pin 3; `inferred` from the drawing). High
is the direction to the left. So the player who hit the ball last steers
it.

**Coincidence.** The gate matrix is a diode AND network on the live video
signals. It detects ball with player 1, ball with player 2 and ball with
wall ([SM] 6500-7; `official`). Its outputs go to the flip-flop trigger
inputs or to the crowbar, as the card decides. Two players touching each
other is detected on a separate path (`inferred`, U-4247).

**Crowbar.** A thyristor (SCR1) latches when its gate receives a
coincidence. While latched it holds the disable input of the spot
generators the card connected to it, and those spots vanish: "causes ball
and/or player to disappear at coincidence" ([SM] 6500-7; `official`). The
anode reads 4.8 V unlatched and 0.82 V latched ([SM] 6500-9; `official`).
RESET on a player unit turns on a transistor that shorts the thyristor so
that it unlatches. The transistor pulls down the same line, so the spot
returns when the button is let go (`inferred`).

**RESET and the serve.** Each hand control has a three-pole RESET switch
([SM] 6500-9, 6500-10). At rest two poles ground the line that feeds the
crowbar transistor; pressing frees it. The other contacts are open at rest
and ground a line while the button is held (`inferred`, followed across
the three sheets):

| Contact | Player 1 | Player 2 |
|---|---|---|
| pin 9 | crowbar reset, through D2 | crowbar reset, through D3 |
| pin 2 | gate matrix pin 1, English flip-flop pin 3 | card pin 15 (gate matrix pins 2 and 10) |
| pin 3 | card pin 9 | gate matrix pin 9, English flip-flop pin 5 |
| pin 4 | card pin 38 | card pin 38 |

Grounding a flip-flop input turns that lower transistor off and the other
side takes over. Player 1's button therefore drives the English flip-flop
low (ball to the right) and player 2's drives it high (ball to the left):
each serves from their own side. On cards 8 and 11 the ball flip-flop
drives the ball; there player 1's button (9-11) sends it to the wall and
player 2's (15-17) sends it to the right. On cards 6 and 12 the buttons
discharge the capacitors that make player 2 glide.

## 5. Game cards

A card is a printed board with **no components**: it only links pins of
the 44-contact edge connector J2. Odd pins are on the face that shows the
card number ([FAQ] §9.2). The link sets below are printed on the service
manual schematics ([SM] 6500-8 for cards 1 to 10, 6500-11 for 1 to 12;
`official`) and repeated, checked against real cards, in [FAQ] §9.2. The
BLAK sheet omits 21-23 on card 4; the BK12 sheet and the FAQ have it.

| Card | Links | Games ([FAQ] §4.1, §5; [ODY]) |
|---|---|---|
| 1 | 2-4; 6-8-14-16-20-22; 30-34; 31-39; 35-37 | Table Tennis |
| 2 | 2-4; 6-8 | Ski, Simon Says, Fun Zoo, Percepts |
| 3 | 2-4; 6-8-10-20-22; 30-34; 31-39; 35-37; 42-44 | Tennis, Analogic, Hockey, Football (passing and kicking), Baseball, Brain Wave, Soccer |
| 4 | 2-4; 6-8-18; 21-23; 33-37-39 | Cat and Mouse, Football (running), Haunted House, Invasion, Win |
| 5 | 2-4; 6-8-10-20-22; 21-23-25; 30-34; 31-33-39; 35-37 | Submarine, Invasion, Soccer, Wipeout |
| 6 | 2-4; 3-5-9; 26-28-38 | Roulette, States, Invasion |
| 7 | 2-4; 6-8-10-14-16-20-22; 13-27; 23-25; 30-34; 31-39; 35-37; 42-44 | Volleyball |
| 8 | 2-4; 6-8-12-14-20-22; 9-11-13; 15-17; 31-39; 34-36; 35-37 | Handball, Basketball |
| 9 | 2-4; 6-24; 21-23 | Shootout, Dogfight, Prehistoric Safari (rifle) |
| 10 | 2-4; 6-8-10-20-22-24; 23-25; 30-34; 31-39; 35-37 | Shooting Gallery (rifle) |
| 11 | 2-4; 6-8-12-14-20-22; 9-11-13; 15-17; 31-39; 34-36; 35-37; 38-40 | none released (planned for Basketball) |
| 12 | 2-4; 3-5-7; 6-8-18; 21-23; 26-28; 33-37-39 | Interplanetary Voyage |

The game names are listed as catalogue data only. Some games change card
during play.

Connector pins, from two independent readings of the service-manual
schematics made for this note. `official` means the pin carries a printed
label; `inferred` means a line was followed on the scan, and `low` marks a
long or faint trace that must be read again before a specification
freezes it (U-4240):

| Pin | Function | Confidence |
|---|---|---|
| 2, 4 | Battery; regulator input | `official` |
| 6 | Regulated supply (+5.6 V BLAK, +6.2 V BK12) | `official` |
| 8 | Supply of the player 1 generator (player 2's is wired to the supply and is live with every card) | `inferred` |
| 10 | Wall height resistor, 120 kΩ (R21). Without it the height pulse has no end within a field and the wall is full height; with it the wall is short | `inferred` |
| 12 | Wall horizontal position bias, through 39 kΩ | `inferred` |
| 14 | Supply of the wall generator | `inferred` |
| 16 | Second wall width resistor, 820 kΩ (R20), beside the width trimmer | `inferred` |
| 20 | Supply of the ball generator | `inferred` |
| 22 | Supply of the gate matrix | `inferred` |
| 24 | Supply of the rifle (accessory socket) | `inferred` |
| 19, 21, 25 | Disable input (module pin 8) of the player 1, player 2 and ball generators | `official` for 21 and 25, `inferred` for 19 |
| 23 | Crowbar thyristor anode: the "extinguish" line | `inferred` |
| 33 | Crowbar coincidence node, to the thyristor gate through D4 and 2.2 kΩ | `inferred` |
| 27 | Second crowbar gate input, through 10 kΩ (R16) | `inferred` |
| 18 | Pull-up into the crowbar coincidence node, 4.7 kΩ (R47) | `inferred` |
| 37, 39 | Player 1 and player 2 spot signals at the summer | `inferred` |
| 35, 31 | Gate matrix pins 7 and 3 (player 1 and player 2 inputs) | `official` |
| 13 | Gate matrix pin 8: ball-and-wall coincidence | `inferred` |
| 15 | Gate matrix pins 2 and 10: ball with either player. Also a RESET contact of player 2 | `inferred` |
| 30 | English flip-flop output | `official` |
| 36 | Ball flip-flop output | `official` |
| 34 | Ball horizontal drive input, through the SPEED network | `official` |
| 11 | Ball flip-flop pin 5: a pulse drives the output low (ball to the right) | `inferred` |
| 17 | Ball flip-flop pin 3: a pulse drives the output high (ball to the left) | `inferred` |
| 42, 44 | English wiper line, and a second resistor (6.8 kΩ, R14) into the ball's vertical control | `inferred` |
| 3, 26 | 47 µF and 100 µF capacitors to ground | `inferred` |
| 5, 28 | Player 2 vertical and horizontal position lines | `inferred` |
| 9 | RESET contact of player 1, to ground while held | `inferred` |
| 38 | RESET contact of both players, to ground while held | `inferred` |
| 40 | Foot of the ball's vertical divider (4.7 kΩ, R8) on BLAK; not connected on BK12 | `inferred` |
| 1, 7, 43 | Not connected on BLAK (printed NC) | `official` |
| 41 | Rifle supply wire W3 on BLAK; not connected on BK12 | `official` |
| 29 | Vertical sync, at the ball generator's VERT IN side; no card uses it. Not connected on BK12 | `inferred` |
| 32 | 1.2 kΩ (R1) into the ball's horizontal capacitor, past the SPEED control; no card uses it. Not connected on BK12 | `inferred` |

**BK12** ([SM] 6500-11 to 6500-13, `inferred` from the drawing). The gate
matrix, both flip-flops, the ENGLISH diodes, the RESET contacts and the
crowbar are wired as on BLAK, so the table above holds for the pins the
cards use. What differs:

- supply 6.2 V; gate matrix pull-ups 2.7 kΩ instead of 4.7 kΩ;
- a divider between supply and ground (R56 12 kΩ, R55 15 kΩ) stands on
  pin 44, where R14 still ends. It loads the ball's vertical node with
  every card and limits ENGLISH to about the height of the picture;
- pin 24, the rifle supply, also turns on a transistor (Q3, through R59).
  It pulls down the joint of R57 (18 kΩ) and R58 (2.2 kΩ), which feed the
  ball's width and height networks, so with a rifle card the ball is about
  1.3 times as wide and 1.9 times as tall. C21 (47 µF) smooths that joint.
  An earlier reading here put C21 on the ball's vertical node; the two
  lines cross there without a dot;
- the ball charges through 1 kΩ, the ENGLISH wiper through 10 kΩ;
- wall width resistors 15 kΩ and 270 kΩ, position resistor 39 kΩ, vertical
  resistor 150 kΩ (130 kΩ on BLAK);
- hand control resistors: VERTICAL 15 kΩ (18 kΩ), HORIZONTAL 12 kΩ
  (15 kΩ), low end of ENGLISH 4.7 kΩ (10 kΩ). The sheet repeats the 4 V
  and 2 V of BLAK beside VERTICAL. With the delay parts of BK12 those
  voltages would put the picture about 5 ms too low, so they look like
  text left from the older drawing;
- vertical sync module 703492-5 with other parts: a pulse of about 0.25 ms
  by an estimate (U-4241);
- the network between the sync generators (R60, D9, D10, C22; U-4243);
- the printed card 4 has the link 21-23.

What these pins say about each card. The first three columns rest on
labelled pins; the last two rest on `inferred` pins and are a working
reading, not a specification (U-4240, U-4247):

| Card | Ball driven by | Crowbar extinguishes | Spots (reading) | Wall (reading) |
|---|---|---|---|---|
| 1 | English flip-flop | nothing | player 1, player 2, ball | full height, CENTER control |
| 2 | no ball | nothing | player 1, player 2 | none |
| 3 | English flip-flop | nothing | player 1, player 2, ball | none on this reading; [ODY] says a centred line (conflict) |
| 4 | no ball | player 2, when the players touch | player 1, player 2 | none |
| 5 | English flip-flop | ball and player 2, when they touch (pin 33 joins the ball-and-player-2 gate) | player 1, player 2, ball | none |
| 6 | no ball | nothing | player 2 only, with capacitors on its position lines (it glides) | none |
| 7 | English flip-flop | ball, when it touches the wall | player 1, player 2, ball | shortened, middle |
| 8 | ball flip-flop | nothing | player 1, player 2, ball | full height, left; the ball bounces off it |
| 9 | no ball | player 2, on a rifle hit | player 2 only | none |
| 10 | English flip-flop | ball, on a rifle hit | player 1, player 2, ball | none |
| 11 | ball flip-flop | nothing | as card 8 | as card 8, plus link 38-40 |
| 12 | no ball | player 2, when the players touch | player 1, player 2 (player 2 glides) | none |

## 6. Controls

Each **player control unit** has a VERTICAL knob (50 kΩ), a HORIZONTAL
knob (25 kΩ) with the ENGLISH knob (100 kΩ) on the same shaft, and a RESET
push button, on a 12-pin cable ([SM] 6500-4, 6500-10; `official`). The
master unit has a CENTER control (25 kΩ, wall position) and a SPEED
control (9 kΩ, ball speed), the channel switch, the accessory socket, the
game cord socket and the power jack ([SM] 6500-2, 6500-4; `official`).
Inside are the trimmers named in §2 and §3.

The **rifle** (1TL950) plugs into the 6-pin accessory socket. A light
dependent resistor behind a lens feeds three transistors. Pulling the
trigger opens a short window; if the resistor sees enough light in it, the
rifle fires the crowbar, which extinguishes the target: player 2's spot
with card 9, the ball with card 10. Sliding the pump resets the target.
The rifle has no knowledge of the raster: the manual states that a lamp or
a bright window also counts as a hit, and asks for two seconds between
shots during adjustment ([SM] 6500-15, 6500-16; `official`; window length
U-4248).

## 7. Media, firmware, accessories and library

- **Firmware:** none. There is nothing to dump and nothing to hash.
- **Media:** the twelve link sets of §5. They are facts about wiring, not
  a program, and they fit in a table.
- **Library:** 28 games: 12 with the 1972 console, 11 sold separately or
  sent by mail in 1972 and 1973 (ten boxed games and one bonus game), 4
  with the rifle, and 1 found only in the 1974 export set; 12 card
  numbers, of which 11 were used ([FAQ] §5.5; `single-source`).
- **Accessories:** every game except Table Tennis used a translucent
  plastic overlay taped to the screen, supplied in two sizes; many also
  used printed cards, paper money, chips, dice, score boards and game
  boards ([FAQ] §3.2, §4; [SM] 6500-4 parts list; `official` for the two
  overlay sizes). The overlays and printed matter are artwork under
  copyright and are never part of this project.
- **Models:** 1TL200 BLAK run 1 (1972), BLAK run 2 (1973), BK12 (1974);
  the 1974 export model with ten games; local variants and clones in
  Germany, Sweden, Spain and Argentina ([FAQ] §3.4 to §3.7; [ODY];
  `single-source`). About 330,000 consoles and 80,000 rifles were sold
  ([ODY]; `single-source`).

## 8. What TopEmu already has, and what is new

Reused: `top-state` (state description and save format), `top-time`
(integer reference time), `top-bus` (`FrameSink`, spans and pixel codes),
the desktop's paddle and light-gun pointer input, the host API's analogue
paddle input, and the library and settings surfaces. No processor, sound
chip, cartridge mapper or disc crate applies. `top-audio` is not needed.

New: everything in §2 to §6, which is small. Two crates are proposed in
the plan: `top-odyssey` (the modules, the cards, the controls) and
`top-machine-odyssey` (the assembly the kernel runs).

## 9. Test material and reference candidates

There is no test software, because the machine runs none. The oracle
material that exists is: the DC voltages and waveform sketches on the
service-manual schematics, the manual's checkout and rifle procedures
(§6), the per-card behaviour implied by §5, period film of the console in
use, and any future capture from a real unit. A capture of composite
video from a working console is the one measurement that would settle
most of U-4241 to U-4244.

Simulators and emulators that exist, named from their public pages only
(none was opened, and no licence is stated on most pages):

| Name | What its page says | Possible use |
|---|---|---|
| ODYEMU (P. Robson, D. Winter; MS-DOS), <https://pong-story.com/odyemu.htm> | Built from the schematic and compared with a real unit; rifle by mouse; two overlays | Black-box check of card logic |
| Magnavody (Classyk Games), <https://classyk.itch.io/magnavody> | Models the controllers, cards, spot generators, gate matrix and flip-flops; three card types | Black-box comparison on cards 1, 3 and 5 |
| Odyssey Now: HAL (University of Pittsburgh, Vibrant Media Lab), <https://pathealy.itch.io/odyssey-now-hal> | "Pseudo-emulation" of the original cards, in development | Overview only |
| OdySim (Sly DC), <https://archive.org/details/OdySim> | Simulates each game with its accessories | Not a hardware reference |

No MAME driver for the 1972 console was found in one search; absence is
not proven. No FPGA core and no published circuit-simulation netlist were
found.

None of these is adopted as the behavioural contract: none claims
signal-level accuracy, so the "reference emulator decides" rule of
CLEAN-ROOM.md has nothing to apply to. The service manual is the primary
reference, and a circuit simulation of its published part values (a
derivation tool, not an emulator) is the planned way to obtain the delay
curves and time constants. The plan records this as decision D1.

## 10. Open questions

U-4240 connector net list; U-4241 sync pulse shape; U-4242 knob-to-delay
curve and spot sizes; U-4243 vertical lock; U-4244 ball time constants and
end stops; U-4245 English ownership; U-4246 flip-flop triggers, serve and
power-on state; U-4247 crowbar map per card; U-4248 rifle window; U-4249
50 Hz and run differences; U-4250 video levels.

## What was inspected

The 14 images of [SM]; [FAQ] in full; the two [ODY] pages; the text of
[P480], [P284] and [P285] (not their drawings). Not inspected: the large
[SCH] sheet beyond confirming what it is, pages 6500-5 and 6500-6 of the
manual (absent from the scan), R. H. Baer's book, museum holdings, and any
emulator or simulator.
