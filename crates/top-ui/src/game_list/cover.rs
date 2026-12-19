// SPDX-License-Identifier: MPL-2.0
//! The cover a game has before its picture arrives, and for ever when it
//! has none: the system's colour, its mark and the title, drawn by the
//! painter. No file and no texture (frontend.md, "Pictures without a cost
//! per frame").
use egui::{
    Align2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, text::LayoutJob, vec2,
};

use crate::design::{DARK, radius, space, stroke, text};

/// A system's colour and its short mark, by the name the library shows.
/// A Master System cartridge listed for the Power Base Converter is a
/// Master System game. A name this build does not know takes the neutral
/// colour and a question mark.
#[must_use]
pub fn system_mark(system: &str) -> (Color32, &'static str) {
    use super::System;
    let system = match system {
        "Mega Drive" | "Genesis" => System::MegaDrive,
        "Mega LD" => System::MegaLd,
        "Atari 2600" => System::Atari2600,
        "Neo Geo" => System::NeoGeo,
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
        _ => System::Unidentified,
    };
    (system.info().color, system.info().mark)
}

/// The library's label for a Master System cartridge run through the Power
/// Base Converter (`top_content::PBC_LABEL`; `top-ui` does not depend on
/// that crate, so the test below pins the spelling).
const PBC: &str = "Mega Drive with Power Base Converter";

/// `over` drawn at `amount` on the opaque `under`.
fn mix(over: Color32, under: Color32, amount: f32) -> Color32 {
    under.lerp_to_gamma(over, amount)
}

/// Paints the generated cover of `title` on `system` into `rect`.
pub fn placeholder(painter: &Painter, rect: Rect, system: &str, title: &str) {
    let (color, mark) = system_mark(system);
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    // The system's colour fading down into the surface.
    let mut mesh = Mesh::default();
    for (corner, amount) in [
        (rect.left_top(), 0.42),
        (rect.right_top(), 0.30),
        (rect.right_bottom(), 0.10),
        (rect.left_bottom(), 0.16),
    ] {
        mesh.colored_vertex(corner, mix(color, DARK.surface, amount));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
    painter.rect_filled(
        Rect::from_min_size(rect.min, vec2(rect.width(), 3.)),
        0,
        color,
    );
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
            mix(color, DARK.strong, 0.75),
        );
    } else {
        // The mark, large and quiet, in the corner a spine label would be.
        paint_mark(
            &painter,
            rect.right_bottom() - vec2(space::MD, space::SM),
            Align2::RIGHT_BOTTOM,
            mark,
            (rect.width() * 0.30).clamp(text::LG, 44.),
            room,
            mix(color, DARK.surface, 0.55),
        );
        // At most three lines, elided with an ellipsis: the full title is in the caption below.
        let galley = painter.layout_job(title_job(title, room));
        painter.galley(
            rect.min + vec2(space::MD, space::LG + 3.),
            galley,
            DARK.strong,
        );
    }
    painter.rect_stroke(
        rect,
        radius::SM,
        Stroke::new(stroke::HAIRLINE, DARK.border),
        StrokeKind::Inside,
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

fn title_job(title: &str, room: f32) -> LayoutJob {
    let mut job = LayoutJob::simple(
        title.to_owned(),
        text::semibold(if room < 100. { text::XS } else { text::BASE }),
        DARK.strong,
        room,
    );
    job.wrap.max_rows = 3;
    job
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
        ] {
            assert_eq!(system_mark(name), expected, "{name}");
        }
    }

    #[test]
    fn an_unknown_system_is_neutral_and_says_so() {
        assert_eq!(system_mark("Neo Geo"), (DARK.system[5], "?"));
        assert_eq!(system_mark(""), (DARK.system[5], "?"));
    }

    #[test]
    fn long_placeholder_title_elides_to_three_rows_with_ellipsis() {
        let ctx = egui::Context::default();
        crate::design::install(&ctx);
        let mut elided = false;
        let mut rows = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let title = "Comet Courier: Deliveries Beyond the Ring and Through the Nebula";
            let job = title_job(title, 110.);
            assert_eq!(job.wrap.max_rows, 3);
            assert_eq!(job.wrap.overflow_character, Some('…'));
            let galley = ui.painter().layout_job(job);
            elided = galley.elided;
            rows = galley.rows.len();
        });
        output.textures_delta.clear();
        assert!(elided, "long generated cover title should elide");
        assert!(rows <= 3, "expected at most 3 rows, got {rows}");
    }
}
