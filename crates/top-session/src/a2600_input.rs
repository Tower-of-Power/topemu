// SPDX-License-Identifier: MPL-2.0
//! Host event adapter for the native Atari 2600 board (ADR-0020).
use top_core::{
    SubmitError, System,
    a2600::{A2600, Input},
};
use top_host_api::{EventError, HostEvent, HostEventKind, ResetKind};

/// Stamp an Atari controller or console event at its supplied tick, or the
/// current cut when the host omitted a timestamp. Pad buttons use libretro
/// B and the four direction bits. Extra trigger levels use `AtariJoypadExtra`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{
        Play, RunOutcome, Time,
        a2600::{Config, Controller},
    };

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
