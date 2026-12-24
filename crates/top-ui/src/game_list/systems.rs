// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, FocusDirection, Id, Key, Modifiers, Rect, Response, Role, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use top_i18n::t;

use super::ConsoleBoot;
use crate::design::{self, DARK, radius, size, space, text};

pub(super) const OPEN_WIDTH: f32 = 272.;
pub(super) const RAIL_WIDTH: f32 = 48.;
// Leave 480 points for the collection and honor the common rail breakpoint.
pub(super) const OPEN_AT: f32 = 760.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum System {
    #[default]
    All,
    S32x,
    X32Cd,
    GameGear,
    MasterSystem,
    MegaCd,
    MegaDrive,
    MegaLd,
    Sc3000,
    Sg1000,
    NeoGeo,
    NeoGeoCd,
    Atari2600,
    Atari7800,
    NeoGeoPocket,
    NeoGeoPocketColor,
    GameBoy,
    GameBoyColor,
    Gba,
    Lynx,
    Nes,
    Fds,
    Snes,
    Tdo,
    PcEngine,
    PcEngineCd,
    PcEngineLd,
    SuperGrafx,
    PcFx,
    Atari5200,
    Jaguar,
    JaguarCd,
    Atari8Bit,
    ColecoVision,
    Gamecom,
    Odyssey2,
    Intellivision,
    VirtualBoy,
}

pub struct SystemInfo {
    pub key: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub color: Color32,
    pub mark: &'static str,
}

const fn info(
    key: &'static str,
    label: &'static str,
    short: &'static str,
    color: Color32,
    mark: &'static str,
) -> SystemInfo {
    SystemInfo {
        key,
        label,
        short,
        color,
        mark,
    }
}

