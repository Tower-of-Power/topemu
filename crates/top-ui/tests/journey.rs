// SPDX-License-Identifier: MPL-2.0
//! `TOP_UI_DUMP=<dir>` writes each painted frame there as raw RGBA, named
//! `<test>-<tick>-<width>x<height>.rgba`, for a reviewer to look at.
use egui::{
    Id, Key, Modifiers, Role,
    accesskit::{Action, ActionRequest, Node, NodeId, SortDirection, TreeId, TreeUpdate},
};
use sha2::{Digest, Sha256};
use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::game_list::{Compat, Compatibility, DatabaseGame, System, TileSize, ViewMode};
use top_ui::{
    CursorIcon, ListFocus, Painter, ScrollUnit, TextInput, UiBridge, UiEvent, UiInput,
    game_list::{Game, GameId, GameList, GameListCommand, LastPlayed, LibraryStatus},
};

fn title(row: u16) -> String {
    if row.is_multiple_of(3) {
        format!("Café {row}")
    } else {
        format!("Game {row}")
    }
}

#[derive(Default)]
struct Page {
    filter: String,
    focus: ListFocus<u16>,
    editing: Option<u16>,
    value: String,
    saved: Vec<(u16, String)>,
}

impl Page {
    fn draw(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Filter");
        ui.text_edit_singleline(&mut self.filter)
            .labelled_by(label.id);
        let rows: Vec<_> = (0..120)
            .filter(|&k| title(k).starts_with(&self.filter))
            .collect();
        let mut open = None;
        self.focus.show(
            ui,
            egui::ScrollArea::vertical().max_height(90.),
            &rows,
            20.,
            |ui, &k| {
                let res = ui.add_sized([100., 20.], egui::Button::new(title(k)));
                if res.clicked() {
                    open = Some(k);
                }
                res
            },
        );
        if let Some(k) = open {
            self.editing = Some(k);
        }
        if let Some(k) = self.editing {
            let save = egui::Modal::new(Id::unique("settings"))
                .show(ui.ctx(), |ui| {
                    ui.heading("Settings");
                    let label = ui.label("Value");
                    ui.add(egui::TextEdit::singleline(&mut self.value).desired_width(80.))
                        .labelled_by(label.id);
                    ui.button("Save").clicked()
                })
                .inner;
            if save {
                self.saved.push((k, self.value.clone()));
                // No request for the focus: the list takes it back by itself.
                self.editing = None;
            }
        }
    }
}

struct State {
    tree: TreeUpdate,
    hash: String,
    text_input: Option<TextInput>,
    clipboard: Option<String>,
    cursor: CursorIcon,
}

impl State {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree
            .nodes
            .iter()
            .find(|(_, n)| {
                n.role() == role
                    && (n.label() == Some(name)
                        || self.tree.nodes.iter().any(|(id, label)| {
                            n.labelled_by().contains(id)
                                && (label.value() == Some(name) || label.label() == Some(name))
                        }))
            })
            .map(|(id, node)| (*id, node))
    }

    fn node(&self, role: Role, name: &str) -> (NodeId, &Node) {
        self.find(role, name).unwrap_or_else(|| {
            panic!(
                "missing {role:?} {name:?}: {:?}",
                self.tree
                    .nodes
                    .iter()
                    .map(|(_, n)| (n.role(), n.label(), n.value()))
                    .collect::<Vec<_>>()
            )
        })
    }
    /// The list item around the button of this name, inside a list.
    fn item(&self, name: &str) -> &Node {
        let parent = |id: NodeId| {
            let found = self.tree.nodes.iter();
            let found = found.clone().find(|(_, n)| n.children().contains(&id));
            found.unwrap_or_else(|| panic!("{name} has no list item"))
        };
        let mut item = parent(self.node(Role::Button, name).0);
        while item.1.role() != Role::ListItem {
            assert_eq!(item.1.role(), Role::GenericContainer, "{name}");
            item = parent(item.0);
        }
        assert_eq!(parent(item.0).1.role(), Role::List, "{name}");
        &item.1
    }
    fn action(&self, role: Role, name: &str, action: Action) -> UiEvent {
        let (id, node) = self.node(role, name);
        assert!(node.supports_action(action));
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
    fn check(&self, name: &str, role: Role, label: &str, action: Action, digest: &str) {
        let (id, node) = self.node(role, label);
        assert_eq!(self.tree.focus, id, "{name}");
        assert!(node.supports_action(action), "{name}");
        self.image(name, digest);
    }
}

#[derive(Default)]
struct UiScript {
    bridge: UiBridge,
    painter: Painter,
    backend: Reference,
    tick: u32,
}

impl UiScript {
    fn frame(
        &mut self,
        size: [u32; 2],
        events: impl IntoIterator<Item = UiEvent>,
        draw: impl FnMut(&mut egui::Ui),
    ) -> State {
        self.pass(size, events, true, draw)
    }

    fn pass(
        &mut self,
        size: [u32; 2],
        events: impl IntoIterator<Item = UiEvent>,
        capture: bool,
        draw: impl FnMut(&mut egui::Ui),
    ) -> State {
        let dump = std::env::var("TOP_UI_DUMP").ok();
        self.tick += 1;
        let input = UiInput {
            size,
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let out = self.bridge.run(input, events, draw);
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size })
                .unwrap();
        }
        let mut frame = self.backend.begin_frame().unwrap();
        self.painter
            .paint(
                &mut self.backend,
                &mut frame,
                out.pixels_per_point,
                out.textures,
                if capture { &out.meshes } else { &[] },
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(frame, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut hash = String::new();
        if capture {
            let mut pixels = vec![0; (size[0] * size[1] * 4) as usize];
            self.backend
                .read_back(ReadTarget::Composed, &mut pixels)
                .unwrap();
            if let Some(dir) = dump {
                let test = std::thread::current().name().unwrap_or("frame").to_owned();
                let name = format!("{dir}/{test}-{:02}-{}x{}.rgba", self.tick, size[0], size[1]);
                std::fs::write(name, &pixels).unwrap();
            }
            hash = format!("{:x}", Sha256::digest(pixels));
        }
        State {
            tree: out.accessibility.unwrap(),
            hash,
            text_input: out.text_input,
            clipboard: out.clipboard,
            cursor: out.cursor_icon,
        }
    }
}
#[derive(Default)]
struct Script {
    ui: UiScript,
    page: Page,
}

impl Script {
    fn frame(&mut self, events: impl IntoIterator<Item = UiEvent>) -> State {
        self.ui.frame([320, 180], events, |ui| self.page.draw(ui))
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
        active_range_chars: Some(0..1),
    }
}

fn filter_and_focus_last_row(s: &mut Script) -> State {
    let first = s.frame([]);
    assert!(
        first
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .count()
            < 10
    );
    let focus = first.action(Role::TextInput, "Filter", Action::Focus);
    let filter = s.frame([focus]);
    filter.check(
        "filter",
        Role::TextInput,
        "Filter",
        Action::SetValue,
        "e0b2ecffdaf555ccc914d5d6d2fcdada35e7a34d2ba4fcf9992e9b3f0d510bb4",
    );
    // Focus has just arrived: the device starts text input with no composition.
    let initial = filter.text_input.unwrap();
    assert!(initial.reset && !initial.secret);
    // The caret of an empty field: a thin bar at the left of the field's
    // box, inside it, as tall as the line.
    let bounds = filter.node(Role::TextInput, "Filter").1.bounds().unwrap();
    let caret = initial.caret;
    let (left, top) = (f64::from(caret.x), f64::from(caret.y));
    assert!(bounds.x0 <= left && left < bounds.x0 + 12. && caret.width <= 4);
    assert!(bounds.y0 <= top && top + f64::from(caret.height) <= bounds.y1);
    assert!(caret.height >= 12);
    s.frame([UiEvent::Text("Caf".into()), preedit("x")]);
    s.frame([UiEvent::Cancel]);
    assert_eq!(s.page.filter, "Caf");
    let composing = s.frame([preedit("e")]);
    composing.check(
        "preedit",
        Role::TextInput,
        "Filter",
        Action::SetValue,
        "275c6a0e267f6d2f375254b83cb43c445d0ded1355734e2db77a40d2d5a2b475",
    );
    assert_eq!(
        composing.node(Role::TextInput, "Filter").1.value(),
        Some("Cafe")
    );
    assert_eq!(s.page.filter, "Cafe");
    let typing = composing.text_input.unwrap();
    assert!(!typing.reset);
    assert!(typing.caret.x > caret.x + 20 && typing.caret.y == caret.y);
    let committed = s.frame([UiEvent::Commit("é".into())]);
    committed.check(
        "filtered",
        Role::TextInput,
        "Filter",
        Action::SetValue,
        "d0035daa1c65b476e6dde8cb25524f10edce15e4d14cd37939c2bcd33ddcf2e8",
    );
    assert_eq!(
        committed.node(Role::TextInput, "Filter").1.value(),
        Some("Café")
    );
    assert!(
        committed
            .tree
            .nodes
            .iter()
            .any(|(_, n)| n.role() == Role::List && n.size_of_set() == Some(40))
    );
    assert_eq!(committed.text_input.map(|t| t.reset), Some(false));
    let mut row = s.frame(key(Key::Tab, Modifiers::NONE));
    assert_eq!(row.text_input, None);
    assert_eq!(row.item("Café 0").position_in_set(), Some(0));
    row.check(
        "first-row",
        Role::Button,
        "Café 0",
        Action::Click,
        "de13c77d22d9affdf3e394169b4a6c58bc4cf2d3e0e3caa1443e250ca8d95608",
    );
    row = s.frame(key(Key::End, Modifiers::NONE));
    row.check(
        "offscreen-row",
        Role::Button,
        "Café 117",
        Action::Click,
        "4c0c7c16b6b12ca437ccfbc125d10917ba10af072cc4913ed92f1997088c27fc",
    );
    assert_eq!(row.item("Café 117").position_in_set(), Some(39));
    row
}

#[test]
fn scripted_journey() {
    let mut s = Script::default();
    let row = filter_and_focus_last_row(&mut s);
    let open = row.action(Role::Button, "Café 117", Action::Click);
    s.frame([open]);
    let settings = s.frame([]);
    let edit = settings.action(Role::TextInput, "Value", Action::Focus);
    let field = s.frame([edit]);
    field.check(
        "settings",
        Role::TextInput,
        "Value",
        Action::SetValue,
        "2128df7675969993af62c4f4f1a68333a7d5f73f97a2999f708a800ac18479a3",
    );
    assert!(field.text_input.is_some_and(|t| t.reset));
    let edited = s.frame([UiEvent::Paste("42".into())]);
    edited.check(
        "edited",
        Role::TextInput,
        "Value",
        Action::SetValue,
        "712ff572b15291877a1544507ce53bd8d7f9f298acc111441201485758c3bb84",
    );
    assert_eq!(edited.node(Role::TextInput, "Value").1.value(), Some("42"));
    let copied = s.frame(
        key(Key::A, Modifiers::COMMAND)
            .into_iter()
            .chain([UiEvent::Copy]),
    );
    assert_eq!(copied.clipboard.as_deref(), Some("42"));
    let save = copied.action(Role::Button, "Save", Action::Click);
    assert!(s.page.saved.is_empty());
    s.frame([save]);
    s.frame([]);
    let returned = s.frame([]);
    returned.check(
        "returned",
        Role::Button,
        "Café 117",
        Action::Click,
        "4c0c7c16b6b12ca437ccfbc125d10917ba10af072cc4913ed92f1997088c27fc",
    );
    assert_eq!(s.page.saved, [(117, "42".into())]);
}

