// SPDX-License-Identifier: MPL-2.0
//! The desktop's design tokens, and the widgets built on them
//! (frontend.md, "Design tokens").
//!
//! A screen takes its numbers from here: a gap from [`space`], a size from
//! [`text`], a corner from [`radius`], a colour from [`DARK`]. egui's own
//! widgets get the same palette through [`crate::theme::visuals`], so a
//! plain `ui.button` beside a [`Button`] belongs to the same window.
//!
//! The token refresh of UX-C1 (#1045, interface plan r3 §5.1) adds four
//! scales on top of those numbers:
//!
//! 1. [`Elevation`]: how far a surface floats, as a shadow, a fill and an
//!    outline. A shadow separates what floats, so a raised card needs no
//!    stronger outline than a separator.
//! 2. The type hierarchy in [`text`]: heading, title, section, label, body,
//!    help and mono, each a [`text::TypeStyle`] of size, face, line height
//!    and ink.
//! 3. Motion tokens in [`motion`], every one scaled by the player's
//!    [`crate::motion::Motion`], so reduced motion makes them instant.
//! 4. The focus treatment ([`focus_ring_at`]) and the loading placeholder
//!    ([`Skeleton`]).
mod button;
mod chip;
mod dialog;
mod menu;
mod meter;
mod skeleton;
mod spinner;
mod surface;
mod toggle;
mod tool;

pub use button::{Button, ButtonKind};
pub use chip::{Chip, LaidChip};
pub use dialog::{Dialog, DialogResponse, modal};
pub use menu::{context_menu, menu_body, menu_indent, menu_style};
pub use meter::Meter;
pub use skeleton::Skeleton;
pub use spinner::Spinner;
pub use surface::Elevation;
pub use toggle::Toggle;
pub use tool::ToolButton;

use egui::{
    Color32, FontFamily, FontId, Frame, Margin, Response, RichText, Shadow, Stroke, StrokeKind, Ui,
    vec2,
};

/// Gaps and paddings, in points, on a 4-point grid with two half steps.
pub mod space {
    pub const XXS: f32 = 2.;
    pub const XS: f32 = 4.;
    pub const SM: f32 = 6.;
    pub const MD: f32 = 8.;
    pub const LG: f32 = 12.;
    pub const XL: f32 = 16.;
    pub const XXL: f32 = 24.;
    pub const XXXL: f32 = 32.;
}

/// Heights of the controls a person aims at.
pub mod size {
    /// A button, a menu field or a list row in a dialog.
    pub const CONTROL: f32 = 30.;
    /// The same, where rows are dense: a toast, a table.
    pub const CONTROL_SM: f32 = 24.;
    /// A status chip.
    pub const CHIP: f32 = 22.;
    /// A tag inside a table row.
    pub const CHIP_SM: f32 = 18.;
    /// A row of a table or a list, and its header.
    pub const ROW: f32 = 28.;
    /// An item of a menu, and a title on the menu bar.
    pub const MENU_ITEM: f32 = 26.;
    /// A toolbar command: an icon over its name.
    pub const TOOL: [f32; 2] = [48., 52.];
    pub const TOOL_COMPACT: f32 = 36.;
    /// A dialog's reading measure.
    pub const DIALOG: f32 = 460.;
}

/// Corner radii, in points.
pub mod radius {
    pub const SM: u8 = 4;
    /// Controls: buttons, fields, list rows.
    pub const MD: u8 = 6;
    /// Cards, toasts and menus.
    pub const LG: u8 = 8;
    /// Dialogs and windows.
    pub const XL: u8 = 12;
    /// A pill: chips and switches.
    pub const FULL: u8 = u8::MAX;
}

/// Line widths, in points.
pub mod stroke {
    pub const HAIRLINE: f32 = 1.;
    /// The focus ring. Thicker than any border, so it is never one.
    pub const FOCUS: f32 = 2.;
    /// The soft halo just outside the focus ring. It lifts the focused
    /// control off its neighbours; the ring inside it is what meets 3:1.
    pub const FOCUS_HALO: f32 = 3.;
}

