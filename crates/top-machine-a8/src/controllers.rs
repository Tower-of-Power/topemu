// SPDX-License-Identifier: MPL-2.0
//! Timestamped controller changes at the two jacks (ADR-0039 §§2–3).
//!
//! A change takes effect at its tick, after the analogue levels before it
//! have been integrated. The jacks and the pending changes are saved
//! together, and the saved chips must hold the pins that the jacks drive.
//!
//! A light gun also watches the picture (controller peripherals §2). GTIA
//! settles its colors in batches, so the board asks the arbiter for a pin
//! deadline shortly after the last pixel of each aperture row. The batch
//! before the deadline carries that pixel, and the calibrated sensor edge
//! is always later. A sensor edge is a deadline of its own. It moves `TRIGn`,
//! and latches the ANTIC pen position when it pulls the shared line low.

use top_a8::{
    controller::{ControllerChange, ControllerDevice, ControllerKind, ControllerPort, PotDrive},
    controller_peripherals::xg1::{SensorClock, Xg1Sensor},
};
use top_bus::av::PixelCode;
use top_gtia::{ColourClock, Gtia, State as GtiaState};
use top_pokey::{Pokey, PokeyState, PotInput};
use top_state::{Pod, StateError, Stateful};

use crate::{
    InputError, Machine, VideoStandard,
    machine::{COLOUR_TICKS, LINE_TICKS, MAX_CUT, SLOT_TICKS, gtia_config},
    video,
};

pub(super) const CAPACITY: u16 = 64;

/// Color clocks from the aimed one to its row's deadline. GTIA can hold a
/// color for one clock and the board holds the last one for another.
const SETTLE_CLOCKS: u64 = 4;
/// The aperture rows, counted down from the aimed scanline.
const APERTURE: core::ops::RangeInclusive<u64> = 2..=4;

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
    /// Optical state of the light gun on each jack, idle for other devices.
    #[id(4)]
    sensors: [Xg1Sensor; 2],
}

impl Controllers {
    pub(super) const COLD: Self = Self {
        jacks: [ControllerPort::EMPTY; 2],
        queue: [Stamped::EMPTY; CAPACITY as usize],
        len: 0,
        sensors: [Xg1Sensor::IDLE; 2],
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
        self.apply(ControllerInput { port, change });
    }

    pub(super) fn apply(&mut self, ControllerInput { port, change }: ControllerInput) {
        let jack = &mut self.jacks[usize::from(port)];
        let sensor = &mut self.sensors[usize::from(port)];
        let aim = jack.gun_aim();
        jack.apply(change);
        if change.swaps() {
            *sensor = Xg1Sensor::IDLE;
        } else if jack.gun_aim() != aim {
            sensor.retarget();
        }
    }

    pub(super) fn devices(&self) -> [ControllerDevice; 2] {
        core::array::from_fn(|port| match self.jacks[port].device() {
            ControllerDevice::Xg1(mut gun) => {
                gun.sensor = self.sensors[port];
                ControllerDevice::Xg1(gun)
            }
            device => device,
        })
    }

    /// Let each light gun look for a bright spot in a new field.
    pub(super) fn begin_field(&mut self) {
        for sensor in &mut self.sensors {
            sensor.begin_field();
        }
    }

    /// Whether any light gun pulls the line shared with the ANTIC pen input.
    fn pen_low(&self) -> bool {
        self.sensors.iter().any(|sensor| sensor.low())
    }

