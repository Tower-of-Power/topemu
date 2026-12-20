// SPDX-License-Identifier: MPL-2.0
//! Pure-Rust `RetroAchievements` HUD overlays, status pill model, and drawer.
//!
//! Zero dependency on `top-rcheevos` or `top-achievements`. All HUD overlays
//! automatically suppress themselves when `Hide interface (for capture)` is active.

use egui::{
    Align, Button, CollapsingHeader, Color32, CornerRadius, Frame, Image, Layout, Margin,
    ProgressBar, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextureId, Ui, UiBuilder,
    accesskit::Live, vec2,
};

use crate::design::{self, DARK, Tone, radius, size, space, stroke, text};

/// Hardcore unlock / mastery gold accent (high contrast on `DARK.surface`).
pub const HARDCORE_GOLD: Color32 = Color32::from_rgb(0xf5, 0xc4, 0x51);
/// Subtle gold fill behind Hardcore badges.
pub const HARDCORE_GOLD_SUBTLE: Color32 = Color32::from_rgb(0x3a, 0x2e, 0x10);
/// Softcore unlock / mastery silver accent (high contrast on `DARK.surface`).
pub const SOFTCORE_SILVER: Color32 = Color32::from_rgb(0xc8, 0xd0, 0xdc);
/// Subtle silver fill behind Softcore badges.
pub const SOFTCORE_SILVER_SUBTLE: Color32 = Color32::from_rgb(0x28, 0x2e, 0x38);

const RICH_PRESENCE_PILL_MAX_CHARS: usize = 36;

/// High-level `RetroAchievements` session state for the status bar pill and menu.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AchievementsState {
    #[default]
    SignedOut,
    Connecting,
    Softcore,
    Hardcore,
    Ineligible,
    Offline,
}

impl AchievementsState {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SignedOut => "Signed out",
            Self::Connecting => "Connecting",
            Self::Softcore => "Softcore",
            Self::Hardcore => "Hardcore",
            Self::Ineligible => "Ineligible",
            Self::Offline => "Offline",
        }
    }

    #[must_use]
    pub const fn pill_label(self) -> &'static str {
        match self {
            Self::SignedOut => "RA: Signed out",
            Self::Connecting => "RA: Connecting",
            Self::Softcore => "RA: Softcore",
            Self::Hardcore => "RA: Hardcore",
            Self::Ineligible => "RA: Ineligible",
            Self::Offline => "RA: Offline",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::SignedOut => "Signed out of RetroAchievements. Click to open Achievements.",
            Self::Connecting => "Connecting to RetroAchievements. Click to open Achievements.",
            Self::Softcore => {
                "RetroAchievements Softcore mode is active. Click to open Achievements."
            }
            Self::Hardcore => {
                "RetroAchievements Hardcore mode is active. Click to open Achievements."
            }
            Self::Ineligible => {
                "This session is ineligible for RetroAchievements Hardcore mode. Click to open Achievements."
            }
            Self::Offline => "RetroAchievements is offline. Click to open Achievements.",
        }
    }

    /// The status line pill's text in the interface language (UX-B1).
    /// [`Self::pill_label`] stays the stable English text.
    #[must_use]
    pub fn pill_name(self) -> String {
        top_i18n::t!(match self {
            Self::SignedOut => "shell-ra-pill-signed-out",
            Self::Connecting => "shell-ra-pill-connecting",
            Self::Softcore => "shell-ra-pill-softcore",
            Self::Hardcore => "shell-ra-pill-hardcore",
            Self::Ineligible => "shell-ra-pill-ineligible",
            Self::Offline => "shell-ra-pill-offline",
        })
    }

    /// The pill's tooltip in the interface language (UX-B1).
    #[must_use]
    pub fn pill_description(self) -> String {
        top_i18n::t!(match self {
            Self::SignedOut => "shell-ra-signed-out-description",
            Self::Connecting => "shell-ra-connecting-description",
            Self::Softcore => "shell-ra-softcore-description",
            Self::Hardcore => "shell-ra-hardcore-description",
            Self::Ineligible => "shell-ra-ineligible-description",
            Self::Offline => "shell-ra-offline-description",
        })
    }

    #[must_use]
    pub const fn tone(self) -> Tone {
        match self {
            Self::SignedOut | Self::Softcore => Tone::Neutral,
            Self::Connecting => Tone::Accent,
            Self::Hardcore => Tone::Warning,
            Self::Ineligible | Self::Offline => Tone::Danger,
        }
    }
}

/// Compact status bar pill reading passed via [`crate::shell::ShellStatus`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StatusPill<'a> {
    pub state: AchievementsState,
    pub rich_presence: Option<&'a str>,
    pub detail: Option<&'a str>,
}

