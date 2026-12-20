// SPDX-License-Identifier: MPL-2.0
//! Mockups of the systems sidebar, the library views and the game sidebar
//! (frontend.md, "Library views and the game sidebar"). They are pictures
//! for a decision, not the feature: the games, their covers, their
//! screenshots and their compatibility data are made up, the layout is
//! painted here and nothing is wired to the shell. What is real is what
//! they are drawn from: the design tokens, the compatibility badge and the
//! generated cover.
//!
//! `TOP_UI_DUMP=<dir>` writes each scene as `library-<scene>.png`.
use egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{
    Painter as UiPainter, UiBridge, UiInput,
    accesskit::Role,
    design::{self, Chip, DARK, Meter, Tone, radius, shadow, size, space, text},
    game_list::{
        Compat,
        cover::{placeholder, system_mark},
    },
    shell::{Shell, ShellModel},
};

const SCALE: f32 = 1.5;
/// 1440 × 900 points.
const WINDOW: [u32; 2] = [2160, 1350];
const SIDEBAR: f32 = 360.;
/// The systems sidebar on the left, open.
const SYSTEMS: f32 = 272.;
/// Either sidebar, collapsed.
const RAIL: f32 = 48.;
/// A grid tile: the cover, a title on up to two lines, the chip and meter.
const TILE: egui::Vec2 = vec2(156., 276.);
/// 720 × 900 points: under the width where both sidebars fit beside a
/// usable collection.
const NARROW: [u32; 2] = [1080, 1350];

struct Game {
    title: &'static str,
    system: &'static str,
    region: &'static str,
    year: u16,
    publisher: &'static str,
    compat: Compat,
    /// A person checked it, not only the automatic sweep.
    human: bool,
    /// A made-up cover: its hue and its width over its height. `None`
    /// draws the generated cover, as a game with no hosted art would.
    art: Option<(f32, f32)>,
    played: Option<&'static str>,
}

#[rustfmt::skip]
const GAMES: [Game; 18] = [
    Game { title: "Alpine Rally '94", system: "Mega Drive", region: "EU", year: 1994, publisher: "Northwind", compat: Compat::Perfect, human: true, art: Some((0.58, 0.71)), played: Some("Today") },
    Game { title: "Castle of Clocks", system: "Mega Drive", region: "JP", year: 1992, publisher: "Hoshi Soft", compat: Compat::Playable, human: true, art: Some((0.76, 0.71)), played: Some("Yesterday") },
    Game { title: "Comet Courier: Deliveries Beyond the Ring", system: "32X", region: "US", year: 1995, publisher: "Blue Lathe", compat: Compat::Ingame, human: false, art: Some((0.07, 0.71)), played: Some("5 Dec") },
    Game { title: "Deep Harbor", system: "Mega-CD", region: "JP", year: 1993, publisher: "Hoshi Soft", compat: Compat::Intro, human: false, art: Some((0.52, 1.0)), played: None },
    Game { title: "時計じかけの城", system: "Mega Drive", region: "JP", year: 1991, publisher: "Hoshi Soft", compat: Compat::Untested, human: false, art: None, played: None },
    Game { title: "Gear Garden", system: "Game Gear", region: "World", year: 1993, publisher: "Pocket Works", compat: Compat::Perfect, human: true, art: Some((0.33, 0.78)), played: None },
    Game { title: "Harvest Hollow", system: "Master System", region: "EU", year: 1989, publisher: "Northwind", compat: Compat::Playable, human: false, art: Some((0.12, 0.71)), played: Some("30 Nov") },
    Game { title: "Iron Lanterns", system: "Mega Drive", region: "US", year: 1993, publisher: "Blue Lathe", compat: Compat::Loads, human: false, art: None, played: None },
    Game { title: "Lunar Postman", system: "Mega Drive", region: "JP", year: 1990, publisher: "Hoshi Soft", compat: Compat::Playable, human: true, art: Some((0.66, 0.71)), played: None },
    Game { title: "Midnight Kart", system: "32X", region: "EU", year: 1995, publisher: "Northwind", compat: Compat::Nothing, human: false, art: Some((0.92, 0.71)), played: None },
    Game { title: "Paper Kingdom", system: "Master System", region: "BR", year: 1991, publisher: "Tucano", compat: Compat::Untested, human: false, art: None, played: None },
    Game { title: "Quartz Runner", system: "Mega Drive", region: "World", year: 1994, publisher: "Blue Lathe", compat: Compat::Ingame, human: true, art: Some((0.45, 0.71)), played: None },
    Game { title: "Tidewater Tales", system: "Mega-CD", region: "US", year: 1994, publisher: "Blue Lathe", compat: Compat::Untested, human: false, art: Some((0.55, 0.56)), played: None },
    Game { title: "Rooftop Relay", system: "Game Gear", region: "JP", year: 1992, publisher: "Pocket Works", compat: Compat::Playable, human: false, art: None, played: None },
    Game { title: "Saffron Skies", system: "Mega Drive", region: "EU", year: 1993, publisher: "Northwind", compat: Compat::Perfect, human: true, art: Some((0.10, 0.71)), played: None },
    Game { title: "Tin Soldier Tactics", system: "Master System", region: "EU", year: 1990, publisher: "Northwind", compat: Compat::Intro, human: false, art: Some((0.00, 0.71)), played: None },
    Game { title: "Vector Vole", system: "SG-1000", region: "JP", year: 1984, publisher: "Hoshi Soft", compat: Compat::Untested, human: false, art: None, played: None },
    Game { title: "Willow & Wire", system: "Mega Drive", region: "US", year: 1995, publisher: "Blue Lathe", compat: Compat::Playable, human: true, art: Some((0.40, 0.71)), played: None },
];
const SELECTED: usize = 1;

/// The systems sidebar's rows: the name a game carries in the library, and
/// the label the sidebar shows (frontend.md, "The systems sidebar"). In
/// label order; a system with no game in the library has no row, so
/// SC-3000 is absent from these pictures.
const CATALOGUE: [(&str, &str); 7] = [
    ("32X", "Sega - 32X"),
    ("Game Gear", "Sega - Game Gear"),
    ("Master System", "Sega - Master System - Mark III"),
    ("Mega-CD", "Sega - Mega CD & Sega CD"),
    ("Mega Drive", "Sega - Mega Drive - Genesis"),
    ("SC-3000", "Sega - SC-3000"),
    ("SG-1000", "Sega - SG-1000"),
];

/// What the collection shows: one system or all of them, and the one
/// filter these pictures use.
#[derive(Clone, Copy, PartialEq)]
struct Filter {
    system: Option<&'static str>,
    playable: bool,
}

const EVERYTHING: Filter = Filter {
    system: None,
    playable: false,
};

impl Filter {
    fn admits(self, game: &Game) -> bool {
        self.system.is_none_or(|system| game.system == system)
            && (!self.playable || matches!(game.compat, Compat::Perfect | Compat::Playable))
    }
}

/// All Games, then each system the library has, with how many games it
/// would show under the other filters.
fn system_rows(filter: Filter) -> Vec<(Option<&'static str>, &'static str, usize)> {
    let matching = |system: Option<&'static str>| {
        GAMES
            .iter()
            .filter(|game| Filter { system, ..filter }.admits(game))
            .count()
    };
    let mut rows = vec![(None, "All Games", matching(None))];
    rows.extend(
        CATALOGUE
            .into_iter()
            .filter(|(system, _)| GAMES.iter().any(|game| game.system == *system))
            .map(|(system, words)| (Some(system), words, matching(Some(system)))),
    );
    rows
}

/// Which way the systems sidebar is: open, folded to its rail, open with
/// the keyboard or the pad in it, or over a narrow window's collection.
#[derive(Clone, Copy, PartialEq)]
enum Left {
    Open,
    Rail,
    Focused,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Table,
    Grid,
    List,
}

/// The sidebar is there whenever a game is selected: open, open with the
/// keyboard in it, or collapsed to its rail.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Rail,
    Open(Tab),
    Focused(Tab),
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Details,
    Hacks,
    Cheats,
    Saves,
}

