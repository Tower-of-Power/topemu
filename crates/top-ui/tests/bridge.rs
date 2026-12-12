// SPDX-License-Identifier: MPL-2.0
//! The device contract of `top-ui`, away from the journey's happy path:
//! pixels and scale, a composition abandoned between two fields, the window
//! losing focus, and a list that keeps the keyboard.
use top_ui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId, TreeUpdate};
use top_ui::{
    Key, ListFocus, Modifiers, PointerButton, ScrollUnit, TextInput, UiBridge, UiEvent, UiInput,
};

#[derive(Default)]
struct Page {
    name: String,
    secret: String,
    focus: ListFocus<u16>,
    open: bool,
    s_held: bool,
    /// The size egui lays out in, in whole points.
    points: [u32; 2],
}

impl Page {
    fn draw(&mut self, ui: &mut egui::Ui) {
        self.s_held = ui.input(|i| i.key_down(Key::S));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = |v: f32| v.round() as u32;
        let size = ui.ctx().content_rect().size();
        self.points = [whole(size.x), whole(size.y)];
        let label = ui.label("Name");
        ui.text_edit_singleline(&mut self.name)
            .labelled_by(label.id);
        let label = ui.label("Secret");
        ui.add(egui::TextEdit::singleline(&mut self.secret).password(true))
            .labelled_by(label.id);
        let rows: Vec<u16> = (0..120).collect();
        self.focus.show(
            ui,
            egui::ScrollArea::vertical().max_height(90.),
            &rows,
            20.,
            |ui, &k| {
                let row = ui.add_sized([100., 20.], egui::Button::new(format!("Row {k}")));
                self.open |= row.clicked();
                row
            },
        );
        if self.open {
            let modal = egui::Modal::new(egui::Id::unique("dialog"))
                .show(ui.ctx(), |ui| ui.button("Close").clicked());
            self.open = !(modal.inner || modal.should_close());
        }
    }
}

struct State {
    tree: TreeUpdate,
    text_input: Option<TextInput>,
    clipboard: Option<String>,
    pixels_per_point: f32,
}

impl State {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        let labelled = |n: &Node| {
            self.tree
                .nodes
                .iter()
                .any(|(id, label)| n.labelled_by().contains(id) && label.value() == Some(name))
        };
        let node = self
            .tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == role && (n.label() == Some(name) || labelled(n)))?;
        Some((node.0, &node.1))
    }
    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name)
            .unwrap_or_else(|| panic!("missing {role:?} {name:?}"))
    }
    fn focused(&self) -> Option<&str> {
        let node = self
            .tree
            .nodes
            .iter()
            .find(|(id, _)| *id == self.tree.focus);
        node.and_then(|(_, n)| n.label())
    }
    fn action(&self, role: Role, name: &str, action: Action) -> UiEvent {
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: self.node(role, name).0,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
    /// A point just inside the node's far corner, in physical pixels: the
    /// tree's root carries the scale. Read as points it would miss the node.
    #[allow(clippy::cast_possible_truncation)]
    fn inside(&self, role: Role, name: &str) -> [f32; 2] {
        let bounds = self.node(role, name).1.bounds().unwrap();
        let scale = f64::from(self.pixels_per_point);
        [bounds.x1 - 4., bounds.y1 - 4.].map(|v| (v * scale) as f32)
    }
}

struct Script {
    bridge: UiBridge,
    page: Page,
    tick: u32,
    scale: f32,
    points: [f32; 2],
    focused: bool,
}

