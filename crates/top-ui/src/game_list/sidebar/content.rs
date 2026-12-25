// SPDX-License-Identifier: MPL-2.0
use std::fmt::Write as _;

mod player;

use egui::{Frame, Id, Rect, Response, ScrollArea, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use top_i18n::t;

use super::{HERO_HEIGHT, Model, Output, Sidebar, THUMB_HEIGHT, Tab, chevron};
use crate::{
    design::{self, Button, Chip, DARK, Elevation, Skeleton, Tone, space, text},
    game_list::{
        AddedPack, AttachChoice, CartridgeHashes, Compatibility, DiscTargetChoice, Game, GameId,
        GameListCommand, SidebarVariant, System, cover, disc_actions, format_size,
        media::{self, ImageVariant},
        system_color,
    },
    pad::PadAction,
};

/// The cover in the game hero.
const COVER: Vec2 = Vec2::new(76., 106.);
/// How far the hero's cover reaches up into the backdrop band.
const COVER_OVERLAP: f32 = 56.;

pub(super) struct Panel<'a> {
    pub state: &'a mut Sidebar,
    pub id: Id,
    pub sheet: bool,
    pub controls: &'a mut Vec<Id>,
}

impl Panel<'_> {
    fn sense(&self, ui: &Ui, id: Id, tab: bool) -> (Sense, bool) {
        let accessible = ui
            .input(|input| input.has_accesskit_action_request(id, egui::accesskit::Action::Focus));
        let sense = if self.sheet || tab || accessible || ui.memory(|m| m.has_focus(id)) {
            Sense::click()
        } else {
            Sense::CLICK
        };
        (sense, accessible)
    }

    fn register(&mut self, ui: &Ui, response: &Response, accessible: bool) {
        if response.enabled() {
            self.controls.push(response.id);
        }
        if response.clicked() || accessible {
            response.request_focus();
        }
        crate::settings::keep_in_view(ui, response);
    }

    fn button(
        &mut self,
        ui: &mut Ui,
        key: impl egui::AsIdSalt,
        button: Button<'_>,
        tab: bool,
    ) -> Response {
        let id = self.id.with(key);
        let (sense, accessible) = self.sense(ui, id, tab);
        let response = ui.add(button.interaction(id, sense));
        self.register(ui, &response, accessible);
        response
    }

    pub fn draw(&mut self, ui: &mut Ui, model: &Model<'_>) -> Output {
        let (fold, mut command) = self.hero(ui, model);
        let more = self.controls.pop_if(|id| *id == self.id.with("more"));
        self.compatibility(ui, model);
        self.pictures(ui, model);
        let tab = self.tabs(ui, model.game);
        ui.add_space(space::SM);
        let mut select_version = None;
        match tab {
            Tab::Details => {
                let target = self.disc_system(ui, model.game);
                command = command.or(target);
                let attach = self.attached(ui, model);
                command = command.or(attach);
                select_version = self.details(ui, model);
            }
            Tab::Soundtrack => self.soundtrack(ui, model),
            Tab::Hacks => command = command.or_else(|| self.hacks(ui, model)),
            Tab::Cheats => cheats(ui, model),
            Tab::Saves => command = command.or_else(|| self.saves(ui, model)),
        }
        self.controls.extend(more);
        self.controls.extend(fold.enabled().then_some(fold.id));
        Output {
            command,
            fold: fold.clicked(),
            collection: false,
            select_version,
        }
    }

    /// The game hero (UX-C3): the backdrop band across the top, the cover
    /// overlapping its bottom edge, and beside the cover the title, the
    /// system, year, region and publisher, and Play. Returns the fold (or
    /// Back) button and the command Play or the "…" menu chose.
    fn hero(&mut self, ui: &mut Ui, model: &Model<'_>) -> (Response, Option<GameListCommand>) {
        let game = model.game;
        let width = ui.available_width();
        let (band, _) = ui.allocate_exact_size(vec2(width, HERO_HEIGHT), Sense::hover());
        paint_backdrop(ui.painter(), band, model);
        let fold = self.fold_button(ui, band);
        let short = game.catalogue_system.info().short;
        let mut command = None;
        ui.add_space(space::SM);
        ui.horizontal_top(|ui| {
            ui.add_space(space::MD);
            let art = Rect::from_min_size(
                pos2(ui.cursor().left(), band.bottom() - COVER_OVERLAP),
                COVER,
            );
            let below = (art.bottom() - ui.cursor().top()).max(0.);
            ui.allocate_exact_size(vec2(COVER.x, below), Sense::hover());
            let painter = ui.painter();
            painter.add(
                Elevation::Floating
                    .shadow()
                    .as_shape(art, design::radius::SM),
            );
            media::paint_cover(painter, art, game, model.cover);
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width());
                ui.label(text::HEADING.paragraph(&game.title));
                ui.horizontal_wrapped(|ui| {
                    Chip::new(short, Tone::Neutral).small().show(ui);
                    if let Some(console) = &game.details.console_badge {
                        Chip::new(console, Tone::Accent).small().show(ui);
                    }
                    if game.details.sgb_enhanced {
                        let sgb = t!("library-badge-sgb-enhanced");
                        Chip::new(&sgb, Tone::Accent).small().show(ui);
                    }
                    if let Some(year) = game.details.year {
                        ui.label(text::help(year.to_string()));
                    }
                    if let Some(region) = &game.region {
                        for region in region.split(", ") {
                            Chip::new(region, Tone::Neutral).small().show(ui);
                        }
                    }
                    if let Some(publisher) = &game.details.publisher {
                        ui.label(text::help(publisher));
                    }
                });
                ui.add_space(space::XS);
                command = self.play_actions(ui, model);
            });
        });
        (fold, command)
    }

    /// The fold button at the band's top right, or Back at its top left in
    /// the narrow sheet.
    fn fold_button(&self, ui: &Ui, band: Rect) -> Response {
        let id = self.id.with("fold");
        let text = if self.sheet {
            t!("library-details-back")
        } else {
            t!("library-details-fold")
        };
        let (sense, accessible) = self.sense(ui, id, false);
        let rect = if self.sheet {
            Rect::from_min_size(band.min + vec2(8., 8.), vec2(56., 30.))
        } else {
            Rect::from_min_size(band.right_top() + vec2(-38., 8.), vec2(30., 30.))
        };
        let response = ui.interact(rect, id, sense);
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &text));
        if response.clicked() || accessible {
            response.request_focus();
        }
        if self.sheet {
            ui.painter()
                .rect_filled(rect, design::radius::MD, DARK.raised);
            crate::i18n::paint_text(
                ui.painter(),
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text.as_str(),
                design::text::semibold(design::text::SM),
                DARK.text,
            );
            design::focus_ring(ui, &response);
        } else {
            chevron(ui, &response, true);
        }
        response.on_hover_text(text)
    }

    fn play_actions(&mut self, ui: &mut Ui, model: &Model<'_>) -> Option<GameListCommand> {
        let mut command = None;
        let game = model.game;
        ui.horizontal(|ui| {
            let play = ui
                .add_enabled_ui(!game.details.missing, |ui| {
                    let width = (ui.available_width() - 42. - ui.spacing().item_spacing.x).max(0.);
                    let play = t!("library-play");
                    self.button(ui, "play", Button::primary(&play).min_width(width), true)
                })
                .inner;
            if play.clicked() {
                command = Some(GameListCommand::Launch(game.id));
            }
            let more = self.button(ui, "more", Button::secondary("…").min_width(42.), false);
            more.widget_info(|| {
                WidgetInfo::labeled(egui::Role::Button, true, t!("library-more-actions"))
            });
            if self.state.enter && !ui.is_sizing_pass() {
                self.state.enter = false;
                if play.enabled() {
                    play.request_focus();
                } else {
                    more.request_focus();
                }
                ui.ctx().request_repaint();
            }
            if let Some(action) = more_menu(ui, &more, model) {
                command = Some(action);
            }
        });
        command
    }

    fn compatibility(&mut self, ui: &mut Ui, model: &Model<'_>) {
        ui.add_space(space::SM);
        let record = model.database.and_then(|db| db.compatibility.as_ref());
        Frame::new()
            .fill(DARK.raised)
            .corner_radius(design::radius::MD)
            .inner_margin(space::MD)
            .show(ui, |ui| {
                ui.label(text::label(t!("library-field-compatibility")));
                if let Some(state) = model.state {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::hover());
                    state.paint(ui.painter(), rect.left_center(), true);
                    ui.label(state.meaning());
                }
                if let Some(record) = record {
                    if let Some(note) = &record.note {
                        ui.label(note);
                    }
                    if let Some(byline) = tested_by(record) {
                        ui.label(text::help(byline));
                    }
                    if let Some(issues) = &record.issues {
                        ui.horizontal_wrapped(|ui| {
                            for label in issues {
                                Chip::new(label, Tone::Warning).small().show(ui);
                            }
                        });
                    }
                }
                let issue = record
                    .and_then(|record| record.issue_url.as_deref())
                    .filter(|url| games_issue(url));
                ui.horizontal_wrapped(|ui| {
                    let view_report = t!("library-compat-view-report");
                    if let Some(url) = issue
                        && self
                            .button(
                                ui,
                                "view report",
                                Button::secondary(&view_report).small(),
                                false,
                            )
                            .clicked()
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                    let report_label = t!("library-compat-report");
                    let report = ui
                        .add_enabled_ui(issue.is_some() || model.hashes.is_some(), |ui| {
                            self.button(
                                ui,
                                "report problem",
                                Button::secondary(&report_label).small(),
                                false,
                            )
                        })
                        .inner;
                    let report = match (issue, model.report_log) {
                        (None, Some(_)) => {
                            report.on_hover_text(t!("library-compat-report-new-with-log"))
                        }
                        (None, None) => report.on_hover_text(t!("library-compat-report-new")),
                        (Some(_), Some(_)) => {
                            report.on_hover_text(t!("library-compat-report-existing-with-log"))
                        }
                        (Some(_), None) => report,
                    };
                    if report.clicked() {
                        if let Some(issue) = issue {
                            if let Some(name) = model.report_log {
                                ui.ctx().copy_text(diagnostic_log_line(name));
                            }
                            ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                                "{issue}#new_comment_field"
                            )));
                        } else if let Some(hashes) = model.hashes {
                            ui.ctx().copy_text(report_title(model.game));
                            ui.ctx().open_url(egui::OpenUrl::new_tab(report_form(
                                model.game,
                                hashes,
                                model.report_log,
                            )));
                        }
                    }
                });
            });
    }

    /// The filmstrip (UX-C3): every picture at [`THUMB_HEIGHT`] in its own
    /// aspect ratio, in a row that scrolls sideways. Clicking one, or Enter
    /// or a pad's Confirm on it, opens the viewer there.
    fn pictures(&mut self, ui: &mut Ui, model: &Model<'_>) {
        ui.add_space(space::SM);
        ui.label(text::label(t!("library-pictures")));
        let confirm = super::pad_pressed(ui, PadAction::Confirm);
        ScrollArea::horizontal()
            .id_salt(self.id.with("filmstrip"))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for index in 0..=model.pictures.len() {
                        self.thumbnail(ui, model, index, confirm);
                    }
                });
            });
    }

    fn thumbnail(&mut self, ui: &mut Ui, model: &Model<'_>, index: usize, confirm: bool) {
        let label = model.caption(index);
        let (image, art) = if index == 0 {
            (model.cover, true)
        } else {
            let picture = &model.pictures[index - 1];
            (picture.image, picture.slot.variant() == ImageVariant::Art)
        };
        // Until the picture arrives: a box's shape for art, the 4:3 of a
        // television picture for title screens and screenshots.
        let aspect = image
            .and_then(media::Asset::aspect)
            .unwrap_or(if art { COVER.x / COVER.y } else { 4. / 3. })
            .clamp(0.4, 2.5);
        let id = self.id.with(("picture", index));
        let (sense, accessible) = self.sense(ui, id, false);
        let (_, rect) = ui.allocate_space(vec2(THUMB_HEIGHT * aspect, THUMB_HEIGHT));
        let painter = ui.painter();
        if index == 0 {
            painter.rect_filled(rect, design::radius::SM, DARK.raised);
            if model.cover.is_none_or(|cover| cover.opacity < 1.) {
                cover::placeholder(
                    painter,
                    rect.shrink(space::SM),
                    model.game.catalogue_system.info().short,
                    "",
                );
            }
            if let Some(cover) = model.cover {
                cover.paint(painter, rect);
            }
        } else if let Some(loaded) = image {
            painter.rect_filled(rect, design::radius::SM, DARK.sunken);
            loaded.paint(painter, rect);
        } else {
            Skeleton::new(rect.size(), crate::motion::Motion::REDUCED)
                .radius(design::radius::SM)
                .paint(painter, rect);
        }
        let current = model.is_current_backdrop(index);
        if current {
            // The backdrop's picture: an accent rule along its foot.
            painter.hline(
                rect.x_range().shrink(space::SM),
                rect.bottom() - 2.,
                egui::Stroke::new(2., DARK.accent_text),
            );
        }
        let available = index == 0 || image.is_some();
        let response = if available {
            ui.interact(rect, id, sense)
        } else {
            ui.add_enabled_ui(false, |ui| ui.interact(rect, id, Sense::hover()))
                .inner
        }
        .on_hover_text(label.as_str());
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, available, &label));
        if current {
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_description(t!("library-viewer-current-backdrop"));
            });
        }
        self.register(ui, &response, accessible && available);
        design::focus_ring(ui, &response);
        if self.state.picture_focus == Some(index) && !ui.is_sizing_pass() {
            self.state.picture_focus = None;
            response.request_focus();
        }
        if response.clicked() || (available && confirm && response.has_focus()) {
            self.state.viewer = Some(index);
            self.state.viewer_origin = index;
            self.state.enter_viewer = true;
        }
    }

    fn tabs(&mut self, ui: &mut Ui, game: &Game) -> Tab {
        // The tab stays from game to game, and this one may not have it.
        if !self.state.tab.applies(game) {
            self.state.tab = Tab::Details;
        }
        ui.add_space(space::MD);
        let slot = self.id.with("tabs");
        let selected = self.state.tab;
        ui.horizontal_wrapped(|ui| {
            // Five labels at 12 px semibold measure about 237 px; with the
            // compact padding (5 x 12 px) and 4 px gaps the row needs about
            // 313 px, so it stays on one line in the default 360 px sidebar
            // (336 px inner) with room for a scrollbar. Dragged to its
            // narrowest, the row may wrap (UX-A5).
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::Role::TabList);
                node.set_label(t!("library-details-sections"));
            });
            for tab in Tab::ALL.into_iter().filter(|tab| tab.applies(game)) {
                let active = tab == selected;
                let id = if active { slot } else { slot.with(tab.key()) };
                let (sense, accessible) = self.sense(ui, id, false);
                let label = tab.label();
                let response = ui.add(
                    Button::secondary(&label)
                        .small()
                        .compact()
                        .min_width(0.)
                        .interaction(id, if active { sense } else { Sense::CLICK }),
                );
                response.widget_info(|| WidgetInfo::labeled(egui::Role::Tab, true, &label));
                ui.ctx()
                    .accesskit_node_builder(id, |node| node.set_selected(active));
                if active {
                    self.register(ui, &response, accessible);
                    ui.painter().hline(
                        response.rect.x_range().shrink(4.),
                        response.rect.bottom(),
                        egui::Stroke::new(1.5, DARK.accent_text),
                    );
                }
                if response.clicked() {
                    self.state.tab = tab;
                    ui.memory_mut(|m| m.request_focus(slot));
                    ui.ctx().request_repaint();
                }
            }
        });
        self.state.tab
    }

    /// The console a Sega disc starts on, first in the Details tab. A disc
    /// that nothing marks as 32X CD needs this choice, so it shows here as
    /// well as in the "…" menu (#2126).
    fn disc_system(&mut self, ui: &mut Ui, game: &Game) -> Option<GameListCommand> {
        let current = game.details.disc_target?;
        if game.details.missing {
            return None;
        }
        let mut chosen = None;
        ui.horizontal(|ui| {
            let label = ui.label(text::help(t!("library-disc-system")));
            let selected = DISC_TARGETS
                .iter()
                .find(|(_, choice)| *choice == current)
                .map_or(DISC_TARGETS[0].0, |(label, _)| label);
            let combo = egui::ComboBox::from_id_salt(self.id.with("disc_system"))
                .selected_text(t!(selected))
                .show_ui(ui, |ui| {
                    for (label, choice) in DISC_TARGETS {
                        if ui.selectable_label(choice == current, t!(label)).clicked()
                            && choice != current
                        {
                            chosen = Some(GameListCommand::DiscTarget(game.id, choice));
                        }
                    }
                });
            let response = combo.response.labelled_by(label.id);
            self.register(ui, &response, false);
        });
        ui.add_space(space::XS);
        chosen
    }

    /// The "Attached" group: one line for each slot beside the game's own.
    fn attached(&mut self, ui: &mut Ui, model: &Model<'_>) -> Option<GameListCommand> {
        let game = model.game;
        if game.details.attached.is_empty() || game.details.missing {
            return None;
        }
        let mut chosen = None;
        ui.label(text::label(t!("library-attached")));
        for (index, slot) in game.details.attached.iter().enumerate() {
            ui.horizontal(|ui| {
                let label = ui.label(text::help(t!(slot.label)));
                let nothing = t!("library-attached-nothing");
                let current = slot.current.as_deref();
                let combo = egui::ComboBox::from_id_salt(self.id.with(("attached", index)))
                    .selected_text(current.unwrap_or(&nothing))
                    .truncate()
                    .show_ui(ui, |ui| {
                        let mut row = |ui: &mut Ui, selected, name: &str, choice| {
                            if ui.selectable_label(selected, name).clicked() {
                                chosen = Some(choice);
                                // A key or a screen reader does not close it.
                                ui.close();
                            }
                        };
                        row(
                            ui,
                            current.is_none(),
                            &nothing,
                            (index, AttachChoice::Nothing),
                        );
                        for (id, title) in model.attachable {
                            let selected = current == Some(title.as_str());
                            row(ui, selected, title, (index, AttachChoice::Game(*id)));
                        }
                        let file = t!("library-attached-file");
                        row(ui, false, &file, (index, AttachChoice::File));
                    });
                let response = combo.response.labelled_by(label.id);
                self.register(ui, &response, false);
            });
        }
        ui.label(text::help(t!("library-attached-help")));
        ui.add_space(space::XS);
        chosen.map(|(index, choice)| GameListCommand::Attach(game.id, index, choice))
    }

    fn details(&mut self, ui: &mut Ui, model: &Model<'_>) -> Option<crate::game_list::GameId> {
        let game = model.game;
        let mut select_version = None;
        if let Some(meta) = &game.details.neogeo {
            let tone = match meta.support.as_str() {
                "Runnable" | "Supported" => Tone::Success,
                "Listed only" | "Identified" => Tone::Warning,
                "Refused" => Tone::Danger,
                _ => Tone::Neutral,
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(text::help(t!("library-neogeo-support")));
                Chip::new(&meta.support, tone).small().show(ui);
                if meta.aes_only {
                    Chip::new(&t!("library-neogeo-aes-only"), Tone::Neutral)
                        .small()
                        .show(ui);
                }
            });
            if model.versions.len() > 1 {
                let current_label = model
                    .versions
                    .iter()
                    .find(|v| v.id == game.id)
                    .map_or(meta.set.as_str(), |v| v.label.as_str());
                ui.horizontal(|ui| {
                    ui.label(text::help(t!("library-neogeo-version")));
                    egui::ComboBox::from_id_salt(self.id.with("neogeo_version"))
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for version in model.versions {
                                let label = t!(
                                    "library-neogeo-version-choice",
                                    version = version.label.as_str(),
                                    kind = if version.is_parent { "parent" } else { "clone" },
                                    support = version.support.as_str()
                                );
                                if ui.selectable_label(version.id == game.id, label).clicked()
                                    && version.id != game.id
                                {
                                    select_version = Some(version.id);
                                }
                            }
                        });
                });
            }
            ui.add_space(space::XS);
        }
        let size = game.size_bytes.map(format_size);
        let played = game
            .last_played
            .as_ref()
            .map(|played| played.label.as_str());
        // Player-facing facts first; the title, system, region, year,
        // publisher and compatibility sit above the tabs (UX-A5).
        let size_name = t!("library-column-size");
        let played_name = t!("library-column-last-played");
        let facts = [
            (size_name.as_str(), size.as_deref()),
            (played_name.as_str(), played),
        ];
        // A title of the build has no size.
        let shown = &facts[usize::from(game.details.built_in)..];
        details_grid(ui, self.id.with("details grid"), shown);
        if let Some(contents) = &game.details.box_contents {
            ui.add_space(space::MD);
            ui.label(text::label(t!("library-details-box")));
            for line in contents.lines() {
                ui.add_space(space::XS);
                ui.add(egui::Label::new(text::help(line)).wrap());
            }
        }
        self.other_names(ui, model);
        self.technical(ui, model);
        self.developer_notes(ui, model);
        select_version
    }

    /// The names of the other releases, and the file that the name shown took
    /// the place of (ADR-0066 rule N4).
    fn other_names(&self, ui: &mut Ui, model: &Model<'_>) {
        if model.names.is_empty() {
            return;
        }
        let details = &model.game.details;
        let mut rows: Vec<(String, &str)> = model
            .names
            .iter()
            .filter(|name| Some(name.region) != model.name_region)
            .map(|name| (name.region.label(), name.name.as_str()))
            .collect();
        // Inside an archive the title is the name of the member.
        let file = details
            .file
            .as_deref()
            .filter(|_| details.archive.is_none())
            .and_then(|file| std::path::Path::new(file).file_name()?.to_str());
        if !details.built_in {
            rows.push((t!("library-field-file"), file.unwrap_or(model.source_title)));
        }
        if rows.is_empty() {
            return;
        }
        let rows: Vec<_> = rows
            .iter()
            .map(|(label, name)| (label.as_str(), Some(*name)))
            .collect();
        ui.add_space(space::MD);
        ui.label(text::label(t!("library-details-names")));
        details_grid(ui, self.id.with("names grid"), &rows);
    }

    /// Codes, paths, hashes and the board, folded under "Technical": closed
    /// in the Player view, open in the Developer view. The view is part of
    /// the id, so switching it applies that default (UX-A5).
    fn technical(&mut self, ui: &mut Ui, model: &Model<'_>) {
        let game = model.game;
        // Nothing here exists without a file.
        if game.details.built_in {
            return;
        }
        let crc = model
            .hashes
            .filter(|_| game.catalogue_system != System::JaguarCd)
            .map(|hashes| format!("{:08X}", hashes.crc32));
        let sha = game.sha1.map(|hash| hex(&hash));
        let board = model.facts.and_then(|facts| facts.board.as_deref());
        let names = [
            t!("library-field-code"),
            t!("library-field-header-name"),
            t!("library-field-file"),
            t!("library-field-board"),
            t!("library-copy-hashes"),
        ];
        ui.add_space(space::SM);
        let salt = (self.id, "technical", model.audience);
        let open = model.audience.is_developer();
        self.folded(
            ui,
            salt,
            t!("library-details-technical"),
            open,
            |panel, ui| {
                details_grid(
                    ui,
                    panel.id.with("technical grid"),
                    &[
                        (names[0].as_str(), game.details.code.as_deref()),
                        (names[1].as_str(), game.details.header_name.as_deref()),
                        (names[2].as_str(), game.details.file.as_deref()),
                        ("CRC32", crc.as_deref()),
                        ("SHA-1", sha.as_deref()),
                        (names[3].as_str(), board),
                    ],
                );
                if let Some(hashes) = model.hashes
                    && panel
                        .button(
                            ui,
                            "copy hashes",
                            Button::secondary(&names[4]).small(),
                            false,
                        )
                        .clicked()
                {
                    ui.ctx().copy_text(hash_text(game.catalogue_system, hashes));
                }
            },
        );
    }

    /// A section behind a fold.
    fn folded(
        &mut self,
        ui: &mut Ui,
        salt: impl egui::AsIdSalt,
        title: String,
        open: bool,
        draw: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let at = self.controls.len();
        let fold = egui::CollapsingHeader::new(title)
            .id_salt(salt)
            .default_open(open)
            .show(ui, |ui| draw(self, ui));
        // Up and Down reach the fold before what it holds.
        let header = fold.header_response;
        self.register(ui, &header, false);
        if let Some(id) = self.controls.pop_if(|id| *id == header.id) {
            self.controls.insert(at, id);
        }
    }

    /// Guest diagnostics, quietly: the Player view's only trace of them,
    /// and the Developer view's list after its toast closes (UX-A1). Each
    /// keeps its Copy prompt.
    fn developer_notes(&mut self, ui: &mut Ui, model: &Model<'_>) {
        if model.developer_notes.is_empty() {
            return;
        }
        ui.add_space(space::MD);
        ui.label(text::label(t!("library-developer-notes")));
        let copy = t!("library-developer-notes-copy");
        for (index, card) in model.developer_notes.iter().enumerate() {
            ui.add_space(space::XS);
            ui.label(text::help(card.title.as_str()));
            if self
                .button(
                    ui,
                    ("copy guest prompt", index),
                    Button::secondary(&copy).small(),
                    false,
                )
                .clicked()
            {
                ui.ctx().copy_text(card.prompt.clone());
            }
        }
    }

    fn hacks(&mut self, ui: &mut Ui, model: &Model<'_>) -> Option<GameListCommand> {
        let variants = model
            .facts
            .map_or(&[][..], |facts| facts.variants.as_slice());
        let mut action = self.variants(ui, model.game.id, variants);
        let hacks = model
            .database
            .map_or(&[][..], |database| database.hacks.as_slice());
        if hacks.is_empty() && variants.is_empty() {
            ui.label(text::help(t!("library-hacks-none")));
        }
        let mut order: Vec<_> = hacks.iter().enumerate().collect();
        order.sort_by_key(|(_, hack)| (Some(hack.base_sha1) != model.game.sha1, &hack.name));
        for (index, hack) in order {
            let row = self.button(
                ui,
                ("hack", index),
                Button::secondary(&hack.name).small(),
                false,
            );
            if row.clicked() {
                action = Some(GameListCommand::FindHack(model.game.id, index));
            }
            ui.label(text::help(if Some(hack.base_sha1) == model.game.sha1 {
                t!("library-hack-matches")
            } else {
                t!("library-hack-other-dump")
            }));
        }
        if let Some(facts) = model.facts.filter(|facts| facts.accepts_packs) {
            action = action.or(self.added_packs(ui, model.game.id, &facts.added_packs));
        }
        if let Some(facts) = model.facts.filter(|facts| !facts.refused_packs.is_empty()) {
            ui.add_space(space::SM);
            let salt = (self.id, "refused packs");
            self.folded(ui, salt, t!("library-packs-refused"), false, |_, ui| {
                for pack in &facts.refused_packs {
                    ui.label(text::label(&pack.name));
                    for error in &pack.errors {
                        ui.label(text::help(error));
                    }
                }
            });
        }
        action
    }

    /// Packs from outside the Packs folder (ADR-0043 §8.1).
    fn added_packs(
        &mut self,
        ui: &mut Ui,
        game: GameId,
        packs: &[AddedPack],
    ) -> Option<GameListCommand> {
        let mut action = None;
        ui.add_space(space::SM);
        let label = t!("library-pack-add");
        let button = Button::secondary(&label).small();
        if self.button(ui, "add pack", button, false).clicked() {
            action = Some(GameListCommand::AddPack(game));
        }
        for (index, pack) in packs.iter().enumerate() {
            ui.label(text::label(&pack.name));
            if let Some(fault) = &pack.fault {
                ui.label(text::help(fault));
            }
            let label = t!("library-pack-remove", name = pack.name.as_str());
            let button = Button::secondary(&label).small();
            if self
                .button(ui, ("remove pack", index), button, false)
                .clicked()
            {
                action = Some(GameListCommand::RemovePack(game, index));
            }
        }
        action
    }

    /// The games that packs make of this one (ADR-0043 §8.3).
    fn variants(
        &mut self,
        ui: &mut Ui,
        game: GameId,
        variants: &[SidebarVariant],
    ) -> Option<GameListCommand> {
        let mut action = None;
        for (index, variant) in variants.iter().enumerate() {
            let names: Vec<_> = variant
                .links
                .iter()
                .map(|link| link.name.as_str())
                .collect();
            let title = names.join(" + ");
            let result = match &variant.result {
                Ok(sha1) => {
                    let button = Button::secondary(&title).small();
                    if self.button(ui, ("variant", index), button, false).clicked() {
                        action = Some(GameListCommand::PlayVariant(game, index));
                    }
                    ui.label(text::help(t!("library-variant-pack")));
                    Some(sha1.as_str())
                }
                Err(error) => {
                    ui.label(text::label(&title));
                    ui.label(text::help(t!(
                        "library-variant-refused",
                        error = error.as_str()
                    )));
                    None
                }
            };
            let mut rows = vec![(t!("library-variant-base"), Some(variant.base.clone()))];
            rows.extend(variant.links.iter().enumerate().map(|(number, link)| {
                let digest = link.digest.as_deref().unwrap_or("—");
                (
                    t!("library-variant-link", number = number + 1),
                    Some(format!("{} {} · {digest}", link.name, link.version)),
                )
            }));
            rows.push((t!("library-variant-result"), result.map(str::to_owned)));
            let salt = (self.id, "variant identity", index);
            let title = t!("library-variant-identity");
            self.folded(ui, salt, title, false, |panel, ui| {
                let rows: Vec<_> = rows
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_deref()))
                    .collect();
                details_grid(ui, panel.id.with(("variant grid", index)), &rows);
            });
            ui.add_space(space::SM);
        }
        action
    }

    fn saves(&mut self, ui: &mut Ui, model: &Model<'_>) -> Option<GameListCommand> {
        let Some(facts) = model.facts else {
            ui.label(text::help(t!("library-saves-checking")));
            return None;
        };
        let width = ui.available_width();
        // The memory of a cartridge. A console that has its own shows a dash for it
        // only beside a file.
        if facts.memory_cards.is_empty()
            && (facts.console_memories.is_empty() || facts.save_ram.is_some())
        {
            ui.label(t!(
                "library-saves-ram",
                value = facts.save_ram.as_deref().unwrap_or("—")
            ));
        }
        ui.horizontal_wrapped(|ui| {
            for (index, slot) in facts.slots.iter().enumerate() {
                ui.vertical(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(52., 38.), Sense::hover());
                    ui.painter()
                        .rect_filled(rect, design::radius::SM, DARK.raised);
                    if let Some(slot) = slot {
                        let texture = self.state.texture(ui.ctx(), 100 + index, &slot.image);
                        paint_picture(ui, texture, rect);
                    }
                    let label = ui.label(text::help(t!("library-saves-slot", number = index + 1)));
                    if let Some(saved) = slot.as_ref().and_then(|slot| slot.saved.as_deref()) {
                        label.on_hover_text(saved);
                        ui.label(text::help(saved));
                    }
                });
            }
        });
        // The question of one game is not asked for the next.
        let (reset, controls) = ui
            .push_id(model.game.id, |ui| {
                // The slots above can be wider than the page.
                ui.set_max_width(width);
                crate::console_memory::rows(ui, &facts.console_memories)
            })
            .inner;
        for control in controls {
            self.register(ui, &control, false);
        }
        if let Some(index) = reset {
            return Some(GameListCommand::ResetMemory(model.game.id, index));
        }
        if facts.memory_cards.is_empty() {
            return None;
        }
        ui.add_space(space::MD);
        ui.label(text::section(t!("memory-cards-title")));
        // The file chosen in one game is not chosen in the next.
        let (action, controls) = ui
            .push_id(model.game.id, |ui| {
                ui.set_max_width(width);
                crate::memory_cards::rows(ui, &facts.memory_cards, true)
            })
            .inner;
        for control in controls {
            self.register(ui, &control, false);
        }
        action.map(|action| GameListCommand::MemoryCard(model.game.id, action))
    }
}