impl System {
    pub const ROWS: &'static [Self] = &[
        Self::All,
        Self::Tdo,
        Self::Atari2600,
        Self::Atari5200,
        Self::Atari7800,
        Self::Jaguar,
        Self::JaguarCd,
        Self::Lynx,
        Self::Atari8Bit,
        Self::ColecoVision,
        Self::Odyssey2,
        Self::Intellivision,
        Self::PcEngineLd,
        Self::PcEngine,
        Self::PcEngineCd,
        Self::PcFx,
        Self::SuperGrafx,
        Self::Fds,
        Self::GameBoy,
        Self::Gba,
        Self::GameBoyColor,
        Self::Nes,
        Self::Snes,
        Self::VirtualBoy,
        Self::S32x,
        Self::X32Cd,
        Self::GameGear,
        Self::MasterSystem,
        Self::MegaCd,
        Self::MegaDrive,
        Self::MegaLd,
        Self::Sc3000,
        Self::Sg1000,
        Self::NeoGeo,
        Self::NeoGeoCd,
        Self::NeoGeoPocket,
        Self::NeoGeoPocketColor,
        Self::Gamecom,
    ];

    #[must_use]
    #[allow(clippy::too_many_lines)] // One metadata row per library system.
    pub const fn info(self) -> SystemInfo {
        let [md, mcd, s32x, sms, gg, sg] = DARK.system;
        match self {
            Self::All => info("all", "All Games", "All Games", DARK.text, ""),
            Self::Tdo => info(
                "3do.tdo",
                "3DO",
                "3DO",
                Color32::from_rgb(214, 159, 73),
                "3DO",
            ),
            Self::PcFx => info(
                "nec.pcfx",
                "NEC - PC-FX",
                "PC-FX",
                Color32::from_rgb(112, 176, 186),
                "PCFX",
            ),
            Self::Atari2600 => info(
                "atari.2600",
                "Atari - 2600",
                "Atari 2600",
                Color32::from_rgb(204, 139, 94),
                "2600",
            ),
            Self::Atari7800 => info(
                "atari.7800",
                "Atari - 7800",
                "Atari 7800",
                Color32::from_rgb(168, 116, 138),
                "7800",
            ),
            Self::Atari5200 => info(
                "atari.5200",
                "Atari - 5200",
                "Atari 5200",
                Color32::from_rgb(192, 122, 110),
                "5200",
            ),
            Self::Atari8Bit => info(
                "atari.a8",
                "Atari XEGS",
                "Atari XEGS",
                Color32::from_rgb(192, 145, 105),
                "A8",
            ),
            Self::Odyssey2 => info(
                "magnavox.odyssey2",
                "Magnavox / Philips - Odyssey² / Videopac",
                "Odyssey²",
                Color32::from_rgb(206, 170, 108),
                "O²",
            ),
            Self::Jaguar => info(
                "atari.jaguar",
                "Atari - Jaguar",
                "Jaguar",
                Color32::from_rgb(214, 98, 92),
                "JAG",
            ),
            Self::JaguarCd => info(
                "atari.jaguarcd",
                "Atari - Jaguar CD",
                "Jaguar CD",
                Color32::from_rgb(178, 112, 108),
                "JCD",
            ),
            Self::Lynx => info(
                "atari.lynx",
                "Atari - Lynx",
                "Atari Lynx",
                Color32::from_rgb(180, 155, 113),
                "LYNX",
            ),
            Self::ColecoVision => info(
                "coleco.colecovision",
                "Coleco - ColecoVision",
                "ColecoVision",
                Color32::from_rgb(136, 172, 124),
                "CV",
            ),
            Self::PcEngine => info(
                "nec.pce",
                "NEC - PC Engine / TurboGrafx-16",
                "PC Engine",
                Color32::from_rgb(222, 112, 72),
                "PCE",
            ),
            Self::PcEngineLd => info(
                "nec.pceld",
                "NEC - LD-ROM² (LaserActive)",
                "LD-ROM²",
                Color32::from_rgb(182, 136, 74),
                "LD²",
            ),
            Self::PcEngineCd => info(
                "nec.pcecd",
                "NEC - PC Engine CD / TurboGrafx-CD",
                "PC Engine CD",
                Color32::from_rgb(208, 148, 62),
                "PCCD",
            ),
            Self::SuperGrafx => info(
                "nec.sgx",
                "NEC - SuperGrafx",
                "SuperGrafx",
                Color32::from_rgb(196, 92, 116),
                "SGX",
            ),
            Self::GameBoy => info(
                "nintendo.gb",
                "Nintendo - Game Boy",
                "Game Boy",
                Color32::from_rgb(134, 168, 114),
                "GB",
            ),
            Self::Gba => info(
                "nintendo.gba",
                "Nintendo - Game Boy Advance",
                "Game Boy Advance",
                Color32::from_rgb(98, 170, 180),
                "GBA",
            ),
            Self::GameBoyColor => info(
                "nintendo.gbc",
                "Nintendo - Game Boy Color",
                "Game Boy Color",
                Color32::from_rgb(142, 126, 212),
                "GBC",
            ),
            Self::Nes => info(
                "nintendo.nes",
                "Nintendo - NES / Famicom",
                "NES / Famicom",
                Color32::from_rgb(188, 102, 102),
                "NES",
            ),
            Self::Fds => info(
                "nintendo.fds",
                "Nintendo - Famicom Disk System",
                "Famicom Disk System",
                Color32::from_rgb(196, 134, 82),
                "FDS",
            ),
            Self::Snes => info(
                "nintendo.snes",
                "Nintendo - Super Nintendo",
                "Super Nintendo",
                Color32::from_rgb(126, 112, 204),
                "SNES",
            ),
            Self::S32x => info("sega.32x", "Sega - 32X", "32X", s32x, "32X"),
            Self::X32Cd => info("sega.32xcd", "Sega - 32X CD", "32X CD", s32x, "32XCD"),
            Self::GameGear => info("sega.gg", "Sega - Game Gear", "Game Gear", gg, "GG"),
            Self::MasterSystem => info(
                "sega.sms",
                "Sega - Master System - Mark III",
                "Master System",
                sms,
                "SMS",
            ),
            Self::MegaCd => info(
                "sega.mcd",
                "Sega - Mega CD & Sega CD",
                "Mega CD",
                mcd,
                "MCD",
            ),
            Self::MegaDrive => info(
                "sega.md",
                "Sega - Mega Drive - Genesis",
                "Mega Drive",
                md,
                "MD",
            ),
            Self::MegaLd => info(
                "sega.mld",
                "Sega - Mega LD (LaserActive)",
                "Mega LD",
                mcd,
                "LD",
            ),
            Self::Sc3000 => info("sega.sc3000", "Sega - SC-3000", "SC-3000", sg, "SC"),
            Self::Sg1000 => info("sega.sg1000", "Sega - SG-1000", "SG-1000", sg, "SG"),
            Self::NeoGeo => info(
                "snk.neogeo",
                "SNK - Neo Geo",
                "Neo Geo",
                Color32::from_rgb(204, 152, 92),
                "NEO",
            ),
            Self::NeoGeoCd => info(
                "snk.ngcd",
                "SNK - Neo Geo CD",
                "Neo Geo CD",
                Color32::from_rgb(206, 164, 238),
                "NGCD",
            ),
            Self::NeoGeoPocket => info(
                "snk.ngp",
                "SNK - Neo Geo Pocket",
                "Pocket",
                Color32::from_rgb(112, 146, 214),
                "NGP",
            ),
            Self::NeoGeoPocketColor => info(
                "snk.ngpc",
                "SNK - Neo Geo Pocket Color",
                "Pocket Color",
                Color32::from_rgb(208, 120, 164),
                "NGPC",
            ),
            Self::Gamecom => info(
                "tiger.gamecom",
                "Tiger - Game.com",
                "Game.com",
                Color32::from_rgb(150, 172, 104),
                "GCOM",
            ),
            Self::Intellivision => info(
                "mattel.intv",
                "Mattel - Intellivision",
                "Intellivision",
                Color32::from_rgb(196, 152, 92),
                "INTV",
            ),
            Self::VirtualBoy => info(
                "nintendo.vb",
                "Nintendo - Virtual Boy",
                "Virtual Boy",
                Color32::from_rgb(216, 84, 100),
                "VB",
            ),
        }
    }

    /// Systems offered in pickers and settings. A system without a machine to
    /// launch stays out.
    pub const CATALOG: &'static [Self] = &[
        Self::Tdo,
        Self::Atari2600,
        Self::Atari5200,
        Self::Atari7800,
        Self::Jaguar,
        Self::JaguarCd,
        Self::Lynx,
        Self::ColecoVision,
        Self::Odyssey2,
        Self::Intellivision,
        Self::PcEngineLd,
        Self::PcEngine,
        Self::PcEngineCd,
        Self::PcFx,
        Self::SuperGrafx,
        Self::Fds,
        Self::GameBoy,
        Self::Gba,
        Self::GameBoyColor,
        Self::Nes,
        Self::Snes,
        Self::VirtualBoy,
        Self::S32x,
        Self::X32Cd,
        Self::GameGear,
        Self::MasterSystem,
        Self::MegaCd,
        Self::MegaDrive,
        Self::MegaLd,
        Self::Sc3000,
        Self::Sg1000,
        Self::NeoGeo,
        Self::NeoGeoCd,
        Self::NeoGeoPocket,
        Self::NeoGeoPocketColor,
        Self::Gamecom,
    ];

    /// Maker group prefix from the library label (for example `"Sega"`).
    #[must_use]
    pub fn maker(self) -> &'static str {
        self.info()
            .label
            .split_once(" - ")
            .map_or("", |(vendor, _)| vendor)
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ROWS.iter().copied().find(|row| row.info().key == key)
    }
}

