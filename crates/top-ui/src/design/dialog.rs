// SPDX-License-Identifier: MPL-2.0
use egui::{Align, Context, Id, Label, Layout, Modal, Sense, Ui, vec2};

use super::{DARK, Tone, comfortable, dialog_frame, size, space, text};

/// egui's modal in the dialog frame, over the backdrop, with no entrance
/// fade: the keyboard lands on controls that are already drawn. A window
/// with its own layout (settings, the slot picker) starts from this; a
/// message with buttons is a [`Dialog`].
#[must_use]
pub fn modal(id: Id) -> Modal {
    Modal::new(id)
        .area(Modal::default_area(id).fade_in(false))
        .frame(dialog_frame())
        .backdrop_color(DARK.backdrop)
}

/// A message that owns the foreground: a title, a body, and a row of
/// buttons that ends, at the right, with the action it leads with.
///
/// ```ignore
/// let shown = Dialog::new(id, "Replace slot 3?")
///     .tone(Tone::Warning)
///     .show(
///         ui.ctx(),
///         |ui| ui.label("The save in this slot will be lost."),
///         |ui| {
///             // Right to left: the first button is the one at the edge.
///             Dialog::focus_first(ui);
///             let replace = ui.add(Button::danger("Replace")).clicked();
///             let cancel = ui.add(Button::secondary("Cancel")).clicked();
///             (replace, cancel)
///         },
///     );
/// if shown.should_close { /* Escape or a click outside */ }
/// ```
///
/// The dialog node is egui's own, named by the title and marked modal.
#[must_use = "draw it with `show`"]
pub struct Dialog<'a> {
    id: Id,
    title: &'a str,
    tone: Option<Tone>,
    description: Option<&'a str>,
    width: f32,
}

pub struct DialogResponse<B, A> {
    pub body: B,
    pub actions: A,
    /// Escape, or a click on the backdrop.
    pub should_close: bool,
}

impl<'a> Dialog<'a> {
    pub const fn new(id: Id, title: &'a str) -> Self {
        Self {
            id,
            title,
            tone: None,
            description: None,
            width: size::DIALOG,
        }
    }

    /// Show the tone's icon beside the title.
    pub const fn tone(mut self, tone: Tone) -> Self {
        self.tone = Some(tone);
        self
    }

    /// The dialog's accessible description: what a screen reader says
    /// after the title.
    pub const fn description(mut self, description: &'a str) -> Self {
        self.description = Some(description);
        self
    }

    /// The reading measure, in points. The window can make it narrower.
    pub const fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Give the keyboard to the next widget, if nothing has it. Asked for
    /// before the widget is laid out, so its focus ring is drawn in this
    /// pass.
    pub fn focus_first(ui: &Ui) {
        let first = ui.next_auto_id();
        if ui.memory(|memory| memory.focused().is_none()) {
            ui.memory_mut(|memory| memory.request_focus(first));
        }
    }

    /// `body` draws under the title; `actions` draws the buttons, in a row
    /// laid out from the right edge that wraps in a narrow window.
    pub fn show<B, A>(
        self,
        ctx: &Context,
        body: impl FnOnce(&mut Ui) -> B,
        actions: impl FnOnce(&mut Ui) -> A,
    ) -> DialogResponse<B, A> {
        let Self {
            id,
            title,
            tone,
            description,
            width,
        } = self;
        let shown = modal(id).show(ctx, |ui| {
            ctx.accesskit_node_builder(id, |node| {
                node.set_label(title);
                node.set_modal();
                if let Some(description) = description {
                    node.set_description(description);
                }
            });
            let frame = dialog_frame().total_margin().sum().x;
            let room = ctx.content_rect().width() - frame - 2. * space::XL;
            ui.set_width(width.min(room).max(0.));
            comfortable(ui);
            let content = |ui: &mut Ui| {
                ui.add(Label::new(text::heading(title)).wrap());
                ui.add_space(space::XXS);
                body(ui)
            };
            let body = if let Some(tone) = tone {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = space::LG;
                    badge(ui, tone);
                    ui.vertical(content).inner
                })
                .inner
            } else {
                content(ui)
            };
            ui.add_space(space::XL);
            // From the right edge, and onto further lines when the window
            // is too narrow for one: the buttons keep the order they are
            // added in, for the eye, for Tab and for a screen reader.
            let row = Layout::right_to_left(Align::Center).with_main_wrap(true);
            // One row's height to start from, as `horizontal_wrapped` does:
            // a wrapping layout would otherwise take all the room below.
            let line = vec2(ui.available_width(), size::CONTROL);
            let actions = ui.allocate_ui_with_layout(line, row, actions).inner;
            (body, actions)
        });
        let should_close = shown.should_close();
        let (body, actions) = shown.inner;
        DialogResponse {
            body,
            actions,
            should_close,
        }
    }
}

/// The tone's mark beside the title. Each tone has its own shape, so the
/// colour is not the only thing that tells a warning from a notice.
fn badge(ui: &mut Ui, tone: Tone) {
    const SLOT: f32 = 28.;
    const GLYPH: f32 = 24.;
    let (rect, _) = ui.allocate_exact_size(vec2(SLOT, SLOT), Sense::hover());
    // Bootstrap Icons: info-circle-fill, check-circle-fill,
    // exclamation-triangle-fill, x-octagon-fill.
    let mark = match tone {
        Tone::Neutral | Tone::Accent => '\u{f430}',
        Tone::Success => '\u{f26a}',
        Tone::Warning => '\u{f33a}',
        Tone::Danger => '\u{f626}',
    };
    let ink = match tone {
        Tone::Neutral => DARK.muted,
        tone => DARK.tone(tone).0,
    };
    let painter = ui.painter();
    let galley = painter.layout_no_wrap(mark.to_string(), crate::icon_font(GLYPH), ink);
    // Centre the ink, not the line box.
    let at = rect.center() - galley.mesh_bounds.center().to_vec2();
    painter.galley(at, galley, ink);
}
