// SPDX-License-Identifier: MPL-2.0
//! Mockups of the living room (ADR-0024, interface plan r3 §6.1): Home, a
//! game page, the quick menu, settings, controllers and search, painted at
//! the 1920 × 1080 reference layout. They are pictures for a decision, not
//! the feature: the games and their art are made up, every screen is
//! painted here and nothing is wired to the shell. The helpers stay in this
//! file until cut D2 decides the real interface.
//!
//! Each frame is checked against the 10-foot tokens of ADR-0024 §4: every
//! run of text is at least 24 points, every focus target at least 64
//! points on both axes, everything readable or operable sits inside the 5 %
//! safe area, exactly one target has the focus, and the accessibility tree
//! names every target and agrees on which one is focused.
//!
//! `TOP_UI_DUMP=<dir>` writes each frame as `lr-mockup-<scene>.png`.
use egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rangef, Rect, Sense, Shape, Stroke, StrokeKind,
    WidgetInfo, pos2, text::LayoutJob, vec2,
};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{
    Painter as UiPainter, UiBridge, UiInput,
    accesskit::{Node, NodeId, Role, TreeUpdate},
    design::{DARK, shadow, text},
};

/// The reference layout: 1920 × 1080 points, drawn at one pixel per point.
const SIZE: [u32; 2] = [1920, 1080];

/// The 10-foot tokens of ADR-0024 §4, in points at the reference layout.
mod tv {
    /// The smallest text anywhere: captions, hints, values.
    pub const CAPTION: f32 = 24.;
    pub const BODY: f32 = 28.;
    pub const TITLE: f32 = 40.;
    pub const HERO: f32 = 64.;
    /// The smallest focus target, on both axes.
    pub const TARGET: f32 = 64.;
    pub const BUTTON: f32 = 72.;
    /// Of each edge, for TV overscan.
    pub const SAFE: f32 = 0.05;
    /// Between the safe area and a focusable row, so a grown, ringed
    /// target stays inside it.
    pub const GUTTER: f32 = 32.;
    pub const RING: f32 = 4.;
    /// The focused target grows by this much of its size on each side, up
    /// to [`GROW_MAX`] points.
    pub const GROW: f32 = 0.03;
    pub const GROW_MAX: f32 = 12.;
    pub const RADIUS: u8 = 16;
}

struct Game {
    title: &'static str,
    system: &'static str,
    year: u16,
    publisher: &'static str,
    hue: f32,
}

#[rustfmt::skip]
static GAMES: [Game; 8] = [
    Game { title: "Castle of Clocks", system: "Mega Drive", year: 1992, publisher: "Hoshi Soft", hue: 0.76 },
    Game { title: "Alpine Rally '94", system: "Mega Drive", year: 1994, publisher: "Northwind", hue: 0.58 },
    Game { title: "Harvest Hollow", system: "Master System", year: 1989, publisher: "Northwind", hue: 0.12 },
    Game { title: "Comet Courier: Deliveries Beyond the Ring", system: "32X", year: 1995, publisher: "Blue Lathe", hue: 0.07 },
    Game { title: "Gear Garden", system: "Game Gear", year: 1993, publisher: "Pocket Works", hue: 0.33 },
    Game { title: "Saffron Skies", system: "Mega Drive", year: 1993, publisher: "Northwind", hue: 0.10 },
    Game { title: "Lunar Postman", system: "Mega Drive", year: 1990, publisher: "Hoshi Soft", hue: 0.66 },
    Game { title: "Quartz Runner", system: "Mega Drive", year: 1994, publisher: "Blue Lathe", hue: 0.45 },
];

const BLURB: &str = "A clockmaker's apprentice climbs a tower where every floor keeps its own \
                     time. Played yesterday, 3 h 20 min in all.";

/// What a run of text came to on screen.
struct Text {
    rect: Rect,
    size: f32,
    words: String,
}

/// Something the pad can focus.
struct Target {
    label: String,
    rect: Rect,
    focused: bool,
}

/// One pass of a living-room screen: where it paints, and what it painted.
struct Tv<'u> {
    ui: &'u egui::Ui,
    painter: Painter,
    screen: Rect,
    safe: Rect,
    texts: Vec<Text>,
    targets: Vec<Target>,
}

impl<'u> Tv<'u> {
    fn new(ui: &'u egui::Ui, screen: Rect) -> Self {
        Self {
            ui,
            painter: ui.painter().clone(),
            screen,
            safe: screen.shrink2(screen.size() * tv::SAFE),
            texts: Vec::new(),
            targets: Vec::new(),
        }
    }

    fn text(
        &mut self,
        at: Pos2,
        anchor: Align2,
        words: &str,
        font: FontId,
        color: Color32,
    ) -> Rect {
        let size = font.size;
        let rect = self.painter.text(at, anchor, words, font, color);
        self.texts.push(Text {
            rect,
            size,
            words: words.to_owned(),
        });
        rect
    }

    /// Text on at most `rows` lines within `width`, from `at` down; the
    /// last line ends in an ellipsis when cut.
    fn lines(
        &mut self,
        at: Pos2,
        width: f32,
        rows: usize,
        words: &str,
        font: FontId,
        color: Color32,
    ) -> Rect {
        let size = font.size;
        let mut job = LayoutJob::simple(words.to_owned(), font, color, width);
        job.wrap.max_rows = rows;
        let galley = self.painter.layout_job(job);
        let rect = Rect::from_min_size(at, galley.size());
        self.painter.galley(at, galley, color);
        self.texts.push(Text {
            rect,
            size,
            words: words.to_owned(),
        });
        rect
    }