pub(super) struct Counts {
    pub present: [usize; System::ROWS.len()],
    pub matching: [usize; System::ROWS.len()],
    /// Games with a last-played date, the Recently played entry's count.
    pub recent: usize,
}

impl Default for Counts {
    // Arrays past 32 entries have no derived `Default`.
    fn default() -> Self {
        Self {
            present: [0; System::ROWS.len()],
            matching: [0; System::ROWS.len()],
            recent: 0,
        }
    }
}

impl Counts {
    pub fn rows(&self) -> impl Iterator<Item = System> + '_ {
        System::ROWS
            .iter()
            .copied()
            .filter(|&s| s == System::All || self.present[s as usize] != 0)
    }

    pub fn step(&self, system: System, forward: bool) -> System {
        let mut rows = self.rows();
        if forward {
            rows.find(|&row| row == system);
            rows.next().unwrap_or(system)
        } else {
            rows.take_while(|&row| row != system)
                .last()
                .unwrap_or(system)
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Drawer {
    #[default]
    Closed,
    Opening,
    Open,
}

#[derive(Default)]
pub(super) struct Sidebar {
    pub drawer: Drawer,
    fold_focus: bool,
    was_focused: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Toggle,
    Select(System),
    /// The Recently played entry under All Games (UX-A5): it narrows the
    /// list to played games, whichever system is shown.
    Recent,
    Collection,
    /// The context menu's "Start console without a game" items.
    StartConsole(ConsoleBoot),
}

impl Sidebar {
    pub fn drawer_is_open(&self) -> bool {
        self.drawer != Drawer::Closed
    }

    pub fn row_id(id: Id, system: System) -> Id {
        id.with(system.info().key)
    }

    pub fn focused(ui: &Ui, id: Id, system: System) -> bool {
        ui.memory(|m| m.has_focus(id.with("fold")) || m.has_focus(Self::row_id(id, system)))
    }

    pub fn recent_id(id: Id) -> Id {
        id.with("recently played")
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        id: Id,
        counts: &Counts,
        (system, recent): (System, bool),
        rail: bool,
    ) -> Option<Action> {
        let (selected, mut action) = self.navigate(ui, id, counts, system);
        let fold = id.with("fold");
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0, DARK.surface);
        ui.painter()
            .vline(area.right() - 0.5, area.y_range(), design::hairline());
        let y = area.top() + space::LG + size::CONTROL / 2.;
        let x = if rail {
            area.center().x - 0.5
        } else {
            area.right() - space::LG - size::CONTROL / 2.
        };
        if !rail {
            crate::i18n::paint_text(
                ui.painter(),
                pos2(area.left() + space::XL, y),
                Align2::LEFT_CENTER,
                t!("library-systems"),
                text::semibold(text::SM),
                DARK.muted,
            );
        }
        let rect = Rect::from_center_size(pos2(x, y), vec2(size::CONTROL, size::CONTROL));
        let fold_label = if rail {
            t!("library-systems-open")
        } else {
            t!("library-systems-collapse")
        };
        let fold_response = control(ui, rect, fold, self.fold_focus, &fold_label, None);
        draw_fold(ui, &fold_response, rail);
        if fold_response.clicked() {
            action = Some(Action::Toggle);
        }
        if fold_response.has_focus() {
            self.fold_focus = true;
        }

        ui.add_space(2. * space::LG + size::CONTROL);
        let scroll = ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false]);
        scroll.show(ui, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(Role::List);
                n.set_label(t!("library-systems"));
                n.set_size_of_set(counts.rows().count());
            });
            ui.spacing_mut().item_spacing.y = space::XXS;
            for row in counts.rows() {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                let rect = rect.shrink2(vec2(if rail { 6. } else { space::SM }, 0.));
                let count = counts.matching[row as usize];
                let label = t!("library-system-row", system = row_name(row), count = count);
                let response = control(
                    ui,
                    rect,
                    Self::row_id(id, row),
                    row == selected && !self.fold_focus,
                    &label,
                    Some(row == selected),
                );
                draw_row(ui, &response, row, count, row == selected, rail);
                design::context_menu(&response, |ui| {
                    if let Some(boot) = start_console_items(ui) {
                        action = Some(Action::StartConsole(boot));
                    }
                });
                if response.gained_focus() {
                    self.fold_focus = false;
                    response.scroll_to_me(None);
                }
                if response.clicked() || (response.has_focus() && row != selected) {
                    self.fold_focus = false;
                    action = Some(Action::Select(row));
                }
                if row == System::All {
                    // Like a store's library: Recently played sits right
                    // under All Games, before the systems.
                    if recent_row(ui, Self::recent_id(id), counts.recent, recent, rail) {
                        self.fold_focus = false;
                        action = Some(Action::Recent);
                    }
                }
                if row == System::All && counts.rows().nth(1).is_some() {
                    let y = ui.cursor().top() + space::XS;
                    ui.painter().hline(
                        area.x_range()
                            .shrink(if rail { space::SM } else { space::LG }),
                        y,
                        design::hairline(),
                    );
                    ui.add_space(space::MD + space::XS - space::XXS);
                }
            }
        });
        let focused_row = match &action {
            Some(Action::Select(row)) => *row,
            _ => selected,
        };
        self.was_focused = Self::focused(ui, id, focused_row);
        action
    }

    fn navigate(
        &mut self,
        ui: &Ui,
        id: Id,
        counts: &Counts,
        system: System,
    ) -> (System, Option<Action>) {
        let focused = Self::focused(ui, id, system);
        // egui surrenders focus at the start of a pass carrying Escape.
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        let has_keyboard = ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
            && (focused || (escape && self.was_focused));
        if !has_keyboard {
            self.fold_focus = false;
        }
        let mut selected = system;
        let mut action = None;
        let fold = id.with("fold");
        if has_keyboard {
            let at_fold = ui.memory(|m| m.has_focus(fold));
            let take = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let tab = self.drawer_is_open()
                && ui.input_mut(|input| {
                    input.consume_key(Modifiers::SHIFT, Key::Tab)
                        || input.consume_key(Modifiers::NONE, Key::Tab)
                });
            let enter = !at_fold && take(Key::Enter);
            let right = take(Key::ArrowRight);
            let escape = take(Key::Escape);
            let mut target = None;
            if enter || right || escape {
                action = Some(Action::Collection);
            } else if take(Key::ArrowUp) {
                if system == System::All || at_fold {
                    target = Some(fold);
                } else {
                    selected = counts.step(system, false);
                    target = Some(Self::row_id(id, selected));
                }
            } else if take(Key::ArrowDown) {
                selected = if at_fold {
                    System::All
                } else {
                    counts.step(system, true)
                };
                target = Some(Self::row_id(id, selected));
            } else if take(Key::Home) {
                selected = System::All;
                target = Some(Self::row_id(id, selected));
            } else if take(Key::End) {
                selected = counts.rows().last().unwrap_or_default();
                target = Some(Self::row_id(id, selected));
            }
            if let Some(target) = target.or_else(|| {
                tab.then(|| {
                    if at_fold {
                        fold
                    } else {
                        Self::row_id(id, selected)
                    }
                })
            }) {
                self.fold_focus = target == fold;
                ui.memory_mut(|m| {
                    m.move_focus(FocusDirection::None);
                    m.request_focus(target);
                });
                if selected != system {
                    action = Some(Action::Select(selected));
                }
            }
        }
        (selected, action)
    }

    pub fn enter(&mut self, ui: &Ui, id: Id, system: System) {
        self.fold_focus = false;
        ui.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            m.request_focus(Self::row_id(id, system));
        });
    }
}