impl StatusPill<'_> {
    /// Visible label for the status bar pill, including a truncated Rich
    /// Presence snippet when present.
    #[must_use]
    pub fn pill_text(&self) -> String {
        let base = self.state.pill_name();
        let Some(rp) = self
            .rich_presence
            .map(str::trim)
            .filter(|text| !text.is_empty())
        else {
            return base;
        };
        let snippet = truncate_chars(rp, RICH_PRESENCE_PILL_MAX_CHARS);
        top_i18n::t!("shell-ra-pill-presence", pill = base, presence = snippet)
    }

    /// Hover tooltip text with full details and Rich Presence.
    #[must_use]
    pub fn tooltip_text(&self) -> String {
        let mut parts = vec![self.state.pill_description()];
        if let Some(detail) = self.detail.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(detail.to_owned());
        }
        if let Some(rp) = self.rich_presence.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(top_i18n::t!("shell-ra-rich-presence", presence = rp));
        }
        parts.join("\n")
    }
}

/// Concise notice when pause is rate-limited in Hardcore mode (`ADR-0005` §10.3).
#[must_use]
pub fn pause_lock_message(remaining_frames: u32, fps: f64) -> String {
    let unit = if remaining_frames == 1 {
        "frame"
    } else {
        "frames"
    };
    if fps.is_finite() && fps > 0.0 {
        let seconds = f64::from(remaining_frames) / fps;
        format!("Pause locked in Hardcore mode: wait {remaining_frames} {unit} ({seconds:.1} s).")
    } else {
        format!("Pause locked in Hardcore mode: wait {remaining_frames} {unit}.")
    }
}

/// Kind of in-game `RetroAchievements` toast notification.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ToastKind {
    #[default]
    Unlock,
    Mastery,
    LeaderboardSubmitted,
    Warning,
    Error,
}

/// One notification in the HUD toast queue.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Toast {
    pub kind: ToastKind,
    pub hardcore: bool,
    pub title: String,
    pub description: String,
    pub points: Option<u32>,
    pub badge: Option<TextureId>,
}

impl Toast {
    /// Accent color for the toast border and heading.
    #[must_use]
    pub const fn accent_color(&self) -> Color32 {
        match self.kind {
            ToastKind::Unlock | ToastKind::Mastery | ToastKind::LeaderboardSubmitted => {
                if self.hardcore {
                    HARDCORE_GOLD
                } else {
                    SOFTCORE_SILVER
                }
            }
            ToastKind::Warning => DARK.warning_text,
            ToastKind::Error => DARK.danger_text,
        }
    }

    /// Short header line naming the notification kind and mode.
    #[must_use]
    pub const fn kind_label(&self) -> &'static str {
        match (self.kind, self.hardcore) {
            (ToastKind::Unlock, true) => "Achievement Unlocked · Hardcore",
            (ToastKind::Unlock, false) => "Achievement Unlocked · Softcore",
            (ToastKind::Mastery, true) => "Game Mastered · Hardcore",
            (ToastKind::Mastery, false) => "Game Completed · Softcore",
            (ToastKind::LeaderboardSubmitted, true) => "Leaderboard Submitted · Hardcore",
            (ToastKind::LeaderboardSubmitted, false) => "Leaderboard Submitted",
            (ToastKind::Warning, _) => "RetroAchievements Notice",
            (ToastKind::Error, _) => "RetroAchievements Error",
        }
    }
}

/// A primed challenge achievement shown in the corner overlay.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChallengeIndicator {
    pub id: u32,
    pub title: String,
    pub badge: Option<TextureId>,
}

/// Measured achievement progress badge shown in the HUD.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProgressIndicator {
    pub id: u32,
    pub title: String,
    pub current: u32,
    pub target: u32,
    pub formatted: Option<String>,
    pub badge: Option<TextureId>,
}

impl ProgressIndicator {
    /// Formatted progress text, defaulting to `current / target`.
    #[must_use]
    pub fn display_value(&self) -> String {
        if let Some(formatted) = self
            .formatted
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            formatted.to_owned()
        } else {
            format!("{} / {}", self.current, self.target)
        }
    }
}

/// An active leaderboard tracker pill shown during an attempt.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LeaderboardTracker {
    pub id: u32,
    pub title: String,
    pub value: String,
}

/// View model for all non-blocking `RetroAchievements` viewport overlays.
#[derive(Clone, Debug, Default)]
pub struct HudModel<'a> {
    /// When `true` (`Hide interface (for capture)`), all overlays are suppressed.
    pub game_only: bool,
    pub toasts: &'a [Toast],
    pub challenges: &'a [ChallengeIndicator],
    pub progress: Option<&'a ProgressIndicator>,
    pub leaderboards: &'a [LeaderboardTracker],
}

