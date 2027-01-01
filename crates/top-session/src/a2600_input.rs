// SPDX-License-Identifier: MPL-2.0
//! Host event adapter for the native Atari 2600 board (ADR-0020).
use top_core::{
    SubmitError, System,
    a2600::{A2600, A2600Ext, Controller, Input, TapeKey},
};
use top_host_api::{EventError, GunInput, HostEvent, HostEventKind, ResetKind, TapeKey as DeckKey};

/// Stamp an Atari controller or console event at its supplied tick, or the
/// current cut when the host omitted a timestamp. Pad buttons use libretro
/// B and the four direction bits. Extra trigger levels use `AtariJoypadExtra`.
/// `Trackball` feeds the Trak-Ball and both mouse types: positive X is right,
/// positive Y is down, and any pressed button holds the pin-6 fire line. The
/// host sends each encoder count at the tick where it happened. `Gun` aims the
/// XG-1: `x` is the colour clock of the picture and `y` the raster of the
/// field, both from 0, and bit 0 of `buttons` is the trigger.
///
/// # Errors
/// Returns the admission error for an unsupported, invalid, past or full event.
pub fn submit_a2600_input(system: &mut System<A2600>, event: &HostEvent) -> Result<(), EventError> {
    let port = |p| u8::try_from(p).map_err(|_| EventError::Unsupported);
    let input = match event.kind {
        HostEventKind::Pad { port: p, buttons } => Input::Joypad {
            port: port(p)?,
            directions: buttons.to_le_bytes()[0] >> 4,
            fire: buttons & 1 != 0,
            extra: [false; 2],
        },
        HostEventKind::AtariJoypadExtra {
            port: p,
            directions,
            fire,
            extra,
        } => Input::Joypad {
            port: port(p)?,
            directions,
            fire,
            extra,
        },
        HostEventKind::AtariPaddles {
            port: p,
            resistance,
            fire,
        } => Input::Paddles {
            port: port(p)?,
            resistance,
            fire,
        },
        HostEventKind::AtariDriving {
            port: p,
            steps,
            fire,
        } => Input::Driving {
            port: port(p)?,
            steps,
            fire,
        },
        HostEventKind::AtariKeypad { port: p, rows } => Input::Keypad {
            port: port(p)?,
            rows,
        },
        HostEventKind::Trackball { port: p, input } => Input::Pointer {
            port: port(p)?,
            dx: input.delta[0],
            dy: input.delta[1],
            fire: input.buttons != 0,
        },
        HostEventKind::Gun {
            port: p,
            secondary: false,
            input,
        } if input.buttons & !1 == 0 => gun(port(p)?, input),
        HostEventKind::AtariMindLink { port: p, word } => Input::MindLink {
            port: port(p)?,
            word,
        },
        HostEventKind::AtariCompuMateKey { column, row, down } => {
            Input::CompuMateKey { column, row, down }
        }
        HostEventKind::AtariCompuMateModifiers { function, shift } => {
            Input::CompuMateModifiers { function, shift }
        }
        HostEventKind::AtariAttach { port: p, device } => Input::Attach {
            port: port(p)?,
            controller: Controller::from_code(device).ok_or(EventError::Unsupported)?,
        },
        HostEventKind::AtariSwitches {
            reset,
            select,
            color,
            difficulty_a,
        } => Input::Switches {
            reset,
            select,
            colour: color,
            difficulty_a,
        },
        HostEventKind::AtariTape(key) => Input::Tape(match key {
            DeckKey::Play => TapeKey::Play,
            DeckKey::Stop => TapeKey::Stop,
            DeckKey::Rewind => TapeKey::Rewind,
            DeckKey::Cue(load) => {
                TapeKey::Cue(u8::try_from(load).map_err(|_| EventError::Unsupported)?)
            }
        }),
        HostEventKind::Reset(ResetKind::PowerOn) => Input::PowerOn,
        _ => return Err(EventError::Unsupported),
    };
    system
        .a2600_submit_input(event.at.unwrap_or_else(|| system.cut()), input)
        .map_err(|err| match err {
            SubmitError::Invalid => EventError::Unsupported,
            SubmitError::Past => EventError::Past,
            SubmitError::Full => EventError::Full,
        })
}