impl Script {
    fn new(scale: f32) -> Self {
        Self {
            bridge: UiBridge::default(),
            page: Page::default(),
            tick: 0,
            scale,
            points: [320., 180.],
            focused: true,
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn frame(&mut self, events: impl IntoIterator<Item = UiEvent>) -> State {
        self.tick += 1;
        let input = UiInput {
            size: self.points.map(|v| (v * self.scale) as u32),
            scale: self.scale,
            time: f64::from(self.tick) / 60.,
            focused: self.focused,
        };
        let mut out = self.bridge.run(input, events, |ui| self.page.draw(ui));
        // No painter in these tests: the journey draws.
        out.textures.set.clear();
        out.textures.free.clear();
        State {
            tree: out.accessibility.unwrap(),
            text_input: out.text_input,
            clipboard: out.clipboard,
            pixels_per_point: out.pixels_per_point,
        }
    }
    /// Runs frames until egui's smoothed scrolling has come to rest.
    fn settle(&mut self) -> Vec<u16> {
        let mut last = rows(&self.frame([]));
        let mut still = 0;
        while still < 5 {
            let now = rows(&self.frame([]));
            still = if now == last { still + 1 } else { 0 };
            last = now;
            assert!(self.tick < 2000, "scrolling never settled");
        }
        last
    }
    fn click(&mut self, pos: [f32; 2]) -> State {
        self.frame([UiEvent::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame([UiEvent::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame([])
    }
}

fn key(key: Key, modifiers: Modifiers) -> [UiEvent; 2] {
    [true, false].map(|pressed| UiEvent::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    })
}

fn preedit(text: &str) -> UiEvent {
    UiEvent::Preedit {
        text: text.into(),
        active_range_chars: None,
    }
}

/// The same page at three scales: the shell speaks pixels and gets pixels.
#[test]
fn positions_are_physical_pixels_at_every_scale() {
    let mut carets = Vec::new();
    for scale in [1., 1.5, 2.] {
        let mut s = Script::new(scale);
        let first = s.frame([]);
        assert_eq!(s.page.points, [320, 180], "scale {scale}");
        assert!((first.pixels_per_point - scale).abs() < f32::EPSILON);
        // A click at the pixel the tree reports lands in the field.
        let pos = first.inside(Role::TextInput, "Name");
        let clicked = s.click(pos);
        assert_eq!(clicked.tree.focus, clicked.node(Role::TextInput, "Name").0);
        let typed = s.frame([UiEvent::Text("abc".into())]);
        carets.push(typed.text_input.unwrap().caret);
    }

    for (caret, scale) in carets.iter().zip([1., 1.5, 2.]) {
        let scaled = |v: u32| (f64::from(v) * scale).round();
        // Two pixels: the caret is rounded once at each scale, and egui
        // snaps the layout to the pixel grid of each.
        let near = |a: u32, b: u32| (f64::from(a) - scaled(b)).abs() <= 2.;
        let one = carets[0];
        assert!(near(caret.x, one.x) && near(caret.y, one.y), "{caret:?}");
        assert!(
            near(caret.height, one.height) && near(caret.width, one.width),
            "{caret:?}"
        );
    }
    assert!(carets[0].x > 20 && carets[0].height >= 12);
}

#[test]
fn a_caret_outside_the_surface_is_clipped_to_it() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
    let whole = s.frame([]).text_input.unwrap().caret;
    assert!(whole.y < 30 && whole.y + whole.height > 30, "{whole:?}");
    // The window shrinks until the caret's line is cut.
    s.points = [320., 30.];
    let cut = s.frame([]).text_input.unwrap().caret;
    assert_eq!((cut.y, cut.y + cut.height), (whole.y, 30));
    // A field wholly outside the surface has no caret to show: text input stops.
    s.points = [4., 4.];
    assert_eq!(s.frame([]).text_input, None);
}

#[test]
fn the_interface_scale_has_no_hidden_shortcut() {
    let mut s = Script::new(1.5);
    s.frame([]);
    for k in [Key::Plus, Key::Equals, Key::Minus] {
        s.frame(key(k, Modifiers::COMMAND));
        let after = s.frame([]);
        assert!((after.pixels_per_point - 1.5).abs() < f32::EPSILON, "{k:?}");
        assert_eq!(s.page.points, [320, 180]);
    }
}

/// Tab and an accessibility action move the focus without egui asking for
/// the composition to end. The device must still be told.
#[test]
fn a_composition_left_behind_is_reset_on_the_next_field() {
    for by_tab in [true, false] {
        let mut s = Script::new(1.);
        let first = s.frame([]);
        let start = s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
        assert_eq!(
            start.text_input.map(|t| (t.reset, t.secret)),
            Some((true, false))
        );
        let open = s.frame([preedit("x")]);
        assert_eq!(open.text_input.map(|t| t.reset), Some(false));
        let moved = if by_tab {
            // Tab leaves one frame with no field: text input stops, then starts.
            assert_eq!(s.frame(key(Key::Tab, Modifiers::NONE)).text_input, None);
            s.frame([])
        } else {
            s.frame([open.action(Role::PasswordInput, "Secret", Action::Focus)])
        };
        assert_eq!(
            moved.tree.focus,
            moved.node(Role::PasswordInput, "Secret").0
        );
        // Still on, in another field, hidden: discard what the device holds.
        assert_eq!(
            moved.text_input.map(|t| (t.reset, t.secret)),
            Some((true, true)),
            "by_tab {by_tab}"
        );
        assert!(moved.text_input.unwrap().caret.y > open.text_input.unwrap().caret.y);
        // The abandoned preedit stays as typed, and nothing reaches the new field.
        let settled = s.frame([UiEvent::Cancel]);
        assert_eq!(settled.text_input.map(|t| t.reset), Some(false));
        assert_eq!((s.page.name.as_str(), s.page.secret.as_str()), ("x", ""));
    }
}

#[test]
fn moving_the_caret_with_the_pointer_resets_the_composition() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
    let typed = s.frame([UiEvent::Text("abcdef".into()), preedit("x")]);
    assert_eq!(typed.text_input.map(|t| t.reset), Some(false));
    let pos = typed.inside(Role::TextInput, "Name");
    s.frame([UiEvent::PointerMoved(pos)]);
    let pressed = s.frame([UiEvent::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    }]);
    assert_eq!(pressed.text_input.map(|t| t.reset), Some(true));
}

#[test]
fn an_unfocused_window_stops_text_input_and_releases_keys() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    let on = s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
    assert!(on.text_input.is_some());
    s.frame([UiEvent::Key {
        key: Key::S,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    s.frame([]);
    assert!(s.page.s_held);
    // The window loses focus with S down. Its key-up goes elsewhere.
    s.focused = false;
    assert_eq!(s.frame([]).text_input, None);
    s.frame([]);
    assert!(!s.page.s_held);
    s.focused = true;
    let back = s.frame([]);
    // The field is the same, but the device's session is new.
    assert_eq!(back.text_input.map(|t| t.reset), Some(true));
    assert_eq!(s.frame([]).text_input.map(|t| t.reset), Some(false));
    assert!(!s.page.s_held);
}

#[test]
fn cut_takes_the_selection_and_the_last_copy_wins() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
    assert_eq!(s.frame([UiEvent::Paste("abc".into())]).clipboard, None);
    let all = key(Key::A, Modifiers::COMMAND);
    let twice = s.frame(all.into_iter().chain([
        UiEvent::Copy,
        UiEvent::Text("xyz".into()),
        UiEvent::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        },
        UiEvent::Cut,
    ]));
    assert_eq!(twice.clipboard.as_deref(), Some("xyz"));
    assert_eq!(s.page.name, "");
}

/// The rows the tree holds, lowest first.
fn rows(state: &State) -> Vec<u16> {
    let mut rows: Vec<u16> = (0..120)
        .filter(|k| state.find(Role::Button, &format!("Row {k}")).is_some())
        .collect();
    rows.sort_unstable();
    rows
}

#[test]
fn scroll_units() {
    let mut s = Script::new(2.);
    let first = s.frame([]);
    assert_eq!(rows(&first).first(), Some(&0));
    let over = first.inside(Role::Button, "Row 1");
    s.frame([UiEvent::PointerMoved(over)]);
    let scroll = |unit, y| UiEvent::Scroll {
        delta: [0., y],
        unit,
        modifiers: Modifiers::NONE,
    };
    // 150 pixels at scale 2 are 75 points: past three rows of 23, short of four.
    s.frame([scroll(ScrollUnit::Pixel, -150.)]);
    assert_eq!(s.settle().first(), Some(&3));
    s.frame([scroll(ScrollUnit::Pixel, 150.)]);
    assert_eq!(s.settle().first(), Some(&0));
    // A notch moves by a distance `top-ui` chooses, and a page by more.
    s.frame([scroll(ScrollUnit::Line, -1.)]);
    let notch = s.settle()[0];
    assert!((1..4).contains(&notch), "{notch}");
    s.frame([scroll(ScrollUnit::Line, 1.)]);
    assert_eq!(s.settle()[0], 0);
    s.frame([scroll(ScrollUnit::Page, -1.)]);
    let page = s.settle()[0];
    assert!(page > notch && page < 10, "{page}");
}

/// egui takes the focus from a widget it did not lay out. The list keeps it.
#[test]
fn the_focused_row_keeps_the_keyboard_when_scrolled_away() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    let focused = s.frame([first.action(Role::Button, "Row 1", Action::Focus)]);
    s.frame([UiEvent::PointerMoved(focused.inside(Role::Button, "Row 1"))]);
    s.frame([UiEvent::Scroll {
        delta: [0., -920.],
        unit: ScrollUnit::Pixel,
        modifiers: Modifiers::NONE,
    }]);
    s.settle();
    let away = s.frame([]);
    let shown = rows(&away);
    // Row 1 is some forty rows above the viewport, still in the tree, still focused.
    assert!(shown.len() < 10 && shown[1] > 30, "{shown:?}");
    assert_eq!((shown[0], away.focused()), (1, Some("Row 1")));
    let item = away.node(Role::Button, "Row 1").1.bounds().unwrap();
    assert!(item.y1 < 0., "{item:?}");
    assert_eq!(s.page.focus.row(), Some(&1));
    // The next arrow moves from the row that has the focus, and shows it.
    let next = s.frame(key(Key::ArrowDown, Modifiers::NONE));
    assert_eq!(next.focused(), Some("Row 2"));
    let settled = s.frame([]);
    assert_eq!(rows(&settled)[..3], [2, 3, 4]);
    let bounds = settled.node(Role::Button, "Row 2").1.bounds().unwrap();
    assert!(bounds.y0 >= 0. && bounds.y1 <= 180., "{bounds:?}");
}

#[test]
fn page_keys_move_by_a_viewport() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    s.frame([first.action(Role::Button, "Row 0", Action::Focus)]);
    s.frame([]);
    // The viewport is 90 points and a row takes 23: three whole rows.
    assert_eq!(
        s.frame(key(Key::PageDown, Modifiers::NONE)).focused(),
        Some("Row 3")
    );
    assert_eq!(
        s.frame(key(Key::PageDown, Modifiers::NONE)).focused(),
        Some("Row 6")
    );
    assert_eq!(
        s.frame(key(Key::ArrowDown, Modifiers::NONE)).focused(),
        Some("Row 7")
    );
    assert_eq!(
        s.frame(key(Key::PageUp, Modifiers::NONE)).focused(),
        Some("Row 4")
    );
    s.frame(key(Key::PageUp, Modifiers::NONE));
    assert_eq!(
        s.frame(key(Key::PageUp, Modifiers::NONE)).focused(),
        Some("Row 0")
    );
    assert_eq!(
        s.frame(key(Key::End, Modifiers::NONE)).focused(),
        Some("Row 119")
    );
    assert_eq!(
        s.frame(key(Key::PageDown, Modifiers::NONE)).focused(),
        Some("Row 119")
    );
}