/// Name and value pairs, two columns; a missing value shows a dash.
fn details_grid(ui: &mut Ui, id: Id, rows: &[(&str, Option<&str>)]) {
    egui::Grid::new(id).num_columns(2).show(ui, |ui| {
        for &(name, value) in rows {
            ui.label(text::help(name));
            ui.add(egui::Label::new(value.unwrap_or("—")).truncate())
                .on_hover_text(value.unwrap_or("—"));
            ui.end_row();
        }
    });
}

const DISC_TARGETS: [(&str, DiscTargetChoice); 3] = [
    ("library-disc-auto", DiscTargetChoice::Auto),
    ("library-disc-use-mega-cd", DiscTargetChoice::MegaCd),
    ("library-disc-use-32x-cd", DiscTargetChoice::X32Cd),
];

pub(in crate::game_list) fn disc_target_actions(
    ui: &mut Ui,
    game: &Game,
) -> Option<DiscTargetChoice> {
    if game.details.missing || !matches!(game.catalogue_system, System::MegaCd | System::X32Cd) {
        return None;
    }
    let mut target = None;
    ui.menu_button(t!("library-disc-system"), |ui| {
        for (label, choice) in DISC_TARGETS {
            if ui.button(t!(label)).clicked() {
                target = Some(choice);
                ui.close();
            }
        }
    });
    target
}