/// Start console without a game: the Game menu's list (UX-A2), which
/// sends the same commands.
fn start_console_items(ui: &mut Ui) -> Option<ConsoleBoot> {
    design::menu_indent(ui, |ui| ui.weak(t!("shell-menu-start-console")));
    let mut chosen = None;
    for boot in ConsoleBoot::ALL {
        let response = ui.button(t!(boot.message_id()));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_role(Role::MenuItem));
        if response.clicked() {
            chosen = Some(boot);
            ui.close();
        }
    }
    chosen
}

/// The Recently played entry: a toggle in the Tab order, spoken as
/// "Recently played" with its on or off state. Returns whether it was
/// clicked.
fn recent_row(ui: &mut Ui, id: Id, count: usize, active: bool, rail: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let rect = rect.shrink2(vec2(if rail { 6. } else { space::SM }, 0.));
    let label = t!("library-recently-played");
    let response = control(ui, rect, id, true, &label, None);
    let shown = active ^ response.clicked();
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_toggled(if shown {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        });
    });
    let painter = ui.painter();
    let fill = if active {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::MD, fill);
    let ink = if active { DARK.accent_text } else { DARK.text };
    let at = if rail {
        rect.center()
    } else {
        rect.left_center() + vec2(space::LG + 4., 0.)
    };
    // A clock face: a ring and two hands.
    let stroke = Stroke::new(1.5, ink);
    painter.circle_stroke(at, 5.5, stroke);
    painter.line_segment([at, at + vec2(0., -3.5)], stroke);
    painter.line_segment([at, at + vec2(2.5, 0.)], stroke);
    if !rail {
        let number = painter.text(
            rect.right_center() - vec2(space::LG, 0.),
            Align2::RIGHT_CENTER,
            count.to_string(),
            text::regular(text::SM),
            DARK.muted,
        );
        let left = at.x + 4. + space::LG;
        let mut job = LayoutJob::default();
        job.append(
            &label,
            0.,
            TextFormat::simple(text::regular(text::BASE), ink),
        );
        job.wrap = TextWrapping::truncate_at_width((number.left() - space::MD - left).max(0.));
        let galley = painter.layout_job(job);
        painter.galley(pos2(left, at.y - galley.size().y / 2.), galley, ink);
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
    response.clicked()
}

