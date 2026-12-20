// SPDX-License-Identifier: MPL-2.0
//! Reference layout, adjustable interface scale and safe-area margins for
//! the 10-foot living-room screens (plan r3 §6.2, UX-C0 #1044).
//!
//! The living room lays out on a 1920×1080 reference canvas. A viewport of
//! any size maps onto it by the uniform [`reference_factor`]: physical
//! pixels per reference pixel, the smaller of the two axis ratios so the
//! whole canvas fits. The player's [`UiScale`] multiplies that factor, and
//! the [`SafeArea`] insets the usable rectangle for televisions that
//! overscan.
//!
//! The desktop shell keeps its own point calculation in `bridge.rs`
//! (display scale times the interface zoom). Nothing here changes desktop
//! pixel output: these helpers are pure and only the 10-foot screens call
//! them.
//!
//! Minimums (checked by [`TenFootMetrics::meets_minimums`]): body text of
//! at least 24 reference pixels and focus targets of at least 64 reference
//! pixels, at every allowed scale, at 720p, 1080p and 4K.
use egui::{Rect, pos2, vec2};

/// The reference canvas in reference pixels.
pub const REFERENCE_SIZE: [f32; 2] = [1920., 1080.];

/// Body text at scale 1, in reference pixels. Chosen so the smallest
/// allowed scale still meets [`MIN_BODY`].
pub const BODY_TEXT: f32 = 32.;
/// A focusable target's shorter side at scale 1, in reference pixels.
pub const TARGET: f32 = 88.;
/// The smallest body text the 10-foot screens may show.
pub const MIN_BODY: f32 = 24.;
/// The smallest focus target the 10-foot screens may show.
pub const MIN_TARGET: f32 = 64.;

/// The player's interface scale, clamped to `0.75..=2.0`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiScale(f32);

impl UiScale {
    pub const MIN: f32 = 0.75;
    pub const MAX: f32 = 2.0;
    pub const DEFAULT: Self = Self(1.);

    /// Clamps to the allowed range; a non-finite value reads as the default.
    #[must_use]
    pub fn new(value: f32) -> Self {
        if value.is_finite() {
            Self(value.clamp(Self::MIN, Self::MAX))
        } else {
            Self::DEFAULT
        }
    }

    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }
}

impl Default for UiScale {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The margin kept clear on every side, as a fraction of the viewport's
/// width (left and right) and height (top and bottom). `0` on a desktop
/// monitor, `0.05` (5 %) for a television that overscans. Clamped to
/// `0..=0.1`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SafeArea(f32);

impl SafeArea {
    pub const MAX: f32 = 0.1;
    pub const DESKTOP: Self = Self(0.);
    pub const TELEVISION: Self = Self(0.05);

    /// Clamps to the allowed range; a non-finite value reads as no margin.
    #[must_use]
    pub fn new(fraction: f32) -> Self {
        if fraction.is_finite() {
            Self(fraction.clamp(0., Self::MAX))
        } else {
            Self::DESKTOP
        }
    }

    #[must_use]
    pub const fn fraction(self) -> f32 {
        self.0
    }

    /// The usable rectangle of a viewport `[width, height]` (any unit).
    #[must_use]
    pub fn inner(self, viewport: [f32; 2]) -> Rect {
        let [width, height] = viewport.map(|axis| if axis.is_finite() { axis.max(0.) } else { 0. });
        let margin = vec2(width * self.0, height * self.0);
        Rect::from_min_max(pos2(0., 0.) + margin, pos2(width, height) - margin)
    }
}

impl Default for SafeArea {
    fn default() -> Self {
        Self::DESKTOP
    }
}

/// Physical pixels per reference pixel for a viewport in physical pixels.
/// The canvas fits the viewport: the smaller axis ratio wins.
#[must_use]
pub fn reference_factor(viewport: [u32; 2]) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let [width, height] = viewport.map(|axis| axis as f32);
    let factor = (width / REFERENCE_SIZE[0]).min(height / REFERENCE_SIZE[1]);
    if factor.is_finite() && factor > 0. {
        factor
    } else {
        1.
    }
}

/// A physical length measured on the reference canvas: the length divided
/// by the unscaled [`reference_factor`]. This is how body text and targets
/// are checked against [`MIN_BODY`] and [`MIN_TARGET`].
#[must_use]
pub fn reference_pixels(pixels: f32, viewport: [u32; 2]) -> f32 {
    pixels / reference_factor(viewport)
}

/// The measurements a 10-foot screen lays out with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TenFootMetrics {
    /// Physical pixels per reference pixel, including the interface scale.
    /// This is the `pixels_per_point` a living-room pass runs at.
    pub pixels_per_point: f32,
    /// The safe rectangle in physical pixels.
    pub safe_pixels: Rect,
    /// The safe rectangle in points (reference pixels at scale 1).
    pub safe_points: Rect,
    /// Body text height in physical pixels.
    pub body_pixels: f32,
    /// Focus target size in physical pixels.
    pub target_pixels: f32,
}