/// Durations and easing. A dialog has no entrance: the keyboard lands on
/// controls that are already drawn (Q75).
///
/// Every named duration goes through the player's [`Motion`]: with reduced
/// motion [`duration`] is zero, [`eased`] is at its end state and
/// [`shimmer_phase`] is `None`, so nothing moves and nothing asks for
/// another frame. An idle screen never animates (rule 2 of
/// [`crate::motion`]): a transition runs because something changed and
/// stops at its end.
pub mod motion {
    pub use crate::motion::Motion;

    /// A switch's thumb, a hover fill, in seconds. Kept for the widgets
    /// that predate the named tokens below.
    pub const FAST: f32 = 0.08;

    /// A card or a cover rising to its hover elevation.
    pub const HOVER_LIFT_MS: u16 = 120;
    /// A picture or a panel fading in once it has arrived.
    pub const FADE_MS: u16 = 160;
    /// One sweep of a loading placeholder's shimmer, edge to edge.
    pub const SHIMMER_PERIOD_MS: u16 = 1_600;

    /// A token in seconds.
    #[must_use]
    pub fn seconds(ms: u16) -> f64 {
        f64::from(ms) / 1000.
    }

    /// A token's duration in seconds under `motion`: zero when reduced.
    #[must_use]
    pub fn duration(motion: Motion, ms: u16) -> f64 {
        motion.duration(seconds(ms))
    }

    /// The deceleration every transition uses: quick to start, gentle to
    /// land (a cubic ease-out). Maps `0..=1` onto `0..=1`; a value outside
    /// is clamped and a non-finite one lands on the end state.
    #[must_use]
    pub fn ease_out(t: f64) -> f64 {
        if !t.is_finite() {
            return 1.;
        }
        let rest = 1. - t.clamp(0., 1.);
        1. - rest * rest * rest
    }

    /// The eased progress of a transition of `ms` that started `elapsed`
    /// seconds ago. Reduced motion is the end state at once.
    #[must_use]
    pub fn eased(motion: Motion, elapsed: f64, ms: u16) -> f64 {
        ease_out(motion.progress(elapsed, seconds(ms)))
    }

    /// Where a shimmer sweep is at `time` seconds, in `0..=1`, or `None`
    /// when nothing should move: reduced motion, or a time that is not a
    /// number. The caller passes a time only while something is loading.
    #[must_use]
    pub fn shimmer_phase(motion: Motion, time: f64) -> Option<f32> {
        if motion.reduced || !time.is_finite() {
            return None;
        }
        let period = seconds(SHIMMER_PERIOD_MS);
        #[allow(clippy::cast_possible_truncation)] // A fraction in 0..=1.
        let phase = (time.rem_euclid(period) / period) as f32;
        Some(phase.clamp(0., 1.))
    }

    /// egui's animated bool, eased, over a token's duration under `motion`.
    /// Reduced motion returns the end value at once. egui asks for the next
    /// frame only while the value is between its ends.
    #[must_use]
    pub fn animate(ctx: &egui::Context, id: egui::Id, on: bool, motion: Motion, ms: u16) -> f32 {
        #[allow(clippy::cast_possible_truncation)] // Well under a second.
        let seconds = duration(motion, ms) as f32;
        ctx.animate_bool_with_time_and_easing(id, on, seconds, egui::emath::easing::cubic_out)
    }

    /// Align egui's built-in widget animations (such as `ScrollArea` bars)
    /// with `motion` so reduced motion settles immediately without repaints.
    pub fn apply_style(ctx: &egui::Context, motion: Motion) {
        let want = if motion.reduced { 0. } else { 1. / 12. };
        if (ctx.global_style().animation_time - want).abs() > f32::EPSILON {
            ctx.all_styles_mut(|style| style.animation_time = want);
        }
    }
}

