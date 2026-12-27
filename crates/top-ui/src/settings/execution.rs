// SPDX-License-Identifier: MPL-2.0
//! Host-side launch preferences. A single supported profile needs no picker.

use super::{SettingsEdit, System, Ui, text};
use top_host_api::ExecutionProfile;
use top_i18n::t;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionEdit {
    Choose {
        system: System,
        game: Option<String>,
        choice: Option<ExecutionProfile>,
        restart: bool,
    },
    Mute(System, bool),
}

#[allow(clippy::struct_excessive_bools)] // Independent preference, scope and session state.
pub struct ExecutionPage {
    /// A paired cartridge appears on the cartridge page but starts as 32X CD.
    pub page: System,
    pub system: System,
    pub game: Option<String>,
    pub choices: Vec<ExecutionProfile>,
    pub selected: ExecutionProfile,
    /// Localized differences for this board, including a paired 32X CD.
    pub fast_note: Option<String>,
    pub inherited: bool,
    pub locked: bool,
    pub running: bool,
    pub muted: bool,
}

impl ExecutionPage {
    fn choose(&self, choice: Option<ExecutionProfile>, restart: bool) -> SettingsEdit {
        SettingsEdit::Execution(ExecutionEdit::Choose {
            system: self.system,
            game: self.game.clone(),
            choice,
            restart,
        })
    }

    pub(super) fn show(&self, ui: &mut Ui, edits: &mut Vec<SettingsEdit>) {
        if self.choices.len() > 1 {
            ui.label(text::label(t!("execution-profile")));
            ui.add_enabled_ui(!self.locked, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for &profile in &self.choices {
                        let label = profile_label(profile);
                        if self.running && profile != self.selected {
                            ui.menu_button(label, |ui| {
                                ui.label(t!("execution-restart-help"));
                                if ui.button(t!("execution-restart")).clicked() {
                                    edits.push(self.choose(Some(profile), true));
                                    ui.close();
                                }
                                if ui.button(t!("execution-next")).clicked() {
                                    edits.push(self.choose(Some(profile), false));
                                    ui.close();
                                }
                            });
                        } else if ui
                            .selectable_label(!self.inherited && self.selected == profile, label)
                            .clicked()
                        {
                            edits.push(self.choose(Some(profile), false));
                        }
                    }
                    if self.game.is_some()
                        && ui
                            .selectable_label(self.inherited, t!("settings-use-global"))
                            .clicked()
                    {
                        edits.push(self.choose(None, false));
                    }
                });
            });
            ui.label(text::help(if self.locked {
                t!("execution-locked")
            } else {
                t!("execution-help")
            }));
        }
        if (self.selected == ExecutionProfile::Fast
            || self.choices.contains(&ExecutionProfile::Fast))
            && let Some(note) = &self.fast_note
        {
            ui.label(text::help(note));
        }
        let mut muted = self.muted;
        if ui
            .checkbox(
                &mut muted,
                t!("execution-mute", system = self.system.info().short),
            )
            .changed()
        {
            edits.push(SettingsEdit::Execution(ExecutionEdit::Mute(
                self.system,
                muted,
            )));
        }
    }
}

/// The localized name shared by Settings, suggestions and launch errors.
#[must_use]
pub fn profile_label(profile: ExecutionProfile) -> String {
    match profile {
        ExecutionProfile::Exact => t!("execution-exact"),
        ExecutionProfile::Play => t!("execution-play"),
        ExecutionProfile::Fast => t!("execution-fast"),
    }
}

/// Keep unrecognized preferences visible so a player can identify the value.
#[must_use]
pub fn profile_key_label(key: &str) -> String {
    use ExecutionProfile::{Exact, Fast, Play};
    [Exact, Play, Fast]
        .into_iter()
        .find(|profile| profile.key() == key)
        .map_or_else(|| key.to_owned(), profile_label)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileAction {
    SwitchLive,
    Restart,
    NextLaunch,
    NotNow,
    Mute,
}

pub struct ProfileBanner {
    /// Each offer gets its own widgets. A press on an old offer cannot
    /// activate a new one when the button is released.
    pub id: (u64, u64),
    pub next: ExecutionProfile,
    pub live: bool,
    pub saving: &'static str,
    pub differences: &'static [&'static str],
}