fn more_menu(ui: &Ui, trigger: &Response, model: &Model<'_>) -> Option<GameListCommand> {
    use egui::{Key, Popup};

    let game = model.game;
    let popup = Popup::menu(trigger);
    let id = popup.get_id();
    let was_open = Popup::is_id_open(ui.ctx(), id);
    let result = popup
        .style(design::menu_style)
        .show(|ui| {
            design::menu_body(ui, |ui| {
                let focus_first = !ui.is_sizing_pass()
                    && ui.memory(|memory| memory.focused().is_none_or(|focus| focus == trigger.id));
                if focus_first && !game.details.missing {
                    ui.memory_mut(|memory| memory.request_focus(ui.next_auto_id()));
                }
                let mut action = None;
                if ui
                    .add_enabled(
                        !game.details.missing,
                        egui::Button::new(t!("library-game-settings")),
                    )
                    .clicked()
                {
                    action = Some(GameListCommand::GameSettings(game.id));
                }
                // The rest of the menu needs a file.
                if game.details.built_in {
                    if action.is_some() {
                        trigger.request_focus();
                        ui.close();
                    }
                    return action;
                }
                if ui
                    .add_enabled(
                        !game.details.missing,
                        egui::Button::new(t!("library-find-rom-hacks")),
                    )
                    .clicked()
                {
                    action = Some(GameListCommand::FindHacks(game.id));
                }
                if ui
                    .add_enabled(
                        !game.details.missing,
                        egui::Button::new(t!("shell-menu-apply-patch-file")),
                    )
                    .clicked()
                {
                    action = Some(GameListCommand::ApplyPatchFile(game.id));
                }
                if game.supports_game_gear_link()
                    && ui.button(t!("library-link-game-gears")).clicked()
                {
                    action = Some(GameListCommand::LinkGameGears(game.id));
                }
                if let Some(target) = disc_target_actions(ui, game) {
                    action = Some(GameListCommand::DiscTarget(game.id, target));
                }
                if game.supports_companion_disc()
                    && let Some(choice) = disc_actions(ui, Some(game))
                {
                    action = Some(GameListCommand::Disc(game.id, choice));
                }
                let show = ui.add_enabled(
                    game.details.file.is_some(),
                    egui::Button::new(t!("library-show-in-folder")),
                );
                if focus_first && game.details.missing && show.enabled() {
                    show.request_focus();
                }
                if show.clicked() {
                    action = Some(GameListCommand::Reveal(game.id));
                }
                if let Some(hashes) = model.hashes
                    && ui.button(t!("library-copy-hashes")).clicked()
                {
                    ui.ctx().copy_text(hash_text(game.catalogue_system, hashes));
                    trigger.request_focus();
                    ui.close();
                }
                if action.is_some() {
                    trigger.request_focus();
                    ui.close();
                }
                action
            })
        })
        .and_then(|response| response.inner);
    if was_open
        && !Popup::is_id_open(ui.ctx(), id)
        && ui.input(|input| input.key_pressed(Key::Escape))
    {
        trigger.request_focus();
    }
    result
}