    /// A focus target named `label` for the accessibility tree. The focused
    /// one grows, and the rectangle it returns is the one to paint.
    fn target(&mut self, label: &str, rect: Rect, focused: bool) -> Rect {
        let rect = if focused { grown(rect) } else { rect };
        let response = self.ui.interact(
            rect,
            egui::Id::unique(("living room target", label)),
            Sense::click(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        if focused {
            response.request_focus();
        }
        self.targets.push(Target {
            label: label.to_owned(),
            rect,
            focused,
        });
        rect
    }

    /// The one focus ring: a thick ring in the focus colour over a soft
    /// glow. With reduced motion the ring and glow stay; only the growth
    /// and any animation go (ADR-0024 §4).
    fn ring(&self, rect: Rect, radius: u8) {
        for step in 1..=4_u8 {
            let spread = f32::from(step) * 3.;
            self.painter.rect_stroke(
                rect.expand(spread),
                radius.saturating_add(step * 3),
                Stroke::new(3., DARK.focus.gamma_multiply(0.3 / f32::from(step))),
                StrokeKind::Outside,
            );
        }
        self.painter.rect_stroke(
            rect,
            radius,
            Stroke::new(tv::RING, DARK.focus),
            StrokeKind::Outside,
        );
    }
}

fn grown(rect: Rect) -> Rect {
    rect.expand2((rect.size() * tv::GROW).min(vec2(tv::GROW_MAX, tv::GROW_MAX)))
}

#[allow(clippy::cast_precision_loss)] // Small counts.
fn float(count: usize) -> f32 {
    count as f32
}

fn hsv(hue: f32, saturation: f32, value: f32) -> Color32 {
    egui::epaint::Hsva::new(hue.rem_euclid(1.), saturation, value, 1.).into()
}

/// A mesh with one colour per corner: top left, top right, bottom right,
/// bottom left.
fn gradient(painter: &Painter, rect: Rect, corners: [Color32; 4]) {
    let mut mesh = Mesh::default();
    for (corner, color) in [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ]
    .into_iter()
    .zip(corners)
    {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

fn vertical(painter: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    gradient(painter, rect, [top, top, bottom, bottom]);
}

fn horizontal(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    gradient(painter, rect, [left, right, right, left]);
}

/// A stand-in for box art or a backdrop: a painted scene with no words.
fn art(painter: &Painter, rect: Rect, hue: f32) {
    let painter = painter.with_clip_rect(rect);
    let (w, h) = (rect.width(), rect.height());
    let at = |x: f32, y: f32| rect.min + vec2(w * x, h * y);
    vertical(
        &painter,
        rect,
        hsv(hue, 0.55, 0.62),
        hsv(hue + 0.08, 0.72, 0.2),
    );
    painter.circle_filled(at(0.68, 0.38), w.min(h) * 0.22, hsv(hue + 0.45, 0.3, 0.97));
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
}

/// A stand-in for a game picture or a state thumbnail, in big pixels.
fn picture(painter: &Painter, rect: Rect, hue: f32) {
    let painter = painter.with_clip_rect(rect);
    let unit = vec2(rect.width() / 80., rect.height() / 45.);
    let cell = |left: f32, top: f32, wide: f32, tall: f32| {
        Rect::from_min_size(rect.min + vec2(left, top) * unit, vec2(wide, tall) * unit)
    };
    vertical(
        &painter,
        rect,
        hsv(hue + 0.55, 0.5, 0.85),
        hsv(hue + 0.5, 0.35, 0.98),
    );
    for step in 0..20_u8 {
        let left = f32::from(step) * 4.;
        let tall = 12. + 5. * (left * 0.09 + hue * 10.).sin() + 3. * (left * 0.23).cos();
        painter.rect_filled(
            cell(left, 34. - tall, 4., tall),
            0,
            hsv(hue + 0.3, 0.45, 0.5),
        );
    }
    for tile in 0..10_u8 {
        let shade = if tile % 2 == 0 { 0.42 } else { 0.34 };
        painter.rect_filled(
            cell(f32::from(tile) * 8., 34., 8., 11.),
            0,
            hsv(hue + 0.08, 0.6, shade),
        );
    }
    painter.rect_filled(cell(22., 26., 4., 8.), 0, hsv(hue + 0.9, 0.8, 0.9));
    painter.rect_filled(cell(23., 23., 2., 3.), 0, hsv(0.08, 0.4, 1.));
    painter.rect_filled(cell(3., 3., 16., 2.), 0, Color32::WHITE);
}

/// A button glyph in the hint bar.
#[derive(Clone, Copy)]
enum Glyph {
    /// A face button, by the letter the pad's type prints on it.
    Face(&'static str),
    /// A shoulder, a trigger or a system button, by name.
    Pill(&'static str),
    Dpad,
}

/// Draws `glyph` ending at `right` and returns where it starts.
fn glyph(tv: &mut Tv, right: Pos2, glyph: Glyph) -> f32 {
    match glyph {
        Glyph::Face(letter) => {
            let center = right - vec2(22., 0.);
            tv.painter.circle_filled(center, 22., DARK.raised);
            tv.painter
                .circle_stroke(center, 22., Stroke::new(2., DARK.border_strong));
            tv.text(
                center,
                Align2::CENTER_CENTER,
                letter,
                text::semibold(tv::CAPTION),
                DARK.strong,
            );
            center.x - 22.
        }
        Glyph::Pill(name) => {
            let size = tv
                .painter
                .layout_no_wrap(name.to_owned(), text::semibold(tv::CAPTION), DARK.strong)
                .size();
            let pill = Rect::from_min_max(
                pos2(right.x - size.x - 28., right.y - 22.),
                pos2(right.x, right.y + 22.),
            );
            tv.painter.rect(
                pill,
                u8::MAX,
                DARK.raised,
                Stroke::new(2., DARK.border_strong),
                StrokeKind::Inside,
            );
            tv.text(
                pill.center(),
                Align2::CENTER_CENTER,
                name,
                text::semibold(tv::CAPTION),
                DARK.strong,
            );
            pill.left()
        }
        Glyph::Dpad => {
            let center = right - vec2(22., 0.);
            for size in [vec2(42., 14.), vec2(14., 42.)] {
                tv.painter
                    .rect_filled(Rect::from_center_size(center, size), 3, DARK.text);
            }
            center.x - 22.
        }
    }
}

/// The bar at the bottom of the safe area: the pad that owns the focus on
/// the left, what its buttons do on the right.
fn hint_bar(tv: &mut Tv, pad: &str, hints: &[(Glyph, &str)]) {
    let bar = Rect::from_min_max(
        pos2(tv.safe.left(), tv.safe.bottom() - tv::TARGET),
        tv.safe.max,
    );
    tv.painter
        .rect_filled(bar, tv::RADIUS, Color32::from_black_alpha(150));
    let y = bar.center().y;
    tv.text(
        pos2(bar.left() + 24., y),
        Align2::LEFT_CENTER,
        pad,
        text::regular(tv::CAPTION),
        DARK.muted,
    );
    let mut x = bar.right() - 24.;
    for &(cap, action) in hints.iter().rev() {
        let words = tv.text(
            pos2(x, y),
            Align2::RIGHT_CENTER,
            action,
            text::regular(tv::CAPTION),
            DARK.text,
        );
        x = glyph(tv, pos2(words.left() - 12., y), cap) - 36.;
    }
}

/// The wordmark, then an optional screen name, and a note on the right.
/// Returns where the left part ends.
fn top_bar(tv: &mut Tv, title: Option<&str>, note: &str) -> f32 {
    let y = tv.safe.top() + tv::TARGET / 2.;
    let mark = tv.text(
        pos2(tv.safe.left() + tv::GUTTER, y),
        Align2::LEFT_CENTER,
        "TopEmu",
        text::semibold(tv::BODY),
        DARK.accent_text,
    );
    let mut end = mark.right();
    if let Some(title) = title {
        tv.painter.vline(
            mark.right() + 24.,
            Rangef::new(y - 16., y + 16.),
            Stroke::new(2., DARK.border),
        );
        end = tv
            .text(
                pos2(mark.right() + 48., y),
                Align2::LEFT_CENTER,
                title,
                text::semibold(tv::BODY),
                DARK.text,
            )
            .right();
    }
    tv.text(
        pos2(tv.safe.right() - tv::GUTTER, y),
        Align2::RIGHT_CENTER,
        note,
        text::regular(tv::CAPTION),
        DARK.muted,
    );
    end
}

fn button(tv: &mut Tv, label: &str, words: &str, rect: Rect, primary: bool, focused: bool) -> Rect {
    let shown = tv.target(label, rect, focused);
    let (fill, ink) = if primary {
        (DARK.accent, DARK.on_accent)
    } else if focused {
        (DARK.hover, DARK.strong)
    } else {
        (DARK.raised, DARK.text)
    };
    tv.painter.rect(
        shown,
        12,
        fill,
        Stroke::new(2., DARK.border),
        StrokeKind::Inside,
    );
    tv.text(
        shown.center(),
        Align2::CENTER_CENTER,
        words,
        text::semibold(tv::BODY),
        ink,
    );
    if focused {
        tv.ring(shown, 12);
    }
    shown
}

/// A tab as a pill; returns where it ends.
fn tab(tv: &mut Tv, min: Pos2, name: &str, selected: bool) -> f32 {
    let width = tv
        .painter
        .layout_no_wrap(name.to_owned(), text::semibold(tv::BODY), DARK.text)
        .size()
        .x
        + 48.;
    let shown = tv.target(
        &format!("{name} tab"),
        Rect::from_min_size(min, vec2(width.max(tv::TARGET), tv::TARGET)),
        false,
    );
    if selected {
        tv.painter.rect_filled(shown, u8::MAX, DARK.raised);
    }
    tv.text(
        shown.center(),
        Align2::CENTER_CENTER,
        name,
        text::semibold(tv::BODY),
        if selected { DARK.strong } else { DARK.muted },
    );
    shown.right()
}

/// A row of a list: a name on the left and a value on the right.
fn row(
    tv: &mut Tv,
    rect: Rect,
    name: &str,
    value: &str,
    ink: Color32,
    value_size: f32,
    focused: bool,
) {
    let shown = tv.target(name, rect, focused);
    if focused {
        tv.painter.rect_filled(shown, 12, DARK.raised);
    }
    let y = shown.center().y;
    tv.text(
        pos2(shown.left() + 24., y),
        Align2::LEFT_CENTER,
        name,
        text::semibold(tv::BODY),
        ink,
    );
    if !value.is_empty() {
        let words = tv.text(
            pos2(shown.right() - 56., y),
            Align2::RIGHT_CENTER,
            value,
            text::regular(value_size),
            if focused { DARK.strong } else { DARK.muted },
        );
        if focused && value_size >= tv::BODY {
            // The value changes with left and right.
            for (tip, way) in [(words.left() - 16., -1.), (words.right() + 16., 1.)] {
                tv.painter.add(Shape::convex_polygon(
                    vec![
                        pos2(tip, y),
                        pos2(tip - 10. * way, y - 10.),
                        pos2(tip - 10. * way, y + 10.),
                    ],
                    DARK.accent_text,
                    Stroke::NONE,
                ));
            }
        }
    }
    if focused {
        tv.ring(shown, 12);
    }
}

/// A picture with a name and a caption under it, as Home's shelves and the
/// game page's states carousel show them. `thumb` is the picture at rest.
fn card(tv: &mut Tv, thumb: Rect, name: &str, caption: &str, hue: f32, focused: bool) {
    let rest = Rect::from_min_size(thumb.min, vec2(thumb.width(), thumb.height() + 96.));
    let shown = tv.target(name, rest, focused);
    if focused {
        tv.painter.rect_filled(shown, 12, DARK.raised);
    }
    let picture_rect = Rect::from_min_size(
        shown.min,
        vec2(
            shown.width(),
            shown.width() * thumb.height() / thumb.width(),
        ),
    );
    tv.painter.add(shadow::POPUP.as_shape(picture_rect, 12));
    picture(&tv.painter, picture_rect, hue);
    let words = tv.lines(
        pos2(picture_rect.left() + 12., picture_rect.bottom() + 12.),
        picture_rect.width() - 24.,
        1,
        name,
        text::semibold(tv::BODY),
        if focused { DARK.strong } else { DARK.text },
    );
    tv.text(
        pos2(words.left(), words.bottom() + 4.),
        Align2::LEFT_TOP,
        caption,
        text::regular(tv::CAPTION),
        DARK.muted,
    );
    if focused {
        tv.ring(shown, 12);
    }
}

const PAD_A: &str = "Pad A · Xbox layout";

/// Home: the focused game's hero over its backdrop, then the shelves.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn home(tv: &mut Tv) {
    let (screen, safe) = (tv.screen, tv.safe);
    let game = &GAMES[0];
    let hero = Rect::from_min_max(screen.min, pos2(screen.right(), 660.));
    let split = screen.width() * 0.4;
    tv.painter.rect_filled(screen, 0, DARK.sunken);
    art(
        &tv.painter,
        Rect::from_min_max(pos2(split, 0.), hero.max),
        game.hue,
    );
    tv.painter.rect_filled(
        Rect::from_min_max(pos2(split, 0.), hero.max),
        0,
        Color32::from_black_alpha(70),
    );
    horizontal(
        &tv.painter,
        Rect::from_min_max(pos2(split, 0.), pos2(screen.width() * 0.75, hero.bottom())),
        DARK.sunken,
        Color32::TRANSPARENT,
    );
    vertical(
        &tv.painter,
        Rect::from_min_max(pos2(split, 380.), hero.max),
        Color32::TRANSPARENT,
        DARK.sunken,
    );

    let mut x = top_bar(tv, None, "Player 1 · Pad A") + 48.;
    for (index, name) in ["Home", "Systems", "Search"].into_iter().enumerate() {
        x = tab(tv, pos2(x, safe.top()), name, index == 0) + 16.;
    }

    let left = safe.left() + tv::GUTTER;
    let title = tv.text(
        pos2(left, 170.),
        Align2::LEFT_TOP,
        game.title,
        text::semibold(tv::HERO),
        DARK.strong,
    );
    let meta = tv.text(
        pos2(left, title.bottom() + 8.),
        Align2::LEFT_TOP,
        &format!("{} · {} · {}", game.system, game.year, game.publisher),
        text::regular(tv::BODY),
        DARK.text,
    );
    let blurb = tv.lines(
        pos2(left, meta.bottom() + 16.),
        760.,
        2,
        BLURB,
        text::regular(tv::BODY),
        DARK.muted,
    );
    let y = blurb.bottom() + 28.;
    let first = button(
        tv,
        "Continue",
        "Continue",
        Rect::from_min_size(pos2(left, y), vec2(240., tv::BUTTON)),
        true,
        false,
    );
    button(
        tv,
        "Game page",
        "Game page",
        Rect::from_min_size(pos2(first.right() + 24., y), vec2(240., tv::BUTTON)),
        false,
        false,
    );

    let shelf = tv.text(
        pos2(left, first.bottom() + 32.),
        Align2::LEFT_TOP,
        "Continue playing",
        text::semibold(tv::BODY),
        DARK.strong,
    );
    let top = shelf.bottom() + 16.;
    let captions = ["Yesterday · Slot 2", "Today", "30 Nov", "28 Nov", "21 Nov"];
    for (slot, (game, caption)) in GAMES.iter().zip(captions).enumerate() {
        let thumb = Rect::from_min_size(pos2(left + float(slot) * 352., top), vec2(320., 180.));
        if thumb.right() > safe.right() {
            // The next tile peeks in at the edge: there is more to the right.
            picture(&tv.painter, thumb, game.hue);
            tv.painter
                .rect_filled(thumb, 0, Color32::from_black_alpha(140));
            continue;
        }
        card(tv, thumb, game.title, caption, game.hue, slot == 0);
    }

    // The next shelf starts under the fold.
    let next = tv.text(
        pos2(left, top + 180. + 96. + 32.),
        Align2::LEFT_TOP,
        "Mega Drive",
        text::semibold(tv::BODY),
        DARK.strong,
    );
    let fold = tv.painter.with_clip_rect(Rect::from_min_max(
        pos2(screen.left(), next.bottom() + 12.),
        pos2(screen.right(), safe.bottom() - tv::TARGET - 12.),
    ));
    for (slot, game) in GAMES
        .iter()
        .skip(1)
        .filter(|game| game.system == "Mega Drive")
        .enumerate()
    {
        picture(
            &fold,
            Rect::from_min_size(
                pos2(left + float(slot) * 352., next.bottom() + 12.),
                vec2(320., 180.),
            ),
            game.hue,
        );
    }

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Select"),
            (Glyph::Face("X"), "Details"),
            (Glyph::Face("Y"), "Search"),
            (Glyph::Pill("LB RB"), "Systems"),
            (Glyph::Pill("Start"), "Menu"),
        ],
    );
}

/// The game page: cover and facts, the actions, the sections, and the
/// states carousel.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn game_page(tv: &mut Tv) {
    let (screen, safe) = (tv.screen, tv.safe);
    let game = &GAMES[0];
    art(&tv.painter, screen, game.hue);
    tv.painter
        .rect_filled(screen, 0, Color32::from_black_alpha(205));
    vertical(
        &tv.painter,
        Rect::from_min_max(pos2(0., 540.), screen.max),
        Color32::TRANSPARENT,
        DARK.sunken,
    );
    top_bar(tv, Some("Home › Mega Drive"), "Player 1 · Pad A");

    let left = safe.left() + tv::GUTTER;
    let cover = Rect::from_min_size(pos2(left, 150.), vec2(360., 480.));
    tv.painter.add(shadow::MODAL.as_shape(cover, 12));
    art(&tv.painter, cover, game.hue);
    let players = tv.text(
        pos2(left, cover.bottom() + 20.),
        Align2::LEFT_TOP,
        "1–2 players · Europe",
        text::regular(tv::CAPTION),
        DARK.muted,
    );
    tv.text(
        pos2(left, players.bottom() + 6.),
        Align2::LEFT_TOP,
        "Playable · checked by a person",
        text::regular(tv::CAPTION),
        DARK.success_text,
    );

    let column = cover.right() + 56.;
    let width = safe.right() - tv::GUTTER - column;
    let title = tv.text(
        pos2(column, 150.),
        Align2::LEFT_TOP,
        game.title,
        text::semibold(tv::HERO),
        DARK.strong,
    );
    let meta = tv.text(
        pos2(column, title.bottom() + 8.),
        Align2::LEFT_TOP,
        &format!("{} · {} · {}", game.system, game.year, game.publisher),
        text::regular(tv::BODY),
        DARK.text,
    );
    let blurb = tv.lines(
        pos2(column, meta.bottom() + 16.),
        width,
        2,
        BLURB,
        text::regular(tv::BODY),
        DARK.muted,
    );
    let y = blurb.bottom() + 24.;
    let play = button(
        tv,
        "Play",
        "Play",
        Rect::from_min_size(pos2(column, y), vec2(220., tv::BUTTON)),
        true,
        true,
    );
    let actions = play.bottom();
    button(
        tv,
        "Continue",
        "Continue · Slot 2",
        Rect::from_min_size(pos2(play.right() + 24., y), vec2(320., tv::BUTTON)),
        false,
        false,
    );

    let mut x = column;
    let sections = [
        "States",
        "Soundtrack",
        "Pictures",
        "Cheats",
        "Controller setup",
    ];
    for (index, name) in sections.into_iter().enumerate() {
        x = tab(tv, pos2(x, actions + 32.), name, index == 0) + 16.;
    }

    let top = actions + 32. + tv::TARGET + 32.;
    let ages = ["4 min ago", "Yesterday", "2 Dec", "28 Nov"];
    for (slot, caption) in ages.into_iter().enumerate() {
        let thumb = Rect::from_min_size(pos2(column + float(slot) * 324., top), vec2(300., 169.));
        card(
            tv,
            thumb,
            &format!("Slot {}", slot + 1),
            caption,
            game.hue + 0.07 * float(slot),
            false,
        );
    }

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Play"),
            (Glyph::Face("B"), "Back"),
            (Glyph::Face("X"), "Details"),
            (Glyph::Pill("LB RB"), "Sections"),
        ],
    );
}

