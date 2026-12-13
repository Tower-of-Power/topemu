// SPDX-License-Identifier: MPL-2.0
use egui::{Align, Frame, InnerResponse, Layout, Popup, Response, ScrollArea, Style, Ui, vec2};

use super::{size, space};

/// The items of a menu and the titles on the menu bar: no frame until one
/// is pointed at or has the keyboard, and [`size::MENU_ITEM`] high, so the
/// bar's titles sit at the toolbar's inset. Give it to `MenuBar::style`,
/// to `MenuConfig::style` for the menus the bar opens, and to
/// [`context_menu`].
pub fn menu_style(style: &mut Style) {
    egui::containers::menu::menu_style(style);
    let spacing = &mut style.spacing;
    spacing.button_padding = vec2(space::MD, space::XS);
    spacing.interact_size.y = size::MENU_ITEM;
    spacing.item_spacing.y = space::XXS;
    spacing.icon_spacing = space::SM;
}

/// The contents of a menu, bound to the room the window has under the
/// menu's top edge. A menu with more items than that scrolls, and its
/// last item is still reachable in a small window. The caller scrolls an
/// item that takes the keyboard into view.
pub fn menu_body<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let frame_bottom = Frame::popup(ui.style()).total_margin().bottom;
    let below = ui.ctx().content_rect().bottom() - ui.cursor().top() - frame_bottom;
    // ScrollArea also caps its height at the space available in its parent.
    // The popup starts with egui's default area size, then reuses its measured
    // size. Give the scroll area the window's available height on every pass.
    ui.set_max_height(below.max(3. * size::MENU_ITEM));
    ScrollArea::vertical().show(ui, add).inner
}

/// A context menu with the menus' style and bound to the window like
/// them. `Response::context_menu` would give it egui's.
pub fn context_menu(
    response: &Response,
    add_contents: impl FnOnce(&mut Ui),
) -> Option<InnerResponse<()>> {
    Popup::context_menu(response)
        .style(menu_style)
        .show(|ui| menu_body(ui, add_contents))
}

/// A check box, a radio button or a line of text inside a menu, moved in
/// to the inset of the items' text. egui pads a button and not a check
/// box, so without this the marks hang to the left of every other item.
/// The control still takes the rest of the row, so a click anywhere on
/// the row reaches it.
pub fn menu_indent<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(space::MD);
        ui.with_layout(Layout::top_down_justified(Align::Min), add)
            .inner
    })
    .inner
}