impl ProfileBanner {
    /// A floating area leaves the game and its keyboard focus alone. Do
    /// not offer a tradeoff if any part of the explanation is missing.
    #[must_use]
    pub fn show(&self, ui: &Ui) -> Option<ProfileAction> {
        let locale = top_i18n::active();
        if !locale.has_message(self.saving)
            || self.differences.iter().any(|id| !locale.has_message(id))
        {
            return None;
        }
        let id = egui::Id::unique(("execution offer", self.id));
        let room = ui.ctx().content_rect().size();
        let mut action = None;
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, [0., -16.])
            .movable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width((room.x - 56.).clamp(96., 480.));
                    egui::ScrollArea::vertical()
                        .max_height((room.y - 56.).max(60.))
                        .show(ui, |ui| {
                            ui.label(text::label(t!("execution-slowdown")));
                            ui.label(locale.t(self.saving));
                            for difference in self.differences {
                                ui.label(format!("• {}", locale.t(difference)));
                            }
                            ui.add_space(super::space::SM);
                            action = self.buttons(ui, id);
                        });
                });
            });
        action
    }

    fn buttons(&self, ui: &mut Ui, id: egui::Id) -> Option<ProfileAction> {
        use crate::design::Button;
        let choosing = ui.data(|data| data.get_temp::<bool>(id).unwrap_or_default());
        if choosing {
            ui.label(t!("execution-restart-help"));
        }
        ui.horizontal_wrapped(|ui| {
            if choosing {
                if ui
                    .add(Button::primary(&t!("execution-restart")).small())
                    .clicked()
                {
                    return Some(ProfileAction::Restart);
                }
                if ui
                    .add(Button::secondary(&t!("execution-next")).small())
                    .clicked()
                {
                    return Some(ProfileAction::NextLaunch);
                }
                if ui
                    .add(Button::ghost(&t!("execution-back")).small())
                    .clicked()
                {
                    ui.data_mut(|data| data.insert_temp(id, false));
                }
            } else {
                let switch = t!("execution-switch", profile = profile_label(self.next));
                if ui.add(Button::primary(&switch).small()).clicked() {
                    if self.live {
                        return Some(ProfileAction::SwitchLive);
                    }
                    ui.data_mut(|data| data.insert_temp(id, true));
                }
                if ui
                    .add(Button::secondary(&t!("execution-not-now")).small())
                    .clicked()
                {
                    return Some(ProfileAction::NotNow);
                }
                if ui
                    .add(Button::ghost(&t!("execution-do-not-ask")).small())
                    .clicked()
                {
                    return Some(ProfileAction::Mute);
                }
            }
            None
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiBridge, UiEvent, UiInput, accesskit};

    fn frame(
        bridge: &mut UiBridge,
        banner: &ProfileBanner,
        click: Option<accesskit::NodeId>,
    ) -> (accesskit::TreeUpdate, Option<ProfileAction>) {
        let mut action = None;
        let tree = render(bridge, click, |ui| {
            action = action.or(banner.show(ui));
        });
        (tree, action)
    }

    fn render(
        bridge: &mut UiBridge,
        click: Option<accesskit::NodeId>,
        draw: impl FnMut(&mut Ui),
    ) -> accesskit::TreeUpdate {
        let input = UiInput {
            size: [720, 480],
            scale: 1.,
            time: 1.,
            focused: true,
        };
        let event = click.map(|target_node| {
            UiEvent::Accessibility(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_node,
                target_tree: accesskit::TreeId::ROOT,
                data: None,
            })
        });
        let mut output = bridge.run(input, event, draw);
        // This fixture reads the accessibility tree without a painter.
        output.textures.clear();
        assert!(output.text_input.is_none());
        output.accessibility.unwrap()
    }

    fn click(bridge: &mut UiBridge, banner: &ProfileBanner, label: &str) -> Option<ProfileAction> {
        let (tree, action) = frame(bridge, banner, None);
        assert_eq!(action, None);
        let id = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("missing button {label}"))
            .0;
        frame(bridge, banner, Some(id)).1
    }

    #[test]
    fn localized_profiles_keep_their_keys_and_match_family_labels() {
        use ExecutionProfile::{Exact, Fast, Play};
        for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            let labels = top_i18n::with_locale(&locale, || {
                assert_eq!(profile_key_label("future"), "future");
                [(Exact, "exact"), (Play, "play"), (Fast, "fast")].map(|(profile, key)| {
                    assert_eq!(profile.key(), key);
                    let label = profile_label(profile);
                    assert_eq!(profile_key_label(key), label);
                    label
                })
            });
            let [accurate, balanced, fastest] = &labels;
            assert_ne!(balanced, fastest);
            // These native schedules predate ADR-0076. Their internal Play
            // variant implements the approximate Fast profile.
            for prefix in [
                "option-32xcd-profile",
                "option-jag-execution-profile",
                "option-tdo-execution",
            ] {
                assert_eq!(&locale.t(&format!("{prefix}-exact")), accurate, "{tag}");
                assert_eq!(&locale.t(&format!("{prefix}-play")), fastest, "{tag}");
            }
            for id in [
                "md-cartfx-requires-play",
                "md-pro-requires-play",
                "md-m92-requires-play",
                "execution-strict-video-requires-exact",
            ] {
                assert!(locale.t(id).contains(fastest), "{tag}: {id}");
            }
            assert!(t!(locale => "jaguar-state-requires-play", slot = 1).contains(fastest));
            if tag == "en-US" {
                assert_eq!(labels, ["Accurate", "Balanced", "Fastest"]);
            }
        }
    }

    #[test]
    fn fastest_disclosure_follows_the_board_choices_and_selection() {
        use ExecutionProfile::{Exact, Fast};
        let mut bridge = UiBridge::default();
        bridge.set_locale(top_i18n::LocaleSnapshot::source());
        let note = bridge.locale().t("execution-fast-note-x32cd");
        let mut page = ExecutionPage {
            page: System::S32x,
            system: System::X32Cd,
            game: Some("paired".into()),
            choices: vec![Exact, Fast],
            selected: Exact,
            fast_note: Some(note.clone()),
            inherited: true,
            locked: false,
            running: false,
            muted: false,
        };
        let mut edits = Vec::new();
        let count = |tree: &accesskit::TreeUpdate, label: &str| {
            tree.nodes
                .iter()
                .filter(|(_, n)| n.label().or(n.value()) == Some(label))
                .count()
        };
        let tree = render(&mut bridge, None, |ui| page.show(ui, &mut edits));
        assert_eq!(count(&tree, "Accurate"), 1);
        assert_eq!(count(&tree, "Balanced"), 0);
        assert_eq!(count(&tree, &note), 1);
        let fast = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Fastest"))
            .unwrap()
            .0;
        render(&mut bridge, Some(fast), |ui| page.show(ui, &mut edits));
        assert_eq!(edits, [page.choose(Some(Fast), false)]);

        page.selected = Fast;
        page.inherited = false;
        page.locked = true;
        let tree = render(&mut bridge, None, |ui| page.show(ui, &mut edits));
        assert_eq!(count(&tree, &note), 1);
        page.choices = vec![Exact];
        page.selected = Exact;
        page.muted = true;
        let tree = render(&mut bridge, None, |ui| page.show(ui, &mut edits));
        assert_eq!(count(&tree, "Fastest"), 0);
        assert_eq!(count(&tree, &note), 0);
    }

    #[test]
    fn banner_buttons_require_an_explicit_restart_or_deferral_only_for_a_cold_switch() {
        let mut bridge = UiBridge::default();
        bridge.set_locale(top_i18n::LocaleSnapshot::source());
        let mut banner = ProfileBanner {
            id: (1, 1),
            next: ExecutionProfile::Play,
            live: true,
            saving: "execution-help",
            differences: &[],
        };
        // First pass measures the floating area.
        assert_eq!(frame(&mut bridge, &banner, None).1, None);
        for (button, action) in [
            ("Not now", ProfileAction::NotNow),
            ("Do not ask me again", ProfileAction::Mute),
            ("Switch to Balanced", ProfileAction::SwitchLive),
        ] {
            assert_eq!(click(&mut bridge, &banner, button), Some(action));
        }
        banner.live = false;
        banner.id.1 += 1;
        banner.next = ExecutionProfile::Fast;
        banner.saving = "execution-fast-saving";
        banner.differences = &["execution-fast-note-tdo", "execution-exact"];
        frame(&mut bridge, &banner, None);
        let (tree, _) = frame(&mut bridge, &banner, None);
        for line in [
            bridge.locale().t(banner.saving),
            format!("• {}", bridge.locale().t(banner.differences[0])),
            "• Accurate".to_owned(),
        ] {
            assert_eq!(
                tree.nodes
                    .iter()
                    .filter(|(_, n)| n.label().or(n.value()) == Some(line.as_str()))
                    .count(),
                1
            );
        }
        assert_eq!(click(&mut bridge, &banner, "Switch to Fastest"), None);
        assert_eq!(
            click(&mut bridge, &banner, "Apply on next launch"),
            Some(ProfileAction::NextLaunch)
        );
        assert_eq!(
            click(&mut bridge, &banner, "Save battery & restart now"),
            Some(ProfileAction::Restart)
        );
        banner.differences = &["missing-execution-disclosure"];
        let (tree, _) = frame(&mut bridge, &banner, None);
        let saving = bridge.locale().t(banner.saving);
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, n)| n.label().or(n.value()) == Some(saving.as_str()))
        );
    }
}