fn hsv(hue: f32, saturation: f32, value: f32) -> Color32 {
    egui::epaint::Hsva::new(hue.rem_euclid(1.), saturation, value, 1.).into()
}

fn gradient(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    for (corner, color) in [
        (rect.left_top(), top),
        (rect.right_top(), top),
        (rect.right_bottom(), bottom),
        (rect.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

fn label(painter: &Painter, at: Pos2, anchor: Align2, text: &str, font: FontId, color: Color32) {
    painter.text(at, anchor, text, font, color);
}

/// Text on at most `lines` lines within `width`, from `at` down.
fn wrapped(
    painter: &Painter,
    at: Pos2,
    width: f32,
    lines: usize,
    text: &str,
    font: FontId,
    color: Color32,
) -> f32 {
    // At most `lines` rows, the last ending in an ellipsis when cut.
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = lines;
    let galley = painter.layout_job(job);
    let height: f32 = galley.rows.iter().take(lines).map(|row| row.height()).sum();
    let clip = Rect::from_min_size(at, vec2(width, height));
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .galley(at, galley, color);
    height
}

/// A stand-in for hosted box art: a painted scene with the title on it.
fn fake_art(painter: &Painter, rect: Rect, game: &Game, hue: f32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let (w, h) = (rect.width(), rect.height());
    let at = |x: f32, y: f32| rect.min + vec2(w * x, h * y);
    gradient(
        &painter,
        rect,
        hsv(hue, 0.55, 0.62),
        hsv(hue + 0.08, 0.72, 0.2),
    );
    painter.circle_filled(at(0.68, 0.40), w * 0.2, hsv(hue + 0.45, 0.3, 0.97));
    painter.add(Shape::convex_polygon(
        vec![
            at(0., 1.),
            at(0., 0.72),
            at(0.34, 0.5),
            at(0.62, 0.8),
            at(0.62, 1.),
        ],
        hsv(hue + 0.04, 0.65, 0.16),
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![at(0.4, 1.), at(0.84, 0.58), at(1., 0.7), at(1., 1.)],
        hsv(hue + 0.02, 0.6, 0.11),
        Stroke::NONE,
    ));
    // A spine in the system's colour, as a boxed game has.
    let (color, mark) = system_mark(game.system);
    painter.rect_filled(Rect::from_min_size(rect.min, vec2(w * 0.09, h)), 0, color);
    // A thumbnail is too small for words.
    if w > 60. {
        let font = text::semibold((w * 0.115).clamp(7., 17.));
        let inset = w * 0.09 + (w * 0.06).max(3.);
        wrapped(
            &painter,
            rect.min + vec2(inset + 1., h * 0.07 + 1.),
            w - inset - 4.,
            3,
            game.title,
            font.clone(),
            Color32::from_black_alpha(160),
        );
        wrapped(
            &painter,
            rect.min + vec2(inset, h * 0.07),
            w - inset - 4.,
            3,
            game.title,
            font,
            Color32::WHITE,
        );
    }
    if w > 60. {
        label(
            &painter,
            rect.right_bottom() - vec2(w * 0.06, h * 0.04),
            Align2::RIGHT_BOTTOM,
            mark,
            text::semibold((w * 0.1).clamp(7., 13.)),
            Color32::from_white_alpha(200),
        );
    }
    painter.rect_stroke(
        rect,
        0,
        Stroke::new(1., Color32::from_black_alpha(90)),
        StrokeKind::Inside,
    );
}

/// The game's cover inside `slot`: its own proportions, standing on the
/// slot's bottom edge. Art if it has some, the generated cover if not.
fn cover(painter: &Painter, slot: Rect, game: &Game) -> Rect {
    let ratio = game.art.map_or(0.71, |(_, ratio)| ratio);
    let mut size = vec2(slot.height() * ratio, slot.height());
    if size.x > slot.width() {
        size = vec2(slot.width(), slot.width() / ratio);
    }
    let rect = Rect::from_min_size(
        pos2(slot.center().x - size.x / 2., slot.bottom() - size.y),
        size,
    );
    painter.add(shadow::POPUP.as_shape(rect, 3));
    match game.art {
        Some((hue, _)) => fake_art(painter, rect, game, hue),
        None => placeholder(painter, rect, game.system, game.title),
    }
    rect
}

/// A stand-in for a native-resolution capture, in big pixels.
#[allow(clippy::cast_precision_loss)]
fn fake_screen(painter: &Painter, rect: Rect, seed: u32, title_screen: bool) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let hue = (seed as f32 * 0.137).fract();
    let unit = rect.width() / 80.;
    let cell = |x: f32, y: f32, w: f32, h: f32| {
        Rect::from_min_size(rect.min + vec2(x, y) * unit, vec2(w, h) * unit)
    };
    if title_screen {
        gradient(
            &painter,
            rect,
            hsv(hue, 0.7, 0.22),
            hsv(hue + 0.1, 0.8, 0.07),
        );
        for (row, width) in [(14., 46.), (22., 38.), (30., 46.)] {
            painter.rect_filled(
                cell(40. - width / 2., row, width, 5.),
                0,
                hsv(hue + 0.5, 0.5, 0.95),
            );
        }
        label(
            &painter,
            rect.center_bottom() - vec2(0., rect.height() * 0.2),
            Align2::CENTER_CENTER,
            "PRESS START",
            FontId::monospace((unit * 4.2).max(6.)),
            Color32::WHITE,
        );
        return;
    }
    gradient(
        &painter,
        rect,
        hsv(hue + 0.55, 0.5, 0.85),
        hsv(hue + 0.5, 0.35, 0.98),
    );
    for step in 0..20_u8 {
        let x = f32::from(step) * 4.;
        let height = 16. + 7. * (x * 0.09 + seed as f32).sin() + 4. * (x * 0.23).cos();
        painter.rect_filled(
            cell(x, 44. - height, 4., height),
            0,
            hsv(hue + 0.3, 0.45, 0.5),
        );
    }
    for tile in 0..10_u8 {
        let shade = if tile % 2 == 0 { 0.42 } else { 0.34 };
        painter.rect_filled(
            cell(f32::from(tile) * 8., 44., 8., 12.),
            0,
            hsv(hue + 0.08, 0.6, shade),
        );
    }
    painter.rect_filled(cell(0., 44., 80., 1.5), 0, hsv(hue + 0.3, 0.7, 0.7));
    painter.rect_filled(cell(46., 30., 18., 3.), 0, hsv(hue + 0.08, 0.55, 0.55));
    painter.rect_filled(cell(22., 35., 5., 9.), 0, hsv(hue + 0.9, 0.8, 0.9));
    painter.rect_filled(cell(23., 32., 3., 3.), 0, hsv(0.08, 0.4, 1.));
    painter.rect_filled(cell(3., 3., 16., 2.), 0, Color32::WHITE);
    painter.rect_filled(cell(60., 3., 17., 2.), 0, hsv(0.14, 0.8, 1.));
}

/// The three-way view switch: a table, a grid, a list.
fn view_switch(painter: &Painter, right_center: Pos2, view: View) -> Rect {
    let segment = vec2(32., 28.);
    let rect = Rect::from_min_size(
        right_center - vec2(3. * segment.x, segment.y / 2.),
        vec2(3. * segment.x, segment.y),
    );
    painter.rect(
        rect,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    for (index, mode) in [View::Table, View::Grid, View::List]
        .into_iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)]
        let cell = Rect::from_min_size(rect.min + vec2(index as f32 * segment.x, 0.), segment);
        let ink = if mode == view {
            painter.rect_filled(cell.shrink(2.), radius::SM, DARK.accent_subtle);
            DARK.accent_text
        } else {
            DARK.muted
        };
        let c = cell.center();
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            painter.rect_filled(Rect::from_min_size(c + vec2(x, y), vec2(w, h)), 1, ink);
        };
        match mode {
            View::Table => [-5., -1., 3.]
                .into_iter()
                .for_each(|y| bar(-7., y, 14., 2.)),
            View::Grid => {
                for (x, y) in [(-6., -6.), (1., -6.), (-6., 1.), (1., 1.)] {
                    bar(x, y, 5., 5.);
                }
            }
            View::List => {
                for y in [-6., 1.] {
                    bar(-7., y, 5., 5.);
                    bar(0., y + 1.5, 7., 2.);
                }
            }
        }
    }
    rect
}

