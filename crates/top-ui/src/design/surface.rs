// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, CornerRadius, Frame, Shadow, Stroke};

use super::{DARK, Palette, radius, shadow, stroke};

/// How far a surface floats above the window, lowest first. Each level
/// adds depth three ways at once: a longer, darker [`shadow`], a fill a
/// little lighter than the level below (on a dark theme light reads as
/// near), and the outline it still needs. A shadow does the separating,
/// so a raised card keeps only a separator's hairline instead of a hard
/// border.
///
/// Text contrast does not depend on the level: every fill here is between
/// [`Palette::panel`] and [`Palette::raised`], and the theme's tests hold
/// every text colour to 4.5:1 on each of them.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Elevation {
    /// The window itself: panels, bars. No shadow, no outline.
    #[default]
    Flat,
    /// Content resting on a panel: a card, a group, a cover.
    Raised,
    /// Over the content, tied to something on it: a menu, a popup, a
    /// toast, a tooltip.
    Floating,
    /// Owns the foreground, over a backdrop: a dialog, a modal window.
    Overlay,
}

impl Elevation {
    pub const ALL: [Self; 4] = [Self::Flat, Self::Raised, Self::Floating, Self::Overlay];

    /// The drop shadow under the surface.
    #[must_use]
    pub const fn shadow(self) -> Shadow {
        match self {
            Self::Flat => Shadow::NONE,
            Self::Raised => shadow::RAISED,
            Self::Floating => shadow::POPUP,
            Self::Overlay => shadow::MODAL,
        }
    }

    /// How far the fill is tinted from [`Palette::surface`] towards
    /// [`Palette::raised`]. Floating and overlay share one tint, so egui's
    /// own windows and popups match the dialogs.
    #[must_use]
    pub const fn tint(self) -> f32 {
        match self {
            Self::Flat | Self::Raised => 0.,
            Self::Floating | Self::Overlay => 0.3,
        }
    }

    /// The surface's fill. Flat is the panel; every level above starts at
    /// the surface and lightens by [`tint`](Self::tint).
    #[must_use]
    pub fn fill(self, palette: &Palette) -> Color32 {
        match self {
            Self::Flat => palette.panel,
            level => palette.surface.lerp_to_gamma(palette.raised, level.tint()),
        }
    }

    /// The outline the surface still draws. A raised card and a dialog
    /// over its backdrop keep only a separator's hairline; a menu or a
    /// toast, which can land on a picture of any brightness, keeps the
    /// control border.
    #[must_use]
    pub const fn outline(self, palette: &Palette) -> Stroke {
        match self {
            Self::Flat => Stroke::NONE,
            Self::Raised | Self::Overlay => Stroke {
                width: stroke::HAIRLINE,
                color: palette.border_subtle,
            },
            Self::Floating => Stroke {
                width: stroke::HAIRLINE,
                color: palette.border,
            },
        }
    }

    /// The corner radius that goes with the level.
    #[must_use]
    pub const fn radius(self) -> u8 {
        match self {
            Self::Flat => 0,
            Self::Raised | Self::Floating => radius::LG,
            Self::Overlay => radius::XL,
        }
    }

    /// A frame with the level's fill, outline, corners and shadow, and no
    /// margin: the caller adds the padding its content needs.
    #[must_use]
    pub fn frame(self) -> Frame {
        Frame::new()
            .fill(self.fill(&DARK))
            .stroke(self.outline(&DARK))
            .corner_radius(CornerRadius::same(self.radius()))
            .shadow(self.shadow())
    }
}

#[cfg(test)]
mod tests {
    use super::{DARK, Elevation};
    use crate::theme::contrast;

    fn luminance_order(color: egui::Color32) -> u32 {
        u32::from(color.r()) + u32::from(color.g()) + u32::from(color.b())
    }

    /// Each level floats at least as far as the one below it: a longer,
    /// wider, darker shadow and a fill no darker.
    #[test]
    fn elevation_is_monotonic() {
        for pair in Elevation::ALL.windows(2) {
            let (low, high) = (pair[0], pair[1]);
            assert!(low < high);
            let (a, b) = (low.shadow(), high.shadow());
            assert!(a.offset[1] <= b.offset[1], "{low:?} → {high:?} offset");
            assert!(a.blur < b.blur, "{low:?} → {high:?} blur");
            assert!(a.color.a() <= b.color.a(), "{low:?} → {high:?} darkness");
            assert!(low.tint() <= high.tint());
            assert!(
                luminance_order(low.fill(&DARK)) <= luminance_order(high.fill(&DARK)),
                "{low:?} → {high:?} fill"
            );
        }
        assert_eq!(Elevation::Flat.shadow(), egui::Shadow::NONE);
        assert_eq!(Elevation::Flat.outline(&DARK), egui::Stroke::NONE);
    }

    /// Every level's fill stays inside the band the palette's text was
    /// measured on, so body, secondary and strong text keep 4.5:1.
    #[test]
    fn text_meets_aa_on_every_elevation() {
        for level in Elevation::ALL {
            let fill = level.fill(&DARK);
            assert_eq!(fill.a(), 255, "{level:?} is opaque");
            for ink in [DARK.text, DARK.muted, DARK.strong, DARK.accent_text] {
                assert!(contrast(ink, fill) >= 4.5, "{level:?}: {ink:?} on {fill:?}");
            }
            assert!(contrast(DARK.focus, fill) >= 3., "{level:?}: focus ring");
        }
    }
}