/// The quick menu over a paused game, on Guide or Select+Start.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn quick_menu(tv: &mut Tv) {
    const ITEMS: [(&str, &str); 9] = [
        ("Resume", ""),
        ("Save state", "Slot 3"),
        ("Load state", "Slot 2 · 4 min ago"),
        ("Rewind", "18 s"),
        ("Reset", ""),
        ("Controllers", "2 pads"),
        ("Display", "Sharp pixels"),
        ("Settings", ""),
        ("Quit game", ""),
    ];
    let (screen, safe) = (tv.screen, tv.safe);
    let game = &GAMES[0];
    picture(&tv.painter, screen, game.hue);
    tv.painter.rect_filled(screen, 0, DARK.backdrop);

    let panel = Rect::from_min_max(
        safe.min,
        pos2(safe.left() + 640., safe.bottom() - tv::TARGET - 16.),
    );
    tv.painter.add(shadow::MODAL.as_shape(panel, tv::RADIUS));
    tv.painter.rect_filled(panel, tv::RADIUS, DARK.surface);
    let head = tv.text(
        panel.left_top() + vec2(32., 28.),
        Align2::LEFT_TOP,
        game.title,
        text::semibold(tv::TITLE),
        DARK.strong,
    );
    let state = tv.text(
        pos2(head.left(), head.bottom() + 4.),
        Align2::LEFT_TOP,
        "Paused · Mega Drive",
        text::regular(tv::CAPTION),
        DARK.warning_text,
    );
    let mut y = state.bottom() + 24.;
    for (index, (name, value)) in ITEMS.into_iter().enumerate() {
        let ink = if name == "Quit game" {
            DARK.danger_text
        } else {
            DARK.text
        };
        row(
            tv,
            Rect::from_min_size(
                pos2(panel.left() + 24., y),
                vec2(panel.width() - 48., tv::BUTTON),
            ),
            name,
            value,
            ink,
            tv::CAPTION,
            index == 0,
        );
        y += tv::BUTTON + 6.;
    }

    // The session the menu paused, as the player left it.
    let session = Rect::from_min_max(
        pos2(panel.right() + 48., safe.top() + 96.),
        pos2(safe.right() - tv::GUTTER, safe.top() + 96. + 600.),
    );
    tv.painter.rect_filled(session, tv::RADIUS, DARK.surface);
    let label = tv.text(
        session.left_top() + vec2(32., 28.),
        Align2::LEFT_TOP,
        "Now playing",
        text::semibold(tv::CAPTION),
        DARK.muted,
    );
    let frame = Rect::from_min_size(pos2(label.left(), label.bottom() + 16.), vec2(640., 360.));
    picture(&tv.painter, frame, game.hue);
    let mut y = frame.bottom() + 20.;
    for line in [
        "Playing for 1 h 12 min",
        "Last state: Slot 2, 4 min ago",
        "Rewind: 18 s ready",
    ] {
        y = tv
            .text(
                pos2(label.left(), y),
                Align2::LEFT_TOP,
                line,
                text::regular(tv::BODY),
                DARK.text,
            )
            .bottom()
            + 4.;
    }

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Select"),
            (Glyph::Face("B"), "Resume"),
            (Glyph::Pill("Guide"), "Resume"),
        ],
    );
}