fn cheats(ui: &mut Ui, model: &Model<'_>) {
    if let Some(record) = model.database.filter(|record| !record.cheats.is_empty()) {
        for cheat in &record.cheats {
            ui.label(&cheat.name);
        }
    } else {
        ui.label(text::help(t!("library-cheats-none")));
    }
    ui.label(text::help(t!("library-cheats-help")));
}

/// The hero's backdrop band: a soft gradient in the system's colour, the
/// game's blurred and dimmed backdrop over it once it arrives, and a fade
/// into the panel along the bottom, under the cover and the title. The
/// gradient's lean comes from the title, so each game keeps its own.
fn paint_backdrop(painter: &egui::Painter, band: Rect, model: &Model<'_>) {
    let color = system_color(model.game.catalogue_system);
    let strong = DARK.surface.lerp_to_gamma(color, 0.42);
    let soft = DARK.surface.lerp_to_gamma(color, 0.12);
    let lean = f32::from(model.game.title.bytes().fold(0_u8, u8::wrapping_add) % 5) / 10.;
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(band));
    gradient(
        &painter,
        band,
        [
            strong,
            strong.lerp_to_gamma(soft, lean + 0.3),
            soft,
            soft.lerp_to_gamma(strong, lean),
        ],
    );
    if let Some(image) = model.backdrop {
        image.paint_fill(&painter, band);
    }
    let fade = Rect::from_min_max(
        egui::pos2(band.left(), band.bottom() - band.height() * 0.45),
        band.max,
    );
    let clear = egui::Color32::TRANSPARENT;
    gradient(&painter, fade, [clear, clear, DARK.surface, DARK.surface]);
}