/// The row above the collection: search and Recently played, then the
/// count, Sort, Filters, the view switch and Refresh; under it, only while a filter
/// is on, the chips that remove them. Returns their height.
#[allow(clippy::too_many_lines)] // One row, left to right, and its chips.
fn filter_rows(painter: &Painter, area: Rect, view: View, filter: Filter) -> f32 {
    let row = Rect::from_min_size(area.min, vec2(area.width(), size::CONTROL));
    // Right end first: Refresh, which left the main toolbar (owner,
    // 2026-12-11), then the view switch, Filters, Sort.
    let words = painter.layout_no_wrap("Refresh".to_owned(), text::semibold(text::SM), DARK.text);
    let refresh = Rect::from_min_max(
        pos2(
            row.right() - words.size().x - 2. * space::LG,
            row.center().y - 14.,
        ),
        pos2(row.right(), row.center().y + 14.),
    );
    painter.rect(
        refresh,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    painter.galley(refresh.center() - words.size() / 2., words, DARK.text);
    let switch = view_switch(
        painter,
        pos2(refresh.left() - space::LG, row.center().y),
        view,
    );
    let mut right = switch.left() - space::LG;
    for (name, accent) in [
        (
            if filter.playable {
                "Filters · 1"
            } else {
                "Filters"
            },
            filter.playable,
        ),
        ("Sort: Title ↑", false),
    ] {
        let galley = painter.layout_no_wrap(
            name.to_owned(),
            text::semibold(text::SM),
            if accent { DARK.accent_text } else { DARK.text },
        );
        let button = Rect::from_min_max(
            pos2(
                right - galley.size().x - 2. * space::LG,
                row.center().y - 14.,
            ),
            pos2(right, row.center().y + 14.),
        );
        painter.rect(
            button,
            radius::MD,
            DARK.raised,
            Stroke::new(
                1.,
                if accent {
                    DARK.accent_text
                } else {
                    DARK.border
                },
            ),
            StrokeKind::Inside,
        );
        painter.galley(button.center() - galley.size() / 2., galley, DARK.text);
        right = button.left() - space::MD;
    }
    // Recently played: a toggle that narrows whichever system is shown.
    let recent = painter.layout_no_wrap(
        "Recently played".to_owned(),
        text::regular(text::BASE),
        DARK.text,
    );
    let toggle_width = recent.size().x + 2. * space::LG;
    // The count goes first when the row runs out of room.
    let shown = GAMES.iter().filter(|game| filter.admits(game)).count();
    let count = if filter == EVERYTHING {
        format!("{shown} games")
    } else {
        format!("{shown} of {} games", GAMES.len())
    };
    let count = painter.layout_no_wrap(count, text::regular(text::SM), DARK.muted);
    if right - row.left() > 200. + toggle_width + count.size().x + 3. * space::LG {
        right -= space::MD + count.size().x;
        painter.galley(
            pos2(right, row.center().y - count.size().y / 2.),
            count,
            DARK.muted,
        );
        right -= space::LG;
    }
    // Search takes what is left, up to 260 points.
    let width = (right - row.left() - toggle_width - space::LG).min(260.);
    let field = Rect::from_min_size(row.min, vec2(width, size::CONTROL));
    painter.rect(
        field,
        radius::MD,
        DARK.sunken,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    wrapped(
        painter,
        field.left_center() + vec2(space::LG, -8.),
        width - 2. * space::LG,
        1,
        "Search title, system or region",
        text::regular(text::BASE),
        DARK.muted,
    );
    let toggle = Rect::from_min_size(
        pos2(field.right() + space::LG, row.top()),
        vec2(toggle_width, size::CONTROL),
    );
    painter.rect(
        toggle,
        radius::FULL,
        DARK.panel,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    painter.galley(toggle.center() - recent.size() / 2., recent, DARK.text);
    if !filter.playable {
        return size::CONTROL + space::LG;
    }
    let chips = row.bottom() + space::MD + 13.;
    Chip::new("Playable or better  ×", Tone::Accent).paint(painter, pos2(area.left(), chips));
    size::CONTROL + space::MD + 26. + space::LG
}

fn shown(filter: Filter) -> Vec<(usize, &'static Game)> {
    GAMES
        .iter()
        .enumerate()
        .filter(|(_, game)| filter.admits(game))
        .collect()
}

/// A system's label in one line: the vendor muted, the console in `ink`,
/// cut with an ellipsis where the row ends. The full label is the row's
/// tooltip and accessible name.
fn system_label(
    painter: &Painter,
    words: &str,
    width: f32,
    ink: Color32,
) -> std::sync::Arc<egui::Galley> {
    let font = text::regular(text::BASE);
    let mut job = LayoutJob::default();
    let (vendor, console) = words.split_once(" - ").unwrap_or(("", words));
    if !vendor.is_empty() {
        job.append(
            &format!("{vendor} - "),
            0.,
            TextFormat::simple(font.clone(), DARK.muted),
        );
    }
    job.append(console, 0., TextFormat::simple(font, ink));
    job.wrap = TextWrapping::truncate_at_width(width);
    painter.layout_job(job)
}

/// All Games' mark: four tiles.
fn all_mark(painter: &Painter, center: Pos2, ink: Color32) {
    for (x, y) in [(-5., -5.), (1., -5.), (-5., 1.), (1., 1.)] {
        painter.rect_filled(
            Rect::from_min_size(center + vec2(x, y), vec2(4., 4.)),
            1,
            ink,
        );
    }
}

/// The systems sidebar, open: All Games, then one row per system with its
/// count. With `focus` the keyboard or the pad is in it, on the shown row.
#[allow(clippy::cast_precision_loss)]
fn systems(ui: &egui::Ui, rect: Rect, filter: Filter, focus: bool) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0, DARK.surface);
    painter.vline(
        rect.right(),
        rect.y_range(),
        Stroke::new(1., DARK.border_subtle),
    );
    let head = rect.top() + space::LG + 15.;
    label(
        &painter,
        pos2(rect.left() + space::XL, head),
        Align2::LEFT_CENTER,
        "Systems",
        text::semibold(text::SM),
        DARK.muted,
    );
    // Fold to the rail.
    let fold = Rect::from_center_size(pos2(rect.right() - space::LG - 15., head), vec2(30., 30.));
    painter.rect(
        fold,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    chevrons(&painter, fold.center(), false, DARK.text);
    let mut y = fold.bottom() + space::LG;
    for (index, (system, words, count)) in system_rows(filter).into_iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left() + space::SM, y),
            vec2(rect.width() - 2. * space::SM - 1., 32.),
        );
        let on = filter.system == system;
        if on {
            painter.rect_filled(row, radius::MD, DARK.accent_subtle);
            if focus {
                design::focus_ring_at(ui, row, radius::MD);
            }
        }
        let ink = match (on, count) {
            (true, _) => DARK.accent_text,
            (false, 0) => DARK.muted,
            (false, _) => DARK.text,
        };
        let mark = pos2(row.left() + space::LG + 4., row.center().y);
        match system {
            None => all_mark(&painter, mark, ink),
            Some(system) => {
                painter.circle_filled(mark, 4., system_mark(system).0);
            }
        }
        let number = painter.layout_no_wrap(count.to_string(), text::regular(text::SM), DARK.muted);
        let x = mark.x + 4. + space::LG;
        let room = row.right() - space::LG - number.size().x - space::MD - x;
        let words = if system.is_none() {
            painter.layout_no_wrap(words.to_owned(), text::semibold(text::BASE), ink)
        } else {
            system_label(&painter, words, room, ink)
        };
        painter.galley(pos2(x, row.center().y - words.size().y / 2.), words, ink);
        painter.galley(
            pos2(
                row.right() - space::LG - number.size().x,
                row.center().y - number.size().y / 2.,
            ),
            number,
            DARK.muted,
        );
        y += 34.;
        if index == 0 {
            painter.hline(
                (rect.left() + space::LG)..=(rect.right() - space::LG),
                y + space::XS,
                design::hairline(),
            );
            y += space::MD + space::XS;
        }
    }
}

