// SPDX-License-Identifier: MPL-2.0
//! The global settings' `RetroAchievements` page.
//!
//! Pure view model and edits only: no dependency on `top-rcheevos` or
//! `top-achievements`. Passwords are masked in the field, cleared immediately
//! on submit, and redacted from [`std::fmt::Debug`].

use std::fmt;

use egui::{Key, Modifiers, RichText, TextEdit, Ui, accesskit::Live};

use super::{SettingsEdit, focus_ring};
use crate::design::{self, DARK, Tone, space, text};

/// Account authentication status shown on the `RetroAchievements` settings page.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AchievementsAuthStatus {
    #[default]
    SignedOut,
    Connecting,
    SignedIn,
    Error,
}

/// View model for the `RetroAchievements` settings page.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent account and HUD overlay preferences.
pub struct AchievementsSettingsPage {
    pub auth_status: AchievementsAuthStatus,
    pub username: String,
    pub hardcore_score: u64,
    pub softcore_score: u64,
    pub enabled: bool,
    pub hardcore: bool,
    pub unofficial: bool,
    pub encore: bool,
    pub spectator: bool,
    pub notifications: bool,
    pub challenge_indicators: bool,
    pub progress_indicators: bool,
    pub leaderboard_trackers: bool,
    pub rich_presence: bool,
    pub message: Option<String>,
    pub error: Option<String>,
    pub game_running: bool,
}

/// Edits emitted by the `RetroAchievements` settings page.
#[derive(Clone, Eq, PartialEq)]
pub enum AchievementsSettingsEdit {
    SignIn { username: String, password: String },
    SignOut,
    SetEnabled(bool),
    SetHardcore(bool),
    SetUnofficial(bool),
    SetEncore(bool),
    SetSpectator(bool),
    SetNotifications(bool),
    SetChallengeIndicators(bool),
    SetProgressIndicators(bool),
    SetLeaderboardTrackers(bool),
    SetRichPresence(bool),
}

impl fmt::Debug for AchievementsSettingsEdit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SignIn { username, .. } => f
                .debug_struct("SignIn")
                .field("username", username)
                .field("password", &"<redacted>")
                .finish(),
            Self::SignOut => f.write_str("SignOut"),
            Self::SetEnabled(v) => f.debug_tuple("SetEnabled").field(v).finish(),
            Self::SetHardcore(v) => f.debug_tuple("SetHardcore").field(v).finish(),
            Self::SetUnofficial(v) => f.debug_tuple("SetUnofficial").field(v).finish(),
            Self::SetEncore(v) => f.debug_tuple("SetEncore").field(v).finish(),
            Self::SetSpectator(v) => f.debug_tuple("SetSpectator").field(v).finish(),
            Self::SetNotifications(v) => f.debug_tuple("SetNotifications").field(v).finish(),
            Self::SetChallengeIndicators(v) => {
                f.debug_tuple("SetChallengeIndicators").field(v).finish()
            }
            Self::SetProgressIndicators(v) => {
                f.debug_tuple("SetProgressIndicators").field(v).finish()
            }
            Self::SetLeaderboardTrackers(v) => {
                f.debug_tuple("SetLeaderboardTrackers").field(v).finish()
            }
            Self::SetRichPresence(v) => f.debug_tuple("SetRichPresence").field(v).finish(),
        }
    }
}

/// Ephemeral form state held while the Settings window is open.
#[derive(Default)]
pub(super) struct State {
    username: String,
    password: String,
}

impl State {
    /// Clears any in-progress password buffer immediately.
    pub(super) fn clear_password(&mut self) {
        self.password.clear();
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        model: &AchievementsSettingsPage,
        edits: &mut Vec<SettingsEdit>,
    ) {
        ui.label(text::title("RetroAchievements"));
        ui.label(text::help(
            "Track achievements, leaderboards, and Rich Presence across supported games.",
        ));

        let mut enabled = model.enabled;
        let enabled_toggle = ui.add(design::Toggle::new(
            &mut enabled,
            "Enable RetroAchievements",
        ));
        focus_ring(ui, &enabled_toggle);
        if enabled_toggle.changed() {
            edits.push(SettingsEdit::Achievements(
                AchievementsSettingsEdit::SetEnabled(enabled),
            ));
        }

        if let Some(error) = &model.error {
            let response = ui.label(RichText::new(error).color(DARK.danger_text));
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
        }
        if let Some(message) = &model.message {
            let color = if model.auth_status == AchievementsAuthStatus::Connecting {
                DARK.accent_text
            } else {
                DARK.muted
            };
            let response = ui.label(RichText::new(message).color(color));
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
        }

        design::divider(ui, space::SM);

        if model.auth_status == AchievementsAuthStatus::SignedIn {
            self.clear_password();
            draw_signed_in(ui, model, edits);
        } else {
            self.draw_signed_out(ui, model, edits);
        }
    }

