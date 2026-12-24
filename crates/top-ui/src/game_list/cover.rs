// SPDX-License-Identifier: MPL-2.0
//! The cover a game has before its picture arrives, and for ever when it
//! has none, drawn by the painter: no file and no texture (frontend.md,
//! "Pictures without a cost per frame").
//!
//! Generated cover v2 (UX-C2 #1046, plan r3 §5.1). The look is ours and
//! nobody else's:
//!
//! 1. A deep field in the system's colour family, lighter at the top and
//!    sinking towards the foot.
//! 2. A quiet texture: a soft disc and a few hairline rings, centred on
//!    one of the two right-hand corners. The corner follows from the
//!    title, so two games side by side differ while each stays the same
//!    on every pass.
//! 3. The title, large, with balanced line breaks ([`balance_lines`]): the
//!    lines are as even as the words allow, never one long line over an
//!    orphan.
//! 4. `TopEmu`'s own system mark at the foot: a ringed dot and the system's
//!    short mark.
//!
//! No stripes, grids, spines or bands: nothing that imitates a console
//! maker's box trade dress. A cover too small for words keeps the mark
//! alone, in the middle.
//!
//! [`BoxAspect`] gives a card its system's real box shape.
use std::ops::Range;

use egui::{
    Align2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, text::LayoutJob,
    vec2,
};

use super::{System, system_color};
use crate::design::{DARK, radius, space, stroke, text};

/// The shape of a system's retail box, which a grid card's cover takes
/// (plan r3 §5.1: "a 3:4 or 2:3 ratio matching the system's real box").
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BoxAspect {
    /// 2:3, the tall plastic case or big box: Mega Drive, Master System,
    /// 32X, the CD add-ons in their tall cases and the Neo Geo AES box.
    Tall,
    /// 3:4, the shorter card box or case: Game Gear, SG-1000, SC-3000,
    /// Atari 2600 and 7800, Neo Geo Pocket, Neo Geo CD, Mega LD, and a system this
    /// build does not know.
    Standard,
}

impl BoxAspect {
    /// The box's shape for `system`.
    #[must_use]
    pub const fn of(system: System) -> Self {
        match system {
            System::MegaDrive
            | System::MasterSystem
            | System::S32x
            | System::MegaCd
            | System::X32Cd
            | System::NeoGeo => Self::Tall,
            System::All
            | System::GameGear
            | System::Sg1000
            | System::Sc3000
            | System::Atari2600
            | System::Atari7800
            | System::Atari5200
            | System::Atari8Bit
            | System::Gamecom
            | System::Odyssey
            | System::Odyssey2
            | System::Intellivision
            | System::GameBoy
            | System::GameBoyColor
            | System::GameBoyAdvance
            | System::Nes
            | System::Fds
            | System::Snes
            | System::VirtualBoy
            | System::Channelf
            | System::N64
            | System::Lynx
            | System::Coleco
            | System::PcEngine
            | System::PcEngineCd
            | System::PcEngineLd
            | System::SuperGrafx
            | System::NeoGeoPocket
            | System::NeoGeoPocketColor
            | System::Jaguar
            | System::JaguarCd
            | System::Tdo
            | System::PcFx
            | System::Psx
            | System::NeoGeoCd
            | System::MegaLd => Self::Standard,
        }
    }

    /// Width over height.
    #[must_use]
    pub const fn ratio(self) -> f32 {
        match self {
            Self::Tall => 2. / 3.,
            Self::Standard => 3. / 4.,
        }
    }
}

