// SPDX-License-Identifier: MPL-2.0
use egui::{
    Color32, Mesh, Painter, Rect, Response, Role, Sense, Shape, Ui, Vec2, Widget, WidgetInfo, pos2,
};

use super::{DARK, motion, radius};
use crate::motion::Motion;

/// A placeholder for something still loading: a cover, a hero backdrop, a
/// list row. A rounded block in a quiet fill, with a soft band of light
/// sweeping across it while the content is on its way.
///
/// The sweep is deterministic: it is drawn at the [`time`](Self::time) the
/// caller passes, and without a time, or with reduced motion, the block is
/// still and asks for no frame. Pass a time only while something is
/// loading, so an idle screen never repaints (rule 2 of
/// [`crate::motion`]):
///
/// ```ignore
/// let skeleton = Skeleton::new(vec2(120., 168.), motion).label("Loading cover");
/// let skeleton = if loading { skeleton.time(ui.input(|i| i.time)) } else { skeleton };
/// ui.add(skeleton);
/// ```
///
/// Added with `ui.add`, it asks for the next frame only while the sweep
/// runs. [`paint`](Self::paint) draws it with no side effect at all.
///
/// With a [`label`](Self::label) it is a busy `Role::ProgressIndicator`
/// that says what is loading; without one it is decoration and is left
/// out of the accessibility tree. It never takes the keyboard, so a row of
/// placeholders adds no Tab stops.
#[must_use = "add it with `ui.add`, or draw it with `paint`"]
#[derive(Clone, Copy, Debug)]
pub struct Skeleton<'a> {
    size: Vec2,
    radius: u8,
    motion: Motion,
    time: Option<f64>,
    label: Option<&'a str>,
}

impl<'a> Skeleton<'a> {
    /// The still fill: a control at rest.
    pub const BASE: Color32 = DARK.raised;
    /// The brightest point of the sweep: a hovered control.
    pub const PEAK: Color32 = DARK.hover;
    /// Half the sweep's width, as a fraction of the block's.
    const BAND: f32 = 0.3;
    /// Columns of the sweep's mesh.
    const COLUMNS: u8 = 32;

    pub const fn new(size: Vec2, motion: Motion) -> Self {
        Self {
            size,
            radius: radius::LG,
            motion,
            time: None,
            label: None,
        }
    }

    /// Corners other than a card's.
    pub const fn radius(mut self, radius: u8) -> Self {
        self.radius = radius;
        self
    }

    /// Animate the sweep at `seconds` on the UI clock. Ignored with
    /// reduced motion.
    pub const fn time(mut self, seconds: f64) -> Self {
        self.time = Some(seconds);
        self
    }

    /// What is loading, for a screen reader: "Loading cover".
    pub const fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// Where the sweep is, in `0..=1`, or `None` when the block is still.
    #[must_use]
    pub fn phase(&self) -> Option<f32> {
        self.time
            .and_then(|time| motion::shimmer_phase(self.motion, time))
    }

    /// Whether the block moves, and so needs another frame.
    #[must_use]
    pub fn animating(&self) -> bool {
        self.phase().is_some()
    }

    /// How much of the sweep's light falls at `x`, a fraction of the
    /// block's width, when the sweep is at `phase`: `0..=1`, smooth at both
    /// edges of the band. The band enters fully off the left edge at phase
    /// 0 and leaves fully off the right edge at phase 1, so the loop has no
    /// jump.
    #[must_use]
    pub fn shine(phase: f32, x: f32) -> f32 {
        if !phase.is_finite() || !x.is_finite() {
            return 0.;
        }
        let centre = -Self::BAND + phase.clamp(0., 1.) * (1. + 2. * Self::BAND);
        let near = 1. - ((x - centre).abs() / Self::BAND).min(1.);
        near * near * (3. - 2. * near)
    }

    /// The colour at `x`, a fraction of the block's width: [`BASE`]
    /// everywhere when still.
    ///
    /// [`BASE`]: Self::BASE
    #[must_use]
    pub fn color_at(&self, x: f32) -> Color32 {
        match self.phase() {
            None => Self::BASE,
            Some(phase) => Self::BASE.lerp_to_gamma(Self::PEAK, Self::shine(phase, x)),
        }
    }

