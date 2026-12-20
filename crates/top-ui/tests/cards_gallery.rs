// SPDX-License-Identifier: MPL-2.0
//! The library's grid cards, generated covers and Continue playing shelf
//! of UX-C2 (#1046) in the game list itself: small and medium cards in a
//! 1500 pt window with both side panels open, and medium cards in a narrow
//! window with both panels folded to their rails.
//!
//! The sheet has no golden hash of its own: it is a picture for a person
//! and a check of what plan r3 §5.1 promises. Five or six medium cards fit
//! across 1500 pt; the shelf shows three to five of the games played last,
//! named for screen readers apart from their grid cards; it steps aside
//! when one system is shown; and with reduced motion a settled list asks
//! for no frame.
//!
//! Every title, picture and thumbnail here is synthetic.
//!
//! `TOP_UI_DUMP=<dir>` writes each scene as `cards-<scene>.png`.
use std::{sync::Arc, time::Duration};

use top_gfx::{GfxBackend, PresentRequest, ReadTarget, SurfaceConfig, Vsync, reference::Reference};
use top_ui::{
    Painter as UiPainter, UiBridge, UiInput,
    accesskit::{Node, Role, TreeUpdate},
    game_list::{
        CartridgeDetails, Game, GameId, GameList, LastPlayed, LibraryStatus, System, TileSize,
        ViewMode,
    },
    motion::Motion,
    save_thumbnails::{LatestSave, RecentSave},
    shell::SlotNumber,
};

/// Played games: the shelf has more than it shows.
const PLAYED: usize = 6;

fn library() -> Vec<Game> {
    [
        ("Alpine Rally '94", System::MegaDrive),
        ("Comet Courier: Deliveries Beyond the Ring", System::S32x),
        ("Deep Harbor", System::MegaCd),
        ("Gear Garden", System::GameGear),
        ("Harvest Hollow", System::MasterSystem),
        ("Iron Lanterns", System::NeoGeo),
        ("Lunar Postman", System::NeoGeoPocketColor),
        ("Midnight Kart", System::NeoGeoCd),
        ("Paper Kingdom", System::Atari2600),
        ("Quartz Runner", System::MegaDrive),
        ("River of Small Lights", System::Sg1000),
        ("Saltmarsh Signal", System::NeoGeoPocket),
        ("Tidewater Tactics", System::X32Cd),
        ("Umbrella Weather", System::MegaLd),
    ]
    .into_iter()
    .zip(0_u64..)
    .map(|((title, system), id)| Game {
        id: GameId(id),
        title: title.into(),
        details: CartridgeDetails::default(),
        sha1: None,
        system: Some(system.info().short.into()),
        catalogue_system: system,
        region: None,
        size_bytes: None,
        date_added: None,
        favourite: false,
        last_played: (usize::try_from(id).unwrap() < PLAYED).then(|| LastPlayed {
            unix_seconds: 1_800_000_000 - i64::try_from(id).unwrap() * 3_600,
            label: format!("Dec {}", 20 - id),
        }),
    })
    .collect()
}

/// A synthetic game picture: a sky over a ground line, tinted per game.
fn thumbnail(seed: u8) -> Arc<egui::ColorImage> {
    let [width, height] = [160_usize, 120];
    let pixels = (0..width * height)
        .map(|index| {
            let (x, y) = (index % width, index / width);
            #[allow(clippy::cast_possible_truncation)] // Each term is under 256.
            let shade = |base: usize, span: usize| (base + span * y / height) as u8;
            if y > height * 2 / 3 {
                egui::Color32::from_rgb(40, shade(90, 40), 50)
            } else if (x / 20 + y / 20 + usize::from(seed)).is_multiple_of(7) {
                egui::Color32::from_rgb(240, 230, 200)
            } else {
                egui::Color32::from_rgb(shade(30, 60), shade(70, 50), 160 + seed * 20)
            }
        })
        .collect();
    Arc::new(egui::ColorImage::new([width, height], pixels))
}

/// The host's answer: the first three played games have a state, the
/// others show their cover.
fn recent_saves() -> Vec<RecentSave> {
    (0..PLAYED)
        .map(|index| {
            let seed = u8::try_from(index).unwrap();
            RecentSave {
                game: GameId(u64::from(seed)),
                latest: (index < 3).then(|| LatestSave {
                    slot: SlotNumber::new(seed + 1).unwrap(),
                    unix_seconds: Some(1_800_000_000 - i64::from(seed) * 3_600),
                    saved: Some(format!("Today {:02}:15", 21 - seed)),
                    thumbnail: thumbnail(seed),
                }),
                unreadable: 0,
            }
        })
        .collect()
}

fn list(tile: TileSize, motion: Motion) -> GameList {
    let mut list = GameList::default();
    list.view.mode = ViewMode::Grid;
    list.view.tile = tile;
    list.set_motion(motion);
    list.set_status(LibraryStatus {
        folders: 1,
        scanning: false,
    });
    list.set_games(library());
    list
}

struct Stage {
    bridge: UiBridge,
    painter: UiPainter,
    backend: Reference,
    size: [u32; 2],
    tick: u32,
}

struct Shot {
    tree: TreeUpdate,
    pixels: Vec<u8>,
    size: [u32; 2],
    repaint_after: Duration,
}

impl Stage {
    fn new(size: [u32; 2]) -> Self {
        Self {
            bridge: UiBridge::default(),
            painter: UiPainter::default(),
            backend: Reference::default(),
            size,
            tick: 0,
        }
    }