/// The system a library label names. A Master System cartridge listed for
/// the Power Base Converter is a Master System game. A name this build
/// does not know is `None`.
fn system_of(system: &str) -> Option<System> {
    Some(match system {
        "Mega Drive" | "Genesis" => System::MegaDrive,
        "LD-ROM²" => System::PcEngineLd,
        "Mega LD" => System::MegaLd,
        "Atari 2600" => System::Atari2600,
        "Atari 7800" | "Atari - 7800" => System::Atari7800,
        "Atari 5200" | "Atari - 5200" => System::Atari5200,
        "Atari XEGS" | "Atari 8-bit" | "Atari - 8-bit" => System::Atari8Bit,
        "Game.com" | "Tiger - Game.com" => System::Gamecom,
        "Magnavox Odyssey" | "Magnavox - Odyssey" => System::Odyssey,
        "Odyssey² / Videopac" | "Magnavox / Philips - Odyssey² / Videopac" => System::Odyssey2,
        "Intellivision" | "Mattel - Intellivision" => System::Intellivision,
        "Game Boy" | "GB" => System::GameBoy,
        "Game Boy Color" | "GBC" => System::GameBoyColor,
        "Game Boy Advance" | "GBA" => System::GameBoyAdvance,
        "NES / Famicom" | "Nintendo - NES / Famicom" | "NES" | "Famicom" => System::Nes,
        "Famicom Disk System" | "Nintendo - Famicom Disk System" | "FDS" => System::Fds,
        "Super Nintendo" | "Super Famicom" | "SNES" | "Nintendo - Super Nintendo" => System::Snes,
        "ColecoVision" | "Coleco - ColecoVision" => System::Coleco,
        "Virtual Boy" | "Nintendo - Virtual Boy" => System::VirtualBoy,
        "Channel F" | "Fairchild - Channel F" => System::Channelf,
        "Nintendo 64" | "Nintendo - Nintendo 64" | "N64" => System::N64,
        "Atari - Lynx" | "Atari Lynx" | "LYNX" => System::Lynx,
        "PC Engine" | "TurboGrafx-16" | "PCE" | "NEC - PC Engine / TurboGrafx-16" => {
            System::PcEngine
        }
        "PC Engine CD" | "TurboGrafx-CD" | "PCCD" | "NEC - PC Engine CD / TurboGrafx-CD" => {
            System::PcEngineCd
        }
        "SuperGrafx" | "SGX" | "NEC - SuperGrafx" => System::SuperGrafx,
        "Neo Geo" => System::NeoGeo,
        "3DO" => System::Tdo,
        "Jaguar" | "Atari - Jaguar" => System::Jaguar,
        "Jaguar CD" | "Atari - Jaguar CD" => System::JaguarCd,
        "PC-FX" => System::PcFx,
        "PlayStation" | "Sony - PlayStation" => System::Psx,
        "Neo Geo CD" => System::NeoGeoCd,
        "Neo Geo Pocket" | "Pocket" => System::NeoGeoPocket,
        "Neo Geo Pocket Color" | "Pocket Color" => System::NeoGeoPocketColor,
        "Mega-CD" | "Mega CD" | "Sega CD" => System::MegaCd,
        "32X CD" | "Sega - 32X CD" => System::X32Cd,
        name if name.ends_with("(Sega CD 32X)") || name.ends_with("(Mega-CD 32X)") => System::X32Cd,
        "32X" => System::S32x,
        "Master System" | PBC => System::MasterSystem,
        "Game Gear" => System::GameGear,
        "SG-1000" => System::Sg1000,
        "SC-3000" => System::Sc3000,
        name => {
            return System::ROWS.iter().copied().skip(1).find(|system| {
                let info = system.info();
                name == info.short || name == info.label
            });
        }
    })
}

/// A system's colour and its short mark, by the name the library shows.
/// A name this build does not know takes the neutral colour and a
/// question mark.
#[must_use]
pub fn system_mark(system: &str) -> (Color32, &'static str) {
    system_of(system).map_or((DARK.system[5], "?"), |system| {
        let info = system.info();
        (system_color(system), info.mark)
    })
}

/// The library's label for a Master System cartridge run through the Power
/// Base Converter (`top_content::PBC_LABEL`; `top-ui` does not depend on
/// that crate, so the test below pins the spelling).
const PBC: &str = "Mega Drive with Power Base Converter";

/// `over` drawn at `amount` on the opaque `under`.
fn mix(over: Color32, under: Color32, amount: f32) -> Color32 {
    under.lerp_to_gamma(over, amount)
}

/// A stable 32-bit FNV-1a hash of the title: the same title gives the same
/// cover on every pass, run and platform.
fn seed(title: &str) -> u32 {
    title.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

/// Everything a generated cover draws, worked out from the system's colour
/// and the title alone.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Design {
    /// The field at the top and at the foot.
    top: Color32,
    foot: Color32,
    /// The texture's disc and rings, a little lighter than the field.
    disc: Color32,
    ring: Color32,
    /// The system mark's ink.
    mark: Color32,
    /// The texture sits on the top-right corner, or else the bottom-right.
    texture_on_top: bool,
    /// How many hairline rings, three to five.
    rings: u8,
}

