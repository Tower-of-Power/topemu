// SPDX-License-Identifier: MPL-2.0
//! Timestamped controller changes at the two jacks (ADR-0039 §§2–3).
//!
//! A change takes effect at its tick, after the analogue levels before it
//! have been integrated. The jacks and the pending changes are saved
//! together, and the saved chips must hold the pins that the jacks drive.

use top_a8::controller::{ControllerChange, ControllerDevice, ControllerPort, PotDrive};
use top_gtia::{Gtia, State as GtiaState};
use top_pokey::{Pokey, PokeyState, PotInput};
use top_state::{Pod, StateError, Stateful};

use crate::{
    InputError, Machine, VideoStandard,
    machine::{MAX_CUT, gtia_config},
};

pub(super) const CAPACITY: u16 = 64;

/// TRIG0 and GRACTL in the GTIA register file.
const TRIG0: u16 = 0x10;
const GRACTL: u16 = 0x1d;

/// A change admitted at an A8-local timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerInput {
    /// Zero-based jack, 0 or 1 on the XEGS.
    pub port: u8,
    pub change: ControllerChange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Stamped {
    #[id(1)]
    tick: u64,
    #[id(2)]
    #[range(0..2)]
    port: u8,
    #[id(3)]
    change: ControllerChange,
}

impl Stamped {
    const EMPTY: Self = Self {
        tick: u64::MAX,
        port: 0,
        change: ControllerChange::NONE,
    };
}

/// The two jacks and the changes still to reach them.
#[derive(Clone, Copy, Pod)]
pub(super) struct Controllers {
    #[id(1)]
    jacks: [ControllerPort; 2],
    #[id(2)]
    queue: [Stamped; CAPACITY as usize],
    #[id(3)]
    len: u16,
}

impl Controllers {
    pub(super) const COLD: Self = Self {
        jacks: [ControllerPort::EMPTY; 2],
        queue: [Stamped::EMPTY; CAPACITY as usize],
        len: 0,
    };

    pub(super) fn fit_boot_ports(&mut self, ports: [top_a8::controller::ControllerKind; 2]) {
        self.jacks = ports.map(ControllerPort::fitted);
    }

    /// The jacks as a power cycle finds them: the same devices are plugged
    /// in and held, and no change is pending.
    pub(super) const fn cold_boot(&self) -> Self {
        Self {
            jacks: self.jacks,
            ..Self::COLD
        }
    }