/// Settings for the Player audience, in the A7 structure: the app's
/// pages, then one entry per system with its four tabs.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn settings(tv: &mut Tv) {
    const PAGES: [&str; 6] = [
        "Library",
        "Folders",
        "Hotkeys",
        "Audio",
        "Video",
        "RetroAchievements",
    ];
    const SYSTEMS: [&str; 4] = ["Mega Drive", "Master System", "Game Gear", "Mega-CD"];
    const ROWS: [(&str, &str); 5] = [
        ("Shader", "Sharp pixels"),
        ("Aspect ratio", "4:3"),
        ("Integer scaling", "On"),
        ("Crop overscan", "Off"),
        ("Frame blending", "Off"),
    ];
    let (screen, safe) = (tv.screen, tv.safe);
    vertical(&tv.painter, screen, DARK.panel, DARK.sunken);
    top_bar(tv, Some("Settings"), "Audience: Player");

    let left = safe.left() + tv::GUTTER;
    let side = 432.;
    let mut y = 150.;
    for (header, entries) in [
        ("TopEmu", PAGES.as_slice()),
        ("Systems", SYSTEMS.as_slice()),
    ] {
        y = tv
            .text(
                pos2(left + 24., y),
                Align2::LEFT_TOP,
                header,
                text::semibold(tv::CAPTION),
                DARK.muted,
            )
            .bottom()
            + 8.;
        for &name in entries {
            let rect = Rect::from_min_size(pos2(left, y), vec2(side, tv::TARGET));
            if name == "Mega Drive" {
                tv.painter.rect_filled(rect, 12, DARK.accent_subtle);
                tv.painter.rect_filled(
                    Rect::from_min_size(rect.min, vec2(6., rect.height())),
                    3,
                    DARK.accent_text,
                );
            }
            row(tv, rect, name, "", DARK.text, tv::CAPTION, false);
            y += tv::TARGET + 4.;
        }
        y += 12.;
    }

    let column = left + side + 64.;
    let width = safe.right() - tv::GUTTER - column;
    let head = tv.text(
        pos2(column, 150.),
        Align2::LEFT_TOP,
        "Mega Drive",
        text::semibold(tv::TITLE),
        DARK.strong,
    );
    let mut x = column;
    for name in ["General", "Controls", "Video", "Audio"] {
        x = tab(tv, pos2(x, head.bottom() + 16.), name, name == "Video") + 16.;
    }
    let mut y = head.bottom() + 16. + tv::TARGET + 32.;
    for (index, (name, value)) in ROWS.into_iter().enumerate() {
        row(
            tv,
            Rect::from_min_size(pos2(column, y), vec2(width, 80.)),
            name,
            value,
            DARK.text,
            tv::BODY,
            index == 0,
        );
        y += 88.;
    }
    tv.lines(
        pos2(column + 24., y + 8.),
        width - 48.,
        2,
        "How the picture is scaled to your TV. Sharp pixels keeps every pixel square and crisp.",
        text::regular(tv::CAPTION),
        DARK.muted,
    );

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Change"),
            (Glyph::Face("B"), "Back"),
            (Glyph::Dpad, "Adjust"),
            (Glyph::Pill("LB RB"), "Tabs"),
        ],
    );
}

