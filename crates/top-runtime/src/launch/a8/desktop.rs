// SPDX-License-Identifier: MPL-2.0
//! The desktop's XEGS power-on: a cartridge, or the console alone with its
//! built-in game or BASIC.
//!
//! The firmware picks what starts from the console keys: Option disables
//! BASIC, and Select asks for the other built-in program. The sense of Select
//! turns around with the keyboard attached (board note 8 in `top-machine-a8`).
//! The machine powers on with no keyboard and holds the keys for that, and the
//! host owns their release. [`boot_desktop`] attaches the keyboard at the
//! power-on cut, corrects Select for it and queues the releases.

use std::num::NonZeroU64;

use top_content::{AtariResolveError, a8 as cart};
use top_core::a8::{BoardProfile, Boot, ControllerKind, Model, PowerOnError, VideoStandard};
use top_host_api::{CoreSession as _, EventError, HostEvent, HostEventKind, Time, a8};
use top_session::a8::{A8Boot, A8Session};

use super::{Images, LaunchError, boot_identified, resolve_firmware};

/// How long the power-on keeps its console keys closed, so that the firmware
/// has read them.
pub const BOOT_HOLD_FIELDS: u64 = 90;

/// What the console starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Start {
    /// The cartridge in the slot, with the type the player chose, if any.
    Cartridge {
        chosen: Option<u32>,
    },
    BuiltInGame,
    Basic,
}

/// The settings a power-on reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Setup {
    pub pal: bool,
    /// The device ids of [`crate::input::A8_EMPTY`] and its siblings.
    pub ports: [u32; 2],
    /// Whether the keyboard peripheral is attached.
    pub keyboard: bool,
    pub start: Start,
}

const fn controller(device: u32) -> ControllerKind {
    match device {
        crate::input::A8_JOYSTICK => ControllerKind::Joystick,
        crate::input::A8_PADDLES => ControllerKind::Paddles,
        crate::input::A8_LIGHT_GUN => ControllerKind::LightGun,
        _ => ControllerKind::Empty,
    }
}

fn config(setup: Setup) -> Result<A8Boot, LaunchError> {
    let video = if setup.pal {
        VideoStandard::Pal
    } else {
        VideoStandard::Ntsc
    };
    let mut boot = A8Boot {
        ports: setup.ports.map(controller),
        ..A8Boot::default()
    };
    boot.config.profile = BoardProfile::new(Model::Xegs, video, None)
        .map_err(|error| LaunchError::Machine(PowerOnError::Launch(error)))?;
    boot.config.boot = match setup.start {
        Start::Cartridge { .. } => Boot::BasicOff,
        Start::BuiltInGame => Boot::Game,
        Start::Basic => Boot::Basic,
    };
    Ok(boot)
}

/// The console-key and keyboard reports of one power-on, as ticks after it.
fn start_inputs(start: Start, keyboard: bool, release: u64) -> Vec<(u64, a8::Input)> {
    let console = |key, pressed| a8::Input::Console { key, pressed };
    // What the machine holds by itself, with no keyboard attached.
    let option = matches!(start, Start::Cartridge { .. });
    let held_select = start == Start::Basic;
    // What the firmware needs with this keyboard.
    let select = match start {
        Start::Cartridge { .. } => false,
        Start::BuiltInGame => keyboard,
        Start::Basic => !keyboard,
    };
    let mut inputs = Vec::new();
    if keyboard {
        inputs.push((0, a8::Input::KeyboardConnected(true)));
    }
    if select != held_select {
        inputs.push((0, console(a8::ConsoleKey::Select, select)));
    }
    if select {
        inputs.push((release, console(a8::ConsoleKey::Select, false)));
    }
    if option {
        inputs.push((release, console(a8::ConsoleKey::Option, false)));
    }
    inputs
}

/// Power on with verified stock firmware or the bundled cartridge OS. The library has
/// already given the file to this console, so only the XEGS cartridge types
/// are considered.
///
/// # Errors
/// Returns typed firmware, cartridge or machine errors.
pub fn boot_desktop(
    setup: Setup,
    images: Images<'_>,
    cartridge: Option<&[u8]>,
) -> Result<A8Session, LaunchError> {
    let boot = config(setup)?;
    let (mapped, origin) = resolve_firmware(boot, images, cartridge.is_some())?;
    let cartridge = match (setup.start, cartridge) {
        (Start::Cartridge { chosen }, Some(image)) => Some(
            cart::resolve(image, chosen, &[])
                .map_err(|error| LaunchError::Cartridge(AtariResolveError::Xegs(error)))?,
        ),
        _ => None,
    };
    let mut session = boot_identified(boot, mapped, origin, cartridge.as_ref(), NonZeroU64::MIN)?;
    finish_power_on(&mut session, setup).map_err(LaunchError::PowerOnInput)?;
    Ok(session)
}

fn finish_power_on(session: &mut A8Session, setup: Setup) -> Result<(), EventError> {
    let video = session.boot_identity().video;
    let cut = session.cut();
    let release = BOOT_HOLD_FIELDS * video.field_ticks();
    for (offset, input) in start_inputs(setup.start, setup.keyboard, release) {
        session.push_event(HostEvent {
            at: Some(Time {
                edge: cut.edge + offset,
                ..cut
            }),
            kind: HostEventKind::Atari8Bit(input),
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contacts(start: Start, keyboard: bool) -> Vec<(u64, a8::Input)> {
        start_inputs(start, keyboard, 90)
    }

    #[test]
    fn a_detached_console_only_releases_what_it_held() {
        let release = |key| {
            (
                90,
                a8::Input::Console {
                    key,
                    pressed: false,
                },
            )
        };
        assert_eq!(
            contacts(Start::Cartridge { chosen: None }, false),
            [release(a8::ConsoleKey::Option)]
        );
        assert_eq!(
            contacts(Start::Basic, false),
            [release(a8::ConsoleKey::Select)]
        );
        assert!(contacts(Start::BuiltInGame, false).is_empty());
    }

    #[test]
    fn the_keyboard_turns_the_sense_of_select_around() {
        let select = |at, pressed| {
            (
                at,
                a8::Input::Console {
                    key: a8::ConsoleKey::Select,
                    pressed,
                },
            )
        };
        let attach = (0, a8::Input::KeyboardConnected(true));
        assert_eq!(contacts(Start::Basic, true), [attach, select(0, false)]);
        assert_eq!(
            contacts(Start::BuiltInGame, true),
            [attach, select(0, true), select(90, false)]
        );
    }
}