#[test]
fn pointer_focus_and_arrow_traversal_across_the_viewport() {
    let mut s = Script::default();
    let state = s.frame([]);
    let bounds = state.node(Role::TextInput, "Filter").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let filter_pos = [(bounds.x0 + 3.) as f32, (bounds.y0 + 3.) as f32];
    s.frame([UiEvent::PointerMoved(filter_pos)]);
    for pressed in [true, false] {
        s.frame([UiEvent::PointerButton {
            pos: filter_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }
    let mut state = s.frame(key(Key::Tab, Modifiers::NONE));
    for i in 0..10 {
        assert_eq!(
            state.tree.focus,
            state.node(Role::Button, &title(i)).0,
            "row {i} actual {:?}",
            state
                .tree
                .nodes
                .iter()
                .find(|(id, _)| *id == state.tree.focus)
                .map(|(_, n)| (n.role(), n.label()))
        );
        state = s.frame(key(Key::ArrowDown, Modifiers::NONE));
    }
    assert_eq!(s.page.focus.row(), Some(&10));
    let up = s.frame(key(Key::ArrowUp, Modifiers::NONE));
    assert_eq!(up.tree.focus, up.node(Role::Button, &title(9)).0);
}

struct FakeRuntime {
    games: Vec<Game>,
    commands: Vec<GameListCommand>,
}

impl Default for FakeRuntime {
    fn default() -> Self {
        let games = (0_u64..120)
            .map(|id| Game {
                id: GameId(id),
                details: top_ui::game_list::CartridgeDetails::default(),
                sha1: None,
                title: if id.is_multiple_of(3) {
                    format!("Café {id:03}")
                } else {
                    format!("Game {id:03}")
                },
                system: Some(
                    if id.is_multiple_of(2) {
                        "Mega Drive"
                    } else {
                        "Sega CD"
                    }
                    .into(),
                ),
                catalogue_system: if id.is_multiple_of(2) {
                    System::MegaDrive
                } else {
                    System::MegaCd
                },
                region: Some("Japan".into()),
                size_bytes: Some(4096 - id),
                date_added: None,
                favourite: false,
                last_played: match id {
                    9 | 42 => Some(LastPlayed {
                        unix_seconds: i64::try_from(id).unwrap(),
                        label: "Nov 25".into(),
                    }),
                    _ => None,
                },
            })
            .collect();
        Self {
            games,
            commands: Vec::new(),
        }
    }
}

impl FakeRuntime {
    fn dispatch(&mut self, command: GameListCommand) {
        let GameListCommand::Launch(id) = command else {
            panic!("unexpected {command:?}")
        };
        self.commands.push(command);
        let game = self.games.iter_mut().find(|game| game.id == id).unwrap();
        game.last_played = Some(LastPlayed {
            unix_seconds: 200,
            label: "Dec 3".into(),
        });
    }
}

struct LibraryScript {
    ui: UiScript,
    list: GameList,
    runtime: FakeRuntime,
}

impl LibraryScript {
    fn new() -> Self {
        let runtime = FakeRuntime::default();
        let mut list = GameList::default();
        list.set_games(runtime.games.iter().cloned());
        Self {
            ui: UiScript::default(),
            list,
            runtime,
        }
    }

    fn frame(&mut self, events: impl IntoIterator<Item = UiEvent>) -> State {
        let mut command = None;
        let state = self.ui.frame([720, 340], events, |ui| {
            command = command.or(self.list.show(ui));
        });
        if let Some(command) = command {
            self.runtime.dispatch(command);
            self.list.set_games(self.runtime.games.iter().cloned());
        }
        state
    }
}

impl State {
    fn list_size(&self) -> usize {
        self.tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == Role::List && n.label() != Some("Systems"))
            .unwrap()
            .1
            .size_of_set()
            .unwrap()
    }

    fn point(&self, role: Role, name: &str) -> [f32; 2] {
        let bounds = self.node(role, name).1.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        [(bounds.x0 + 8.) as f32, (bounds.y0 + 8.) as f32]
    }
}

#[test]
fn game_list_typing_focuses_filter_and_keeps_first_character() {
    let mut s = LibraryScript::new();
    let first = s.frame([]);
    assert!(first.text_input.is_some_and(|t| t.type_ahead));
    let row = first.action(Role::Button, "Café 000", Action::Focus);
    let ready = s.frame([row]);
    assert!(ready.text_input.is_some_and(|t| t.type_ahead));
    let idle = s.frame([UiEvent::Cancel, UiEvent::Commit(" ".into())]);
    assert_eq!(idle.tree.focus, idle.node(Role::Button, "Café 000").0);

    // SDL can deliver a commit without a corresponding physical key.
    let typed = s.frame([UiEvent::Commit("c".into())]);
    let (id, field) = typed.node(Role::TextInput, "Filter");
    assert_eq!(typed.tree.focus, id);
    assert_eq!(field.value(), Some("c"));
    assert!(typed.text_input.is_some_and(|t| !t.type_ahead && !t.reset));
    let filtered = s.frame([UiEvent::Text("afé".into())]);
    assert_eq!(
        filtered.node(Role::TextInput, "Filter").1.value(),
        Some("café")
    );
    assert_eq!(filtered.list_size(), 40);
}

#[test]
fn game_list_first_preedit_keeps_native_composition_active() {
    let mut s = LibraryScript::new();
    s.frame([]);
    let composing = s.frame([preedit("k")]);
    assert_eq!(
        composing.tree.focus,
        composing.node(Role::TextInput, "Filter").0
    );
    assert!(composing.text_input.is_some_and(|t| !t.reset));
    let committed = s.frame([UiEvent::Commit("か".into())]);
    assert_eq!(
        committed.node(Role::TextInput, "Filter").1.value(),
        Some("か")
    );
}

#[test]
fn game_list_type_ahead_only_listens_while_the_list_waits() {
    let mut s = LibraryScript::new();
    let first = s.frame([]);
    let row = first.action(Role::Button, "Café 000", Action::Focus);
    let ready = s.frame([row.clone()]);
    assert!(ready.text_input.is_some_and(|t| t.type_ahead));

    // A header button with the focus holds no text input open, and typing
    // there does not reach the filter.
    let header = ready.action(Role::Button, "Title", Action::Focus);
    assert_eq!(s.frame([header]).text_input, None);
    let ignored = s.frame([UiEvent::Commit("c".into())]);
    assert_eq!(ignored.text_input, None);
    assert_eq!(ignored.node(Role::TextInput, "Filter").1.value(), Some(""));

    // A context menu opening over the list stops it on that same frame.
    let back = s.frame([row]);
    assert!(back.text_input.is_some_and(|t| t.type_ahead));
    let bounds = back.node(Role::Button, "Café 000").1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    let menu = s.frame([
        UiEvent::PointerMoved(pos),
        UiEvent::PointerButton {
            pos,
            button: top_ui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        UiEvent::PointerButton {
            pos,
            button: top_ui::PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    assert_eq!(menu.text_input, None);
    let shown = s.frame([]);
    shown.node(Role::Button, "Find ROM hacks…");
    shown.node(Role::Button, "Apply patch file…");
    assert_eq!(shown.text_input, None);
}

#[test]
fn game_list_journey_composes_filters_and_launches() {
    let mut s = LibraryScript::new();
    let first = s.frame([]);
    assert_eq!(first.list_size(), 120);
    assert!(
        first
            .tree
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == Role::ListItem)
            .count()
            < 15
    );
    let point = first.point(Role::TextInput, "Filter");
    let hovered = s.frame([UiEvent::PointerMoved(point)]);
    assert_eq!(hovered.cursor, CursorIcon::Text);
    let focus = hovered.action(Role::TextInput, "Filter", Action::Focus);
    let focused = s.frame([focus, UiEvent::PointerGone]);
    assert!(focused.text_input.is_some_and(|t| t.reset));

    let preedit = s.frame([UiEvent::Text("caf".into()), preedit("e")]);
    preedit.check(
        "composition",
        Role::TextInput,
        "Filter",
        Action::SetValue,
        "61e89cfb34bdd5c5fe618da4019ef7fe6fe3148113798dccb587557e723361e7",
    );
    assert_eq!(
        preedit.node(Role::TextInput, "Filter").1.value(),
        Some("cafe")
    );
    assert!(preedit.text_input.is_some_and(|t| !t.reset));
    assert_eq!(preedit.list_size(), 0);

    let filtered = s.frame([UiEvent::Commit("é".into())]);
    filtered.check(
        "commit",
        Role::TextInput,
        "Filter",
        Action::SetValue,
        "439ce01f2e5d3a0a06c856afe124904c2a930cea662ba0038bbdc64638673235",
    );
    assert_eq!(
        filtered.node(Role::TextInput, "Filter").1.value(),
        Some("café")
    );
    assert_eq!(filtered.list_size(), 40);
    assert_eq!(filtered.item("Café 000").position_in_set(), Some(0));

    // Filters, the view switch and five headers lead to the collection
    // (Refresh is disabled; Recently played is in the systems sidebar, UX-A5).
    let mut row = filtered;
    for _ in 0..8 {
        row = s.frame(key(Key::Tab, Modifiers::NONE));
    }
    assert_eq!(row.tree.focus, row.node(Role::Button, "Café 000").0);
    s.frame(key(Key::End, Modifiers::NONE));
    row = s.frame([]);
    row.check(
        "last row",
        Role::Button,
        "Café 117",
        Action::Click,
        "9bc906b43990ecaa6ddb4a03cf8834bdb7b27369945643fcf21adc566dadbbcf",
    );
    assert_eq!(row.item("Café 117").position_in_set(), Some(39));

    // Keep the row's focus when wheel scrolling clips it, and navigate from it.
    // The final header may have scrolled the row's left edge out of view.
    let point = [360., row.point(Role::Button, "Café 117")[1]];
    s.frame([
        UiEvent::PointerMoved(point),
        UiEvent::Scroll {
            delta: [0., 700.],
            unit: ScrollUnit::Pixel,
            modifiers: Modifiers::NONE,
        },
    ]);
    let scrolled = s.frame([]);
    assert_eq!(
        scrolled.tree.focus,
        scrolled.node(Role::Button, "Café 117").0
    );
    assert!(
        scrolled
            .node(Role::Button, "Café 117")
            .1
            .bounds()
            .unwrap()
            .y0
            >= 340.
    );
    let up = s.frame(key(Key::ArrowUp, Modifiers::NONE));
    assert_eq!(up.tree.focus, up.node(Role::Button, "Café 114").0);

    // Refine the filter without losing the remembered row by its position.
    let filter = s.frame(key(Key::F, Modifiers::COMMAND));
    assert_eq!(filter.tree.focus, filter.node(Role::TextInput, "Filter").0);
    let refined = s.frame([UiEvent::Paste(" 11".into())]);
    assert_eq!(refined.list_size(), 3);
    let mut row = refined;
    for _ in 0..8 {
        row = s.frame(key(Key::Tab, Modifiers::NONE));
    }
    assert_eq!(row.tree.focus, row.node(Role::Button, "Café 114").0);
    assert_eq!(row.item("Café 114").position_in_set(), Some(1));
    assert!(s.runtime.commands.is_empty());
    s.frame(key(Key::Enter, Modifiers::NONE));
    s.frame([]);
    assert_eq!(s.runtime.commands, [GameListCommand::Launch(GameId(114))]);
}

#[test]
fn game_list_sorts_and_updates_recents_from_runtime() {
    let mut s = LibraryScript::new();
    let first = s.frame([]);
    let size = first.action(Role::Button, "Size", Action::Focus);
    s.frame([size]);
    let sorted = s.frame(key(Key::Enter, Modifiers::NONE));
    // Sorting by ascending size keeps the selected game visible at its new position.
    assert_eq!(sorted.item("Café 000").position_in_set(), Some(119));
    let size = sorted.action(Role::Button, "Size", Action::Click);
    let reversed = s.frame([size]);
    assert_eq!(reversed.item("Café 000").position_in_set(), Some(0));
    assert_eq!(
        reversed.node(Role::Button, "Recently played").1.toggled(),
        Some(egui::accesskit::Toggled::False),
    );
    let recent = reversed.action(Role::Button, "Recently played", Action::Click);
    let recents = s.frame([recent]);
    assert_eq!(
        recents.node(Role::Button, "Recently played").1.toggled(),
        Some(egui::accesskit::Toggled::True),
    );
    assert_eq!(recents.list_size(), 2);
    assert_eq!(recents.item("Café 042").position_in_set(), Some(0));

    let focus = recents.action(Role::Button, "Café 009", Action::Focus);
    let focused = s.frame([focus]);
    assert_eq!(focused.tree.focus, focused.node(Role::Button, "Café 009").0);
    let launch = focused.action(Role::Button, "Café 009", Action::Click);
    s.frame([launch]);
    let updated = s.frame([]);
    assert_eq!(updated.item("Café 009").position_in_set(), Some(0));
    assert!(
        updated
            .node(Role::Button, "Café 009")
            .1
            .description()
            .unwrap()
            .contains("Dec 3")
    );
    assert_eq!(s.runtime.commands, [GameListCommand::Launch(GameId(9))]);
}

impl State {
    /// Whether some node shows this text, as a label or a value.
    fn shows(&self, text: &str) -> bool {
        self.tree
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(text) || n.value() == Some(text))
    }

    fn image(&self, name: &str, digest: &str) {
        if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            assert_eq!(self.hash, digest, "{name}");
        }
    }
}

/// A game list on its own, with no runtime behind it.
#[derive(Default)]
struct Shelf {
    ui: UiScript,
    list: GameList,
}

#[test]
fn xband_recent_only_missing_rows_can_be_removed() {
    let mut shelf = Shelf::default();
    shelf.list.set_games([Game {
        id: GameId(1),
        title: "Missing XBAND".into(),
        details: top_ui::game_list::CartridgeDetails {
            xband: true,
            missing: true,
            recent_only: true,
            ..Default::default()
        },
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        date_added: None,
        favourite: false,
        last_played: Some(LastPlayed {
            unix_seconds: 1,
            label: "Yesterday".into(),
        }),
        sha1: None,
        region: None,
        size_bytes: None,
    }]);
    let all = shelf.frame(vec![]).0;
    assert!(!all.shows("Missing XBAND"));
    assert!(all.shows("0 games"));
    let recent = shelf.click(Role::Button, "Recently played");
    let expected_shortcut = if cfg!(target_os = "macos") {
        "⌘⌫"
    } else {
        "Delete"
    };
    assert!(
        recent
            .node(Role::Button, "Missing XBAND")
            .1
            .description()
            .unwrap()
            .contains(&format!(
                "Press {expected_shortcut} to remove from Recently played."
            ))
    );
    let focus = recent.action(Role::Button, "Missing XBAND", Action::Focus);
    shelf.frame(vec![focus]);
    assert_eq!(
        shelf.frame(key(Key::Enter, Modifiers::NONE).into()).1,
        Some(GameListCommand::Launch(GameId(1)))
    );
    assert_eq!(
        shelf.frame(key(Key::Delete, Modifiers::NONE).into()).1,
        Some(GameListCommand::RemoveFromRecents(GameId(1)))
    );
}

fn recent_xband_shelf(os: egui::os::OperatingSystem) -> (Shelf, State) {
    let mut shelf = Shelf::default();
    shelf.list.set_games([Game {
        id: GameId(1),
        title: "Missing XBAND".into(),
        details: top_ui::game_list::CartridgeDetails {
            xband: true,
            missing: true,
            recent_only: true,
            ..Default::default()
        },
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        date_added: None,
        favourite: false,
        last_played: Some(LastPlayed {
            unix_seconds: 1,
            label: "Yesterday".into(),
        }),
        sha1: None,
        region: None,
        size_bytes: None,
    }]);
    let _ = shelf.ui.frame([720, 340], vec![], |ui| {
        ui.ctx().set_os(os);
        let _ = shelf.list.show(ui);
    });
    let recent = shelf.click(Role::Button, "Recently played");
    (shelf, recent)
}

fn right_click_button(shelf: &mut Shelf, state: &State, name: &str) -> State {
    let bounds = state.node(Role::Button, name).1.bounds().unwrap();
    #[allow(clippy::cast_possible_truncation)]
    let pos = [
        f64::midpoint(bounds.x0, bounds.x1) as f32,
        f64::midpoint(bounds.y0, bounds.y1) as f32,
    ];
    shelf.frame(vec![
        UiEvent::PointerMoved(pos),
        UiEvent::PointerButton {
            pos,
            button: top_ui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        UiEvent::PointerButton {
            pos,
            button: top_ui::PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
    ]);
    shelf.frame(vec![]).0
}

#[test]
fn xband_recent_remove_shortcut_on_macos_and_other_platforms() {
    let (mut mac_shelf, mac_recent) = recent_xband_shelf(egui::os::OperatingSystem::Mac);
    assert!(
        mac_recent
            .node(Role::Button, "Missing XBAND")
            .1
            .description()
            .unwrap()
            .contains("Press ⌘⌫ to remove from Recently played.")
    );
    let mac_menu = right_click_button(&mut mac_shelf, &mac_recent, "Missing XBAND");
    assert!(mac_menu.tree.nodes.iter().any(|(_, node)| {
        node.label().is_some_and(|label| {
            label.contains("Remove from Recently played") && label.contains("⌘⌫")
        })
    }));
    // Dismiss the context menu before testing keyboard shortcuts.
    mac_shelf.frame(key(Key::Escape, Modifiers::NONE).into());

    let focus = mac_recent.action(Role::Button, "Missing XBAND", Action::Focus);
    mac_shelf.frame(vec![focus]);
    let cmd = top_ui::host_modifiers(Modifiers::MAC_CMD, true);
    assert_eq!(
        mac_shelf.frame(key(Key::Backspace, cmd).into()).1,
        Some(GameListCommand::RemoveFromRecents(GameId(1)))
    );
    assert_eq!(
        mac_shelf.frame(key(Key::Delete, Modifiers::NONE).into()).1,
        Some(GameListCommand::RemoveFromRecents(GameId(1)))
    );

    // Typing Backspace or Cmd+Backspace in the filter box must never remove a row.
    mac_shelf.frame(key(Key::F, cmd).into());
    mac_shelf.frame(vec![UiEvent::Text("Missing".into())]);
    assert_eq!(
        mac_shelf
            .frame(key(Key::Backspace, Modifiers::NONE).into())
            .1,
        None
    );
    assert_eq!(mac_shelf.frame(key(Key::Backspace, cmd).into()).1, None);

    let (mut nix_shelf, nix_recent) = recent_xband_shelf(egui::os::OperatingSystem::Nix);
    assert!(
        nix_recent
            .node(Role::Button, "Missing XBAND")
            .1
            .description()
            .unwrap()
            .contains("Press Delete to remove from Recently played.")
    );
    let nix_menu = right_click_button(&mut nix_shelf, &nix_recent, "Missing XBAND");
    assert!(nix_menu.tree.nodes.iter().any(|(_, node)| {
        node.label().is_some_and(|label| {
            label.contains("Remove from Recently played") && label.contains("Delete")
        })
    }));
    nix_shelf.frame(key(Key::Escape, Modifiers::NONE).into());

    let focus = nix_recent.action(Role::Button, "Missing XBAND", Action::Focus);
    nix_shelf.frame(vec![focus]);
    let ctrl = top_ui::host_modifiers(Modifiers::CTRL, false);
    assert_eq!(nix_shelf.frame(key(Key::Backspace, ctrl).into()).1, None);
    assert_eq!(
        nix_shelf.frame(key(Key::Delete, Modifiers::NONE).into()).1,
        Some(GameListCommand::RemoveFromRecents(GameId(1)))
    );
}

impl Shelf {
    /// Two Japanese titles beside their romanised names; two with no region.
    fn japanese() -> Self {
        let mut shelf = Self::default();
        let titles = [
            "ぷよぷよ",
            "Bare Knuckle",
            "ベア・ナックル II",
            "Puyo Puyo 2",
        ];
        shelf
            .list
            .set_games((0_u64..).zip(titles).map(|(id, title)| Game {
                id: GameId(id),
                details: top_ui::game_list::CartridgeDetails::default(),
                sha1: None,
                title: title.into(),
                system: Some(if id % 2 == 0 { "Mega Drive" } else { "Mega-CD" }.into()),
                catalogue_system: if id.is_multiple_of(2) {
                    System::MegaDrive
                } else {
                    System::MegaCd
                },
                region: (id % 2 == 0).then(|| "Japan".into()),
                size_bytes: Some(1 << 20),
                date_added: None,
                favourite: false,
                last_played: None,
            }));
        shelf
    }

    fn frame(&mut self, events: Vec<UiEvent>) -> (State, Option<GameListCommand>) {
        let mut command = None;
        let list = &mut self.list;
        let state = self
            .ui
            .frame([720, 340], events, |ui| command = list.show(ui));
        (state, command)
    }

    fn click(&mut self, role: Role, name: &str) -> State {
        let click = self.frame(vec![]).0.action(role, name, Action::Click);
        self.frame(vec![click]);
        self.frame(vec![]).0
    }

    fn filter(&mut self, text: &str) -> State {
        let mut events = Vec::from(key(Key::F, Modifiers::COMMAND));
        events.extend(key(Key::A, Modifiers::COMMAND));
        events.extend(key(Key::Backspace, Modifiers::NONE));
        events.push(UiEvent::Commit(text.into()));
        self.frame(events);
        self.frame(vec![]).0
    }
}

/// The prompt of a first run depends on the folders, not on the list
/// (ADR-0066 §2.8): titles of the build do not take its place.
#[test]
fn a_first_run_asks_for_a_folder_beside_titles_of_the_build() {
    let prompt = "Add a folder with your games";
    let card = || Game {
        id: GameId(1),
        title: "Synthetic card".into(),
        details: top_ui::game_list::CartridgeDetails {
            built_in: true,
            ..Default::default()
        },
        sha1: None,
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    // No folder and no title of the build.
    let mut s = Shelf::default();
    s.frame(vec![]);
    let (state, _) = s.frame(vec![]);
    assert!(state.shows(prompt) && state.shows("0 games"));

    // No folder, one title of the build: the same prompt, and the title is
    // under its system and in a search.
    s.list.set_games([card()]);
    s.frame(vec![]);
    let (state, _) = s.frame(vec![]);
    assert!(state.shows(prompt) && state.shows("1 game"));
    assert_eq!(state.list_size(), 0);
    let state = s.filter("card");
    assert!(!state.shows(prompt));
    assert_eq!(state.list_size(), 1);
    assert!(s.filter("").shows(prompt));
    s.list.view.system = System::MegaDrive;
    s.frame(vec![]);
    let (state, _) = s.frame(vec![]);
    assert!(!state.shows(prompt));
    assert_eq!(state.list_size(), 1);

    // A folder is set: it is a row of All Games like any other.
    s.list.view.system = System::All;
    s.list.set_status(LibraryStatus {
        folders: 1,
        ..LibraryStatus::default()
    });
    s.frame(vec![]);
    let (state, _) = s.frame(vec![]);
    assert!(!state.shows(prompt));
    assert_eq!(state.list_size(), 1);
}

/// What the package of a title of the build held is in its details, a line
/// for each game. Other games have no such heading.
#[test]
fn the_details_of_a_title_of_the_build_show_what_the_box_held() {
    let lines = ["Synthetic Ski: a sheet.", "Synthetic Zoo: 28 cards."];
    let mut shelf = Shelf::default();
    let game = |id, title: &str, box_contents| Game {
        id: GameId(id),
        title: title.into(),
        details: top_ui::game_list::CartridgeDetails {
            built_in: true,
            box_contents,
            ..Default::default()
        },
        sha1: None,
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    shelf.list.set_games([
        game(1, "Card one", Some(lines.join("\n"))),
        game(2, "Card two", None),
    ]);
    shelf.list.set_status(LibraryStatus {
        folders: 1,
        ..LibraryStatus::default()
    });
    for (title, shown) in [("Card one", true), ("Card two", false)] {
        let mut frame = |events: Vec<UiEvent>| {
            let list = &mut shelf.list;
            shelf.ui.pass([1440, 800], events, false, |ui| {
                list.show(ui);
            })
        };
        let state = frame(vec![]);
        frame(vec![state.action(Role::Button, title, Action::Focus)]);
        frame(vec![]);
        let state = frame(vec![]);
        for text in ["In the box", lines[0], lines[1]] {
            assert_eq!(state.shows(text), shown, "{title}: {text}");
        }
    }
}

#[test]
fn large_library_virtualizes_rows_at_both_ends() {
    let mut shelf = Shelf::default();
    shelf.list.set_games((0..5000).map(|id| Game {
        id: GameId(id),
        title: format!("Build {id:04}"),
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
        sha1: None,
        details: top_ui::game_list::CartridgeDetails::default(),
    }));
    let (first, _) = shelf.frame(vec![]);
    let focus = first.action(Role::Button, "Build 0000", Action::Focus);
    shelf.frame(vec![focus]);
    shelf.frame(key(Key::End, Modifiers::NONE).into());
    let (last_table, _) = shelf.frame(vec![]);
    assert_eq!(
        last_table.tree.focus,
        last_table.node(Role::Button, "Build 4999").0
    );

    let (list, _) = shelf.frame(key(Key::Num3, Modifiers::COMMAND).into());
    assert_eq!(shelf.list.view.mode, ViewMode::List);
    let (id, selected) = list.node(Role::Button, "Build 4999");
    assert_eq!(list.tree.focus, id);
    let bounds = selected.bounds().unwrap();
    assert!(bounds.y0 >= 48. && bounds.y1 <= 340., "{bounds:?}");
    assert!((bounds.height() - 48.).abs() < 0.1);
    let (systems, _) = shelf.frame(key(Key::ArrowLeft, Modifiers::NONE).into());
    assert_eq!(
        systems.tree.focus,
        systems.node(Role::Button, "All Games, 5000 games").0
    );
    shelf.frame(key(Key::ArrowRight, Modifiers::NONE).into());
    let (grid, _) = shelf.frame(key(Key::Num2, Modifiers::COMMAND).into());
    let (id, selected) = grid.node(Role::Button, "Build 4999");
    assert_eq!(grid.tree.focus, id);
    let bounds = selected.bounds().unwrap();
    assert!(bounds.y0 >= 48. && bounds.y0 < 340., "{bounds:?}");
    let (table, _) = shelf.frame(key(Key::Num1, Modifiers::COMMAND).into());
    assert_eq!(shelf.list.view.mode, ViewMode::Table);
    assert_eq!(table.tree.focus, table.node(Role::Button, "Build 4999").0);
    let resorted = shelf.click(Role::Button, "Title");
    let bounds = resorted
        .node(Role::Button, "Build 4999")
        .1
        .bounds()
        .unwrap();
    assert!(bounds.y0 >= 48. && bounds.y1 <= 340., "{bounds:?}");
    assert_eq!(resorted.item("Build 4999").position_in_set(), Some(0));
    for state in [first, last_table, list, grid, table] {
        assert_eq!(state.list_size(), 5000);
        assert!(
            state
                .tree
                .nodes
                .iter()
                .filter(|(_, n)| n.role() == Role::ListItem)
                .count()
                < 15
        );
    }
}

#[test]
fn game_list_explains_empty_views() {
    let mut s = Shelf::default();
    // A first run: no folder yet. The prompt and its button are where the
    // list will be.
    let (empty, _) = s.frame(vec![]);
    assert_eq!(empty.list_size(), 0);
    assert!(empty.shows("Add a folder with your games"));
    assert!(empty.shows("0 games"));
    empty.image(
        "first run",
        "4cbaa92b2442980e1ed139c4c7900713d9a655e1cb5c6f5547bd8c78cc4d684d",
    );
    let click = empty.action(Role::Button, "Add folder…", Action::Click);
    assert_eq!(s.frame(vec![click]).1, Some(GameListCommand::AddFolder));

    // Folders that hold no cartridge, while scanning and after.
    s.list.set_status(LibraryStatus {
        folders: 1,
        scanning: true,
    });
    let scanning = s.frame(vec![]).0;
    assert!(scanning.shows("Scanning your folders…"));
    assert!(!scanning.shows("Scanning 1 folder…"));
    s.list.set_status(LibraryStatus {
        folders: 1,
        ..LibraryStatus::default()
    });
    let (empty, _) = s.frame(vec![]);
    assert!(empty.shows("No games in the library."));
    assert!(!empty.shows("Scanned 1 folder."));
    assert!(!empty.shows("Add a folder with your games"));
    let recents = s.click(Role::Button, "Recently played");
    assert!(recents.shows("Nothing played yet."));
    assert!(s.filter("zz").shows("No games match \u{201c}zz\u{201d}."));

    // Japanese titles keep their text in the tree whatever the fonts draw.
    let mut s = Shelf::japanese();
    let (games, _) = s.frame(vec![]);
    assert_eq!(games.list_size(), 4);
    assert!(games.shows("4 games"));
    assert_eq!(games.item("ぷよぷよ").position_in_set(), Some(2));
    let description = games.node(Role::Button, "Bare Knuckle").1.description();
    assert_eq!(
        description,
        Some("System: Mega-CD. Region: Unknown. Size: 1.00 MiB. Last played: Never.")
    );
    games.image(
        "japanese titles",
        "229af91b85cac4b10fd68a2e43e5d0236ef0aabab8b6adbff78e3c69c1621ee3",
    );

    // Every word must match a title, a system or a region.
    assert_eq!(s.filter("mega cd").list_size(), 2);
    assert_eq!(s.filter("japan II").list_size(), 1);
    let none = s.filter("japan cd");
    assert!(none.shows("No games match \u{201c}japan cd\u{201d}."));
    assert!(none.shows("0 of 4 games"));
    none.image(
        "no match",
        "7ab61196880d0d8c72c40757386abe263ddfdd77b0320dc8f53702f2e07a543a",
    );
}

#[test]
fn game_list_keeps_showing_games_during_refresh() {
    let mut s = Shelf::japanese();
    s.list.set_status(LibraryStatus {
        folders: 2,
        scanning: false,
    });
    let (games, _) = s.frame(vec![]);
    assert_eq!(games.list_size(), 4);
    assert!(!games.shows("Scanned 2 folders."));
    assert!(!games.shows("Files not listed"));
    assert!(!games.shows("Show why"));

    s.list.set_status(LibraryStatus {
        folders: 2,
        scanning: true,
    });
    let (refreshing, _) = s.frame(vec![]);
    assert_eq!(refreshing.list_size(), 4);
    assert!(!refreshing.shows("Scanning 2 folders…"));
    refreshing.image(
        "library during refresh",
        "229af91b85cac4b10fd68a2e43e5d0236ef0aabab8b6adbff78e3c69c1621ee3",
    );
}

#[test]
fn game_list_sorts_unknowns_last_and_launches_on_double_click() {
    let mut s = Shelf::japanese();
    for direction in [SortDirection::Ascending, SortDirection::Descending] {
        let sorted = s.click(Role::Button, "Region");
        let header = sorted.node(Role::Button, "Region").1;
        assert_eq!(header.sort_direction(), Some(direction));
        assert_eq!(sorted.item("ぷよぷよ").position_in_set(), Some(0));
        assert_eq!(sorted.item("Bare Knuckle").position_in_set(), Some(2));
    }

    // A primary click selects a row, a double click launches it.
    let games = s.click(Role::Button, "Title");
    assert_eq!(games.item("ぷよぷよ").position_in_set(), Some(2));
    let pos = games.point(Role::Button, "Puyo Puyo 2");
    let mut launched = Vec::new();
    for clicks in [1, 2] {
        s.frame(vec![UiEvent::PointerMoved(pos)]);
        for _ in 0..clicks {
            for pressed in [true, false] {
                let button = UiEvent::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                launched.extend(s.frame(vec![button]).1);
            }
        }
        let (clicked, _) = s.frame(vec![UiEvent::PointerGone]);
        let row = clicked.node(Role::Button, "Puyo Puyo 2").0;
        assert_eq!(clicked.tree.focus, row);
        assert_eq!(launched.len(), clicks - 1);
    }
    assert_eq!(launched, [GameListCommand::Launch(GameId(3))]);
}

#[test]
fn game_list_enters_from_the_filter() {
    // Enter in the filter moves into the list at the first match, and Enter
    // there launches it. Down does the same.
    let mut s = Shelf::japanese();
    assert_eq!(s.filter("puyo").list_size(), 1);
    let (entered, command) = s.frame(key(Key::Enter, Modifiers::NONE).into());
    assert_eq!(entered.list_size(), 1);
    assert!(command.is_none());
    let (row, _) = s.frame(vec![]);
    assert_eq!(row.tree.focus, row.node(Role::Button, "Puyo Puyo 2").0);
    let (_, command) = s.frame(key(Key::Enter, Modifiers::NONE).into());
    assert_eq!(command, Some(GameListCommand::Launch(GameId(3))));

    // A filter that hides the remembered row does not forget it.
    assert_eq!(s.filter("bare").list_size(), 1);
    assert_eq!(s.filter("").list_size(), 4);
    s.frame(key(Key::ArrowDown, Modifiers::NONE).into());
    let (row, _) = s.frame(vec![]);
    assert_eq!(row.tree.focus, row.node(Role::Button, "Puyo Puyo 2").0);
}

#[test]
fn game_list_tab_reaches_a_remembered_row_scrolled_away() {
    let mut s = LibraryScript::new();
    s.frame([]);
    let filter = s.frame(key(Key::F, Modifiers::COMMAND));
    let point = filter.point(Role::Button, "Café 000");
    // Down into the list at Café 000, back to the filter, and scroll the
    // row away above the viewport.
    s.frame(key(Key::ArrowDown, Modifiers::NONE));
    s.frame(key(Key::F, Modifiers::COMMAND));
    s.frame([
        UiEvent::PointerMoved(point),
        UiEvent::Scroll {
            delta: [0., -900.],
            unit: ScrollUnit::Pixel,
            modifiers: Modifiers::NONE,
        },
    ]);
    let away = s.frame([UiEvent::PointerGone]);
    assert_eq!(away.tree.focus, away.node(Role::TextInput, "Filter").0);
    let bounds = away.node(Role::Button, "Café 000").1.bounds().unwrap();
    assert!(bounds.y1 <= 80., "{bounds:?}");
    // Its item is laid out, and comes first in the list.
    let list = away
        .tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::List && n.label() != Some("Systems"));
    let first = list.unwrap().1.children()[0];
    let first = away.tree.nodes.iter().find(|(id, _)| *id == first).unwrap();
    assert_eq!(first.1.position_in_set(), Some(0));
    assert_eq!(away.item("Café 000").position_in_set(), Some(0));

    // Tab from the filter reaches it past Filters, the view switch and the sort headers, and scrolls it
    // back into view (Recently played is in the systems sidebar, UX-A5).
    let mut row = away;
    for _ in 0..8 {
        row = s.frame(key(Key::Tab, Modifiers::NONE));
    }
    assert_eq!(row.tree.focus, row.node(Role::Button, "Café 000").0);
    let row = s.frame([]);
    let bounds = row.node(Role::Button, "Café 000").1.bounds().unwrap();
    assert!(bounds.y0 >= 80., "{bounds:?}");
}

mod settings {
    use super::*;
    use egui::accesskit::Toggled;
    use std::collections::BTreeMap;
    use top_host_api::{
        EnhancementClass, ExecutionProfile, HostEvent, HostEventKind, OptionCategory, OptionDef,
        OptionSet, OptionValue,
    };
    use top_session::MdSettings;
    use top_ui::settings::{
        ApplySetting, AssignedPad, BindingEdit, BindingRow, BindingTarget, CartridgePage, Conflict,
        ConflictChoice, ControlsPage, ExecutionPage, Folder, FolderEdit, HotkeyRow, LibraryFolders,
        PeripheralChoice, PlayerCard, PortBindings, SettingsChange, SettingsEdit, SettingsModel,
        SettingsWindow,
    };
    use top_ui::{PadDeviceId, PadGlyphSet};

    #[derive(Default)]
    struct Schema {
        native: MdSettings,
        categories: Vec<OptionCategory>,
        options: Vec<OptionDef>,
    }

    impl OptionSet for Schema {
        fn visible_when(&self, key: &str) -> Option<(&str, &str)> {
            self.native.visible_when(key)
        }
        fn dependent_edits<'a>(
            &self,
            key: &str,
            to: &str,
            current: &dyn Fn(&str) -> Option<&'a str>,
        ) -> Vec<(&str, String)> {
            self.native.dependent_edits(key, to, current)
        }
        fn redraws_held_picture(&self, key: &str) -> bool {
            self.native.redraws_held_picture(key)
        }

        fn categories(&self) -> &[OptionCategory] {
            &self.categories
        }
        fn schema(&self) -> &[OptionDef] {
            &self.options
        }
        fn value(&self, key: &str) -> Option<&str> {
            self.native.value(key)
        }
    }

    fn profile(system: System) -> ExecutionPage {
        ExecutionPage {
            page: system,
            system,
            game: None,
            choices: vec![ExecutionProfile::Exact, ExecutionProfile::Fast],
            selected: ExecutionProfile::Exact,
            fast_note: None,
            inherited: false,
            locked: false,
            running: false,
            muted: false,
        }
    }

    #[derive(Default)]
    #[allow(clippy::struct_excessive_bools)] // independent switches of a test
    struct SettingsScript {
        ui: UiScript,
        window: SettingsWindow,
        schema: Schema,
        games: GameList,
        global: BTreeMap<String, String>,
        per_game: BTreeMap<String, BTreeMap<String, String>>,
        changes: Vec<SettingsChange>,
        integrity: bool,
        /// The game the session runs, if not the one F2 opens.
        running_other: bool,
        library: Option<LibraryFolders>,
        cartridge: Option<CartridgePage>,
        controls: Option<ControlsPage>,
        hotkeys: Option<Vec<HotkeyRow>>,
        solar_light: Option<u8>,
        master_volume: Option<top_ui::settings::MasterVolumePage>,
        edits: Vec<SettingsEdit>,
        /// The interface's view; Player unless a test says otherwise.
        audience: top_ui::shell::Audience,
        /// Leaves room for only a few headers above the footer.
        short: bool,
        systems: Vec<System>,
        /// Consoles with options of their own. The others use `schema`.
        own_schemas: BTreeMap<System, Schema>,
        /// The console with an accuracy profile, and nothing else on its
        /// General page.
        profile: Option<System>,
        /// Another widget asks egui for a second pass on each frame.
        discard: bool,
        /// Opens the global settings after the dock is drawn, as the desktop
        /// does with its toolbar's commands.
        open_late: bool,
        /// The cartridge button belongs to a game of an unknown console.
        unknown_console: bool,
    }

    impl SettingsScript {
        fn new() -> Self {
            let mut s = Self {
                systems: vec![System::MegaDrive],
                ..Self::default()
            };
            s.schema.categories = s.schema.native.categories().to_vec();
            s.schema.options = s.schema.native.schema().to_vec();
            assert!(
                s.schema
                    .redraws_held_picture(top_session::S32X_VIDEO_VIEW_KEY)
            );
            s.schema.categories.push(OptionCategory {
                key: "empty".into(),
                label: "Empty".into(),
                description: String::new(),
            });
            s.schema.options.push(OptionDef {
                key: "live".into(),
                label: "Live example".into(),
                category: None,
                takes_effect_on_load: false,
                enhancement: Some(EnhancementClass::Configuration),
                ..s.schema
                    .options
                    .iter()
                    .find(|def| def.key == "md_tmss")
                    .unwrap()
                    .clone()
            });
            // Every MD hack is a toggle. A hack with three values shows the
            // lock on a menu, including one that was open when the mode
            // came on.
            s.schema.options.push(OptionDef {
                key: "hack_choice".into(),
                label: "Hack choice".into(),
                description: "A synthetic hack with three values.".into(),
                category: Some("hacks".into()),
                values: ["a", "b", "c"]
                    .map(|key| OptionValue {
                        key: key.into(),
                        label: key.to_uppercase(),
                    })
                    .to_vec(),
                default: "a".into(),
                takes_effect_on_load: true,
                enhancement: None,
            });
            s.games.set_games(FakeRuntime::default().games);
            s
        }

        fn frame(&mut self, events: impl IntoIterator<Item = UiEvent>) -> State {
            self.pass(events, false)
        }

        fn picture(&mut self) -> State {
            self.pass([], true)
        }

        #[allow(clippy::too_many_lines)] // One literal names every field of the settings model.
        fn pass(&mut self, events: impl IntoIterator<Item = UiEvent>, capture: bool) -> State {
            let mut changes = Vec::new();
            let size = [820, if self.short { 320 } else { 560 }];
            // Resolved once for all the passes of a frame, as on the desktop.
            let system = self.window.selected_system().unwrap_or(System::MegaDrive);
            let options = self.own_schemas.get(&system).unwrap_or(&self.schema);
            self.window
                .set_execution((self.profile == Some(system)).then(|| profile(system)));
            let mut passes = 0;
            let state = self.ui.pass(size, events, capture, |ui| {
                passes += 1;
                let global = ui.button("Global settings");
                let game = ui.button("Game settings");
                // Stands in for a refusal's button. Only drawn where used, so
                // the other scripts' frames are unchanged.
                if self.cartridge.is_some() {
                    let board = ui.button("Choose a cartridge board…");
                    if board.clicked() {
                        let open = if self.unknown_console {
                            SettingsWindow::open_cartridge_system
                        } else {
                            SettingsWindow::open_cartridge
                        };
                        open(
                            &mut self.window,
                            &board,
                            "cafe-117".into(),
                            "Café 117".into(),
                        );
                    }
                }
                if global.clicked() && !self.open_late {
                    self.window.open_global(&global);
                }
                if game.clicked()
                    || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F2))
                {
                    self.window
                        .open_game(&game, "cafe-117".into(), "Café 117".into());
                }
                changes.extend(self.window.show(
                    ui,
                    &SettingsModel {
                        enhanced_psg_running: None,
                        ngcd_card_prep: None,
                        achievements: None,
                        libretro: None,
                        solar_light: self.solar_light,
                        master_volume: self.master_volume.clone(),
                        audio_latency: None,
                        save_diagnostic_logs: None,
                        console_window: None,
                        folders: None,
                        options,
                        running_options: None,
                        systems: &self.systems,
                        game_system: Some(top_ui::game_list::System::MegaDrive),
                        video: None,
                        audio_output: None,
                        guest_diagnostics: None,
                        audience: self.audience,
                        show_enhanced_psg: false,
                        shared_console_note: None,
                        shared_controls_note: None,
                        system_note: None,
                        global: &self.global,
                        per_game: &self.per_game,
                        running_game: Some(if self.running_other {
                            "game-001"
                        } else {
                            "cafe-117"
                        }),
                        integrity_mode: self.integrity,
                        library: self.library.as_ref(),
                        bios: None,
                        controls: self.controls.as_ref(),
                        hotkeys: self.hotkeys.as_deref(),
                        cartridge: self.cartridge.as_ref(),
                        playback: None,
                    },
                ));
                self.games.show(ui);
                if global.clicked() && self.open_late {
                    self.window.open_global(&global);
                }
                if self.discard {
                    ui.ctx().request_discard("another widget changed its size");
                }
            });
            assert!(passes == 2 || !self.discard, "egui kept the first pass");
            self.edits.extend(self.window.take_edits());
            for change in changes {
                let values = if let Some(game) = &change.game {
                    self.per_game.entry(game.clone()).or_default()
                } else {
                    &mut self.global
                };
                if let Some(value) = &change.value {
                    values.insert(change.key.clone(), value.clone());
                } else {
                    values.remove(&change.key);
                }
                self.changes.push(change);
            }
            state
        }

        fn click(&mut self, state: &State, role: Role, name: &str) -> State {
            self.frame([state.action(role, name, Action::Click)]);
            self.frame([])
        }

        /// Open a section. A click on one that is open already would fold it.
        fn open(&mut self, state: &State, name: &str) -> State {
            let (_, header) = state.node(Role::DisclosureTriangle, name);
            if header.is_expanded() == Some(true) {
                return self.frame([]);
            }
            self.click(state, Role::DisclosureTriangle, name)
        }

        fn select(&mut self, state: &State, name: &str, choice: &str) -> State {
            let menu = self.click(state, Role::ComboBox, name);
            self.click(&menu, Role::Button, choice)
        }
    }

    #[test]
    fn settings_audio_exposes_global_host_volume_and_mute() {
        let mut s = SettingsScript::new();
        s.master_volume = Some(top_ui::settings::MasterVolumePage {
            percent: 150,
            muted: false,
            readout: "150% (+3.5 dB)".into(),
        });
        s.integrity = true; // Output gain remains available in integrity mode.
        let base = s.frame([]);
        let page = s.click(&base, Role::Button, "Global settings");
        let audio = s.open(&page, "Audio");
        assert!(audio.shows("150% (+3.5 dB)"));
        assert_eq!(
            audio.node(Role::Slider, "Volume").1.min_numeric_value(),
            Some(0.0)
        );
        assert_eq!(
            audio.node(Role::Slider, "Volume").1.max_numeric_value(),
            Some(200.0)
        );
        s.frame([audio.action(Role::Slider, "Volume", Action::Increment)]);
        assert!(
            s.edits
                .iter()
                .any(|edit| matches!(edit, SettingsEdit::MasterVolume(value) if *value > 150))
        );
        let audio = s.frame([]);
        s.click(&audio, Role::CheckBox, "Mute");
        assert!(s.edits.contains(&SettingsEdit::AudioMuted(true)));
    }

    #[test]
    fn settings_sidebar_keeps_game_overrides_separate_from_global_audio() {
        let mut s = SettingsScript::new();
        s.master_volume = Some(top_ui::settings::MasterVolumePage {
            percent: 100,
            muted: false,
            readout: "100%".into(),
        });
        let base = s.frame([]);
        let game = s.click(&base, Role::Button, "Game settings");
        assert_eq!(s.window.game(), Some("cafe-117"));
        assert_eq!(
            game.node(Role::DisclosureTriangle, "Mega Drive")
                .1
                .is_expanded(),
            Some(true)
        );
        // Choose the global page even though the game also has an Audio category.
        let pages = game.node(Role::Group, "Settings").1;
        let (id, _) = game
            .tree
            .nodes
            .iter()
            .find(|(id, node)| pages.children().contains(id) && node.label() == Some("Audio"))
            .unwrap();
        s.frame([UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: *id,
            target_tree: TreeId::ROOT,
            data: None,
        })]);
        let audio = s.frame([]);
        assert_eq!(s.window.game(), None);
        let muted = s.frame([audio.action(Role::CheckBox, "Mute", Action::Click)]);
        assert_eq!(s.edits, [SettingsEdit::AudioMuted(true)]);
        assert!(s.changes.is_empty());
        let game = s.click(&muted, Role::DisclosureTriangle, "Mega Drive");
        assert_eq!(s.window.game(), Some("cafe-117"));
        s.click(&game, Role::CheckBox, "Live example");
        let change = s.changes.last().unwrap();
        assert_eq!(change.game.as_deref(), Some("cafe-117"));
        assert!(matches!(change.apply, ApplySetting::Live(_)));
        assert!(s.window.is_open());
    }

    fn is_toggle(option: &OptionDef) -> bool {
        option.values.len() == 2
            && option
                .values
                .iter()
                .all(|v| v.key == "off" || v.key == "on")
    }

    fn checked(state: &State, name: &str) -> bool {
        match state.node(Role::CheckBox, name).1.toggled() {
            Some(Toggled::True) => true,
            Some(Toggled::False) => false,
            other => panic!("{name}: {other:?}"),
        }
    }

    #[test]
    fn settings_journey_edits_and_returns_to_the_filtered_row() {
        let mut s = SettingsScript::new();
        s.frame([]);
        s.frame(key(Key::F, Modifiers::COMMAND));
        let filtered = s.frame([UiEvent::Text("caf".into()), preedit("e")]);
        assert_eq!(
            filtered.node(Role::TextInput, "Filter").1.value(),
            Some("cafe")
        );
        let committed = s.frame([UiEvent::Commit("é".into())]);
        assert_eq!(
            committed.node(Role::TextInput, "Filter").1.value(),
            Some("café")
        );
        s.frame(key(Key::Enter, Modifiers::NONE));
        s.frame(key(Key::End, Modifiers::NONE));
        let row = s.picture();
        let row_id = row.node(Role::Button, "Café 117").0;
        assert_eq!(row.tree.focus, row_id);
        s.frame(key(Key::F2, Modifiers::NONE));
        let settings = s.picture();
        let opened_hash = settings.hash.clone();
        assert!(settings.shows("This game uses global settings."));
        assert!(settings.shows(
"The console the game runs on. Automatic reads it from the game and prefers USA, then Japan, then Europe when the game allows several. Europe runs at 50 Hz, the others at 60 Hz. Applies at next start."
));
        assert_eq!(
            settings.tree.focus,
            settings.node(Role::DisclosureTriangle, "General").0
        );
        let mut focused = settings;
        let region = focused.node(Role::ComboBox, "Region").0;
        for _ in 0..4 {
            if focused.tree.focus == region {
                break;
            }
            focused = s.frame(key(Key::Tab, Modifiers::NONE));
        }
        assert_eq!(focused.tree.focus, region);
        s.frame(key(Key::Enter, Modifiers::NONE));
        s.frame([]);
        // The first press enters the menu at Automatic; Europe is the last.
        for _ in 0..4 {
            s.frame(key(Key::ArrowDown, Modifiers::NONE));
        }
        let menu = s.frame([]);
        assert_eq!(menu.tree.focus, menu.node(Role::Button, "Europe").0);
        s.frame(key(Key::Enter, Modifiers::NONE));
        let selected = s.picture();
        if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            assert_eq!(
                [opened_hash.as_str(), selected.hash.as_str()],
                [
                    "c5fcea33fcef29d95265896626010e1b33ce054e724a60704d5f95f7202e8ac1",
                    "7e7189bbe21d479ade12ea9bb97749db090793fc640533f6994c8e81a3e8f269",
                ],
                "settings before and after the edit"
            );
        }
        assert_eq!(
            selected.node(Role::ComboBox, "Region").1.value(),
            Some("Europe")
        );
        assert_eq!(
            selected.tree.focus,
            selected.node(Role::ComboBox, "Region").0
        );
        assert!(selected.shows(
"The console the game runs on. Automatic reads it from the game and prefers USA, then Japan, then Europe when the game allows several. Europe runs at 50 Hz, the others at 60 Hz. Applies at next start. Global: Automatic."
));
        assert_eq!(
            s.changes,
            [SettingsChange {
                game: Some("cafe-117".into()),
                key: "md_region".into(),
                value: Some("europe".into()),
                apply: ApplySetting::NextStart,
            }]
        );

        s.click(&selected, Role::Button, "Done");
        let returned = s.picture();
        assert_eq!(returned.tree.focus, row_id);
        assert_eq!(returned.hash, row.hash);
        assert!(
            returned
                .node(Role::Button, "Café 117")
                .1
                .supports_action(Action::Click)
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One settings session walks the schema and checks command dispatch.
    fn settings_renders_the_schema_and_dispatches_by_class() {
        let mut s = SettingsScript::new();
        let base = s.frame([]);
        let opened = s.click(&base, Role::Button, "Global settings");
        let mut page = s.open(&opened, "Mega Drive");
        let options = s.schema.options.clone();
        for tab in top_ui::settings::SettingsTab::ALL {
            page = s.open(&page, tab.label());
            // Both views fold purist and developer options (UX-A5).
            if let Some((id, _)) = page.find(Role::DisclosureTriangle, "Show advanced options") {
                s.frame([UiEvent::Accessibility(ActionRequest {
                    action: Action::Click,
                    target_node: id,
                    target_tree: TreeId::ROOT,
                    data: None,
                })]);
                page = s.frame([]);
            }
            if tab == top_ui::settings::SettingsTab::General
                && let Some((id, _)) = page.find(Role::DisclosureTriangle, "Accuracy workarounds")
            {
                s.frame([UiEvent::Accessibility(ActionRequest {
                    action: Action::Click,
                    target_node: id,
                    target_tree: TreeId::ROOT,
                    data: None,
                })]);
                page = s.frame([]);
            }
            for option in options.iter().filter(|o| match tab {
                top_ui::settings::SettingsTab::Controls => {
                    o.category.as_deref() == Some("controls")
                }
                top_ui::settings::SettingsTab::Video => o.category.as_deref() == Some("video"),
                top_ui::settings::SettingsTab::Audio => o.category.as_deref() == Some("audio"),
                top_ui::settings::SettingsTab::General => {
                    matches!(o.category.as_deref(), Some("general" | "hacks") | None)
                }
            }) {
                if let Some((parent, required)) = s.schema.visible_when(&option.key)
                    && s.global
                        .get(parent)
                        .map_or_else(|| s.schema.value(parent), |v| Some(v.as_str()))
                        != Some(required)
                {
                    assert!(!page.shows(&option.label));
                    continue;
                }
                // The SVP clock is a row of one game's settings, on a
                // cartridge with that chip, never of the global window
                // (`svp_clock_row_is_per_game_svp_only_and_integrity_locked`).
                if option.key == top_host_api::SVP_CLOCK_KEY {
                    assert!(!page.shows(&option.label));
                    continue;
                }
                let expected = option
                    .values
                    .iter()
                    .find(|v| v.key == s.schema.value(&option.key).unwrap_or(&option.default))
                    .unwrap();
                if is_toggle(option) {
                    assert_eq!(checked(&page, &option.label), expected.key == "on");
                } else {
                    let control = page.node(Role::ComboBox, &option.label).1;
                    assert_eq!(control.value(), Some(expected.label.as_str()));
                }
                if let Some(value) = option.values.iter().find(|v| *v != expected) {
                    if is_toggle(option) {
                        page = s.click(&page, Role::CheckBox, &option.label);
                        assert_eq!(checked(&page, &option.label), value.key == "on");
                    } else {
                        page = s.select(&page, &option.label, &value.label);
                        assert_eq!(
                            page.node(Role::ComboBox, &option.label).1.value(),
                            Some(value.label.as_str())
                        );
                    }
                    assert_eq!(s.global[&option.key], value.key);
                    let event = HostEvent {
                        at: None,
                        kind: HostEventKind::Option {
                            key: option.key.clone(),
                            value: value.key.clone(),
                        },
                    };
                    let expected = if option.takes_effect_on_load {
                        ApplySetting::NextStart
                    } else if option.enhancement == Some(EnhancementClass::FinalPresentation) {
                        ApplySetting::FinalPresentation(event)
                    } else {
                        ApplySetting::Live(event)
                    };
                    assert_eq!(s.changes.last().unwrap().apply, expected);
                } else {
                    assert!(page.node(Role::ComboBox, &option.label).1.is_disabled());
                    assert!(page.shows("Only one choice is available."));
                }
            }
        }
        // The schema loop toggled "Live example" on; clicking it again turns it off.
        let general = s.click(&page, Role::DisclosureTriangle, "General");
        s.click(&general, Role::CheckBox, "Live example");
        assert_eq!(
            s.changes.last().unwrap().apply,
            ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "live".into(),
                    value: "off".into()
                },
            })
        );
        s.frame(key(Key::Escape, Modifiers::NONE));
        let closed = s.frame([]);
        assert!(!closed.shows("Settings"));
        assert_eq!(
            closed.tree.focus,
            base.node(Role::Button, "Global settings").0
        );
    }

    /// UX-A5 keeps secondary options accessible on demand in both views.
    #[test]
    fn settings_secondary_folds_start_closed_in_both_views() {
        use top_ui::shell::Audience;
        for audience in Audience::ALL {
            let mut s = SettingsScript::new();
            s.audience = audience;
            let base = s.frame([]);
            let page = s.click(&base, Role::Button, "Global settings");
            let general = s.open(&page, "Mega Drive");
            let video = s.click(&general, Role::DisclosureTriangle, "Video");
            let audio = s.click(&video, Role::DisclosureTriangle, "Audio");
            for (state, everyday, advanced) in [
                (&general, "Region", "Console board"),
                (&video, "Video area", "DAC profile"),
                (&audio, "Mix profile", "FM channel 1"),
            ] {
                assert!(state.shows(everyday), "{audience:?}: {everyday}");
                assert!(
                    state
                        .find(Role::DisclosureTriangle, "Show advanced options")
                        .is_some(),
                    "{audience:?}: no fold beside {everyday}"
                );
                assert!(!state.shows(advanced), "{audience:?}: {advanced}");
            }
            let general = s.click(&audio, Role::DisclosureTriangle, "General");
            assert!(!general.shows("Hack choice"));
            let opened = s.click(&general, Role::DisclosureTriangle, "Show advanced options");
            assert!(opened.shows("Console board"));
            assert!(opened.shows("TMSS firmware"));
            assert!(!opened.shows("Hack choice"));
            let hacks = s.click(&opened, Role::DisclosureTriangle, "Accuracy workarounds");
            assert!(hacks.shows("Hack choice"));
        }
    }

    #[test]
    fn settings_custom_mix_starts_at_the_selected_board_levels() {
        let mut s = SettingsScript::new();
        let base = s.frame([]);
        let page = s.click(&base, Role::Button, "Global settings");
        let page = s.open(&page, "Mega Drive");
        let page = s.click(&page, Role::DisclosureTriangle, "Audio");
        let page = s.select(&page, "Mix profile", "Sega CDX (DIN)");
        assert!(!page.shows("PSG volume"));
        s.changes.clear();
        let page = s.select(&page, "Mix profile", "Custom");
        assert_eq!(
            s.changes.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
            [
                "md_custom_board",
                "md_fm_volume",
                "md_psg_volume",
                "md_mix_profile"
            ]
        );
        assert_eq!(
            page.node(Role::ComboBox, "PSG volume").1.value(),
            Some("60%")
        );
        assert_eq!(
            page.node(Role::ComboBox, "FM volume (including DAC)")
                .1
                .value(),
            Some("100%")
        );
        assert_eq!(s.global["md_psg_volume"], "60");
        assert_eq!(s.global["md_custom_board"], "cdx");
        let page = s.select(&page, "PSG volume", "0%");
        assert_eq!(
            page.node(Role::ComboBox, "PSG volume").1.value(),
            Some("0%")
        );
        assert_eq!(s.global["md_psg_volume"], "0");
    }

    #[test]
    fn game_mix_inherits_custom_without_seeding_and_uses_local_bypass_on_explicit_edit() {
        let mut s = SettingsScript::new();
        s.global.extend([
            ("md_mix_profile".to_owned(), "custom".to_owned()),
            ("md_custom_board".to_owned(), "nomad".to_owned()),
            ("md_fm_volume".to_owned(), "120".to_owned()),
            ("md_psg_volume".to_owned(), "150".to_owned()),
        ]);
        s.per_game.insert(
            "cafe-117".into(),
            [
                ("md_mix_profile".into(), "cdx".into()),
                ("md_board_filter".into(), "off".into()),
            ]
            .into(),
        );
        let base = s.frame([]);
        let game = s.click(&base, Role::Button, "Game settings");
        let page = s.click(&game, Role::DisclosureTriangle, "Audio");
        let page = s.click(&page, Role::CheckBox, "Use global for Mix profile");
        assert_eq!(s.changes.len(), 1);
        assert_eq!(
            s.changes[0].apply,
            ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "md_mix_profile".into(),
                    value: "custom".into(),
                },
            })
        );
        assert_eq!(
            page.node(Role::ComboBox, "PSG volume").1.value(),
            Some("150%")
        );
        let page = s.select(&page, "Mix profile", "Sega CDX (DIN)");
        s.changes.clear();
        s.select(&page, "Mix profile", "Custom");
        assert_eq!(s.changes.first().unwrap().key, "md_custom_board");
        assert_eq!(s.changes.last().unwrap().key, "md_mix_profile");
        let game = &s.per_game["cafe-117"];
        assert_eq!(game["md_custom_board"], "cdx");
        assert_eq!(game["md_fm_volume"], "100");
        assert_eq!(game["md_psg_volume"], "59");
        assert_eq!(s.global["md_psg_volume"], "150");
    }

    /// Integrity mode disables this control and says why, and a click on it
    /// changes nothing.
    fn assert_locked(s: &mut SettingsScript, state: &State, role: Role, label: &str) {
        let (id, control) = state.node(role, label);
        assert!(control.is_disabled(), "{label}");
        assert_eq!(
            control.description(),
            Some(
                "Locked by integrity mode, which allows no change to how the machine is emulated."
            )
        );
        s.frame([UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })]);
        assert!(s.changes.is_empty(), "{label}");
    }

    #[test]
    fn settings_overrides_inherit_and_integrity_locks_hacks() {
        let mut s = SettingsScript::new();
        s.integrity = true;
        s.global.insert("md_aperture".into(), "future".into());
        let base = s.frame([]);
        let machine = s.click(&base, Role::Button, "Game settings");
        s.click(&machine, Role::DisclosureTriangle, "Accuracy workarounds");
        let hacks = s.picture();
        hacks.image(
            "hacks",
            "b3ab96de7b5ea3b648d50e9bfdae2e23d5e341e1a27c5877f60d5ca226eb3bd6",
        );
        assert!(hacks.shows(
            "Integrity mode is on, so settings that change how the machine is emulated are locked."
        ));
        assert!(hacks.shows("Locked by integrity mode."));
        assert_locked(&mut s, &hacks, Role::ComboBox, "Hack choice");
        s.integrity = false;
        let unlocked = s.frame([]);
        let menu = s.click(&unlocked, Role::ComboBox, "Hack choice");
        let attempt = menu.action(Role::Button, "B", Action::Click);
        s.integrity = true;
        s.frame([attempt]);
        let locked = s.frame([]);
        assert!(
            !locked
                .tree
                .nodes
                .iter()
                .any(|(_, node)| { node.role() == Role::Button && node.label() == Some("B") })
        );
        assert!(s.changes.is_empty());
        let video = s.click(&locked, Role::DisclosureTriangle, "Video");
        // DAC profile sits in the Player view's advanced fold (UX-A5).
        let video = s.click(&video, Role::DisclosureTriangle, "Show advanced options");
        // It changes the machine, so integrity mode locks it here too.
        for label in ["Strict video", "Use global for Strict video"] {
            assert_locked(&mut s, &video, Role::CheckBox, label);
        }
        assert!(video.shows("Saved value “future” is not available, so Active area is used."));
        assert_eq!(
            video.node(Role::ComboBox, "DAC profile").1.value(),
            Some("Measured (stock Mega Drive colours)")
        );
        let overridden = s.select(&video, "Video area", "Full aperture");
        assert!(matches!(
            s.changes.last().unwrap().apply,
            ApplySetting::FinalPresentation(_)
        ));
        let inherited = s.click(&overridden, Role::CheckBox, "Use global for Video area");
        assert_eq!(
            inherited.node(Role::ComboBox, "Video area").1.value(),
            Some("Active area")
        );
        assert_eq!(
            s.changes.last().unwrap().apply,
            ApplySetting::FinalPresentation(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "md_aperture".into(),
                    value: "active".into()
                },
            })
        );
        assert_eq!(s.changes.last().unwrap().value, None);
        assert_eq!(s.global["md_aperture"], "future");

        // Pin the currently inherited value, then edit the global default.
        let pinned = s.click(&inherited, Role::CheckBox, "Use global for Video area");
        assert_eq!(s.changes.last().unwrap().apply, ApplySetting::Stored);
        let closed = s.click(&pinned, Role::Button, "Done");
        let global = s.click(&closed, Role::Button, "Global settings");
        let md = s.open(&global, "Mega Drive");
        let video = s.click(&md, Role::DisclosureTriangle, "Video");
        s.select(&video, "Video area", "Full aperture");
        assert_eq!(s.changes.last().unwrap().apply, ApplySetting::Stored);
        assert_eq!(s.global["md_aperture"], "aperture");
        assert_eq!(s.per_game["cafe-117"]["md_aperture"], "active");
    }

    #[test]
    fn settings_for_a_game_that_is_not_running_are_stored() {
        let mut s = SettingsScript::new();
        s.running_other = true;
        let base = s.frame([]);
        let game = s.click(&base, Role::Button, "Game settings");
        let video = s.click(&game, Role::DisclosureTriangle, "Video");
        let video = s.click(&video, Role::DisclosureTriangle, "Show advanced options");
        s.select(&video, "Interlace presentation", "Weave");
        assert_eq!(
            s.changes,
            [SettingsChange {
                game: Some("cafe-117".into()),
                key: "md_interlace".into(),
                value: Some("weave".into()),
                apply: ApplySetting::Stored,
            }]
        );
    }

    /// The state of a section's header, and whether it has the focus.
    fn assert_section(state: &State, name: &str, expanded: bool, focused: bool) {
        let (id, header) = state.node(Role::DisclosureTriangle, name);
        assert_eq!(header.is_expanded(), Some(expanded), "{name}");
        assert_eq!(state.tree.focus == id, focused, "{name}");
    }

    /// Half a second: longer than any scroll animation.
    fn settle(s: &mut SettingsScript) -> State {
        for _ in 0..30 {
            s.frame([]);
        }
        s.frame([])
    }

    /// The rows between the dock's heading and its footer, where the pages
    /// scroll.
    fn pages_view(state: &State) -> (f64, f64) {
        let (_, heading) = state
            .tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Label && node.value() == Some("Settings"))
            .unwrap();
        let footer = state.node(Role::ComboBox, "View").1;
        (heading.bounds().unwrap().y1, footer.bounds().unwrap().y0)
    }

    #[test]
    fn settings_sections_open_in_place_one_at_a_time() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        assert_section(&library, "Library", true, true);
        assert_section(&library, "Mega Drive", false, false);
        assert!(library.shows("12 games"));
        let system = s.click(&library, Role::DisclosureTriangle, "Mega Drive");
        assert_section(&system, "Library", false, false);
        assert_section(&system, "Mega Drive", true, true);
        assert_section(&system, "General", true, false);
        assert!(!system.shows("12 games"));

        // One column: each header is under the last one, and the open
        // category's controls are between its header and the next.
        let bounds = |role, name| system.node(role, name).1.bounds().unwrap();
        let header = |name| bounds(Role::DisclosureTriangle, name);
        let region = bounds(Role::ComboBox, "Region");
        assert!(header("Library").y1 <= header("Mega Drive").y0);
        assert!(header("Mega Drive").y1 <= header("General").y0);
        assert!(header("General").y1 <= region.y0);
        assert!(region.y1 <= header("Controls").y0);
        assert!((header("Library").x0 - header("Mega Drive").x0).abs() < 1.);
        assert!((header("General").x0 - header("Controls").x0).abs() < 1.);
        for name in ["Library", "Mega Drive", "General", "Controls"] {
            assert!(
                header(name).height() >= f64::from(top_ui::design::size::CONTROL),
                "{name}"
            );
        }
        for (list, headers) in [
            ("Settings", ["Library", "Mega Drive"]),
            ("Mega Drive settings", ["General", "Controls"]),
        ] {
            let list = system.node(Role::Group, list).1;
            for name in headers {
                let id = system.node(Role::DisclosureTriangle, name).0;
                assert!(list.children().contains(&id), "{name}");
            }
        }
        // Each open section's content takes the name of its header.
        for name in ["Mega Drive", "General"] {
            system.node(Role::Region, name);
        }
        assert!(system.find(Role::Region, "Library").is_none());

        let controls = s.click(&system, Role::DisclosureTriangle, "Controls");
        assert_section(&controls, "General", false, false);
        assert_section(&controls, "Controls", true, true);
        assert_section(&controls, "Mega Drive", true, false);
        assert!(controls.shows("Controller 1"));
        assert!(controls.find(Role::ComboBox, "Region").is_none());
    }

    #[test]
    fn settings_open_headers_fold_and_open_again() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        let system = s.click(&library, Role::DisclosureTriangle, "Mega Drive");
        let video = s.click(&system, Role::DisclosureTriangle, "Video");
        assert!(video.shows("Video area"));
        // Enter and Space press the focused header, as a click does.
        s.frame(key(Key::Enter, Modifiers::NONE));
        let folded = s.frame([]);
        assert_section(&folded, "Video", false, true);
        assert_section(&folded, "Mega Drive", true, false);
        assert!(!folded.shows("Video area"));
        s.frame(key(Key::Space, Modifiers::NONE));
        let video = s.frame([]);
        assert_section(&video, "Video", true, true);
        assert!(video.shows("Video area"));

        let folded = s.click(&video, Role::DisclosureTriangle, "Mega Drive");
        assert_section(&folded, "Mega Drive", false, true);
        assert!(folded.find(Role::DisclosureTriangle, "Video").is_none());
        // The page comes back with the category the player had open.
        let video = s.click(&folded, Role::DisclosureTriangle, "Mega Drive");
        assert_section(&video, "Video", true, false);
        let library = s.click(&video, Role::DisclosureTriangle, "Library");
        let video = s.click(&library, Role::DisclosureTriangle, "Mega Drive");
        assert_section(&video, "Video", true, false);
        assert!(s.changes.is_empty() && s.edits.is_empty());
    }

    #[test]
    fn settings_arrows_move_between_headers_and_leave_the_open_one() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        assert_section(&library, "Library", true, true);
        s.frame(key(Key::ArrowDown, Modifiers::NONE));
        let moved = s.frame([]);
        assert_section(&moved, "Library", true, false);
        assert_section(&moved, "Mega Drive", false, true);
        s.frame(key(Key::Enter, Modifiers::NONE));
        let system = s.frame([]);
        assert_section(&system, "Library", false, false);
        assert_section(&system, "Mega Drive", true, true);

        // Tab enters the section: its categories come first.
        s.frame(key(Key::Tab, Modifiers::NONE));
        assert_section(&s.frame([]), "General", true, true);
        for (direction, name) in [
            (Key::ArrowDown, "Controls"),
            (Key::End, "Audio"),
            (Key::ArrowDown, "Audio"),
            (Key::ArrowUp, "Video"),
            (Key::Home, "General"),
        ] {
            s.frame(key(direction, Modifiers::NONE));
            let state = s.frame([]);
            assert_section(&state, name, name == "General", true);
            assert_section(&state, "General", true, name == "General");
            assert_section(&state, "Mega Drive", true, false);
        }
        // Folded headers without the focus are not Tab stops.
        let general = s.frame([]);
        let region = general.node(Role::ComboBox, "Region").0;
        let focused = s.frame(key(Key::Tab, Modifiers::NONE)).tree.focus;
        assert_ne!(
            focused,
            general.node(Role::DisclosureTriangle, "Controls").0
        );
        assert_eq!(focused, region);
        s.frame(key(Key::Tab, Modifiers::SHIFT));
        s.frame(key(Key::Tab, Modifiers::SHIFT));
        assert_section(&s.frame([]), "Mega Drive", true, true);
        s.frame(key(Key::ArrowUp, Modifiers::NONE));
        assert_section(&s.frame([]), "Library", false, true);
    }

    #[test]
    fn settings_header_click_accepts_the_very_next_arrow_key() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        s.frame([library.action(Role::DisclosureTriangle, "Mega Drive", Action::Click)]);
        s.frame(key(Key::ArrowUp, Modifiers::NONE));
        let system = s.frame([]);
        assert_section(&system, "Library", false, true);
        assert_section(&system, "Mega Drive", true, false);

        let video = s.click(&system, Role::DisclosureTriangle, "Video");
        // The clicked header comes before the open one this time.
        s.frame([video.action(Role::DisclosureTriangle, "General", Action::Click)]);
        s.frame(key(Key::ArrowDown, Modifiers::NONE));
        let general = s.frame([]);
        assert_section(&general, "General", true, false);
        assert_section(&general, "Controls", false, true);
        general.node(Role::ComboBox, "Region");
        // A click takes precedence over a simultaneous keyboard move.
        let click = general.action(Role::DisclosureTriangle, "Video", Action::Click);
        s.frame(
            key(Key::ArrowUp, Modifiers::NONE)
                .into_iter()
                .chain([click]),
        );
        let video = s.frame([]);
        assert_section(&video, "Video", true, true);
        assert!(video.shows("Video area"));
    }

    /// Opening a section scrolls it into view under its header, also when
    /// the long section above it closes at the same time.
    #[test]
    fn settings_opened_section_scrolls_into_view() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        s.controls = Some(controls(false));
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        s.click(&library, Role::DisclosureTriangle, "Mega Drive");
        for (name, role, control) in [
            ("Controls", Role::Button, "Up on port 1"),
            ("Audio", Role::ComboBox, "Mix profile"),
            ("Controls", Role::Button, "Up on port 1"),
        ] {
            let state = s.frame([]);
            s.click(&state, Role::DisclosureTriangle, name);
            let state = settle(&mut s);
            let bounds = |role, name| state.node(role, name).1.bounds().unwrap();
            let header = bounds(Role::DisclosureTriangle, name);
            let control = bounds(role, control);
            let (top, bottom) = pages_view(&state);
            assert!(
                header.y0 >= top && header.y1 <= control.y0 && control.y1 <= bottom,
                "{name}: {header:?} {control:?} in {top}..{bottom}"
            );
        }
    }

    /// "Game settings" on a console's page keeps the category and gives it
    /// the focus, so the category is what has to be in view.
    #[test]
    fn settings_short_dock_shows_the_focused_category_of_a_game() {
        let mut s = SettingsScript::new();
        let base = s.frame([]);
        s.click(&base, Role::Button, "Global settings");
        s.window.follow_game(Some((
            "cafe-117",
            Some("Café 117"),
            Some(top_ui::game_list::System::MegaDrive),
        )));
        s.short = true;
        s.frame([]);
        let system = s.frame([]);
        assert_section(&system, "Mega Drive", true, true);
        let audio = s.click(&system, Role::DisclosureTriangle, "Audio");
        // The script's own opener has the same name, left of the dock.
        let (button, _) = audio
            .tree
            .nodes
            .iter()
            .filter(|(_, node)| {
                node.role() == Role::Button && node.label() == Some("Game settings")
            })
            .max_by(|(_, a), (_, b)| {
                let left = |node: &Node| node.bounds().unwrap().x0;
                left(a).total_cmp(&left(b))
            })
            .unwrap();
        s.frame([UiEvent::Accessibility(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: *button,
            data: None,
        })]);
        let state = settle(&mut s);
        assert_eq!(s.window.game(), Some("cafe-117"));
        assert_section(&state, "Audio", true, true);
        let header = state.node(Role::DisclosureTriangle, "Audio").1;
        let header = header.bounds().unwrap();
        let (top, bottom) = pages_view(&state);
        assert!(
            header.y0 >= top && header.y1 <= bottom,
            "{header:?} in {top}..{bottom}"
        );
    }

    /// A key can move the focus on the very frame that draws the new
    /// section. The header that has the focus is then what has to be in view.
    #[test]
    fn settings_moved_focus_outranks_the_opened_section() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        s.systems = System::CATALOG.to_vec();
        let last = System::CATALOG.last().unwrap().info().short;
        let base = s.frame([]);
        s.click(&base, Role::Button, "Global settings");
        let library = settle(&mut s);
        let in_view = |state: &State, name: &str| {
            let header = state.node(Role::DisclosureTriangle, name).1;
            let header = header.bounds().unwrap();
            let (top, bottom) = pages_view(state);
            header.y0 >= top && header.y1 <= bottom
        };
        assert!(!in_view(&library, last), "the catalogue fits the dock");
        let mut state = library;
        for wait in 0..4 {
            let open = state.action(Role::DisclosureTriangle, last, Action::Click);
            s.frame([open]);
            for _ in 0..wait {
                s.frame([]);
            }
            s.frame(key(Key::Home, Modifiers::NONE));
            let home = settle(&mut s);
            assert_section(&home, "Library", false, true);
            assert_section(&home, last, true, false);
            assert!(in_view(&home, "Library"), "after {wait} frames");
            // Back to the open Library section, with the focus on it.
            state = s.click(&home, Role::DisclosureTriangle, "Library");
            assert!(!in_view(&state, last));
        }
        // The same between two keys.
        s.frame(key(Key::End, Modifiers::NONE));
        s.frame(key(Key::Home, Modifiers::NONE));
        let state = settle(&mut s);
        assert_section(&state, "Library", true, true);
        assert!(in_view(&state, "Library"));

        // Without a key, the section itself comes into view.
        s.click(&state, Role::DisclosureTriangle, last);
        let state = settle(&mut s);
        assert_section(&state, last, true, true);
        assert!(in_view(&state, last) && !in_view(&state, "Library"));
    }

    /// Two consoles with nothing in common: the Mega Drive has the script's
    /// options, and the other one a single General row.
    fn two_consoles() -> (SettingsScript, &'static str) {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let other = System::Snes;
        s.systems.push(other);
        let row = OptionDef {
            key: "other_row".into(),
            label: "Other console's row".into(),
            category: None,
            ..s.schema.options.last().unwrap().clone()
        };
        s.own_schemas.insert(
            other,
            Schema {
                options: vec![row],
                ..Schema::default()
            },
        );
        (s, other.info().short)
    }

    /// egui can lay a frame out twice, and the shell resolves the options
    /// before the first pass. The second one must not take them for those of
    /// the page the first one switched to.
    #[test]
    fn settings_second_pass_keeps_the_new_page_unresolved() {
        let (mut s, other) = two_consoles();
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        let system = s.click(&library, Role::DisclosureTriangle, "Mega Drive");
        let video = s.click(&system, Role::DisclosureTriangle, "Video");
        assert!(video.shows("Video area"));

        s.discard = true;
        let open = video.action(Role::DisclosureTriangle, other, Action::Click);
        let switched = s.frame([open]);
        assert_section(&switched, other, true, true);
        assert!(!switched.shows("Video area"));
        assert!(switched.find(Role::DisclosureTriangle, "Video").is_none());
        let page = s.frame([]);
        assert!(page.shows("Other console's row"));

        // The other console has no Video category to keep open.
        let open = page.action(Role::DisclosureTriangle, "Mega Drive", Action::Click);
        let switched = s.frame([open]);
        assert_section(&switched, "Mega Drive", true, true);
        assert!(!switched.shows("Other console's row"));
        assert!(switched.find(Role::DisclosureTriangle, "General").is_none());
        let video = s.frame([]);
        assert_section(&video, "Video", true, false);
        assert!(video.shows("Video area"));
        assert!(!video.shows("Other console's row"));
        assert!(s.changes.is_empty() && s.edits.is_empty());
    }

    /// The toolbar opens the dock after its place in the pass, so a second
    /// pass is the first to draw it, with options resolved for no page.
    #[test]
    fn settings_dock_opened_between_passes_waits_for_its_options() {
        let (mut s, other) = two_consoles();
        s.open_late = true;
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        let page = s.click(&library, Role::DisclosureTriangle, other);
        assert!(page.shows("Other console's row"));
        // It opens again on the console it was closed on.
        let closed = s.click(&page, Role::Button, "Done");
        s.discard = true;
        let opened = s.frame([closed.action(Role::Button, "Global settings", Action::Click)]);
        assert_section(&opened, other, true, false);
        assert!(!opened.shows("Video area") && !opened.shows("Live example"));
        assert!(opened.find(Role::DisclosureTriangle, "Video").is_none());
        let page = s.frame([]);
        assert_section(&page, other, true, true);
        assert!(page.shows("Other console's row"));
    }

    /// The shell hands the accuracy profile over once per frame.
    #[test]
    fn settings_second_pass_keeps_the_accuracy_profile() {
        let (mut s, other) = two_consoles();
        s.profile = Some(System::Snes);
        // Video is all the console has besides its profile.
        let row = &mut s.own_schemas.get_mut(&System::Snes).unwrap().options[0];
        row.category = Some("video".into());
        let base = s.frame([]);
        let library = s.click(&base, Role::Button, "Global settings");
        let page = s.click(&library, Role::DisclosureTriangle, other);
        assert_section(&page, "General", true, false);
        s.discard = true;
        s.frame([]);
        let page = s.frame([]);
        assert_section(&page, "General", true, false);
        assert_section(&page, "Video", false, false);
    }

    /// The bare cartridge form always starts at its top: after the list of
    /// pages was left at its end, and after the form itself was.
    #[test]
    fn settings_short_dock_opens_the_cartridge_form_at_its_top() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        s.systems = System::CATALOG.to_vec();
        s.cartridge = Some(cartridge("auto", "ROM only, no save", false));
        s.unknown_console = true;
        s.short = true;
        let base = s.frame([]);
        s.click(&base, Role::Button, "Global settings");
        s.frame(key(Key::End, Modifiers::NONE));
        let mut state = settle(&mut s);
        let mut tops = Vec::new();
        for _ in 0..2 {
            s.click(&state, Role::Button, "Done");
            let closed = settle(&mut s);
            s.click(&closed, Role::Button, "Choose a cartridge board…");
            state = settle(&mut s);
            let top = |state: &State| {
                let board = state.node(Role::ComboBox, "Cartridge board").1;
                board.bounds().unwrap().y0
            };
            assert!(top(&state) >= pages_view(&state).0);
            tops.push(top(&state));
            // Leave the form scrolled down.
            let (from, to) = pages_view(&state);
            #[allow(clippy::cast_possible_truncation)]
            let middle = f64::midpoint(from, to) as f32;
            s.frame([UiEvent::PointerMoved([700., middle])]);
            s.frame([UiEvent::Scroll {
                delta: [0., -500.],
                unit: ScrollUnit::Pixel,
                modifiers: Modifiers::NONE,
            }]);
            state = settle(&mut s);
            assert!(top(&state) < tops[0], "the form fits the dock");
        }
        assert!((tops[0] - tops[1]).abs() < 0.5, "{tops:?}");
    }

    #[test]
    fn settings_keyboard_pages_and_menu_escape() {
        let mut s = SettingsScript::new();
        s.frame([]);
        s.frame(key(Key::F2, Modifiers::NONE));
        let opened = s.frame([]);
        // Game settings open on the General tab with Region ready.
        assert_eq!(
            opened.tree.focus,
            opened.node(Role::DisclosureTriangle, "General").0
        );
        let controls = s.click(&opened, Role::DisclosureTriangle, "Controls");
        assert!(controls.shows("Controller 1"));
        let general = s.click(&controls, Role::DisclosureTriangle, "General");
        assert!(general.shows("Region"));
        let mut focused = general;
        let region = focused.node(Role::ComboBox, "Region").0;
        for _ in 0..4 {
            if focused.tree.focus == region {
                break;
            }
            focused = s.frame(key(Key::Tab, Modifiers::NONE));
        }
        assert_eq!(focused.tree.focus, region);
        // Escape in an open menu closes the menu only, and changes nothing.
        s.frame(key(Key::Enter, Modifiers::NONE));
        s.frame([]);
        s.frame(key(Key::ArrowDown, Modifiers::NONE));
        s.frame(key(Key::Escape, Modifiers::NONE));
        let kept = s.frame([]);
        assert!(kept.shows("Settings"));
        assert_eq!(
            kept.node(Role::ComboBox, "Region").1.value(),
            Some("Automatic")
        );
        assert_eq!(kept.tree.focus, kept.node(Role::ComboBox, "Region").0);
        assert!(s.changes.is_empty());
    }

    fn folders() -> LibraryFolders {
        LibraryFolders {
            offline: false,
            own_titles: false,
            pictures: top_ui::settings::LibraryPictures::default(),
            folders: vec![
                Folder {
                    path: "/home/player/Mega Drive".into(),
                    status: "12 games".into(),
                    problem: false,
                },
                Folder {
                    path: "/media/usb/roms".into(),
                    status: "Folder not found.".into(),
                    problem: true,
                },
            ],
            scanning: false,
            note: None,
        }
    }

    #[test]
    fn settings_library_picture_controls_are_focusable_and_emit_edits() {
        use top_ui::settings::PictureCacheLimit;
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let initial = s.frame([]);
        let page = s.click(&initial, Role::Button, "Global settings");
        let checkbox = "Download covers and screenshots";
        let limit = "Picture cache limit";
        let clear = "Clear picture cache";
        let focus = page.action(Role::CheckBox, checkbox, Action::Focus);
        s.frame([focus]);
        let page = s.frame([]);
        assert_eq!(page.tree.focus, page.node(Role::CheckBox, checkbox).0);
        s.frame(key(Key::Tab, Modifiers::NONE));
        let page = s.frame([]);
        assert_eq!(page.tree.focus, page.node(Role::ComboBox, limit).0);
        s.frame(key(Key::Tab, Modifiers::NONE));
        let page = s.frame([]);
        assert_eq!(page.tree.focus, page.node(Role::Button, clear).0);
        let page = s.click(&page, Role::CheckBox, checkbox);
        let page = s.select(&page, limit, "1 GiB");
        s.click(&page, Role::Button, clear);
        assert_eq!(
            s.edits,
            [
                SettingsEdit::Folder(FolderEdit::DownloadPictures(false)),
                SettingsEdit::Folder(FolderEdit::PictureCacheLimit(PictureCacheLimit::GiB1)),
                SettingsEdit::Folder(FolderEdit::ClearPictureCache),
            ]
        );
    }

    #[test]
    fn settings_game_list_page_adds_removes_and_rescans() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let page = s.click(&base, Role::Button, "Global settings");
        // The shell's own page comes first and takes the keyboard.
        assert_eq!(
            page.tree.focus,
            page.node(Role::DisclosureTriangle, "Library").0
        );
        assert!(page.shows("12 games"));
        assert!(page.shows("Folder not found."));
        let page = s.picture();
        page.image(
            "game list page",
            "3a4f02f1d59c52168a595e5904ae0763aa4033d5ddf0182a5f74eaa0fde015e8",
        );
        let page = s.click(&page, Role::CheckBox, "Online game database");
        let page = s.click(&page, Role::CheckBox, "Use database names");
        s.click(&page, Role::Button, "Remove /media/usb/roms");
        // The removed row's button is gone: the focus goes to "Add folder…".
        let page = s.frame([]);
        assert_eq!(page.tree.focus, page.node(Role::Button, "Add folder…").0);
        let page = s.click(&page, Role::Button, "Add folder…");
        let page = s.click(&page, Role::Button, "Rescan");
        // A typed path: Enter adds it and keeps the field, cleared.
        let field = page.action(Role::TextInput, "Or type a folder's path", Action::Focus);
        s.frame([field]);
        s.frame([UiEvent::Commit(" ~/roms ".into())]);
        s.frame(key(Key::Enter, Modifiers::NONE));
        let typed = s.frame([]);
        assert_eq!(
            typed
                .node(Role::TextInput, "Or type a folder's path")
                .1
                .value(),
            Some("")
        );
        assert_eq!(
            typed.tree.focus,
            typed.node(Role::TextInput, "Or type a folder's path").0
        );
        assert_eq!(
            s.edits,
            [
                SettingsEdit::Folder(FolderEdit::OnlineDatabase(false)),
                SettingsEdit::Folder(FolderEdit::DatabaseNames(false)),
                SettingsEdit::Folder(FolderEdit::Remove(1)),
                SettingsEdit::Folder(FolderEdit::Browse),
                SettingsEdit::Folder(FolderEdit::Rescan),
                SettingsEdit::Folder(FolderEdit::Add("~/roms".into())),
            ]
        );
        // The shell's answer is announced; no folder disables Rescan.
        s.library = Some(LibraryFolders {
            note: Some("Added /home/player/roms.".into()),
            ..LibraryFolders::default()
        });
        let empty = s.frame([]);
        assert!(empty.shows("No folders yet."));
        let note = empty.tree.nodes.iter().find(|(_, node)| {
            node.role() == Role::Label && node.value() == Some("Added /home/player/roms.")
        });
        assert_eq!(
            note.and_then(|(_, node)| node.live()),
            Some(egui::accesskit::Live::Polite)
        );
        assert!(empty.node(Role::Button, "Rescan").1.is_disabled());
        // The global Library tab stays reachable alongside overrides.
        s.click(&empty, Role::Button, "Done");
        s.frame(key(Key::F2, Modifiers::NONE));
        let game = s.frame([]);
        game.node(Role::DisclosureTriangle, "Library");
        assert_eq!(
            game.tree.focus,
            game.node(Role::DisclosureTriangle, "General").0
        );
    }

    /// A folder row's widgets are its folder's, not its position's: when
    /// the list changes above a focused Remove, the focus stays with that
    /// folder's Remove and never lands on another folder's (reference 341).
    #[test]
    fn settings_game_list_page_keeps_the_focus_with_its_folder() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        let base = s.frame([]);
        let page = s.click(&base, Role::Button, "Global settings");
        let remove = "Remove /media/usb/roms";
        s.frame([page.action(Role::Button, remove, Action::Focus)]);
        let focused = s.frame([]);
        assert_eq!(focused.tree.focus, focused.node(Role::Button, remove).0);
        let mut shorter = folders();
        shorter.folders.remove(0);
        s.library = Some(shorter);
        s.frame([]);
        let moved = s.frame([]);
        assert_eq!(moved.tree.focus, moved.node(Role::Button, remove).0);
        assert!(s.edits.is_empty());
    }

    fn cartridge(selected: &str, in_use: &str, problem: bool) -> CartridgePage {
        CartridgePage {
            xband: None,
            mdplus: None,
            pcb: None,
            x32cd_pro: None,
            pro: None,
            coprocessor: None,
            sms_family: false,
            a2600_scheme: false,
            a5200_cartridge: false,
            a7800: false,
            neogeo_board: false,
            supports_enhanced_psg: false,
            system: None,
            launch_options: Vec::new(),
            choices: [
                ("auto", "Auto (from the header)"),
                ("rom", "ROM only, no save"),
                ("eeprom-sega-x24c01", "Serial EEPROM, Sega board, X24C01"),
            ]
            .map(|(key, label)| (key.to_owned(), label.to_owned()))
            .to_vec(),
            selected: selected.into(),
            in_use: in_use.into(),
            problem,
        }
    }

    #[test]
    fn settings_cartridge_page_chooses_a_board_for_one_game() {
        let mut s = SettingsScript::new();
        s.library = Some(folders());
        s.cartridge = Some(cartridge(
            "auto",
            "Auto cannot choose: this cartridge uses a save chip or save memory layout, \
             which its header does not fully describe. Choose a board below.",
            true,
        ));
        let base = s.frame([]);
        // A refusal's button opens the game's settings on General, with Cartridge first.
        s.click(&base, Role::Button, "Choose a cartridge board…");
        let page = s.frame([]);
        assert_eq!(
            page.tree.focus,
            page.node(Role::DisclosureTriangle, "General").0
        );
        assert!(page.shows("Cartridge"));
        assert!(page.shows("Café 117 · Mega Drive"));
        page.node(Role::DisclosureTriangle, "Mega Drive");
        let menu = page.node(Role::ComboBox, "Cartridge board").1;
        assert_eq!(menu.value(), Some("Auto (from the header)"));
        assert!(
            menu.description()
                .unwrap()
                .starts_with("Auto cannot choose")
        );
        let page = s.picture();
        page.image(
            "cartridge page",
            "cb72c64307b4a1e31757ef9ae5924e2bff0008a3713d7101d73d16e4a8cf46ce",
        );
        let chosen = s.select(
            &page,
            "Cartridge board",
            "Serial EEPROM, Sega board, X24C01",
        );
        assert_eq!(
            s.edits,
            [SettingsEdit::CartridgeBoard {
                game: "cafe-117".into(),
                choice: "eeprom-sega-x24c01".into(),
            }]
        );
        assert_eq!(
            chosen.tree.focus,
            chosen.node(Role::ComboBox, "Cartridge board").0
        );
        // The General tab still shows console rows right below Cartridge.
        assert!(chosen.shows("Console"));
        // Without a file to read, the game's settings have no such page,
        // and the global settings never do.
        s.click(&chosen, Role::Button, "Done");
        s.cartridge = None;
        s.frame(key(Key::F2, Modifiers::NONE));
        assert!(!s.frame([]).shows("Cartridge"));
    }
    #[test]
    fn settings_cartridge_page_labels_the_xband_modem() {
        let mut s = SettingsScript::new();
        s.cartridge = Some(CartridgePage {
            xband: Some(("XBAND (USA)".into(), "Selected game".into())),
            ..CartridgePage::default()
        });
        let base = s.frame([]);
        s.click(&base, Role::Button, "Choose a cartridge board…");
        assert!(s.frame([]).shows("Modem: XBAND (USA)"));
    }

    #[test]
    fn settings_cartridge_page_keeps_the_32x_cd_status_with_a_shared_battery() {
        let mut s = SettingsScript::new();
        s.cartridge = Some(CartridgePage {
            pcb: Some(top_ui::settings::PcbPage {
                slot: Some(4),
                protected: false,
                occupied: true,
                mounted: false,
            }),
            in_use: "32X CD".into(),
            ..CartridgePage::default()
        });
        let base = s.frame([]);
        s.click(&base, Role::Button, "Choose a cartridge board…");
        let page = s.frame([]);
        assert!(page.shows("32X CD"));
        assert!(page.shows("Battery 4"));
        s.click(&page, Role::Button, "Clear battery file…");
        assert!(
            s.frame([])
                .shows("Battery 4 is shared by every game using it.")
        );
        assert!(s.edits.is_empty());
    }

    fn controls(game: bool) -> ControlsPage {
        let row = |action: &str, keyboard: &str, controller: &str| BindingRow {
            action: action.into(),
            keyboard: Some(keyboard.into()),
            controller: Some(controller.into()),
            ..BindingRow::default()
        };
        let port = |title: &str, device: &str, slot: u8| PortBindings {
            title: title.into(),
            device: Some(device.into()),
            rows: vec![
                row("Up", "Up", &format!("Controller {slot} D-pad up")),
                BindingRow {
                    overrides: game.then(|| "Controller 1 Start, Return".into()),
                    warning: Some("Space is also the Pause / Resume hotkey.".into()),
                    ..row("Start", "Space", &format!("Controller {slot} Start"))
                },
                BindingRow {
                    inactive: slot == 2,
                    keyboard: None,
                    ..row("Mode", "", &format!("Controller {slot} Back"))
                },
            ],
        };
        ControlsPage {
            ports: vec![port("Port 1", "md_pad_1", 1), port("Port 2", "md_pad_2", 2)],
            ..ControlsPage::default()
        }
    }

    /// [`controls`] with a card per port: Controller 1 on port 1, and port
    /// 2's Controller 2 unplugged.
    fn player_controls() -> ControlsPage {
        let mut page = controls(false);
        page.players = vec![
            PlayerCard {
                port: 0,
                slot: Some(0),
                pad: Some(AssignedPad {
                    id: PadDeviceId(3),
                    slot: 0,
                    name: "Arcade Stick".into(),
                    connected: true,
                    glyphs: PadGlyphSet::PlayStation,
                }),
                active: false,
            },
            PlayerCard {
                port: 1,
                slot: Some(1),
                pad: Some(AssignedPad {
                    id: PadDeviceId(4),
                    slot: 1,
                    name: String::new(),
                    connected: false,
                    glyphs: PadGlyphSet::Xbox,
                }),
                active: false,
            },
        ];
        page
    }

    fn open_controls(s: &mut SettingsScript) -> State {
        let base = s.frame([]);
        let opened = s.click(&base, Role::Button, "Global settings");
        let md = s.open(&opened, "Mega Drive");
        s.click(&md, Role::DisclosureTriangle, "Controls")
    }

    /// Each card names its controller and whether it is plugged in; the
    /// pad's label family is a chip, and hot-plug only changes the card.
    #[test]
    fn player_cards_show_each_controller_and_follow_hot_plug() {
        let mut s = SettingsScript::new();
        s.controls = Some(player_controls());
        let page = open_controls(&mut s);
        assert!(page.shows("Player 1"));
        assert!(page.shows("Controller 1 · Arcade Stick · Connected"));
        assert!(page.shows("Shape labels"));
        assert!(page.shows("Controller 2 · Disconnected"));
        // Port 2's controller comes back: the card follows, nothing else.
        let players = &mut s.controls.as_mut().unwrap().players;
        players[1].pad.as_mut().unwrap().connected = true;
        let page = s.frame([]);
        assert!(page.shows("Controller 2 · Connected"));
        assert!(s.edits.is_empty());
    }

    /// "Assign by press" waits for a controller press; the shell answers
    /// with `finish_capture`, as for a row.
    #[test]
    fn assign_by_press_waits_for_the_next_pad_press() {
        let mut s = SettingsScript::new();
        s.controls = Some(player_controls());
        let page = open_controls(&mut s);
        let page = s.click(
            &page,
            Role::Button,
            "Assign a controller to Player 2 by pressing a button on it",
        );
        assert_eq!(s.window.assigning_pad(), Some(1));
        assert_eq!(s.window.capturing(), None);
        assert!(page.shows("Press any button on the controller for Player 2. Escape cancels."));
        s.window
            .finish_capture("Controller 1 now plays as Player 2.");
        let page = s.frame([]);
        assert_eq!(s.window.assigning_pad(), None);
        assert!(page.shows("Controller 1 now plays as Player 2."));
    }

    #[test]
    fn swap_players_is_an_edit() {
        let mut s = SettingsScript::new();
        s.controls = Some(player_controls());
        let page = open_controls(&mut s);
        assert!(page.shows("Swap the controllers of Player 1 and Player 2"));
        s.click(
            &page,
            Role::Button,
            "Swap the controllers of Player 1 and Player 2",
        );
        assert_eq!(
            s.edits,
            [SettingsEdit::Binding(BindingEdit::SwapPlayers(0, 1))]
        );
    }

    /// "Set up all buttons" asks for each row the device uses in turn;
    /// Skip and Back move without a capture, and the end says how many.
    #[test]
    fn guided_setup_walks_the_rows_and_cancels_cleanly() {
        let mut s = SettingsScript::new();
        s.controls = Some(player_controls());
        let page = open_controls(&mut s);
        let page = s.click(&page, Role::Button, "Set up all buttons for Player 2");
        let row = |row| Some(BindingTarget { port: 1, row });
        assert_eq!(s.window.capturing(), row(0));
        assert!(page.shows("Step 1 of 2: press the key or controller button for Up."));
        s.window.finish_capture("Up now presses Up on port 2.");
        let page = s.frame([]);
        // Mode is inactive on port 2, so Start is the last step.
        assert_eq!(s.window.capturing(), row(1));
        assert!(page.shows("Step 2 of 2: press the key or controller button for Start."));
        let page = s.click(&page, Role::Button, "Back");
        assert_eq!(s.window.capturing(), row(0));
        s.click(&page, Role::Button, "Skip");
        assert_eq!(s.window.capturing(), row(1));
        s.window
            .finish_capture("Space now presses Start on port 2.");
        let page = s.frame([]);
        assert_eq!(s.window.capturing(), None);
        assert!(s.window.guided_setup().is_none());
        assert!(page.shows("Space now presses Start on port 2. Setup finished: 2 set, 0 skipped."));

        // Escape (the shell's cancel) ends a second run, keeping its rows.
        let page = s.click(&page, Role::Button, "Set up all buttons for Player 1");
        assert_eq!(
            s.window.capturing(),
            Some(BindingTarget { port: 0, row: 0 })
        );
        s.click(&page, Role::Button, "Skip");
        s.window.cancel_capture("Cancelled.");
        let page = s.frame([]);
        assert_eq!(s.window.capturing(), None);
        assert!(page.shows("Setup cancelled. Buttons set so far are kept."));
        assert!(s.edits.is_empty());
    }

    /// Test mode: the shell marks the pressed row; the card says a control
    /// of its player is pressed, and the row's description says so too.
    #[test]
    fn test_mode_lights_the_pressed_row() {
        let mut s = SettingsScript::new();
        s.controls = Some(player_controls());
        let page = open_controls(&mut s);
        let page = s.click(&page, Role::Button, "Test mode");
        assert!(s.window.testing_controls());
        assert!(page.shows("Press any key or controller button: its row lights up. Escape stops."));
        let controls = s.controls.as_mut().unwrap();
        controls.ports[0].rows[1].pressed = true;
        controls.players[0].active = true;
        let page = s.frame([]);
        assert!(page.shows("Pressed"));
        let (_, start) = page.node(Role::Button, "Start on port 1");
        assert!(
            start
                .description()
                .is_some_and(|d| d.ends_with("Pressed now.")),
            "{:?}",
            start.description()
        );
        s.window.stop_test_mode();
        let page = s.frame([]);
        assert!(!s.window.testing_controls());
        assert!(page.shows("Test mode is off."));
    }

    /// A capture moved a control: the page offers Swap and Keep both.
    #[test]
    fn a_conflict_offers_swap_and_keep_both() {
        let mut s = SettingsScript::new();
        let mut page = player_controls();
        page.conflict = Some(Conflict {
            message: "S now presses A on port 1 and no longer presses B on port 1.".into(),
            can_swap: true,
        });
        s.controls = Some(page);
        let page = open_controls(&mut s);
        assert!(page.shows("S now presses A on port 1 and no longer presses B on port 1."));
        s.click(&page, Role::Button, "Swap");
        assert_eq!(
            s.edits,
            [SettingsEdit::Binding(BindingEdit::ResolveConflict(
                ConflictChoice::Swap
            ))]
        );
        s.edits.clear();
        s.controls
            .as_mut()
            .unwrap()
            .conflict
            .as_mut()
            .unwrap()
            .can_swap = false;
        let page = s.frame([]);
        assert!(page.find(Role::Button, "Swap").is_none());
        s.click(&page, Role::Button, "Keep both");
        assert_eq!(
            s.edits,
            [SettingsEdit::Binding(BindingEdit::ResolveConflict(
                ConflictChoice::KeepBoth
            ))]
        );
    }

    /// The peripheral picker sits in each player's card and lists what
    /// plugs into that port; the chosen one's rows and its "How to use"
    /// card replace the port's own rows there.
    #[test]
    fn settings_input_catalog_selects_adapter_and_captures_its_key() {
        let mut s = SettingsScript::new();
        let mut page = player_controls();
        let adapter = "Saturn keyboard (via adapter)";
        page.catalog.choices.push(PeripheralChoice {
            section: "Homebrew / adapters",
            name: adapter,
            ports: &[0, 1],
        });
        page.catalog.choices.push(PeripheralChoice {
            section: "Mega Drive / 32X / Mega CD",
            name: "Menacer",
            ports: &[1],
        });
        s.controls = Some(page);
        let input = open_controls(&mut s);
        let choices = s.click(&input, Role::ComboBox, "Peripheral for Player 1");
        assert!(choices.shows("Homebrew / adapters"));
        assert!(
            !choices.shows("Menacer"),
            "the Menacer plugs into port 2 only"
        );
        s.click(&choices, Role::Button, adapter);
        assert!(
            s.edits
                .contains(&SettingsEdit::Binding(BindingEdit::SelectPeripheral {
                    port: 0,
                    choice: Some(0)
                }))
        );
        s.edits.clear();
        let input = s.frame([]);
        let choices = s.click(&input, Role::ComboBox, "Peripheral for Player 2");
        s.click(&choices, Role::Button, adapter);
        assert!(
            s.edits
                .contains(&SettingsEdit::Binding(BindingEdit::SelectPeripheral {
                    port: 1,
                    choice: Some(0)
                }))
        );
        let controls = s.controls.as_mut().unwrap();
        controls.catalog.port = 1;
        controls.catalog.selected = Some(PortBindings {
            title: adapter.into(),
            device: None,
            rows: vec![BindingRow {
                action: "A".into(),
                keyboard: Some("A".into()),
                ..BindingRow::default()
            }],
        });
        let keys = s.frame([]);
        assert!(keys.shows("How to use Saturn keyboard (via adapter)"));
        assert!(
            keys.find(Role::Button, "Up on port 2").is_none(),
            "the adapter's rows replace port 2's"
        );
        assert!(keys.find(Role::Button, "Up on port 1").is_some());
        s.click(&keys, Role::Button, "A on saturn keyboard (via adapter)");
        assert_eq!(
            s.window.capturing(),
            Some(BindingTarget {
                port: top_ui::settings::PROFILE_BINDINGS,
                row: 0
            })
        );
    }

    fn live_controller(value: &str) -> ApplySetting {
        ApplySetting::Live(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: "md_pad_1".into(),
                value: value.into(),
            },
        })
    }

    #[test]
    fn settings_mouse_keyboard_rows_use_shared_controls_and_game_inheritance() {
        for game in [false, true] {
            let mut s = SettingsScript::new();
            let mut page = controls(false);
            for port in &mut page.ports {
                port.rows.clear();
            }
            s.controls = Some(page);
            let base = s.frame([]);
            let opened = s.click(
                &base,
                Role::Button,
                if game {
                    "Game settings"
                } else {
                    "Global settings"
                },
            );
            let mut page = if game {
                s.click(&opened, Role::DisclosureTriangle, "Controls")
            } else {
                let md = s.open(&opened, "Mega Drive");
                s.click(&md, Role::DisclosureTriangle, "Controls")
            };
            for (value, label) in [
                ("sega-mouse", "Sega Mouse (2 buttons)"),
                ("mega-mouse", "Mega Mouse (4 buttons)"),
                ("saturn-keyboard", "Saturn keyboard (via adapter)"),
            ] {
                page = s.select(&page, "Controller 1", label);
                let control = page.node(Role::ComboBox, "Controller 1").1;
                assert_eq!(control.value(), Some(label));
                let bounds = control.bounds().unwrap();
                assert!(bounds.height() >= f64::from(top_ui::design::size::CONTROL));
                assert!(
                    control
                        .description()
                        .unwrap()
                        .contains("Choose what is plugged")
                );
                let release = if value == "saturn-keyboard" {
                    "Ctrl+Alt+Esc"
                } else {
                    "Ctrl+Shift+M"
                };
                assert!(page.tree.nodes.iter().any(|(_, node)| {
                    node.value()
                        .or(node.label())
                        .is_some_and(|text| text.contains(release))
                }));
                let change = s.changes.last().unwrap();
                assert_eq!(change.game.as_deref(), game.then_some("cafe-117"));
                assert_eq!(change.key, "md_pad_1");
                assert_eq!(change.value.as_deref(), Some(value));
                assert_eq!(change.apply, live_controller(value));
            }
            let previous_changes = s.changes.len();
            // The session may have restored a different attachment since the previous selection.
            page = s.select(&page, "Controller 1", "Saturn keyboard (via adapter)");
            assert_eq!(s.changes.len(), previous_changes + 1);
            assert_eq!(
                s.changes.last().unwrap().apply,
                live_controller("saturn-keyboard")
            );
            if game {
                s.click(&page, Role::CheckBox, "Use global for Controller 1");
                assert_eq!(s.changes.last().unwrap().value, None);
            }
        }
    }

    #[test]
    fn settings_xband_keyboard_is_a_live_port_two_choice() {
        let mut s = SettingsScript::new();
        let mut page = controls(false);
        for port in &mut page.ports {
            port.rows.clear();
        }
        s.controls = Some(page);
        let base = s.frame([]);
        let opened = s.click(&base, Role::Button, "Global settings");
        let md = s.open(&opened, "Mega Drive");
        let input = s.click(&md, Role::DisclosureTriangle, "Controls");
        let page = s.select(&input, "Controller 2", "XBAND keyboard");
        assert_eq!(
            page.node(Role::ComboBox, "Controller 2").1.value(),
            Some("XBAND keyboard")
        );
        assert!(page.tree.nodes.iter().any(|(_, node)| {
            node.value()
                .or(node.label())
                .is_some_and(|text| text.contains("Ctrl+Alt+Esc"))
        }));
        let change = s.changes.last().unwrap();
        assert_eq!(change.key, "md_pad_2");
        assert_eq!(
            change.apply,
            ApplySetting::Live(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "md_pad_2".into(),
                    value: "xband-keyboard".into()
                },
            })
        );
    }

    #[test]
    fn settings_controls_capture_a_binding_and_keep_the_window() {
        let mut s = SettingsScript::new();
        s.controls = Some(controls(false));
        let base = s.frame([]);
        let opened = s.click(&base, Role::Button, "Global settings");
        let page = s.open(&opened, "Mega Drive");
        let page = s.click(&page, Role::DisclosureTriangle, "Controls");
        assert_eq!(
            page.tree.focus,
            page.node(Role::DisclosureTriangle, "Controls").0
        );
        assert!(page.shows("Space is also the Pause / Resume hotkey."));
        let start = page.node(Role::Button, "Start on port 1").1;
        assert!(start.description().unwrap().starts_with("Keyboard: Space."));
        let page = s.picture();
        page.image(
            "controls page",
            "217205cc7da64b398d289f33a093a651374b01b7fad2e02a93f15c99943ad386",
        );
        let waiting = s.click(&page, Role::Button, "Start on port 1");
        assert_eq!(
            s.window.capturing(),
            Some(BindingTarget { port: 0, row: 1 })
        );
        assert_eq!(
            waiting
                .node(Role::Button, "Start on port 1")
                .1
                .description(),
            Some("Press a key or a controller button. Escape cancels, Delete clears.")
        );
        // Every key is the answer, not a command: Enter, Tab and Escape
        // neither move nor close anything while a row waits.
        for key_name in [Key::Enter, Key::Tab, Key::Escape] {
            s.frame(key(key_name, Modifiers::NONE));
        }
        let still = s.frame([]);
        assert!(still.shows("Settings"));
        assert_eq!(
            s.window.capturing(),
            Some(BindingTarget { port: 0, row: 1 })
        );
        // The shell answers; the press that ended it (here Escape) is
        // swallowed in the next pass too, so the window stays.
        s.window
            .finish_capture("Cancelled. Start on port 1 is unchanged.");
        let done = s.frame(key(Key::Escape, Modifiers::NONE));
        assert!(done.shows("Settings"));
        assert_eq!(s.window.capturing(), None);
        let done = s.frame([]);
        assert_eq!(
            done.tree.focus,
            done.node(Role::Button, "Start on port 1").0
        );
        assert!(done.shows("Cancelled. Start on port 1 is unchanged."));
        // The device menu is the session's own option row.
        let six = s.select(&done, "Controller 1", "6-button pad");
        assert_eq!(
            s.changes.last(),
            Some(&SettingsChange {
                game: None,
                key: "md_pad_1".into(),
                value: Some("6".into()),
                apply: live_controller("6"),
            })
        );
        s.click(&six, Role::Button, "Reset Port 1 to defaults");
        assert_eq!(s.edits, [SettingsEdit::Binding(BindingEdit::Reset(0))]);
        // A 6-button row on a 3-button port says so.
        let mode = six.node(Role::Button, "Mode on port 2").1;
        assert!(
            mode.description()
                .unwrap()
                .contains("The 6-button pad only.")
        );
    }

    /// The reference 342 review's case: with a port's twelve real rows, Tab and the
    /// arrows (which a pad's D-pad sends) move the focus to rows below and
    /// above the visible part of the page. Each newly focused row is
    /// scrolled into view, above the window's footer.
    #[test]
    fn settings_controls_scroll_the_focused_row_into_view() {
        const ACTIONS: [&str; 12] = [
            "Up", "Down", "Left", "Right", "A", "B", "C", "Start", "X", "Y", "Z", "Mode",
        ];
        let port = |title: &str, device: &str| PortBindings {
            title: title.into(),
            device: Some(device.into()),
            rows: ACTIONS
                .map(|action| BindingRow {
                    action: action.into(),
                    keyboard: Some("K".into()),
                    controller: Some("Controller 1 South".into()),
                    ..BindingRow::default()
                })
                .to_vec(),
        };
        let mut s = SettingsScript::new();
        s.controls = Some(ControlsPage {
            ports: vec![port("Port 1", "md_pad_1"), port("Port 2", "md_pad_2")],
            ..ControlsPage::default()
        });
        let base = s.frame([]);
        let opened = s.click(&base, Role::Button, "Global settings");
        let md = s.open(&opened, "Mega Drive");
        s.click(&md, Role::DisclosureTriangle, "Controls");
        let visible = |s: &mut SettingsScript, name: &str| {
            // Let the scroll settle, then compare with the footer.
            let mut state = s.frame([]);
            for _ in 0..30 {
                state = s.frame([]);
            }
            let (id, row) = state.node(Role::Button, name);
            assert_eq!(state.tree.focus, id, "{name}");
            let row = row.bounds().unwrap();
            let done = state.node(Role::Button, "Done").1.bounds().unwrap();
            assert!(
                row.y0 >= 0. && row.y1 <= done.y0,
                "{name}: {row:?} vs {done:?}"
            );
        };
        let mut found = false;
        for _ in 0..80 {
            let state = s.frame(key(Key::Tab, Modifiers::NONE));
            if state.tree.focus == state.node(Role::Button, "Mode on port 2").0 {
                found = true;
                break;
            }
        }
        assert!(found, "Tab never reached Mode on port 2");
        visible(&mut s, "Mode on port 2");
        // Back up with the arrows, as a pad's D-pad does, to the top row.
        let mut found = false;
        for _ in 0..80 {
            let state = s.frame(key(Key::ArrowUp, Modifiers::NONE));
            if state.tree.focus == state.node(Role::Button, "Up on port 1").0 {
                found = true;
                break;
            }
        }
        assert!(found, "the arrows never reached Up on port 1");
        visible(&mut s, "Up on port 1");
    }

    /// The reference 342 review's case: a game whose only Controls override is its
    /// device on a port can still be reset to global.
    #[test]
    fn settings_game_controls_reset_a_device_only_override() {
        let mut s = SettingsScript::new();
        s.controls = Some(controls(false));
        s.per_game.insert(
            "cafe-117".into(),
            [("md_pad_2".to_owned(), "6".to_owned())].into(),
        );
        s.frame([]);
        s.frame(key(Key::F2, Modifiers::NONE));
        let opened = s.frame([]);
        let page = s.click(&opened, Role::DisclosureTriangle, "Controls");
        assert!(
            !page
                .node(Role::Button, "Reset this game to global")
                .1
                .is_disabled()
        );
        s.click(&page, Role::Button, "Reset this game to global");
        assert_eq!(s.edits, [SettingsEdit::Binding(BindingEdit::ResetGame)]);
    }

    #[test]
    fn settings_game_controls_inherit_and_override() {
        let mut s = SettingsScript::new();
        s.controls = Some(controls(true));
        s.frame([]);
        s.frame(key(Key::F2, Modifiers::NONE));
        let opened = s.frame([]);
        let page = s.click(&opened, Role::DisclosureTriangle, "Controls");
        assert!(page.shows("Reset this game to global"));
        let up = page.node(Role::Button, "Up on port 1").1;
        assert!(
            up.description()
                .unwrap()
                .ends_with("From the global settings.")
        );
        let start = page.node(Role::Button, "Start on port 1").1;
        assert!(
            start
                .description()
                .unwrap()
                .contains("This game's own. Global: Controller 1 Start, Return.")
        );
        let page = s.picture();
        page.image(
            "game controls page",
            "c78023849b3d942a4079e623bbe38cbf509271504bc077eb84ac6d5082aa8ab6",
        );
        let page = s.click(&page, Role::Button, "Use global for Start on port 1");
        s.click(&page, Role::Button, "Reset this game to global");
        assert_eq!(
            s.edits,
            [
                SettingsEdit::Binding(BindingEdit::UseGlobal(BindingTarget { port: 0, row: 1 })),
                SettingsEdit::Binding(BindingEdit::ResetGame),
            ]
        );
        // The game's capture is the same, and the shell knows the game.
        let page = s.frame([]);
        s.click(&page, Role::Button, "Up on port 2");
        assert_eq!(
            s.window.capturing(),
            Some(BindingTarget { port: 1, row: 0 })
        );
        assert_eq!(s.window.game(), Some("cafe-117"));
        // Without overrides there is nothing to reset.
        s.window.finish_capture("Up on port 2 is now unbound.");
        s.controls = Some(controls(false));
        let clean = s.frame([]);
        assert!(
            clean
                .node(Role::Button, "Reset this game to global")
                .1
                .is_disabled()
        );
    }

    #[test]
    fn settings_hotkeys_capture_shortcuts() {
        let mut s = SettingsScript::new();
        s.hotkeys = Some(vec![
            HotkeyRow {
                action: "Pause / Resume".into(),
                key: Some("Space".into()),
                warning: None,
            },
            HotkeyRow {
                action: "Take screenshot".into(),
                key: Some("F12".into()),
                warning: Some("F12 also presses Start on port 1.".into()),
            },
        ]);
        let base = s.frame([]);
        let page = s.click(&base, Role::Button, "Global settings");
        assert_eq!(
            page.tree.focus,
            page.node(Role::DisclosureTriangle, "Hotkeys").0
        );
        let shot = page.node(Role::Button, "Take screenshot").1;
        assert_eq!(
            shot.description(),
            Some("Shortcut: F12. F12 also presses Start on port 1.")
        );
        let page = s.click(&page, Role::Button, "Pause / Resume");
        s.frame(key(Key::P, Modifiers::CTRL));
        assert_eq!(
            s.edits,
            [SettingsEdit::Hotkey {
                index: 0,
                shortcut: Some(egui::KeyboardShortcut::new(Modifiers::CTRL, Key::P)),
            }]
        );
        s.window.finish_capture("Pause / Resume is now Ctrl+P.");
        s.frame([]);
        // Escape cancels in the window itself, which stays open.
        let page = s.click(&page, Role::Button, "Take screenshot");
        s.frame(key(Key::Escape, Modifiers::NONE));
        let cancelled = s.frame([]);
        assert!(cancelled.shows("Settings"));
        assert!(cancelled.shows("Cancelled. Take screenshot is unchanged."));
        // Delete clears.
        s.click(&page, Role::Button, "Take screenshot");
        s.frame(key(Key::Delete, Modifiers::NONE));
        assert_eq!(
            s.edits.last(),
            Some(&SettingsEdit::Hotkey {
                index: 1,
                shortcut: None,
            })
        );
    }
}