    /// Draws the block in `rect`. Pure: it asks for no frame.
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        painter.rect_filled(rect, self.radius, Self::BASE);
        if self.phase().is_none() || rect.width() <= 0. || rect.height() <= 0. {
            return;
        }
        // One column of vertices per step, each pulled in at the rounded
        // corners so the light stays inside the block.
        let corner = f32::from(self.radius)
            .min(rect.width() / 2.)
            .min(rect.height() / 2.);
        let columns = f32::from(Self::COLUMNS);
        let mut mesh = Mesh::default();
        for column in 0..=Self::COLUMNS {
            let fraction = f32::from(column) / columns;
            let x = rect.left() + fraction * rect.width();
            let edge = (x - rect.left()).min(rect.right() - x);
            let inset = if edge < corner {
                let dx = corner - edge;
                corner - (corner * corner - dx * dx).max(0.).sqrt()
            } else {
                0.
            };
            let color = self.color_at(fraction);
            mesh.colored_vertex(pos2(x, rect.top() + inset), color);
            mesh.colored_vertex(pos2(x, rect.bottom() - inset), color);
        }
        for column in 0..u32::from(Self::COLUMNS) {
            let top = 2 * column;
            mesh.add_triangle(top, top + 1, top + 2);
            mesh.add_triangle(top + 1, top + 3, top + 2);
        }
        painter.add(Shape::mesh(mesh));
    }
}

impl Widget for Skeleton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(self.size, Sense::hover());
        if let Some(label) = self.label {
            response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, label));
            ui.ctx()
                .accesskit_node_builder(response.id, egui::accesskit::Node::set_busy);
        }
        if ui.is_rect_visible(rect) {
            self.paint(ui.painter(), rect);
            if self.animating() {
                ui.ctx().request_repaint();
            }
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::Skeleton;
    use crate::motion::Motion;
    use egui::vec2;

    #[test]
    fn reduced_motion_is_still_and_flat() {
        let still = Skeleton::new(vec2(100., 20.), Motion::REDUCED).time(0.4);
        assert_eq!(still.phase(), None);
        assert!(!still.animating());
        for step in 0..=10_u8 {
            assert_eq!(still.color_at(f32::from(step) / 10.), Skeleton::BASE);
        }
        // No time is still too, whatever the preference.
        let idle = Skeleton::new(vec2(100., 20.), Motion::FULL);
        assert!(!idle.animating());
        assert_eq!(idle.color_at(0.5), Skeleton::BASE);
    }

    #[test]
    fn full_motion_sweeps_within_bounds() {
        let moving = Skeleton::new(vec2(100., 20.), Motion::FULL).time(0.8);
        let phase = moving.phase().expect("full motion with a time moves");
        assert!((0. ..=1.).contains(&phase));
        assert!(moving.animating());
        // Half a period in: the band's centre is mid-block.
        assert!((phase - 0.5).abs() < 1e-6);
        let sum = |c: egui::Color32| u32::from(c.r()) + u32::from(c.g()) + u32::from(c.b());
        let lit = moving.color_at(0.5);
        assert!(sum(lit) > sum(Skeleton::BASE) && sum(lit) <= sum(Skeleton::PEAK));
        assert_eq!(moving.color_at(0.), Skeleton::BASE);
        assert_eq!(moving.color_at(1.), Skeleton::BASE);
    }

    #[test]
    fn shine_is_bounded_and_off_the_block_at_both_ends() {
        for phase_step in 0..=20_u8 {
            let phase = f32::from(phase_step) / 20.;
            for x_step in 0..=40_u8 {
                let x = f32::from(x_step) / 40.;
                let shine = Skeleton::shine(phase, x);
                assert!((0. ..=1.).contains(&shine), "{phase} {x} {shine}");
            }
        }
        for x_step in 0..=10_u8 {
            let x = f32::from(x_step) / 10.;
            assert!(Skeleton::shine(0., x).abs() < f32::EPSILON);
            assert!(Skeleton::shine(1., x).abs() < f32::EPSILON);
        }
        assert!(Skeleton::shine(f32::NAN, 0.5).abs() < f32::EPSILON);
        assert!(Skeleton::shine(0.5, f32::INFINITY).abs() < f32::EPSILON);
    }
}
