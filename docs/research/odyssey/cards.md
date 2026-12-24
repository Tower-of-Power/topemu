<!-- SPDX-License-Identifier: MPL-2.0 -->
# Magnavox Odyssey (1972): what each game card does

- Date: 2026-12-24
- Ticket: R3 of the [plan](plan.md). This is the acceptance list for T12.
- Source: the link sets and the pin table of the [inventory](README.md),
  section 5, read from the service manual sheets 6500-8 to 6500-13.

A line is one fact a test or a camera can check. The number stays when the
text changes. **Basis** is `sheet` when the fact follows from the drawing,
and `value` when it also needs a part value that is estimated or not
measured. No line has been checked on a real console. **Model** says what
`top-odyssey` does: `yes`, or what is missing.

Left and right are as seen on the screen. "Dark" means that the spot is
missing from the picture. "RESET 1" and "RESET 2" are the buttons of the
two player units.

## Every card

| # | Fact | Basis | Model |
|---|---|---|---|
| A.1 | Without a card there is no picture signal | sheet | yes |
| A.2 | Player 2's spot has supply with every card | sheet | yes |
| A.3 | A player spot follows its two knobs and nothing else, except on cards 6 and 12 | sheet | yes, without the short smoothing of the 10 µF and 4.7 µF capacitors at the control inputs |
| A.4 | A spot made dark by the crowbar stays dark until a RESET is pressed, and returns when the button is let go | sheet | yes |

On the cards where the English flip-flop drives the ball (1, 3, 5, 7, 10):

| # | Fact | Basis | Model |
|---|---|---|---|
| E.1 | The ball touches player 1: it moves right and player 1's ENGLISH sets its height | sheet | yes |
| E.2 | The ball touches player 2: it moves left and player 2's ENGLISH sets its height | sheet | yes |
| E.3 | RESET 1 does the same as E.1, and RESET 2 the same as E.2 | sheet | yes |
| E.4 | A ball nobody returns runs off its side and waits there | value | yes; the spot parks at the end of the delay curve, inside the line (U-4242) |
| E.5 | The wall, if there is one, does not turn the ball | sheet | yes |

## Card by card

| # | Fact | Basis | Model |
|---|---|---|---|
| 1.1 | Lit: player 1, player 2, ball, wall | sheet | yes |
| 1.2 | The wall reaches from top to bottom and follows CENTER | sheet | yes |
| 1.3 | Nothing makes a spot dark | sheet | yes |
| 2.1 | Lit: player 1 and player 2 | sheet | yes |
| 2.2 | The two spots pass through each other with no effect | sheet | yes |
| 3.1 | Lit: player 1, player 2, ball; no wall. A secondary source says there is a centred line (U-4240) | sheet | yes |
| 3.2 | The ball's height follows ENGLISH about twice as fast as on card 1 (link 42-44: 3.7 kΩ instead of 8.2 kΩ on BLAK) | value | no: one time constant for all cards |
| 4.1 | Lit: player 1 and player 2 | sheet | yes |
| 4.2 | When the two touch, player 2 goes dark | sheet | yes |
| 5.1 | Lit: player 1, player 2, ball; no wall | sheet | yes |
| 5.2 | When the ball touches player 2, both go dark | sheet | yes |
| 5.3 | The ball touching player 1 makes nothing dark | sheet | yes |
| 6.1 | Lit: player 2 only | sheet | yes |
| 6.2 | Player 2 glides: it follows its knobs through 100 µF (horizontal) and 47 µF (vertical) | value | no: moves at once |
| 6.3 | RESET 1 pulls player 2 to the bottom right; it then glides back to its knobs | sheet | no |
| 6.4 | RESET 2 pulls player 2 to the right only | sheet | no |
| 7.1 | Lit: player 1, player 2, ball, wall | sheet | yes |
| 7.2 | The wall is short, about half the picture, and stands in the lower part | value | yes, with estimated values |
| 7.3 | When the ball touches the wall, the ball goes dark. A ball that passes above it does not | sheet | yes |
| 7.4 | The ball's height follows ENGLISH as in 3.2 | value | no |
| 8.1 | Lit: player 1, player 2, ball, wall | sheet | yes |
| 8.2 | The wall reaches from top to bottom and stands further left than on card 1 at the same CENTER | value | no: pin 12 does not move it yet |
| 8.3 | The ball touches the wall: it moves right | sheet | yes |
| 8.4 | The ball touches either player: it moves left | sheet | yes |
| 8.5 | RESET 1 sends the ball left, to the wall. RESET 2 sends it right | sheet | yes |
| 8.6 | ENGLISH belongs to the player who touched the ball last, or pressed RESET last | sheet | yes |
| 9.1 | Lit: player 2 only | sheet | yes |
| 9.2 | A rifle shot at enough light makes player 2 dark; the pump or a RESET brings it back | sheet | yes; the pump acts at once |
| 10.1 | Lit: player 1, player 2, ball; no wall | sheet | yes |
| 10.2 | A rifle shot at enough light makes the ball dark | sheet | yes |
| 11.1 | Everything of card 8 | sheet | as card 8 |
| 11.2 | On BLAK, holding either RESET pulls the ball down (link 38-40). On BK12 it does nothing more | sheet | no |
| 12.1 | Lit: player 1 and player 2 | sheet | yes |
| 12.2 | Player 2 glides as in 6.2, but no RESET discharges it | sheet | no: moves at once |
| 12.3 | When the two touch, player 2 goes dark | sheet | yes |

## What the model still lacks

Four effects, all belonging to ticket T8: the second ENGLISH resistor (3.2,
7.4), the glide capacitors and the RESET contacts that discharge them (6.2
to 6.4, 12.2), the wall shift of pin 12 (8.2) and the vertical pull of pin
40 (11.2). They need the source resistance of the player controls and of
the wall divider, which the printed values give.