/// Draws the non-blocking `RetroAchievements` overlays inside `area`.
///
/// Does nothing when [`HudModel::game_only`] is `true`.
pub fn show_hud(ui: &mut Ui, area: Rect, model: &HudModel<'_>) {
    if model.game_only {
        return;
    }
    let inset = area.shrink(space::LG);
    if inset.width() <= 0.0 || inset.height() <= 0.0 {
        return;
    }

    if !model.toasts.is_empty() {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("ra hud toasts")
                .max_rect(inset)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                for (index, toast) in model.toasts.iter().enumerate() {
                    ui.push_id(("ra toast", index, &toast.title), |ui| {
                        draw_toast(ui, toast);
                    });
                }
            },
        );
    }

    if let Some(progress) = model.progress {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("ra hud progress")
                .max_rect(inset)
                .layout(Layout::top_down(Align::Max)),
            |ui| {
                draw_progress_indicator(ui, progress);
            },
        );
    }

    if !model.challenges.is_empty() {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("ra hud challenges")
                .max_rect(inset)
                .layout(Layout::right_to_left(Align::Max)),
            |ui| {
                for challenge in model.challenges {
                    ui.push_id(("ra challenge", challenge.id), |ui| {
                        draw_challenge_icon(ui, challenge);
                    });
                }
            },
        );
    }

    if !model.leaderboards.is_empty() {
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("ra hud leaderboards")
                .max_rect(inset)
                .layout(Layout::bottom_up(Align::Min)),
            |ui| {
                for tracker in model.leaderboards {
                    ui.push_id(("ra tracker", tracker.id), |ui| {
                        draw_leaderboard_tracker(ui, tracker);
                    });
                }
            },
        );
    }
}

fn draw_toast(ui: &mut Ui, toast: &Toast) {
    let accent = toast.accent_color();
    overlay_frame(accent).show(ui, |ui| {
        ui.set_max_width(340.0);
        ui.horizontal_top(|ui| {
            badge_slot(ui, toast.badge, 40.0, accent, &toast.title);
            ui.vertical(|ui| {
                let kind = ui.label(
                    RichText::new(toast.kind_label())
                        .size(text::XS)
                        .color(accent),
                );
                ui.ctx()
                    .accesskit_node_builder(kind.id, |node| node.set_live(Live::Polite));
                ui.horizontal_wrapped(|ui| {
                    let title = ui.label(
                        RichText::new(&toast.title)
                            .font(text::semibold(text::BASE))
                            .color(DARK.strong),
                    );
                    ui.ctx()
                        .accesskit_node_builder(title.id, |node| node.set_live(Live::Polite));
                    if let Some(points) = toast.points {
                        ui.label(
                            RichText::new(format!("{points} pts"))
                                .size(text::XS)
                                .color(accent),
                        );
                    }
                });
                if !toast.description.is_empty() {
                    ui.label(text::help(&toast.description));
                }
            });
        });
    });
}

fn draw_progress_indicator(ui: &mut Ui, indicator: &ProgressIndicator) {
    let value = indicator.display_value();
    overlay_frame(DARK.border_strong).show(ui, |ui| {
        ui.horizontal(|ui| {
            badge_slot(
                ui,
                indicator.badge,
                24.0,
                DARK.accent_text,
                &indicator.title,
            );
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&indicator.title)
                        .size(text::XS)
                        .color(DARK.muted),
                );
                ui.label(
                    RichText::new(value)
                        .monospace()
                        .size(text::BASE)
                        .color(DARK.strong),
                );
            });
        });
    });
}

fn draw_challenge_icon(ui: &mut Ui, challenge: &ChallengeIndicator) {
    let frame = Frame::new()
        .fill(DARK.surface.gamma_multiply(0.92))
        .stroke(Stroke::new(stroke::HAIRLINE, HARDCORE_GOLD))
        .corner_radius(CornerRadius::same(radius::SM))
        .inner_margin(Margin::same(3));
    let response = frame
        .show(ui, |ui| {
            badge_slot(ui, challenge.badge, 28.0, HARDCORE_GOLD, &challenge.title);
        })
        .response;
    let response = response.on_hover_text(&challenge.title);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(format!("Active challenge: {}", challenge.title));
    });
}

fn draw_leaderboard_tracker(ui: &mut Ui, tracker: &LeaderboardTracker) {
    overlay_frame(DARK.border).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&tracker.title)
                    .size(text::SM)
                    .color(DARK.text),
            );
            ui.label(
                RichText::new(&tracker.value)
                    .monospace()
                    .size(text::SM)
                    .color(HARDCORE_GOLD),
            );
        });
    });
}

fn overlay_frame(border: Color32) -> Frame {
    Frame::new()
        .fill(DARK.surface.gamma_multiply(0.96))
        .stroke(Stroke::new(stroke::HAIRLINE, border))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::symmetric(10, 7))
        .shadow(design::shadow::POPUP)
}

