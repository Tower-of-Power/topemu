// SPDX-License-Identifier: MPL-2.0
//! Which host controller vibrates for each motor of the machine (ADR-0065 §8).

use top_host_api::{DevicePath, Level, RumbleMotor};

use super::{Control, Declares, Input};

/// The strength of the motors of each host controller, by its slot.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HostRumble(pub [[u16; 2]; Self::SLOTS]);

impl HostRumble {
    /// As many as the seats that one session can have.
    pub const SLOTS: usize = 8;

    /// The strongest level of a motor wins.
    fn raise(&mut self, slot: u8, motor: RumbleMotor, strength: u16) {
        if let Some(motors) = self.0.get_mut(usize::from(slot)) {
            let held = &mut motors[motor as usize];
            *held = strength.max(*held);
        }
    }

    /// The same levels on the controllers of a bench: each route is a host
    /// player and the slot that the seat knows that player by.
    pub(crate) fn routed(&self, routes: impl IntoIterator<Item = (usize, u8)>) -> Self {
        let mut host = Self::default();
        for (player, slot) in routes {
            let (Some(to), Some(from)) = (host.0.get_mut(player), self.0.get(usize::from(slot)))
            else {
                continue;
            };
            for (to, &from) in to.iter_mut().zip(from) {
                *to = from.max(*to);
            }
        }
        host
    }
}

/// A share of `strength`, in percent.
#[must_use]
pub fn scaled(strength: u16, percent: u8) -> u16 {
    let share = u32::from(strength) * u32::from(percent) / 100;
    u16::try_from(share).unwrap_or(u16::MAX)
}

impl Input {
    /// The levels of the session on the controllers that play its devices.
    pub(crate) fn rumble(&self, levels: &[Level]) -> HostRumble {
        let mut host = HostRumble::default();
        for level in levels {
            if let Level::Rumble {
                at,
                motor,
                strength,
            } = *level
                && let Some(slot) = self.controller(at)
            {
                host.raise(slot, motor, scaled(strength, self.declared.vibration(at)));
            }
        }
        host
    }

    /// The controller that plays the device at `at`, or the one that holds it.
    /// It is the first one that the bindings name.
    fn controller(&self, at: DevicePath) -> Option<u8> {
        let older = self.declares == Declares::Mixed && !self.declared.holds(at.port);
        if !self.declared.is_empty() && !older {
            return self.declared.controller(at);
        }
        let rows: Vec<(u32, u8)> = if let Some((_, rows)) = &self.seat_bindings {
            rows.iter()
                .filter_map(|row| Some((row.seat.into(), row.control.slot()?)))
                .collect()
        } else {
            self.active_pads
                .as_ref()
                .map_or(&self.bindings, |(_, rows)| rows)
                .iter()
                .filter_map(|row| Some((row.port as u32, row.control.slot()?)))
                .collect()
        };
        rows.iter()
            .find(|&&(port, _)| port == at.port)
            .map(|&(_, slot)| slot)
            // The first player on the keyboard feels it in a controller that
            // nobody else plays with.
            .or_else(|| (at.port == 0 && rows.iter().all(|&(_, slot)| slot != 0)).then_some(0))
    }
}

impl Control {
    /// The host controller that has this control.
    pub(crate) const fn slot(self) -> Option<u8> {
        match self {
            Self::Gamepad(slot, _) => Some(slot),
            Self::Key(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{Binding, Button, ControlChange, InputProvider, Port, SeatBinding},
        *,
    };

    struct Nobody;

    impl InputProvider for Nobody {
        fn poll(&mut self, _: u64, _: &mut dyn FnMut(ControlChange)) {}
    }

    const fn level(port: u32, motor: RumbleMotor, strength: u16) -> Level {
        Level::Rumble {
            at: DevicePath::port(port),
            motor,
            strength,
        }
    }

    const LINKED: [Level; 2] = [
        level(0, RumbleMotor::Strong, 100),
        level(1, RumbleMotor::Strong, 200),
    ];

    fn felt(input: &Input, levels: &[Level]) -> Vec<(usize, [u16; 2])> {
        let found = input.rumble(levels).0.into_iter().enumerate();
        found.filter(|&(_, motors)| motors != [0; 2]).collect()
    }

    fn row(slot: u8, port: Port) -> Binding {
        Binding::new(Control::Gamepad(slot, Button::A), port, Button::A)
    }

    #[test]
    fn each_port_vibrates_the_controller_it_is_played_with() {
        let key = Binding::new(Control::Key(4), Port::One, Button::A);
        let input = Input::new(
            Nobody,
            vec![key.clone(), row(2, Port::One), row(1, Port::Two)],
        );
        assert_eq!(felt(&input, &LINKED), [(1, [200, 0]), (2, [100, 0])]);
        // One controller for both feels the stronger one of each motor.
        let shared = Input::new(Nobody, vec![row(0, Port::One), row(0, Port::Two)]);
        let both = [LINKED[0], LINKED[1], level(0, RumbleMotor::Weak, 7)];
        assert_eq!(felt(&shared, &both), [(0, [200, 7])]);
        // A keyboard player takes the first controller only while it is free.
        let free = Input::new(Nobody, vec![key.clone(), row(1, Port::Two)]);
        assert_eq!(felt(&free, &LINKED), [(0, [100, 0]), (1, [200, 0])]);
        let taken = Input::new(Nobody, vec![key, row(0, Port::Two)]);
        assert_eq!(felt(&taken, &LINKED), [(0, [200, 0])]);
        // A second player without a controller feels nothing.
        let alone = Input::new(Nobody, vec![row(0, Port::One)]);
        assert_eq!(felt(&alone, &LINKED), [(0, [100, 0])]);
    }

    #[test]
    fn a_seat_vibrates_the_controller_of_its_player() {
        let seats = [(5, 0), (3, 3)]
            .map(|(slot, seat)| {
                SeatBinding::new(Control::Gamepad(slot, Button::A), seat, Button::A)
            })
            .to_vec();
        let input = Input::new(Nobody, Vec::new()).with_seat_bindings(4, seats);
        let levels = [LINKED[0], level(3, RumbleMotor::Strong, 9)];
        assert_eq!(felt(&input, &levels), [(3, [9, 0]), (5, [100, 0])]);
    }

    #[test]
    fn a_bench_gives_the_levels_to_the_players_of_the_seat() {
        let mut seat = HostRumble::default();
        seat.0[0] = [100, 1];
        seat.0[1] = [200, 0];
        let mut swapped = HostRumble::default();
        swapped.0[1] = [100, 1];
        swapped.0[0] = [200, 0];
        assert_eq!(seat.routed([(1, 0), (0, 1)]), swapped);
        assert_eq!(seat.routed([]), HostRumble::default());
        assert_eq!(seat.routed([(99, 0), (0, 99)]), HostRumble::default());
    }
}