/// A dialog closed with Escape, or by its button, gives the keyboard back to
/// the row that opened it. The page asks for nothing.
#[test]
fn the_row_gets_the_keyboard_back_however_the_dialog_closes() {
    for by_escape in [true, false] {
        let mut s = Script::new(1.);
        let first = s.frame([]);
        s.frame([first.action(Role::Button, "Row 3", Action::Focus)]);
        s.frame(key(Key::Enter, Modifiers::NONE));
        // The keyboard is the dialog's from its first frame: an arrow does
        // not move the list under it.
        let open = s.frame(key(Key::ArrowDown, Modifiers::NONE));
        assert!(s.page.open);
        assert_ne!(open.focused(), Some("Row 3"));
        assert_eq!(s.page.focus.row(), Some(&3));
        let inside = s.frame(key(Key::Tab, Modifiers::NONE));
        assert_eq!(inside.focused(), Some("Close"));
        s.frame(key(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(s.page.focus.row(), Some(&3));
        if by_escape {
            s.frame(key(Key::Escape, Modifiers::NONE));
        } else {
            s.frame(key(Key::Enter, Modifiers::NONE));
        }
        assert!(!s.page.open, "by_escape {by_escape}");
        s.frame([]);
        assert_eq!(
            s.frame([]).focused(),
            Some("Row 3"),
            "by_escape {by_escape}"
        );
        let down = s.frame(key(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(down.focused(), Some("Row 4"));
        // It took the keyboard back once. It does not hold on to it.
        s.frame([down.action(Role::TextInput, "Name", Action::Focus)]);
        s.frame([]);
        let left = s.frame([]);
        assert_eq!(left.tree.focus, left.node(Role::TextInput, "Name").0);
    }
}

/// A dialog that the list did not have the keyboard for does not hand it over.
#[test]
fn a_dialog_opened_from_elsewhere_does_not_focus_the_list() {
    let mut s = Script::new(1.);
    let first = s.frame([]);
    s.frame([first.action(Role::TextInput, "Name", Action::Focus)]);
    s.page.open = true;
    s.frame([]);
    s.frame([]);
    s.frame(key(Key::Escape, Modifiers::NONE));
    s.frame([]);
    let closed = s.frame([]);
    assert!(!s.page.open);
    assert!(closed.focused().is_none_or(|name| !name.starts_with("Row")));
}

/// A shell that draws through the bridge has no egui context of its own, so
/// Q39's reset goes through the bridge.
#[test]
fn the_bridge_resets_the_painter_after_a_lost_device() {
    use top_gfx::{
        GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference,
        scenes::Loss,
    };
    let (mut bridge, mut painter, mut page) = (
        UiBridge::default(),
        top_ui::Painter::default(),
        Page::default(),
    );
    let mut backend = Reference::default();
    let surface = SurfaceConfig { size: [320, 180] };
    backend.configure_surface(&surface).unwrap();
    let input = UiInput {
        size: surface.size,
        scale: 1.,
        time: 0.,
        focused: true,
    };
    let mut pass =
        |bridge: &mut UiBridge, painter: &mut top_ui::Painter, backend: &mut Reference| {
            let out = bridge.run(input, [], |ui| page.draw(ui));
            let mut frame = backend.begin_frame().unwrap();
            let (scale, meshes) = (out.pixels_per_point, &out.meshes);
            let result = painter.paint(backend, &mut frame, scale, out.textures, meshes, |msg| {
                panic!("{msg}")
            });
            backend
                .end_frame(frame, PresentRequest { vsync: Vsync::Off })
                .unwrap();
            let mut pixels = vec![0; 320 * 180 * 4];
            backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            result.map(|()| pixels)
        };
    pass(&mut bridge, &mut painter, &mut backend).unwrap();
    let before = pass(&mut bridge, &mut painter, &mut backend).unwrap();
    backend.invalidate(Loss::Device);
    assert!(backend.begin_frame().is_err());
    backend.configure_surface(&surface).unwrap();
    bridge.reset_device(&mut painter);
    let after = pass(&mut bridge, &mut painter, &mut backend).unwrap();
    assert!(before.chunks(4).any(|p| p != [0, 0, 0, 255]));
    assert!(
        before == after,
        "the page after the reset is not the page before"
    );
}

#[test]
fn shell_gets_repaint_and_url_requests() {
    use std::time::Duration;
    use top_ui::OpenUrl;

    let mut bridge = UiBridge::default();
    let mut input = UiInput {
        size: [320, 180],
        scale: 1.,
        time: 0.,
        focused: true,
    };
    for _ in 0..3 {
        bridge.run(input, [], |_| {}).textures.clear();
        input.time += 1. / 60.;
    }
    let idle = bridge.run(input, [], |_| {});
    assert_eq!(idle.repaint_after, Duration::MAX);
    assert!(idle.open_urls.is_empty());

    input.time += 1. / 60.;
    let delay = Duration::from_millis(250);
    let links = [
        OpenUrl::same_tab("https://example.com/one"),
        OpenUrl::new_tab("https://example.com/two"),
    ];
    let mut requested = bridge.run(input, [], |ui| {
        ui.ctx().request_repaint_after(delay);
        for link in &links {
            ui.ctx().open_url(link.clone());
        }
    });
    requested.textures.clear();
    assert!(requested.repaint_after > Duration::ZERO && requested.repaint_after <= delay);
    assert_eq!(requested.open_urls, links);

    input.time += 1. / 60.;
    let mut next = bridge.run(input, [], |ui| ui.ctx().request_repaint());
    next.textures.clear();
    assert_eq!(next.repaint_after, Duration::ZERO);
    assert!(next.open_urls.is_empty());
}