impl TenFootMetrics {
    #[must_use]
    pub fn new(viewport: [u32; 2], scale: UiScale, safe: SafeArea) -> Self {
        let factor = reference_factor(viewport);
        let pixels_per_point = factor * scale.get();
        #[allow(clippy::cast_precision_loss)]
        let physical = viewport.map(|axis| axis as f32);
        let safe_pixels = safe.inner(physical);
        let safe_points = Rect::from_min_max(
            (safe_pixels.min.to_vec2() / pixels_per_point).to_pos2(),
            (safe_pixels.max.to_vec2() / pixels_per_point).to_pos2(),
        );
        Self {
            pixels_per_point,
            safe_pixels,
            safe_points,
            body_pixels: BODY_TEXT * pixels_per_point,
            target_pixels: TARGET * pixels_per_point,
        }
    }

    /// A reference-pixel length in physical pixels at this scale.
    #[must_use]
    pub fn pixels(&self, reference: f32) -> f32 {
        reference * self.pixels_per_point
    }

    /// Whether body text and targets meet [`MIN_BODY`] and [`MIN_TARGET`]
    /// on the reference canvas.
    #[must_use]
    pub fn meets_minimums(&self, viewport: [u32; 2]) -> bool {
        reference_pixels(self.body_pixels, viewport) >= MIN_BODY - 1e-3
            && reference_pixels(self.target_pixels, viewport) >= MIN_TARGET - 1e-3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: [u32; 2] = [1280, 720];
    const FULL_HD: [u32; 2] = [1920, 1080];
    const UHD: [u32; 2] = [3840, 2160];

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn reference_factor_fits_the_canvas_at_720p_1080p_and_4k() {
        assert!(close(reference_factor(HD), 2. / 3.));
        assert!(close(reference_factor(FULL_HD), 1.));
        assert!(close(reference_factor(UHD), 2.));
        // An ultrawide viewport fits by height, a tall one by width.
        assert!(close(reference_factor([2560, 1080]), 1.));
        assert!(close(reference_factor([960, 1080]), 0.5));
        assert!(close(reference_factor([0, 0]), 1.));
    }

    #[test]
    fn scale_and_safe_area_clamp_to_their_ranges() {
        assert!(close(UiScale::new(0.1).get(), 0.75));
        assert!(close(UiScale::new(9.).get(), 2.));
        assert!(close(UiScale::new(f32::NAN).get(), 1.));
        assert!(close(UiScale::default().get(), 1.));
        assert!(close(SafeArea::new(-1.).fraction(), 0.));
        assert!(close(SafeArea::new(0.5).fraction(), 0.1));
        assert!(close(SafeArea::new(f32::INFINITY).fraction(), 0.));
        assert!(close(SafeArea::TELEVISION.fraction(), 0.05));
    }

    #[test]
    fn five_percent_safe_area_insets_every_side() {
        for (viewport, min, max) in [
            (HD, [64., 36.], [1216., 684.]),
            (FULL_HD, [96., 54.], [1824., 1026.]),
            (UHD, [192., 108.], [3648., 2052.]),
        ] {
            let metrics = TenFootMetrics::new(viewport, UiScale::DEFAULT, SafeArea::TELEVISION);
            let safe = metrics.safe_pixels;
            assert!(close(safe.min.x, min[0]) && close(safe.min.y, min[1]));
            assert!(close(safe.max.x, max[0]) && close(safe.max.y, max[1]));
            // In points the safe rectangle is the same on every display.
            let points = metrics.safe_points;
            assert!(close(points.min.x, 96.) && close(points.min.y, 54.));
            assert!(close(points.max.x, 1824.) && close(points.max.y, 1026.));
        }
        let desktop = SafeArea::DESKTOP.inner([800., 600.]);
        assert_eq!(desktop, Rect::from_min_max(pos2(0., 0.), pos2(800., 600.)));
    }

    #[test]
    fn scaled_sizes_follow_the_display_and_the_interface_scale() {
        let hd = TenFootMetrics::new(HD, UiScale::new(1.5), SafeArea::DESKTOP);
        assert!(close(hd.pixels_per_point, 1.));
        assert!(close(hd.body_pixels, 32.));
        assert!(close(hd.pixels(10.), 10.));
        let uhd = TenFootMetrics::new(UHD, UiScale::DEFAULT, SafeArea::DESKTOP);
        assert!(close(uhd.target_pixels, 176.));
        // A larger interface scale shrinks the safe rectangle in points.
        let big = TenFootMetrics::new(FULL_HD, UiScale::new(2.), SafeArea::DESKTOP);
        assert!(close(big.safe_points.width(), 960.));
        assert!(close(big.safe_points.height(), 540.));
    }

    #[test]
    fn ten_foot_minimums_hold_at_every_allowed_scale() {
        for viewport in [HD, FULL_HD, UHD] {
            for scale in [UiScale::MIN, 1., 1.25, UiScale::MAX] {
                let metrics =
                    TenFootMetrics::new(viewport, UiScale::new(scale), SafeArea::TELEVISION);
                assert!(metrics.meets_minimums(viewport), "{viewport:?} at {scale}");
            }
        }
        let smallest = TenFootMetrics::new(FULL_HD, UiScale::new(0.75), SafeArea::DESKTOP);
        assert!(close(reference_pixels(smallest.body_pixels, FULL_HD), 24.));
        assert!(close(
            reference_pixels(smallest.target_pixels, FULL_HD),
            66.
        ));
    }
}