    fn draw_signed_out(
        &mut self,
        ui: &mut Ui,
        model: &AchievementsSettingsPage,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let connecting = model.auth_status == AchievementsAuthStatus::Connecting;
        let username_id = ui.make_persistent_id("ra username");
        let password_id = ui.make_persistent_id("ra password");
        let field_width = (ui.available_width() - space::MD).clamp(160., 340.);

        let can_submit =
            !connecting && !self.username.trim().is_empty() && !self.password.is_empty();
        let submit_key = can_submit
            && ui.memory(|memory| memory.has_focus(username_id) || memory.has_focus(password_id))
            && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));

        design::card().show(ui, |ui| {
            ui.label(text::label("Sign in"));
            ui.add_space(space::XS);

            let user_label = ui.label("Username");
            let mut user_field = TextEdit::singleline(&mut self.username)
                .id(username_id)
                .desired_width(field_width);
            if !ui.memory(|memory| memory.has_focus(username_id)) {
                user_field = user_field.hint_text("RetroAchievements username");
            }
            let user_response = ui.add(user_field).labelled_by(user_label.id);
            focus_ring(ui, &user_response);

            ui.add_space(space::XS);

            let pass_label = ui.label("Password");
            let mut pass_field = TextEdit::singleline(&mut self.password)
                .id(password_id)
                .password(true)
                .desired_width(field_width);
            if !ui.memory(|memory| memory.has_focus(password_id)) {
                pass_field = pass_field.hint_text("Password (never stored)");
            }
            let pass_response = ui.add(pass_field).labelled_by(pass_label.id);
            focus_ring(ui, &pass_response);

            ui.add_space(space::SM);

            let button_label = if connecting {
                "Connecting…"
            } else {
                "Sign in"
            };
            let submit = ui.add_enabled(can_submit, design::Button::primary(button_label));
            focus_ring(ui, &submit);

            if (submit.clicked() || submit_key) && can_submit {
                let username = self.username.trim().to_owned();
                let password = std::mem::take(&mut self.password);
                edits.push(SettingsEdit::Achievements(
                    AchievementsSettingsEdit::SignIn { username, password },
                ));
            }

            ui.add_space(space::XS);
            ui.label(text::help(
                "Your password is cleared immediately when you sign in and is never saved.",
            ));
        });
    }
}

fn draw_signed_in(ui: &mut Ui, model: &AchievementsSettingsPage, edits: &mut Vec<SettingsEdit>) {
    design::card().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label(&model.username));
            let _ = design::Chip::new("Signed in", Tone::Success).show(ui);
        });
        ui.add_space(space::XS);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(format!(
                    "Hardcore: {} pts",
                    format_points(model.hardcore_score)
                ))
                .color(crate::achievements::HARDCORE_GOLD),
            );
            ui.label(text::help("·"));
            ui.label(
                RichText::new(format!(
                    "Softcore: {} pts",
                    format_points(model.softcore_score)
                ))
                .color(crate::achievements::SOFTCORE_SILVER),
            );
        });
        ui.add_space(space::SM);
        let sign_out = ui.add(design::Button::secondary("Sign out"));
        focus_ring(ui, &sign_out);
        if sign_out.clicked() {
            edits.push(SettingsEdit::Achievements(
                AchievementsSettingsEdit::SignOut,
            ));
        }
    });

    design::divider(ui, space::SM);
    ui.label(text::label("Mode"));

    toggle_row(
        ui,
        model.hardcore,
        "Hardcore mode",
        Some("Disables savestate loading, rewind, cheats, and debugger features."),
        edits,
        AchievementsSettingsEdit::SetHardcore,
    );
    if model.game_running && !model.hardcore {
        let warning = ui.label(
            RichText::new(
                "Enabling Hardcore mode while a game is running requires a cold reboot/reset.",
            )
            .color(DARK.warning_text),
        );
        ui.ctx()
            .accesskit_node_builder(warning.id, |node| node.set_live(Live::Polite));
    } else if model.game_running && model.hardcore {
        ui.label(text::help(
            "Re-enabling Hardcore mode after turning it off mid-game requires a cold reboot/reset.",
        ));
    }

    toggle_row(
        ui,
        model.unofficial,
        "Unofficial achievements",
        Some("Include unofficial sets for testing and development."),
        edits,
        AchievementsSettingsEdit::SetUnofficial,
    );
    toggle_row(
        ui,
        model.encore,
        "Encore mode",
        Some("Allow previously unlocked achievements to trigger again locally."),
        edits,
        AchievementsSettingsEdit::SetEncore,
    );
    toggle_row(
        ui,
        model.spectator,
        "Spectator mode",
        Some("Evaluate achievements without submitting unlocks or scores."),
        edits,
        AchievementsSettingsEdit::SetSpectator,
    );

    draw_hud_overlay_toggles(ui, model, edits);
}