/// The systems sidebar folded: the control that opens it, and each row as
/// its mark, so the shown system stays visible and the rail stays a list
/// Up and Down can walk.
fn systems_rail(ui: &egui::Ui, rect: Rect, filter: Filter, focus: bool) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0, DARK.surface);
    painter.vline(
        rect.right(),
        rect.y_range(),
        Stroke::new(1., DARK.border_subtle),
    );
    let open = Rect::from_center_size(
        pos2(rect.center().x - 0.5, rect.top() + space::LG + 15.),
        vec2(30., 30.),
    );
    painter.rect(
        open,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    chevrons(&painter, open.center(), true, DARK.text);
    let mut y = open.bottom() + space::LG;
    for (index, (system, _, count)) in system_rows(filter).into_iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.center().x - 18.5, y), vec2(36., 32.));
        let on = filter.system == system;
        if on {
            painter.rect_filled(cell, radius::MD, DARK.accent_subtle);
            if focus {
                design::focus_ring_at(ui, cell, radius::MD);
            }
        }
        match system {
            None => all_mark(
                &painter,
                cell.center(),
                if on { DARK.accent_text } else { DARK.text },
            ),
            Some(system) => {
                let (color, mark) = system_mark(system);
                let badge = Rect::from_center_size(cell.center(), vec2(30., 18.));
                let fill = DARK.surface.lerp_to_gamma(color, 0.5);
                painter.rect(
                    badge,
                    radius::SM,
                    if count == 0 {
                        fill.gamma_multiply(0.5)
                    } else {
                        fill
                    },
                    Stroke::new(1., color),
                    StrokeKind::Inside,
                );
                label(
                    &painter,
                    badge.center(),
                    Align2::CENTER_CENTER,
                    mark,
                    text::semibold(text::XS),
                    DARK.strong,
                );
            }
        }
        y += 34.;
        if index == 0 {
            painter.hline(
                (rect.left() + space::MD)..=(rect.right() - space::MD),
                y + space::XS,
                design::hairline(),
            );
            y += space::MD + space::XS;
        }
    }
}

/// Box art on a shelf.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn grid(ui: &egui::Ui, area: Rect, filter: Filter, focus: bool) {
    let painter = ui.painter().with_clip_rect(area);
    let (tile, gap) = (TILE, space::LG);
    let columns = ((area.width() + gap) / (tile.x + gap)).floor().max(1.) as usize;
    for (slot, (index, game)) in shown(filter).into_iter().enumerate() {
        let origin = area.min
            + vec2(
                (slot % columns) as f32 * (tile.x + gap),
                (slot / columns) as f32 * (tile.y + gap),
            );
        let rect = Rect::from_min_size(origin, tile);
        if index == SELECTED {
            painter.rect_filled(rect, radius::LG, DARK.accent_subtle);
            if focus {
                design::focus_ring_at(ui, rect, radius::LG);
            }
        }
        let art = Rect::from_min_size(rect.min + vec2(8., 8.), vec2(tile.x - 16., 186.));
        cover(&painter, art, game);
        let caption = pos2(rect.left() + 8., art.bottom() + space::MD);
        wrapped(
            &painter,
            caption,
            tile.x - 16.,
            2,
            game.title,
            text::semibold(text::BASE),
            if index == SELECTED {
                DARK.strong
            } else {
                DARK.text
            },
        );
        let line = rect.bottom() - 8. - size::CHIP_SM / 2.;
        Chip::new(game.system, Tone::Neutral)
            .small()
            .paint(&painter, pos2(rect.left() + 8., line));
        // Most of a library is untested: a hollow meter on every tile
        // would say nothing, so the grid leaves it out.
        if game.compat != Compat::Untested {
            game.compat.paint(
                &painter,
                pos2(rect.right() - 8. - Meter::SIZE[0], line),
                false,
            );
        }
    }
}

const COLUMNS: [(&str, f32); 7] = [
    ("System", 122.),
    ("Title", 260.),
    ("Publisher", 130.),
    ("Year", 60.),
    ("Region", 76.),
    ("Compatibility", 130.),
    ("Last played", 100.),
];

/// Today's table, with the badge in its Compatibility column.
#[allow(clippy::cast_precision_loss)]
fn table(ui: &egui::Ui, area: Rect, filter: Filter, focus: bool) {
    let painter = ui.painter().with_clip_rect(area);
    let mut x = area.left();
    for (name, width) in COLUMNS {
        label(
            &painter,
            pos2(x + space::SM, area.top() + size::ROW / 2.),
            Align2::LEFT_CENTER,
            &if name == "Title" {
                format!("{name} ↑")
            } else {
                name.to_owned()
            },
            text::semibold(text::SM),
            if name == "Title" {
                DARK.text
            } else {
                DARK.muted
            },
        );
        x += width;
        painter.vline(
            x,
            (area.top() + 6.)..=(area.top() + size::ROW - 6.),
            design::hairline(),
        );
    }
    let top = area.top() + size::ROW + space::XS;
    painter.hline(area.x_range(), top - space::XXS, design::hairline());
    for (row, (index, game)) in shown(filter).into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(area.left(), top + row as f32 * size::ROW),
            vec2(area.width(), size::ROW),
        );
        let selected = index == SELECTED;
        if selected {
            painter.rect_filled(rect, radius::MD, DARK.accent_subtle);
            if focus {
                design::focus_ring_at(ui, rect, radius::MD);
            }
        } else if row % 2 == 0 {
            painter.rect_filled(rect, radius::MD, DARK.stripe);
        }
        let (title, meta) = if selected {
            (DARK.strong, DARK.text)
        } else {
            (DARK.text, DARK.muted)
        };
        let mid = rect.center().y;
        let mut x = rect.left();
        for (name, width) in COLUMNS {
            let at = pos2(x + space::SM, mid);
            let words = |value: &str, font: FontId, color| {
                label(&painter, at, Align2::LEFT_CENTER, value, font, color);
            };
            match name {
                "System" => Chip::new(game.system, Tone::Neutral)
                    .small()
                    .paint(&painter, at),
                "Region" => Chip::new(game.region, Tone::Neutral)
                    .small()
                    .paint(&painter, at),
                "Title" => words(game.title, text::regular(text::MD), title),
                "Publisher" => words(game.publisher, text::regular(text::BASE), meta),
                "Year" => words(&game.year.to_string(), text::regular(text::BASE), meta),
                "Compatibility" => {
                    game.compat.paint(&painter, at, true);
                }
                _ => words(game.played.unwrap_or("—"), text::regular(text::BASE), meta),
            }
            x += width;
        }
    }
}

/// One row per game, with a small cover: the couch and narrow-window view.
#[allow(clippy::cast_precision_loss)]
fn list(ui: &egui::Ui, area: Rect, filter: Filter, focus: bool) {
    let painter = ui.painter().with_clip_rect(area);
    let height = 52.;
    for (row, (index, game)) in shown(filter).into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(area.left(), area.top() + row as f32 * height),
            vec2(area.width(), height - 4.),
        );
        let selected = index == SELECTED;
        if selected {
            painter.rect_filled(rect, radius::LG, DARK.accent_subtle);
            if focus {
                design::focus_ring_at(ui, rect, radius::LG);
            }
        }
        let art = Rect::from_min_size(
            rect.min + vec2(space::MD, 4.),
            vec2(40., rect.height() - 8.),
        );
        cover(&painter, art, game);
        let x = art.right() + space::LG;
        label(
            &painter,
            pos2(x, rect.center().y - 9.),
            Align2::LEFT_CENTER,
            game.title,
            text::semibold(text::MD),
            if selected { DARK.strong } else { DARK.text },
        );
        label(
            &painter,
            pos2(x, rect.center().y + 9.),
            Align2::LEFT_CENTER,
            &format!("{} · {} · {}", game.system, game.year, game.publisher),
            text::regular(text::SM),
            DARK.muted,
        );
        let mid = rect.center().y;
        label(
            &painter,
            pos2(rect.right() - space::LG, mid),
            Align2::RIGHT_CENTER,
            game.played.unwrap_or(""),
            text::regular(text::SM),
            DARK.muted,
        );
        game.compat
            .paint(&painter, pos2(rect.right() - 190., mid), true);
        Chip::new(game.region, Tone::Neutral)
            .small()
            .paint(&painter, pos2(rect.right() - 250., mid));
    }
}