fn badge_slot(ui: &mut Ui, badge: Option<TextureId>, edge: f32, accent: Color32, alt: &str) {
    if let Some(texture) = badge {
        ui.add(
            Image::new((texture, vec2(edge, edge)))
                .corner_radius(CornerRadius::same(radius::SM))
                .alt_text(alt),
        );
    } else {
        let (rect, response) = ui.allocate_exact_size(vec2(edge, edge), Sense::hover());
        ui.painter().rect(
            rect,
            CornerRadius::same(radius::SM),
            DARK.raised,
            Stroke::new(stroke::HAIRLINE, accent),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "RA",
            text::semibold((edge * 0.34).max(9.0)),
            accent,
        );
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(alt);
        });
    }
}

/// Empty states rendered by [`AchievementsDrawer`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DrawerEmptyState {
    #[default]
    SignedOut,
    NoGameLoaded,
    NoAchievements,
    Loading,
    OfflineError,
}

impl DrawerEmptyState {
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::SignedOut => "Signed out",
            Self::NoGameLoaded => "No game loaded",
            Self::NoAchievements => "No achievements for this game",
            Self::Loading => "Loading achievements…",
            Self::OfflineError => "RetroAchievements offline",
        }
    }

    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::SignedOut => {
                "Sign in under Settings → RetroAchievements to view and track achievements."
            }
            Self::NoGameLoaded => "Load a supported game to see its achievements and leaderboards.",
            Self::NoAchievements => {
                "This game does not have an achievement set for the loaded content hash."
            }
            Self::Loading => "Fetching game details and achievement progress.",
            Self::OfflineError => "Could not reach RetroAchievements right now.",
        }
    }
}

/// Grouping category inside the Achievements drawer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AchievementGroup {
    Unlocked,
    Active,
    #[default]
    Locked,
    Missable,
    Unofficial,
}

impl AchievementGroup {
    pub const ALL: [Self; 5] = [
        Self::Unlocked,
        Self::Active,
        Self::Locked,
        Self::Missable,
        Self::Unofficial,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unlocked => "Unlocked",
            Self::Active => "Active",
            Self::Locked => "Locked",
            Self::Missable => "Missable",
            Self::Unofficial => "Unofficial",
        }
    }
}

/// Filter chip selection inside the Achievements drawer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AchievementFilter {
    #[default]
    All,
    Unlocked,
    Active,
    Locked,
    Missable,
    Unofficial,
}

impl AchievementFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Unlocked,
        Self::Active,
        Self::Locked,
        Self::Missable,
        Self::Unofficial,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Unlocked => "Unlocked",
            Self::Active => "Active",
            Self::Locked => "Locked",
            Self::Missable => "Missable",
            Self::Unofficial => "Unofficial",
        }
    }

    #[must_use]
    pub const fn matches(self, group: AchievementGroup) -> bool {
        match self {
            Self::All => true,
            Self::Unlocked => matches!(group, AchievementGroup::Unlocked),
            Self::Active => matches!(group, AchievementGroup::Active),
            Self::Locked => matches!(group, AchievementGroup::Locked),
            Self::Missable => matches!(group, AchievementGroup::Missable),
            Self::Unofficial => matches!(group, AchievementGroup::Unofficial),
        }
    }
}

/// One achievement entry displayed inside the drawer.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AchievementEntry {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    pub group: AchievementGroup,
    pub unlocked_hardcore: bool,
    pub badge: Option<TextureId>,
    pub progress: Option<(u32, u32)>,
    pub progress_label: Option<String>,
    pub rarity: Option<String>,
}

/// One leaderboard entry displayed inside the drawer.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LeaderboardEntry {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub active: bool,
    pub best_score: Option<String>,
    pub current_value: Option<String>,
}

/// Game header shown at the top of the Achievements drawer.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GameHeader {
    pub title: String,
    pub icon: Option<TextureId>,
    pub hash: Option<String>,
    pub status: Option<String>,
    pub hardcore: bool,
    pub ineligible_reason: Option<String>,
    pub unlocked_count: u32,
    pub total_count: u32,
    pub earned_points: u32,
    pub total_points: u32,
    pub rich_presence: Option<String>,
}

/// View model passed to [`AchievementsDrawer::show`].
#[derive(Clone, Debug, Default)]
pub struct DrawerModel<'a> {
    pub empty_state: Option<DrawerEmptyState>,
    pub error_message: Option<&'a str>,
    pub header: Option<&'a GameHeader>,
    pub achievements: &'a [AchievementEntry],
    pub leaderboards: &'a [LeaderboardEntry],
}

