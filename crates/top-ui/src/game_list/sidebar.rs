// SPDX-License-Identifier: MPL-2.0
mod content;
pub(super) use content::disc_target_actions;
mod viewer;

use egui::{
    Align, FocusDirection, Frame, Id, Key, Layout, Modifiers, Rect, Response, Role, ScrollArea,
    Sense, TextureHandle, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use top_i18n::t;

use super::{
    CartridgeHashes, Compat, DatabaseGame, Game, GameId, GameListCommand, LibraryView, NameRegion,
    RegionName, media,
};
use crate::design::{self, DARK, radius, space};

pub const NARROW_AT: f32 = 760.;
pub const RAIL_WIDTH: f32 = 48.;
/// The height of the game hero's backdrop band (UX-C3).
pub const HERO_HEIGHT: f32 = 150.;
/// The height of a picture in the filmstrip: a 4:3 screenshot is about
/// 160 pt wide (UX-C3).
pub const THUMB_HEIGHT: f32 = 120.;

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Sheet visibility and focus requests are independent.
pub(super) struct Sidebar {
    enter: bool,
    pub sheet: bool,
    pub tab: Tab,
    pub soundtrack: Option<(super::GameId, super::Soundtrack)>,
    pub transport: Option<super::SoundtrackCommand>,
    viewer: Option<usize>,
    viewer_origin: usize,
    enter_viewer: bool,
    picture_focus: Option<usize>,
    /// The picture viewer scales pixel art smoothly to fit instead of by a
    /// whole number. Off by default: pixels stay sharp (UX-C3).
    smooth: bool,
    controls: Vec<Id>,
    had_focus: bool,
    textures: std::collections::HashMap<usize, TextureHandle>,
}

/// The game details sections, player-first (UX-A5): what the game is,
/// then its music, then the player's own files, then the extras. The
/// declaration order is the on-screen order; `step` relies on it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Details,
    Soundtrack,
    Saves,
    Cheats,
    Hacks,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::Details,
        Self::Soundtrack,
        Self::Saves,
        Self::Cheats,
        Self::Hacks,
    ];
    /// Whether the tab has something to say about the game. Music and ROM
    /// hacks both come from its file.
    const fn applies(self, game: &super::Game) -> bool {
        !(game.details.built_in && matches!(self, Self::Soundtrack | Self::Hacks))
    }

    /// A stable key for the tab's widget id: the id must not follow the
    /// translated label (ADR-0023), and these are the ids English builds
    /// always used.
    const fn key(self) -> &'static str {
        match self {
            Self::Details => "Details",
            Self::Soundtrack => "Soundtrack",
            Self::Saves => "Saves",
            Self::Cheats => "Cheats",
            Self::Hacks => "ROM hacks",
        }
    }

    fn label(self) -> String {
        let id = match self {
            Self::Details => "library-tab-details",
            Self::Soundtrack => "library-tab-soundtrack",
            Self::Saves => "library-tab-saves",
            Self::Cheats => "library-tab-cheats",
            // Fan-made ROM hacks, not the emulator's Accuracy workarounds.
            Self::Hacks => "library-rom-hacks-title",
        };
        t!(id)
    }

    fn step(self, forward: bool) -> Self {
        Self::ALL[(self as usize + if forward { 1 } else { Self::ALL.len() - 1 }) % Self::ALL.len()]
    }
}

/// The local files needed by the currently visible game-details tab.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SidebarData {
    Board,
    Saves,
    /// What the Packs folder makes of the game (ADR-0043 §8.3).
    Variants,
}

impl Tab {
    pub fn data(self) -> Option<SidebarData> {
        match self {
            Self::Details => Some(SidebarData::Board),
            Self::Saves => Some(SidebarData::Saves),
            Self::Hacks => Some(SidebarData::Variants),
            Self::Soundtrack | Self::Cheats => None,
        }
    }
}