    /// Show the light guns consecutive color clocks of one line.
    fn sense(&mut self, line_start: u64, scanline: u16, first: u8, words: &[PixelCode]) {
        for (jack, sensor) in self.jacks.iter().zip(&mut self.sensors) {
            let Some(aim) = jack.gun_aim() else {
                continue;
            };
            for x in [aim[0] - 1, aim[0]] {
                let Some(&PixelCode(code)) = x
                    .checked_sub(first)
                    .and_then(|index| words.get(usize::from(index)))
                else {
                    continue;
                };
                // GTIA still holds this color. It arrives with a later clock.
                if code == 0 {
                    continue;
                }
                let [low, high, ..] = code.to_le_bytes();
                let at = SensorClock {
                    line_start,
                    scanline,
                    x,
                };
                sensor.observe(aim, at, [low & 15, low >> 4], high & 15);
            }
        }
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
        for (jack, sensor) in self.jacks.iter().zip(self.sensors) {
            sensor.validate()?;
            if jack.kind() != ControllerKind::LightGun && sensor != Xg1Sensor::IDLE {
                return Err(StateError::InvalidScalar);
            }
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

    /// Whether every pending change and sensor edge is still ahead of an
    /// exclusive cut. A sensor edge is never more than two lines away.
    pub(super) fn valid_at(&self, cut: u64) -> bool {
        (self.len == 0 || self.queue[0].tick >= cut)
            && self
                .sensors
                .iter()
                .filter_map(|sensor| sensor.next_deadline())
                .all(|edge| {
                    edge.checked_mul(COLOUR_TICKS)
                        .is_some_and(|at| (cut..=cut.saturating_add(2 * LINE_TICKS)).contains(&at))
                })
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
    /// Find the first light gun deadline at or after `from`, on the color
    /// clock grid. Call at the end of the state change that moves it.
    pub(super) fn schedule_guns(&mut self, from: u64) {
        let beam = self.antic.beam();
        let half = u64::from(self.bus.next_half % SLOT_TICKS != 0);
        let origin = self.bus.next_half - (2 * u64::from(beam.cycle) + half) * COLOUR_TICKS;
        let field = self.profile().video().field_ticks();
        let lines = field / LINE_TICKS;
        let mut next = u64::MAX;
        for (jack, sensor) in self.controllers.jacks.iter().zip(&self.controllers.sensors) {
            if let Some(edge) = sensor.next_deadline() {
                next = next.min(edge.saturating_mul(COLOUR_TICKS));
            }
            let Some([x, y]) = jack.gun_aim() else {
                continue;
            };
            for row in APERTURE {
                let ahead = (u64::from(y) + row + lines - u64::from(beam.line)) % lines;
                let clocks = u64::from(x) + SETTLE_CLOCKS;
                let at = origin.saturating_add(ahead * LINE_TICKS + clocks * COLOUR_TICKS);
                next = next.min(if at < from {
                    at.saturating_add(field)
                } else {
                    at
                });
            }
        }
        self.gun_edge = next;
    }

    /// Serve a due light gun deadline before the bus samples its pins.
    pub(super) fn service_guns(&mut self, at: u64) {
        let before = self.controllers.pen_low();
        for sensor in &mut self.controllers.sensors {
            sensor.advance_to(at / COLOUR_TICKS);
        }
        self.ports = self.controllers.devices();
        self.publish_triggers();
        if !before && self.controllers.pen_low() {
            self.antic.light_pen(at % SLOT_TICKS != 0);
        }
        self.schedule_guns(at + 1);
    }

    /// Show the light guns the colors that GTIA resolved, before the board
    /// replaces the one it was still holding.
    #[inline]
    pub(super) fn sense_light(
        &mut self,
        line_start: u64,
        scanline: u16,
        first: u8,
        words: &[PixelCode],
        held: Option<ColourClock>,
    ) {
        if self.gun_edge == u64::MAX {
            return;
        }
        if let Some(held) = held
            && let Some((start, line)) = self.output.video.held_line()
        {
            self.controllers
                .sense(start / COLOUR_TICKS, line, held.x, &[video::pack(held)]);
        }
        self.controllers
            .sense(line_start / COLOUR_TICKS, scanline, first, words);
    }

    /// Apply one due change. Return whether a POT drive changed.
    pub(super) fn apply_controller(&mut self) -> bool {
        let pots = self.ports.map(ControllerDevice::pot_drives);
        self.controllers.step();
        self.publish_controllers();
        pots != self.ports.map(ControllerDevice::pot_drives)
    }

    pub(super) fn publish_controllers(&mut self) {
        self.ports = self.controllers.devices();
        self.publish_triggers();
        self.schedule_guns(self.bus.next_half);
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec;
    use top_a8::{
        controller::{Joystick, Paddle},
        controller_peripherals::xg1::Xg1Levels,
    };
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
    fn a_light_gun_deadline_follows_its_aim_and_ends_with_the_gun() {
        let mut machine = machine();
        assert_eq!(machine.gun_edge, u64::MAX);
        change(
            &mut machine,
            1,
            ControllerChange::attach(ControllerKind::LightGun),
        );
        assert_eq!(machine.gun_edge, u64::MAX, "it points away at first");
        let levels = Xg1Levels::new(Some([128, 100]), true).unwrap();
        change(&mut machine, 1, ControllerChange::light_gun(levels));

        let standard = machine.profile().video();
        let lines = standard.field_ticks() / LINE_TICKS;
        let ahead = (102 + lines - u64::from(machine.beam().line)) % lines;
        let first = ahead * LINE_TICKS + 132 * COLOUR_TICKS;
        assert_eq!(machine.gun_edge, first);
        for deadline in [
            first + LINE_TICKS,
            first + 2 * LINE_TICKS,
            first + standard.field_ticks(),
        ] {
            machine.schedule_guns(machine.gun_edge + 1);
            assert_eq!(machine.gun_edge, deadline);
        }
        check(&machine, &machine.scalars()).unwrap();

        change(
            &mut machine,
            1,
            ControllerChange::attach(ControllerKind::Joystick),
        );
        assert_eq!(machine.gun_edge, u64::MAX);
    }

    #[test]
    fn a_sensor_without_its_gun_or_out_of_reach_is_refused() {
        let mut sensor = Xg1Sensor::IDLE;
        for (x, luma) in [(127, [0, 15]), (128, [15, 15])] {
            let at = SensorClock {
                line_start: 0,
                scanline: 102,
                x,
            };
            sensor.observe([128, 100], at, luma, 1);
        }
        let edge = 171 * COLOUR_TICKS;
        assert_eq!(sensor.next_deadline(), Some(171));

        let mut jacks = Controllers::COLD;
        jacks.sensors[0] = sensor;
        assert!(jacks.validate().is_err());
        jacks.fit_boot_ports([ControllerKind::LightGun, ControllerKind::Empty]);
        jacks.validate().unwrap();
        assert!(jacks.valid_at(edge));
        assert!(!jacks.valid_at(edge + 1));
        jacks.sensors[0].advance_to(171);
        assert!(jacks.pen_low());
        assert!(jacks.valid_at(edge + 1));
        assert!(!jacks.valid_at(edge + 34 * COLOUR_TICKS + 1));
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