/// The type scale: IBM Plex Sans in two weights, and Plex Mono.
///
/// The sizes below are the raw scale. A screen names a step of the
/// hierarchy instead: [`HEADING`] > [`TITLE`] > [`SECTION`] > [`LABEL`]
/// and [`BODY`] > [`HELP`], with [`MONO`] beside body for addresses and
/// values. Each step fixes its size, face, line height and ink, so two
/// screens that say "section" look the same. The helpers [`heading`],
/// [`title`], [`section`], [`label`], [`body`], [`help`] and [`mono`] give
/// the one-line form; [`TypeStyle::paragraph`] adds the step's line
/// height for text that wraps.
pub mod text {
    use super::{Color32, DARK, FontFamily, FontId, RichText};

    pub const XS: f32 = 11.;
    pub const SM: f32 = 12.;
    /// Body text, and egui's own widgets.
    pub const BASE: f32 = 13.;
    pub const MD: f32 = 14.;
    pub const LG: f32 = 16.;
    /// A window's or a dialog's title.
    pub const XL: f32 = 18.;
    pub const XXL: f32 = 22.;

    pub(crate) const SEMIBOLD: &str = "IBM Plex Sans SemiBold";

    /// Which of the three faces a step is set in.
    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    pub enum Face {
        Regular,
        SemiBold,
        Mono,
    }

    /// One step of the type hierarchy.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct TypeStyle {
        /// In points.
        pub size: f32,
        pub face: Face,
        /// The distance between two lines of wrapped text, in points, on
        /// the 2-point grid.
        pub line_height: f32,
        pub color: Color32,
    }

    /// A window's or a dialog's title.
    pub const HEADING: TypeStyle = TypeStyle {
        size: XL,
        face: Face::SemiBold,
        line_height: 24.,
        color: DARK.strong,
    };
    /// A page, or a section that fills a window.
    pub const TITLE: TypeStyle = TypeStyle {
        size: LG,
        face: Face::SemiBold,
        line_height: 22.,
        color: DARK.strong,
    };
    /// A group of controls inside a page.
    pub const SECTION: TypeStyle = TypeStyle {
        size: MD,
        face: Face::SemiBold,
        line_height: 20.,
        color: DARK.strong,
    };
    /// The name of a row, a field or a group.
    pub const LABEL: TypeStyle = TypeStyle {
        size: BASE,
        face: Face::SemiBold,
        line_height: 18.,
        color: DARK.text,
    };
    /// Running text.
    pub const BODY: TypeStyle = TypeStyle {
        size: BASE,
        face: Face::Regular,
        line_height: 18.,
        color: DARK.text,
    };
    /// A quiet line under a control.
    pub const HELP: TypeStyle = TypeStyle {
        size: SM,
        face: Face::Regular,
        line_height: 16.,
        color: DARK.muted,
    };
    /// An address, a value, a hash.
    pub const MONO: TypeStyle = TypeStyle {
        size: SM,
        face: Face::Mono,
        line_height: 16.,
        color: DARK.text,
    };

    /// The hierarchy from loudest to quietest. Mono sits beside it.
    pub const HIERARCHY: [TypeStyle; 6] = [HEADING, TITLE, SECTION, LABEL, BODY, HELP];

    impl TypeStyle {
        #[must_use]
        pub fn font(self) -> FontId {
            match self.face {
                Face::Regular => regular(self.size),
                Face::SemiBold => semibold(self.size),
                Face::Mono => FontId::monospace(self.size),
            }
        }

        /// One line in this step: its font and its ink. The row keeps the
        /// font's own height, so a step dropped into a row of controls
        /// does not move it.
        #[must_use]
        pub fn rich(self, text: impl Into<String>) -> RichText {
            RichText::new(text).font(self.font()).color(self.color)
        }

        /// Text that wraps, at this step's line height.
        #[must_use]
        pub fn paragraph(self, text: impl Into<String>) -> RichText {
            self.rich(text).line_height(Some(self.line_height))
        }
    }

    #[must_use]
    pub fn regular(size: f32) -> FontId {
        FontId::proportional(size)
    }

    /// The emphasis weight: titles, row names and button text.
    #[must_use]
    pub fn semibold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
    }

    /// The title of a window or a dialog: [`HEADING`].
    #[must_use]
    pub fn heading(text: impl Into<String>) -> RichText {
        HEADING.rich(text)
    }

    /// The title of a page or a section inside a window: [`TITLE`].
    #[must_use]
    pub fn title(text: impl Into<String>) -> RichText {
        TITLE.rich(text)
    }

    /// A group of controls inside a page: [`SECTION`].
    #[must_use]
    pub fn section(text: impl Into<String>) -> RichText {
        SECTION.rich(text)
    }

    /// The name of a row, a field or a group: [`LABEL`].
    #[must_use]
    pub fn label(text: impl Into<String>) -> RichText {
        LABEL.rich(text)
    }

    /// Running text: [`BODY`].
    #[must_use]
    pub fn body(text: impl Into<String>) -> RichText {
        BODY.rich(text)
    }

    /// One quiet line under a control: [`HELP`].
    #[must_use]
    pub fn help(text: impl Into<String>) -> RichText {
        HELP.rich(text)
    }

    /// An address, a value, a hash: [`MONO`].
    #[must_use]
    pub fn mono(text: impl Into<String>) -> RichText {
        MONO.rich(text)
    }
}