/// What the pad's buttons do here, while the pad is what is being used:
/// Q97's keys (the shoulders are Shift+Tab and Tab everywhere) and X, which
/// types Ctrl+I. The hints while the collection, the systems sidebar or the
/// game sidebar has the pad.
const IN_COLLECTION: &[(&str, &str)] = &[("LB RB", "Areas"), ("X", "Details"), ("A", "Play")];
const IN_SYSTEMS: &[(&str, &str)] = &[
    ("Up Down", "System"),
    ("LB RB", "Areas"),
    ("A", "To the games"),
];
const IN_SIDEBAR: &[(&str, &str)] = &[
    ("LB RB", "Areas"),
    ("X", "Collapse"),
    ("B", "Back to the games"),
    ("A", "Play"),
];

fn pad_hints(painter: &Painter, area: Rect, hints: &[(&str, &str)]) {
    let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - 32.), area.max);
    painter.rect_filled(bar, 0, DARK.panel);
    painter.hline(bar.x_range(), bar.top(), design::hairline());
    let mut x = bar.right() - space::LG;
    for &(button, action) in hints {
        let words = painter.layout_no_wrap(action.to_owned(), text::regular(text::SM), DARK.text);
        x -= words.size().x;
        painter.galley(
            pos2(x, bar.center().y - words.size().y / 2.),
            words,
            DARK.text,
        );
        let key = painter.layout_no_wrap(button.to_owned(), text::semibold(text::XS), DARK.strong);
        let width = (key.size().x + 10.).max(20.);
        x -= width + space::SM;
        let cap = Rect::from_min_size(pos2(x, bar.center().y - 10.), vec2(width, 20.));
        painter.rect(
            cap,
            radius::FULL,
            DARK.raised,
            Stroke::new(1., DARK.border_strong),
            StrokeKind::Inside,
        );
        painter.galley(cap.center() - key.size() / 2., key, DARK.strong);
        x -= space::XL;
    }
}

fn button(painter: &Painter, rect: Rect, name: &str, primary: bool) {
    let (fill, ink, outline) = if primary {
        (DARK.accent, DARK.on_accent, Stroke::NONE)
    } else {
        (DARK.raised, DARK.text, Stroke::new(1., DARK.border))
    };
    painter.rect(rect, radius::MD, fill, outline, StrokeKind::Inside);
    label(
        painter,
        rect.center(),
        Align2::CENTER_CENTER,
        name,
        text::semibold(if rect.height() < 28. {
            text::SM
        } else {
            text::BASE
        }),
        ink,
    );
}

/// Two chevrons: collapse the sidebar to its rail (`right`), or open it.
fn chevrons(painter: &Painter, center: Pos2, right: bool, color: Color32) {
    let way = if right { 1. } else { -1. };
    for x in [-3.5, 2.5] {
        let tip = center + vec2((x + 2.5) * way, 0.);
        for y in [-4.5, 4.5] {
            painter.line_segment([tip - vec2(4. * way, y), tip], Stroke::new(1.5, color));
        }
    }
}