/// Groups achievements in canonical [`AchievementGroup::ALL`] order after
/// applying `filter`, omitting empty groups.
#[must_use]
pub fn grouped_achievements(
    entries: &[AchievementEntry],
    filter: AchievementFilter,
) -> Vec<(AchievementGroup, Vec<&AchievementEntry>)> {
    AchievementGroup::ALL
        .into_iter()
        .filter(|group| filter.matches(*group))
        .filter_map(|group| {
            let items: Vec<&AchievementEntry> = entries
                .iter()
                .filter(|entry| entry.group == group)
                .collect();
            (!items.is_empty()).then_some((group, items))
        })
        .collect()
}

/// Computes mastery completion fraction clamped to `0.0..=1.0`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn mastery_fraction(header: &GameHeader) -> f32 {
    if header.total_count == 0 {
        return 0.0;
    }
    (header.unlocked_count as f32 / header.total_count as f32).clamp(0.0, 1.0)
}

/// Persistent UI state for the `RetroAchievements` drawer window.
#[derive(Clone, Debug, Default)]
pub struct AchievementsDrawer {
    pub open: bool,
    pub filter: AchievementFilter,
}

impl AchievementsDrawer {
    /// Opens the drawer window.
    pub fn show(&mut self, ctx: &egui::Context, model: &DrawerModel<'_>) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        let max_width = (ctx.content_rect().width() - 24.0).max(200.0);
        let max_height = (ctx.content_rect().height() - 24.0).max(200.0);
        egui::Window::new("Achievements")
            .id(egui::Id::unique("achievements drawer"))
            .open(&mut open)
            .default_size([440.0, 600.0])
            .min_size([320.0, 300.0])
            .max_width(max_width)
            .max_height(max_height)
            .resizable(true)
            .collapsible(true)
            .fade_in(false)
            .fade_out(false)
            .show(ctx, |ui| {
                self.show_contents(ui, model);
            });
        self.open = open;
    }

    /// Draws the drawer body into an arbitrary [`Ui`].
    pub fn show_contents(&mut self, ui: &mut Ui, model: &DrawerModel<'_>) {
        if let Some(header) = model.header {
            draw_game_header(ui, header);
            design::divider(ui, space::SM);
        }

        if let Some(empty) = model.empty_state {
            draw_empty_state(ui, empty, model.error_message);
            return;
        }

        ui.horizontal_wrapped(|ui| {
            for filter in AchievementFilter::ALL {
                let selected = self.filter == filter;
                let response = ui.add(Button::selectable(selected, filter.label()).small());
                design::focus_ring(ui, &response);
                if response.clicked() {
                    self.filter = filter;
                }
            }
        });
        ui.add_space(space::SM);

        let body_height = (ui.available_height()).max(120.0);
        ScrollArea::vertical()
            .id_salt("ra drawer scroll")
            .max_height(body_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let groups = grouped_achievements(model.achievements, self.filter);
                if groups.is_empty() {
                    ui.label(text::help("No achievements match this filter."));
                } else {
                    for (group, items) in groups {
                        let header = format!("{} ({})", group.label(), items.len());
                        let default_open = group != AchievementGroup::Unofficial;
                        CollapsingHeader::new(header)
                            .id_salt(("ra group", group.label()))
                            .default_open(default_open)
                            .show(ui, |ui| {
                                for entry in items {
                                    ui.push_id(("ra entry", entry.id), |ui| {
                                        draw_achievement_row(ui, entry);
                                        ui.add_space(space::XS);
                                    });
                                }
                            });
                    }
                }

                if !model.leaderboards.is_empty() {
                    design::divider(ui, space::SM);
                    ui.label(text::label("Leaderboards"));
                    ui.add_space(space::XS);
                    for entry in model.leaderboards {
                        ui.push_id(("ra leaderboard", entry.id), |ui| {
                            draw_leaderboard_row(ui, entry);
                            ui.add_space(space::XS);
                        });
                    }
                }
            });
    }
}

fn draw_empty_state(ui: &mut Ui, empty: DrawerEmptyState, error_message: Option<&str>) {
    design::card().show(ui, |ui| {
        ui.label(text::title(empty.title()));
        ui.add_space(space::XS);
        ui.label(text::help(empty.message()));
        if let Some(err) = error_message.filter(|s| !s.trim().is_empty()) {
            ui.add_space(space::XS);
            let response = ui.label(RichText::new(err).color(DARK.danger_text));
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_live(Live::Polite));
        }
    });
}