/// The board takes no place from a gun that points away from the screen.
fn gun(port: u8, input: GunInput) -> Input {
    let (x, y) = if input.offscreen {
        (0, 0)
    } else {
        (input.x, input.y)
    };
    Input::Gun {
        port,
        x,
        y,
        offscreen: input.offscreen,
        trigger: input.buttons != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{
        Play, RunOutcome, Time,
        a2600::{Config, Controller},
    };
    use top_host_api::TrackballInput;

    #[test]
    fn a2600_host_attach_swaps_the_jack_at_its_tick_without_a_restart() {
        let mut machine = System::a2600_power_on(
            Config::default(),
            vec![0x02; 4096].into_boxed_slice(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let send = |machine: &mut System<A2600>, at, kind| {
            submit_a2600_input(
                machine,
                &HostEvent {
                    at: Some(Time::md(at)),
                    kind,
                },
            )
        };
        send(
            &mut machine,
            20,
            HostEventKind::AtariAttach { port: 0, device: 3 },
        )
        .unwrap();
        send(
            &mut machine,
            20,
            HostEventKind::AtariDriving {
                port: 0,
                steps: 1,
                fire: true,
            },
        )
        .unwrap();
        // A code with no device, an unknown port and a sample for a device
        // that is not plugged in at that tick are all refused.
        assert_eq!(
            send(
                &mut machine,
                30,
                HostEventKind::AtariAttach {
                    port: 0,
                    device: 16
                }
            ),
            Err(EventError::Unsupported)
        );
        assert_eq!(
            send(
                &mut machine,
                30,
                HostEventKind::AtariAttach { port: 2, device: 1 }
            ),
            Err(EventError::Unsupported)
        );
        assert_eq!(
            send(
                &mut machine,
                19,
                HostEventKind::AtariDriving {
                    port: 0,
                    steps: 1,
                    fire: false
                }
            ),
            Err(EventError::Unsupported)
        );
        let mut slot = machine.slot();
        assert_eq!(
            machine.run_until(&mut Play, Time::md(20), &mut slot),
            RunOutcome::Reached(Time::md(20))
        );
        assert_eq!(machine.a2600_controllers(), [Controller::Joystick; 2]);
        assert_eq!(
            machine.run_until(&mut Play, Time::md(21), &mut slot),
            RunOutcome::Reached(Time::md(21))
        );
        assert_eq!(
            machine.a2600_controllers(),
            [Controller::Driving, Controller::Joystick]
        );
        assert_eq!(machine.a2600_peek(0x0c) & 0x80, 0);
    }

    #[test]
    fn a2600_host_aims_the_light_gun() {
        let config = Config {
            controllers: [Controller::Joystick, Controller::LightGun],
            ..Config::default()
        };
        let rom = vec![0x02; 4096].into_boxed_slice();
        let mut machine = System::a2600_power_on(config, rom, NonZeroU64::MIN).unwrap();
        let mut send = |port, secondary, x, buttons| {
            let input = GunInput {
                x,
                y: 60,
                offscreen: false,
                buttons,
            };
            submit_a2600_input(
                &mut machine,
                &HostEvent {
                    at: Some(Time::md(5)),
                    kind: HostEventKind::Gun {
                        port,
                        secondary,
                        input,
                    },
                },
            )
        };
        assert_eq!(send(1, false, 80, 1), Ok(()));
        // The stick's jack, a second gun and a second button are refused.
        assert_eq!(send(0, false, 80, 1), Err(EventError::Unsupported));
        assert_eq!(send(1, true, 80, 1), Err(EventError::Unsupported));
        assert_eq!(send(1, false, 80, 2), Err(EventError::Unsupported));
    }

    #[test]
    fn a2600_host_maps_pointer_mindlink_and_compumate_events() {
        let mut machine = System::a2600_power_on(
            Config::default(),
            vec![0x02; 4096].into_boxed_slice(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let send = |machine: &mut System<A2600>, at, kind| {
            submit_a2600_input(
                machine,
                &HostEvent {
                    at: Some(Time::md(at)),
                    kind,
                },
            )
        };
        let motion = HostEventKind::Trackball {
            port: 0,
            input: TrackballInput {
                delta: [1, 0],
                buttons: 2,
            },
        };
        // The joystick in the jack does not take pointer samples.
        assert_eq!(
            send(&mut machine, 5, motion.clone()),
            Err(EventError::Unsupported)
        );
        for (at, kind) in [
            (
                5,
                HostEventKind::AtariAttach {
                    port: 0,
                    device: 10,
                },
            ),
            (6, motion),
            (
                7,
                HostEventKind::AtariAttach {
                    port: 0,
                    device: 14,
                },
            ),
            (
                8,
                HostEventKind::AtariMindLink {
                    port: 0,
                    word: 0x0001,
                },
            ),
            (
                9,
                HostEventKind::AtariAttach {
                    port: 1,
                    device: 13,
                },
            ),
            (
                10,
                HostEventKind::AtariCompuMateKey {
                    column: 9,
                    row: 3,
                    down: true,
                },
            ),
            (
                10,
                HostEventKind::AtariCompuMateModifiers {
                    function: true,
                    shift: false,
                },
            ),
        ] {
            send(&mut machine, at, kind).unwrap();
        }
        let mut slot = machine.slot();
        assert_eq!(
            machine.run_until(&mut Play, Time::md(7), &mut slot),
            RunOutcome::Reached(Time::md(7))
        );
        // Trak-Ball: one count right, fire held.
        assert_eq!(machine.a2600_peek(0x280) >> 4, 0b0110);
        assert_eq!(machine.a2600_peek(0x0c) & 0x80, 0);
        assert_eq!(
            machine.run_until(&mut Play, Time::md(9), &mut slot),
            RunOutcome::Reached(Time::md(9))
        );
        // MindLink: the reload presents bit 0 of the word on pin 4.
        assert_eq!(machine.a2600_peek(0x280) >> 4, 0b1011);
        assert_eq!(
            machine.run_until(&mut Play, Time::md(11), &mut slot),
            RunOutcome::Reached(Time::md(11))
        );
        // Attaching the keyboard at port 1 took both jacks.
        assert_eq!(machine.a2600_controllers(), [Controller::CompuMate; 2]);
    }

    #[test]
    fn a2600_host_event_reaches_the_configured_jack_at_its_tick() {
        let config = Config {
            controllers: [Controller::Joystick, Controller::Driving],
            ..Config::default()
        };
        let mut machine =
            System::a2600_power_on(config, vec![0x02; 4096].into_boxed_slice(), NonZeroU64::MIN)
                .unwrap();
        let event = HostEvent {
            at: Some(Time::md(20)),
            kind: HostEventKind::AtariDriving {
                port: 1,
                steps: -1,
                fire: true,
            },
        };
        submit_a2600_input(&mut machine, &event).unwrap();
        let mut slot = machine.slot();
        assert_eq!(
            machine.run_until(&mut Play, Time::md(20), &mut slot),
            RunOutcome::Reached(Time::md(20))
        );
        assert_eq!(machine.a2600_peek(0x280), 0xff);
        assert_eq!(
            machine.run_until(&mut Play, Time::md(21), &mut slot),
            RunOutcome::Reached(Time::md(21))
        );
        assert_eq!(machine.a2600_peek(0x280), 0xfe);
        assert_eq!(machine.a2600_peek(0x0d) & 0x80, 0);
        assert_eq!(
            submit_a2600_input(&mut machine, &event),
            Err(EventError::Past)
        );
    }
}