fn draw_hud_overlay_toggles(
    ui: &mut Ui,
    model: &AchievementsSettingsPage,
    edits: &mut Vec<SettingsEdit>,
) {
    design::divider(ui, space::SM);
    ui.label(text::label("HUD overlays"));
    ui.label(text::help(
        "Overlays are automatically hidden while the interface is hidden for capture.",
    ));

    toggle_row(
        ui,
        model.notifications,
        "Unlock notifications",
        None,
        edits,
        AchievementsSettingsEdit::SetNotifications,
    );
    toggle_row(
        ui,
        model.challenge_indicators,
        "Challenge indicators",
        None,
        edits,
        AchievementsSettingsEdit::SetChallengeIndicators,
    );
    toggle_row(
        ui,
        model.progress_indicators,
        "Progress indicators",
        None,
        edits,
        AchievementsSettingsEdit::SetProgressIndicators,
    );
    toggle_row(
        ui,
        model.leaderboard_trackers,
        "Leaderboard trackers",
        None,
        edits,
        AchievementsSettingsEdit::SetLeaderboardTrackers,
    );
    toggle_row(
        ui,
        model.rich_presence,
        "Rich Presence",
        None,
        edits,
        AchievementsSettingsEdit::SetRichPresence,
    );
}

fn toggle_row(
    ui: &mut Ui,
    current: bool,
    caption: &str,
    help: Option<&str>,
    edits: &mut Vec<SettingsEdit>,
    make_edit: fn(bool) -> AchievementsSettingsEdit,
) {
    let mut value = current;
    let response = ui.add(design::Toggle::new(&mut value, caption));
    focus_ring(ui, &response);
    if response.changed() {
        edits.push(SettingsEdit::Achievements(make_edit(value)));
    }
    if let Some(help) = help {
        ui.label(text::help(help));
    }
}

