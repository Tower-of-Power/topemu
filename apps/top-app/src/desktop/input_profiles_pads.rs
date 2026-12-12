// SPDX-License-Identifier: MPL-2.0
//! The original per-port tables remain the standard pad maps. The 6-button
//! and discrete-board pads start with copies of those maps on upgrade, then
//! keep their own per-port changes. Each stored row can have multiple controls.
use std::collections::BTreeMap;
use top_runtime::{
    config::Config,
    input::{self, Binding, Button, Control, Layout, Port, Profile, RowOverride},
};

pub(super) const LAYOUTS: [(Profile, Layout); 2] = [
    (Profile::Md6, Layout::MegaDrive),
    (Profile::SgPad, Layout::MasterSystem),
];

pub(super) fn layout(profile: Profile) -> Option<Layout> {
    LAYOUTS.iter().find(|(p, _)| *p == profile).map(|&(_, l)| l)
}

fn row_key(profile: Profile, row: &RowOverride) -> String {
    profile.option_key(row.port as usize, row.button as u16)
}

pub(super) fn migrate(config: &mut Config) {
    // Migrate once, even when both legacy maps equal their defaults. Otherwise
    // a later edit to a standard pad would leak into its sibling after reload.
    const VERSION: &str = "input.pad_layout_version";
    if config.options.contains_key(VERSION) {
        return;
    }
    for (profile, layout) in LAYOUTS {
        let global = config.bindings(layout);
        let write = |options: &mut BTreeMap<String, String>, rows: Vec<RowOverride>| {
            let mut merged = BTreeMap::<_, Vec<_>>::new();
            for row in rows {
                if buttons(profile).any(|button| button == row.button) {
                    merged
                        .entry(row_key(profile, &row))
                        .or_default()
                        .extend(row.controls);
                }
            }
            for (key, mut controls) in merged {
                controls.sort_unstable();
                controls.dedup();
                options.entry(key).or_insert_with(|| {
                    serde_json::to_string(&controls).expect("serializable controls")
                });
            }
        };
        let globals = input::overrides_for(&layout.defaults(), global, &[]);
        let games: Vec<_> = config
            .game_bindings(layout)
            .iter()
            .map(|(game, rows)| {
                // A legacy file can contain several records for one row.
                (
                    game.clone(),
                    input::overrides_for(global, &input::effective(global, rows), rows),
                )
            })
            .collect();
        write(&mut config.options, globals);
        for (game, rows) in games {
            if rows
                .iter()
                .any(|row| buttons(profile).any(|b| b == row.button))
            {
                write(config.game_options.entry(game).or_default(), rows);
            }
        }
    }
    // Existing converter games sampled the MD bindings even with an SMS pad.
    // Carry explicit controls over to the SMS map, leaving converter Pause on MD.
    for game in config.game_options.keys().cloned().collect::<Vec<_>>() {
        if crate::launch::system_choice(config, &game) != Some(top_content::PBC_KEY)
            || crate::launch::pbc_option(config, &game, top_session::PbcLaunch::PAD) == Some("md3")
        {
            continue;
        }
        let stored = config
            .game_bindings
            .get(&game)
            .map_or(&[][..], Vec::as_slice);
        let existing = input::effective(&config.bindings, stored);
        let mut rows = input::overrides_for(&Layout::MegaDrive.defaults(), &existing, stored);
        rows.retain(|row| {
            buttons(Profile::SgPad).any(|b| b == row.button)
                && !config.game_sms_bindings.get(&game).is_some_and(|prior| {
                    prior
                        .iter()
                        .any(|r| r.port == row.port && r.button == row.button)
                })
        });
        if !rows.is_empty() {
            config
                .game_sms_bindings
                .entry(game)
                .or_default()
                .extend(rows);
        }
    }
    config.options.insert(VERSION.into(), "1".into());
}

fn buttons(profile: Profile) -> impl Iterator<Item = Button> {
    crate::library::ROWS
        .into_iter()
        .map(|(button, _)| button)
        .filter(move |button| {
            profile == Profile::Md6
                || matches!(
                    button,
                    Button::Up
                        | Button::Down
                        | Button::Left
                        | Button::Right
                        | Button::A
                        | Button::B
                )
        })
}

pub(super) fn rows(
    config: &Config,
    profile: Profile,
    layout: Layout,
    game: Option<&str>,
) -> Vec<Binding> {
    let local = game.and_then(|g| config.game_options.get(g));
    let mut overrides = Vec::new();
    for port in [Port::One, Port::Two] {
        for button in buttons(profile) {
            let key = profile.option_key(port as usize, button as u16);
            if let Some(controls) = local
                .and_then(|opts| opts.get(&key))
                .or_else(|| config.options.get(&key))
                .and_then(|value| serde_json::from_str::<Vec<Control>>(value).ok())
            {
                overrides.push(RowOverride::new(port, button, controls));
            }
        }
    }
    input::effective(&layout.defaults(), &overrides)
}

/// Save changed rows alone. Assigning a control can also displace another
/// action. Unchanged rows retain both their inheritance and their disk text.
pub(super) fn store(
    config: &mut Config,
    profile: Profile,
    game: Option<&str>,
    before: &[Binding],
    after: &[Binding],
) {
    let changes = input::overrides_for(before, after, &[]);
    if changes.is_empty() {
        return;
    }
    let options = if let Some(game) = game {
        config.game_options.entry(game.into()).or_default()
    } else {
        &mut config.options
    };
    for row in changes {
        options.insert(
            row_key(profile, &row),
            serde_json::to_string(&row.controls).expect("serializable controls"),
        );
    }
}
