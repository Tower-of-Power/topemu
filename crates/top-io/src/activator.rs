// SPDX-License-Identifier: MPL-2.0
//! Sega Activator — infrared floor ring for a Mega Drive controller port.
//!
//! # Used in
//!
//! Mega Drive / Genesis front controller ports, either port.
//!
//! # Overview
//!
//! Eight panels form an octagon around the player. Each one watches a low beam (from the panel to
//! 20 inches above it, kicks) and a high beam (above that, punches), so the ring has sixteen
//! sensors. Software written for the ring reads all sixteen with a clocked handshake. For other
//! software the ring answers as a 3-button pad. The unit needs 5–10 seconds of clear beams after
//! power-on to calibrate; that is not modelled. \[1\] pp. 4, 8, 10–14 (`official`).
//!
//! Panel 1 is in front of the player, towards the console, and the numbers run clockwise: 3 is
//! right, 5 behind, 7 left. \[1\] pp. 4, 10–14, \[2\] pp. 2–5, \[3\] pp. 12–13 (`official`).
//!
//! # Register / port map
//!
//! Control `$41` makes TH and D0 console outputs and leaves the other pins to the ring.
//!
//!```text
//! Pin | Driven by | Sixteen-sensor protocol
//! TH  | console   | low = transaction, high = idle
//! TR  | ring      | group bit 3
//! TL  | ring      | group bit 2
//! D3  | ring      | group bit 1
//! D2  | ring      | group bit 0
//! D1  | ring      | acknowledge
//! D0  | console   | clock
//!```
//!
//!```text
//! Position | D1 | D2      | D3       | TL      | TR
//! 0, ID    | D0 | 1       | 0        | 0       | 0
//! 1        | D0 | 1 low   | 1 high   | 2 low   | 2 high
//! 2        | D0 | 3 low   | 3 high   | 4 low   | 4 high
//! 3        | D0 | 5 low   | 5 high   | 6 low   | 6 high
//! 4        | D0 | 7 low   | 7 high   | 8 low   | 8 high
//!```
//!
//! A cell names the panel and beam. Data is active low: 0 is a broken beam. Sensor number =
//! 2 × (panel − 1), plus 1 for the high beam, which is also the bit number in the host event.
//!
//! # Behaviour and quirks
//!
//! 1. **Transaction.** TH falls with D0 low and the ring shows the ID, `$4` on D3–D0. Every D0
//!    edge, rising or falling, moves to the next group, and the console waits for D1 to equal D0
//!    before it reads. TH returns high at the end. \[4\] 88–114, \[5\], \[6\] (`consensus` of an
//!    emulator and the code of an official demonstration ROM).
//! 2. **Position rules.** Any TH edge returns to position 0, and wins over a D0 edge at the same
//!    time; the new D0 level becomes the reference. A D0 edge counts with TH high too. After
//!    group 4 the position holds. D0 left as an input keeps its last level. \[4\] 88–114
//!    (`single-source`). No known software depends on these cases.
//! 3. **Acknowledge.** D1 equals D0 in every position. \[4\] 59–60, \[5\], \[6\] (`consensus`).
//!    The emulator has no delay. The demonstration ROM polls D1 with a bounded retry count, so the
//!    ring probably has one, of unknown length ([U-3655]). This model acknowledges at once.
//! 4. **Sampling.** The sensors are read live and nothing is latched. \[4\] 56–57
//!    (`single-source`, [U-3655]).
//! 5. **Sensor order.** The order in the map follows the sensor definitions of \[4\] and the later
//!    protocol notes \[5\] (`single-source`, one author). Comments in \[4\] and the labels in \[6\]
//!    suggest all low beams first and then all high beams ([U-3655]).
//! 6. **Undriven pins.** \[4\] returns 0 for TH and D0 when nothing drives them. This model leaves
//!    them open, so the port pulls them up like every other undriven pin. TR and TL during the ID
//!    are “don't care” in \[5\]; this model drives them low, as \[4\] does ([U-3655]).
//! 7. **3-button pad.** Ordinary games see a 3-button pad: official, \[1\] p. 12. The notes \[5\]
//!    give the selection rule used here: the ring speaks the sixteen-sensor protocol while the
//!    console drives D0, and is a pad while D0 is an input (Control `$40`) (`single-source`). The
//!    real condition may involve timing ([U-3656]).
//!
//!```text
//! Pad input             | Panels, either beam unless noted
//! Up, Right, Down, Left | 1, 3, 5, 7
//! A                     | 4 or 6
//! B                     | 2, or the low beam of 3 or 7
//! C                     | 8
//! Start                 | 4 and 6 together
//!```
//!
//!    Low beams also give rapid fire on some panels (\[2\] p. 5, `official`), whose rate is
//!    unknown. This model holds the button instead ([U-3656]).
//! 8. **Command write.** The demonstration ROM also sends a 4-bit command by driving D2–TR with
//!    Control `$7D`. It seems to set the boundary between low and high beams. \[6\]
//!    (`single-source`, not confirmed on a unit). Here the handshake completes and the command has
//!    no effect ([U-3657]).
//!
//! # Known unknowns
//!
//! - [U-3655] — sensor order, acknowledge delay, sampling point and undriven levels.
//! - [U-3656] — what selects the 3-button mode, and its rapid-fire rate.
//! - [U-3657] — whether retail units accept the command write, and what it does.
//!
//! # References
//!
//! 1. Sega, [Activator Instruction Guide](https://web.archive.org/web/2018id_/http://www.segakore.fr/media/segakore/downloads/systemes/activator_instruction_guide_u.pdf), 1993.
//! 2. Sega, [Activator Game Guide](https://web.archive.org/web/20190209112233id_/http://www.segakore.fr/media/segakore/downloads/systemes/activator_game_guide_u.pdf), 1993.
//! 3. Sega, [Eternal Champions manual](https://dn720005.ca.archive.org/0/items/sega-genesis-mini-game-manuals/ETERNAL_CHAMPIONS_text.pdf), pp. 12–13.
//! 4. `Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/input_hw/activator.c`, with the sensor definitions in `core/input_hw/input.h:118-134`.
//! 5. Eke-Eke, [Activator protocol notes](https://web.archive.org/web/20190209112233id_/https://bitbucket.org/eke/genesis-plus-gx/issues/157/activator-support), 2011, comments 3 and 12. Same author as reference 4.
//! 6. Sik, [notes from a disassembly of the Activator Command Demo ROM](https://gendev.spritesmind.net/forum/viewtopic.php?t=2949), 2018.
//!
//! [U-3655]: ../../../docs/unknowns/U-3655-md-activator-wire-details.md
//! [U-3656]: ../../../docs/unknowns/U-3656-md-activator-pad-mode.md
//! [U-3657]: ../../../docs/unknowns/U-3657-md-activator-command-write.md
use top_state::pod_struct;