fn draw_game_header(ui: &mut Ui, header: &GameHeader) {
    let (accent, fill, mode_label) = if header.hardcore {
        (HARDCORE_GOLD, HARDCORE_GOLD_SUBTLE, "Hardcore")
    } else {
        (SOFTCORE_SILVER, SOFTCORE_SILVER_SUBTLE, "Softcore")
    };

    ui.horizontal_top(|ui| {
        badge_slot(ui, header.icon, 48.0, accent, &header.title);
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(text::title(&header.title));
                mode_badge(ui, mode_label, accent, fill);
            });
            ui.horizontal_wrapped(|ui| {
                if let Some(hash) = header.hash.as_deref().filter(|s| !s.is_empty()) {
                    ui.label(
                        RichText::new(hash)
                            .monospace()
                            .size(text::XS)
                            .color(DARK.muted),
                    );
                }
                if let Some(status) = header.status.as_deref().filter(|s| !s.is_empty()) {
                    ui.label(text::help(status));
                }
            });
        });
    });

    if let Some(reason) = header
        .ineligible_reason
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        ui.add_space(space::XS);
        Frame::new()
            .fill(DARK.warning_subtle)
            .stroke(Stroke::new(stroke::HAIRLINE, DARK.warning_text))
            .corner_radius(CornerRadius::same(radius::SM))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(reason)
                        .size(text::SM)
                        .color(DARK.warning_text),
                );
            });
    }

    ui.add_space(space::SM);
    let fraction = mastery_fraction(header);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let percent = (fraction * 100.0).round() as u32;
    let progress_text = format!(
        "{} / {} ({percent}%) · {} / {} pts",
        header.unlocked_count, header.total_count, header.earned_points, header.total_points
    );
    ui.add(
        ProgressBar::new(fraction)
            .desired_height(size::CHIP)
            .fill(accent)
            .corner_radius(CornerRadius::same(radius::SM))
            .text(RichText::new(progress_text).size(text::SM)),
    );

    if let Some(rp) = header
        .rich_presence
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        ui.add_space(space::XS);
        ui.label(text::help(format!("Rich Presence: {rp}")));
    }
}

fn draw_achievement_row(ui: &mut Ui, entry: &AchievementEntry) {
    let accent = if entry.group == AchievementGroup::Unlocked {
        if entry.unlocked_hardcore {
            HARDCORE_GOLD
        } else {
            SOFTCORE_SILVER
        }
    } else if entry.group == AchievementGroup::Missable {
        DARK.warning_text
    } else {
        DARK.border_strong
    };

    design::card().show(ui, |ui| {
        ui.horizontal_top(|ui| {
            badge_slot(ui, entry.badge, 40.0, accent, &entry.title);
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    let title_color = if entry.group == AchievementGroup::Locked {
                        DARK.text
                    } else {
                        DARK.strong
                    };
                    ui.label(
                        RichText::new(&entry.title)
                            .font(text::semibold(text::BASE))
                            .color(title_color),
                    );
                    let _ = design::Chip::new(&format!("{} pts", entry.points), Tone::Neutral)
                        .small()
                        .show(ui);
                    if entry.group == AchievementGroup::Unlocked {
                        let (label, fg, bg) = if entry.unlocked_hardcore {
                            ("Hardcore", HARDCORE_GOLD, HARDCORE_GOLD_SUBTLE)
                        } else {
                            ("Softcore", SOFTCORE_SILVER, SOFTCORE_SILVER_SUBTLE)
                        };
                        mode_badge(ui, label, fg, bg);
                    }
                });
                if !entry.description.is_empty() {
                    ui.label(text::help(&entry.description));
                }

                if let Some((current, target)) = entry.progress
                    && target > 0
                {
                    ui.add_space(space::XXS);
                    #[allow(clippy::cast_precision_loss)]
                    let frac = (current as f32 / target as f32).clamp(0.0, 1.0);
                    let label = entry
                        .progress_label
                        .clone()
                        .unwrap_or_else(|| format!("{current} / {target}"));
                    ui.add(
                        ProgressBar::new(frac)
                            .desired_height(14.0)
                            .fill(accent)
                            .corner_radius(CornerRadius::same(radius::SM))
                            .text(RichText::new(label).size(text::XS)),
                    );
                }

                if let Some(rarity) = entry.rarity.as_deref().filter(|s| !s.is_empty()) {
                    ui.label(RichText::new(rarity).size(text::XS).color(DARK.muted));
                }
            });
        });
    });
}

fn draw_leaderboard_row(ui: &mut Ui, entry: &LeaderboardEntry) {
    design::card().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(text::label(&entry.title));
            if entry.active {
                let _ = design::Chip::new("Active", Tone::Accent).small().show(ui);
            }
        });
        if !entry.description.is_empty() {
            ui.label(text::help(&entry.description));
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(best) = entry.best_score.as_deref().filter(|s| !s.is_empty()) {
                ui.label(
                    RichText::new(format!("Best: {best}"))
                        .monospace()
                        .size(text::SM)
                        .color(HARDCORE_GOLD),
                );
            }
            if let Some(current) = entry.current_value.as_deref().filter(|s| !s.is_empty()) {
                ui.label(
                    RichText::new(format!("Current: {current}"))
                        .monospace()
                        .size(text::SM)
                        .color(DARK.text),
                );
            }
        });
    });
}