/// What a surface says before it is read: a chip, a toast, a dialog's icon.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Tone {
    /// A healthy reading: present, but not asking for attention.
    #[default]
    Neutral,
    /// A state the user chose, or the thing to do next.
    Accent,
    Success,
    Warning,
    Danger,
}

/// Every colour the desktop draws. The app has one theme, dark; a light
/// one is another constant of this type and a second `Visuals`.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Text fields, wells, the space around the game picture.
    pub sunken: Color32,
    /// The window itself: menu bar, toolbar, status bar, panels.
    pub panel: Color32,
    /// What floats over the window: dialogs, menus, cards.
    pub surface: Color32,
    /// Every other row of a table drawn on the panel.
    pub stripe: Color32,
    /// A control at rest.
    pub raised: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    /// Separators.
    pub border_subtle: Color32,
    /// The outline of a control or a floating surface.
    pub border: Color32,
    pub border_strong: Color32,

    pub text: Color32,
    /// Secondary text. 4.5:1 on every surface above.
    pub muted: Color32,
    pub strong: Color32,

    /// The fill of the action a surface leads with. White text is 4.5:1
    /// on all three.
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_pressed: Color32,
    pub on_accent: Color32,
    /// Accent as text or as a mark on a dark surface.
    pub accent_text: Color32,
    /// A selected row, a toggled command.
    pub accent_subtle: Color32,

    pub danger: Color32,
    pub danger_hover: Color32,
    pub danger_pressed: Color32,
    pub danger_text: Color32,
    pub danger_subtle: Color32,
    pub warning_text: Color32,
    pub warning_subtle: Color32,
    pub success_text: Color32,
    pub success_subtle: Color32,

    /// How well a game runs, best first: perfect, playable, in-game,
    /// intro, loads, nothing. Each is 4.5:1 as text on the surfaces a
    /// badge is drawn on, and never the only signal: the meter's bars say
    /// the same (frontend.md, "The compatibility badge").
    pub compat: [Color32; 6],
    /// One colour per system, for a generated cover and the mark beside a
    /// system's name: Mega Drive, Mega CD, 32X, Master System, Game Gear,
    /// SG-1000.
    pub system: [Color32; 6],

    /// The keyboard and controller focus ring. 3:1 against every fill a
    /// control can have, the accent included.
    pub focus: Color32,
    /// The focus colour, translucent, for the halo around the ring.
    /// Decoration only: the ring itself carries the 3:1.
    pub focus_halo: Color32,
    /// Behind a dialog.
    pub backdrop: Color32,
}