use crate::{TH, buttons, nibble::Pins, pad::Pad};

const CLOCK: u8 = 1;
const ACK: u8 = 1 << 1;
const DATA: u8 = 0x3c;
const ID: u8 = 1 << 2;
const LAST_GROUP: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Activator {
    /// Broken beams, numbered as in the header.
    pub(crate) sensors: u16,
    /// 0 is the ID, 1 to 4 the sensor groups.
    position: u8,
    clock: bool,
}

pod_struct!(Activator { 1 => sensors: u16, 2 => position: u8 => 0..5, 3 => clock: bool });

impl Activator {
    pub(crate) const fn power() -> Self {
        Self {
            sensors: 0,
            position: 0,
            clock: false,
        }
    }

    /// Follow the console's TH and D0. `th_edge` tells that TH changed.
    pub(crate) fn drive(&mut self, th_edge: bool, console: Pins) {
        let clock = if console.mask & CLOCK == 0 {
            self.clock
        } else {
            console.high & CLOCK != 0
        };
        if th_edge {
            self.position = 0;
        } else if clock != self.clock {
            self.position = (self.position + 1).min(LAST_GROUP);
        }
        self.clock = clock;
    }

    pub(crate) fn pins(self, console: Pins) -> Pins {
        if console.mask & CLOCK == 0 {
            let pad = Pad::power(false, self.pad_buttons());
            return Pins::new(0x3f, pad.parallel_with_th(console.level(TH)));
        }
        let data = match self.position {
            0 => ID,
            group => {
                let [nibble, _] = (!self.sensors >> (4 * (group - 1))).to_le_bytes();
                (nibble & 0x0f) << 2
            }
        };
        Pins::new(DATA | ACK, data | if self.clock { ACK } else { 0 })
    }

    /// The 3-button pad the ring stands for (header note 7).
    fn pad_buttons(self) -> u16 {
        let beams = |number: u8| (self.sensors >> (2 * (number - 1))) & 3;
        let low = |number| beams(number) & 1 != 0;
        let panel = |number| beams(number) != 0;
        [
            (buttons::UP, panel(1)),
            (buttons::RIGHT, panel(3)),
            (buttons::DOWN, panel(5)),
            (buttons::LEFT, panel(7)),
            (buttons::A, panel(4) || panel(6)),
            (buttons::B, panel(2) || low(3) || low(7)),
            (buttons::C, panel(8)),
            (buttons::START, panel(4) && panel(6)),
        ]
        .into_iter()
        .filter(|&(_, held)| held)
        .fold(0, |mask, (button, _)| mask | button)
    }
}