impl Design {
    fn new(color: Color32, title: &str) -> Self {
        let seed = seed(title);
        let rings = 3 + u8::try_from((seed >> 1) % 3).unwrap_or(0);
        Self {
            top: mix(color, DARK.sunken, 0.46),
            foot: mix(color, DARK.sunken, 0.16),
            disc: mix(color, DARK.sunken, 0.54),
            ring: mix(color, DARK.sunken, 0.62),
            mark: mix(color, DARK.strong, 0.45),
            texture_on_top: seed & 1 == 0,
            rings,
        }
    }
}

/// Splits words of the given `widths`, separated by `space`, into at most
/// `max_lines` lines of at most `room` each, as evenly as possible: the
/// fewest lines that fit, and among those the split whose longest line is
/// shortest. Ties go to the split with the earlier breaks. When no split
/// fits, the most even one in `max_lines` lines is returned and the caller
/// elides what overflows. Returns word ranges, one per line.
#[must_use]
pub(crate) fn balance_lines(
    widths: &[f32],
    space: f32,
    room: f32,
    max_lines: usize,
) -> Vec<Range<usize>> {
    let words = widths.len();
    if words == 0 || max_lines == 0 {
        return Vec::new();
    }
    let most = max_lines.min(words);
    // The width of words `start..end` on one line.
    let starts: Vec<f32> = std::iter::once(0.)
        .chain(widths.iter().scan(0., |sum, width| {
            *sum += width;
            Some(*sum)
        }))
        .collect();
    #[allow(clippy::cast_precision_loss)] // A title has few words.
    let line_width = |start: usize, end: usize| {
        starts[end] - starts[start] + (end - start).saturating_sub(1) as f32 * space
    };
    // best[lines][end]: the shortest longest line splitting words 0..end
    // into `lines` lines, and where its last line starts.
    let mut best = vec![vec![(f32::INFINITY, 0_usize); words + 1]; most + 1];
    best[0][0] = (0., 0);
    let mut chosen = None;
    for lines in 1..=most {
        for end in lines..=words {
            for start in (lines - 1)..end {
                let longest = best[lines - 1][start].0.max(line_width(start, end));
                if longest < best[lines][end].0 {
                    best[lines][end] = (longest, start);
                }
            }
        }
        if best[lines][words].0 <= room {
            chosen = Some(lines);
            break;
        }
    }
    let mut lines = chosen.unwrap_or(most);
    let mut end = words;
    let mut ranges = Vec::with_capacity(lines);
    while lines > 0 {
        let start = best[lines][end].1;
        ranges.push(start..end);
        end = start;
        lines -= 1;
    }
    ranges.reverse();
    ranges
}

/// Paints the generated cover of `title` on `system` into `rect`.
pub fn placeholder(painter: &Painter, rect: Rect, system: &str, title: &str) {
    if !rect.is_positive() {
        return;
    }
    let (color, mark) = system_mark(system);
    let design = Design::new(color, title);
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    // 1. The field, sinking from the top to the foot.
    let mut mesh = Mesh::default();
    for (corner, ink) in [
        (rect.left_top(), design.top),
        (rect.right_top(), design.top),
        (rect.right_bottom(), design.foot),
        (rect.left_bottom(), design.foot),
    ] {
        mesh.colored_vertex(corner, ink);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));

    let room = rect.width() - 2. * space::MD;
    if room < 40. {
        // A thumbnail: the mark alone, in the middle.
        paint_mark(
            &painter,
            rect.center(),
            Align2::CENTER_CENTER,
            mark,
            (rect.width() * 0.36).clamp(7., text::BASE),
            rect.width() - 2. * space::XXS,
            design.mark,
        );
    } else {
        // 2. The texture: a disc and hairline rings from a right corner.
        let anchor = if design.texture_on_top {
            rect.right_top()
        } else {
            rect.right_bottom()
        };
        let unit = rect.width();
        painter.circle_filled(anchor, unit * 0.34, design.disc);
        for ring in 0..design.rings {
            painter.circle_stroke(
                anchor,
                unit * (0.5 + 0.16 * f32::from(ring)),
                Stroke::new(stroke::HAIRLINE, design.ring),
            );
        }
        // 3. The title, large, in balanced lines.
        let tall = rect.height() > rect.width() * 1.4;
        paint_title(
            &painter,
            rect.min + vec2(space::MD, space::LG),
            title,
            room,
            (rect.width() * 0.125).clamp(text::SM, text::XXL),
            if tall { 4 } else { 3 },
        );
        // 4. The system mark at the foot.
        paint_system_mark(&painter, rect, mark, design.mark);
    }
    painter.rect_stroke(
        rect,
        radius::SM,
        Stroke::new(stroke::HAIRLINE, DARK.border_subtle),
        StrokeKind::Inside,
    );
}