    fn pass(&mut self, list: &mut GameList) -> Shot {
        self.tick += 1;
        let frame = self.bridge.run(
            UiInput {
                size: self.size,
                scale: 1.,
                time: f64::from(self.tick) / 60.,
                focused: true,
            },
            [],
            |ui| {
                list.show(ui);
            },
        );
        if self.tick == 1 {
            self.backend
                .configure_surface(&SurfaceConfig { size: self.size })
                .unwrap();
        }
        let repaint_after = frame.repaint_after;
        let mut target = self.backend.begin_frame().unwrap();
        self.painter
            .paint(
                &mut self.backend,
                &mut target,
                frame.pixels_per_point,
                frame.textures,
                &frame.meshes,
                |msg| panic!("{msg}"),
            )
            .unwrap();
        self.backend
            .end_frame(target, PresentRequest { vsync: Vsync::Off })
            .unwrap();
        let mut pixels = vec![0; (self.size[0] * self.size[1] * 4) as usize];
        self.backend
            .read_back(ReadTarget::Composed, &mut pixels)
            .unwrap();
        Shot {
            tree: frame.accessibility.unwrap(),
            pixels,
            size: self.size,
            repaint_after,
        }
    }
}

/// The list after fonts, layout and the host's answer have settled: the
/// last of a few passes. The saves arrive after the first pass, as the
/// host's query answers after the list has published its games.
fn shoot(size: [u32; 2], list: &mut GameList) -> Shot {
    let mut stage = Stage::new(size);
    let mut shot = stage.pass(list);
    list.set_recent_saves(recent_saves());
    for _ in 0..4 {
        shot = stage.pass(list);
    }
    shot
}

fn name(node: &Node) -> Option<&str> {
    node.label().or_else(|| node.value())
}

impl Shot {
    fn save(&self, scene: &str) {
        assert!(
            self.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[..3] != [0, 0, 0]),
            "{scene} was not rasterised"
        );
        let Some(dir) = std::env::var_os("TOP_UI_DUMP") else {
            return;
        };
        let path = std::path::Path::new(&dir).join(format!("cards-{scene}.png"));
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create(path).unwrap()),
            self.size[0],
            self.size[1],
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&self.pixels)
            .unwrap();
    }

    /// The shelf's cards by their accessible names, left to right.
    fn shelf(&self) -> Vec<&str> {
        let mut cards: Vec<(f64, &str)> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button)
            .filter_map(|(_, node)| Some((node.bounds()?.x0, name(node)?)))
            .filter(|(_, name)| name.starts_with("Continue "))
            .collect();
        cards.sort_by(|a, b| a.0.total_cmp(&b.0));
        cards.into_iter().map(|(_, name)| name).collect()
    }

    fn shows_heading(&self) -> bool {
        self.tree
            .nodes
            .iter()
            .any(|(_, node)| node.role() == Role::Label && name(node) == Some("Continue playing"))
    }

    /// Grid cards on the first row: the library's titles, at the topmost
    /// card's height.
    fn first_row(&self) -> usize {
        let titles: Vec<String> = library().into_iter().map(|game| game.title).collect();
        let cards: Vec<_> = self
            .tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button)
            .filter(|(_, node)| name(node).is_some_and(|name| titles.iter().any(|t| t == name)))
            .filter_map(|(_, node)| node.bounds())
            .collect();
        let top = cards
            .iter()
            .map(|bounds| bounds.y0)
            .fold(f64::INFINITY, f64::min);
        cards
            .iter()
            .filter(|bounds| (bounds.y0 - top).abs() < 0.5)
            .count()
    }
}

/// The shelf: three to five of the six played games, the most recent at
/// the left, named apart from their grid cards.
fn check_shelf(shot: &Shot, scene: &str, expected: usize) {
    assert!(shot.shows_heading(), "{scene}: the shelf's heading");
    let shelf = shot.shelf();
    assert!(
        (3..=5).contains(&shelf.len()),
        "{scene}: {} shelf cards",
        shelf.len()
    );
    assert_eq!(shelf.len(), expected, "{scene}: {shelf:?}");
    assert_eq!(shelf[0], "Continue Alpine Rally '94", "{scene}");
}

#[test]
fn small_cards_fit_six_across_under_the_shelf() {
    let mut list = list(TileSize::Small, Motion::FULL);
    let shot = shoot([1500, 840], &mut list);
    check_shelf(&shot, "small", 4);
    assert_eq!(shot.first_row(), 6, "small cards at 1500 pt");
    shot.save("small");
}

#[test]
fn medium_cards_fit_five_across_at_1500_points() {
    let mut list = list(TileSize::Medium, Motion::FULL);
    let shot = shoot([1500, 840], &mut list);
    check_shelf(&shot, "medium", 4);
    let across = shot.first_row();
    assert!(
        (5..=6).contains(&across),
        "medium cards at 1500 pt: {across}"
    );
    shot.save("medium");
}

#[test]
fn narrow_window_keeps_three_shelf_cards_over_the_grid() {
    let mut list = list(TileSize::Medium, Motion::FULL);
    let shot = shoot([720, 840], &mut list);
    check_shelf(&shot, "narrow", 3);
    assert!(shot.first_row() >= 3, "narrow: {}", shot.first_row());
    shot.save("narrow");
}

#[test]
fn one_system_has_no_shelf() {
    let mut list = list(TileSize::Medium, Motion::FULL);
    list.view.system = System::MegaDrive;
    let shot = shoot([1500, 840], &mut list);
    assert!(!shot.shows_heading());
    assert!(shot.shelf().is_empty());
    shot.save("single-system");
}

#[test]
fn reduced_motion_settles_and_asks_for_no_frame() {
    let mut list = list(TileSize::Medium, Motion::REDUCED);
    let shot = shoot([1500, 840], &mut list);
    check_shelf(&shot, "reduced", 4);
    assert_eq!(
        shot.repaint_after,
        Duration::MAX,
        "reduced motion: a settled grid asks for no frame"
    );
    shot.save("reduced");
}