/// Read-only metadata about the selected game's local files.
#[derive(Default)]
pub struct SidebarFacts {
    pub board: Option<String>,
    pub save_ram: Option<String>,
    pub slots: [Option<SidebarSlot>; 10],
    /// The slots for memory cards that the game's console has.
    pub memory_cards: Vec<crate::memory_cards::Slot>,
    /// The memories of the game's console itself.
    pub console_memories: Vec<crate::console_memory::Memory>,
    pub variants: Vec<SidebarVariant>,
    pub refused_packs: Vec<RefusedPack>,
    /// The game is one that packs can be added to.
    pub accepts_packs: bool,
    pub added_packs: Vec<AddedPack>,
}

/// A game that overlay packs make of the selected one.
pub struct SidebarVariant {
    /// SHA-1 of the image the first link stands on.
    pub base: String,
    /// The packs, in the order they apply.
    pub links: Vec<VariantLink>,
    /// SHA-1 of the resulting image, or why the last link does not apply.
    pub result: Result<String, String>,
}

#[derive(Clone)]
pub struct VariantLink {
    /// Where the host finds the pack.
    pub path: std::path::PathBuf,
    pub name: String,
    pub version: String,
    /// `pack-digest-v1`, when the pack could be read.
    pub digest: Option<String>,
}

/// A pack the player added to this game from outside the Packs folder.
pub struct AddedPack {
    /// Where the host finds the pack.
    pub path: std::path::PathBuf,
    pub name: String,
    /// Why it makes no variant of the game.
    pub fault: Option<String>,
}

/// A pack of the Packs folder that cannot be used.
pub struct RefusedPack {
    pub name: String,
    pub errors: Vec<String>,
}

pub struct SidebarSlot {
    pub saved: Option<String>,
    pub image: egui::ColorImage,
}

pub(super) struct SidebarPicture {
    pub slot: media::MediaSlot,
    pub label: String,
    pub image: Option<media::Asset>,
}

pub(super) struct VersionChoice {
    pub id: super::GameId,
    pub label: String,
    pub support: String,
    pub is_parent: bool,
}

pub(super) struct Model<'a> {
    pub game: &'a Game,
    pub state: Option<Compat>,
    pub database: Option<&'a DatabaseGame>,
    /// The names of the game's releases.
    pub names: &'a [RegionName],
    /// The region whose name is the title.
    pub name_region: Option<NameRegion>,
    /// The title without regional names.
    pub source_title: &'a str,
    pub hashes: Option<CartridgeHashes>,
    pub report_log: Option<&'a str>,
    pub facts: Option<&'a SidebarFacts>,
    pub cover: Option<media::Asset>,
    pub pictures: &'a [SidebarPicture],
    pub viewer_picture: Option<(usize, media::Asset)>,
    pub viewer_unavailable: Option<usize>,
    pub hosted_cover: bool,
    /// The blurred, dimmed backdrop behind the game hero (UX-C3).
    pub backdrop: Option<media::Asset>,
    /// The picture the backdrop shows: the chosen one, else the title
    /// screen, else the front cover.
    pub backdrop_slot: Option<media::MediaSlot>,
    /// Whether the game can have hosted pictures, so "Set as backdrop"
    /// can be stored for it.
    pub can_set_backdrop: bool,
    pub versions: &'a [VersionChoice],
    /// The library entries that a slot of the game takes, by title.
    pub attachable: &'a [(GameId, String)],
    /// Guest diagnostics this game reported in this session (UX-A1).
    pub developer_notes: &'a [crate::shell::GuestCard],
    /// The interface's view: the Technical section starts folded in the
    /// Player view and open in the Developer view (UX-A5).
    pub audience: crate::shell::Audience,
    /// The player's motion preference: the Soundtrack tab's equaliser
    /// stands still with reduced motion (UX-C4).
    pub motion: crate::motion::Motion,
}

impl Model<'_> {
    /// The hosted picture at a viewer index: the front cover at 0, when the
    /// game has one, then the others in strip order.
    pub fn picture_slot(&self, index: usize) -> Option<media::MediaSlot> {
        if index == 0 {
            self.hosted_cover.then_some(media::MediaSlot::Front)
        } else {
            self.pictures.get(index - 1).map(|picture| picture.slot)
        }
    }

    /// The caption of the picture at a viewer index.
    pub fn caption(&self, index: usize) -> String {
        if index == 0 {
            media::MediaSlot::Front.caption()
        } else {
            self.pictures
                .get(index - 1)
                .map_or_else(String::new, |picture| picture.label.clone())
        }
    }

    /// Whether the picture at a viewer index is the game's backdrop now.
    pub fn is_current_backdrop(&self, index: usize) -> bool {
        self.picture_slot(index)
            .is_some_and(|slot| Some(slot) == self.backdrop_slot)
    }
}