/// The printed face buttons of a pad type, from SDL's gamepad type.
#[derive(Clone, Copy)]
enum Layout {
    Xbox,
    PlayStation,
    Switch,
}

/// A generic pad, drawn from shapes, with its face buttons as its type
/// prints them: north, east, south, west.
#[allow(clippy::too_many_lines)] // One pad, part by part.
fn pad(tv: &mut Tv, area: Rect, layout: Layout) {
    let body = Rect::from_center_size(area.center(), vec2(area.width().min(420.), 170.));
    for grip in [
        body.left_bottom() + vec2(70., -10.),
        body.right_bottom() + vec2(-70., -10.),
    ] {
        tv.painter.circle_filled(grip, 56., DARK.raised);
    }
    tv.painter.rect(
        body,
        72,
        DARK.raised,
        Stroke::new(2., DARK.border),
        StrokeKind::Inside,
    );
    let dpad = body.left_center() + vec2(84., -14.);
    for size in [vec2(60., 20.), vec2(20., 60.)] {
        tv.painter
            .rect_filled(Rect::from_center_size(dpad, size), 4, DARK.border_strong);
    }
    for stick in [vec2(-60., 48.), vec2(60., 48.)] {
        tv.painter
            .circle_filled(body.center() + stick, 22., DARK.border_strong);
    }
    let face = body.right_center() + vec2(-90., -14.);
    let letters = match layout {
        Layout::Xbox => ["Y", "B", "A", "X"],
        Layout::Switch => ["X", "A", "B", "Y"],
        Layout::PlayStation => [""; 4],
    };
    let ink = Stroke::new(3., DARK.text);
    for (position, (offset, letter)) in
        [vec2(0., -40.), vec2(40., 0.), vec2(0., 40.), vec2(-40., 0.)]
            .into_iter()
            .zip(letters)
            .enumerate()
    {
        let center = face + offset;
        tv.painter.circle_filled(center, 19., DARK.panel);
        if !letter.is_empty() {
            tv.text(
                center,
                Align2::CENTER_CENTER,
                letter,
                text::semibold(tv::CAPTION),
                DARK.strong,
            );
            continue;
        }
        // Shapes, not words: a triangle, a circle, a cross and a square.
        match position {
            0 => {
                tv.painter.add(Shape::convex_polygon(
                    vec![
                        center + vec2(0., -9.),
                        center + vec2(9., 7.),
                        center + vec2(-9., 7.),
                    ],
                    Color32::TRANSPARENT,
                    ink,
                ));
            }
            1 => {
                tv.painter.circle_stroke(center, 9., ink);
            }
            2 => {
                for way in [-1., 1.] {
                    tv.painter.line_segment(
                        [center + vec2(-8., -8. * way), center + vec2(8., 8. * way)],
                        ink,
                    );
                }
            }
            _ => {
                tv.painter.rect_stroke(
                    Rect::from_center_size(center, vec2(16., 16.)),
                    1,
                    ink,
                    StrokeKind::Middle,
                );
            }
        }
    }
}

