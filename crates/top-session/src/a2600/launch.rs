// SPDX-License-Identifier: MPL-2.0
//! Power-on settings from the desktop's stored options and the catalogue.
//!
//! A host that has resolved a cartridge scheme hands this module the
//! catalogue facts it found for the image and a lookup into the player's
//! options. The result is the [`A2600Settings`] a session powers on with.
//! Every stored choice is a name in the option schema; an unknown name from a
//! newer edition falls back to the catalogue, then to the console default.
use top_core::a2600::{BootBanks, Config, Controller, Scheme, VideoStandard};

use super::{
    A2600_ASPECT_KEY, A2600_ELF_FAST_KEY, A2600_FAST_LOAD_KEY, A2600_PALETTE_KEY,
    A2600_PHOSPHOR_KEY, A2600_PORT_KEYS, A2600_POWER_ON_KEY, A2600_STANDARD_KEY, A2600_WINDOW_KEY,
    A2600Settings, Aspect, Crop, Layout, Persistence, Window, a2600_controller_choice,
};

/// What the cartridge catalogue records for a full SHA-1 hit. Every field is
/// the catalogue's own text, including a trailing `?` for an inference.
#[derive(Clone, Copy, Debug)]
pub struct A2600Facts<'a> {
    /// Console clock and palette family: `NTSC`, `PAL` or `SECAM`.
    pub console: &'a str,
    /// Display format: `NTSC`, `PAL`, `PAL60`, `NTSC50` or `?`.
    pub display: &'a str,
    /// Absolute visible window, `first+height`, or `?`.
    pub window: &'a str,
    /// The device each jack carried, in the catalogue's words.
    pub ports: [&'a str; 2],
    /// The jack, from 0, whose second paddle is the one of player one.
    pub player_one_second: Option<usize>,
}

/// The standard the catalogue gives, without its inference mark.
fn catalogue_standard(facts: A2600Facts<'_>) -> Option<VideoStandard> {
    match facts.console.trim_end_matches('?') {
        "NTSC" => Some(VideoStandard::Ntsc),
        "PAL" => Some(VideoStandard::Pal),
        "SECAM" => Some(VideoStandard::Secam),
        _ => None,
    }
}

/// The controller a catalogue port word names. A device the desktop cannot
/// plug in yet falls back to the joystick, which every cartridge accepts.
fn catalogue_controller(word: &str) -> Controller {
    match word.trim_end_matches('?') {
        "PADDLES" | "PADDLES_IAXIS" | "PADDLES_IAXDR" => Controller::Paddles,
        "DRIVING" => Controller::Driving,
        "KEYBOARD" => Controller::Keypad,
        "BOOSTERGRIP" => Controller::BoosterGrip,
        "LIGHTGUN" => Controller::LightGun,
        _ => Controller::Joystick,
    }
}