/// The title in at most `max_lines` balanced lines from `at`, each line
/// elided with an ellipsis where even the best split overflows.
fn paint_title(
    painter: &Painter,
    at: Pos2,
    title: &str,
    room: f32,
    font_size: f32,
    max_lines: usize,
) {
    /// A title longer than this many words leaves the rest to the last
    /// line's ellipsis.
    const MOST_WORDS: usize = 24;
    let font = text::semibold(font_size);
    let words: Vec<&str> = title.split_whitespace().take(MOST_WORDS).collect();
    if words.is_empty() {
        return;
    }
    let measure = |word: &str| {
        painter
            .layout_no_wrap(word.to_owned(), font.clone(), DARK.strong)
            .size()
            .x
    };
    let widths: Vec<f32> = words.iter().map(|&word| measure(word)).collect();
    let gap = measure("a b") - measure("ab");
    let mut y = at.y;
    for range in balance_lines(&widths, gap.max(0.), room, max_lines) {
        let mut job = LayoutJob::simple(words[range].join(" "), font.clone(), DARK.strong, room);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = painter.layout_job(job);
        let height = galley.size().y;
        painter.galley(pos2(at.x, y), galley, DARK.strong);
        y += height;
    }
}

/// `TopEmu`'s system mark: a ringed dot, then the system's short mark,
/// at the cover's foot.
fn paint_system_mark(painter: &Painter, rect: Rect, mark: &str, ink: Color32) {
    let size = (rect.width() * 0.09).clamp(text::XS - 2., text::LG);
    let ring = size * 0.42;
    let centre = pos2(
        rect.left() + space::MD + ring,
        rect.bottom() - space::MD - size / 2.,
    );
    painter.circle_stroke(centre, ring, Stroke::new(stroke::HAIRLINE.max(1.5), ink));
    painter.circle_filled(centre, ring * 0.42, ink);
    let left = centre.x + ring + space::XS;
    paint_mark(
        painter,
        pos2(left, centre.y),
        Align2::LEFT_CENTER,
        mark,
        size,
        rect.right() - space::MD - left,
        ink,
    );
}