/// The sidebar collapsed: the control that opens it, and enough of the
/// selected game to see that the selection moved.
fn rail(painter: &Painter, rect: Rect) {
    let game = &GAMES[SELECTED];
    painter.rect_filled(rect, 0, DARK.surface);
    painter.vline(
        rect.left(),
        rect.y_range(),
        Stroke::new(1., DARK.border_subtle),
    );
    let open = Rect::from_center_size(pos2(rect.center().x, rect.top() + 24.), vec2(30., 30.));
    painter.rect(
        open,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    chevrons(painter, open.center(), false, DARK.text);
    let art = Rect::from_center_size(pos2(rect.center().x, open.bottom() + 44.), vec2(34., 48.));
    cover(painter, art, game);
    game.compat.paint(
        painter,
        pos2(rect.center().x - Meter::SIZE[0] / 2., art.bottom() + 16.),
        false,
    );
}

/// The selected game, beside the collection or as a sheet over it. With
/// `focus` the keyboard or the pad is inside it.
#[allow(clippy::too_many_lines, clippy::cast_precision_loss)] // One panel, top to bottom.
fn sidebar(ui: &egui::Ui, rect: Rect, tab: Tab, sheet: bool, focus: bool) {
    let game = &GAMES[SELECTED];
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0, DARK.surface);
    painter.vline(
        rect.left(),
        rect.y_range(),
        Stroke::new(1., DARK.border_subtle),
    );
    let (color, _) = system_mark(game.system);
    // The cover on a band of the system's colour.
    let band = Rect::from_min_size(rect.min, vec2(rect.width(), 168.));
    gradient(
        &painter,
        band,
        DARK.surface.lerp_to_gamma(color, 0.34),
        DARK.surface.lerp_to_gamma(color, 0.06),
    );
    cover(
        &painter,
        Rect::from_center_size(band.center() + vec2(0., 4.), vec2(130., 140.)),
        game,
    );
    label(
        &painter,
        band.left_top() + vec2(space::XL, space::XL),
        Align2::LEFT_CENTER,
        if sheet { "‹  Library" } else { "" },
        text::semibold(text::BASE),
        DARK.strong,
    );
    if !sheet {
        // Collapse to the rail. The sheet has its Back instead.
        let collapse = Rect::from_center_size(
            band.right_top() + vec2(-space::XL - 7., space::XL + 6.),
            vec2(30., 30.),
        );
        painter.rect_filled(collapse, radius::MD, DARK.surface.gamma_multiply(0.6));
        chevrons(&painter, collapse.center(), true, DARK.text);
    }
    let inner = rect.shrink2(vec2(space::XL, 0.));
    let mut y = band.bottom() + space::LG;
    label(
        &painter,
        pos2(inner.left(), y),
        Align2::LEFT_TOP,
        game.title,
        text::semibold(text::XL),
        DARK.strong,
    );
    y += 30.;
    let system = Chip::new(game.system, Tone::Neutral)
        .small()
        .layout(&painter);
    let mut x = system.paint(&painter, pos2(inner.left(), y + 9.)).right() + space::XS;
    let region = Chip::new(game.region, Tone::Neutral)
        .small()
        .layout(&painter);
    x = region.paint(&painter, pos2(x, y + 9.)).right() + space::MD;
    label(
        &painter,
        pos2(x, y + 9.),
        Align2::LEFT_CENTER,
        &format!("{} · {}", game.year, game.publisher),
        text::regular(text::SM),
        DARK.muted,
    );
    y += 18. + space::LG;
    // Play leads.
    let play = Rect::from_min_size(
        pos2(inner.left(), y),
        vec2(inner.width() - 38., size::CONTROL),
    );
    button(&painter, play, "Play", true);
    if focus {
        // The keyboard or the pad is in the sidebar: Play is where it lands.
        design::focus_ring_at(ui, play, radius::MD);
        painter.rect_stroke(
            play.shrink(2.),
            radius::MD - 2,
            Stroke::new(1., DARK.panel),
            StrokeKind::Inside,
        );
    }
    // More: game settings, find hacks, show in folder, copy hashes.
    let more = Rect::from_min_size(play.right_top() + vec2(8., 0.), vec2(30., size::CONTROL));
    button(&painter, more, "", false);
    for dot in [-5., 0., 5.] {
        painter.circle_filled(more.center() + vec2(dot, 0.), 1.5, DARK.text);
    }
    y += size::CONTROL + space::LG;
    // Compatibility.
    let card = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 184.));
    painter.rect(
        card,
        radius::LG,
        DARK.panel,
        Stroke::new(1., DARK.border_subtle),
        StrokeKind::Inside,
    );
    let pad = card.min + vec2(space::LG, space::LG);
    let meter = game.compat.meter().paint(&painter, pad + vec2(0., 8.));
    label(
        &painter,
        meter.right_center() + vec2(space::MD, 0.),
        Align2::LEFT_CENTER,
        game.compat.label(),
        text::semibold(text::MD),
        game.compat.color(),
    );
    label(
        &painter,
        pos2(card.right() - space::LG, pad.y + 8.),
        Align2::RIGHT_CENTER,
        "Compatibility",
        text::regular(text::SM),
        DARK.muted,
    );
    let mut line = pad.y + 24.;
    line += wrapped(
        &painter,
        pos2(pad.x, line),
        card.width() - 2. * space::LG,
        2,
        game.compat.says(),
        text::regular(text::BASE),
        DARK.text,
    );
    line += 2.;
    // The tester's note, once the snapshot carries one.
    line += wrapped(
        &painter,
        pos2(pad.x, line),
        card.width() - 2. * space::LG,
        2,
        "“Music drops out in the clock tower. The timer runs fast on a 50 Hz console.”",
        text::regular(text::SM),
        DARK.text,
    );
    line += 4.;
    line += wrapped(
        &painter,
        pos2(pad.x, line),
        card.width() - 2. * space::LG,
        2,
        if game.human {
            "Checked by a person on build 9439b16, 7 Dec 2026."
        } else {
            "Automatic check only, on build fec6b40. Nobody has played it through yet."
        },
        text::regular(text::SM),
        DARK.muted,
    );
    line += space::SM + 9.;
    let mut x = pad.x;
    for issue in ["Audio", "Timing"] {
        let chip = Chip::new(issue, Tone::Warning).small().layout(&painter);
        x = chip.paint(&painter, pos2(x, line)).right() + space::XS;
    }
    let links = card.bottom() - space::LG - 24.;
    let half = (card.width() - 2. * space::LG - space::MD) / 2.;
    button(
        &painter,
        Rect::from_min_size(pos2(pad.x, links), vec2(half, 24.)),
        "View report ↗",
        false,
    );
    button(
        &painter,
        Rect::from_min_size(pos2(pad.x + half + space::MD, links), vec2(half, 24.)),
        "Report a problem ↗",
        false,
    );
    y = card.bottom() + space::LG;
    // Pictures: the title screen, then the screenshots.
    let (count, gap) = (4., space::SM);
    let thumb = (inner.width() - (count - 1.) * gap) / count;
    for index in 0..4_u8 {
        let shot = Rect::from_min_size(
            pos2(inner.left() + f32::from(index) * (thumb + gap), y),
            vec2(thumb, thumb * 0.7),
        );
        fake_screen(&painter, shot, 3 + u32::from(index), index == 0);
        painter.rect_stroke(shot, 0, Stroke::new(1., DARK.border), StrokeKind::Inside);
    }
    y += thumb * 0.7 + space::LG;
    // Tabs.
    let mut x = inner.left();
    for (name, this) in [
        ("Details", Tab::Details),
        ("Hacks  2", Tab::Hacks),
        ("Cheats  5", Tab::Cheats),
        ("Saves", Tab::Saves),
    ] {
        let on = this == tab;
        let galley = painter.layout_no_wrap(
            name.to_owned(),
            text::semibold(text::BASE),
            if on { DARK.strong } else { DARK.muted },
        );
        let width = galley.size().x;
        painter.galley(pos2(x, y), galley, DARK.text);
        if on {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, y + 24.), vec2(width, 2.)),
                1,
                DARK.accent_text,
            );
        }
        x += width + space::XL;
    }
    painter.hline(inner.x_range(), y + 26., design::hairline());
    y += 26. + space::LG;
    let row = |y: f32, name: &str, value: &str, mono: bool| {
        label(
            &painter,
            pos2(inner.left(), y),
            Align2::LEFT_TOP,
            name,
            text::regular(text::SM),
            DARK.muted,
        );
        label(
            &painter,
            pos2(inner.left() + 96., y),
            Align2::LEFT_TOP,
            value,
            if mono {
                FontId::monospace(text::SM)
            } else {
                text::regular(text::SM)
            },
            DARK.text,
        );
    };
    match tab {
        Tab::Details => {
            for (index, (name, value, mono)) in [
                ("Code", "GM T-48036 -00", true),
                ("Size", "1.00 MiB", false),
                ("Header name", "CASTLE OF CLOCKS", false),
                ("Board", "SRAM, 8 KiB, from the header", false),
                ("Last played", "Yesterday, 21:14", false),
                ("CRC32", "0c3c9f37", true),
                ("SHA-1", "819877a03ffa75aa…94aa1d   Copy", true),
                ("File", "…/Mega Drive/Castle of Clocks (Japan).md", false),
            ]
            .into_iter()
            .enumerate()
            {
                row(y + index as f32 * 21., name, value, mono);
            }
        }
        Tab::Hacks => {
            for (index, (name, by, fits)) in [
                ("Castle of Clocks: Remastered", "by Pendulum · v1.2", true),
                ("English translation", "by Second Hand · v0.9", false),
            ]
            .into_iter()
            .enumerate()
            {
                let top = y + index as f32 * 50.;
                label(
                    &painter,
                    pos2(inner.left(), top),
                    Align2::LEFT_TOP,
                    name,
                    text::semibold(text::BASE),
                    DARK.text,
                );
                label(
                    &painter,
                    pos2(inner.left(), top + 19.),
                    Align2::LEFT_TOP,
                    by,
                    text::regular(text::SM),
                    DARK.muted,
                );
                let (words, tone) = if fits {
                    ("Made for your ROM", Tone::Success)
                } else {
                    ("Needs the USA dump", Tone::Danger)
                };
                let chip = Chip::new(words, tone).small().layout(&painter);
                chip.paint(&painter, pos2(inner.right() - chip.size().x, top + 10.));
                painter.hline(inner.x_range(), top + 42., design::hairline());
            }
            button(
                &painter,
                Rect::from_min_size(pos2(inner.left(), y + 108.), vec2(150., 24.)),
                "Open hack browser",
                false,
            );
        }
        Tab::Cheats => {
            for (index, (name, kind)) in [
                ("Infinite lives", "Game Genie"),
                ("Start with every key", "Game Genie"),
                ("Stop the clock", "RAM"),
                ("Walk through gates", "Action Replay"),
                ("Level select", "Game Genie"),
            ]
            .into_iter()
            .enumerate()
            {
                let top = y + index as f32 * 28.;
                label(
                    &painter,
                    pos2(inner.left(), top + 9.),
                    Align2::LEFT_CENTER,
                    name,
                    text::regular(text::BASE),
                    DARK.text,
                );
                let chip = Chip::new(kind, Tone::Neutral).small().layout(&painter);
                chip.paint(&painter, pos2(inner.right() - chip.size().x, top + 9.));
            }
            wrapped(
                &painter,
                pos2(inner.left(), y + 148.),
                inner.width(),
                2,
                "TopEmu cannot apply cheats yet. They are listed so you know they exist.",
                text::regular(text::SM),
                DARK.muted,
            );
        }
        Tab::Saves => {
            row(y, "Save RAM", "8 KiB · saved yesterday, 21:14", false);
            row(y + 21., "Slots", "3 of 10 used", false);
            let slot = (inner.width() - 4. * gap) / 5.;
            for index in 0..10_u8 {
                let cell = Rect::from_min_size(
                    pos2(
                        inner.left() + f32::from(index % 5) * (slot + gap),
                        y + 50. + f32::from(index / 5) * (slot * 0.7 + gap),
                    ),
                    vec2(slot, slot * 0.7),
                );
                if matches!(index, 0 | 1 | 4) {
                    fake_screen(&painter, cell, 9 + u32::from(index), false);
                } else {
                    painter.rect_filled(cell, 0, DARK.sunken);
                }
                painter.rect_stroke(cell, 0, Stroke::new(1., DARK.border), StrokeKind::Inside);
                label(
                    &painter,
                    cell.left_top() + vec2(4., 3.),
                    Align2::LEFT_TOP,
                    &(index + 1).to_string(),
                    text::semibold(text::XS),
                    DARK.strong,
                );
            }
        }
    }
}