#[allow(clippy::cast_possible_truncation)] // Each shift leaves one byte.
const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Palette = Palette {
    sunken: rgb(0x0c_0e12),
    panel: rgb(0x14_171c),
    surface: rgb(0x1b_1f26),
    stripe: rgb(0x18_1b21),
    raised: rgb(0x26_2b34),
    hover: rgb(0x2f_3541),
    pressed: rgb(0x39_404e),
    border_subtle: rgb(0x2a_2f39),
    border: rgb(0x3b_4352),
    border_strong: rgb(0x67_7388),

    text: rgb(0xe4_e7ec),
    muted: rgb(0xa4_acb9),
    strong: Color32::WHITE,

    accent: rgb(0x2c_68d8),
    accent_hover: rgb(0x32_71e6),
    accent_pressed: rgb(0x24_59c2),
    on_accent: Color32::WHITE,
    accent_text: rgb(0x8d_c0ff),
    accent_subtle: rgb(0x1b_3458),

    danger: rgb(0xc9_3c3c),
    danger_hover: rgb(0xcf_4141),
    danger_pressed: rgb(0xb3_3333),
    danger_text: rgb(0xff_8f8f),
    danger_subtle: rgb(0x3d_1c20),
    warning_text: rgb(0xf5_b83d),
    warning_subtle: rgb(0x3a_2e14),
    success_text: rgb(0x62_d58a),
    success_subtle: rgb(0x16_3324),

    compat: [
        rgb(0x62_d58a),
        rgb(0xa9_d65c),
        rgb(0xf5_b83d),
        rgb(0xf5_9b4c),
        rgb(0xf6_876f),
        rgb(0xff_8f8f),
    ],
    system: [
        rgb(0x4f_8df7),
        rgb(0x2f_b5a8),
        rgb(0xf2_a33a),
        rgb(0xe5_534b),
        rgb(0x9b_7bf0),
        rgb(0x8a_97ad),
    ],

    focus: rgb(0xc6_e0ff),
    // 0xc6e0ff at 30 %, premultiplied.
    focus_halo: Color32::from_rgba_premultiplied(0x3b, 0x43, 0x4c, 0x4c),
    backdrop: Color32::from_black_alpha(150),
};

impl Palette {
    /// A tone's text colour and the tinted fill it sits on.
    #[must_use]
    pub const fn tone(&self, tone: Tone) -> (Color32, Color32) {
        match tone {
            Tone::Neutral => (self.muted, self.raised),
            Tone::Accent => (self.accent_text, self.accent_subtle),
            Tone::Success => (self.success_text, self.success_subtle),
            Tone::Warning => (self.warning_text, self.warning_subtle),
            Tone::Danger => (self.danger_text, self.danger_subtle),
        }
    }
}

/// Shadows under what floats, one per [`Elevation`] above flat.
pub mod shadow {
    use super::{Color32, Shadow};

    /// Cards and grouped content resting on a panel: a short, soft drop
    /// that separates them without a hard outline.
    pub const RAISED: Shadow = Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(80),
    };

    /// Menus, toasts and tooltips.
    pub const POPUP: Shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    /// Dialogs.
    pub const MODAL: Shadow = Shadow {
        offset: [0, 16],
        blur: 40,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
}

/// Fonts, palette and text styles for a context. The bridge calls this
/// once; a test that builds its own context calls it too.
pub fn install(ctx: &egui::Context) {
    crate::install_fonts(ctx);
    ctx.set_visuals_of(egui::Theme::Dark, crate::theme::visuals());
    ctx.all_styles_mut(|style| {
        style
            .text_styles
            .insert(egui::TextStyle::Heading, text::semibold(text::XL));
        style
            .text_styles
            .insert(egui::TextStyle::Small, text::regular(text::XS));
    });
}

