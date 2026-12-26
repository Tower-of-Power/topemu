// SPDX-License-Identifier: MPL-2.0
//! The start keys of the plugged devices, using the same two columns and
//! per-game overrides as the Controls page (ADR-0065 §11, ADR-0067 §4.3).

use std::collections::BTreeSet;

use top_ui::shell::StartKeys;

use super::{
    Config, Desktop, HostSource, InputProvider, PortDecl, PortStatus, edit, key_label, library,
    plugged, stored,
};

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(in crate::desktop) fn start_keys(&self, status: &PortStatus) -> Option<StartKeys> {
        let game = self.game.as_ref().filter(|game| game.hosted.is_none())?;
        let (_, family) = self.families.iter().find(|(id, _)| *id == game.family)?;
        summary(
            family.ports(),
            status,
            &self.config.settings,
            &game.key,
            &key_label,
        )
    }
}

fn summary(
    ports: &[PortDecl],
    status: &PortStatus,
    config: &Config,
    game: &str,
    label: &impl Fn(u16) -> String,
) -> Option<StartKeys> {
    let devices: Vec<_> = ports
        .iter()
        .filter_map(|port| Some((port.path, port.devices.get(plugged(port, status))?)))
        .collect();
    let mut starts = devices
        .iter()
        .filter_map(|&(path, device)| {
            let keys = device.keys?;
            keys.keys
                .iter()
                .any(|key| key.hint.starts())
                .then_some((path, keys))
        })
        .peekable();
    let &(_, device) = starts.peek()?;
    let rows = stored(config, Some(game));
    let mut controls = BTreeSet::new();
    for (path, keys) in starts {
        let defaults = edit::default_key_sources(&devices, path, &[]);
        for (key, default) in keys.keys.iter().zip(&defaults) {
            if key.hint.starts() {
                let sources = rows.row(path, keys.key, key.key).unwrap_or(default);
                for source in sources {
                    if let HostSource::Control(control) = source {
                        controls.insert(*control);
                    }
                }
            }
        }
    }
    let bindings = compact(
        controls
            .into_iter()
            .map(|control| library::control_label(control, label)),
    );
    Some(StartKeys { device, bindings })
}

/// Group only consecutive digits actually printed on the host's keys. A
/// remapping can split a run, and the number row and keypad have distinct
/// names. Keep at most three groups on the bar even for a whole keyboard.
fn compact(names: impl Iterator<Item = String>) -> String {
    let mut names: Vec<_> = names.collect();
    names.sort_unstable();
    names.dedup();
    let mut groups = Vec::new();
    for run in names.chunk_by(|a, b| {
        let (Some((i, first)), Some((j, next))) =
            (a.char_indices().next_back(), b.char_indices().next_back())
        else {
            return false;
        };
        first.is_ascii_digit()
            && next.is_ascii_digit()
            && (i == 0 || a[..i].ends_with(' '))
            && a[..i] == b[..j]
            && u32::from(first) + 1 == u32::from(next)
    }) {
        if let [first, _, .., last] = run
            && let Some(end) = last.chars().next_back()
        {
            groups.push(format!("{first}–{end}"));
        } else {
            groups.extend_from_slice(run);
        }
    }
    let mut shown = &groups[..groups.len().min(3)];
    while shown.len() > 1 && shown.join(", ").chars().count() > 26 {
        shown = &shown[..shown.len() - 1];
    }
    let mut text = shown.join(", ");
    if shown.len() < groups.len() {
        text.push_str(", …");
    }
    text
}

#[cfg(test)]
mod tests {
    use top_content::Family;
    use top_runtime::family;
    use top_session::coleco::{COLECO_DRIVING, COLECO_NONE, COLECO_SUPER_ACTION};

    use super::*;

    fn label(usage: u16) -> String {
        match usage {
            0x1e..=0x26 => (usage - 0x1d).to_string(),
            0x27 => "0".into(),
            0x59..=0x61 => format!("Keypad {}", usage - 0x58),
            0x62 => "Keypad 0".into(),
            0x14 => "Q".into(),
            0x1b => "X".into(),
            _ => format!("Key {usage}"),
        }
    }

    #[test]
    fn start_keys_follow_overrides_and_never_fill_a_gap_in_the_number_row() {
        let ports = family::of(Family::Odyssey2).unwrap().ports();
        let status = PortStatus::default();
        let show = |config: &Config| {
            summary(ports, &status, config, "cart", &label)
                .unwrap()
                .bindings
        };
        let mut config = Config::default();
        assert_eq!(show(&config), "0–9");
        let digit = "input.odyssey2-keyboard.console.digit-4";
        config.options.insert(digit.into(), r#"{"Key":27}"#.into());
        assert_eq!(show(&config), "0–3, 5–9, X");
        config.game_options.insert(
            "cart".into(),
            [(digit.into(), r#"{"Key":20}"#.into())].into(),
        );
        assert_eq!(show(&config), "0–3, 5–9, Q");
        for key in top_session::odyssey2::KEYBOARD
            .keys
            .iter()
            .filter(|key| key.quick)
        {
            let name = format!("input.odyssey2-keyboard.console.{}", key.key);
            config
                .game_options
                .get_mut("cart")
                .unwrap()
                .insert(name, "null".into());
        }
        assert_eq!(show(&config), "", "the mouse still gets a panel");
    }

    #[test]
    fn start_keys_follow_plugged_keypads_and_their_two_columns() {
        let config = Config::default();
        let mut status = PortStatus::default();
        let show = |family, ports: &PortStatus| {
            summary(
                family::of(family).unwrap().ports(),
                ports,
                &config,
                "cart",
                &label,
            )
        };
        let coleco = show(Family::Coleco, &status).unwrap();
        assert_eq!(coleco.bindings, "1–8, Keypad 1–8");
        status.devices[0] = Some(COLECO_DRIVING);
        status.devices[1] = Some(COLECO_SUPER_ACTION);
        let second = show(Family::Coleco, &status).unwrap();
        assert_eq!(second.device.key, "coleco-super-action");
        assert_eq!(second.bindings, coleco.bindings);
        status.devices[1] = Some(COLECO_NONE);
        assert!(show(Family::Coleco, &status).is_none());
        let intv = show(Family::Intellivision, &PortStatus::default()).unwrap();
        assert!(intv.bindings.starts_with("0–9, "));
        assert!(intv.bindings.ends_with('…'));
        assert!(intv.bindings.chars().count() <= 30);
    }
}
