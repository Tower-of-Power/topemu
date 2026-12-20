// SPDX-License-Identifier: MPL-2.0
//! The desktop's design tokens, and the widgets built on them
//! (frontend.md, "Design tokens").
//!
//! A screen takes its numbers from here: a gap from [`space`], a size from
//! [`text`], a corner from [`radius`], a colour from [`DARK`]. egui's own
//! widgets get the same palette through [`crate::theme::visuals`], so a
//! plain `ui.button` beside a [`Button`] belongs to the same window.
mod button;
mod chip;
mod dialog;
mod menu;
mod meter;
mod toggle;
mod tool;

pub use button::{Button, ButtonKind};
pub use chip::{Chip, LaidChip};
pub use dialog::{Dialog, DialogResponse, modal};
pub use menu::{context_menu, menu_body, menu_indent, menu_style};
pub use meter::Meter;
pub use toggle::Toggle;
pub use tool::ToolButton;

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Frame, Margin, Response, RichText, Shadow, Stroke,
    StrokeKind, Ui, vec2,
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
}

/// Durations, in seconds. A dialog has no entrance: the keyboard lands on
/// controls that are already drawn (Q75).
pub mod motion {
    /// A switch's thumb, a hover fill.
    pub const FAST: f32 = 0.08;
}

/// The type scale: IBM Plex Sans in two weights, and Plex Mono.
pub mod text {
    use super::{DARK, FontFamily, FontId, RichText};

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

    #[must_use]
    pub fn regular(size: f32) -> FontId {
        FontId::proportional(size)
    }

    /// The emphasis weight: titles, row names and button text.
    #[must_use]
    pub fn semibold(size: f32) -> FontId {
        FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
    }

    /// The title of a window or a dialog.
    #[must_use]
    pub fn heading(text: impl Into<String>) -> RichText {
        RichText::new(text).font(semibold(XL)).color(DARK.strong)
    }

    /// The title of a page or a section inside a window.
    #[must_use]
    pub fn title(text: impl Into<String>) -> RichText {
        RichText::new(text).font(semibold(LG)).color(DARK.strong)
    }

    /// The name of a row, a field or a group.
    #[must_use]
    pub fn label(text: impl Into<String>) -> RichText {
        RichText::new(text).font(semibold(BASE)).color(DARK.text)
    }

    /// One quiet line under a control.
    #[must_use]
    pub fn help(text: impl Into<String>) -> RichText {
        RichText::new(text).font(regular(SM)).color(DARK.muted)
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

/// Shadows under what floats.
pub mod shadow {
    use super::{Color32, Shadow};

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

/// The focus ring around a shape that is not a widget's whole rectangle.
pub fn focus_ring_at(ui: &Ui, rect: egui::Rect, radius: u8) {
    ui.painter().rect_stroke(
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

/// A group of related content on a panel or in a dialog.
pub fn card() -> Frame {
    Frame::new()
        .fill(DARK.surface)
        .stroke(Stroke::new(stroke::HAIRLINE, DARK.border_subtle))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::same(12))
}

/// A transient message over the game or the library. It is drawn over a
/// picture of any brightness, so it brings its own surface.
pub fn toast(tone: Tone) -> Frame {
    let border = match tone {
        Tone::Neutral => DARK.border,
        tone => DARK.tone(tone).0,
    };
    Frame::new()
        .fill(DARK.surface.gamma_multiply(0.96))
        .stroke(Stroke::new(stroke::HAIRLINE, border))
        .corner_radius(CornerRadius::same(radius::LG))
        .inner_margin(Margin::symmetric(12, 8))
        .shadow(shadow::POPUP)
}

/// The frame of a dialog or a window that owns the foreground.
pub fn dialog_frame() -> Frame {
    Frame::new()
        .fill(DARK.surface)
        .stroke(Stroke::new(stroke::HAIRLINE, DARK.border))
        .corner_radius(CornerRadius::same(radius::XL))
        .inner_margin(Margin::same(20))
        .shadow(shadow::MODAL)
}

/// The frame of a bar along a window edge: the toolbar and the status bar.
pub fn bar(ui: &Ui) -> Frame {
    Frame::side_top_panel(ui.style()).inner_margin(Margin::symmetric(8, 4))
}