/// Roomier controls for a dialog or a settings page: egui's own buttons,
/// menus and check boxes at [`size::CONTROL`], and a wider gap between
/// rows. A dense view (the debugger, a table) keeps egui's spacing.
pub fn comfortable(ui: &mut Ui) {
    let spacing = ui.spacing_mut();
    spacing.interact_size.y = size::CONTROL;
    spacing.button_padding = vec2(space::LG, space::SM);
    spacing.item_spacing = vec2(space::MD, space::SM);
    spacing.icon_width = 16.;
    spacing.icon_width_inner = 9.;
}

/// The ring on whatever has the keyboard or the controller. Drawn inside
/// the widget, where a scroll area or a neighbour cannot clip it.
pub fn focus_ring(ui: &Ui, response: &Response) {
    if response.has_focus() {
        focus_ring_at(ui, response.rect, radius::MD);
    }
}

/// [`focus_ring_at`], when `response` has the focus.
pub(crate) fn focus_ring_at_if(ui: &Ui, response: &Response, rect: egui::Rect, radius: u8) {
    if response.has_focus() {
        focus_ring_at(ui, rect, radius);
    }
}

/// The focus ring around a shape that is not a widget's whole rectangle:
/// a crisp ring in [`Palette::focus`] inside the shape, where nothing can
/// clip it, and a soft [`Palette::focus_halo`] just outside it that lifts
/// the control off its neighbours. A clipped halo loses nothing: the ring
/// alone meets WCAG 2.2 §1.4.11 on every fill.
pub fn focus_ring_at(ui: &Ui, rect: egui::Rect, radius: u8) {
    let painter = ui.painter();
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(stroke::FOCUS_HALO, DARK.focus_halo),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(stroke::FOCUS, DARK.focus),
        StrokeKind::Inside,
    );
}

/// A slider at its own height, whatever the row's: egui sizes the handle
/// from the row, and a [`comfortable`] row would make it a ball. The part
/// already travelled is filled with the accent.
pub fn slider(ui: &mut Ui, slider: egui::Slider<'_>) -> Response {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = 20.;
        spacing.slider_width = 180.;
        spacing.slider_rail_height = 6.;
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = DARK.accent;
        visuals.slider_trailing_fill = true;
        ui.add(slider)
    })
    .inner
}

/// A hairline between groups, with the same gap above and below.
pub fn divider(ui: &mut Ui, gap: f32) {
    ui.add_space(gap);
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), stroke::HAIRLINE),
        egui::Sense::hover(),
    );
    ui.painter()
        .hline(rect.x_range(), rect.center().y, hairline());
    ui.add_space(gap);
}

#[must_use]
pub const fn hairline() -> Stroke {
    Stroke {
        width: stroke::HAIRLINE,
        color: DARK.border_subtle,
    }
}

/// A group of related content on a panel or in a dialog: an
/// [`Elevation::Raised`] surface.
pub fn card() -> Frame {
    Elevation::Raised.frame().inner_margin(Margin::same(12))
}

/// A transient message over the game or the library. It is drawn over a
/// picture of any brightness, so it brings its own surface.
pub fn toast(tone: Tone) -> Frame {
    let border = match tone {
        Tone::Neutral => DARK.border,
        tone => DARK.tone(tone).0,
    };
    Elevation::Floating
        .frame()
        .fill(Elevation::Floating.fill(&DARK).gamma_multiply(0.96))
        .stroke(Stroke::new(stroke::HAIRLINE, border))
        .inner_margin(Margin::symmetric(12, 8))
}

/// The frame of a dialog or a window that owns the foreground: an
/// [`Elevation::Overlay`] surface.
pub fn dialog_frame() -> Frame {
    Elevation::Overlay.frame().inner_margin(Margin::same(20))
}