/// A refusal names the file, says why and what to do, offers the next
/// step first, and keeps the technical detail quieter.
#[test]
fn refusal_dialog_leads_with_its_action() {
    use top_ui::notice::{Answer, Message, ask};
    let mut ui = UiScript::default();
    let lines = vec![
        "This cartridge uses a save chip or save memory layout, which its header does not \
         fully describe, and TopEmu does not guess a board. Choose a cartridge \
         board in this game's settings."
            .to_owned(),
    ];
    let message = Message {
        title: "\u{201c}Synthetic.md\u{201d} did not start",
        lines: &lines,
        detail: Some("MdLoadError::NeedsBoardProfile(SaveDeclaration)"),
        action: Some("Choose a cartridge board…"),
        secondary: None,
        dismiss: None,
    };
    let mut answer = None;
    let frame = |ui: &mut UiScript, events: Vec<UiEvent>, answer: &mut Option<Answer>| {
        ui.frame([720, 400], events, |ui| *answer = Some(ask(ui, &message)))
    };
    frame(&mut ui, vec![], &mut answer);
    let shown = frame(&mut ui, vec![], &mut answer);
    let dialog = shown.node(Role::Dialog, message.title).1;
    assert_eq!(
        dialog.description(),
        Some("Technical detail: MdLoadError::NeedsBoardProfile(SaveDeclaration)")
    );
    assert_eq!(
        shown.tree.focus,
        shown.node(Role::Button, "Choose a cartridge board…").0
    );
    assert!(shown.shows("Technical detail: MdLoadError::NeedsBoardProfile(SaveDeclaration)"));
    shown.image(
        "refusal",
        "83433f7ddc79f8fd0355bc8d2f363b37db3420e9eda9f2223435c67f1a1ea425",
    );
    assert!(matches!(answer, Some(Answer::Open)));
    frame(
        &mut ui,
        key(Key::Enter, Modifiers::NONE).to_vec(),
        &mut answer,
    );
    assert!(matches!(answer, Some(Answer::Action(_))), "{answer:?}");
    // Escape is Done, as for every notice.
    let mut ui = UiScript::default();
    frame(&mut ui, vec![], &mut answer);
    frame(
        &mut ui,
        key(Key::Escape, Modifiers::NONE).to_vec(),
        &mut answer,
    );
    assert!(matches!(answer, Some(Answer::Done)), "{answer:?}");
}