/// Which pad is which player, and the buttons that change it.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn controllers(tv: &mut Tv) {
    type MockCard<'a> = (&'a str, Option<(&'a str, &'a str, Layout)>, &'a str);
    let (screen, safe) = (tv.screen, tv.safe);
    vertical(&tv.painter, screen, DARK.panel, DARK.sunken);
    top_bar(tv, Some("Controllers"), "Quick menu › Controllers");

    let left = safe.left() + tv::GUTTER;
    let gap = 40.;
    let width = (safe.right() - tv::GUTTER - left - 2. * gap) / 3.;
    let cards: [MockCard<'_>; 3] = [
        (
            "Player 1",
            Some(("Pad A", "Xbox layout", Layout::Xbox)),
            "Swap with player 2",
        ),
        (
            "Player 2",
            Some(("Pad B", "PlayStation layout", Layout::PlayStation)),
            "Swap with player 1",
        ),
        ("Player 3", None, "Assign Pad C"),
    ];
    for (index, (seat, device, second)) in cards.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(left + float(index) * (width + gap), 150.),
            vec2(width, 720.),
        );
        tv.painter.rect(
            rect,
            tv::RADIUS,
            DARK.surface,
            Stroke::new(
                2.,
                if device.is_some() {
                    DARK.border
                } else {
                    DARK.border_subtle
                },
            ),
            StrokeKind::Inside,
        );
        let inner = rect.shrink(32.);
        let name = tv.text(
            inner.left_top(),
            Align2::LEFT_TOP,
            seat,
            text::semibold(tv::TITLE),
            DARK.strong,
        );
        let buttons = |row: usize| {
            Rect::from_min_size(
                pos2(
                    inner.left(),
                    inner.bottom() - float(2 - row) * (tv::BUTTON + 16.) + 16.,
                ),
                vec2(inner.width(), tv::BUTTON),
            )
        };
        if let Some((pad_name, layout_name, layout)) = device {
            let words = tv.text(
                pos2(inner.left(), name.bottom() + 8.),
                Align2::LEFT_TOP,
                pad_name,
                text::semibold(tv::BODY),
                DARK.text,
            );
            let kind = tv.text(
                pos2(inner.left(), words.bottom() + 2.),
                Align2::LEFT_TOP,
                layout_name,
                text::regular(tv::CAPTION),
                DARK.muted,
            );
            pad(
                tv,
                Rect::from_min_size(
                    pos2(inner.left(), kind.bottom() + 24.),
                    vec2(inner.width(), 240.),
                ),
                layout,
            );
            button(
                tv,
                &format!("{seat}: Remap buttons"),
                "Remap buttons",
                buttons(0),
                false,
                index == 0,
            );
        } else {
            // A connected pad nobody has claimed yet.
            let words = tv.lines(
                pos2(inner.left(), name.bottom() + 16.),
                inner.width(),
                2,
                "Press any button on a pad to give it to this player.",
                text::regular(tv::BODY),
                DARK.text,
            );
            let waiting = tv.text(
                pos2(inner.left(), words.bottom() + 16.),
                Align2::LEFT_TOP,
                "Pad C · Switch layout is waiting",
                text::regular(tv::CAPTION),
                DARK.muted,
            );
            pad(
                tv,
                Rect::from_min_size(
                    pos2(inner.left(), waiting.bottom() + 16.),
                    vec2(inner.width(), 240.),
                ),
                Layout::Switch,
            );
        }
        button(
            tv,
            &format!("{seat}: {second}"),
            second,
            buttons(1),
            false,
            false,
        );
    }

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Select"),
            (Glyph::Face("B"), "Back"),
            (Glyph::Face("X"), "Test buttons"),
            (Glyph::Pill("LB RB"), "Players"),
        ],
    );
}

