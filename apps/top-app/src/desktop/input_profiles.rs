// SPDX-License-Identifier: MPL-2.0
use super::{Desktop, input_profiles_pads as pads};
use crate::library;
use top_platform_sdl::key_label;
use top_runtime::{
    config::Config,
    input::{self, Control, InputProvider, Layout, Profile, ProfileBindings},
};
use top_ui::settings::{BindingRow, BindingTarget, DeviceCatalog, PeripheralChoice, PortBindings};

/// Older SC configs stored USB usages in a separate table. Move each contact to
/// the same rows the editor and polling code use, preserving disabled contacts.
pub(super) fn migrate(config: &mut Config) {
    pads::migrate(config);
    for key in std::mem::take(&mut config.sc_key_bindings)
        .into_iter()
        .rev()
    {
        let control = key.control();
        config
            .options
            .entry(Profile::ScKeyboard.option_key(0, u16::from(key.contact)))
            .or_insert_with(|| serde_json::to_string(&control).expect("serializable control"));
    }
}

fn ports(profile: Profile) -> &'static [usize] {
    match profile {
        Profile::Menacer
        | Profile::Justifier
        | Profile::EaTap
        | Profile::XbandKeyboard
        | Profile::SnesMultitap
        | Profile::NesHori4p => &[1],
        Profile::ScKeyboard
        | Profile::Odyssey2Keyboard
        | Profile::NeoGeoMahjong
        | Profile::NeoGeoIrrMaze
        | Profile::NeoGeoKizuna4p
        | Profile::NesFourScore
        | Profile::PcePad
        | Profile::PceMultitap => &[0],
        _ => &[0, 1],
    }
}

pub(super) fn bindings(config: &Config, game: &str) -> ProfileBindings {
    let mut bindings = ProfileBindings::default();
    for (profile, layout) in pads::LAYOUTS {
        bindings
            .pads
            .insert(profile, pads::rows(config, profile, layout, Some(game)));
    }
    if crate::launch::system_choice(config, game) == Some(top_content::PBC_KEY) {
        bindings.pads.insert(
            Profile::SmsPad,
            input::effective(
                &config.sms_bindings,
                config
                    .game_sms_bindings
                    .get(game)
                    .map_or(&[], Vec::as_slice),
            ),
        );
    }
    for (key, value) in config
        .options
        .iter()
        .chain(config.game_options.get(game).into_iter().flatten())
    {
        if bindings.declared.read(key, value) {
            continue;
        }
        let Some((device, action)) = key
            .strip_prefix("input.")
            .and_then(|key| key.split_once('.'))
        else {
            continue;
        };
        let Some(profile) = Profile::ALL
            .iter()
            .copied()
            .find(|profile| profile.key() == device)
        else {
            continue;
        };
        let Some((port, action)) = action.split_once('.') else {
            continue;
        };
        let Ok(port @ 0..=1) = port.parse::<usize>() else {
            continue;
        };
        if let (Ok(action), Ok(control)) = (action.parse(), serde_json::from_str(value)) {
            bindings
                .devices
                .entry((port, profile))
                .or_default()
                .insert(action, control);
        }
    }
    bindings
}

