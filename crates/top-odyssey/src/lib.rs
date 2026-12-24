// SPDX-License-Identifier: MPL-2.0
//! # Magnavox Odyssey (1972), model 1TL200: master board and modules
//!
//! **Used in:** the Magnavox Odyssey master control unit, board runs BLAK
//! (1972 and 1973) and BK12 (1974), with its two player control units and
//! the 1TL950 rifle.
//!
//! ## Overview
//!
//! The console has no processor, no memory, no ROM, no sound and no colour.
//! A master board carries twelve plug-in modules \[1]: a horizontal and a
//! vertical sync generator, four identical spot generators (player 1,
//! player 2, ball, wall), two identical flip-flops (English, ball), a diode
//! gate matrix, a summer, an RF oscillator and an RF filter. A regulator
//! and a thyristor "crowbar" are on the board itself. Positions, ball speed
//! and "English" are analogue voltages; the few logic signals are diode
//! gates on the live video.
//!
//! Both sync generators are free-running RC oscillators with a factory
//! trimmer each. The manual gives 15,734 Hz and 60 Hz as their targets
//! \[1]; there is no crystal, so there is no exact clock tree. This crate
//! models time in integer ticks of the project reference grid and gives the
//! oscillators integer periods ([`timing`]).
//!
//! The model is closed-form per scan line, not a circuit solver (plan
//! decision D2): an oscillator is a period, a spot generator is two delays
//! and two sizes, the ball drive is a first-order lag, a flip-flop is a
//! latch, the gate matrix is an interval intersection and the crowbar is a
//! latch with a victim mask. [`board::Board::step_line`] evaluates one line.
//!
//! ## Signal map
//!
//! The console has no registers. Its programmable surface is the
//! 44-contact card connector J2: a game card is a board with no parts that
//! links pins. [`card::pin`] names the pins whose function is established
//! and [`card::Card::links`] holds the twelve link sets printed in the
//! manual \[1].
//!
//! | Pins | Signal | Evidence |
//! |---|---|---|
//! | 2, 4 | battery, regulator input (the card is the power switch) | manual, labelled \[1] |
//! | 6 | regulated supply, +5.6 V (BLAK) or +6.2 V (BK12) | manual, labelled \[1] |
//! | 8, 14, 20, 22, 24 | supply of player 1, wall, ball, gate matrix, rifle | read from the schematic \[1], U-4240 |
//! | 10, 12, 16 | wall height, position and width resistors | read from the schematic \[1], U-4240 |
//! | 19, 21, 25 | disable input of player 1, player 2, ball | 21 and 25 labelled \[1] |
//! | 23, 27, 33, 18 | crowbar anode, gate, coincidence node, pull-up | read from the schematic \[1], U-4247 |
//! | 9, 38 | RESET contacts to ground: player 1, both players | read from the schematic \[1], U-4240 |
//! | 30, 36 | English and ball flip-flop outputs | manual, labelled \[1] |
//! | 34 | ball horizontal drive, through the SPEED network | manual, labelled \[1] |
//! | 31, 35 | gate matrix inputs for player 2 and player 1 | manual, labelled \[1] |
//! | 37, 39 | player 1 and player 2 video | read from the schematic \[1] |
//! | 13, 15 | ball-and-wall and ball-and-player coincidence outputs; 15 is also a RESET contact of player 2 | read from the schematic \[1], U-4240 |
//! | 11, 17 | ball flip-flop inputs: to the right, to the left | read from the schematic \[1], U-4240 |
//! | 1, 7, 43 | not connected on BLAK | manual, labelled \[1] |
//! | 29, 32, 40, 41 | not connected on BK12 | manual, labelled \[1] |
//!
//! ## Behaviour and quirks
//!
//! 1. **Power.** No card, no power: every card links pins 2 and 4. A card
//!    also decides which modules receive the regulated supply, which is how
//!    a card hides the ball or the wall \[1]\[2].
//! 2. **Spots.** On each axis a sync pulse starts a delay whose length
//!    falls as the control voltage rises, and the end of the delay starts a
//!    fixed-size pulse. A spot is lit while both pulses are active \[1].
//!    Control ranges printed on the schematic: 3.6 V (left) to 1.8 V
//!    (right), 4 V (top) to 2 V (bottom) \[1]. The delay curve is derived
//!    from the printed parts, the nominal sizes are factory adjustments
//!    (U-4242).
//! 3. **Vertical lock.** The BLAK oscillators are not coupled, so a field
//!    is about 262.2 lines and drifts; BK12 adds a network that appears to
//!    lock them (U-4243). Both forms are modelled.
//! 4. **Ball.** A flip-flop output charges 220 µF through 2.7 kΩ and the
//!    9 kΩ SPEED control, with 33 kΩ to ground; the capacitor voltage is
//!    the ball's horizontal control \[1]. Motion is exponential and nothing
//!    detects the screen edge (U-4244).
//! 5. **English.** The English flip-flop selects one player's ENGLISH
//!    control, which sets the ball's height through 8.2 kΩ and 47 µF \[1].
//!    The player who hit the ball last owns it. BK12 adds a divider that
//!    keeps the ball near the picture ([`ball`]).
//! 6. **Coincidence.** The gate matrix detects ball with player 1, ball
//!    with player 2 and ball with wall on the live video \[1]. The card
//!    routes the results to flip-flop inputs or to the crowbar.
//! 7. **Crowbar.** A thyristor latches on a coincidence and holds the
//!    disable input of the generators the card linked to its anode; RESET
//!    on a player unit releases it, and the spots return when the button is
//!    let go \[1].
//! 8. **Rifle.** A light dependent resistor fires the crowbar when the
//!    trigger is pulled in front of enough light. It does not know where
//!    it points: a lamp also counts \[1]. U-4248.
//! 9. **Picture.** White spots on a dark grey background, monochrome, no
//!    interlace; no blanking, equalising or serration pulses were found on
//!    the schematic \[1] (U-4241, U-4250).
//!
//! 10. **Serve.** RESET also grounds a flip-flop input: each player's
//!     button sends the ball away from their own side, or to the wall and
//!     back on the cards that use the ball flip-flop \[1].
//!
//! ## Known unknowns
//!
//! - U-4240: continuity of the card connector pins on a real board.
//! - U-4241: sync pulse widths and shape.
//! - U-4242: check of the derived delay curve, and the nominal spot sizes.
//! - U-4243: vertical lock and lines per field on each run.
//! - U-4244: ball time constants and end stops.
//! - U-4246: flip-flop state at power-on and with both buttons held.
//! - U-4247: overlap the crowbar gate needs.
//! - U-4248: rifle window and light threshold.
//! - U-4249: 50 Hz units and differences between runs.
//! - U-4250: video levels.
//!
//! ## References
//!
//! 1. Magnavox Service Manual No. 6500, "1TL200 BLAK & BK12 Odyssey Game
//!    Simulator", second issue, May 1975: block diagram (6500-1), parts
//!    lists (6500-3, 6500-4), module location (6500-7), schematics and game
//!    card interconnections (6500-8 to 6500-13), troubleshooting (6500-14),
//!    rifle (6500-15, 6500-16).
//! 2. S. Gegan and D. Winter, "Magnavox Odyssey FAQ", version 3.0.1, 2015,
//!    §3.3 and §9.2, <https://pong-story.com/o1faq.txt>.
//! 3. R. H. Baer, US patent 3,728,480, "Television gaming and training
//!    apparatus", 1973 (prototype values only).
//! 4. Project research note `docs/research/odyssey/README.md` and plan
//!    `docs/research/odyssey/plan.md`.

#![no_std]
#![forbid(unsafe_code)]

pub mod ball;
pub mod board;
pub mod card;
pub mod controls;
pub mod derived;
pub mod logic;
pub mod profile;
pub mod rifle;
pub mod spot;
pub mod timing;
pub mod video;

/// Proposed family machine tag for chunked state files. The architecture
/// guardian confirms it at integration (plan ticket K0).
pub const MACHINE_TAG: [u8; 4] = *b"ODY1";