#[derive(Default)]
pub(super) struct Output {
    pub fold: bool,
    pub command: Option<GameListCommand>,
    pub collection: bool,
    pub select_version: Option<super::GameId>,
}

#[derive(Clone, Copy)]
pub(super) struct PanelLayout {
    pub rect: Rect,
    pub area: Rect,
    pub narrow: bool,
}

impl Sidebar {
    pub fn focused(&self, ui: &Ui) -> bool {
        ui.memory(|m| m.focused().is_some_and(|id| self.controls.contains(&id)))
    }

    pub fn clear_media(&mut self) {
        self.textures.clear();
        self.viewer = None;
        self.picture_focus = None;
    }

    pub fn viewer_index(&self) -> Option<usize> {
        self.viewer
    }

    /// Whether the picture viewer shows pixel art at a whole-number scale.
    pub fn integer_scale(&self) -> bool {
        !self.smooth
    }

    pub fn modal(&self) -> bool {
        self.sheet || self.viewer.is_some()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn reset_picture_device(&mut self) {
        self.textures.clear();
    }

    pub fn invalidate_saves(&mut self) {
        self.textures.retain(|&index, _| index < 100);
    }

    pub fn enter_from_collection(&mut self, ui: &Ui, id: Id, narrow: bool, view: &mut LibraryView) {
        if view.details_open {
            self.enter(ui, narrow, view);
        } else {
            stop_move(ui);
            ui.memory_mut(|m| m.request_focus(id.with("open")));
            ui.ctx().request_repaint();
        }
    }

    pub fn enter(&mut self, ui: &Ui, narrow: bool, view: &mut LibraryView) {
        self.enter = true;
        if narrow {
            self.sheet = true;
        } else {
            view.details_open = true;
        }
        stop_move(ui);
        ui.ctx().request_repaint();
    }

    pub fn toggle(&mut self, ui: &Ui, narrow: bool, view: &mut LibraryView) -> bool {
        if self.sheet {
            self.sheet = false;
            return true;
        }
        if narrow || !view.details_open {
            self.enter(ui, narrow, view);
            false
        } else {
            view.details_open = false;
            self.enter = false;
            self.focused(ui) || self.had_focus
        }
    }

    pub fn return_to_collection(&mut self, ui: &Ui) -> bool {
        if self.viewer.is_some() || egui::Popup::is_any_open(ui.ctx()) {
            return false;
        }
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        let active = self.focused(ui) || (escape && self.had_focus);
        if !self.sheet
            && active
            && (take(ui, Modifiers::SHIFT, Key::Tab) || take(ui, Modifiers::NONE, Key::Escape))
        {
            stop_move(ui);
            self.had_focus = false;
            return true;
        }
        false
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        id: Id,
        layout: PanelLayout,
        view: &mut LibraryView,
        model: &Model<'_>,
    ) -> Output {
        let PanelLayout { rect, area, narrow } = layout;
        let rail = narrow
            || !view.details_open
            || rect.width() < f32::from(*LibraryView::DETAILS_WIDTH_RANGE.start());
        let mut output = if rail {
            let rail_button = id.with("open");
            let exit_dock = !self.sheet
                && !self.enter
                && self.viewer.is_none()
                && self.focused(ui)
                && !ui.memory(|m| m.has_focus(rail_button));
            self.draw_rail(ui, id, rect, narrow, view, model);
            if !self.sheet && !self.enter && self.viewer.is_none() {
                self.controls.clear();
                self.controls.push(rail_button);
            }
            Output {
                collection: exit_dock,
                ..Output::default()
            }
        } else {
            Self::resize(ui, id, rect, view);
            ui.scope_builder(
                egui::UiBuilder::new()
                    .scope_id(id)
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(rect));
                    self.panel(ui, id, rect.size(), false, model)
                },
            )
            .inner
        };
        if self.sheet {
            if narrow {
                output = self.draw_sheet(ui, id.with("sheet"), area, model);
            } else {
                self.sheet = false;
                self.enter_from_collection(ui, id, false, view);
            }
        }
        let viewer = self.draw_viewer(ui, id.with("viewer"), model);
        output.command = output.command.or(viewer);
        if output.fold {
            view.details_open = false;
            output.collection = true;
        }
        self.had_focus = self.focused(ui);
        output
    }

    fn draw_rail(
        &mut self,
        ui: &mut Ui,
        id: Id,
        rect: Rect,
        narrow: bool,
        view: &mut LibraryView,
        model: &Model<'_>,
    ) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0, DARK.surface);
        painter.vline(
            rect.left(),
            rect.y_range(),
            egui::Stroke::new(1., DARK.border_subtle),
        );
        let square =
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 26.), vec2(30., 30.));
        let open = id.with("open");
        let accessible = ui.input(|input| {
            input.has_accesskit_action_request(open, egui::accesskit::Action::Focus)
        });
        let sense = if accessible || ui.memory(|m| m.has_focus(open)) {
            Sense::click()
        } else {
            Sense::CLICK
        };
        let button = ui.interact(square, open, sense);
        button.widget_info(|| WidgetInfo::labeled(Role::Button, true, t!("library-details-open")));
        ui.ctx().accesskit_node_builder(open, |node| {
            let title = &model.game.title;
            let description = model.state.map_or_else(
                || title.clone(),
                |state| format!("{title}. {}.", state.name()),
            );
            node.set_description(description);
        });
        if accessible {
            button.request_focus();
        }
        chevron(ui, &button, false);
        if button.clicked() {
            self.enter(ui, narrow, view);
        }
        let art = Rect::from_min_size(
            pos2(rect.left() + 8., square.bottom() + 12.),
            vec2(32., 46.),
        );
        media::paint_cover(painter, art, model.game, model.cover);
        if let Some(state) = model.state {
            state.paint(painter, pos2(rect.left() + 6., art.bottom() + 12.), false);
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn resize(ui: &Ui, id: Id, rect: Rect, view: &mut LibraryView) {
        let handle = Rect::from_min_max(
            pos2(rect.left() - 3., rect.top()),
            pos2(rect.left() + 3., rect.bottom()),
        );
        let response = ui
            .interact(handle, id.with("width"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if response.dragged() {
            let limits = LibraryView::DETAILS_WIDTH_RANGE;
            let width = f32::from(view.details_width) - response.drag_delta().x;
            view.details_width = width
                .clamp(f32::from(*limits.start()), f32::from(*limits.end()))
                .round() as u16;
            ui.ctx().request_repaint();
        }
    }

    fn draw_sheet(&mut self, ui: &Ui, id: Id, area: Rect, model: &Model<'_>) -> Output {
        let width = area.width().min(480.);
        let size = vec2(width, area.height());
        let shown = design::modal(id)
            .area(
                egui::Area::new(id)
                    .kind(egui::UiKind::Modal)
                    .order(egui::Order::Foreground)
                    .constrain(false)
                    .fade_in(false)
                    .fixed_pos(pos2(area.center().x - width / 2., area.top())),
            )
            .frame(Frame::new().shadow(design::shadow::MODAL))
            .show(ui.ctx(), |ui| {
                ui.ctx().accesskit_node_builder(id, |node| {
                    node.set_label(t!("library-details"));
                    node.set_modal();
                });
                let mut panel_size = size;
                let origin = ui.min_rect().min;
                let hints = crate::bridge::pad_active(ui) && self.viewer.is_none();
                if hints {
                    panel_size.y = (size.y - 32.).max(0.);
                }
                let output = self.panel(ui, id, panel_size, true, model);
                if hints {
                    let rect = Rect::from_min_max(origin + vec2(0., panel_size.y), origin + size);
                    Self::hints(ui, rect, &t!("library-hint-close"));
                    ui.set_min_size(size);
                }
                output
            });
        if self.viewer.is_none()
            && (shown.should_close() || shown.inner.fold || take(ui, Modifiers::COMMAND, Key::I))
        {
            self.sheet = false;
            return Output {
                collection: true,
                fold: false,
                ..shown.inner
            };
        }
        shown.inner
    }

    fn panel(&mut self, ui: &mut Ui, id: Id, size: Vec2, sheet: bool, model: &Model<'_>) -> Output {
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.painter().rect_filled(
            Rect::from_min_size(ui.min_rect().min, size),
            0,
            DARK.surface,
        );
        if self.viewer.is_none() {
            self.navigate(ui, id, sheet);
        }
        let mut controls = Vec::new();
        let output = Frame::new()
            .inner_margin(space::LG)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(id)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut panel = content::Panel {
                            state: self,
                            id,
                            sheet,
                            controls: &mut controls,
                        };
                        panel.draw(ui, model)
                    })
                    .inner
            })
            .inner;
        if !ui.is_sizing_pass() {
            self.controls = controls;
        }
        output
    }

    fn navigate(&mut self, ui: &Ui, id: Id, sheet: bool) {
        if egui::Popup::is_any_open(ui.ctx()) || (!sheet && !self.focused(ui)) {
            return;
        }
        let current = ui.memory(egui::Memory::focused);
        let tab = id.with("tabs");
        let delta = if take(ui, Modifiers::NONE, Key::ArrowUp) {
            -1
        } else if take(ui, Modifiers::NONE, Key::ArrowDown) {
            1
        } else if sheet && take(ui, Modifiers::SHIFT, Key::Tab) {
            -1
        } else {
            i32::from(sheet && take(ui, Modifiers::NONE, Key::Tab))
        };
        if delta != 0 && !self.controls.is_empty() {
            let index = current
                .and_then(|id| self.controls.iter().position(|&item| item == id))
                .unwrap_or(0);
            let next = if delta < 0 {
                index.checked_sub(1).unwrap_or(self.controls.len() - 1)
            } else {
                (index + 1) % self.controls.len()
            };
            stop_move(ui);
            ui.memory_mut(|m| m.request_focus(self.controls[next]));
        } else if current == Some(tab) {
            if take(ui, Modifiers::NONE, Key::ArrowLeft) {
                self.tab = self.tab.step(false);
                stop_move(ui);
            } else if take(ui, Modifiers::NONE, Key::ArrowRight) {
                self.tab = self.tab.step(true);
                stop_move(ui);
            }
        }
    }

    pub fn hints(ui: &Ui, rect: Rect, toggle: &str) {
        super::systems::draw_hints(
            ui,
            rect,
            &[
                ("A", t!("library-hint-choose").as_str()),
                ("B", t!("library-hint-back").as_str()),
                ("X", toggle),
                ("↑ ↓", t!("library-hint-controls").as_str()),
                ("← →", t!("library-hint-tabs").as_str()),
            ],
        );
    }
}