fn pad_row(
    name: &str,
    action: u16,
    port: usize,
    base: &[input::Binding],
    global: &[input::Binding],
    overridden: bool,
) -> BindingRow {
    let names = |rows: &[input::Binding], keyboard| {
        let names: Vec<_> = rows
            .iter()
            .filter(|b| {
                b.port as usize == port
                    && b.button as u16 == action
                    && b.control.is_key() == keyboard
            })
            .map(|b| library::control_label(b.control, &key_label))
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    BindingRow {
        action: name.into(),
        keyboard: names(base, true),
        controller: names(base, false),
        overrides: overridden.then(|| {
            let controls = [names(global, true), names(global, false)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            if controls.is_empty() {
                "Unbound".into()
            } else {
                controls.join(", ")
            }
        }),
        ..Default::default()
    }
}

fn group(profile: Profile) -> &'static str {
    match profile {
        Profile::SaturnKeyboard | Profile::Ps2Keyboard => "Homebrew / adapters",
        Profile::Md3
        | Profile::TenKey
        | Profile::Activator
        | Profile::EaTap
        | Profile::TeamPlayer
        | Profile::Md6
        | Profile::Menacer
        | Profile::Justifier
        | Profile::SegaMouse
        | Profile::MegaMouse
        | Profile::XbandKeyboard => "Mega Drive / 32X / Mega CD",
        Profile::GgPad => "Game Gear",
        Profile::SgPad | Profile::ScKeyboard => "SG-1000 / SC-3000",
        Profile::NeoGeoMahjong
        | Profile::NeoGeoIrrMaze
        | Profile::NeoGeoKizuna4p
        | Profile::NeoGeoDial => "Neo Geo",
        Profile::SnesPad | Profile::SnesMultitap => "Super Nintendo",
        Profile::NesPad | Profile::NesFourScore | Profile::NesHori4p => "NES / Famicom",
        Profile::PcePad | Profile::PceMultitap => "PC Engine / TurboGrafx-16",
        Profile::PcfxPad | Profile::PcfxMouse => "PC-FX",
        Profile::JagKeypad => "Jaguar",
        Profile::Odyssey2Keyboard => "Odyssey² / Videopac",
        _ => "Master System",
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn compatible_profiles(&self) -> Vec<Profile> {
        use top_ui::game_list::System;
        let key = self.settings_window.game();
        let system = self.selected_settings_system();
        let board = self.input_board(key);
        let mut profiles: Vec<_> = Profile::ALL
            .iter()
            .copied()
            .filter(|&p| {
                let Some(system) = system else {
                    return true;
                };
                if self.pbc_profile(key) {
                    return matches!(p, Profile::Md3 | Profile::SmsPad);
                }
                match system {
                    System::MegaDrive
                    | System::MegaCd
                    | System::S32x
                    | System::X32Cd
                    | System::MegaLd => matches!(
                        p,
                        Profile::Md3
                            | Profile::TenKey
                            | Profile::Activator
                            | Profile::EaTap
                            | Profile::TeamPlayer
                            | Profile::Md6
                            | Profile::Menacer
                            | Profile::Justifier
                            | Profile::SegaMouse
                            | Profile::MegaMouse
                            | Profile::SaturnKeyboard
                            | Profile::Ps2Keyboard
                            | Profile::XbandKeyboard
                    ),
                    System::MasterSystem => match p {
                        Profile::Phaser => {
                            key.is_none() || board != Some(top_session::SmsBoard::Mark3Ntsc)
                        }
                        Profile::SportsPad => {
                            key.is_none() || board.is_some_and(top_session::SmsBoard::export_sms)
                        }
                        Profile::Paddle | Profile::SmsPad => true,
                        _ => false,
                    },
                    System::GameGear => p == Profile::GgPad,
                    System::Sg1000 => p == Profile::SgPad,
                    System::Sc3000 => matches!(p, Profile::SgPad | Profile::ScKeyboard),
                    System::NeoGeo => matches!(
                        p,
                        Profile::NeoGeoMahjong
                            | Profile::NeoGeoIrrMaze
                            | Profile::NeoGeoKizuna4p
                            | Profile::NeoGeoDial
                    ),
                    System::Snes => matches!(
                        p,
                        Profile::SnesPad | Profile::SnesMultitap | Profile::XbandKeyboard
                    ),
                    System::Nes | System::Fds => matches!(
                        p,
                        Profile::NesPad | Profile::NesFourScore | Profile::NesHori4p
                    ),
                    System::PcEngine
                    | System::PcEngineCd
                    | System::PcEngineLd
                    | System::SuperGrafx => {
                        matches!(p, Profile::PcePad | Profile::PceMultitap)
                    }
                    System::PcFx => matches!(p, Profile::PcfxPad | Profile::PcfxMouse),
                    System::Jaguar | System::JaguarCd => p == Profile::JagKeypad,
                    System::Odyssey2 => p == Profile::Odyssey2Keyboard,
                    System::NeoGeoCd
                    | System::Tdo
                    | System::Atari2600
                    | System::Atari7800
                    | System::Atari5200
                    | System::Atari8Bit
                    | System::Coleco
                    | System::NeoGeoPocket
                    | System::NeoGeoPocketColor
                    | System::GameBoy
                    | System::GameBoyColor
                    | System::GameBoyAdvance
                    | System::Lynx
                    | System::Gamecom
                    | System::Intellivision
                    | System::Odyssey
                    | System::Psx
                    | System::VirtualBoy
                    | System::Channelf
                    | System::N64
                    | System::All => false,
                }
            })
            .collect();
        profiles.sort_by_key(|&p| group(p));
        profiles
    }

    fn pbc_profile(&self, game: Option<&str>) -> bool {
        game.is_some_and(|key| {
            crate::launch::system_choice(&self.config.settings, key) == Some(top_content::PBC_KEY)
        })
    }

    fn profile_port(&self, profile: Profile) -> usize {
        let ports = ports(profile);
        if ports.contains(&self.input_profile_port) {
            self.input_profile_port
        } else {
            ports[0]
        }
    }

    fn pad_layout(profile: Profile) -> Option<Layout> {
        match profile {
            Profile::Md3 | Profile::Md6 => Some(Layout::MegaDrive),
            Profile::SmsPad | Profile::SgPad => Some(Layout::MasterSystem),
            Profile::GgPad => Some(Layout::GameGear),
            Profile::SnesPad => Some(Layout::Snes),
            Profile::NesPad => Some(Layout::Nes),
            Profile::PcePad => Some(Layout::PcEngine),
            Profile::PcfxPad => Some(Layout::PcFx),
            _ => None,
        }
    }

    // Standard pad profiles use the original per-port storage directly. This
    // preserves multiple controls on a row and per-game overrides in old files.
    fn standard_pad(profile: Profile, port: usize, action: u16) -> Option<(Layout, BindingTarget)> {
        if !matches!(
            profile,
            Profile::Md3
                | Profile::SmsPad
                | Profile::GgPad
                | Profile::SnesPad
                | Profile::NesPad
                | Profile::PcePad
                | Profile::PcfxPad
        ) {
            return None;
        }
        let layout = Self::pad_layout(profile)?;
        let (_, _, rows) = library::binding_section(layout, port)?;
        let row = rows
            .iter()
            .position(|&(button, _)| button as u16 == action)?;
        Some((layout, BindingTarget { port, row }))
    }

    pub(super) fn device_catalog(&self) -> DeviceCatalog {
        let game = self.settings_window.game();
        let profiles = self.compatible_profiles();
        let selected = self
            .input_profile
            .filter(|p| profiles.contains(p))
            .map(|profile| self.profile_section(profile, self.profile_port(profile), game));
        DeviceCatalog {
            port: self.input_profile.map_or(0, |p| self.profile_port(p)),
            choices: profiles
                .into_iter()
                .map(|p| PeripheralChoice {
                    section: group(p),
                    name: p.name(),
                    ports: ports(p),
                })
                .collect(),
            selected,
        }
    }

    #[allow(clippy::too_many_lines)] // One row group per controller kind.
    pub(super) fn profile_section(
        &self,
        profile: Profile,
        port: usize,
        game: Option<&str>,
    ) -> PortBindings {
        let layout = Self::pad_layout(profile);
        let pad_bindings = layout.map(|layout| {
            let settings = &self.config.settings;
            if pads::layout(profile).is_some() {
                return (
                    pads::rows(settings, profile, layout, game),
                    pads::rows(settings, profile, layout, None),
                );
            }
            let effective = library::launch_bindings(
                self.binding_layer(layout, game),
                profile == Profile::GgPad && port == 1,
            );
            let global = library::launch_bindings(
                settings.bindings(layout).to_vec(),
                profile == Profile::GgPad && port == 1,
            );
            (effective, global)
        });
        let rows = profile
            .actions()
            .into_iter()
            .map(|(action, name, usage)| {
                let key = profile.option_key(port, action);
                let read = |value: &String| serde_json::from_str::<Option<Control>>(value).ok();
                let global = self.config.settings.options.get(&key).and_then(read);
                let custom = game
                    .and_then(|game| self.config.settings.game_options.get(game))
                    .and_then(|opts| opts.get(&key))
                    .and_then(read);
                // The Jaguar keypad defaults differ by port.
                let key_index = usize::from(action.wrapping_sub(input::JAG_KEYPAD_FIRST));
                let usage = if profile == Profile::JagKeypad {
                    input::jag_keypad_key(port, key_index)
                } else {
                    usage
                };
                let default = usage.map_or_else(|| "Default".into(), key_label);
                let label = |value: Option<Control>| {
                    value.map_or_else(
                        || "Unbound".into(),
                        |control| library::control_label(control, &key_label),
                    )
                };
                let effective = custom.or(global);
                let keyboard = effective.map_or_else(
                    || Some(default.clone()),
                    |control| match control {
                        Some(Control::Gamepad(..)) => None,
                        _ => Some(label(control)),
                    },
                );
                if (effective.is_none()
                    || pads::layout(profile).is_some()
                    || Self::standard_pad(profile, port, action).is_some())
                    && let Some((base, global_pad)) = &pad_bindings
                {
                    let stored = game
                        .zip(layout)
                        .and_then(|(g, l)| self.config.settings.game_bindings(l).get(g));
                    let overridden = if pads::layout(profile).is_some() {
                        game.and_then(|g| self.config.settings.game_options.get(g))
                            .is_some_and(|opts| opts.contains_key(&key))
                    } else {
                        stored.is_some_and(|rows| {
                            rows.iter()
                                .any(|r| r.port as usize == port && r.button as u16 == action)
                        })
                    };
                    return pad_row(name, action, port, base, global_pad, overridden);
                }
                if profile == Profile::JagKeypad && effective.is_none() {
                    return BindingRow {
                        action: name.into(),
                        keyboard: usage.map(key_label),
                        controller: input::jag_keypad_button(key_index).map(|button| {
                            let slot = u8::try_from(port).unwrap_or(0);
                            label(Some(Control::Gamepad(slot, button)))
                        }),
                        ..Default::default()
                    };
                }
                BindingRow {
                    action: if matches!(profile, Profile::SnesMultitap | Profile::PceMultitap) {
                        format!("Player {} {name}", action / 16 + 2)
                    } else if profile == Profile::NesFourScore {
                        format!("Player {} {name}", action / 16 + 1)
                    } else if profile == Profile::NesHori4p {
                        format!("Player {} {name}", action / 16 + 3)
                    } else if matches!(
                        profile,
                        Profile::TeamPlayer
                            | Profile::TenKey
                            | Profile::EaTap
                            | Profile::NeoGeoKizuna4p
                    ) {
                        format!("Pad {} {name}", action / 16 + 1)
                    } else if name.is_empty() {
                        usage.map_or_else(String::new, key_label)
                    } else {
                        name.into()
                    },
                    keyboard,
                    controller: effective
                        .flatten()
                        .filter(|c| !c.is_key())
                        .map(|c| label(Some(c))),
                    overrides: custom.map(|_| global.map_or(default, label)),
                    ..Default::default()
                }
            })
            .collect();
        PortBindings {
            title: profile.name().into(),
            device: None,
            rows,
        }
    }

    pub(super) fn capture_profile(&mut self, row: usize, control: Control) {
        let Some(profile) = self.input_profile else {
            return;
        };
        self.capture_device(profile, self.profile_port(profile), row, control);
    }

    pub(super) fn capture_device(
        &mut self,
        profile: Profile,
        port: usize,
        row: usize,
        control: Control,
    ) {
        let Some(&(action, _, _)) = profile.actions().get(row) else {
            return;
        };
        if let Some((layout, target)) = Self::standard_pad(profile, port, action) {
            self.capture_pad(layout, target, control, None);
            return;
        }
        if control == Control::Key(0x29) {
            self.finish_controls_capture("Cancelled.");
            return;
        }
        if let Some(layout) = pads::layout(profile) {
            if control == Control::Key(0x2b) {
                self.finish_controls_capture("Tab moves between controls.");
                return;
            }
            let game = self.settings_window.game();
            let before = pads::rows(&self.config.settings, profile, layout, game);
            let mut after = before.clone();
            let button = library::ROWS
                .iter()
                .find(|(b, _)| *b as u16 == action)
                .expect("pad action")
                .0;
            let port = [input::Port::One, input::Port::Two][port];
            if control == Control::Key(0x4c) {
                input::clear_row(&mut after, port, button);
            } else {
                input::assign(&mut after, control, port, button);
            }
            pads::store(&mut self.config.settings, profile, game, &before, &after);
            self.bindings_changed();
            self.finish_controls_capture("Binding updated.");
            return;
        }
        if profile.is_md_keyboard() && !control.is_key() {
            self.finish_controls_capture("Press a physical keyboard key.");
            return;
        }
        if matches!(profile, Profile::ScKeyboard | Profile::Odyssey2Keyboard)
            && matches!(control, Control::Key(k) if k != 0x4c && top_runtime::input::sc_reserved_usage(k))
        {
            self.finish_controls_capture("This key is reserved by the host.");
            return;
        }
        // Delete clears a row, except the one that Delete is the default of.
        let clear = if (profile, action) == (Profile::ScKeyboard, 0x70)
            || (profile, action) == (Profile::Odyssey2Keyboard, input::ODYSSEY2_RESET)
        {
            Control::Key(0x2a)
        } else {
            Control::Key(0x4c)
        };
        let control = (control != clear).then_some(control);
        let options = if let Some(key) = self.settings_window.game() {
            self.config
                .settings
                .game_options
                .entry(key.into())
                .or_default()
        } else {
            &mut self.config.settings.options
        };
        options.insert(
            profile.option_key(port, action),
            serde_json::to_string(&control).expect("serializable control"),
        );
        self.bindings_changed();
        self.finish_controls_capture("Binding updated.");
    }

    pub(super) fn reset_profile(&mut self, row: Option<usize>) {
        let Some(profile) = self.input_profile else {
            return;
        };
        self.reset_device(profile, self.profile_port(profile), row);
    }

    pub(super) fn reset_device(&mut self, profile: Profile, port: usize, row: Option<usize>) {
        let actions = profile.actions();
        if let Some((layout, _)) = Self::standard_pad(profile, port, actions[0].0) {
            let game = self.settings_window.game().map(str::to_owned);
            let port_id = [input::Port::One, input::Port::Two][port];
            let affected = |button: input::Button| {
                actions
                    .iter()
                    .enumerate()
                    .any(|(i, a)| row.is_none_or(|r| i == r) && a.0 == button as u16)
            };
            if let Some(game) = game {
                let games = self.config.settings.game_bindings_mut(layout);
                if let Some(rows) = games.get_mut(&game) {
                    rows.retain(|r| r.port != port_id || !affected(r.button));
                    if rows.is_empty() {
                        games.remove(&game);
                    }
                }
            } else {
                input::reset_layout_rows(
                    self.config.settings.bindings_mut(layout),
                    layout,
                    port_id,
                    affected,
                );
            }
        }
        // Actions without a shared pad row, such as the PC-FX MODE switches,
        // are stored per device.
        let options = if let Some(key) = self.settings_window.game() {
            self.config.settings.game_options.get_mut(key)
        } else {
            Some(&mut self.config.settings.options)
        };
        if let Some(options) = options {
            for (index, (action, _, _)) in actions.into_iter().enumerate() {
                if row.is_none_or(|row| row == index) {
                    options.remove(&profile.option_key(port, action));
                }
            }
            if options.is_empty()
                && let Some(game) = self.settings_window.game()
            {
                self.config.settings.game_options.remove(game);
            }
        }
        self.bindings_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xband_keyboard_catalog_lists_only_mega_drive_port_two() {
        assert_eq!(Profile::XbandKeyboard.name(), "XBAND keyboard");
        assert_eq!(group(Profile::XbandKeyboard), "Mega Drive / 32X / Mega CD");
        assert_eq!(ports(Profile::XbandKeyboard), &[1]);
    }

    #[test]
    fn declared_controls_are_read_for_every_port_and_a_game_replaces_them() {
        let key = "input.psx-analog.2-1.left-x";
        let rows = |values: &[&str]| {
            let mut declared = input::DeclaredBindings::default();
            for value in values {
                assert!(declared.read(key, value));
            }
            declared
        };
        let (every, one) = (r#"{"Key":4}"#, r#"[{"Key":5},{"Gamepad":[2,"L2"]}]"#);
        let mut config = Config::default();
        config.options.insert(key.into(), every.into());
        // The older settings keep their two ports.
        config
            .options
            .insert("input.paddle.2.0".into(), every.into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(key.into(), one.into());

        let global = bindings(&config, "other");
        assert_eq!(global.declared, rows(&[every]));
        assert!(global.devices.is_empty());
        assert_eq!(bindings(&config, "game").declared, rows(&[one]));
    }

    #[test]
    fn neogeo_special_profiles_register_expected_groups_and_ports() {
        for p in [
            Profile::NeoGeoMahjong,
            Profile::NeoGeoIrrMaze,
            Profile::NeoGeoKizuna4p,
            Profile::NeoGeoDial,
        ] {
            assert_eq!(group(p), "Neo Geo", "{p:?}");
        }
        assert_eq!(ports(Profile::NeoGeoMahjong), &[0]);
        assert_eq!(ports(Profile::NeoGeoIrrMaze), &[0]);
        assert_eq!(ports(Profile::NeoGeoKizuna4p), &[0]);
        assert_eq!(ports(Profile::NeoGeoDial), &[0, 1]);
    }

    #[test]
    fn input_profiles_layer_unbound_inherited_and_device_specific_actions() {
        let mut config = Config::default();
        let global = Control::Key(4);
        let key = Profile::SportsPad.option_key(1, 0);
        config
            .options
            .insert(key.clone(), serde_json::to_string(&global).unwrap());
        config
            .game_options
            .entry("first".into())
            .or_default()
            .insert(key, "null".into());
        assert_eq!(
            bindings(&config, "first").devices[&(1, Profile::SportsPad)][&0],
            None
        );
        let other = bindings(&config, "second");
        assert_eq!(other.devices[&(1, Profile::SportsPad)][&0], Some(global));
        assert!(!other.devices.contains_key(&(0, Profile::SportsPad)));
    }
}