#[test]
fn companion_import_can_be_cancelled_from_the_keyboard() {
    let mut script = UiScript::default();
    let mut cancelled = false;
    let mut frame = |events| {
        script.frame([720, 400], events, |ui| {
            cancelled = top_ui::notice::importing(ui, "Soundtrack.cue");
        })
    };
    frame(vec![]);
    let shown = frame(vec![]);
    assert_eq!(
        shown.tree.focus,
        shown.node(Role::Button, "Cancel launch").0
    );
    frame(key(Key::Enter, Modifiers::NONE).to_vec());
    assert!(cancelled);
}

#[test]
fn notice_mdplus_escape_is_cancel_and_prompt_is_named() {
    use top_ui::notice::{MdPlusAnswer, mdplus_pairing};
    let mut ui = UiScript::default();
    let mut answer = None;
    ui.frame([720, 400], vec![], |ui| {
        answer = mdplus_pairing(ui, "Concert", "Concert.cue");
    });
    let frame = ui.frame([720, 400], vec![], |ui| {
        answer = mdplus_pairing(ui, "Concert", "Concert.cue");
    });
    let dialog = frame.node(Role::Dialog, "Play Concert with MD+ music?").1;
    assert!(
        dialog
            .description()
            .unwrap()
            .starts_with("Concert.cue is next to the game.")
    );
    ui.frame(
        [720, 400],
        key(Key::Escape, Modifiers::NONE).to_vec(),
        |ui| answer = mdplus_pairing(ui, "Concert", "Concert.cue"),
    );
    assert_eq!(answer, Some(MdPlusAnswer::Cancel));
}