fn control(
    ui: &Ui,
    rect: Rect,
    id: Id,
    tab: bool,
    label: &str,
    selected: Option<bool>,
) -> Response {
    let access_focus =
        ui.input(|input| input.has_accesskit_action_request(id, egui::accesskit::Action::Focus));
    let sense = if tab || access_focus || ui.memory(|m| m.has_focus(id)) {
        Sense::click()
    } else {
        Sense::CLICK
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| match selected {
        Some(selected) => WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, label),
        None => WidgetInfo::labeled(Role::Button, ui.is_enabled(), label),
    });
    if response.clicked() || access_focus {
        response.request_focus();
    }
    response.on_hover_text(label)
}

fn draw_fold(ui: &Ui, response: &Response, rail: bool) {
    let rect = response.rect;
    let painter = ui.painter();
    painter.rect(
        rect,
        radius::MD,
        if response.hovered() {
            DARK.hover
        } else {
            DARK.raised
        },
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    let direction = if rail { 1. } else { -1. };
    for x in [-1., 5.] {
        let tip = rect.center() + vec2(x * direction, 0.);
        painter.line(
            vec![
                tip - vec2(4. * direction, 4.5),
                tip,
                tip - vec2(4. * direction, -4.5),
            ],
            Stroke::new(1.5, DARK.text),
        );
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
}

fn rail_mark_colors(system: System, dimmed: bool) -> (Color32, Color32, Color32) {
    let color = system.info().color;
    let edge = if dimmed {
        DARK.surface.lerp_to_gamma(color, 0.45)
    } else {
        color
    };
    let fill = DARK.surface.lerp_to_gamma(edge, 0.5);
    let ink = if dimmed { DARK.muted } else { DARK.strong };
    (edge, fill, ink)
}

/// The name a Systems row shows: the canonical system name, never
/// translated, or the translated All Games entry (ADR-0023).
fn row_name(system: System) -> String {
    if system == System::All {
        t!("library-systems-all")
    } else {
        system.info().label.to_owned()
    }
}

fn draw_row(
    ui: &Ui,
    response: &Response,
    system: System,
    count: usize,
    selected: bool,
    rail: bool,
) {
    let rect = response.rect;
    let painter = ui.painter();
    let fill = if selected {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::MD, fill);
    let ink = match (selected, count) {
        (_, 0) => DARK.muted,
        (true, _) => DARK.accent_text,
        (false, _) => DARK.text,
    };
    let meta = system.info();
    let color = if count == 0 {
        DARK.surface.lerp_to_gamma(meta.color, 0.45)
    } else {
        meta.color
    };
    let at = if rail {
        rect.center()
    } else {
        rect.left_center() + vec2(space::LG + 4., 0.)
    };
    if system == System::All {
        for (x, y) in [(-5., -5.), (1., -5.), (-5., 1.), (1., 1.)] {
            painter.rect_filled(Rect::from_min_size(at + vec2(x, y), vec2(4., 4.)), 1, ink);
        }
    } else if rail {
        let badge = Rect::from_center_size(at, vec2(30., 18.));
        let (edge, fill, ink) = rail_mark_colors(system, count == 0);
        painter.rect(
            badge,
            radius::SM,
            fill,
            Stroke::new(1., edge),
            StrokeKind::Inside,
        );
        painter.text(
            at,
            Align2::CENTER_CENTER,
            meta.mark,
            text::semibold(text::XS),
            ink,
        );
    } else {
        painter.circle_filled(at, 4., color);
    }
    if !rail {
        let number = painter.text(
            rect.right_center() - vec2(space::LG, 0.),
            Align2::RIGHT_CENTER,
            count.to_string(),
            text::regular(text::SM),
            DARK.muted,
        );
        let left = at.x + 4. + space::LG;
        let mut job = LayoutJob::default();
        let font = if system == System::All {
            text::semibold(text::BASE)
        } else {
            text::regular(text::BASE)
        };
        let name = row_name(system);
        let console = if let Some((vendor, console)) = name.split_once(" - ") {
            job.append(
                &format!("{vendor} - "),
                0.,
                TextFormat::simple(font.clone(), DARK.muted),
            );
            console
        } else {
            name.as_str()
        };
        job.append(console, 0., TextFormat::simple(font, ink));
        job.wrap = TextWrapping::truncate_at_width((number.left() - space::MD - left).max(0.));
        let galley = painter.layout_job(job);
        painter.galley(pos2(left, at.y - galley.size().y / 2.), galley, ink);
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
}

pub(super) fn pad_hints(ui: &Ui, bar: Rect, systems: bool) {
    let areas = t!("library-hint-areas");
    if systems {
        let up_down = t!("library-hint-key-up-down");
        let system = t!("library-hint-system");
        let to_games = t!("library-hint-to-games");
        draw_hints(
            ui,
            bar,
            &[
                (up_down.as_str(), system.as_str()),
                ("LB RB", areas.as_str()),
                ("A", to_games.as_str()),
            ],
        );
    } else {
        let left = t!("library-hint-key-left");
        let systems_hint = t!("library-hint-systems");
        let play = t!("library-hint-play");
        draw_hints(
            ui,
            bar,
            &[
                (left.as_str(), systems_hint.as_str()),
                ("LB RB", areas.as_str()),
                ("A", play.as_str()),
            ],
        );
    }
}

/// The controller hint bar: key caps and what they do, right-aligned.
/// Both are painted through [`crate::i18n::paint_text`], so the
/// pseudo-locale report sees them (UX-B2).
pub(super) fn draw_hints(ui: &Ui, bar: Rect, hints: &[(&str, &str)]) {
    let painter = ui.painter().with_clip_rect(bar.intersect(ui.clip_rect()));
    painter.rect_filled(bar, 0, DARK.panel);
    painter.hline(bar.x_range(), bar.top(), design::hairline());
    let mut x = bar.right() - space::LG;
    for &(button, action) in hints {
        let words = painter.layout_no_wrap(action.to_owned(), text::regular(text::SM), DARK.text);
        let key = painter.layout_no_wrap(button.to_owned(), text::semibold(text::XS), DARK.strong);
        let width = (key.size().x + 10.).max(20.);
        let left = x - words.size().x - space::SM - width;
        if left < bar.left() {
            break;
        }
        let cap = Rect::from_min_size(pos2(left, bar.center().y - 10.), vec2(width, 20.));
        painter.rect(
            cap,
            radius::FULL,
            DARK.raised,
            Stroke::new(1., DARK.border_strong),
            StrokeKind::Inside,
        );
        crate::i18n::paint_text(
            &painter,
            cap.center(),
            Align2::CENTER_CENTER,
            button,
            text::semibold(text::XS),
            DARK.strong,
        );
        crate::i18n::paint_text(
            &painter,
            pos2(x, bar.center().y),
            Align2::RIGHT_CENTER,
            action,
            text::regular(text::SM),
            DARK.text,
        );
        x = left - space::XL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn rail_marks_meet_aa_in_both_states() {
        for &system in &System::ROWS[1..] {
            for dimmed in [false, true] {
                let (_, fill, ink) = rail_mark_colors(system, dimmed);
                assert!(
                    crate::theme::contrast(ink, fill) >= 4.5,
                    "{system:?}, dimmed={dimmed}"
                );
            }
        }
    }

    #[test]
    fn catalogue_keys_are_unique_and_systems_are_in_label_order() {
        let entries: Vec<_> = System::ROWS.iter().copied().map(System::info).collect();
        assert_eq!(entries[0].label, "All Games");
        assert!(
            entries[1..]
                .windows(2)
                .all(|pair| pair[0].label.to_ascii_lowercase() < pair[1].label.to_ascii_lowercase())
        );
        assert_eq!(
            entries
                .iter()
                .map(|row| row.key)
                .collect::<HashSet<_>>()
                .len(),
            entries.len()
        );
        for &system in System::ROWS {
            assert_eq!(System::from_key(system.info().key), Some(system));
        }
        let expected_catalog: Vec<_> = System::ROWS
            .iter()
            .copied()
            .filter(|&s| !matches!(s, System::All | System::Atari8Bit))
            .collect();
        assert_eq!(System::CATALOG, expected_catalog.as_slice());
    }
}
