// SPDX-License-Identifier: MPL-2.0
//! egui's dark theme rebuilt from the design tokens (`crate::design`), with
//! every text colour at WCAG 2.2 AA, 4.5:1, against each background it is
//! drawn on (Q87).
//!
//! egui 0.37 draws weak text as the body colour at 60 % alpha, which comes
//! to about 2.7:1 on its panel, and its error red is 4.3:1. The debugger's
//! listing draws secondary, amber and red text on hovered rows and on
//! breakpoint rows, which take the selection fill, so those fills are
//! tokens too and the test below covers them.
//!
//! egui's windows and popups take the [`Elevation::Floating`] fill and
//! shadows, so they match the design's own menus and dialogs (UX-C1,
//! #1045). Every step of the type hierarchy (`design::text`) is held to
//! 4.5:1 on every surface and elevation below.
use egui::{Color32, CornerRadius, Stroke, Visuals, style::WidgetVisuals};

use crate::design::{DARK, Elevation, radius, shadow, stroke};

#[must_use]
pub fn visuals() -> Visuals {
    let p = DARK;
    let line = |color| Stroke::new(stroke::HAIRLINE, color);
    let state = |fill, outline, ink, weight| WidgetVisuals {
        weak_bg_fill: fill,
        bg_fill: fill,
        bg_stroke: outline,
        fg_stroke: Stroke::new(weight, ink),
        corner_radius: CornerRadius::same(radius::MD),
        expansion: 0.,
    };
    let mut visuals = Visuals::dark();
    visuals.panel_fill = p.panel;
    visuals.window_fill = Elevation::Floating.fill(&p);
    visuals.extreme_bg_color = p.sunken;
    visuals.code_bg_color = p.raised;
    visuals.window_stroke = line(p.border);
    visuals.window_corner_radius = CornerRadius::same(radius::XL);
    visuals.menu_corner_radius = CornerRadius::same(radius::LG);
    visuals.window_shadow = shadow::MODAL;
    visuals.popup_shadow = shadow::POPUP;

    visuals.widgets.noninteractive =
        state(p.panel, line(p.border_subtle), p.text, stroke::HAIRLINE);
    visuals.widgets.inactive = state(p.raised, line(p.border), p.text, stroke::HAIRLINE);
    visuals.widgets.hovered = state(p.hover, line(p.border_strong), p.strong, 1.5);
    // egui gives a focused widget its pressed look, so this outline is the
    // focus ring of every widget that draws no ring of its own.
    visuals.widgets.active = state(p.pressed, Stroke::new(1.5, p.focus), p.strong, 2.);
    visuals.widgets.open = WidgetVisuals {
        bg_fill: p.surface,
        ..state(p.hover, line(p.border), p.text, stroke::HAIRLINE)
    };

    visuals.weak_text_color = Some(p.muted);
    visuals.warn_fg_color = p.warning_text;
    visuals.error_fg_color = p.danger_text;
    visuals.hyperlink_color = p.accent_text;
    visuals.selection.bg_fill = p.accent_subtle;
    visuals.selection.stroke = line(p.accent_text);
    visuals.text_cursor.stroke.color = p.accent_text;
    visuals.handle_shape = egui::style::HandleShape::Circle;
    visuals
}