pub(super) fn take(ui: &Ui, modifiers: Modifiers, key: Key) -> bool {
    ui.input_mut(|input| {
        let start = input.events.len();
        input.events.retain(|event| {
            !matches!(event,
                egui::Event::Key { key: pressed, modifiers: actual, pressed: true, .. }
                    if *pressed == key && actual.matches_exact(modifiers)
            )
        });
        input.events.len() != start
    })
}

/// Whether a pad sent `action` in this pass. Read on the first pass only, so
/// a pass egui repeats for layout does not act twice on one press.
pub(super) fn pad_pressed(ui: &Ui, action: crate::pad::PadAction) -> bool {
    ui.ctx().current_pass_index() == 0
        && crate::pad::pad_actions(ui.ctx())
            .iter()
            .any(|event| event.pressed && event.action == action)
}

fn stop_move(ui: &Ui) {
    ui.memory_mut(|m| m.move_focus(FocusDirection::None));
}

fn chevron(ui: &Ui, button: &Response, right: bool) {
    let center = button.rect.center();
    let x = if right { 3. } else { -3. };
    ui.painter()
        .rect_filled(button.rect, radius::MD, DARK.raised);
    ui.painter().line(
        vec![
            center + vec2(-x, -5.),
            center + vec2(x, 0.),
            center + vec2(-x, 5.),
        ],
        egui::Stroke::new(1.5, DARK.text),
    );
    design::focus_ring(ui, button);
}