fn mode_badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(stroke::HAIRLINE, fg))
        .corner_radius(CornerRadius::same(radius::FULL))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(text::XS).color(fg));
        });
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Pos2, RawInput, accesskit};

    fn tree_has(tree: &accesskit::TreeUpdate, needle: &str) -> bool {
        tree.nodes.iter().any(|(_, node)| {
            node.label().is_some_and(|s| s.contains(needle))
                || node.value().is_some_and(|s| s.contains(needle))
        })
    }

    fn run_headless(ctx: &Context, draw: impl FnMut(&mut Ui)) -> accesskit::TreeUpdate {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 720.))),
                focused: true,
                ..RawInput::default()
            },
            draw,
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }

    #[test]
    fn hardcore_gold_vs_softcore_silver_toast_accents() {
        let hardcore = Toast {
            kind: ToastKind::Unlock,
            hardcore: true,
            title: "First Victory".into(),
            description: "Clear stage 1.".into(),
            points: Some(10),
            badge: None,
        };
        let softcore = Toast {
            hardcore: false,
            ..hardcore.clone()
        };
        assert_eq!(hardcore.accent_color(), HARDCORE_GOLD);
        assert_eq!(softcore.accent_color(), SOFTCORE_SILVER);
        assert_ne!(hardcore.accent_color(), softcore.accent_color());
        assert!(hardcore.kind_label().contains("Hardcore"));
        assert!(softcore.kind_label().contains("Softcore"));
    }

    #[test]
    fn hud_overlays_render_and_suppress_in_game_only_mode() {
        let ctx = Context::default();
        design::install(&ctx);
        ctx.enable_accesskit();

        let toasts = [Toast {
            kind: ToastKind::Unlock,
            hardcore: true,
            title: "Boss Clear".into(),
            description: "Defeat the boss.".into(),
            points: Some(25),
            badge: None,
        }];
        let challenges = [ChallengeIndicator {
            id: 1,
            title: "No Damage".into(),
            badge: None,
        }];
        let progress = ProgressIndicator {
            id: 2,
            title: "Coins".into(),
            current: 42,
            target: 100,
            formatted: None,
            badge: None,
        };
        let leaderboards = [LeaderboardTracker {
            id: 3,
            title: "Speedrun".into(),
            value: "01:23.45".into(),
        }];
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));

        let visible_model = HudModel {
            game_only: false,
            toasts: &toasts,
            challenges: &challenges,
            progress: Some(&progress),
            leaderboards: &leaderboards,
        };
        let visible_tree = run_headless(&ctx, |ui| {
            show_hud(ui, area, &visible_model);
        });
        assert!(tree_has(&visible_tree, "Boss Clear"));
        assert!(tree_has(&visible_tree, "25 pts"));
        assert!(tree_has(&visible_tree, "42 / 100"));
        assert!(tree_has(&visible_tree, "Speedrun"));
        assert!(tree_has(&visible_tree, "01:23.45"));
        assert!(tree_has(&visible_tree, "No Damage"));

        let suppressed_model = HudModel {
            game_only: true,
            ..visible_model
        };
        let suppressed_tree = run_headless(&ctx, |ui| {
            show_hud(ui, area, &suppressed_model);
        });
        assert!(!tree_has(&suppressed_tree, "Boss Clear"));
        assert!(!tree_has(&suppressed_tree, "42 / 100"));
        assert!(!tree_has(&suppressed_tree, "Speedrun"));
        assert!(!tree_has(&suppressed_tree, "No Damage"));
    }

    #[test]
    fn status_pill_variants_and_rich_presence_snippet() {
        let variants = [
            (AchievementsState::SignedOut, "RA: Signed out"),
            (AchievementsState::Connecting, "RA: Connecting"),
            (AchievementsState::Softcore, "RA: Softcore"),
            (AchievementsState::Hardcore, "RA: Hardcore"),
            (AchievementsState::Ineligible, "RA: Ineligible"),
            (AchievementsState::Offline, "RA: Offline"),
        ];
        for (state, expected) in variants {
            let pill = StatusPill {
                state,
                rich_presence: None,
                detail: None,
            };
            assert_eq!(pill.pill_text(), expected);
        }

        let with_rp = StatusPill {
            state: AchievementsState::Hardcore,
            rich_presence: Some("Green Hill Zone Act 1 - Exploring the coast with 50 rings"),
            detail: None,
        };
        let text = with_rp.pill_text();
        assert!(text.starts_with("RA: Hardcore · Green Hill Zone"));
        assert!(text.ends_with('…'));
        assert!(
            with_rp
                .tooltip_text()
                .contains("Exploring the coast with 50 rings")
        );
    }

    #[test]
    fn pause_lock_message_formats_frames_and_seconds() {
        assert_eq!(
            pause_lock_message(120, 60.0),
            "Pause locked in Hardcore mode: wait 120 frames (2.0 s)."
        );
        assert_eq!(
            pause_lock_message(1, 0.0),
            "Pause locked in Hardcore mode: wait 1 frame."
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One fixture exercises the drawer across all filter states.
    fn drawer_grouping_filtering_and_empty_states() {
        let ctx = Context::default();
        design::install(&ctx);
        ctx.enable_accesskit();

        let entries = [
            AchievementEntry {
                id: 1,
                title: "Winner".into(),
                description: "Win the game.".into(),
                points: 50,
                group: AchievementGroup::Unlocked,
                unlocked_hardcore: true,
                badge: None,
                progress: None,
                progress_label: None,
                rarity: Some("18.4% unlocked".into()),
            },
            AchievementEntry {
                id: 2,
                title: "Collector".into(),
                description: "Collect 100 rings.".into(),
                points: 10,
                group: AchievementGroup::Active,
                unlocked_hardcore: false,
                badge: None,
                progress: Some((40, 100)),
                progress_label: None,
                rarity: None,
            },
            AchievementEntry {
                id: 3,
                title: "Hidden Gem".into(),
                description: "Find the secret room.".into(),
                points: 15,
                group: AchievementGroup::Missable,
                unlocked_hardcore: false,
                badge: None,
                progress: None,
                progress_label: None,
                rarity: None,
            },
            AchievementEntry {
                id: 4,
                title: "Locked One".into(),
                description: "Finish stage 5.".into(),
                points: 25,
                group: AchievementGroup::Locked,
                unlocked_hardcore: false,
                badge: None,
                progress: None,
                progress_label: None,
                rarity: None,
            },
            AchievementEntry {
                id: 5,
                title: "Draft Idea".into(),
                description: "Unofficial test.".into(),
                points: 0,
                group: AchievementGroup::Unofficial,
                unlocked_hardcore: false,
                badge: None,
                progress: None,
                progress_label: None,
                rarity: None,
            },
        ];
        let grouped = grouped_achievements(&entries, AchievementFilter::All);
        assert_eq!(grouped.len(), 5);
        assert_eq!(grouped[0].0, AchievementGroup::Unlocked);
        assert_eq!(grouped[4].0, AchievementGroup::Unofficial);

        let only_missable = grouped_achievements(&entries, AchievementFilter::Missable);
        assert_eq!(only_missable.len(), 1);
        assert_eq!(only_missable[0].1[0].title, "Hidden Gem");

        let header = GameHeader {
            title: "Sample Game".into(),
            icon: None,
            hash: Some("0123456789abcdef".into()),
            status: Some("Supported".into()),
            hardcore: true,
            ineligible_reason: None,
            unlocked_count: 1,
            total_count: 4,
            earned_points: 50,
            total_points: 100,
            rich_presence: Some("Stage 2".into()),
        };
        let leaderboards = [LeaderboardEntry {
            id: 9,
            title: "High Score".into(),
            description: "Highest score.".into(),
            active: true,
            best_score: Some("12,300".into()),
            current_value: Some("4,500".into()),
        }];
        let model = DrawerModel {
            empty_state: None,
            error_message: None,
            header: Some(&header),
            achievements: &entries,
            leaderboards: &leaderboards,
        };

        let mut drawer = AchievementsDrawer {
            open: true,
            filter: AchievementFilter::All,
        };
        let tree = run_headless(&ctx, |ui| {
            drawer.show_contents(ui, &model);
        });
        assert!(tree_has(&tree, "Sample Game"));
        assert!(tree_has(&tree, "1 / 4 (25%)"));
        assert!(tree_has(&tree, "Winner"));
        assert!(tree_has(&tree, "Collector"));
        assert!(tree_has(&tree, "Hidden Gem"));
        assert!(tree_has(&tree, "High Score"));
        assert!(tree_has(&tree, "12,300"));

        drawer.filter = AchievementFilter::Missable;
        let filtered_tree = run_headless(&ctx, |ui| {
            drawer.show_contents(ui, &model);
        });
        assert!(tree_has(&filtered_tree, "Hidden Gem"));
        assert!(!tree_has(&filtered_tree, "Winner"));

        for empty in [
            DrawerEmptyState::SignedOut,
            DrawerEmptyState::NoGameLoaded,
            DrawerEmptyState::NoAchievements,
            DrawerEmptyState::Loading,
            DrawerEmptyState::OfflineError,
        ] {
            let empty_model = DrawerModel {
                empty_state: Some(empty),
                error_message: (empty == DrawerEmptyState::OfflineError).then_some("Timed out."),
                ..DrawerModel::default()
            };
            let empty_tree = run_headless(&ctx, |ui| {
                drawer.show_contents(ui, &empty_model);
            });
            assert!(tree_has(&empty_tree, empty.title()));
        }
    }
}