#[test]
fn library_system_counts_follow_search_and_recents_and_keep_zero_rows() {
    let mut library = LibraryScript::new();
    let first = library.frame([]);
    let md = "Sega - Mega Drive - Genesis";
    let cd = "Sega - Mega CD & Sega CD";
    assert!(first.shows("All Games, 120 games"));
    assert!(first.shows(&format!("{md}, 60 games")));
    assert!(!first.shows("Sega - SC-3000, 0 games"));

    let select = first.action(Role::Button, &format!("{md}, 60 games"), Action::Click);
    let filtered = library.frame([select]);
    assert_eq!(filtered.list_size(), 60);
    assert!(filtered.shows("60 of 120 games"));
    let recent = filtered.action(Role::Button, "Recently played", Action::Click);
    let recent = library.frame([recent]);
    assert_eq!(recent.list_size(), 1);
    let recent = library.frame([]);
    assert!(recent.shows("All Games, 2 games"));
    assert!(recent.shows(&format!("{md}, 1 game")));
    assert!(recent.shows(&format!("{cd}, 1 game")));

    library.frame(key(Key::F, Modifiers::COMMAND));
    library.frame([UiEvent::Text("009".into())]);
    let searched = library.frame([]);
    assert_eq!(searched.list_size(), 0);
    assert!(searched.shows(&format!("{md}, 0 games")));
    let cd = searched.action(Role::Button, &format!("{cd}, 1 game"), Action::Click);
    let shown = library.frame([cd]);
    assert_eq!(shown.list_size(), 1);
    assert!(shown.shows("Café 009"));
    let all = shown.action(Role::Button, "All Games, 1 game", Action::Click);
    let all = library.frame([all]);
    assert!(all.node(Role::Button, "Café 009").1.is_selected().unwrap());
}