fn paint_mark(
    painter: &Painter,
    position: Pos2,
    anchor: Align2,
    mark: &str,
    font_size: f32,
    width: f32,
    ink: Color32,
) {
    if width <= 1. {
        return;
    }
    let mut galley = painter.layout_no_wrap(mark.into(), text::semibold(font_size), ink);
    if galley.size().x > width {
        let fit = font_size * (width - 1.) / galley.size().x;
        galley = painter.layout_no_wrap(mark.into(), text::semibold(fit), ink);
    }
    painter.galley(anchor.anchor_size(position, galley.size()).min, galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_label_has_its_own_mark() {
        let [md, mcd, s32x, sms, gg, sg] = DARK.system;
        // The spellings `Family::label()` and the PBC listing produce.
        for (name, expected) in [
            ("Mega Drive", (md, "MD")),
            ("Mega-CD", (mcd, "MCD")),
            ("32X", (s32x, "32X")),
            ("32X CD", (s32x, "32XCD")),
            ("Sega - Mega CD & Sega CD (Sega CD 32X)", (s32x, "32XCD")),
            ("Sega - Mega CD & Sega CD (Mega-CD 32X)", (s32x, "32XCD")),
            ("Master System", (sms, "SMS")),
            ("Mega Drive with Power Base Converter", (sms, "SMS")),
            ("Game Gear", (gg, "GG")),
            ("SG-1000", (sg, "SG")),
            ("SC-3000", (sg, "SC")),
            ("Game Boy", (system_color(System::GameBoy), "GB")),
            ("GB", (system_color(System::GameBoy), "GB")),
            (
                "Game Boy Color",
                (system_color(System::GameBoyColor), "GBC"),
            ),
            ("GBC", (system_color(System::GameBoyColor), "GBC")),
            (
                "Game Boy Advance",
                (system_color(System::GameBoyAdvance), "GBA"),
            ),
            ("GBA", (system_color(System::GameBoyAdvance), "GBA")),
            ("NES / Famicom", (system_color(System::Nes), "NES")),
            ("Famicom Disk System", (system_color(System::Fds), "FDS")),
            ("Super Nintendo", (system_color(System::Snes), "SNES")),
            ("PC Engine", (system_color(System::PcEngine), "PCE")),
            ("SuperGrafx", (system_color(System::SuperGrafx), "SGX")),
            ("PC Engine CD", (system_color(System::PcEngineCd), "PCCD")),
        ] {
            assert_eq!(system_mark(name), expected, "{name}");
        }
    }

    #[test]
    fn an_unknown_system_is_neutral_and_says_so() {
        assert_eq!(system_mark("Virtual Console"), (DARK.system[5], "?"));
        assert_eq!(system_mark(""), (DARK.system[5], "?"));
    }

    /// Each system takes its real box's shape: the tall cases at 2:3, the
    /// card boxes and the rest at 3:4.
    #[test]
    fn box_aspect_follows_the_real_box() {
        for system in [
            System::MegaDrive,
            System::MasterSystem,
            System::S32x,
            System::MegaCd,
            System::X32Cd,
            System::NeoGeo,
        ] {
            assert_eq!(BoxAspect::of(system), BoxAspect::Tall, "{system:?}");
        }
        for system in [
            System::GameGear,
            System::Sg1000,
            System::Sc3000,
            System::Atari2600,
            System::Atari7800,
            System::Atari5200,
            System::Odyssey,
            System::Odyssey2,
            System::GameBoy,
            System::GameBoyColor,
            System::GameBoyAdvance,
            System::Nes,
            System::Fds,
            System::Snes,
            System::VirtualBoy,
            System::Channelf,
            System::N64,
            System::Lynx,
            System::Coleco,
            System::PcEngine,
            System::PcEngineCd,
            System::SuperGrafx,
            System::NeoGeoPocket,
            System::NeoGeoPocketColor,
            System::NeoGeoCd,
            System::MegaLd,
            System::Jaguar,
            System::JaguarCd,
            System::Gamecom,
            System::Intellivision,
            System::All,
        ] {
            assert_eq!(BoxAspect::of(system), BoxAspect::Standard, "{system:?}");
        }
        assert!((BoxAspect::Tall.ratio() - 2. / 3.).abs() < 1e-6);
        assert!((BoxAspect::Standard.ratio() - 0.75).abs() < 1e-6);
        assert!(BoxAspect::Tall.ratio() < BoxAspect::Standard.ratio());
    }

    /// One unit per character, one unit per space: the widths a test can
    /// reason about.
    fn split(title: &str, room: f32, max_lines: usize) -> Vec<String> {
        let words: Vec<&str> = title.split_whitespace().collect();
        #[allow(clippy::cast_precision_loss)]
        let widths: Vec<f32> = words.iter().map(|word| word.len() as f32).collect();
        balance_lines(&widths, 1., room, max_lines)
            .into_iter()
            .map(|range| words[range].join(" "))
            .collect()
    }

    #[test]
    fn balanced_lines_use_the_fewest_lines_that_fit() {
        assert_eq!(split("Short", 20., 3), ["Short"]);
        assert_eq!(split("Alpine Rally", 20., 3), ["Alpine Rally"]);
        assert!(split("", 20., 3).is_empty());
        assert!(split("Anything", 20., 0).is_empty());
    }

    #[test]
    fn balanced_lines_are_even_not_greedy() {
        // Greedy wrapping at 21 gives "Deliveries Beyond the" / "Ring": a
        // long line over an orphan. Balanced keeps the longest line short.
        assert_eq!(
            split("Deliveries Beyond the Ring", 21., 3),
            ["Deliveries", "Beyond the Ring"]
        );
        let lines = split(
            "Comet Courier Deliveries Beyond the Ring and Through the Nebula",
            22.,
            4,
        );
        assert!(lines.len() <= 4);
        assert!(lines.iter().all(|line| line.len() <= 22), "{lines:?}");
        let longest = lines.iter().map(String::len).max().unwrap();
        let shortest = lines.iter().map(String::len).min().unwrap();
        assert!(longest - shortest <= 10, "{lines:?}");
    }

    #[test]
    fn balanced_lines_overflow_into_the_last_allowed_line() {
        // Nothing fits in two lines of 8: the most even split is kept, and
        // the painter elides what overflows.
        let lines = split("Wonderfully Extraordinary Adventures", 8., 2);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines.join(" "), "Wonderfully Extraordinary Adventures");
        // A single overlong word is one line.
        assert_eq!(split("Supercalifragilistic", 5., 3).len(), 1);
    }

    #[test]
    fn balanced_lines_are_deterministic() {
        let title = "The Quiet Lighthouse of the Northern Sea";
        let first = split(title, 16., 4);
        for _ in 0..8 {
            assert_eq!(split(title, 16., 4), first);
        }
    }

    /// Two contexts drawing the same cover produce the same shapes: no
    /// clock, randomness or per-process hashing reaches the picture.
    #[test]
    fn generated_cover_is_deterministic() {
        fn draw(title: &str, system: &str) -> String {
            let ctx = egui::Context::default();
            crate::design::install(&ctx);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = Rect::from_min_size(pos2(10., 10.), vec2(140., 210.));
                placeholder(ui.painter(), rect, system, title);
            });
            output.textures_delta.clear();
            format!("{:?}", output.shapes)
        }
        let a = draw("Comet Courier", "32X");
        assert_eq!(a, draw("Comet Courier", "32X"));
        assert_ne!(a, draw("Comet Courier", "Game Gear"));
        assert_eq!(
            Design::new(DARK.system[0], "Alpine Rally '94"),
            Design::new(DARK.system[0], "Alpine Rally '94")
        );
        assert_eq!(seed("Alpine"), seed("Alpine"));
        assert_ne!(seed("Alpine"), seed("Alpina"));
    }

    /// The cover's own type stays legible: the title's white on the top of
    /// every system's field is at least 4.5:1.
    #[test]
    fn generated_title_meets_aa_on_every_system_field() {
        for &system in System::ROWS {
            let design = Design::new(system_color(system), "Any title");
            let ratio = crate::theme::contrast(DARK.strong, design.top);
            assert!(ratio >= 4.5, "{system:?}: {ratio:.2}");
        }
    }

    #[test]
    fn long_placeholder_title_stays_inside_the_cover() {
        let ctx = egui::Context::default();
        crate::design::install(&ctx);
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(112., 168.));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            placeholder(
                ui.painter(),
                rect,
                "Mega Drive",
                "Comet Courier: Deliveries Beyond the Ring and Through the Nebula",
            );
        });
        output.textures_delta.clear();
        let lines: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.job.text != "MD" => {
                    Some((shape.clip_rect, text.clone()))
                }
                _ => None,
            })
            .collect();
        assert!(!lines.is_empty() && lines.len() <= 4, "{}", lines.len());
        for (clip, text) in lines {
            assert!(clip.contains_rect(text.visual_bounding_rect()));
            assert!(text.galley.rows.len() <= 1);
        }
    }

    #[test]
    fn lynx_cover_uses_lynx_mark_and_standard_aspect() {
        for label in ["Atari - Lynx", "Atari Lynx", "LYNX"] {
            assert_eq!(system_of(label), Some(System::Lynx), "{label}");
            let (color, mark) = system_mark(label);
            assert_eq!(color, system_color(System::Lynx));
            assert_eq!(mark, "LYNX");
        }
        assert_eq!(BoxAspect::of(System::Lynx), BoxAspect::Standard);
    }

    #[test]
    fn nes_cover_uses_nes_mark_and_standard_aspect() {
        for label in [
            "NES / Famicom",
            "Nintendo - NES / Famicom",
            "NES",
            "Famicom",
        ] {
            assert_eq!(system_of(label), Some(System::Nes), "{label}");
            let (color, mark) = system_mark(label);
            assert_eq!(color, system_color(System::Nes));
            assert_eq!(mark, "NES");
        }
        assert_eq!(BoxAspect::of(System::Nes), BoxAspect::Standard);
    }

    #[test]
    fn fds_cover_uses_fds_mark_and_standard_aspect() {
        for label in [
            "Famicom Disk System",
            "Nintendo - Famicom Disk System",
            "FDS",
        ] {
            assert_eq!(system_of(label), Some(System::Fds), "{label}");
            let (color, mark) = system_mark(label);
            assert_eq!(color, system_color(System::Fds));
            assert_eq!(mark, "FDS");
        }
        assert_eq!(BoxAspect::of(System::Fds), BoxAspect::Standard);
    }
}
