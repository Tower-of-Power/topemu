// SPDX-License-Identifier: MPL-2.0
//! UX-C3: the game hero's filmstrip opens the full-bleed picture viewer.
//! Keyboard and pad navigation, the "2 / 5" counter and its caption, the
//! integer-scale toggle, "Set as backdrop", and the focus coming back to
//! the strip picture that opened the viewer.
use std::sync::Arc;

use egui::{
    Role,
    accesskit::{Action, ActionRequest, Node, NodeId, Toggled, TreeId, TreeUpdate},
};
use top_ui::{
    Key, Modifiers, PadAction, PadActionEvent, PadDeviceId, PadGlyphSet, UiBridge, UiEvent,
    UiInput,
    game_list::{
        BackdropChoice, CartridgeDetails, DatabaseGame, Game, GameId, GameList, GameListCommand,
        GameMedia, MediaEffect, MediaFile, MediaSlot, System,
    },
};

const GAME: GameId = GameId(1);
const TITLE: &str = "Harbor Lights";

struct Library {
    bridge: UiBridge,
    list: GameList,
    tick: u32,
}

struct Frame {
    tree: TreeUpdate,
    command: Option<GameListCommand>,
}

impl Frame {
    fn find(&self, role: Role, name: &str) -> Option<(NodeId, &Node)> {
        self.tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == role
                    && (node.label() == Some(name)
                        || self.tree.nodes.iter().any(|(id, label)| {
                            node.labelled_by().contains(id)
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
                    .map(|(_, node)| (node.role(), node.label(), node.value()))
                    .collect::<Vec<_>>()
            )
        })
    }

    fn shows(&self, text: &str) -> bool {
        self.tree
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
    }

    fn focused(&self, role: Role, name: &str) -> bool {
        self.tree.focus == self.node(role, name).0
    }

    fn action(&self, role: Role, name: &str, action: Action) -> UiEvent {
        let (id, node) = self.node(role, name);
        assert!(
            node.supports_action(action),
            "{name} does not support {action:?}"
        );
        UiEvent::Accessibility(ActionRequest {
            action,
            target_node: id,
            target_tree: TreeId::ROOT,
            data: None,
        })
    }
}