/// Formats a point total with ASCII thousands separators.
#[must_use]
pub(crate) fn format_points(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Pos2, RawInput, Rect, accesskit};

    fn run_page(
        ctx: &Context,
        state: &mut State,
        model: &AchievementsSettingsPage,
        events: Vec<Event>,
    ) -> (Vec<SettingsEdit>, accesskit::TreeUpdate) {
        let mut edits = Vec::new();
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(640., 640.))),
                focused: true,
                events,
                ..RawInput::default()
            },
            |ui| {
                state.draw(ui, model, &mut edits);
            },
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        (edits, tree)
    }

    fn node_center(tree: &accesskit::TreeUpdate, label: &str) -> Pos2 {
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label))
            .unwrap_or_else(|| panic!("node {label:?} not found"));
        let r = node.bounds().expect("node bounds");
        #[allow(clippy::cast_possible_truncation)]
        Pos2::new(
            f64::midpoint(r.x0, r.x1) as f32,
            f64::midpoint(r.y0, r.y1) as f32,
        )
    }

    fn click_at(pos: Pos2) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn password_is_masked_and_cleared_immediately_on_submit() {
        let ctx = Context::default();
        design::install(&ctx);
        ctx.enable_accesskit();

        let mut state = State {
            username: "player1".into(),
            password: "secret-password".into(),
        };
        let model = AchievementsSettingsPage {
            auth_status: AchievementsAuthStatus::SignedOut,
            error: Some("Invalid credentials.".into()),
            ..AchievementsSettingsPage::default()
        };

        let (_, tree) = run_page(&ctx, &mut state, &model, Vec::new());
        let has_error = tree.nodes.iter().any(|(_, node)| {
            node.value() == Some("Invalid credentials.")
                || node.label() == Some("Invalid credentials.")
        });
        assert!(has_error, "error text must be visible");

        let sign_in_pos = node_center(&tree, "Sign in");
        let (edits, _) = run_page(&ctx, &mut state, &model, click_at(sign_in_pos));
        assert_eq!(
            edits,
            vec![SettingsEdit::Achievements(
                AchievementsSettingsEdit::SignIn {
                    username: "player1".into(),
                    password: "secret-password".into(),
                }
            )]
        );
        assert!(
            state.password.is_empty(),
            "password buffer must be cleared immediately on submit"
        );

        let debug = format!("{:?}", edits[0]);
        assert!(
            !debug.contains("secret-password"),
            "Debug impl must redact password"
        );
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn signed_in_summary_shows_scores_and_mid_game_hardcore_warning() {
        let ctx = Context::default();
        design::install(&ctx);
        ctx.enable_accesskit();

        let mut state = State {
            username: String::new(),
            password: "stale".into(),
        };
        let model = AchievementsSettingsPage {
            auth_status: AchievementsAuthStatus::SignedIn,
            username: "alice".into(),
            hardcore_score: 12_345,
            softcore_score: 678,
            enabled: true,
            hardcore: false,
            game_running: true,
            ..AchievementsSettingsPage::default()
        };

        let (_, tree) = run_page(&ctx, &mut state, &model, Vec::new());
        assert!(state.password.is_empty(), "signed-in state clears password");

        let has_text = |needle: &str| {
            tree.nodes.iter().any(|(_, node)| {
                node.label().is_some_and(|s| s.contains(needle))
                    || node.value().is_some_and(|s| s.contains(needle))
            })
        };
        assert!(has_text("alice"));
        assert!(has_text("12,345 pts"));
        assert!(has_text("678 pts"));
        assert!(has_text("cold reboot/reset"));

        let hardcore_pos = node_center(&tree, "Hardcore mode");
        let (edits, _) = run_page(&ctx, &mut state, &model, click_at(hardcore_pos));
        assert_eq!(
            edits,
            vec![SettingsEdit::Achievements(
                AchievementsSettingsEdit::SetHardcore(true)
            )]
        );
    }

    #[test]
    fn signed_in_hud_toggles_and_sign_out_emit_edits() {
        let ctx = Context::default();
        design::install(&ctx);
        ctx.enable_accesskit();

        let mut state = State::default();
        let model = AchievementsSettingsPage {
            auth_status: AchievementsAuthStatus::SignedIn,
            username: "bob".into(),
            enabled: true,
            notifications: true,
            challenge_indicators: true,
            progress_indicators: true,
            leaderboard_trackers: true,
            rich_presence: true,
            ..AchievementsSettingsPage::default()
        };

        let (_, tree) = run_page(&ctx, &mut state, &model, Vec::new());
        let cases = [
            (
                "Unofficial achievements",
                AchievementsSettingsEdit::SetUnofficial(true),
            ),
            ("Encore mode", AchievementsSettingsEdit::SetEncore(true)),
            (
                "Spectator mode",
                AchievementsSettingsEdit::SetSpectator(true),
            ),
            (
                "Unlock notifications",
                AchievementsSettingsEdit::SetNotifications(false),
            ),
            (
                "Challenge indicators",
                AchievementsSettingsEdit::SetChallengeIndicators(false),
            ),
            (
                "Progress indicators",
                AchievementsSettingsEdit::SetProgressIndicators(false),
            ),
            (
                "Leaderboard trackers",
                AchievementsSettingsEdit::SetLeaderboardTrackers(false),
            ),
            (
                "Rich Presence",
                AchievementsSettingsEdit::SetRichPresence(false),
            ),
            ("Sign out", AchievementsSettingsEdit::SignOut),
        ];

        for (label, expected) in cases {
            let pos = node_center(&tree, label);
            let (edits, _) = run_page(&ctx, &mut state, &model, click_at(pos));
            assert_eq!(edits, vec![SettingsEdit::Achievements(expected)]);
        }
    }

    #[test]
    fn format_points_adds_commas() {
        assert_eq!(format_points(0), "0");
        assert_eq!(format_points(999), "999");
        assert_eq!(format_points(1_234), "1,234");
        assert_eq!(format_points(1_234_567), "1,234,567");
    }
}