#[derive(Default)]
struct Stage {
    bridge: UiBridge,
    painter: UiPainter,
    backend: Reference,
    tick: u32,
}

impl Stage {
    fn pass(&mut self, size: [u32; 2], draw: impl FnMut(&mut egui::Ui)) -> (Vec<Rect>, Vec<u8>) {
        self.tick += 1;
        let frame = self.bridge.run(
            UiInput {
                size,
                scale: SCALE,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            [],
            draw,
        );
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .unwrap();
        }
        let mut target = self.backend.begin_frame().unwrap();
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                frame.pixels_per_point,
                frame.textures,
                &frame.meshes,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; (size[0] * size[1] * 4) as usize];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        // The toolbar's last button and the status bar's chip bound the
        // room the library has between them.
        let tree = frame.accessibility.unwrap();
        let chrome = [
            (Role::Button, "Open settings"),
            // The Player view's idle chip: an empty library (UX-A3).
            (Role::Label, "No games"),
            (Role::Button, "Open game"),
        ]
        .into_iter()
        .filter_map(|(role, name)| {
            tree.nodes.iter().find_map(|(_, node)| {
                (node.role() == role && (node.label() == Some(name) || node.value() == Some(name)))
                    .then(|| node.bounds())
                    .flatten()
            })
        })
        .map(|b| {
            #[allow(clippy::cast_possible_truncation)]
            Rect::from_min_max(
                pos2(b.x0 as f32, b.y0 as f32),
                pos2(b.x1 as f32, b.y1 as f32),
            )
        })
        .collect();
        (chrome, pixels)
    }
}

/// Draw `scene` where the library is, inside the real window chrome, and
/// write it as `library-<name>.png`.
#[allow(clippy::cast_precision_loss)]
fn shot(name: &str, size: [u32; 2], mut scene: impl FnMut(&egui::Ui, Rect)) {
    let mut stage = Stage::default();
    let (chrome, _) = stage.pass(size, |ui| {
        stage_shell(ui);
    });
    let window = vec2(size[0] as f32, size[1] as f32) / SCALE;
    let area = Rect::from_min_max(
        pos2(0., chrome[0].bottom() + 5.),
        pos2(window.x, chrome[1].top() - 5.),
    );
    let mut pixels = Vec::new();
    for _ in 0..2 {
        let mut shell = Shell::default();
        (_, pixels) = stage.pass(size, |ui| {
            shell.show(ui, ShellModel::default());
            toolbar(
                ui.ctx(),
                chrome[2].min,
                Rect::from_min_max(
                    pos2(0., chrome[2].top() - 2.),
                    pos2(window.x, chrome[0].bottom() + 2.),
                ),
            );
            egui::Area::new(egui::Id::unique("library mockup"))
                .fixed_pos(area.min)
                .fade_in(false)
                .show(ui.ctx(), |ui| {
                    ui.set_clip_rect(area);
                    ui.painter().rect_filled(area, 0, DARK.panel);
                    scene(ui, area);
                });
        });
    }
    save(name, size, &pixels);
}

/// The toolbar as the owner asked for it (2026-12-11): Refresh leaves it
/// for the library's own row, and Game Settings stands beside Settings.
/// The change is being made in `Shell` in its own pull request; until it
/// lands, this paints it over the shell's toolbar with the real
/// `ToolButton`, the same glyphs and the same groups.
fn toolbar(ctx: &egui::Context, first: Pos2, band: Rect) {
    // Title, Bootstrap Icons glyph (or a drawn rewind and fast-forward),
    // whether it can be used with no game running and one selected, and
    // whether a hairline comes before it.
    const TOOLS: [(&str, Option<char>, bool, bool); 12] = [
        ("Open game", Some('\u{f3d8}'), true, false),
        ("Resume", Some('\u{f4f5}'), false, true),
        ("Reset", Some('\u{f117}'), false, false),
        ("Stop", Some('\u{f592}'), false, false),
        ("Rewind", None, false, true),
        ("Fast-forward", None, false, false),
        ("Screenshot", Some('\u{f220}'), false, true),
        ("Load state", Some('\u{f1bc}'), false, false),
        ("Save state", Some('\u{f1c6}'), false, false),
        ("Fullscreen", Some('\u{f3df}'), true, true),
        ("Game settings", Some('\u{f2d4}'), true, true),
        ("Settings", Some('\u{f3e5}'), true, false),
    ];
    egui::Area::new(egui::Id::unique("toolbar mockup"))
        .fixed_pos(first)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.painter().rect_filled(band, 0, ui.visuals().panel_fill);
            ui.set_max_width(band.right() - space::MD - first.x);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(space::XXS, space::XXS);
                for (title, glyph, enabled, gap) in TOOLS {
                    if gap {
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(2. * space::XS + 1., size::TOOL[1]),
                            egui::Sense::hover(),
                        );
                        ui.painter().vline(
                            rect.center().x,
                            rect.shrink2(vec2(0., space::LG)).y_range(),
                            design::hairline(),
                        );
                    }
                    ui.add_enabled(enabled, |ui: &mut egui::Ui| {
                        design::ToolButton::new(title).show(ui, |ui, center, color| {
                            tool_icon(ui.painter(), center, glyph, title == "Rewind", color);
                        })
                    });
                }
            });
        });
}

/// A toolbar glyph centred on its painted bounds, or the drawn pair of
/// triangles rewind and fast-forward use.
fn tool_icon(painter: &Painter, center: Pos2, glyph: Option<char>, back: bool, color: Color32) {
    if let Some(glyph) = glyph {
        let font = FontId::new(22., egui::FontFamily::Name("Bootstrap Icons".into()));
        let galley = painter.layout_no_wrap(glyph.to_string(), font, color);
        let origin = center - galley.mesh_bounds.center().to_vec2();
        painter.galley(origin, galley, color);
        return;
    }
    let way = if back { -1. } else { 1. };
    for offset in [-4.5, 4.5] {
        let at = center + vec2(offset, 0.);
        painter.add(Shape::convex_polygon(
            vec![
                at + vec2(-4.5 * way, -6.),
                at + vec2(4.5 * way, 0.),
                at + vec2(-4.5 * way, 6.),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

fn stage_shell(ui: &mut egui::Ui) {
    Shell::default().show(ui, ShellModel::default());
}

fn save(name: &str, size: [u32; 2], pixels: &[u8]) {
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[..3] != [0, 0, 0])
    );
    let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
        return;
    };
    let path = std::path::Path::new(&dir).join(format!("library-{name}.png"));
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
        size[0],
        size[1],
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(pixels)
        .unwrap();
}

/// The systems on the left, the collection under its filter row, and the
/// game sidebar on the right.
fn library(
    ui: &egui::Ui,
    area: Rect,
    view: View,
    (left, side): (Left, Side),
    filter: Filter,
    pad: bool,
) {
    let hints = if pad { 32. } else { 0. };
    let shelf = Rect::from_min_max(
        area.min,
        pos2(
            area.left() + if left == Left::Rail { RAIL } else { SYSTEMS },
            area.bottom() - hints,
        ),
    );
    match left {
        Left::Rail => systems_rail(ui, shelf, filter, false),
        Left::Open => systems(ui, shelf, filter, false),
        Left::Focused => systems(ui, shelf, filter, true),
    }
    let width = if side == Side::Rail { RAIL } else { SIDEBAR };
    let panel = Rect::from_min_max(pos2(area.right() - width, area.top()), area.max);
    match side {
        Side::Rail => rail(ui.painter(), panel),
        Side::Open(tab) => sidebar(ui, panel, tab, false, false),
        Side::Focused(tab) => sidebar(ui, panel, tab, false, true),
    }
    let mut collection = Rect::from_min_max(
        pos2(shelf.right(), area.top()),
        pos2(panel.left(), area.bottom() - hints),
    )
    .shrink2(vec2(space::XL, space::LG));
    // With the keyboard in either sidebar the game stays selected, unringed.
    let focus = left != Left::Focused && !matches!(side, Side::Focused(_));
    collection.min.y += filter_rows(ui.painter(), collection, view, filter);
    match view {
        View::Grid => grid(ui, collection, filter, focus),
        View::Table => table(ui, collection, filter, focus),
        View::List => list(ui, collection, filter, focus),
    }
    if pad {
        pad_hints(
            ui.painter(),
            Rect::from_min_max(area.min, pos2(panel.left(), area.bottom())),
            match (left, side) {
                (_, Side::Focused(_)) => IN_SIDEBAR,
                (Left::Focused, _) => IN_SYSTEMS,
                _ => IN_COLLECTION,
            },
        );
    }
}

#[test]
fn the_catalogue_is_in_label_order() {
    assert!(CATALOGUE.is_sorted_by_key(|(_, words)| words.to_lowercase()));
}

#[test]
fn grid_with_both_sidebars() {
    shot("grid-sidebar", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::Grid,
            (Left::Open, Side::Open(Tab::Details)),
            EVERYTHING,
            false,
        );
    });
}