#[test]
fn library_system_keyboard_navigation_keeps_the_collection_focus() {
    let mut shelf = Shelf::japanese();
    let (all, _) = shelf.frame(vec![]);
    let focus = all.action(Role::Button, "Bare Knuckle", Action::Focus);
    shelf.frame(vec![focus]);
    let (next, _) = shelf.frame(key(Key::PageDown, Modifiers::COMMAND).into());
    assert_eq!(next.tree.focus, next.node(Role::Button, "Bare Knuckle").0);
    assert_eq!(shelf.list.view.system, System::MegaCd);
    let (next, _) = shelf.frame(key(Key::PageDown, Modifiers::COMMAND).into());
    assert_eq!(next.tree.focus, next.node(Role::Button, "ぷよぷよ").0);
    assert_eq!(shelf.list.view.system, System::MegaDrive);

    let (systems, _) = shelf.frame(key(Key::ArrowLeft, Modifiers::NONE).into());
    assert_eq!(
        systems.tree.focus,
        systems
            .node(Role::Button, "Sega - Mega Drive - Genesis, 2 games")
            .0
    );
    let (systems, _) = shelf.frame(key(Key::Home, Modifiers::NONE).into());
    assert_eq!(
        systems.tree.focus,
        systems.node(Role::Button, "All Games, 4 games").0
    );
    let (fold, _) = shelf.frame(key(Key::ArrowUp, Modifiers::NONE).into());
    assert_eq!(
        fold.tree.focus,
        fold.node(Role::Button, "Open systems sidebar").0
    );
    let (systems, _) = shelf.frame(key(Key::ArrowDown, Modifiers::NONE).into());
    assert_eq!(
        systems.tree.focus,
        systems.node(Role::Button, "All Games, 4 games").0
    );
    let (back, command) = shelf.frame(key(Key::Escape, Modifiers::NONE).into());
    assert_eq!(back.tree.focus, back.node(Role::Button, "ぷよぷよ").0);
    assert_eq!(command, None);
}