/// Fills `rect` blending the colours at its corners: top left, top right,
/// bottom right, bottom left.
fn gradient(painter: &egui::Painter, rect: Rect, corners: [egui::Color32; 4]) {
    let mut mesh = egui::Mesh::default();
    for (point, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(corners)
    {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

pub(super) fn paint_picture(ui: &Ui, texture: &egui::TextureHandle, slot: Rect) {
    let source = texture.size_vec2();
    let scale = (slot.width() / source.x).min(slot.height() / source.y);
    let rect = Rect::from_center_size(slot.center(), source * scale);
    ui.painter().image(
        texture.id(),
        rect,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

fn tested_by(record: &Compatibility) -> Option<String> {
    let short = |build: &str| build.chars().take(7).collect::<String>();
    let token = if record.tested_by.iter().any(|tester| tester == "human") {
        let build = record.human_build.as_deref().map(short);
        let date = record.updated_at.as_deref().map(checked_date);
        match (build, date) {
            (Some(build), Some(date)) => {
                t!(
                    "library-compat-checked-build-date",
                    build = build,
                    date = date
                )
            }
            (Some(build), None) => t!("library-compat-checked-build", build = build),
            (None, Some(date)) => t!("library-compat-checked-date", date = date),
            (None, None) => t!("library-compat-checked"),
        }
    } else if record.tested_by.iter().any(|tester| tester == "ai") || record.auto_build.is_some() {
        match record.auto_build.as_deref().map(short) {
            Some(build) => t!("library-compat-automatic-build", build = build),
            None => t!("library-compat-automatic"),
        }
    } else {
        return record.auto_stale.then(|| t!("library-compat-stale"));
    };
    Some(if record.auto_stale {
        format!("{token} {}", t!("library-compat-stale"))
    } else {
        token
    })
}

fn checked_date(date: &str) -> String {
    let date = date.split('T').next().unwrap_or(date);
    let mut parts = date.split('-');
    if let (Some(year), Some(month), Some(day)) = (
        parts.next(),
        parts
            .next()
            .and_then(|month| month.parse::<u8>().ok())
            .filter(|month| (1..=12).contains(month)),
        parts.next().and_then(|day| day.parse::<u8>().ok()),
    ) {
        t!("library-compat-date", day = day, month = month, year = year)
    } else {
        date.to_owned()
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut formatted = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(formatted, "{byte:02x}");
    }
    formatted
}

fn hash_text(system: System, hashes: CartridgeHashes) -> String {
    if system == System::JaguarCd {
        return format!("SHA-1: {}", hex(&hashes.sha1));
    }
    format!(
        "CRC32: {:08X}\nMD5: {}\nSHA-1: {}",
        hashes.crc32,
        hex(&hashes.md5),
        hex(&hashes.sha1)
    )
}

fn query(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn games_issue(url: &str) -> bool {
    url.strip_prefix("https://github.com/Tower-of-Power/games/issues/")
        .is_some_and(|number| {
            number.bytes().all(|byte| byte.is_ascii_digit())
                && number.parse::<std::num::NonZeroU64>().is_ok()
        })
}

fn report_system(system: System) -> (&'static str, &'static str) {
    match system {
        System::MegaDrive => ("GEN", "sys:gen"),
        System::MegaLd => ("LD", "sys:mld"),
        System::Odyssey2 => ("O2", ""),
        System::GameBoy => ("GB", "sys:gb"),
        System::GameBoyColor => ("GBC", "sys:gbc"),
        System::GameBoyAdvance => ("GBA", "sys:gba"),
        System::Nes => ("NES", "sys:nes"),
        System::Fds => ("FDS", "sys:fds"),
        System::Snes => ("SNES", "sys:snes"),
        System::Lynx => ("LYNX", "sys:lynx"),
        System::PcEngine => ("PCE", "sys:pce"),
        System::PcEngineLd => ("LD²", "sys:pceld"),
        System::PcEngineCd => ("PCE-CD", "sys:pcecd"),
        System::SuperGrafx => ("SGX", "sys:sgx"),
        System::NeoGeo => ("NEO", "sys:neogeo"),
        System::Tdo => ("3DO", "sys:tdo"),
        System::Jaguar => ("JAG", "sys:jag"),
        System::JaguarCd => ("JAGCD", "sys:jagcd"),
        System::Pcfx => ("PCFX", "sys:pcfx"),
        System::NeoGeoCd => ("NGCD", "sys:ngcd"),
        System::NeoGeoPocket => ("NGP", "sys:ngp"),
        System::NeoGeoPocketColor => ("NGPC", "sys:ngpc"),
        System::MegaCd => ("MCD", "sys:mcd"),
        System::X32Cd => ("32XCD", "sys:32xcd"),
        System::S32x => ("32X", "sys:32x"),
        System::MasterSystem => ("SMS", "sys:sms"),
        System::GameGear => ("GG", "sys:gg"),
        System::Sg1000 => ("SG1000", "sys:sg1000"),
        // The games repository does not publish an SC-3000 label.
        System::All | System::Sc3000 => ("SYS", ""),
        // Nor one for a new system until it asks.
        _ => (system.info().mark, ""),
    }
}

fn report_title(game: &Game) -> String {
    let (system, _) = report_system(game.catalogue_system);
    let name = game.title.strip_suffix(" (World)").unwrap_or(&game.title);
    let mut title = format!("[{system}] {name}");
    if let Some(region) = game
        .region
        .as_deref()
        .filter(|region| !region.eq_ignore_ascii_case("World"))
    {
        let suffix = format!(" ({region})");
        if !name.ends_with(&suffix) {
            title.push_str(&suffix);
        }
    }
    title
}

fn diagnostic_log_line(name: &str) -> String {
    format!("Diagnostic log: {name} (in the Logs folder)")
}

fn report_form(game: &Game, hashes: CartridgeHashes, log: Option<&str>) -> String {
    let (_, system) = report_system(game.catalogue_system);
    let mut identity = hash_text(game.catalogue_system, hashes);
    if game.catalogue_system == System::JaguarCd {
        identity.push_str("\nCRC32, MD5, size: pending (Redump track-set identity)");
    } else {
        let size = game
            .size_bytes
            .map_or_else(|| "Unknown".into(), |size| size.to_string());
        let _ = write!(identity, "\nFile size in bytes: {size}");
    }
    if let Some(name) = log {
        let _ = write!(identity, "\n\n{}", diagnostic_log_line(name));
    }
    let regions = game.region.as_deref().unwrap_or("Unknown");
    // The form uses the reserved "title" query key as its No-Intro field ID.
    // Copy the issue heading separately so it cannot populate that field.
    format!(
        "https://github.com/Tower-of-Power/games/issues/new?template=new-game.yml&system={}&hashes={}&regions={}&build=Untested",
        query(system),
        query(&identity),
        query(regions),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_list::{CartridgeDetails, GameId};

    #[test]
    fn jaguar_reports_use_the_catalogue_system_labels() {
        assert_eq!(report_system(System::Jaguar), ("JAG", "sys:jag"));
        assert_eq!(report_system(System::JaguarCd), ("JAGCD", "sys:jagcd"));
        let hashes = CartridgeHashes {
            crc32: 0,
            md5: [0; 16],
            sha1: [1; 20],
        };
        assert_eq!(
            hash_text(System::JaguarCd, hashes),
            format!("SHA-1: {}", "01".repeat(20))
        );
    }

    #[test]
    fn sega_32x_cd_reports_use_the_disc_system_label() {
        assert_eq!(report_system(System::X32Cd), ("32XCD", "sys:32xcd"));
    }

    #[test]
    fn lynx_reports_use_the_lynx_system_label() {
        assert_eq!(report_system(System::Lynx), ("LYNX", "sys:lynx"));
    }

    #[test]
    fn pocket_reports_use_the_games_repository_labels() {
        assert_eq!(report_system(System::NeoGeoPocket), ("NGP", "sys:ngp"));
        assert_eq!(
            report_system(System::NeoGeoPocketColor),
            ("NGPC", "sys:ngpc")
        );
    }

    #[test]
    fn neogeo_reports_use_the_games_repository_label() {
        assert_eq!(report_system(System::NeoGeo), ("NEO", "sys:neogeo"));
    }

    #[test]
    fn snes_reports_use_the_games_repository_label() {
        assert_eq!(report_system(System::Snes), ("SNES", "sys:snes"));
    }

    #[test]
    fn nes_reports_use_the_games_repository_label() {
        assert_eq!(report_system(System::Nes), ("NES", "sys:nes"));
        assert_eq!(report_system(System::Fds), ("FDS", "sys:fds"));
    }

    #[test]
    fn new_game_form_uses_live_field_ids_and_the_regional_issue_title_is_separate() {
        let game = Game {
            id: GameId(0),
            title: "Synthetic & cart".into(),
            catalogue_system: System::MegaDrive,
            system: None,
            region: Some("USA".into()),
            size_bytes: Some(4096),
            date_added: None,
            favourite: false,
            last_played: None,
            sha1: None,
            details: CartridgeDetails::default(),
        };
        let hashes = CartridgeHashes {
            crc32: 0x1234_abcd,
            md5: [0x12; 16],
            sha1: [0x34; 20],
        };
        let form = report_form(&game, hashes, None);
        let with_log = report_form(&game, hashes, Some("Synthetic & cart 123.log"));
        assert!(with_log.contains(&query(
            "Diagnostic log: Synthetic & cart 123.log (in the Logs folder)"
        )));
        assert!(!form.contains("Diagnostic%20log"));
        assert!(form.contains("template=new-game.yml"));
        assert_eq!(report_title(&game), "[GEN] Synthetic & cart (USA)");
        assert!(form.contains("system=sys%3Agen"));
        assert!(form.contains("regions=USA"));
        assert!(!form.contains("&title="));
        assert!(!form.contains("&body="));
        assert!(form.contains("1234ABCD"));
        assert!(form.contains(&"12".repeat(16)));
        assert!(form.contains(&"34".repeat(20)));
    }

    #[test]
    fn report_links_only_accept_numbered_games_issues() {
        assert!(games_issue(
            "https://github.com/Tower-of-Power/games/issues/1"
        ));
        for url in [
            "https://github.com/Tower-of-Power/emulator/issues/1",
            "https://example.com/Tower-of-Power/games/issues/1",
            "https://github.com/Tower-of-Power/games/issues/1?next=123",
            "https://github.com/Tower-of-Power/games/issues/1#elsewhere",
        ] {
            assert!(!games_issue(url), "{url}");
        }
    }

    #[test]
    fn automatic_only_and_stale_results_are_explained() {
        let mut record = Compatibility {
            tested_by: vec!["ai".into()],
            auto_build: Some("fec6b40123".into()),
            auto_stale: true,
            ..Compatibility::default()
        };
        assert_eq!(
            tested_by(&record).unwrap(),
            "Automatic check only, on build fec6b40. Nobody has played it through yet. Automatic result from an older build."
        );
        record.tested_by.push("human".into());
        record.human_build = Some("9439b1600".into());
        assert_eq!(
            tested_by(&record).unwrap(),
            "Checked by a person on build 9439b16. Automatic result from an older build."
        );
    }
}