fn key(key: Key) -> Vec<UiEvent> {
    [true, false]
        .map(|pressed| UiEvent::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .to_vec()
}

fn pad(action: PadAction) -> Vec<UiEvent> {
    vec![UiEvent::PadAction(PadActionEvent {
        device: PadDeviceId(3),
        glyphs: PadGlyphSet::Xbox,
        action,
        repeat: false,
        pressed: true,
    })]
}

fn picture(slot: MediaSlot) -> egui::ColorImage {
    let (size, colour) = match slot {
        MediaSlot::Front | MediaSlot::BoxBack => ([66, 94], egui::Color32::from_rgb(41, 161, 130)),
        MediaSlot::Title => ([160, 112], egui::Color32::from_rgb(181, 85, 104)),
        MediaSlot::Screenshot(_) => ([160, 112], egui::Color32::from_rgb(70, 125, 196)),
    };
    egui::ColorImage::filled(size, colour)
}

impl Library {
    /// One Mega Drive game with a front cover, a box back, a title screen
    /// and two screenshots: five pictures.
    fn new() -> Self {
        let mut list = GameList::default();
        list.set_games([Game {
            id: GAME,
            title: TITLE.into(),
            details: CartridgeDetails::default(),
            sha1: Some([7; 20]),
            system: Some("Mega Drive".into()),
            catalogue_system: System::MegaDrive,
            region: None,
            size_bytes: Some(1 << 20),
            date_added: None,
            favourite: false,
            last_played: None,
        }]);
        let media = |name: &str| MediaFile {
            url: format!("https://example.invalid/{name}.png"),
            sha256: None,
        };
        let record = DatabaseGame {
            media: vec![GameMedia {
                front: Some(media("front")),
                back: Some(media("back")),
                title: Some(media("title")),
                screenshots: vec![media("shot-1"), media("shot-2")],
                ..GameMedia::default()
            }],
            ..DatabaseGame::default()
        };
        list.set_database([([7; 20], record)].into());
        Self {
            bridge: UiBridge::default(),
            list,
            tick: 0,
        }
    }

    fn frame(&mut self, events: Vec<UiEvent>) -> Frame {
        self.tick += 1;
        let input = UiInput {
            size: [1440, 800],
            scale: 1.,
            time: f64::from(self.tick) / 60.,
            focused: true,
        };
        let mut command = None;
        let list = &mut self.list;
        let mut out = self.bridge.run(input, events, |ui| command = list.show(ui));
        out.textures.clear();
        Frame {
            tree: out.accessibility.unwrap(),
            command,
        }
    }

    /// Settles a pass: the input pass, then one to read the result.
    fn press(&mut self, events: Vec<UiEvent>) -> (Option<GameListCommand>, Frame) {
        let command = self.frame(events).command;
        (command, self.frame(Vec::new()))
    }

    fn click(&mut self, role: Role, name: &str) -> (Option<GameListCommand>, Frame) {
        let click = self.frame(Vec::new()).action(role, name, Action::Click);
        self.press(vec![click])
    }

    /// Delivers every picture the library asked for and lets the uploads
    /// and their fade finish.
    fn deliver_pictures(&mut self) {
        for request in self.list.media_plan().requests.clone() {
            let image = picture(request.key.slot);
            assert!(self.list.receive_picture(request.key, Arc::new(image)));
        }
        for _ in 0..8 {
            self.frame(Vec::new());
        }
    }

    /// The details sidebar, entered from the game's row, with its
    /// pictures loaded.
    fn open_details() -> Self {
        let mut library = Self::new();
        let focus = library
            .frame(Vec::new())
            .action(Role::Button, TITLE, Action::Focus);
        library.frame(vec![focus]);
        let (_, panel) = library.press(key(Key::ArrowRight));
        assert!(panel.focused(Role::Button, "Play"));
        library.deliver_pictures();
        library
    }
}

#[test]
fn filmstrip_lists_every_picture_and_marks_the_default_backdrop() {
    let mut library = Library::open_details();
    let panel = library.frame(Vec::new());
    assert!(panel.shows("Pictures"));
    for name in [
        "Front cover",
        "Box back",
        "Title screen",
        "Screenshot 1",
        "Screenshot 2",
    ] {
        let (_, node) = panel.node(Role::Button, name);
        assert!(node.supports_action(Action::Click), "{name}");
    }
    // With no choice stored, the title screen is the backdrop.
    assert_eq!(library.list.backdrop(GAME), BackdropChoice::Default);
    assert_eq!(
        panel.node(Role::Button, "Title screen").1.description(),
        Some("Current backdrop")
    );
    assert_eq!(panel.node(Role::Button, "Box back").1.description(), None);
    // The hero asks for the blurred title screen.
    assert!(library.list.media_plan().requests.iter().any(|request| {
        request.key.effect == MediaEffect::Backdrop && request.key.slot == MediaSlot::Title
    }));
}

#[test]
fn lightbox_keyboard_steps_wrap_and_escape_returns_to_the_opening_picture() {
    let mut library = Library::open_details();
    let (_, viewer) = library.click(Role::Button, "Box back");
    assert!(viewer.shows("Game picture viewer"));
    assert!(viewer.focused(Role::Button, "Close picture"));
    assert!(viewer.shows("2 / 5"));
    assert!(viewer.shows("Box back"));
    viewer.node(Role::Button, "Previous picture");
    viewer.node(Role::Button, "Next picture");

    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.shows("3 / 5") && viewer.shows("Title screen"));
    let (_, viewer) = library.press(key(Key::ArrowLeft));
    assert!(viewer.shows("2 / 5") && viewer.shows("Box back"));
    let (_, viewer) = library.press(key(Key::ArrowLeft));
    assert!(viewer.shows("1 / 5") && viewer.shows("Front cover"));
    // Left from the first picture wraps to the last.
    let (_, viewer) = library.press(key(Key::ArrowLeft));
    assert!(viewer.shows("5 / 5") && viewer.shows("Screenshot 2"));
    // Right from the last wraps to the first.
    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.shows("1 / 5"));
    // The arrow buttons step too.
    let (_, viewer) = library.click(Role::Button, "Next picture");
    assert!(viewer.shows("2 / 5"));
    let (_, viewer) = library.click(Role::Button, "Previous picture");
    assert!(viewer.shows("1 / 5"));

    // Escape closes and the focus returns to the picture that opened the
    // viewer, not to the one shown last.
    let (_, panel) = library.press(key(Key::Escape));
    assert!(panel.find(Role::Button, "Close picture").is_none());
    assert!(panel.focused(Role::Button, "Box back"));

    // Enter on the focused strip picture opens the viewer there, and the
    // same press does not also close it.
    let (_, viewer) = library.press(key(Key::Enter));
    assert!(viewer.shows("2 / 5"));
    assert!(viewer.focused(Role::Button, "Close picture"));
    let (_, viewer) = library.press(Vec::new());
    assert!(viewer.shows("2 / 5"));
}