#[test]
fn grid_with_the_pad_in_the_sidebar() {
    shot("grid-sidebar-focus", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::Grid,
            (Left::Open, Side::Focused(Tab::Details)),
            EVERYTHING,
            true,
        );
    });
}

#[test]
fn grid_with_the_pad_in_the_systems() {
    shot("systems-focus", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::Grid,
            (Left::Focused, Side::Open(Tab::Details)),
            Filter {
                system: Some("Mega Drive"),
                playable: false,
            },
            true,
        );
    });
}

#[test]
fn grid_filtered_with_both_sidebars_collapsed() {
    shot("grid-collapsed-pad", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::Grid,
            (Left::Rail, Side::Rail),
            Filter {
                system: Some("Mega Drive"),
                playable: true,
            },
            true,
        );
    });
}

#[test]
fn table_with_the_systems_rail_and_the_hacks_tab() {
    shot("table-hacks", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::Table,
            (Left::Rail, Side::Open(Tab::Hacks)),
            EVERYTHING,
            false,
        );
    });
}

#[test]
fn list_with_the_saves_tab() {
    shot("list-saves", WINDOW, |ui, area| {
        library(
            ui,
            area,
            View::List,
            (Left::Open, Side::Open(Tab::Saves)),
            EVERYTHING,
            false,
        );
    });
}

#[test]
fn a_narrow_window_keeps_both_rails() {
    shot("narrow-rails", NARROW, |ui, area| {
        library(
            ui,
            area,
            View::List,
            (Left::Rail, Side::Rail),
            EVERYTHING,
            false,
        );
    });
}

#[test]
fn a_narrow_window_opens_the_systems_over_the_collection() {
    shot("narrow-drawer", NARROW, |ui, area| {
        library(
            ui,
            area,
            View::List,
            (Left::Rail, Side::Rail),
            EVERYTHING,
            false,
        );
        // The drawer, just opened from the rail: the open sidebar over the
        // rail and the collection, the rest dimmed. A, Enter, Escape or a
        // click outside closes it.
        let painter = ui.painter();
        painter.rect_filled(
            Rect::from_min_max(pos2(area.left() + SYSTEMS, area.top()), area.max),
            0,
            DARK.backdrop,
        );
        let drawer = Rect::from_min_size(area.min, vec2(SYSTEMS, area.height()));
        painter.add(shadow::MODAL.as_shape(drawer, 0));
        systems(ui, drawer, EVERYTHING, true);
    });
}

#[test]
fn a_narrow_window_shows_the_sidebar_as_a_sheet() {
    // 600 × 940 points.
    shot("sheet-narrow", [900, 1410], |ui, area| {
        sidebar(ui, area, Tab::Cheats, true, false);
    });
}

/// The badge in each state, the system colours, and a cover in each of its
/// three conditions. No window chrome.
#[test]
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)] // One sheet, four groups.
fn tokens_sheet() {
    let size = [2160, 1020];
    let mut stage = Stage::default();
    let mut pixels = Vec::new();
    for _ in 0..2 {
        (_, pixels) = stage.pass(size, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                let painter = ui.painter().clone();
                let origin = ui.max_rect().min + vec2(space::XL, space::XL);
                let heading = |at: Pos2, words: &str| {
                    label(
                        &painter,
                        at,
                        Align2::LEFT_TOP,
                        words,
                        text::semibold(text::LG),
                        DARK.strong,
                    );
                };
                heading(origin, "Compatibility badge");
                for (row, state) in Compat::ALL.into_iter().enumerate() {
                    let y = origin.y + 44. + row as f32 * 34.;
                    state.paint(&painter, pos2(origin.x, y), true);
                    label(
                        &painter,
                        pos2(origin.x + 120., y),
                        Align2::LEFT_CENTER,
                        state.says(),
                        text::regular(text::BASE),
                        DARK.text,
                    );
                    // The meter alone, on the three fills a row can have.
                    for (index, fill) in [DARK.stripe, DARK.hover, DARK.accent_subtle]
                        .into_iter()
                        .enumerate()
                    {
                        let cell = Rect::from_min_size(
                            pos2(origin.x + 470. + index as f32 * 52., y - 13.),
                            vec2(46., 26.),
                        );
                        painter.rect_filled(cell, radius::MD, fill);
                        state.paint(&painter, cell.left_center() + vec2(11., 0.), false);
                    }
                }
                let systems = origin + vec2(0., 300.);
                heading(systems, "System colours and generated covers");
                for (index, name) in [
                    "Mega Drive",
                    "Mega-CD",
                    "32X",
                    "Master System",
                    "Game Gear",
                    "SG-1000",
                ]
                .into_iter()
                .enumerate()
                {
                    let x = systems.x + index as f32 * 132.;
                    let art = Rect::from_min_size(pos2(x, systems.y + 40.), vec2(116., 164.));
                    // A game of that system, for its title.
                    let game = GAMES.iter().rev().find(|game| game.system == name).unwrap();
                    placeholder(&painter, art, name, game.title);
                    painter.circle_filled(
                        pos2(x + 5., art.bottom() + 18.),
                        4.,
                        system_mark(name).0,
                    );
                    label(
                        &painter,
                        pos2(x + 15., art.bottom() + 18.),
                        Align2::LEFT_CENTER,
                        name,
                        text::regular(text::SM),
                        DARK.text,
                    );
                }
                let covers = origin + vec2(860., 0.);
                heading(covers, "A tile: generated, hosted art, selected");
                for (index, game) in [4_usize, 0, 1].into_iter().enumerate() {
                    let tile = Rect::from_min_size(covers + vec2(index as f32 * 172., 40.), TILE);
                    if index == 2 {
                        painter.rect_filled(tile, radius::LG, DARK.accent_subtle);
                        design::focus_ring_at(ui, tile, radius::LG);
                    }
                    let game = &GAMES[game];
                    let art = Rect::from_min_size(tile.min + vec2(8., 8.), vec2(140., 186.));
                    cover(&painter, art, game);
                    wrapped(
                        &painter,
                        pos2(tile.left() + 8., art.bottom() + space::MD),
                        140.,
                        2,
                        game.title,
                        text::semibold(text::BASE),
                        DARK.text,
                    );
                    let line = tile.bottom() - 8. - size::CHIP_SM / 2.;
                    Chip::new(game.system, Tone::Neutral)
                        .small()
                        .paint(&painter, pos2(tile.left() + 8., line));
                    if game.compat != Compat::Untested {
                        game.compat.paint(
                            &painter,
                            pos2(tile.right() - 8. - Meter::SIZE[0], line),
                            false,
                        );
                    }
                }
                let shots = covers + vec2(0., 330.);
                heading(shots, "Title screen and screenshots (native pixels)");
                for index in 0..4_u8 {
                    let rect = Rect::from_min_size(
                        shots + vec2(f32::from(index) * 132., 40.),
                        vec2(120., 84.),
                    );
                    fake_screen(&painter, rect, 3 + u32::from(index), index == 0);
                }
            });
        });
    }
    save("tokens", size, &pixels);
}
