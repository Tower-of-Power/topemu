<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey (1972): what a real console must settle

- Date: 2026-12-24
- Ticket: T21 of the [plan](plan.md).

No unknown of this family is fully closed: every answer below comes from the
service manual, and nobody has checked one on a console for this project.
"From paper" says whether the documents have more to give.

| Unknown | Open part | From paper |
|---|---|---|
| [U-4240](../../unknowns/U-4240-odyssey-card-connector-net-list.md) | Continuity of the traced pins; whether card 3 shows a line | exhausted |
| [U-4241](../../unknowns/U-4241-odyssey-sync-pulse-shape.md) | Width of both sync pulses on each run | exhausted |
| [U-4242](../../unknowns/U-4242-odyssey-spot-delay-curve-and-size.md) | Factory sizes, reach of the knobs, exact delay curve | exhausted |
| [U-4243](../../unknowns/U-4243-odyssey-vertical-lock.md) | Lines per field; whether BK12 locks | the BK12 network can still be simulated |
| [U-4244](../../unknowns/U-4244-odyssey-ball-time-constants.md) | Crossing time of the ball and its end voltages | exhausted; period film could time a crossing |
| [U-4245](../../unknowns/U-4245-odyssey-english-ownership.md) | Check that the hitter steers | exhausted |
| [U-4246](../../unknowns/U-4246-odyssey-flip-flop-triggers-and-serve.md) | Direction at power-on, and with both buttons held | exhausted |
| [U-4247](../../unknowns/U-4247-odyssey-crowbar-map.md) | Overlap the thyristor needs | exhausted |
| [U-4248](../../unknowns/U-4248-odyssey-rifle-window.md) | Light level that counts as a hit | exhausted |
| [U-4249](../../unknowns/U-4249-odyssey-50hz-and-run-differences.md) | Everything about 50 Hz units | needs a schematic or a unit |
| [U-4250](../../unknowns/U-4250-odyssey-video-levels.md) | Levels of sync, grey and white | exhausted |

## One session with a console

Note the board run first (BLAK or BK12, on the board label).

**A. Composite capture**, at the summer output (module 703496, pin 10), at 20
million samples a second or more. The sync widths need steps of 0.05 µs.

1. Card 1, everything at rest, 10 seconds: sync widths, lines per field and
   their drift, levels, sizes. U-4241, U-4242, U-4243, U-4250.
2. Card 2, each player knob at both ends and in the middle: reach and curve.
   U-4242.
3. Card 3 at rest: is there a line? U-4240.
4. Card 1, serve from both sides with SPEED at both ends and nobody in the way:
   crossing times. U-4244.
5. Card 1, both ENGLISH knobs at opposite ends, ball returned once by each
   player: who steers, and how fast the height follows. U-4244, U-4245.
6. Card 1 inserted 20 times: direction of the ball. Then hold both RESET
   buttons. U-4246.
7. Cards 4, 5, 7 and 12, shapes brought together slowly: overlap at which one
   goes dark. U-4247.
8. Card 10 on a BK12 board against card 1: size of the ball. U-4249.

**B. Voltmeter**, card 1: regulated supply; HORIZ IN and VERT IN of a player at
both knob ends; HORIZ IN of the ball after it has waited 10 seconds on each
side. U-4242, U-4244.

**C. Rifle**, cards 9 and 10, against a display of known luminance: lowest level
that counts, and shots 0.5, 1 and 2 seconds apart. U-4248.

Captures of the console's own signal contain no copyrighted program. Keep the
files out of the repository and refer to them by hash.