/// Search: the on-screen keyboard, the results so far, and jump to letter
/// on the triggers.
#[allow(clippy::too_many_lines)] // One screen, top to bottom.
fn search(tv: &mut Tv) {
    const KEYS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ-'";
    const RESULTS: [(&str, &str, f32); 4] = [
        ("Castle of Clocks", "Mega Drive · 1992", 0.76),
        ("Arcade Cascade", "Master System · 1990", 0.21),
        ("Pocket Caravan", "Game Gear · 1994", 0.36),
        ("Lunar Cartographer", "Mega-CD · 1993", 0.62),
    ];
    let (screen, safe) = (tv.screen, tv.safe);
    vertical(&tv.painter, screen, DARK.panel, DARK.sunken);
    top_bar(tv, Some("Search"), "Player 1 · Pad A");

    let left = safe.left() + tv::GUTTER;
    let field = Rect::from_min_size(pos2(left, 150.), vec2(7. * 88. - 8., 80.));
    tv.painter.rect(
        field,
        12,
        DARK.sunken,
        Stroke::new(2., DARK.border_strong),
        StrokeKind::Inside,
    );
    let typed = tv.text(
        pos2(field.left() + 24., field.center().y),
        Align2::LEFT_CENTER,
        "ca",
        text::regular(tv::TITLE),
        DARK.strong,
    );
    tv.painter.rect_filled(
        Rect::from_min_size(
            pos2(typed.right() + 4., field.center().y - 22.),
            vec2(3., 44.),
        ),
        0,
        DARK.accent_text,
    );

    let board = field.bottom() + 32.;
    for (index, key) in KEYS.chars().enumerate() {
        let rect = Rect::from_min_size(
            pos2(
                left + float(index % 7) * 88.,
                board + float(index / 7) * 88.,
            ),
            vec2(80., 80.),
        );
        let name = key.to_string();
        button(tv, &name, &name, rect, false, key == 'S');
    }
    let last = board + 4. * 88.;
    let mut x = left;
    for (name, wide) in [("Space", 3.), ("Delete", 2.), ("Done", 2.)] {
        let rect = Rect::from_min_size(pos2(x, last), vec2(wide * 88. - 8., 80.));
        x = button(tv, name, name, rect, name == "Done", false).right() + 8.;
    }

    let column = field.right() + 64.;
    let width = safe.right() - tv::GUTTER - column;
    let head = tv.text(
        pos2(column, 150.),
        Align2::LEFT_TOP,
        "4 games match “ca”",
        text::semibold(tv::BODY),
        DARK.strong,
    );
    let mut y = head.bottom() + 16.;
    for (title, meta, hue) in RESULTS {
        let rect = tv.target(
            title,
            Rect::from_min_size(pos2(column, y), vec2(width, 104.)),
            false,
        );
        tv.painter.rect_filled(rect, 12, DARK.surface);
        let thumb = Rect::from_min_size(
            pos2(rect.left() + 16., rect.center().y - 36.),
            vec2(128., 72.),
        );
        picture(&tv.painter, thumb, hue);
        let words = tv.lines(
            pos2(thumb.right() + 24., rect.top() + 14.),
            rect.right() - thumb.right() - 48.,
            1,
            title,
            text::semibold(tv::BODY),
            DARK.text,
        );
        tv.text(
            pos2(words.left(), words.bottom() + 2.),
            Align2::LEFT_TOP,
            meta,
            text::regular(tv::CAPTION),
            DARK.muted,
        );
        y = rect.bottom() + 12.;
    }

    // Jump to letter: the triggers move the results to the previous or the
    // next first letter. It is not a focus target.
    let label = tv.text(
        pos2(left, last + 80. + 32.),
        Align2::LEFT_TOP,
        "Jump to letter",
        text::semibold(tv::CAPTION),
        DARK.muted,
    );
    let strip = Rect::from_min_max(
        pos2(left, label.bottom() + 12.),
        pos2(safe.right() - tv::GUTTER, label.bottom() + 12. + 64.),
    );
    tv.painter.rect_filled(strip, u8::MAX, DARK.surface);
    let y = strip.center().y;
    glyph(tv, pos2(strip.left() + 24. + 64., y), Glyph::Pill("LT"));
    let end = strip.right() - 24. - 64.;
    glyph(tv, pos2(strip.right() - 24., y), Glyph::Pill("RT"));
    let first = strip.left() + 24. + 64. + 32.;
    let step = (end - 32. - first) / 25.;
    for (index, letter) in ('A'..='Z').enumerate() {
        let center = pos2(first + float(index) * step, y);
        if letter == 'C' {
            tv.painter.circle_filled(center, 24., DARK.accent);
        }
        tv.text(
            center,
            Align2::CENTER_CENTER,
            &letter.to_string(),
            text::semibold(tv::CAPTION),
            if letter == 'C' {
                DARK.on_accent
            } else {
                DARK.muted
            },
        );
    }

    hint_bar(
        tv,
        PAD_A,
        &[
            (Glyph::Face("A"), "Type"),
            (Glyph::Face("X"), "Delete"),
            (Glyph::Face("B"), "Back"),
            (Glyph::Pill("LT RT"), "Letter"),
        ],
    );
}