    /// Equal ticks keep admission order.
    pub(super) fn insert(&mut self, tick: u64, input: ControllerInput) -> Result<(), InputError> {
        if usize::from(input.port) >= self.jacks.len() {
            return Err(InputError::Port);
        }
        let len = usize::from(self.len);
        if len == self.queue.len() {
            return Err(InputError::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = Stamped {
            tick,
            port: input.port,
            change: input.change,
        };
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub(super) const fn next(&self) -> u64 {
        // The vacant slots carry u64::MAX, outside the admitted clock range.
        self.queue[0].tick
    }

    /// Apply the earliest pending change.
    fn step(&mut self) {
        let len = usize::from(self.len);
        let Stamped { port, change, .. } = self.queue[0];
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = Stamped::EMPTY;
        self.len -= 1;
        self.jacks[usize::from(port)].apply(change);
    }

    pub(super) fn devices(&self) -> [ControllerDevice; 2] {
        self.jacks.map(ControllerPort::device)
    }

    pub(super) fn validate(&self) -> Result<(), StateError> {
        for jack in self.jacks {
            jack.validate()?;
        }
        let (used, padding) = self
            .queue
            .split_at_checked(usize::from(self.len))
            .ok_or(StateError::InvalidScalar)?;
        for item in used {
            item.change.validate()?;
        }
        if used
            .iter()
            .all(|item| item.tick <= MAX_CUT && item.port < 2)
            && used.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
            && padding.iter().all(|item| *item == Stamped::EMPTY)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Whether every pending change is still ahead of an exclusive cut.
    pub(super) const fn valid_at(&self, cut: u64) -> bool {
        self.len == 0 || self.queue[0].tick >= cut
    }

    /// Whether the saved POKEY and GTIA hold the pins these jacks drive.
    /// Both states must already have passed their chip validation.
    pub(super) fn drives(
        &self,
        standard: VideoStandard,
        pokey: &PokeyState,
        gtia: &GtiaState,
    ) -> bool {
        let devices = self.devices();

        // Driving the same inputs again leaves a consistent POKEY unchanged.
        let mut chip = Pokey::new();
        chip.load_scalars(pokey);
        chip.set_pot_inputs(pot_inputs(devices));
        let mut driven = PokeyState::default();
        chip.save_scalars(&mut driven);

        // With latching off TRIGn reads the line. A latch can only be low
        // while or after its line was low, so it never exceeds the line.
        let mut chip = Gtia::power_on(gtia_config(standard));
        chip.load_scalars(gtia);
        let seen = [chip.read(TRIG0), chip.read(TRIG0 + 1)];
        let _ = chip.write(0, GRACTL, 0);
        let lines = [chip.read(TRIG0), chip.read(TRIG0 + 1)];

        driven == *pokey
            && lines == devices.map(|device| u8::from(device.trigger_level()))
            && seen[0] <= lines[0]
            && seen[1] <= lines[1]
    }
}

/// The eight POT comparators. The XEGS carries POT0–3 to its jacks and
/// grounds the rest.
pub(super) fn pot_inputs(ports: [ControllerDevice; 2]) -> [PotInput; 8] {
    let mut inputs = [PotInput::Grounded; 8];
    for (port, device) in ports.iter().enumerate() {
        let drives = device.pot_drives().map(|drive| match drive {
            PotDrive::Open => PotInput::Open,
            PotDrive::Position(position) => PotInput::from_position(position),
        });
        inputs[port * 2..port * 2 + 2].copy_from_slice(&drives);
    }
    inputs
}

impl Machine {
    /// Apply one due change. Return whether a POT drive changed.
    pub(super) fn apply_controller(&mut self) -> bool {
        let pots = self.ports.map(ControllerDevice::pot_drives);
        self.controllers.step();
        self.ports = self.controllers.devices();
        self.publish_triggers();
        pots != self.ports.map(ControllerDevice::pot_drives)
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use top_a8::controller::{ControllerKind, Joystick, Paddle};
    use top_time::Time;

    use super::*;
    use crate::{Config, RomImages, Scalars};

    fn machine() -> Machine {
        Machine::new(
            Config::default(),
            RomImages {
                os: Some(vec![0; 0x4000].into()),
                ..RomImages::default()
            },
        )
        .unwrap()
    }

    fn change(machine: &mut Machine, port: u8, change: ControllerChange) {
        machine
            .controllers
            .insert(0, ControllerInput { port, change })
            .unwrap();
        if machine.apply_controller() {
            machine.drive_pots();
        }
    }

    fn held() -> Joystick {
        let mut stick = Joystick::default();
        stick.set_trigger(true);
        stick
    }

    fn check(machine: &Machine, scalars: &Scalars) -> Result<(), StateError> {
        Machine::validate_cut(scalars, machine.config(), Time::md(0))
    }

    #[test]
    fn held_devices_and_pending_changes_are_accepted() {
        let mut machine = machine();
        // Latch the triggers, then press and release one.
        let _ = machine.gtia.write(0, GRACTL, 4);
        change(
            &mut machine,
            0,
            ControllerChange::attach(ControllerKind::Joystick),
        );
        change(&mut machine, 0, ControllerChange::joystick(held()));
        change(
            &mut machine,
            0,
            ControllerChange::joystick(Joystick::default()),
        );
        change(
            &mut machine,
            1,
            ControllerChange::attach(ControllerKind::Paddles),
        );
        assert_eq!(machine.gtia.read(TRIG0), 0);
        let pending = ControllerInput {
            port: 1,
            change: ControllerChange::paddles(
                [Paddle {
                    position: 40,
                    pressed: true,
                }; 2],
            ),
        };
        machine.controllers.insert(10, pending).unwrap();
        check(&machine, &machine.scalars()).unwrap();
    }

    #[test]
    fn jacks_and_chips_that_disagree_are_refused() {
        let mut machine = machine();
        let cold = machine.scalars();
        check(&machine, &cold).unwrap();

        // A trigger held in the jack but not at GTIA.
        change(
            &mut machine,
            0,
            ControllerChange::attach(ControllerKind::Joystick),
        );
        change(&mut machine, 0, ControllerChange::joystick(held()));
        let pressed = machine.scalars();
        check(&machine, &pressed).unwrap();
        let mut hostile = pressed;
        hostile.gtia = cold.gtia;
        assert!(check(&machine, &hostile).is_err());
        let mut hostile = cold;
        hostile.gtia = pressed.gtia;
        assert!(check(&machine, &hostile).is_err());

        // Paddles whose lines POKEY does not see, and the reverse.
        change(
            &mut machine,
            0,
            ControllerChange::attach(ControllerKind::Paddles),
        );
        let fitted = machine.scalars();
        check(&machine, &fitted).unwrap();
        let mut hostile = fitted;
        hostile.pokey = cold.pokey;
        assert!(check(&machine, &hostile).is_err());
        let mut hostile = cold;
        hostile.pokey = fitted.pokey;
        assert!(check(&machine, &hostile).is_err());
    }

    #[test]
    fn a_damaged_queue_is_refused() {
        let attach = ControllerChange::attach(ControllerKind::Joystick);
        let input = ControllerInput {
            port: 0,
            change: attach,
        };
        let mut good = Controllers::COLD;
        good.insert(20, input).unwrap();
        good.insert(30, input).unwrap();
        good.validate().unwrap();
        assert!(good.valid_at(20));
        assert!(!good.valid_at(21));

        let mut long = good;
        long.len = CAPACITY + 1;
        let mut short = good;
        short.len = 1;
        let mut unsorted = good;
        unsorted.queue[0].tick = 31;
        let mut beyond = good;
        beyond.queue[1].tick = MAX_CUT + 1;
        let mut no_jack = good;
        no_jack.queue[0].port = 2;
        let mut no_change = good;
        no_change.queue[0].change = ControllerChange::NONE;
        for hostile in [long, short, unsorted, beyond, no_jack, no_change] {
            assert!(hostile.validate().is_err());
        }
    }
}