#[test]
fn library_view_switch_is_one_tab_stop_and_keeps_selection() {
    let mut shelf = Shelf::japanese();
    let initial = shelf.frame(vec![]).0;
    assert_eq!(shelf.list.view.mode, ViewMode::Table);
    let (_, group) = initial.node(Role::RadioGroup, "View");
    for name in ["Table view", "Grid view", "List view"] {
        assert!(
            group
                .children()
                .contains(&initial.node(Role::RadioButton, name).0)
        );
    }
    let focus = initial.action(Role::Button, "Puyo Puyo 2", Action::Focus);
    shelf.frame(vec![focus]);

    let list = shelf.click(Role::RadioButton, "List view");
    assert!(
        list.node(Role::Button, "Puyo Puyo 2")
            .1
            .is_selected()
            .unwrap()
    );
    assert_eq!(list.tree.focus, list.node(Role::RadioButton, "List view").0);
    let grid = shelf.frame(key(Key::ArrowLeft, Modifiers::NONE).into()).0;
    assert_eq!(grid.tree.focus, grid.node(Role::RadioButton, "Grid view").0);
    let table = shelf.frame(key(Key::ArrowLeft, Modifiers::NONE).into()).0;
    assert!(
        table
            .node(Role::Button, "Puyo Puyo 2")
            .1
            .is_selected()
            .unwrap()
    );
    assert_eq!(
        table.tree.focus,
        table.node(Role::RadioButton, "Table view").0
    );
    let grid = shelf.frame(key(Key::ArrowRight, Modifiers::NONE).into()).0;
    assert_eq!(grid.tree.focus, grid.node(Role::RadioButton, "Grid view").0);
    let list = shelf.frame(key(Key::ArrowRight, Modifiers::NONE).into()).0;
    assert_eq!(list.tree.focus, list.node(Role::RadioButton, "List view").0);

    let (game, _) = shelf.frame(key(Key::Tab, Modifiers::NONE).into());
    assert_eq!(game.tree.focus, game.node(Role::Button, "Puyo Puyo 2").0);
    let (_, command) = shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    assert_eq!(command, Some(GameListCommand::Launch(GameId(3))));
}

#[test]
fn a_header_name_finds_its_game_in_the_filter() {
    let mut shelf = Shelf::default();
    let game = |id, title: &str, header: Option<&str>| Game {
        id: GameId(id),
        details: top_ui::game_list::CartridgeDetails {
            header_name: header.map(str::to_owned),
            ..Default::default()
        },
        sha1: None,
        title: title.into(),
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
    };
    shelf.list.set_games([
        game(1, "track-04", Some("COPPERLINE RALLY")),
        game(2, "Night Build", None),
    ]);
    let found = shelf.filter("copper rally");
    assert_eq!(found.list_size(), 1);
    assert_eq!(found.item("track-04").position_in_set(), Some(0));
    assert_eq!(shelf.filter("mega").list_size(), 2);
}

#[test]
fn a_sorted_table_with_a_hidden_column_launches_the_row_shown() {
    let mut shelf = Shelf::japanese();
    shelf.list.view.toggle(top_ui::game_list::Column::Region);
    shelf.click(Role::Button, "Title");
    let sorted = shelf.frame(vec![]).0;
    assert!(sorted.find(Role::Button, "Region").is_none());
    assert_eq!(
        sorted.node(Role::Button, "Title").1.sort_direction(),
        Some(SortDirection::Descending)
    );
    // Descending by title puts the hiragana and katakana names first.
    assert_eq!(sorted.item("Bare Knuckle").position_in_set(), Some(3));
    let focus = sorted.action(Role::Button, "Bare Knuckle", Action::Focus);
    shelf.frame(vec![focus]);
    let (_, command) = shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    assert_eq!(command, Some(GameListCommand::Launch(GameId(1))));
}

#[test]
fn a_focused_header_opens_the_column_chooser_by_key_and_by_pad() {
    let pad = |key| {
        [true, false].map(|pressed| UiEvent::PadKey {
            key,
            pressed,
            modifiers: Modifiers::COMMAND,
        })
    };
    let ways: [Vec<UiEvent>; 2] = [key(Key::F10, Modifiers::SHIFT).into(), pad(Key::I).into()];
    for open in ways {
        let mut shelf = Shelf::japanese();
        let first = shelf.frame(vec![]).0;
        let details = shelf.list.view.details_open;
        let header = first.action(Role::Button, "Title", Action::Focus);
        let focused = shelf.frame(vec![header]).0;
        assert_eq!(
            focused.node(Role::Button, "Title").1.description(),
            Some("Press Shift+F10 to choose the columns.")
        );
        shelf.frame(open);
        // The menu measures itself, then takes the focus.
        shelf.frame(vec![]);
        let menu = shelf.frame(vec![]).0;
        assert_eq!(shelf.list.view.details_open, details);
        assert_eq!(menu.tree.focus, menu.node(Role::CheckBox, "System").0);

        let next = shelf.frame(key(Key::ArrowDown, Modifiers::NONE).into()).0;
        assert_eq!(next.tree.focus, next.node(Role::CheckBox, "Title").0);
        shelf.frame(key(Key::ArrowDown, Modifiers::NONE).into());
        shelf.frame(key(Key::Enter, Modifiers::NONE).into());
        let shown = shelf.frame(vec![]).0;
        assert!(shown.find(Role::Button, "Header name").is_some());

        shelf.frame(key(Key::Escape, Modifiers::NONE).into());
        let closed = shelf.frame(vec![]).0;
        assert!(closed.find(Role::CheckBox, "Title").is_none());
        assert_eq!(closed.tree.focus, closed.node(Role::Button, "Title").0);
    }
}

#[test]
fn hiding_the_column_of_the_open_chooser_returns_to_the_list() {
    let mut shelf = Shelf::japanese();
    let first = shelf.frame(vec![]).0;
    shelf.frame(vec![first.action(Role::Button, "Title", Action::Focus)]);
    shelf.frame(key(Key::F10, Modifiers::SHIFT).into());
    shelf.frame(vec![]);
    shelf.frame(vec![]);
    let next = shelf.frame(key(Key::ArrowDown, Modifiers::NONE).into()).0;
    assert_eq!(next.tree.focus, next.node(Role::CheckBox, "Title").0);
    shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    // The next pass is idle: the list has to be listening already.
    let hidden = shelf.frame(vec![]).0;
    assert!(hidden.find(Role::Button, "Title").is_none());
    assert!(hidden.find(Role::CheckBox, "Title").is_none());
    assert!(hidden.text_input.is_some_and(|t| t.type_ahead));
}