/// The settings a session powers on with.
///
/// `option` looks a name up in the player's stored options, the game's own
/// first and then the global ones. `facts` is `None` for an image the
/// catalogue does not know.
#[must_use]
pub fn a2600_settings<'a>(
    scheme: Scheme,
    facts: Option<A2600Facts<'_>>,
    option: &dyn Fn(&str) -> Option<&'a str>,
) -> A2600Settings {
    let from_catalogue = facts.and_then(catalogue_standard);
    let (standard, forced_standard) = match option(A2600_STANDARD_KEY) {
        Some("ntsc") => (
            VideoStandard::Ntsc,
            from_catalogue.is_some_and(|s| s != VideoStandard::Ntsc),
        ),
        Some("pal") => (
            VideoStandard::Pal,
            from_catalogue.is_some_and(|s| s != VideoStandard::Pal),
        ),
        Some("secam") => (
            VideoStandard::Secam,
            from_catalogue.is_some_and(|s| s != VideoStandard::Secam),
        ),
        _ => (from_catalogue.unwrap_or(VideoStandard::Ntsc), false),
    };
    let jack = |port: usize| {
        option(A2600_PORT_KEYS[port])
            .and_then(a2600_controller_choice)
            .or_else(|| facts.map(|facts| catalogue_controller(facts.ports[port])))
            .unwrap_or(Controller::Joystick)
    };
    let mut controllers = [jack(0), jack(1)];
    // A left jack cannot host the EEPROM and the keyboard fills both or none:
    // fall back to what a stored choice from another edition can always do.
    if controllers[0].code() == Controller::SaveKey.code()
        || controllers[0].code() == Controller::AtariVox.code()
    {
        controllers[0] = Controller::Joystick;
    }
    if controllers.contains(&Controller::CompuMate) {
        controllers = [Controller::CompuMate; 2];
    }
    let config = Config {
        standard,
        scheme,
        boot_banks: if option(A2600_POWER_ON_KEY) == Some("seeded") {
            BootBanks::Seeded
        } else {
            BootBanks::Documented
        },
        colour: option("a2600_tv_type") != Some("bw"),
        left_difficulty_a: option("a2600_difficulty_left") == Some("a"),
        right_difficulty_a: option("a2600_difficulty_right") == Some("a"),
        controllers,
        // Every console can take a SaveKey or AtariVox in the right jack later.
        eeprom_slot: true,
        // The fast load is for a Supercharger. Another board has no loader to replace.
        fast_tape_load: scheme == Scheme::Ar && option(A2600_FAST_LOAD_KEY) == Some("on"),
        elf_fast: scheme == Scheme::Elf && option(A2600_ELF_FAST_KEY) == Some("on"),
        ..Config::default()
    };
    let mut settings = A2600Settings::new(config);
    settings.forced_standard = forced_standard;
    settings.player_one_second = facts.and_then(|facts| facts.player_one_second);
    settings.catalogue_window = facts.and_then(|facts| Window::from_catalogue(facts.window));
    settings.layout = facts.and_then(|facts| match facts.display {
        "PAL60" => Some(Layout::Hz60),
        "NTSC50" => Some(Layout::Hz50),
        _ => None,
    });
    settings.palette = match option(A2600_PALETTE_KEY) {
        Some("ntsc") => Some(VideoStandard::Ntsc),
        Some("pal") => Some(VideoStandard::Pal),
        Some("secam") => Some(VideoStandard::Secam),
        _ => None,
    };
    settings.crop = match option(A2600_WINDOW_KEY) {
        Some("layout-60") => Crop::Layout(Layout::Hz60),
        Some("layout-50") => Crop::Layout(Layout::Hz50),
        _ => Crop::Auto,
    };
    settings.phosphor = match option(A2600_PHOSPHOR_KEY) {
        Some("low") => Persistence::Low,
        Some("medium") => Persistence::Medium,
        Some("high") => Persistence::High,
        _ => Persistence::Off,
    };
    settings.aspect = match option(A2600_ASPECT_KEY) {
        Some("square") => Aspect::Square,
        _ => Aspect::Tv,
    };
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAL_PADDLES: A2600Facts<'static> = A2600Facts {
        console: "PAL?",
        display: "PAL",
        window: "34+228",
        ports: ["PADDLES", "JOYSTICK?"],
        player_one_second: Some(0),
    };

    fn none(_: &str) -> Option<&'static str> {
        None
    }

    #[test]
    fn an_unknown_image_powers_on_as_a_stock_ntsc_console() {
        let settings = a2600_settings(Scheme::Rom4K, None, &none);
        assert_eq!(settings.config.standard, VideoStandard::Ntsc);
        assert_eq!(settings.config.controllers, [Controller::Joystick; 2]);
        assert!(settings.config.colour);
        assert!(!settings.config.left_difficulty_a && !settings.config.right_difficulty_a);
        assert!(!settings.forced_standard);
        assert!(settings.config.has_eeprom_slot());
    }

    #[test]
    fn the_catalogue_chooses_standard_jacks_window_and_layout() {
        let settings = a2600_settings(Scheme::Rom4K, Some(PAL_PADDLES), &none);
        assert_eq!(settings.config.standard, VideoStandard::Pal);
        assert_eq!(
            settings.config.controllers,
            [Controller::Paddles, Controller::Joystick]
        );
        assert_eq!(
            settings.catalogue_window,
            Some(Window {
                first: 34,
                height: 228
            })
        );
        assert_eq!(settings.layout, None);
        assert_eq!(settings.player_one_second, Some(0));
    }

    #[test]
    fn forcing_another_standard_on_an_identified_title_is_machine_altering() {
        let forced = |value| move |key: &str| (key == A2600_STANDARD_KEY).then_some(value);
        let ntsc = a2600_settings(Scheme::Rom4K, Some(PAL_PADDLES), &forced("ntsc"));
        assert_eq!(ntsc.config.standard, VideoStandard::Ntsc);
        assert!(ntsc.forced_standard);
        let same = a2600_settings(Scheme::Rom4K, Some(PAL_PADDLES), &forced("pal"));
        assert!(!same.forced_standard);
        // An image the catalogue does not know has nothing to be forced from.
        let unknown = a2600_settings(Scheme::Rom4K, None, &forced("pal"));
        assert!(!unknown.forced_standard);
    }

    #[test]
    fn stored_choices_override_the_catalogue_and_unknown_names_are_ignored() {
        let option = |key: &str| match key {
            "a2600_port_1" => Some("driving"),
            "a2600_port_2" => Some("atarivox"),
            "a2600_tv_type" => Some("bw"),
            "a2600_difficulty_left" => Some("a"),
            "a2600_power_on" => Some("seeded"),
            "a2600_phosphor" => Some("high"),
            "a2600_aspect" => Some("from-the-future"),
            _ => None,
        };
        let settings = a2600_settings(Scheme::Rom4K, Some(PAL_PADDLES), &option);
        assert_eq!(
            settings.config.controllers,
            [Controller::Driving, Controller::AtariVox]
        );
        assert!(!settings.config.colour);
        assert!(settings.config.left_difficulty_a && !settings.config.right_difficulty_a);
        assert_eq!(settings.config.boot_banks, BootBanks::Seeded);
        assert_eq!(settings.phosphor, Persistence::High);
        assert_eq!(settings.aspect, Aspect::Tv);
    }

    #[test]
    fn elf_fast_is_read_only_for_an_elf_cartridge() {
        let on = |key: &str| (key == A2600_ELF_FAST_KEY).then_some("on");
        assert!(a2600_settings(Scheme::Elf, None, &on).config.elf_fast);
        assert!(!a2600_settings(Scheme::Rom4K, None, &on).config.elf_fast);
        let off = |key: &str| (key == A2600_ELF_FAST_KEY).then_some("off");
        assert!(!a2600_settings(Scheme::Elf, None, &off).config.elf_fast);
    }

    #[test]
    fn the_fast_load_is_an_opt_in_for_a_supercharger_only() {
        let on = |key: &str| (key == A2600_FAST_LOAD_KEY).then_some("on");
        assert!(a2600_settings(Scheme::Ar, None, &on).config.fast_tape_load);
        assert!(
            !a2600_settings(Scheme::Ar, None, &none)
                .config
                .fast_tape_load
        );
        let off = |key: &str| (key == A2600_FAST_LOAD_KEY).then_some("off");
        assert!(!a2600_settings(Scheme::Ar, None, &off).config.fast_tape_load);
        // Another board has no loader to replace, whatever the stored option.
        assert!(
            !a2600_settings(Scheme::Rom4K, None, &on)
                .config
                .fast_tape_load
        );
    }

    #[test]
    fn an_eeprom_in_the_left_jack_falls_back_to_the_joystick() {
        let option = |key: &str| (key == "a2600_port_1").then_some("savekey");
        let settings = a2600_settings(Scheme::Rom4K, None, &option);
        assert_eq!(settings.config.controllers[0], Controller::Joystick);
    }

    #[test]
    fn the_catalogue_can_name_the_light_gun() {
        let facts = A2600Facts {
            ports: ["LIGHTGUN", "JOYSTICK?"],
            ..PAL_PADDLES
        };
        let settings = a2600_settings(Scheme::F6, Some(facts), &none);
        assert_eq!(
            settings.config.controllers,
            [Controller::LightGun, Controller::Joystick]
        );
    }

    #[test]
    fn a_keyboard_in_either_jack_takes_both() {
        for key in ["a2600_port_1", "a2600_port_2"] {
            let option = |name: &str| (name == key).then_some("compumate");
            let settings = a2600_settings(Scheme::Rom4K, None, &option);
            assert_eq!(settings.config.controllers, [Controller::CompuMate; 2]);
        }
    }

    #[test]
    fn pal60_and_ntsc50_choose_the_other_layout() {
        let facts = |display| A2600Facts {
            console: "PAL",
            display,
            window: "?",
            ports: ["JOYSTICK", "JOYSTICK"],
            player_one_second: None,
        };
        let pal60 = a2600_settings(Scheme::Rom4K, Some(facts("PAL60")), &none);
        assert_eq!(pal60.layout, Some(Layout::Hz60));
        let ntsc50 = a2600_settings(Scheme::Rom4K, Some(facts("NTSC50")), &none);
        assert_eq!(ntsc50.layout, Some(Layout::Hz50));
        assert_eq!(ntsc50.catalogue_window, None);
    }
}