/// The frame of a bar along a window edge: the toolbar and the status bar.
pub fn bar(ui: &Ui) -> Frame {
    Frame::side_top_panel(ui.style()).inner_margin(Margin::symmetric(8, 4))
}

#[cfg(test)]
mod tests {
    use super::{motion, text};
    use crate::motion::Motion;

    /// Every named duration is instant under reduced motion, and the
    /// shimmer never runs; under full motion they keep their length.
    #[test]
    fn motion_tokens_collapse_with_reduced_motion() {
        for ms in [
            motion::HOVER_LIFT_MS,
            motion::FADE_MS,
            motion::SHIMMER_PERIOD_MS,
        ] {
            assert!(motion::duration(Motion::REDUCED, ms).abs() < f64::EPSILON);
            assert!((motion::eased(Motion::REDUCED, 0., ms) - 1.).abs() < f64::EPSILON);
            assert!((motion::duration(Motion::FULL, ms) - motion::seconds(ms)).abs() < 1e-12);
            assert!(motion::eased(Motion::FULL, 0., ms).abs() < f64::EPSILON);
            let half = motion::seconds(ms) / 2.;
            let mid = motion::eased(Motion::FULL, half, ms);
            // An ease-out is past the midpoint at half time.
            assert!(mid > 0.5 && mid < 1., "{ms}: {mid}");
            assert!((motion::eased(Motion::FULL, 2. * half, ms) - 1.).abs() < f64::EPSILON);
        }
        for time in [0., 0.4, 1.2, 17.9] {
            assert_eq!(motion::shimmer_phase(Motion::REDUCED, time), None);
            let phase = motion::shimmer_phase(Motion::FULL, time).unwrap();
            assert!((0. ..=1.).contains(&phase), "{time}: {phase}");
        }
        assert_eq!(motion::shimmer_phase(Motion::FULL, f64::NAN), None);
        const {
            assert!(motion::HOVER_LIFT_MS < motion::FADE_MS);
            assert!(motion::FADE_MS < motion::SHIMMER_PERIOD_MS);
        }
    }

    #[test]
    fn ease_out_is_monotonic_and_bounded() {
        let mut last = motion::ease_out(0.);
        assert!(last.abs() < f64::EPSILON);
        for step in 1..=100_u8 {
            let value = motion::ease_out(f64::from(step) / 100.);
            assert!((last..=1.).contains(&value), "{step}: {value}");
            last = value;
        }
        assert!((last - 1.).abs() < f64::EPSILON);
        assert!(motion::ease_out(-1.).abs() < f64::EPSILON);
        assert!((motion::ease_out(2.) - 1.).abs() < f64::EPSILON);
        assert!((motion::ease_out(f64::NAN) - 1.).abs() < f64::EPSILON);
    }

    /// The helpers are their steps, and the four that predate the
    /// hierarchy draw exactly as they did, so no call site moves.
    #[test]
    fn type_helpers_follow_the_hierarchy() {
        use super::{DARK, RichText};
        let cases = [
            (text::heading("x"), text::HEADING),
            (text::title("x"), text::TITLE),
            (text::section("x"), text::SECTION),
            (text::label("x"), text::LABEL),
            (text::body("x"), text::BODY),
            (text::help("x"), text::HELP),
            (text::mono("x"), text::MONO),
        ];
        for (rich, step) in cases {
            assert_eq!(rich, step.rich("x"), "{step:?}");
        }
        let before = |size: f32, font: fn(f32) -> egui::FontId, color: egui::Color32| {
            RichText::new("x").font(font(size)).color(color)
        };
        assert_eq!(
            text::heading("x"),
            before(text::XL, text::semibold, DARK.strong)
        );
        assert_eq!(
            text::title("x"),
            before(text::LG, text::semibold, DARK.strong)
        );
        assert_eq!(
            text::label("x"),
            before(text::BASE, text::semibold, DARK.text)
        );
        assert_eq!(text::help("x"), before(text::SM, text::regular, DARK.muted));
    }
}