#[derive(Default)]
struct Stage {
    bridge: UiBridge,
    painter: UiPainter,
    backend: Reference,
    tick: u32,
}

impl Stage {
    fn pass(
        &mut self,
        size: [u32; 2],
        scale: f32,
        draw: impl FnMut(&mut egui::Ui),
    ) -> (TreeUpdate, Vec<u8>) {
        self.tick += 1;
        let frame = self.bridge.run(
            UiInput {
                size,
                scale,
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
        (frame.accessibility.unwrap(), pixels)
    }
}

/// A rendered screen and what it painted.
struct Shot {
    texts: Vec<Text>,
    targets: Vec<Target>,
    safe: Rect,
    tree: TreeUpdate,
    pixels: Vec<u8>,
    size: [u32; 2],
}

/// Paint `scene` on a surface of `size` pixels at `scale` pixels per
/// point. The second pass is the one kept: egui settles focus and fonts on
/// the first.
fn shoot(size: [u32; 2], scale: f32, scene: fn(&mut Tv)) -> Shot {
    #[allow(clippy::cast_precision_loss)] // Surface sizes.
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32) / scale);
    let mut stage = Stage::default();
    let mut texts = Vec::new();
    let mut targets = Vec::new();
    let mut safe = screen;
    let mut kept = None;
    for _ in 0..2 {
        kept = Some(stage.pass(size, scale, |ui| {
            let mut tv = Tv::new(ui, screen);
            scene(&mut tv);
            safe = tv.safe;
            texts = tv.texts;
            targets = tv.targets;
        }));
    }
    let (tree, pixels) = kept.unwrap();
    Shot {
        texts,
        targets,
        safe,
        tree,
        pixels,
        size,
    }
}

/// The one button the tree names `label`.
fn button_node<'t>(tree: &'t TreeUpdate, label: &str) -> (NodeId, &'t Node) {
    let mut found = tree
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == Role::Button && node.label() == Some(label));
    let (id, node) = found
        .next()
        .unwrap_or_else(|| panic!("no button {label:?} in the tree"));
    assert!(found.next().is_none(), "two buttons are named {label:?}");
    (*id, node)
}

impl Shot {
    /// The 10-foot rules of ADR-0024 §4 and the focus agreement of §9.
    fn check(&self, scene: &str) {
        let safe = self.safe.expand(0.5);
        assert!(!self.texts.is_empty(), "{scene}: no text");
        for words in &self.texts {
            assert!(
                words.size >= tv::CAPTION,
                "{scene}: {:?} is {} pt",
                words.words,
                words.size
            );
            assert!(
                safe.contains_rect(words.rect),
                "{scene}: {:?} leaves the safe area at {:?}",
                words.words,
                words.rect
            );
        }
        let focused = self.targets.iter().filter(|target| target.focused).count();
        assert_eq!(focused, 1, "{scene}: one target has the focus");
        for target in &self.targets {
            let size = target.rect.size();
            assert!(
                size.x >= tv::TARGET && size.y >= tv::TARGET,
                "{scene}: {:?} is {size:?}",
                target.label
            );
            assert!(
                safe.contains_rect(target.rect),
                "{scene}: {:?} leaves the safe area at {:?}",
                target.label,
                target.rect
            );
            let (id, node) = button_node(&self.tree, &target.label);
            let bounds = node
                .bounds()
                .unwrap_or_else(|| panic!("{scene}: {:?} has no bounds", target.label));
            #[allow(clippy::cast_possible_truncation)]
            let seen = Rect::from_min_max(
                pos2(bounds.x0 as f32, bounds.y0 as f32),
                pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            assert!(
                (seen.min - target.rect.min).length() < 0.5
                    && (seen.max - target.rect.max).length() < 0.5,
                "{scene}: {:?} is at {seen:?} in the tree and {:?} on screen",
                target.label,
                target.rect
            );
            assert_eq!(
                self.tree.focus == id,
                target.focused,
                "{scene}: the tree's focus and the ring disagree on {:?}",
                target.label
            );
        }
    }

    fn save(&self, scene: &str) {
        assert!(
            self.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[..3] != [0, 0, 0]),
            "{scene} was not rasterised"
        );
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(format!("lr-mockup-{scene}.png"));
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
            self.size[0],
            self.size[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&self.pixels)
            .unwrap();
    }
}

fn frame(scene: &str, paint: fn(&mut Tv)) {
    let shot = shoot(SIZE, 1., paint);
    shot.check(scene);
    shot.save(scene);
}

#[test]
fn home_has_a_hero_and_shelves() {
    frame("home", home);
}

#[test]
fn the_game_page_leads_with_play() {
    frame("game", game_page);
}

#[test]
fn the_quick_menu_opens_on_resume() {
    frame("quick-menu", quick_menu);
}

#[test]
fn settings_are_large_lists() {
    frame("settings", settings);
}

#[test]
fn controllers_show_each_player_and_pad() {
    frame("controllers", controllers);
}

#[test]
fn search_types_with_the_pad() {
    frame("search", search);
}

/// The reference layout is the same in points at 720p and at 4K: only the
/// pixels per point change (ADR-0024 §4). Text rows and glyphs round to
/// whole pixels, so a target below several rows of text may move by a few
/// points at 720p, where a pixel is one and a half points.
#[test]
fn home_keeps_its_layout_at_720p_and_4k() {
    let reference = shoot(SIZE, 1., home);
    for (size, scale) in [([1280, 720], 2. / 3.), ([3840, 2160], 2.)] {
        let shot = shoot(size, scale, home);
        shot.check("home");
        assert_eq!(shot.targets.len(), reference.targets.len());
        for (scaled, target) in shot.targets.iter().zip(&reference.targets) {
            assert_eq!(scaled.label, target.label);
            assert!(
                (scaled.rect.min - target.rect.min).length() < 8.
                    && (scaled.rect.max - target.rect.max).length() < 8.,
                "{:?} moved from {:?} to {:?} at {size:?}",
                target.label,
                target.rect,
                scaled.rect
            );
        }
        shot.save(&format!("home-{}p", size[1]));
    }
}