/// WCAG 2.2 contrast ratio of two opaque sRGB colours.
#[must_use]
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let luminance = |c: Color32| {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
    };
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` drawn with its alpha over the opaque `bg`, as the painter blends
/// premultiplied colours.
#[must_use]
pub fn over(fg: Color32, bg: Color32) -> Color32 {
    let a = u16::from(fg.a());
    let mix = |f: u8, b: u8| {
        let value = u16::from(f) + u16::from(b) * (255 - a) / 255;
        u8::try_from(value.min(255)).unwrap_or(u8::MAX)
    };
    Color32::from_rgb(
        mix(fg.r(), bg.r()),
        mix(fg.g(), bg.g()),
        mix(fg.b(), bg.b()),
    )
}

#[cfg(test)]
mod tests {
    use super::{contrast, over, visuals};
    use egui::Color32;

    const AA: f64 = 4.5;

    /// Every pair of text colour and background the screens draw.
    /// Disabled controls are left out: WCAG 1.4.3 exempts the text of an
    /// inactive control, and egui dims it to say that it is inactive.
    #[test]
    fn every_text_colour_meets_aa() {
        let v = visuals();
        let panel = v.panel_fill;
        let stripe = over(v.faint_bg_color, panel);
        let field = v.text_edit_bg_color();
        let w = &v.widgets;
        // A list row hovers and a breakpoint row is selected, and either
        // can carry any of these colours.
        let backgrounds = [
            ("panel", panel),
            ("window", v.window_fill),
            ("stripe", stripe),
            ("text field", field),
            ("hovered row", w.hovered.weak_bg_fill),
            ("selected row", v.selection.bg_fill),
            ("open menu", w.open.weak_bg_fill),
        ];
        let mut pairs = Vec::new();
        for (bg_name, bg) in backgrounds {
            for (fg_name, fg) in [
                ("text", v.text_color()),
                ("weak", v.weak_text_color()),
                ("strong", v.strong_text_color()),
                ("warning", v.warn_fg_color),
                ("error", v.error_fg_color),
                ("link", v.hyperlink_color),
                ("selected", v.selection.stroke.color),
            ] {
                pairs.push((fg_name, fg, bg_name, bg));
            }
        }
        for (state, style) in [
            ("inactive", w.inactive),
            ("hovered", w.hovered),
            ("active", w.active),
            ("open", w.open),
        ] {
            pairs.push((state, style.fg_stroke.color, "its fill", style.weak_bg_fill));
            pairs.push((state, style.fg_stroke.color, "its frame", style.bg_fill));
        }
        let failing: Vec<_> = pairs
            .into_iter()
            .map(|(fg_name, fg, bg_name, bg)| (fg_name, bg_name, contrast(over(fg, bg), bg)))
            .filter(|(_, _, ratio)| *ratio < AA)
            .collect();
        assert!(failing.is_empty(), "below 4.5:1: {failing:?}");
    }

    /// Secondary text stays visibly quieter than body text.
    #[test]
    fn weak_text_is_quieter_than_text() {
        let v = visuals();
        let panel = v.panel_fill;
        assert!(contrast(v.text_color(), panel) > 1.4 * contrast(v.weak_text_color(), panel));
    }

    /// The pairs the design widgets draw themselves: a label on each
    /// button fill, and each tone's text on its tint and on the surfaces
    /// a chip or a toast sits on.
    #[test]
    fn every_token_pair_meets_aa() {
        use crate::design::{DARK as P, Tone};
        let mut pairs = vec![
            ("on accent", P.on_accent, P.accent),
            ("on accent hover", P.on_accent, P.accent_hover),
            ("on accent pressed", P.on_accent, P.accent_pressed),
            ("on danger", P.on_accent, P.danger),
            ("on danger hover", P.on_accent, P.danger_hover),
            ("on danger pressed", P.on_accent, P.danger_pressed),
        ];
        for tone in [
            Tone::Neutral,
            Tone::Accent,
            Tone::Success,
            Tone::Warning,
            Tone::Danger,
        ] {
            let (ink, tint) = P.tone(tone);
            for bg in [
                tint, P.sunken, P.panel, P.stripe, P.surface, P.raised, P.hover, P.pressed,
            ] {
                pairs.push(("tone", ink, bg));
            }
        }
        for ink in [P.text, P.muted, P.strong] {
            // The last is a selected row.
            for bg in [
                P.sunken,
                P.panel,
                P.stripe,
                P.surface,
                P.raised,
                P.hover,
                P.pressed,
                P.accent_subtle,
            ] {
                pairs.push(("text", ink, bg));
            }
        }
        let failing: Vec<_> = pairs
            .into_iter()
            .map(|(name, fg, bg)| (name, fg, bg, contrast(fg, bg)))
            .filter(|(.., ratio)| *ratio < AA)
            .collect();
        assert!(failing.is_empty(), "below 4.5:1: {failing:?}");
    }

    /// WCAG 2.2 §1.4.11: the focus ring is 3:1 against whatever it is
    /// drawn on, the accent and danger fills included.
    #[test]
    fn focus_ring_is_visible_on_every_fill() {
        use crate::design::DARK as P;
        for fill in [
            P.sunken,
            P.panel,
            P.stripe,
            P.surface,
            P.raised,
            P.hover,
            P.pressed,
            P.accent,
            P.accent_hover,
            P.accent_pressed,
            P.accent_subtle,
            P.danger,
            P.danger_hover,
            P.danger_pressed,
        ] {
            assert!(contrast(P.focus, fill) >= 3., "{fill:?}");
        }
    }

    /// Every step of the type hierarchy, on every surface and elevation
    /// it can be drawn on, at 4.5:1; and the steps go from loudest to
    /// quietest without a step growing.
    #[test]
    fn type_hierarchy_meets_aa_and_is_ordered() {
        use crate::design::{DARK as P, Elevation, text};
        let mut surfaces = vec![
            P.sunken, P.panel, P.stripe, P.surface, P.raised, P.hover, P.pressed,
        ];
        surfaces.extend(Elevation::ALL.map(|level| level.fill(&P)));
        let mut steps = text::HIERARCHY.to_vec();
        steps.push(text::MONO);
        for step in steps {
            for bg in &surfaces {
                let ratio = contrast(step.color, *bg);
                assert!(ratio >= 4.5, "{step:?} on {bg:?}: {ratio}");
            }
            assert!(step.line_height >= step.size * 1.2, "{step:?} line height");
            assert!(
                (step.line_height / 2.).fract().abs() < f32::EPSILON,
                "{step:?} off the 2-point grid"
            );
        }
        for pair in text::HIERARCHY.windows(2) {
            assert!(pair[0].size >= pair[1].size, "{pair:?}");
            assert!(pair[0].line_height >= pair[1].line_height, "{pair:?}");
        }
        const {
            assert!(text::HEADING.size > text::TITLE.size);
            assert!(text::TITLE.size > text::SECTION.size);
            assert!(text::SECTION.size > text::LABEL.size);
            assert!(text::BODY.size > text::HELP.size);
        }
    }

    /// The focus halo stays quieter than the ring, so the ring is what
    /// reads as the edge.
    #[test]
    fn focus_halo_is_softer_than_the_ring() {
        use crate::design::DARK as P;
        assert!(P.focus_halo.a() < P.focus.a());
        for fill in [P.panel, P.surface, P.raised] {
            assert!(contrast(over(P.focus_halo, fill), fill) < contrast(P.focus, fill));
        }
    }

    #[test]
    fn egui_defaults_fail_where_the_issue_says() {
        let v = egui::Visuals::dark();
        let weak = over(v.weak_text_color(), v.panel_fill);
        assert!(contrast(weak, v.panel_fill) < 3.);
        assert!(contrast(v.error_fg_color, v.panel_fill) < 4.5);
        assert!((contrast(Color32::WHITE, Color32::BLACK) - 21.).abs() < 1e-9);
    }
}