#[test]
fn lightbox_pad_steps_wrap_and_back_returns_to_the_opening_picture() {
    let mut library = Library::open_details();
    let (_, viewer) = library.click(Role::Button, "Screenshot 2");
    assert!(viewer.shows("5 / 5"));
    let (_, viewer) = library.press(pad(PadAction::Right));
    assert!(viewer.shows("1 / 5") && viewer.shows("Front cover"));
    let (_, viewer) = library.press(pad(PadAction::Left));
    assert!(viewer.shows("5 / 5") && viewer.shows("Screenshot 2"));
    let (_, viewer) = library.press(pad(PadAction::Left));
    assert!(viewer.shows("4 / 5") && viewer.shows("Screenshot 1"));
    // Confirm presses the focused control: Close.
    assert!(viewer.focused(Role::Button, "Close picture"));
    let (_, panel) = library.press(pad(PadAction::Confirm));
    assert!(panel.find(Role::Button, "Close picture").is_none());
    assert!(panel.focused(Role::Button, "Screenshot 2"));

    // Confirm on the focused strip picture opens the viewer there, and
    // Back closes it.
    let (_, viewer) = library.press(pad(PadAction::Confirm));
    assert!(viewer.shows("5 / 5"));
    assert!(viewer.focused(Role::Button, "Close picture"));
    let (_, panel) = library.press(pad(PadAction::Back));
    assert!(panel.find(Role::Button, "Close picture").is_none());
    assert!(panel.focused(Role::Button, "Screenshot 2"));
}

#[test]
fn lightbox_integer_scale_toggles_for_pixel_art_only() {
    let mut library = Library::open_details();
    let (_, viewer) = library.click(Role::Button, "Front cover");
    assert!(viewer.shows("1 / 5"));
    // Box art scales to fit: no toggle.
    assert!(viewer.find(Role::Button, "Integer scale").is_none());
    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.find(Role::Button, "Integer scale").is_none());
    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.shows("Title screen"));
    let toggled = |frame: &Frame| frame.node(Role::Button, "Integer scale").1.toggled();
    assert_eq!(toggled(&viewer), Some(Toggled::True));
    let (_, viewer) = library.click(Role::Button, "Integer scale");
    assert_eq!(toggled(&viewer), Some(Toggled::False));
    // The choice holds while stepping between pictures.
    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.shows("Screenshot 1"));
    assert_eq!(toggled(&viewer), Some(Toggled::False));
    let (_, viewer) = library.click(Role::Button, "Integer scale");
    assert_eq!(toggled(&viewer), Some(Toggled::True));
}

#[test]
fn set_as_backdrop_emits_the_slot_and_marks_the_current_backdrop() {
    let mut library = Library::open_details();
    // The default backdrop's picture says so and offers no button.
    let (_, viewer) = library.click(Role::Button, "Title screen");
    assert!(viewer.shows("Current backdrop"));
    assert!(viewer.find(Role::Button, "Set as backdrop").is_none());

    let (_, viewer) = library.press(key(Key::ArrowRight));
    assert!(viewer.shows("4 / 5") && viewer.shows("Screenshot 1"));
    assert!(!viewer.shows("Current backdrop"));
    let (command, viewer) = library.click(Role::Button, "Set as backdrop");
    assert_eq!(
        command,
        Some(GameListCommand::SetBackdrop(
            GAME,
            BackdropChoice::Slot(MediaSlot::Screenshot(1))
        ))
    );
    assert!(viewer.shows("Current backdrop"));
    assert!(viewer.find(Role::Button, "Set as backdrop").is_none());
    assert!(viewer.focused(Role::Button, "Close picture"));
    assert_eq!(
        library.list.backdrop(GAME),
        BackdropChoice::Slot(MediaSlot::Screenshot(1))
    );

    // The title screen is no longer the backdrop: it offers the button.
    let (_, viewer) = library.press(key(Key::ArrowLeft));
    assert!(viewer.shows("Title screen"));
    viewer.node(Role::Button, "Set as backdrop");

    let (_, panel) = library.press(key(Key::Escape));
    assert_eq!(
        panel.node(Role::Button, "Screenshot 1").1.description(),
        Some("Current backdrop")
    );
    assert_eq!(
        panel.node(Role::Button, "Title screen").1.description(),
        None
    );
    // The hero now asks for the blurred screenshot.
    assert!(library.list.media_plan().requests.iter().any(|request| {
        request.key.effect == MediaEffect::Backdrop && request.key.slot == MediaSlot::Screenshot(1)
    }));
}

#[test]
fn stored_backdrops_seed_the_list_and_default_entries_are_dropped() {
    let mut library = Library::new();
    library.frame(Vec::new());
    let game = library.list.media_game(GAME).unwrap();
    assert_eq!(game.system, "md");
    library
        .list
        .set_backdrops([(game, BackdropChoice::Slot(MediaSlot::BoxBack))]);
    assert_eq!(
        library.list.backdrop(GAME),
        BackdropChoice::Slot(MediaSlot::BoxBack)
    );
    library
        .list
        .set_backdrops([(game, BackdropChoice::Default)]);
    assert_eq!(library.list.backdrop(GAME), BackdropChoice::Default);
    assert_eq!(library.list.media_game(GameId(99)), None);
}