#[test]
fn a_click_on_a_column_edge_does_not_sort() {
    let mut shelf = Shelf::japanese();
    let first = shelf.frame(vec![]).0;
    let title = first.node(Role::Button, "Title").1.bounds().unwrap();
    for offset in [-2., 2.] {
        #[allow(clippy::cast_possible_truncation)]
        let pos = [(title.x1 + offset) as f32, (title.y0 + 10.) as f32];
        shelf.frame(vec![UiEvent::PointerMoved(pos)]);
        for pressed in [true, false] {
            shelf.frame(vec![UiEvent::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        let after = shelf.frame(vec![]).0;
        // Still the sort the library starts with.
        assert_eq!(
            after.node(Role::Button, "Title").1.sort_direction(),
            Some(SortDirection::Ascending)
        );
        assert_eq!(after.node(Role::Button, "Size").1.sort_direction(), None);
    }
}

#[test]
fn typing_behind_the_hacks_window_does_not_filter_the_library() {
    let mut shelf = Shelf::japanese();
    let mut hacks = top_ui::hacks::Browser::default();
    let mut frame = |events: Vec<UiEvent>, window: bool| {
        shelf.ui.frame([720, 340], events, |ui| {
            let _ = shelf.list.show(ui);
            if window {
                let _ = hacks.show(ui, "Bare Knuckle", &[], "", false);
            }
        })
    };
    let first = frame(vec![], false);
    assert!(first.text_input.is_some_and(|t| t.type_ahead));
    let row = first.action(Role::Button, "Bare Knuckle", Action::Focus);
    // At once, or an idle frame would leave the device listening.
    assert_eq!(frame(vec![row], true).text_input, None);
    assert_eq!(frame(vec![], true).text_input, None);
    let typed = frame(vec![UiEvent::Commit("p".into())], true);
    assert_eq!(typed.node(Role::TextInput, "Filter").1.value(), Some(""));

    // The window closes and the list listens again, also at once.
    let closed = frame(vec![], false);
    assert!(closed.text_input.is_some_and(|t| t.type_ahead));
    let typed = frame(vec![UiEvent::Commit("p".into())], false);
    assert_eq!(typed.node(Role::TextInput, "Filter").1.value(), Some("p"));
}

#[test]
fn library_views_share_sort_direction_and_column() {
    let mut shelf = Shelf::japanese();
    shelf.click(Role::Button, "Size");
    let list = shelf.click(Role::RadioButton, "List view");
    let sort = list.action(Role::Button, "Sort: Size ↑", Action::Focus);
    shelf.frame(vec![sort]);
    shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    let menu = shelf.frame(vec![]).0;
    for name in [
        "System",
        "Title",
        "Header name",
        "Size",
        "Region",
        "Compatibility",
        "Last played",
    ] {
        menu.node(Role::MenuItem, name);
    }
    assert_eq!(menu.tree.focus, menu.node(Role::MenuItem, "Size").0);
    let (region, _) = shelf.frame(key(Key::ArrowDown, Modifiers::NONE).into());
    assert_eq!(region.tree.focus, region.node(Role::MenuItem, "Region").0);
    shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    let ascending = shelf.frame(vec![]).0;
    assert_eq!(ascending.item("ぷよぷよ").position_in_set(), Some(0));
    shelf.click(Role::Button, "Sort: Region ↑");
    let descending = shelf.click(Role::MenuItem, "Region");
    descending.node(Role::Button, "Sort: Region ↓");

    let table = shelf.click(Role::RadioButton, "Table view");
    assert_eq!(
        table.node(Role::Button, "Region").1.sort_direction(),
        Some(SortDirection::Descending)
    );
}

#[test]
fn library_shortcuts_return_focus_from_controls_that_disappear() {
    let mut shelf = Shelf::japanese();
    let initial = shelf.frame(vec![]).0;
    let select = initial.action(Role::Button, "Puyo Puyo 2", Action::Focus);
    shelf.frame(vec![select]);

    let list = shelf.click(Role::RadioButton, "List view");
    let sort = list.action(Role::Button, "Sort: Title ↑", Action::Focus);
    let list = shelf.frame(vec![sort]).0;
    assert_eq!(list.tree.focus, list.node(Role::Button, "Sort: Title ↑").0);
    let grid = shelf.frame(key(Key::Num2, Modifiers::COMMAND).into()).0;
    assert_eq!(grid.tree.focus, grid.node(Role::Button, "Sort: Title ↑").0);
    let (table, command) = shelf.frame(key(Key::Num1, Modifiers::COMMAND).into());
    assert_eq!(table.tree.focus, table.node(Role::Button, "Puyo Puyo 2").0);
    assert_eq!(command, None);

    let header = table.action(Role::Button, "Title", Action::Focus);
    let table = shelf.frame(vec![header]).0;
    assert_eq!(table.tree.focus, table.node(Role::Button, "Title").0);
    let (list, command) = shelf.frame(key(Key::Num3, Modifiers::COMMAND).into());
    assert_eq!(list.tree.focus, list.node(Role::Button, "Puyo Puyo 2").0);
    assert_eq!(command, None);
}

#[test]
fn library_shortcuts_keep_the_empty_collection_focused() {
    let mut shelf = Shelf::default();
    let initial = shelf.frame(vec![]).0;
    let focus = initial.action(Role::Button, "Add folder…", Action::Focus);
    shelf.frame(vec![focus]);

    for key_code in [Key::Num3, Key::Num1] {
        let (state, command) = shelf.frame(key(key_code, Modifiers::COMMAND).into());
        assert_eq!(state.tree.focus, state.node(Role::Button, "Add folder…").0);
        assert_eq!(command, None);
    }
}

/// UX-A5: the System column steps aside while one system is shown and
/// comes back for Recently played; the stored preference is kept.
#[test]
fn library_hides_the_system_column_for_a_single_system() {
    let mut shelf = Shelf::japanese();
    let all = shelf.frame(vec![]).0;
    assert!(all.find(Role::Button, "System").is_some());
    shelf.list.view.system = System::MegaDrive;
    shelf.frame(vec![]);
    let one = shelf.frame(vec![]).0;
    assert!(one.find(Role::Button, "System").is_none());
    assert!(one.find(Role::Button, "Title").is_some());
    assert!(
        shelf.list.view.columns[top_ui::game_list::Column::System as usize].visible,
        "the preference itself is unchanged"
    );
    let recent = shelf.click(Role::Button, "Recently played");
    assert!(recent.find(Role::Button, "System").is_some());
}

/// UX-A5: Recently played is a systems-sidebar entry right under All
/// Games, and Refresh is a compact icon button with a spoken name.
#[test]
fn recently_played_sits_under_all_games_and_refresh_is_an_icon() {
    let mut shelf = Shelf::japanese();
    shelf.list.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    shelf.frame(vec![]);
    let state = shelf.frame(vec![]).0;
    let all = state
        .node(Role::Button, "All Games, 4 games")
        .1
        .bounds()
        .unwrap();
    let (_, recent) = state.node(Role::Button, "Recently played");
    assert_eq!(recent.toggled(), Some(egui::accesskit::Toggled::False));
    let recent = recent.bounds().unwrap();
    let filter = state.node(Role::TextInput, "Filter").1.bounds().unwrap();
    assert!(recent.y0 >= all.y1 - 0.5, "{recent:?} under {all:?}");
    assert!(recent.x1 <= filter.x0, "in the systems sidebar");
    let refresh = state
        .node(Role::Button, "Refresh library and clear the search")
        .1;
    assert!(!refresh.is_disabled());
    let bounds = refresh.bounds().unwrap();
    assert!(bounds.x1 - bounds.x0 < 40., "an icon button: {bounds:?}");
    assert!(!state.shows("Refresh"));
}

#[test]
fn library_shortcuts_keep_shared_toolbar_controls_focused() {
    let mut shelf = Shelf::japanese();
    shelf.list.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    for (role, label) in [
        (Role::TextInput, "Filter"),
        (Role::Button, "Recently played"),
        (Role::Button, "Filters"),
        (Role::Button, "Refresh library and clear the search"),
    ] {
        let table = shelf.frame(vec![]).0;
        let focus = table.action(role, label, Action::Focus);
        shelf.frame(vec![focus]);
        for key_code in [Key::Num2, Key::Num3, Key::Num1] {
            let frame = shelf.frame(key(key_code, Modifiers::COMMAND).into()).0;
            assert_eq!(frame.tree.focus, frame.node(role, label).0, "{label}");
        }
    }
}

#[test]
fn library_grid_moves_in_two_dimensions_at_ragged_edges() {
    let mut shelf = Shelf::default();
    shelf.list.view.mode = ViewMode::Grid;
    shelf.list.set_games((0..8).map(|id| Game {
        id: GameId(id),
        title: format!("Tile {id}"),
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
        sha1: None,
        details: top_ui::game_list::CartridgeDetails::default(),
    }));
    let first = shelf.frame(vec![]).0;
    let bounds = |name| first.node(Role::Button, name).1.bounds().unwrap();
    assert!(bounds("Tile 0").x1 < bounds("Tile 1").x0);
    assert!((bounds("Tile 0").y0 - bounds("Tile 2").y0).abs() < 0.1);
    assert!(bounds("Tile 3").y0 > bounds("Tile 0").y1);

    let focus = first.action(Role::Button, "Tile 2", Action::Focus);
    shelf.frame(vec![focus]);
    for (key_code, selected) in [
        (Key::ArrowDown, "Tile 5"),
        (Key::ArrowDown, "Tile 7"),
        (Key::ArrowDown, "Tile 7"),
        (Key::ArrowRight, "Tile 7"),
        (Key::ArrowUp, "Tile 4"),
        (Key::PageUp, "Tile 1"),
        (Key::PageUp, "Tile 1"),
        (Key::PageDown, "Tile 4"),
        (Key::PageDown, "Tile 7"),
        (Key::PageDown, "Tile 7"),
        (Key::ArrowUp, "Tile 4"),
        (Key::ArrowLeft, "Tile 3"),
        (Key::ArrowLeft, "All Games, 8 games"),
        (Key::ArrowRight, "Tile 3"),
    ] {
        let events = match key_code {
            Key::PageUp | Key::PageDown => key(key_code, Modifiers::NONE),
            _ => [true, false].map(|pressed| UiEvent::PadKey {
                key: key_code,
                pressed,
                modifiers: Modifiers::NONE,
            }),
        };
        shelf.frame(events.into());
        let (frame, command) = shelf.frame(vec![]);
        assert_eq!(
            frame.tree.focus,
            frame.node(Role::Button, selected).0,
            "{key_code:?}"
        );
        assert_eq!(command, None);
    }
    let (_, command) = shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    assert_eq!(command, Some(GameListCommand::Launch(GameId(3))));
}

#[test]
fn library_grid_zoom_keeps_the_selected_game() {
    let mut shelf = Shelf::japanese();
    let (table, _) = shelf.frame(vec![]);
    let focus = table.action(Role::Button, "Puyo Puyo 2", Action::Focus);
    shelf.frame(vec![focus]);
    let (grid, _) = shelf.frame(key(Key::Num2, Modifiers::COMMAND).into());
    assert_eq!(shelf.list.view.mode, ViewMode::Grid);
    let selected = "Puyo Puyo 2";
    assert_eq!(grid.tree.focus, grid.node(Role::Button, selected).0);

    let (larger, _) = shelf.frame(key(Key::Plus, Modifiers::COMMAND).into());
    assert_eq!(shelf.list.view.tile, TileSize::Large);
    assert_eq!(larger.tree.focus, larger.node(Role::Button, selected).0);
    shelf.frame(vec![
        UiEvent::PointerMoved([400., 190.]),
        UiEvent::Scroll {
            delta: [0., -1.],
            unit: ScrollUnit::Line,
            modifiers: Modifiers::COMMAND,
        },
    ]);
    assert_eq!(shelf.list.view.tile, TileSize::Medium);
    let (smaller, _) = shelf.frame(key(Key::Minus, Modifiers::COMMAND).into());
    assert_eq!(shelf.list.view.tile, TileSize::Small);
    assert_eq!(smaller.tree.focus, smaller.node(Role::Button, selected).0);

    shelf.ui.tick += 12;
    let pixel = || UiEvent::Scroll {
        delta: [0., 8.],
        unit: ScrollUnit::Pixel,
        modifiers: Modifiers::COMMAND,
    };
    shelf.frame(vec![pixel(), pixel()]);
    assert_eq!(shelf.list.view.tile, TileSize::Small);
    shelf.frame(vec![pixel()]);
    assert_eq!(shelf.list.view.tile, TileSize::Medium);
    for _ in 0..4 {
        shelf.frame(vec![pixel()]);
        assert_eq!(shelf.list.view.tile, TileSize::Medium);
    }
    shelf.ui.tick += 12;
    let (larger, _) = shelf.frame(vec![pixel(), pixel(), pixel()]);
    assert_eq!(shelf.list.view.tile, TileSize::Large);
    assert_eq!(larger.tree.focus, larger.node(Role::Button, selected).0);

    // SDL also reports fractional trackpad movement in line units.
    shelf.ui.tick += 12;
    let line = || UiEvent::Scroll {
        delta: [0., -0.5],
        unit: ScrollUnit::Line,
        modifiers: Modifiers::COMMAND,
    };
    shelf.frame(vec![line()]);
    assert_eq!(shelf.list.view.tile, TileSize::Large);
    shelf.frame(vec![line(), line(), line()]);
    assert_eq!(shelf.list.view.tile, TileSize::Medium);
}

#[test]
fn library_grid_tooltips_name_the_game_and_tested_compatibility() {
    let mut shelf = Shelf::default();
    shelf.list.view.mode = ViewMode::Grid;
    shelf
        .list
        .set_games([("Crown", 1), ("River", 2)].map(|(title, id)| Game {
            id: GameId(u64::from(id)),
            title: title.into(),
            catalogue_system: System::MegaDrive,
            system: Some("Mega Drive".into()),
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: None,
            sha1: Some([id; 20]),
            details: top_ui::game_list::CartridgeDetails::default(),
        }));
    shelf.list.set_database(
        [(
            [1; 20],
            DatabaseGame {
                compatibility: Some(Compatibility {
                    state: Compat::Playable,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )]
        .into(),
    );
    let grid = shelf.frame(vec![]).0;
    for (title, show_state) in [("Crown", true), ("River", false)] {
        let tile = grid.node(Role::Button, title).1.bounds().unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let pointer = [f64::midpoint(tile.x0, tile.x1) as f32, tile.y0 as f32 + 20.];
        shelf.frame(vec![UiEvent::PointerMoved(pointer)]);
        shelf.ui.tick += 60;
        // The tooltip measures its contents before drawing them.
        shelf.frame(vec![]);
        let tooltip = shelf.frame(vec![]).0;
        assert!(
            tooltip.tree.nodes.iter().any(|(_, node)| {
                node.role() == Role::Label
                    && (node.label() == Some(title) || node.value() == Some(title))
            }),
            "missing tooltip title {title}"
        );
        assert_eq!(tooltip.shows("Playable"), show_state);
        assert!(!tooltip.shows("Untested"));
    }
}

#[test]
fn library_filters_and_chips_follow_the_keyboard_focus_order() {
    let mut shelf = Shelf::japanese();
    shelf.list.view.mode = ViewMode::List;
    shelf.list.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    shelf.list.set_cartridge_hashes(
        GameId(0),
        top_ui::game_list::CartridgeHashes {
            crc32: 0,
            md5: [1; 16],
            sha1: [1; 20],
        },
        true,
    );
    shelf.list.set_database(
        [(
            [1; 20],
            DatabaseGame {
                compatibility: Some(Compatibility {
                    state: Compat::Playable,
                    ..Default::default()
                }),
                hacks: vec![top_ui::game_list::DatabaseHack {
                    id: "colour".into(),
                    name: "Colour patch".into(),
                    base_sha1: [1; 20],
                }],
                ..Default::default()
            },
        )]
        .into(),
    );

    let before = shelf.frame(vec![]).0;
    shelf.frame(vec![before.action(Role::Button, "ぷよぷよ", Action::Focus)]);
    let menu = shelf.click(Role::Button, "Filters");
    menu.node(Role::CheckBox, "Japan");
    menu.node(Role::CheckBox, "Untested");
    menu.node(Role::CheckBox, "Has cheats");
    let filtered = shelf.click(Role::CheckBox, "Playable");
    assert_eq!(filtered.list_size(), 1);
    let filtered = shelf.click(Role::CheckBox, "Has saves");
    assert_eq!(filtered.list_size(), 1);
    shelf.frame(key(Key::Escape, Modifiers::NONE).into());
    let closed = shelf.frame(vec![]).0;
    assert!(!closed.shows("Has cheats"));

    let refresh = closed.action(
        Role::Button,
        "Refresh library and clear the search",
        Action::Focus,
    );
    shelf.frame(vec![refresh]);
    let first = shelf.frame(key(Key::Tab, Modifiers::NONE).into()).0;
    assert_eq!(
        first.tree.focus,
        first.node(Role::Button, "Remove Playable filter").0
    );
    shelf.frame(key(Key::Space, Modifiers::NONE).into());
    let second = shelf.frame(vec![]).0;
    assert_eq!(
        second.tree.focus,
        second.node(Role::Button, "Remove Has saves filter").0
    );
    assert_eq!(second.list_size(), 1);
    shelf.frame(key(Key::Enter, Modifiers::NONE).into());
    let restored = shelf.frame(vec![]).0;
    assert_eq!(restored.list_size(), 4);
    assert_eq!(
        restored.tree.focus,
        restored.node(Role::Button, "ぷよぷよ").0
    );
}

#[test]
fn library_untested_filter_admits_a_game_after_its_hash_arrives() {
    let mut shelf = Shelf::japanese();
    shelf.click(Role::Button, "Filters");
    let pending = shelf.click(Role::CheckBox, "Untested");
    assert_eq!(pending.list_size(), 0);

    shelf.list.set_cartridge_hashes(
        GameId(0),
        top_ui::game_list::CartridgeHashes {
            crc32: 0,
            md5: [1; 16],
            sha1: [1; 20],
        },
        false,
    );
    let known = shelf.frame(vec![]).0;
    assert_eq!(known.list_size(), 1);
    assert!(
        known
            .node(Role::Button, "ぷよぷよ")
            .1
            .description()
            .unwrap()
            .contains("Compatibility: Untested.")
    );
}

#[test]
fn game_sidebar_is_the_next_zone_in_every_view() {
    for mode in [ViewMode::Table, ViewMode::List, ViewMode::Grid] {
        let mut shelf = Shelf::japanese();
        shelf.list.view.mode = mode;
        let size = [1440, 800];
        let mut frame = |events: Vec<UiEvent>| {
            let list = &mut shelf.list;
            let mut command = None;
            let state = shelf
                .ui
                .pass(size, events, false, |ui| command = list.show(ui));
            (state, command)
        };
        // At this width all four tiles fit on the first row.
        let title = "ベア・ナックル II";
        let initial = frame(vec![]).0;
        frame(vec![initial.action(Role::Button, title, Action::Focus)]);
        for (enter, leave, modifiers) in [
            (Key::ArrowRight, Key::Escape, Modifiers::NONE),
            (Key::Tab, Key::Tab, Modifiers::SHIFT),
        ] {
            frame(key(enter, Modifiers::NONE).into());
            let panel = frame(vec![]).0;
            assert_eq!(
                panel.tree.focus,
                panel.node(Role::Button, "Play").0,
                "{mode:?} {enter:?}"
            );
            frame(key(leave, modifiers).into());
            let collection = frame(vec![]).0;
            assert_eq!(
                collection.tree.focus,
                collection.node(Role::Button, title).0
            );
        }
        frame(key(Key::ArrowRight, Modifiers::NONE).into());
        frame(vec![]);
        frame(key(Key::ArrowDown, Modifiers::NONE).into());
        let pictures = frame(vec![]).0;
        assert_eq!(
            pictures.tree.focus,
            pictures.node(Role::Button, "Front cover").0
        );
        frame(key(Key::ArrowDown, Modifiers::NONE).into());
        frame(vec![]);
        frame(key(Key::ArrowRight, Modifiers::NONE).into());
        let panel = frame(vec![]).0;
        assert_eq!(panel.tree.focus, panel.node(Role::Tab, "Soundtrack").0);
        // Player-first order (UX-A5): Soundtrack, Saves, Cheats, ROM hacks.
        for name in ["Saves", "Cheats", "ROM hacks"] {
            frame(key(Key::ArrowRight, Modifiers::NONE).into());
            let panel = frame(vec![]).0;
            assert_eq!(panel.tree.focus, panel.node(Role::Tab, name).0, "{name}");
        }
        let panel = frame(vec![]).0;
        assert!(panel.shows("No ROM hacks listed."));
        frame(key(Key::Tab, Modifiers::SHIFT).into());
        frame(vec![]);
        assert_eq!(
            frame(key(Key::Enter, Modifiers::NONE).into()).1,
            Some(GameListCommand::Launch(GameId(2)))
        );
    }
}

#[test]
fn game_sidebar_sheet_and_picture_viewer_keep_pad_tab_inside() {
    let mut shelf = Shelf::japanese();
    let mut frame = |events: Vec<UiEvent>| {
        let list = &mut shelf.list;
        shelf.ui.pass([720, 700], events, false, |ui| {
            list.show(ui);
        })
    };
    let initial = frame(vec![]);
    let focus = initial.action(Role::Button, "Bare Knuckle", Action::Focus);
    frame(vec![focus]);
    let pad = |key, modifiers| {
        [true, false]
            .map(|pressed| UiEvent::PadKey {
                key,
                pressed,
                modifiers,
            })
            .to_vec()
    };
    frame(pad(Key::Tab, Modifiers::NONE));
    let sheet = frame(vec![]);
    assert_eq!(sheet.tree.focus, sheet.node(Role::Button, "Play").0);
    frame(pad(Key::Tab, Modifiers::SHIFT));
    let sheet = frame(vec![]);
    assert_eq!(sheet.tree.focus, sheet.node(Role::Button, "Back").0);
    frame(pad(Key::Tab, Modifiers::NONE));
    let sheet = frame(vec![]);
    assert_eq!(sheet.tree.focus, sheet.node(Role::Button, "Play").0);
    frame(vec![sheet.action(
        Role::Button,
        "Front cover",
        Action::Click,
    )]);
    let viewer = frame(vec![]);
    let close = viewer.node(Role::Button, "Close picture").0;
    assert_eq!(viewer.tree.focus, close);
    for modifiers in [Modifiers::NONE, Modifiers::SHIFT] {
        frame(pad(Key::Tab, modifiers));
        assert_eq!(frame(vec![]).tree.focus, close);
    }
    frame(pad(Key::Escape, Modifiers::NONE));
    let sheet = frame(vec![]);
    assert_eq!(sheet.tree.focus, sheet.node(Role::Button, "Front cover").0);
    frame(pad(Key::Escape, Modifiers::NONE));
    let collection = frame(vec![]);
    assert_eq!(
        collection.tree.focus,
        collection.node(Role::Button, "Bare Knuckle").0
    );
}

#[test]
fn game_sidebar_back_closes_the_sheet_and_restores_the_row() {
    for activation in ["accessibility", "pointer", "keyboard"] {
        let mut shelf = Shelf::japanese();
        let mut frame = |events: Vec<UiEvent>| {
            let list = &mut shelf.list;
            shelf.ui.pass([720, 700], events, false, |ui| {
                list.show(ui);
            })
        };
        let row_title = "Bare Knuckle";
        let initial = frame(vec![]);
        frame(vec![initial.action(Role::Button, row_title, Action::Focus)]);
        frame(key(Key::Tab, Modifiers::NONE).into());
        let sheet = frame(vec![]);
        match activation {
            "keyboard" => {
                frame(key(Key::Tab, Modifiers::SHIFT).into());
                let back = frame(vec![]);
                assert_eq!(back.tree.focus, back.node(Role::Button, "Back").0);
                frame(key(Key::Enter, Modifiers::NONE).into());
            }
            "pointer" => {
                let bounds = sheet.node(Role::Button, "Back").1.bounds().unwrap();
                #[allow(clippy::cast_possible_truncation)]
                let pos = [
                    f64::midpoint(bounds.x0, bounds.x1) as f32,
                    f64::midpoint(bounds.y0, bounds.y1) as f32,
                ];
                frame(vec![UiEvent::PointerMoved(pos)]);
                for pressed in [true, false] {
                    frame(vec![UiEvent::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }]);
                }
            }
            _ => {
                frame(vec![sheet.action(Role::Button, "Back", Action::Click)]);
            }
        }
        let collection = frame(vec![]);
        assert!(!collection.shows("Back"));
        assert_eq!(
            collection.tree.focus,
            collection.node(Role::Button, row_title).0
        );
        assert!(shelf.list.view.details_open);
    }
}

#[test]
fn entering_a_folded_game_sidebar_focuses_the_rail() {
    let mut shelf = Shelf::japanese();
    shelf.list.view.details_open = false;
    let mut frame = |events: Vec<UiEvent>| {
        let list = &mut shelf.list;
        shelf.ui.pass([1440, 800], events, false, |ui| {
            list.show(ui);
        })
    };
    let title = "Bare Knuckle";
    let initial = frame(vec![]);
    frame(vec![initial.action(Role::Button, title, Action::Focus)]);
    for entry in [Key::ArrowRight, Key::Tab] {
        frame(key(entry, Modifiers::NONE).into());
        let rail = frame(vec![]);
        let (id, button) = rail.node(Role::Button, "Open game details");
        assert_eq!(rail.tree.focus, id);
        assert_eq!(button.description(), Some(title));
        assert!(!rail.shows("Play"));
        frame(key(Key::Tab, Modifiers::SHIFT).into());
        let collection = frame(vec![]);
        assert_eq!(
            collection.tree.focus,
            collection.node(Role::Button, title).0
        );
    }
    assert!(!shelf.list.view.details_open);
}

#[test]
fn library_picture_plan_marks_only_selected_and_visible_games_for_network() {
    use top_ui::game_list::{DatabaseGame, GameMedia, MediaFile};
    let mut shelf = Shelf::default();
    shelf.list.view.mode = ViewMode::Grid;
    shelf.list.set_games((0..40_u8).map(|id| Game {
        id: GameId(u64::from(id)),
        title: format!("Title {id:02}"),
        system: Some("Mega Drive".into()),
        catalogue_system: System::MegaDrive,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: None,
        sha1: Some([id; 20]),
        details: top_ui::game_list::CartridgeDetails::default(),
    }));
    shelf.list.set_database(
        (0..40_u8)
            .map(|id| {
                (
                    [id; 20],
                    DatabaseGame {
                        media: vec![GameMedia {
                            front: Some(MediaFile {
                                url: format!("https://example.invalid/{id}.png"),
                                sha256: None,
                            }),
                            ..GameMedia::default()
                        }],
                        ..DatabaseGame::default()
                    },
                )
            })
            .collect(),
    );
    shelf.frame(vec![]);
    let plan = shelf.list.media_plan();
    assert!(plan.requests.iter().any(|request| !request.online));
    for request in &plan.requests {
        let visible = shelf
            .list
            .visible_games()
            .contains(&GameId(u64::from(request.key.game.sha1[0])));
        assert_eq!(request.online, visible || request.key.game.sha1 == [0; 20]);
    }
    assert!(plan.requests.len() < 25);
}

#[test]
fn library_grid_cover_cache_key_is_stable_across_grid_widths() {
    use top_ui::game_list::{DatabaseGame, GameMedia, MediaFile};

    for tile in [TileSize::Small, TileSize::Medium, TileSize::Large] {
        let mut shelf = Shelf::default();
        shelf.list.view.mode = ViewMode::Grid;
        shelf.list.view.tile = tile;
        shelf.list.set_games([Game {
            id: GameId(1),
            title: "Sonic the Hedgehog".into(),
            system: Some("Mega Drive".into()),
            catalogue_system: System::MegaDrive,
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: None,
            sha1: Some([1; 20]),
            details: top_ui::game_list::CartridgeDetails::default(),
        }]);
        shelf.list.set_database(
            [(
                [1; 20],
                DatabaseGame {
                    media: vec![GameMedia {
                        front: Some(MediaFile {
                            url: "https://example.invalid/sonic.png".into(),
                            sha256: None,
                        }),
                        ..GameMedia::default()
                    }],
                    ..DatabaseGame::default()
                },
            )]
            .into(),
        );

        let mut request_at = |width: u32| {
            shelf.ui.frame([width, 600], [], |ui| {
                shelf.list.show(ui);
            });
            shelf
                .list
                .media_plan()
                .requests
                .iter()
                .find(|request| request.key.game.sha1 == [1; 20])
                .map(|request| request.key.clone())
                .expect("grid cover request present")
        };

        let narrow = request_at(760);
        let wide = request_at(1180);
        assert_eq!(
            narrow, wide,
            "{tile:?}: cover cache key changed across grid widths"
        );
    }
}
