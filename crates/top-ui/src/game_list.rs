// SPDX-License-Identifier: MPL-2.0
//! The library screen. The shell supplies catalog data and handles launch requests.
mod arcade;
pub mod compat;
pub mod cover;
mod database;
mod filters;
mod grid;
mod media;
mod names;
mod presentation;
mod shelf;
mod sidebar;
mod soundtrack;
mod systems;
mod tv;
mod view;
pub use compat::Compat;
pub use database::{
    CartridgeHashes, Compatibility, DatabaseGame, DatabaseHack, GameCheat, GameMedia, GameTrack,
    MediaFile,
};
pub use media::{
    BackdropChoice, ImageVariant, MediaEffect, MediaGame, MediaKey, MediaPlan, MediaRequest,
    MediaSlot,
};
pub use names::{NameRegion, RegionName};
pub use sidebar::{
    AddedPack, RefusedPack, SidebarData, SidebarFacts, SidebarSlot, SidebarVariant, VariantLink,
};
pub use soundtrack::{
    AudioTrack, NOW_PLAYING_HEIGHT, SECTORS_PER_SECOND, Soundtrack, SoundtrackCommand, Transport,
    album_time, track_time,
};
pub use systems::{System, system_color};
pub(crate) use tv::{TvPictures, system_gradient};
pub use view::{Column, ColumnStyle, LibraryView, Sort, TileSize, ViewMode};

use egui::{
    Align, Align2, Button, Color32, Frame, Key, Layout, Modifiers, PointerButton, Response,
    RichText, Role, ScrollArea, Sense, TextEdit, TextWrapMode, Ui, WidgetInfo, WidgetText,
    accesskit, pos2, vec2,
};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashMap},
};

use crate::{
    ListFocus,
    design::{self, Chip, DARK, Tone, radius, size, space, text},
    motion::Motion,
    save_thumbnails::{LatestSave, RecentSave},
};
use top_i18n::t;

/// A shell-assigned identity, stable across catalog refreshes. The shell resolves
/// it to a launch target. Two files with the same hash can have distinct IDs.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GameId(pub u64);

#[derive(Clone, Debug)]
pub struct LastPlayed {
    /// Seconds since the Unix epoch, used for ordering.
    pub unix_seconds: i64,
    /// Date or time formatted by the shell for display.
    pub label: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscBadge {
    pub label: &'static str,
    pub detail: String,
    pub mega_cd_pairing: bool,
}

/// The console a Sega disc starts on. A disc announces itself as 32X CD with
/// `SEGA 32X`, space padded to 16 bytes, at `$100` of its first sector. `Auto`
/// follows that, the known retail releases, and what an earlier run of the
/// disc showed. The player's choice here always wins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscTargetChoice {
    Auto,
    MegaCd,
    X32Cd,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscChoice {
    Auto,
    File,
    Off,
    Pair32x,
    Unpair32x,
}

pub const REMOVE_MEGA_CD_PAIRING: &str = "Remove Mega CD pairing";

/// Neo Geo cartridge set metadata for clone grouping, version picker, and support status.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoGeoEntry {
    pub set: String,
    pub parent: Option<String>,
    pub support: String,
    pub aes_only: bool,
}

impl NeoGeoEntry {
    /// Group key for clone collapsing: parent set name when a clone, else this set's name.
    #[must_use]
    pub fn group_key(&self) -> &str {
        self.parent.as_deref().unwrap_or(&self.set)
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent cartridge metadata flags"
)]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CartridgeDetails {
    pub xband: bool,
    pub sgb_enhanced: bool,
    /// A Jaguar cartridge image without its boot header. The same game often
    /// has a whole image beside it, with the same title.
    pub no_boot_header: bool,
    pub recent_only: bool,
    pub missing: bool,
    /// The title is in the build and has no file (ADR-0066 rule B2). The
    /// commands that need a file are absent: "More game actions" holds only
    /// Game settings, and the row has no context menu.
    pub built_in: bool,
    /// What the original package of a title of the build held, one line for
    /// each game, in the player's language.
    pub box_contents: Option<String>,
    /// The regions whose name counts for this game, the first one first. The
    /// game's family reads them from its settings.
    pub name_regions: &'static [NameRegion],
    /// The regional names of a title of the build. Those of a file are in its
    /// database record.
    pub names: Vec<RegionName>,
    pub disc: Option<DiscBadge>,
    /// The stored "Disc system" choice of a Sega disc game. `None` hides it.
    pub disc_target: Option<DiscTargetChoice>,
    /// The slots that take a second medium, in the order of the machine.
    pub attached: Vec<AttachedSlot>,
    /// Console form-factor badge shown alongside the system chip (e.g.
    /// `"NES-001"`, `"Famicom"`, `"Dendy"` on `"NES / Famicom"`, ADR-0029 §1.3).
    pub console_badge: Option<String>,
    pub header_name: Option<String>,
    pub archive: Option<String>,
    pub file: Option<String>,
    pub code: Option<String>,
    /// Arcade set whose revisions include this game.
    pub parent_set: Option<String>,
    pub arcade_board: Option<String>,
    pub publisher: Option<String>,
    pub year: Option<u16>,
    pub neogeo: Option<NeoGeoEntry>,
}

impl CartridgeDetails {
    /// The badge for what sets this image apart from others of its system.
    #[must_use]
    pub fn flag_badge(&self) -> Option<String> {
        if self.sgb_enhanced {
            Some(t!("library-badge-sgb-enhanced"))
        } else if self.no_boot_header {
            Some(t!("library-badge-no-boot-header"))
        } else {
            None
        }
    }
}

/// A slot of the machine that takes a medium beside the game (ADR-0066 rule
/// B5).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttachedSlot {
    /// The catalogue message that names the slot.
    pub label: &'static str,
    /// The name of what is in it.
    pub current: Option<String>,
}

/// What the player puts in an [`AttachedSlot`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachChoice {
    Nothing,
    /// A game of the library.
    Game(GameId),
    /// A file from the file dialog.
    File,
}

#[derive(Clone, Debug)]
pub struct Game {
    pub id: GameId,
    pub title: String,
    pub details: CartridgeDetails,
    /// Supplied by a host that has already hashed the file.
    pub sha1: Option<[u8; 20]>,
    /// Display label for the game or its launch configuration, if identified.
    pub system: Option<String>,
    /// The game's classification independently of its display label.
    pub catalogue_system: System,
    pub region: Option<String>,
    pub size_bytes: Option<u64>,
    /// When the game first entered the library, in seconds since the Unix
    /// epoch, as the host recorded it (UX-D2). The living room's Recently
    /// added shelf orders by it. `None` when the host keeps no record, as
    /// for a recent-only XBAND entry.
    pub date_added: Option<i64>,
    /// The player marked the game as a favourite (UX-D2). The host keeps
    /// it across restarts; the living room's Favourites shelf lists it.
    pub favourite: bool,
    pub last_played: Option<LastPlayed>,
}

impl Game {
    pub(crate) fn supports_game_gear_link(&self) -> bool {
        self.catalogue_system == System::GameGear && !self.details.built_in
    }

    pub(crate) fn has_mega_cd_pairing(&self) -> bool {
        self.details
            .disc
            .as_ref()
            .is_some_and(|badge| badge.mega_cd_pairing)
    }

    fn supports_companion_disc(&self) -> bool {
        if self.details.built_in {
            return false;
        }
        self.has_mega_cd_pairing()
            || self.catalogue_system == System::S32x
            || (self.catalogue_system == System::MegaDrive
                && self.details.archive.is_none()
                && !self.details.xband)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GameListCommand {
    FindHacks(GameId),
    FindHack(GameId, usize),
    /// Start an entry of [`SidebarFacts::variants`].
    PlayVariant(GameId, usize),
    /// Choose a pack outside the Packs folder for this game.
    AddPack(GameId),
    /// Forget an entry of [`SidebarFacts::added_packs`].
    RemovePack(GameId, usize),
    /// Choose a local patch file for this game.
    ApplyPatchFile(GameId),
    GameSettings(GameId),
    /// Change or copy a card of [`SidebarFacts::memory_cards`].
    MemoryCard(GameId, crate::memory_cards::Action),
    /// Factory reset of an entry of [`SidebarFacts::console_memories`].
    ResetMemory(GameId, usize),
    Reveal(GameId),
    LinkGameGears(GameId),
    Launch(GameId),
    RemoveFromRecents(GameId),
    Disc(GameId, DiscChoice),
    DiscTarget(GameId, DiscTargetChoice),
    /// Put something in an entry of [`CartridgeDetails::attached`].
    Attach(GameId, usize, AttachChoice),
    /// The first-run prompt's button: show the folder picker.
    AddFolder,
    /// The first-run prompt's Language picker (ADR-0023).
    Language(top_i18n::LanguageSetting),
    /// The library controls' Refresh button: rescan every folder.
    Refresh,
    /// The first-run screen's "How will you use `TopEmu`?" answer.
    SetAudience(crate::shell::Audience),
    /// The systems sidebar's context menu: start a console without a game,
    /// as Game → Start console without a game does (UX-A2).
    StartConsole(ConsoleBoot),
    /// The picture viewer's "Set as backdrop": store the game's backdrop
    /// (UX-C3). The list shows it at once; the host saves it in
    /// `[library_view.backdrops]`.
    SetBackdrop(GameId, BackdropChoice),
}

/// A console that starts without a game, on its BIOS alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleBoot {
    MegaLdUsa,
    MegaLdJapan,
    NeoGeoCd,
    Tdo,
    PcFx,
    Saturn,
    XegsGame,
    XegsBasic,
}

impl ConsoleBoot {
    /// Every one, in the order the menus list them.
    pub const ALL: [Self; 8] = [
        Self::MegaLdUsa,
        Self::MegaLdJapan,
        Self::NeoGeoCd,
        Self::Tdo,
        Self::PcFx,
        Self::Saturn,
        Self::XegsGame,
        Self::XegsBasic,
    ];

    /// The catalogue message that names the item (`shell.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::MegaLdUsa => "shell-menu-console-mega-ld-usa",
            Self::MegaLdJapan => "shell-menu-console-mega-ld-japan",
            Self::NeoGeoCd => "shell-menu-console-neo-geo-cd",
            Self::Tdo => "tdo-start-console",
            Self::PcFx => "pcfx-start-console",
            Self::Saturn => "saturn-start-console",
            Self::XegsGame => "a8-menu-start-game",
            Self::XegsBasic => "a8-menu-start-basic",
        }
    }
}

/// Folder and scan state supplied by the host.
#[derive(Clone, Copy, Debug, Default)]
pub struct LibraryStatus {
    /// How many folders the library scans. Zero means no configured folders.
    pub folders: usize,
    /// A scan is running; identified games are published as it proceeds.
    pub scanning: bool,
}

type Database = BTreeMap<&'static str, HashMap<[u8; 20], DatabaseGame>>;

impl Sort {
    fn compare(self, a: &Entry, b: &Entry, results: &Database) -> Ordering {
        let cmp = match self.column {
            Column::Title => self.values(Some(&a.title), Some(&b.title)),
            Column::HeaderName => self.values(a.header_name.as_ref(), b.header_name.as_ref()),
            Column::Compatibility => self.values(
                a.compatibility(results).and_then(Compat::level),
                b.compatibility(results).and_then(Compat::level),
            ),
            Column::System => self.values(a.system.as_ref(), b.system.as_ref()),
            Column::Region => self.values(a.region.as_ref(), b.region.as_ref()),
            Column::Size => self.values(a.game.size_bytes, b.game.size_bytes),
            Column::LastPlayed => self.values(a.last_played(), b.last_played()),
        };
        cmp.then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.game.id.cmp(&b.game.id))
    }

    fn values<T: Ord>(self, a: Option<T>, b: Option<T>) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if self.descending => b.cmp(&a),
            (Some(a), Some(b)) => a.cmp(&b),
            // Unknown values stay at the bottom in both directions.
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
}

struct Entry {
    header_name: Option<String>,
    set_code: Option<String>,
    /// The title the host gave: of the file, its header or the catalogue.
    source_title: String,
    /// The region whose name the row shows.
    name_region: Option<NameRegion>,
    /// Every other text the title search finds, in lower case.
    other_titles: Vec<String>,
    game: Game,
    title: String,
    system: Option<String>,
    region: Option<String>,
    hashes: Option<CartridgeHashes>,
    has_saves: bool,
}

impl From<Game> for Entry {
    fn from(game: Game) -> Self {
        debug_assert_ne!(
            game.catalogue_system,
            System::All,
            "a game needs a catalogue system"
        );
        Self {
            title: game.title.to_lowercase(),
            source_title: game.title.clone(),
            name_region: None,
            other_titles: Vec::new(),
            header_name: game.details.header_name.as_ref().map(|s| s.to_lowercase()),
            set_code: game
                .details
                .code
                .as_ref()
                .filter(|_| game.catalogue_system == System::Arcade)
                .map(|code| code.to_lowercase()),
            system: game.system.as_ref().map(|s| s.to_lowercase()),
            region: game.region.as_ref().map(|s| s.to_lowercase()),
            game,
            hashes: None,
            has_saves: false,
        }
    }
}

impl Entry {
    /// A clone picker must stay on the selected launch path, even in All Games.
    fn version_group(&self) -> Option<(System, &str)> {
        let set = self.game.details.neogeo.as_ref()?;
        Some((self.game.catalogue_system, set.group_key()))
    }

    fn database<'a>(&self, database: &'a Database) -> Option<&'a DatabaseGame> {
        let hash = self.game.sha1?;
        match self.game.catalogue_system {
            System::Tdo | System::Jaguar | System::JaguarCd => {
                let key = MediaGame::from_game(&self.game)?;
                database.get(key.system)?.get(&hash)
            }
            _ => database.values().rev().find_map(|system| system.get(&hash)),
        }
    }

    /// The regional names of the game: its own, or those of its record.
    fn names<'a>(&'a self, database: &'a Database) -> &'a [RegionName] {
        if self.game.details.names.is_empty() {
            self.database(database)
                .map_or(&[], |record| record.names.as_slice())
        } else {
            &self.game.details.names
        }
    }

    /// Work out the title the row shows (ADR-0066 §2.14): the name for the
    /// first of the game's regions that has one, else the title without
    /// regional names.
    fn update_title(&mut self, database: &Database, use_names: bool) {
        let names = self.names(database);
        let shown = names::first(names, self.game.details.name_regions).filter(|_| use_names);
        let record_title = matches!(
            self.game.catalogue_system,
            System::Tdo | System::Jaguar | System::JaguarCd
        );
        let title = if let Some(shown) = shown {
            &shown.name
        } else {
            self.database(database)
                .filter(|_| record_title)
                .and_then(|record| record.title.as_ref())
                .unwrap_or(&self.source_title)
        };
        let name_region = shown.map(|name| name.region);
        let other_titles = if names.is_empty() {
            Vec::new()
        } else {
            names
                .iter()
                .map(|name| &name.name)
                .chain([&self.source_title])
                .map(|name| name.to_lowercase())
                .collect()
        };
        let title = (self.game.title != *title).then(|| title.clone());
        self.name_region = name_region;
        self.other_titles = other_titles;
        if let Some(title) = title {
            self.title = title.to_lowercase();
            self.game.title = title;
        }
    }

    /// Whether the title, or another name of the game, contains `text`, which
    /// is in lower case.
    fn title_contains(&self, text: &str) -> bool {
        self.title.contains(text) || self.other_titles.iter().any(|title| title.contains(text))
    }

    fn compatibility(&self, database: &Database) -> Option<Compat> {
        self.game.sha1.map(|_| {
            self.database(database)
                .and_then(|record| record.compatibility.as_ref())
                .map_or(Compat::Untested, |result| result.state)
        })
    }

    fn last_played(&self) -> Option<i64> {
        self.game.last_played.as_ref().map(|date| date.unix_seconds)
    }

    fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            self.title_contains(word)
                || self
                    .set_code
                    .as_ref()
                    .is_some_and(|code| code.contains(word))
                || self.header_name.as_ref().is_some_and(|s| s.contains(word))
                || self.system.as_ref().is_some_and(|s| s.contains(word))
                || self.region.as_ref().is_some_and(|s| s.contains(word))
        })
    }
}

#[derive(Default)]
struct LibraryFilter {
    system: System,
    text: String,
    recently_played: bool,
    facets: filters::Filters,
}

impl Entry {
    fn cover(&self, database: &Database, height: u16) -> Option<MediaKey> {
        let source = self
            .database(database)?
            .media
            .iter()
            .find_map(|media| media.front.as_ref())?;
        Some(MediaKey {
            game: MediaGame::from_game(&self.game)?,
            slot: MediaSlot::Front,
            source: source.clone(),
            height,
            effect: MediaEffect::Plain,
        })
    }

    fn pictures<'a>(
        &'a self,
        database: &'a Database,
    ) -> impl Iterator<Item = (MediaSlot, &'a MediaFile)> {
        let media = self
            .database(database)
            .map_or(&[][..], |game| game.media.as_slice());
        let front = media.iter().find_map(|media| media.front.as_ref());
        let back = media.iter().find_map(|media| media.back.as_ref());
        let title = media.iter().find_map(|media| media.title.as_ref());
        let shots = media
            .iter()
            .flat_map(|media| media.screenshots.iter())
            .zip(1..=MediaSlot::SCREENSHOTS);
        front
            .into_iter()
            .map(|file| (MediaSlot::Front, file))
            .chain(back.into_iter().map(|file| (MediaSlot::BoxBack, file)))
            .chain(title.into_iter().map(|file| (MediaSlot::Title, file)))
            .chain(shots.map(|(file, number)| (MediaSlot::Screenshot(number), file)))
    }
    /// The blurred backdrop key for the game hero: the picture `choice`
    /// resolves to among this game's pictures, `height` pixels tall.
    fn backdrop(
        &self,
        database: &Database,
        game: MediaGame,
        choice: BackdropChoice,
        height: u16,
    ) -> Option<MediaKey> {
        let slots: Vec<MediaSlot> = self.pictures(database).map(|(slot, _)| slot).collect();
        let slot = choice.resolve(&slots)?;
        let (_, file) = self.pictures(database).find(|(shown, _)| *shown == slot)?;
        let key = MediaKey {
            game,
            slot,
            source: file.clone(),
            height,
            effect: MediaEffect::Plain,
        };
        Some(key.backdrop(height))
    }

    fn viewer_picture(
        &self,
        database: &Database,
        game: MediaGame,
        index: usize,
    ) -> Option<MediaKey> {
        let mut pictures = self.pictures(database);
        let (slot, file) = if index == 0 {
            pictures.find(|(slot, _)| *slot == MediaSlot::Front)?
        } else {
            pictures
                .filter(|(slot, _)| *slot != MediaSlot::Front)
                .nth(index - 1)?
        };
        Some(MediaKey {
            game,
            slot,
            source: file.clone(),
            height: 0,
            effect: MediaEffect::Plain,
        })
    }
}

/// View state for one game list. Owns only a snapshot of the shell's catalog.
#[derive(Default)]
pub struct GameList {
    /// A firmware launch row, excluded from game counts and play history.
    entries: HashMap<GameId, Entry>,
    rows: Vec<GameId>,
    arcade: arcade::Tree,
    filter: LibraryFilter,
    counts: systems::Counts,
    sidebar: systems::Sidebar,
    details: sidebar::Sidebar,
    details_game: Option<GameId>,
    soundtrack_request: Option<GameId>,
    /// The active album the host plays, for the "Now playing" mini bar
    /// (UX-C4): it stays while the player browses other games.
    now_playing: Option<(GameId, Soundtrack)>,
    /// A command from the mini bar, waiting for the host.
    soundtrack_command: Option<SoundtrackCommand>,
    details_request: Option<(GameId, SidebarData)>,
    report_logs: HashMap<GameId, String>,
    details_facts: Option<((GameId, SidebarData), std::sync::Arc<SidebarFacts>)>,
    pictures: media::Pictures,
    cover_height: u16,
    lookahead: std::ops::Range<usize>,
    empty_widget: Option<egui::Id>,
    /// The filter's type-to-search target, laid out with the toolbar and
    /// registered once the list has taken this pass's focus changes.
    type_ahead: Option<crate::bridge::TypeAhead>,
    table_headers: [Option<egui::Id>; Column::ALL.len()],
    sort_trigger: Option<egui::Id>,
    grid_columns: Option<usize>,
    grid_wheel: grid::WheelZoom,
    pub view: LibraryView,
    database: Database,
    /// The option "Use database names" is off: a row shows its own title.
    own_titles: bool,
    regions: BTreeSet<String>,
    visible_games: Vec<GameId>,
    focus: ListFocus<GameId>,
    version_selection: BTreeMap<(System, String), GameId>,
    changed: bool,
    status: LibraryStatus,
    scan_progress: Option<String>,
    /// The entry the host is loading, drawn with a spinner over it.
    launching: Option<GameId>,
    /// The shell's view, copied on every pass. The first-run screen
    /// preselects it.
    pub(crate) audience: crate::shell::Audience,
    /// Guest diagnostics each game reported in this session, listed in its
    /// Details as notes for developers.
    developer_notes: HashMap<GameId, Vec<crate::shell::GuestCard>>,
    /// The player's resolved motion preference (UX-C0): grid cards lift
    /// and loading covers sweep only with full motion.
    motion: Motion,
    /// A row shown has a tall (2:3) box, so the grid's cover slot takes
    /// that shape (UX-C2).
    rows_tall: bool,
    /// The Continue playing shelf's games, most recently played first,
    /// with when each was played (UX-C2).
    continue_playing: Vec<(GameId, i64)>,
    /// The host's answer for those games: the latest readable save state
    /// of each that has one (UX-C0 query).
    recent_saves: HashMap<GameId, LatestSave>,
    /// The save thumbnails' textures, made when first drawn.
    shelf_textures: HashMap<GameId, egui::TextureHandle>,
    /// The shelf's games drawn on this pass, for the picture plan.
    shelf_shown: Vec<GameId>,
    /// The backdrop each game's player chose; a game on the default has
    /// no entry (UX-C3).
    backdrops: HashMap<MediaGame, BackdropChoice>,
    /// Counts changes to what the living room's shelves are built from:
    /// the catalogue, the Continue playing query and its save states. The
    /// living room rebuilds Home only when it moves (UX-D5).
    tv_revision: u64,
}

impl GameList {
    pub(crate) fn begin_soundtrack_frame(&mut self) {
        self.soundtrack_request = None;
    }

    /// The game whose Soundtrack tab is shown, if any, and a player
    /// command from this pass, if any. The command names the album it is
    /// for: the selected game's (the tab) or the active one (the mini bar).
    pub fn soundtrack_request(&mut self) -> (Option<GameId>, Option<SoundtrackCommand>) {
        let command = self
            .details
            .transport
            .take()
            .or_else(|| self.soundtrack_command.take());
        (self.soundtrack_request, command)
    }

    pub fn set_soundtrack(&mut self, value: Option<(GameId, Soundtrack)>) -> bool {
        if self.details.soundtrack == value {
            return false;
        }
        self.details.soundtrack = value;
        true
    }

    /// Mark the entry the host is loading. A Launch this list emits marks
    /// its entry itself, in the same pass as the click; the host's answer
    /// replaces it on the next pass.
    pub fn set_launching(&mut self, game: Option<GameId>) {
        self.launching = game;
    }

    #[must_use]
    pub fn launching(&self) -> Option<GameId> {
        self.launching
    }

    /// The player's resolved motion preference. The shell copies it from
    /// its model on every pass.
    pub fn set_motion(&mut self, motion: Motion) {
        self.motion = motion;
    }

    /// The games the Continue playing shelf shows, most recently played
    /// first, each with when it was played, at most five. The host asks
    /// for their latest save states whenever this changes and answers with
    /// [`set_recent_saves`](Self::set_recent_saves). Empty when nothing
    /// has been played.
    #[must_use]
    pub fn continue_playing(&self) -> &[(GameId, i64)] {
        &self.continue_playing
    }

    /// The host's answer to the recent-saves query: the shelf shows each
    /// game's latest state, and the game's cover where it has none.
    /// Returns whether anything changed.
    pub fn set_recent_saves(&mut self, saves: impl IntoIterator<Item = RecentSave>) -> bool {
        let saves: HashMap<GameId, LatestSave> = saves
            .into_iter()
            .filter_map(|save| Some((save.game, save.latest?)))
            .collect();
        if saves == self.recent_saves {
            return false;
        }
        let kept = &self.recent_saves;
        self.shelf_textures.retain(|game, _| {
            saves
                .get(game)
                .is_some_and(|save| kept.get(game) == Some(save))
        });
        self.recent_saves = saves;
        self.tv_revision = self.tv_revision.wrapping_add(1);
        true
    }

    pub fn set_report_logs(&mut self, names: HashMap<GameId, String>) {
        self.report_logs = names;
    }

    /// Replace the library snapshot whenever a scan or play history changes.
    /// Include recent launch targets from outside the scanned folders here too.
    /// Each launch target has one ID. Play history comes from successful launches.
    pub fn set_games(&mut self, games: impl IntoIterator<Item = Game>) {
        self.entries = games
            .into_iter()
            .map(|game| (game.id, game.into()))
            .collect();
        self.changed = true;
        self.tv_revision = self.tv_revision.wrapping_add(1);
    }

    /// Clear the search and filter choices for a manual refresh.
    pub fn clear_filters(&mut self) {
        self.filter.text.clear();
        self.filter.facets = filters::Filters::default();
        self.changed = true;
    }

    pub(crate) fn select_initial_game(&mut self) {
        if self.focus.row().is_none() {
            self.refresh();
            self.focus.keep_or_first(&self.rows);
        }
    }

    pub(crate) fn selected_game(&self) -> Option<GameId> {
        self.focus
            .row()
            .filter(|id| {
                self.rows.contains(id)
                    && self
                        .entries
                        .get(*id)
                        .is_some_and(|entry| !entry.game.details.missing)
            })
            .copied()
    }

    pub(crate) fn selected_game_gear(&self) -> Option<GameId> {
        let id = self.focus.row()?;
        self.entries
            .get(id)
            .filter(|entry| self.rows.contains(id) && entry.game.supports_game_gear_link())
            .map(|entry| entry.game.id)
    }

    pub(crate) fn selected_loose(&self) -> Option<&Game> {
        let id = self.focus.row()?;
        self.entries
            .get(id)
            .filter(|e| self.rows.contains(id) && e.game.supports_companion_disc())
            .map(|e| &e.game)
    }

    /// Apply a parsed snapshot of the published databases.
    pub fn set_database(&mut self, database: HashMap<[u8; 20], DatabaseGame>) {
        self.database = BTreeMap::from([("", database)]);
        self.changed = true;
    }

    /// Install one system snapshot by ownership, keeping the other systems.
    pub fn set_database_system(
        &mut self,
        system: &'static str,
        records: HashMap<[u8; 20], DatabaseGame>,
    ) {
        self.database.insert(system, records);
        self.changed = true;
    }

    /// The option "Use database names": show the name a game has in the region
    /// its family gives. A game without regional names is not changed.
    pub fn set_database_names(&mut self, enabled: bool) {
        self.changed |= self.own_titles == enabled;
        self.own_titles = !enabled;
    }

    /// The regions whose name counts for one listed game, the first one first.
    pub fn set_name_regions(&mut self, id: GameId, regions: &'static [NameRegion]) {
        if let Some(entry) = self.entries.get_mut(&id)
            && entry.game.details.name_regions != regions
        {
            entry.game.details.name_regions = regions;
            self.changed = true;
        }
    }

    /// Apply a background hash result to a cartridge that is still listed.
    pub fn set_cartridge_hashes(&mut self, id: GameId, hashes: CartridgeHashes, has_saves: bool) {
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.game.sha1 = Some(hashes.sha1);
            entry.hashes = Some(hashes);
            entry.has_saves = has_saves;
            self.changed = true;
        }
    }

    #[must_use]
    pub fn cartridge_hashes(&self, id: GameId) -> Option<CartridgeHashes> {
        self.entries.get(&id)?.hashes
    }

    /// Published metadata joined to a listed game by its normalized SHA-1.
    #[must_use]
    pub fn database_game(&self, id: GameId) -> Option<&DatabaseGame> {
        self.entries.get(&id)?.database(&self.database)
    }

    /// Published metadata for a cartridge SHA-1, listed or not. The
    /// running game looks its cheats up this way.
    #[must_use]
    pub fn database_by_sha1(&self, sha1: [u8; 20]) -> Option<&DatabaseGame> {
        self.database
            .values()
            .rev()
            .find_map(|system| system.get(&sha1))
    }

    /// Published metadata keyed by system and SHA-1, including unlisted games.
    #[must_use]
    pub fn database_by_system_sha1(&self, system: &str, sha1: [u8; 20]) -> Option<&DatabaseGame> {
        self.database.get(system)?.get(&sha1)
    }

    #[must_use]
    pub fn visible_games(&self) -> &[GameId] {
        &self.visible_games
    }

    #[must_use]
    pub fn details_request(&self) -> Option<(GameId, SidebarData)> {
        self.details_request
    }

    pub fn set_sidebar_facts(
        &mut self,
        key: (GameId, SidebarData),
        facts: std::sync::Arc<SidebarFacts>,
    ) {
        self.details.invalidate_saves();
        self.details_facts = Some((key, facts));
    }

    /// Keep a guest diagnostic `game` reported for its Details. The same
    /// card is listed once.
    pub fn add_developer_note(&mut self, game: GameId, card: crate::shell::GuestCard) {
        let notes = self.developer_notes.entry(game).or_default();
        if !notes.contains(&card) {
            notes.push(card);
        }
    }

    /// Forget the notes for developers of `game`.
    pub fn clear_developer_notes(&mut self, game: GameId) {
        self.developer_notes.remove(&game);
    }

    /// The notes for developers `game`'s Details lists.
    #[must_use]
    pub fn developer_notes(&self, game: GameId) -> &[crate::shell::GuestCard] {
        self.developer_notes
            .get(&game)
            .map_or(&[][..], Vec::as_slice)
    }

    pub fn clear_sidebar_facts(&mut self) {
        self.details.invalidate_saves();
        self.details_facts = None;
    }

    /// The backdrops the host stored, replacing any set before. Default
    /// choices are dropped.
    pub fn set_backdrops(
        &mut self,
        backdrops: impl IntoIterator<Item = (MediaGame, BackdropChoice)>,
    ) {
        self.backdrops = backdrops
            .into_iter()
            .filter(|(_, choice)| *choice != BackdropChoice::Default)
            .collect();
    }

    /// The backdrop the player chose for a game.
    #[must_use]
    pub fn backdrop(&self, id: GameId) -> BackdropChoice {
        self.media_game(id)
            .and_then(|game| self.backdrops.get(&game).copied())
            .unwrap_or_default()
    }

    /// The key the game's pictures, and its stored backdrop, go by. `None`
    /// for a game the media index does not cover.
    #[must_use]
    pub fn media_game(&self, id: GameId) -> Option<MediaGame> {
        MediaGame::from_game(&self.entries.get(&id)?.game)
    }

    #[must_use]
    pub fn media_plan(&self) -> &MediaPlan {
        &self.pictures.plan
    }

    pub fn receive_picture(
        &mut self,
        key: MediaKey,
        image: std::sync::Arc<egui::ColorImage>,
    ) -> bool {
        self.pictures.receive(key, image)
    }

    pub fn picture_unavailable(&mut self, key: &MediaKey, need: u64) -> bool {
        self.pictures.mark_unavailable(key, need)
    }

    pub fn clear_pictures(&mut self) {
        self.pictures.clear();
    }

    pub(crate) fn reset_picture_device(&mut self) {
        self.pictures.reset_device();
        self.details.reset_picture_device();
        // The shelf's textures go with the device; the retained thumbnails
        // make them again on the next pass.
        self.shelf_textures.clear();
    }

    /// The columns drawn now. The System column steps aside while a single
    /// system is shown, and comes back for All Games and Recently
    /// played (UX-A5). The stored preference is kept as it is.
    fn table_view(&self) -> LibraryView {
        let mut view = self.view;
        // The Arcade table uses the existing secondary text column for
        // the set code. Keep the saved column preferences for other systems.
        if self.arcade_table() {
            view.system = System::Arcade;
            view.mode = ViewMode::Table;
            for column in Column::ALL {
                view.columns[column as usize].visible = matches!(
                    column,
                    Column::Title | Column::HeaderName | Column::Compatibility
                );
            }
            return view;
        }
        view.system = System::All;
        let single = !self.filter.recently_played && self.filter.system != System::All;
        let others = view
            .columns
            .iter()
            .enumerate()
            .any(|(index, style)| style.visible && index != Column::System as usize);
        if single && others {
            view.columns[Column::System as usize].visible = false;
        }
        view
    }

    fn sort(&self) -> Sort {
        if self.filter.recently_played {
            self.view.recent_sort
        } else {
            self.view.all_sort
        }
    }

    fn sort_by(&mut self, ui: &Ui, column: Column) {
        let current = self.sort();
        let sort = if current.column == column {
            Sort {
                descending: !current.descending,
                ..current
            }
        } else {
            Sort::new(column)
        };
        if self.filter.recently_played {
            self.view.recent_sort = sort;
        } else {
            self.view.all_sort = sort;
        }
        self.changed = true;
        self.focus.scroll_to_selection();
        ui.ctx().request_repaint();
    }

    fn set_mode(&mut self, ui: &Ui, mode: ViewMode) {
        if self.view.mode != mode {
            let leaving_control = ui.memory(|memory| {
                self.empty_widget.is_some_and(|id| memory.has_focus(id))
                    || match self.table_view().mode {
                        ViewMode::Table => self.header_in(memory),
                        ViewMode::Grid | ViewMode::List => {
                            mode == ViewMode::Table
                                && self.sort_trigger.is_some_and(|id| memory.has_focus(id))
                        }
                    }
            });
            if self.focus.has_focus(ui) || leaving_control {
                self.focus.enter();
            }
            self.view.mode = mode;
            self.changed = true;
            self.focus.scroll_to_selection();
            ui.ctx().request_repaint();
        }
    }

    fn header_in(&self, memory: &egui::Memory) -> bool {
        self.table_headers
            .iter()
            .flatten()
            .any(|&id| memory.has_focus(id))
    }

    /// A column header of the table holds the keyboard focus.
    fn header_focused(&self, ui: &Ui) -> bool {
        ui.memory(|memory| self.header_in(memory))
    }

    fn view_shortcut(&mut self, ui: &Ui, switch: egui::Id) {
        let shortcut = |key| ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, key));
        let mode = if shortcut(Key::Num1) {
            ViewMode::Table
        } else if shortcut(Key::Num2) {
            ViewMode::Grid
        } else if shortcut(Key::Num3) {
            ViewMode::List
        } else {
            return;
        };
        if presentation::view_switch_focused(ui, switch, self.view.mode) {
            presentation::focus_view_switch(ui, switch, mode);
        }
        self.set_mode(ui, mode);
    }

    pub fn set_status(&mut self, status: LibraryStatus) {
        self.changed |= (status.folders == 0) != (self.status.folders == 0);
        self.status = status;
    }

    pub fn set_scan_progress(&mut self, progress: Option<String>) {
        self.scan_progress = progress;
    }

    pub(crate) fn scan_progress(&self) -> Option<&str> {
        self.scan_progress.as_deref()
    }

    /// The games in the library, as the systems list's All row counts
    /// them. The Player view's idle status bar shows it (UX-A3).
    pub(crate) fn game_count(&self) -> usize {
        self.counts.present[System::All as usize]
    }

    pub(crate) fn scanning(&self) -> bool {
        self.status.scanning
    }

    /// Draw the list within the available area and return a launch intent.
    pub fn show(&mut self, ui: &mut Ui) -> Option<GameListCommand> {
        self.show_with_shortcuts(ui, true)
    }

    /// The dock shares the root layer. Keep the library clickable without
    /// letting its global shortcuts or type-to-search take settings input.
    pub(crate) fn show_with_shortcuts(
        &mut self,
        ui: &mut Ui,
        shortcuts: bool,
    ) -> Option<GameListCommand> {
        design::motion::apply_style(ui.ctx(), self.motion);
        self.visible_games.clear();
        self.shelf_shown.clear();
        self.cover_height = 0;
        self.lookahead = 0..0;
        self.pictures.prepare(ui.ctx());
        self.begin_soundtrack_frame();
        self.details_request = None;
        let previous_system = self.filter.system;
        self.refresh();
        let mut area = ui.available_rect_before_wrap();
        let sidebar_id = ui.make_persistent_id("library systems");
        let drawer_id = sidebar_id.with("drawer");
        if previous_system != self.filter.system {
            let systems = if self.sidebar.drawer_is_open() {
                drawer_id
            } else {
                sidebar_id
            };
            if self.focus.has_focus(ui) {
                self.focus.enter();
            } else if systems::Sidebar::focused(ui, systems, previous_system, &self.counts) {
                self.sidebar.enter(ui, systems, self.filter.system);
            }
        }
        let collection_has_focus = self.focus.has_focus(ui)
            || self
                .empty_widget
                .is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        self.draw_pad_hints(ui, &mut area, sidebar_id, drawer_id, collection_has_focus);
        self.draw_now_playing(ui, &mut area);
        let narrow_details = area.width() < sidebar::NARROW_AT;
        let details_id = ui.make_persistent_id("library game details");
        let has_details = !self.rows.is_empty();
        if self.details.return_to_collection(ui) {
            self.focus.enter();
        }
        let keyboard = shortcuts
            && !self.sidebar.drawer_is_open()
            && !self.details.modal()
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()));
        if keyboard && has_details && !egui::Popup::is_any_open(ui.ctx()) {
            self.details_keys(ui, details_id, narrow_details, collection_has_focus);
        }
        let (sidebar_rect, collection, details_rect, narrow, rail) =
            self.panel_rects(area, area.width(), has_details, narrow_details);

        if !narrow && self.sidebar.drawer_is_open() {
            self.sidebar.drawer = systems::Drawer::Closed;
            self.sidebar.enter(ui, sidebar_id, self.filter.system);
        }

        self.navigate_collection(
            ui,
            sidebar_id,
            collection_has_focus && !self.details.modal(),
        );
        let toggle = shortcuts
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
            && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::B));
        if toggle && !self.sidebar.drawer_is_open() && !self.details.modal() {
            self.toggle_systems(ui, narrow);
        }
        let action = self.draw_systems(ui, sidebar_rect, sidebar_id, rail);
        let mut console = match action {
            Some(systems::Action::StartConsole(boot)) => Some(GameListCommand::StartConsole(boot)),
            _ => None,
        };
        if !self.sidebar.drawer_is_open() {
            self.systems_action(ui, action, narrow);
        }

        let command = self.draw_collection(ui, collection, sidebar_id, details_id, shortcuts);

        let details = if has_details {
            self.draw_details(ui, details_id, details_rect, area, narrow_details)
        } else {
            self.details.reset();
            None
        };
        if self.sidebar.drawer_is_open() {
            let drawer = self.draw_systems_drawer(ui, area, drawer_id);
            console = console.or(drawer);
        }
        self.plan_pictures(
            ui,
            (!narrow_details && self.view.details_open) || self.details.modal(),
        );
        command.or(details).or(console)
    }

    fn draw_systems(
        &mut self,
        ui: &mut Ui,
        sidebar_rect: egui::Rect,
        sidebar_id: egui::Id,
        rail: bool,
    ) -> Option<systems::Action> {
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("systems shelf")
                .max_rect(sidebar_rect),
            |ui| {
                let shown = (self.filter.system, self.filter.recently_played);
                if self.sidebar.drawer_is_open() {
                    systems::Sidebar::default().draw(ui, sidebar_id, &self.counts, shown, rail)
                } else {
                    self.sidebar.draw(ui, sidebar_id, &self.counts, shown, rail)
                }
            },
        )
        .inner
    }

    fn draw_collection(
        &mut self,
        ui: &mut Ui,
        collection: egui::Rect,
        sidebar_id: egui::Id,
        details_id: egui::Id,
        shortcuts: bool,
    ) -> Option<GameListCommand> {
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("library collection")
                .max_rect(collection)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(collection));
                Frame::new()
                    .fill(DARK.panel)
                    .inner_margin(space::LG)
                    .show(ui, |ui| self.draw(ui, sidebar_id, details_id, shortcuts))
                    .inner
            },
        )
        .inner
    }

    fn panel_rects(
        &self,
        area: egui::Rect,
        window_width: f32,
        has_details: bool,
        narrow_details: bool,
    ) -> (egui::Rect, egui::Rect, egui::Rect, bool, bool) {
        let details_width = if !has_details {
            0.
        } else if narrow_details || !self.view.details_open {
            sidebar::RAIL_WIDTH
        } else {
            f32::from(self.view.details_width)
        }
        .min(area.width() / 2.);
        let content =
            egui::Rect::from_min_max(area.min, pos2(area.right() - details_width, area.bottom()));
        let details_rect = egui::Rect::from_min_max(content.right_top(), area.max);
        let narrow =
            window_width < systems::OPEN_AT || content.width() < 480. + systems::OPEN_WIDTH;
        let rail = narrow || !self.view.systems_open;
        let width = if rail {
            systems::RAIL_WIDTH
        } else {
            systems::OPEN_WIDTH
        };
        let sidebar_rect =
            egui::Rect::from_min_size(area.min, vec2(width.min(content.width()), area.height()));
        let collection =
            egui::Rect::from_min_max(pos2(sidebar_rect.right(), area.top()), content.max);

        (sidebar_rect, collection, details_rect, narrow, rail)
    }

    fn details_keys(
        &mut self,
        ui: &Ui,
        details_id: egui::Id,
        narrow: bool,
        collection_has_focus: bool,
    ) {
        let take = |modifiers, key| sidebar::take(ui, modifiers, key);
        if collection_has_focus
            && let Some(id) = self.selected_game()
            && self.arcade.toggle_key(ui, id)
        {
            self.arcade.toggle(id);
            self.changed = true;
            self.refresh();
            return;
        }
        // On a column header the pad's X button opens the column chooser.
        let columns = crate::bridge::pad_active(ui) && self.header_focused(ui);
        if !columns && take(Modifiers::COMMAND, Key::I) {
            if self.details.toggle(ui, narrow, &mut self.view) {
                self.focus.enter();
            }
            ui.ctx().request_repaint();
        } else if collection_has_focus
            && self.selected_game().is_some()
            && (take(Modifiers::NONE, Key::Tab)
                || (self.view.mode != ViewMode::Grid && take(Modifiers::NONE, Key::ArrowRight)))
        {
            self.details
                .enter_from_collection(ui, details_id, narrow, &mut self.view);
        }
    }

    fn plan_pictures(&mut self, ui: &Ui, sidebar_open: bool) {
        let mut plan = MediaPlan::default();
        let selected = self.focus.row().filter(|id| self.rows.contains(id));
        if let Some(entry) = selected.and_then(|id| self.entries.get(id))
            && let Some(game) = MediaGame::from_game(&entry.game)
        {
            plan.pin(game);
            if sidebar_open {
                if let Some(native) = self
                    .details
                    .viewer_index()
                    .and_then(|index| entry.viewer_picture(&self.database, game, index))
                {
                    plan.add(native, true);
                }
                for (slot, file) in entry.pictures(&self.database) {
                    plan.add(
                        MediaKey {
                            game,
                            slot,
                            source: file.clone(),
                            height: sidebar_height(ui),
                            effect: MediaEffect::Plain,
                        },
                        true,
                    );
                }
                let choice = self.backdrops.get(&game).copied().unwrap_or_default();
                if let Some(backdrop) = entry.backdrop(
                    &self.database,
                    game,
                    choice,
                    media::pixel_height(ui, sidebar::HERO_HEIGHT),
                ) {
                    plan.add(backdrop, true);
                }
            } else if let Some(cover) = entry.cover(&self.database, media::pixel_height(ui, 46.)) {
                plan.add(cover, true);
            }
        }
        plan.sidebar_pictures = plan.requests.len();
        // The mini bar's cover, for the album playing while the player
        // browses other games (UX-C4).
        if let Some(entry) = self
            .now_playing
            .as_ref()
            .and_then(|(id, _)| self.entries.get(id))
        {
            if let Some(game) = MediaGame::from_game(&entry.game) {
                plan.pin(game);
            }
            if let Some(cover) = entry.cover(&self.database, media::pixel_height(ui, 40.)) {
                plan.add(cover, true);
            }
        }
        // The shelf's games without a save state show their cover.
        for id in &self.shelf_shown {
            if let Some(entry) = self.entries.get(id)
                && !self.recent_saves.contains_key(id)
            {
                if let Some(game) = MediaGame::from_game(&entry.game) {
                    plan.pin(game);
                }
                if self.cover_height != 0
                    && let Some(cover) = entry.cover(&self.database, self.cover_height)
                {
                    plan.add(cover, true);
                }
            }
        }
        for (ids, online) in [
            (&self.visible_games[..], true),
            (&self.rows[self.lookahead.clone()], false),
        ] {
            for id in ids {
                let entry = &self.entries[id];
                if online && let Some(game) = MediaGame::from_game(&entry.game) {
                    plan.pin(game);
                }
                if self.cover_height != 0
                    && let Some(cover) = entry.cover(&self.database, self.cover_height)
                {
                    plan.add(cover, online);
                }
            }
        }
        self.pictures.set_plan(plan);
    }

    #[allow(clippy::too_many_lines)] // Keep the selected entry details in display order.
    fn draw_details(
        &mut self,
        ui: &mut Ui,
        id: egui::Id,
        rect: egui::Rect,
        area: egui::Rect,
        narrow: bool,
    ) -> Option<GameListCommand> {
        let selected = self
            .focus
            .row()
            .filter(|game| self.rows.contains(game))
            .or_else(|| self.rows.first())
            .copied()?;
        if self.details_game != Some(selected) {
            self.details_game = Some(selected);
            self.details.clear_media();
        }
        let entry = &self.entries[&selected];
        let sidebar_open = (!narrow && self.view.details_open) || self.details.modal();
        let mut cover = None;
        let mut pictures = Vec::new();
        let mut viewer_picture = None;
        let mut viewer_unavailable = None;
        let mut slots = Vec::new();
        let mut backdrop = None;
        let media_game = MediaGame::from_game(&entry.game);
        if let Some(game) = media_game {
            for (slot, file) in entry.pictures(&self.database) {
                let height = if sidebar_open {
                    sidebar_height(ui)
                } else {
                    media::pixel_height(ui, 46.)
                };
                let key = MediaKey {
                    game,
                    slot,
                    source: file.clone(),
                    height,
                    effect: MediaEffect::Plain,
                };
                slots.push(slot);
                if slot == MediaSlot::Front {
                    cover = self.pictures.get(ui.ctx(), &key);
                } else if sidebar_open {
                    pictures.push(sidebar::SidebarPicture {
                        slot,
                        label: slot.caption(),
                        image: self.pictures.get(ui.ctx(), &key),
                    });
                }
            }
            let choice = self.backdrops.get(&game).copied().unwrap_or_default();
            if sidebar_open
                && let Some(key) = entry.backdrop(
                    &self.database,
                    game,
                    choice,
                    media::pixel_height(ui, sidebar::HERO_HEIGHT),
                )
            {
                backdrop = self.pictures.get(ui.ctx(), &key);
            }
            if let Some(index) = self.details.viewer_index()
                && let Some(key) = entry.viewer_picture(&self.database, game, index)
            {
                viewer_picture = self
                    .pictures
                    .get(ui.ctx(), &key)
                    .map(|image| (index, image));
                viewer_unavailable = self.pictures.unavailable(&key).then_some(index);
            }
        }
        let versions = self.version_choices(selected);
        let attachable = self.attachable(&entry.game);
        let model = sidebar::Model {
            report_log: self.report_logs.get(&selected).map(String::as_str),
            game: &entry.game,
            state: entry.compatibility(&self.database),
            database: entry.database(&self.database),
            names: entry.names(&self.database),
            name_region: entry.name_region,
            source_title: &entry.source_title,
            hashes: entry.hashes,
            facts: self
                .details_facts
                .as_ref()
                .filter(|((game, data), _)| {
                    *game == selected && Some(*data) == self.details.tab.data()
                })
                .map(|(_, facts)| facts.as_ref()),
            cover,
            pictures: &pictures,
            viewer_picture,
            viewer_unavailable,
            hosted_cover: entry.cover(&self.database, 0).is_some(),
            backdrop,
            backdrop_slot: media_game.and_then(|game| {
                self.backdrops
                    .get(&game)
                    .copied()
                    .unwrap_or_default()
                    .resolve(&slots)
            }),
            can_set_backdrop: media_game.is_some(),
            versions: &versions,
            attachable: &attachable,
            developer_notes: self
                .developer_notes
                .get(&selected)
                .map_or(&[][..], Vec::as_slice),
            audience: self.audience,
            motion: self.motion,
        };
        let output = self.details.draw(
            ui,
            id,
            sidebar::PanelLayout { rect, area, narrow },
            &mut self.view,
            &model,
        );
        if let Some(GameListCommand::SetBackdrop(id, choice)) = output.command
            && let Some(game) = self
                .entries
                .get(&id)
                .and_then(|entry| MediaGame::from_game(&entry.game))
        {
            if choice == BackdropChoice::Default {
                self.backdrops.remove(&game);
            } else {
                self.backdrops.insert(game, choice);
            }
            ui.ctx().request_repaint();
        }
        if let Some(next_id) = output.select_version
            && let Some((system, group)) = self.entries.get(&next_id).and_then(Entry::version_group)
        {
            self.version_selection
                .insert((system, group.to_owned()), next_id);
            self.focus.request(next_id);
            self.details_game = Some(next_id);
            self.changed = true;
            ui.ctx().request_repaint();
        }
        if ((!narrow && self.view.details_open) || self.details.sheet)
            && !entry.game.details.missing
        {
            if self.details.tab == sidebar::Tab::Soundtrack {
                self.soundtrack_request = Some(selected);
            }
            self.details_request = self.details.tab.data().map(|data| (selected, data));
        }
        if output.collection {
            self.focus.enter();
            ui.ctx().request_repaint();
        }
        output.command
    }

    fn version_choices(&self, selected: GameId) -> Vec<sidebar::VersionChoice> {
        if self.arcade_table() {
            return Vec::new();
        }
        let Some(group) = self.entries.get(&selected).and_then(Entry::version_group) else {
            return Vec::new();
        };
        let mut versions: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(&id, entry)| {
                let meta = entry.game.details.neogeo.as_ref()?;
                (entry.version_group() == Some(group)).then(|| sidebar::VersionChoice {
                    id,
                    label: meta.set.clone(),
                    support: meta.support.clone(),
                    is_parent: meta.parent.is_none(),
                })
            })
            .collect();
        versions.sort_by(|a, b| {
            (!a.is_parent, a.label.as_str(), a.id).cmp(&(!b.is_parent, b.label.as_str(), b.id))
        });
        versions
    }

    /// The entries of the game's own system, for the slots beside its own.
    fn attachable(&self, game: &Game) -> Vec<(GameId, String)> {
        if game.details.attached.is_empty() {
            return Vec::new();
        }
        let mut titles: Vec<_> = self
            .entries
            .iter()
            .filter(|&(&id, entry)| {
                let details = &entry.game.details;
                id != game.id
                    && entry.game.catalogue_system == game.catalogue_system
                    && !(details.missing || details.built_in || details.recent_only)
            })
            .map(|(&id, entry)| (id, entry.game.title.clone()))
            .collect();
        titles.sort_by(|(a, first), (b, second)| (first, a).cmp(&(second, b)));
        titles
    }

    fn navigate_collection(&mut self, ui: &Ui, sidebar_id: egui::Id, has_focus: bool) {
        if has_focus
            && !self.sidebar.drawer_is_open()
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
        {
            let take = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
            if (self.view.mode != ViewMode::Grid || self.rows.is_empty())
                && take(Modifiers::NONE, Key::ArrowLeft)
            {
                self.sidebar.enter(ui, sidebar_id, self.filter.system);
            } else if take(Modifiers::COMMAND, Key::PageUp) {
                self.choose_system(self.counts.step(self.filter.system, false));
                self.focus.enter();
            } else if take(Modifiers::COMMAND, Key::PageDown) {
                self.choose_system(self.counts.step(self.filter.system, true));
                self.focus.enter();
            }
        }
    }

    fn draw_pad_hints(
        &self,
        ui: &Ui,
        area: &mut egui::Rect,
        sidebar_id: egui::Id,
        drawer_id: egui::Id,
        collection_has_focus: bool,
    ) {
        let has_systems = systems::Sidebar::focused(
            ui,
            if self.sidebar.drawer_is_open() {
                drawer_id
            } else {
                sidebar_id
            },
            self.filter.system,
            &self.counts,
        );
        let header = self.header_focused(ui);
        if crate::bridge::pad_active(ui)
            && (has_systems || collection_has_focus || header || self.details.focused(ui))
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()) || self.sidebar.drawer_is_open())
        {
            let hints = egui::Rect::from_min_max(
                pos2(area.left(), (area.bottom() - 32.).max(area.top())),
                area.max,
            );
            if self.details.focused(ui) {
                sidebar::Sidebar::hints(
                    ui,
                    hints,
                    &if self.view.details_open {
                        t!("library-hint-fold")
                    } else {
                        t!("library-hint-open")
                    },
                );
            } else if header {
                systems::draw_hints(
                    ui,
                    hints,
                    &[
                        ("A", t!("library-hint-sort").as_str()),
                        ("X", t!("library-hint-columns").as_str()),
                        ("LB RB", t!("library-hint-areas").as_str()),
                    ],
                );
            } else if collection_has_focus && !has_systems && self.selected_game().is_some() {
                systems::draw_hints(
                    ui,
                    hints,
                    &[
                        ("A", t!("library-hint-play").as_str()),
                        ("X", t!("library-hint-details").as_str()),
                        ("LB RB", t!("library-hint-areas").as_str()),
                        (
                            t!("library-hint-key-left").as_str(),
                            t!("library-hint-systems").as_str(),
                        ),
                    ],
                );
            } else {
                systems::pad_hints(ui, hints, has_systems);
            }
            area.max.y = hints.top();
        }
    }

    fn draw_systems_drawer(
        &mut self,
        ui: &Ui,
        area: egui::Rect,
        drawer_id: egui::Id,
    ) -> Option<GameListCommand> {
        let w = systems::OPEN_WIDTH.min(area.width());
        let drawer = design::modal(drawer_id)
            .backdrop_color(Color32::TRANSPARENT)
            .area(
                egui::Area::new(drawer_id)
                    .kind(egui::UiKind::Modal)
                    .order(egui::Order::Foreground)
                    .fixed_pos(area.min)
                    .constrain(false)
                    .fade_in(false)
                    .default_size(vec2(w, area.height())),
            )
            .frame(Frame::new().shadow(design::shadow::MODAL))
            .show(ui.ctx(), |ui| {
                if self.sidebar.drawer == systems::Drawer::Opening && !ui.is_sizing_pass() {
                    self.sidebar.enter(ui, drawer_id, self.filter.system);
                    self.sidebar.drawer = systems::Drawer::Open;
                }
                let backdrop =
                    egui::Rect::from_min_max(pos2(area.left() + w, area.top()), area.max);
                ui.painter().rect_filled(backdrop, 0, DARK.backdrop);
                ui.set_min_size(vec2(w, area.height()));
                ui.set_max_size(vec2(w, area.height()));
                ui.ctx().accesskit_node_builder(drawer_id, |node| {
                    node.set_label(t!("library-systems"));
                    node.set_modal();
                });
                self.sidebar.draw(
                    ui,
                    drawer_id,
                    &self.counts,
                    (self.filter.system, self.filter.recently_played),
                    false,
                )
            });
        let fold = ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::B));
        if drawer.should_close()
            || fold
            || matches!(
                drawer.inner,
                Some(systems::Action::Toggle | systems::Action::Collection)
            )
        {
            self.sidebar.drawer = systems::Drawer::Closed;
            self.focus.enter();
            ui.ctx().request_repaint();
        } else if let Some(systems::Action::Select(system)) = drawer.inner {
            self.choose_system(system);
            ui.ctx().request_repaint();
        } else if let Some(systems::Action::Board(board)) = drawer.inner {
            self.select_board(board);
            ui.ctx().request_repaint();
        } else if let Some(systems::Action::Recent) = drawer.inner {
            self.toggle_recent(ui);
        }
        match drawer.inner {
            Some(systems::Action::StartConsole(boot)) => Some(GameListCommand::StartConsole(boot)),
            _ => None,
        }
    }

    fn systems_action(&mut self, ui: &Ui, action: Option<systems::Action>, narrow: bool) {
        match action {
            Some(systems::Action::Toggle) => self.toggle_systems(ui, narrow),
            Some(systems::Action::Select(system)) => {
                self.choose_system(system);
                ui.ctx().request_repaint();
            }
            Some(systems::Action::Board(board)) => {
                self.select_board(board);
                ui.ctx().request_repaint();
            }
            Some(systems::Action::Recent) => self.toggle_recent(ui),
            Some(systems::Action::Collection) => {
                self.focus.enter();
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            // The command leaves the library in `show`.
            Some(systems::Action::StartConsole(_)) | None => {}
        }
    }

    fn toggle_systems(&mut self, ui: &Ui, narrow: bool) {
        if narrow {
            self.sidebar.drawer = systems::Drawer::Opening;
        } else {
            self.view.systems_open = !self.view.systems_open;
        }
        ui.ctx().request_repaint();
    }

    /// The systems sidebar's Recently played entry: narrow the list to
    /// played games, or show every game again.
    fn toggle_recent(&mut self, ui: &Ui) {
        self.filter.recently_played = !self.filter.recently_played;
        self.changed = true;
        ui.ctx().request_repaint();
    }

    fn choose_system(&mut self, system: System) {
        self.changed |= self.sidebar.board.take().is_some();
        if system == System::Arcade {
            self.sidebar.boards_open = true;
        }
        self.view.system = system;
        self.refresh();
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        sidebar_id: egui::Id,
        details_id: egui::Id,
        shortcuts: bool,
    ) -> Option<GameListCommand> {
        let filter_id = ui.make_persistent_id("game list filter");
        let keyboard = shortcuts
            && !self.sidebar.drawer_is_open()
            && !self.details.modal()
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()));
        if keyboard && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::F)) {
            ui.memory_mut(|memory| memory.request_focus(filter_id));
        }

        // Down or Enter in the filter moves to the list, entered at its
        // remembered row. Taken before the field sees them, so Enter does not
        // just drop the focus.
        if keyboard
            && ui.memory(|memory| memory.has_focus(filter_id))
            && ui.input_mut(|input| {
                input.consume_key(Modifiers::NONE, Key::ArrowDown)
                    | input.consume_key(Modifiers::NONE, Key::Enter)
            })
        {
            self.focus.enter();
        }

        let switch = ui.make_persistent_id("library view switch");
        let shortcuts = keyboard && !egui::Popup::is_any_open(ui.ctx());
        if shortcuts {
            self.view_shortcut(ui, switch);
        }
        let refresh = self.draw_toolbar(ui, filter_id, switch, shortcuts);
        let (removed, enter_collection) = self.filter.facets.chips(ui);
        if removed {
            self.changed = true;
            self.refresh();
            ui.ctx().request_repaint();
        }
        if enter_collection {
            self.focus.enter();
        }
        ui.add_space(space::MD);
        if self.view.mode == ViewMode::Grid && keyboard && !egui::Popup::is_any_open(ui.ctx()) {
            self.zoom_grid(ui);
        }
        let command = match self.table_view().mode {
            ViewMode::Table => {
                let viewport = ui.available_width();
                ScrollArea::horizontal()
                    .id_salt("library columns")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_min_width(viewport);
                        self.draw_headers(ui);
                        design::divider(ui, space::XXS);
                        self.refresh();
                        self.draw_rows(ui, sidebar_id, details_id)
                    })
                    .inner
            }
            ViewMode::Grid | ViewMode::List => self.draw_rows(ui, sidebar_id, details_id),
        };
        // After the rows: a row that took the focus in this pass already
        // waits, so the frame that focuses it starts the device's text input
        // and the next key's text is not lost.
        if let Some(target) = self.type_ahead.take()
            && (target.started || self.list_waits(ui))
        {
            target.register(ui.ctx());
        }
        command.or(refresh)
    }

    /// All Games asks for a folder while none is set. Titles of the build need
    /// no folder, so they do not answer the question: they are listed under
    /// their system, by a search and in Recently played, and in All Games once
    /// there is a folder. This is the only place that decides it.
    fn asks_for_folder(&self) -> bool {
        self.status.folders == 0
            && self.filter.system == System::All
            && self.filter.text.trim().is_empty()
            && !self.filter.recently_played
            && self.entries.values().all(|entry| {
                let details = &entry.game.details;
                details.built_in || details.recent_only
            })
    }

    fn empty_collection(&mut self, ui: &mut Ui) -> Option<GameListCommand> {
        let empty = ui.make_persistent_id("empty library collection");
        if self.asks_for_folder() {
            return draw_first_run(ui, &mut self.focus, &mut self.empty_widget, self.audience);
        }
        let response = ui.interact(
            ui.available_rect_before_wrap(),
            empty,
            Sense::focusable_noninteractive(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::List, true, t!("library-collection")));
        ui.ctx()
            .accesskit_node_builder(empty, |node| node.set_size_of_set(0));
        if self.focus.take_focus_request() {
            response.request_focus();
        }
        self.empty_widget = Some(empty);
        self.draw_empty(ui)
    }

    #[allow(clippy::too_many_lines)] // Keep the table layout, rows and keyboard focus in one pass.
    fn draw_rows(
        &mut self,
        ui: &mut Ui,
        sidebar_id: egui::Id,
        details_id: egui::Id,
    ) -> Option<GameListCommand> {
        let mut command = None;
        self.empty_widget = None;
        if self.rows.is_empty() {
            return self.empty_collection(ui);
        }
        let mode = self.table_view().mode;
        let cards = grid::Cards {
            tall: self.rows_tall,
            chip: self.filter.system == System::All,
        };
        let grid = (mode == ViewMode::Grid)
            .then(|| grid::layout(ui.available_width(), self.view.tile, cards));
        if grid.is_some() && self.shows_continue_playing() {
            command = self.draw_continue_playing(ui);
        }
        if let Some(grid) = grid
            && self
                .grid_columns
                .replace(grid.columns)
                .is_some_and(|columns| columns != grid.columns)
        {
            self.focus.scroll_to_selection();
        }
        let area = ScrollArea::vertical()
            .id_salt(("game list rows", mode.key()))
            .auto_shrink([false, false]);
        let height = match mode {
            ViewMode::Table => 0.,
            ViewMode::List => 40.,
            ViewMode::Grid => grid::cover_height(self.view.tile),
        };
        let cover_height = media::pixel_height(ui, height);
        let view = self.table_view();
        let row = RowStyle {
            view: &view,
            cards,
            motion: self.motion,
            child: false,
        };
        let mut toggle = None;
        let mut last_visible = None;
        let mut paint = |ui: &mut Ui, id: &GameId, index, tab_stop| {
            let entry = &self.entries[id];
            let game = &entry.game;
            let result = entry.compatibility(&self.database);
            let row = RowStyle {
                child: self.arcade.child(*id),
                ..row
            };
            let response = draw_row(ui, game, row, result, index, tab_stop, |ui| {
                let Some(key) = (cover_height != 0)
                    .then(|| entry.cover(&self.database, cover_height))
                    .flatten()
                else {
                    return media::CoverArt::default();
                };
                media::CoverArt {
                    image: self.pictures.get(ui.ctx(), &key),
                    loading: !self.pictures.unavailable(&key),
                }
            });
            if ui.is_rect_visible(response.rect) {
                last_visible = Some(index);
                self.visible_games.push(*id);
                if self.arcade.disclosure(ui, game, &response) {
                    toggle = Some(*id);
                }
            }
            let removable = self.filter.recently_played && game.details.xband;
            if removable && remove_recent_shortcut(ui, &response) {
                command = Some(GameListCommand::RemoveFromRecents(*id));
            } else if response.double_clicked()
                || (response.clicked() && !response.clicked_by(PointerButton::Primary))
            {
                // A missing file launches too: the host says why it cannot
                // start rather than the click doing nothing.
                command = Some(GameListCommand::Launch(*id));
                self.launching = Some(*id);
            }
            if self.launching == Some(*id) {
                draw_launching(ui, &response, &game.title);
            }
            if game.details.built_in {
                return response;
            }
            design::context_menu(&response, |ui| {
                if removable && remove_recent_button(ui) {
                    command = Some(GameListCommand::RemoveFromRecents(*id));
                    ui.close();
                }
                if !game.details.missing && ui.button(t!("library-find-rom-hacks")).clicked() {
                    command = Some(GameListCommand::FindHacks(*id));
                    ui.close();
                }
                if !game.details.missing && ui.button(t!("shell-menu-apply-patch-file")).clicked() {
                    command = Some(GameListCommand::ApplyPatchFile(*id));
                    ui.close();
                }
                if game.supports_game_gear_link()
                    && ui.button(t!("library-link-game-gears")).clicked()
                {
                    command = Some(GameListCommand::LinkGameGears(*id));
                    ui.close();
                }
                if let Some(target) = sidebar::disc_target_actions(ui, game) {
                    command = Some(GameListCommand::DiscTarget(*id, target));
                }
                if game.supports_companion_disc()
                    && let Some(choice) = disc_actions(ui, Some(game))
                {
                    command = Some(GameListCommand::Disc(*id, choice));
                }
            });
            response
        };
        if let Some(grid) = grid {
            ui.spacing_mut().item_spacing.y = grid::GAP;
            let exit = self.focus.show_grid(ui, area, &self.rows, grid, &mut paint);
            self.exit_grid(ui, sidebar_id, details_id, exit);
        } else {
            let (height, gap) = if mode == ViewMode::Table {
                (ROW_HEIGHT, 0.)
            } else {
                (presentation::LIST_ROW_HEIGHT, space::XS)
            };
            ui.spacing_mut().item_spacing.y = gap;
            self.focus
                .show_rows(ui, area, &self.rows, height, true, paint);
        }
        if let Some(parent) = toggle {
            self.arcade.toggle(parent);
            self.focus.request(parent);
            self.changed = true;
            ui.ctx().request_repaint();
        }
        self.cover_height = cover_height;
        if let Some(last) = last_visible {
            let columns = grid.map_or(1, |layout| layout.columns);
            let start = ((last / columns + 1) * columns).min(self.rows.len());
            self.lookahead = start..(start + 2 * columns).min(self.rows.len());
        }
        command
    }

    /// The Continue playing shelf shows: the Grid, on All Games, with no
    /// search text or filter, and something played (UX-C2).
    fn shows_continue_playing(&self) -> bool {
        self.view.mode == ViewMode::Grid
            && self.filter.system == System::All
            && !self.filter.recently_played
            && self.filter.text.trim().is_empty()
            && !self.filter.facets.active()
            && !self.continue_playing.is_empty()
    }

    /// Draws the Continue playing shelf above the grid. Activating a card
    /// launches its game.
    fn draw_continue_playing(&mut self, ui: &mut Ui) -> Option<GameListCommand> {
        let layout = shelf::layout(ui.available_width(), self.continue_playing.len())?;
        let ctx = ui.ctx().clone();
        let cover_height = media::pixel_height(ui, grid::cover_height(self.view.tile));
        let mut cards = Vec::with_capacity(layout.count);
        for &(id, _) in self.continue_playing.iter().take(layout.count) {
            let Some(entry) = self.entries.get(&id) else {
                continue;
            };
            let save = self.recent_saves.get(&id);
            let thumbnail = save.map(|save| {
                let texture = self.shelf_textures.entry(id).or_insert_with(|| {
                    ctx.load_texture(
                        format!("continue playing {}", id.0),
                        std::sync::Arc::clone(&save.thumbnail),
                        egui::TextureOptions::LINEAR,
                    )
                });
                (texture.id(), texture.size_vec2())
            });
            let cover = if save.is_none() {
                entry
                    .cover(&self.database, cover_height)
                    .and_then(|key| self.pictures.get(&ctx, &key))
            } else {
                None
            };
            self.shelf_shown.push(id);
            cards.push(shelf::Card {
                game: &entry.game,
                thumbnail,
                saved: save.and_then(|save| save.saved.as_deref()),
                cover,
                launching: self.launching == Some(id),
            });
        }
        let activated = shelf::draw(ui, &cards, layout, self.motion);
        ui.add_space(space::LG);
        let id = activated?;
        self.launching = Some(id);
        Some(GameListCommand::Launch(id))
    }

    fn exit_grid(
        &mut self,
        ui: &Ui,
        sidebar_id: egui::Id,
        details_id: egui::Id,
        exit: Option<crate::list_focus::GridExit>,
    ) {
        use crate::list_focus::GridExit;
        match exit {
            Some(GridExit::Left) => {
                self.sidebar.enter(ui, sidebar_id, self.filter.system);
                ui.ctx().request_repaint();
            }
            Some(GridExit::Right) if self.selected_game().is_some() => {
                let narrow = ui.ctx().content_rect().width() < sidebar::NARROW_AT;
                self.details
                    .enter_from_collection(ui, details_id, narrow, &mut self.view);
            }
            _ => {}
        }
    }

    fn zoom_grid(&mut self, ui: &Ui) {
        let over_grid = ui.rect_contains_pointer(ui.available_rect_before_wrap());
        let tile = ui.input_mut(|input| {
            let mut tile = self.view.tile;
            if over_grid {
                let event_time = input.time;
                input.events.retain(|event| {
                    if let egui::Event::MouseWheel {
                        delta,
                        modifiers,
                        unit,
                        ..
                    } = event
                        && modifiers.matches_logically(Modifiers::COMMAND)
                    {
                        if let Some(larger) = self.grid_wheel.step(event_time, *unit, delta.y) {
                            tile = tile.step(larger);
                        }
                        false
                    } else {
                        true
                    }
                });
            }
            if input.consume_key(Modifiers::COMMAND, Key::Plus)
                || input.consume_key(Modifiers::COMMAND, Key::Equals)
            {
                tile = tile.step(true);
            }
            if input.consume_key(Modifiers::COMMAND, Key::Minus) {
                tile = tile.step(false);
            }
            tile
        });
        if tile != self.view.tile {
            self.view.tile = tile;
            self.focus.scroll_to_selection();
            ui.ctx().request_repaint();
        }
    }

    /// The list, its empty view or nothing holds the keyboard focus: typing
    /// would go nowhere else.
    fn list_waits(&self, ui: &Ui) -> bool {
        self.focus.has_focus(ui)
            || ui.memory(|m| {
                m.focused().is_none() || self.empty_widget.is_some_and(|id| m.has_focus(id))
            })
    }

    /// Whether a window that is not modal is shown. It leaves the focus where
    /// it was, so what is typed at it must not reach the library behind.
    /// Popups and modals are in higher layers and are checked on their own.
    fn window_in_front(ui: &Ui) -> bool {
        ui.memory(|m| {
            m.layer_ids().any(|layer| {
                layer.order == egui::Order::Middle
                    && layer != ui.layer_id()
                    && m.areas().is_visible(&layer)
            })
        })
    }

    fn typing(ui: &Ui) -> bool {
        ui.input(|input| {
            input.focused
                && input.events.iter().any(|event| match event {
                    egui::Event::Text(text)
                    | egui::Event::Paste(text)
                    | egui::Event::Ime(
                        egui::ImeEvent::Commit(text) | egui::ImeEvent::Preedit { text, .. },
                    ) => text.chars().any(|c| !c.is_control() && !c.is_whitespace()),
                    _ => false,
                })
        })
    }

    /// The library controls: filter, view, game count and Refresh.
    fn draw_toolbar(
        &mut self,
        ui: &mut Ui,
        filter_id: egui::Id,
        switch: egui::Id,
        type_ahead: bool,
    ) -> Option<GameListCommand> {
        let refresh_id = ui.make_persistent_id("library refresh");
        let facets_id = ui.make_persistent_id("library filters");
        ui.horizontal_wrapped(|ui| {
            design::comfortable(ui);
            let plan = self.toolbar_layout(ui);
            if plan.compact {
                ui.spacing_mut().item_spacing.x = space::SM;
                ui.spacing_mut().button_padding.x = space::MD;
            }
            // A wrapped row aligns to its top: centre the name on the field.
            let label = ui
                .allocate_ui_with_layout(
                    vec2(0., size::CONTROL),
                    Layout::left_to_right(Align::Center),
                    |ui| ui.label(t!("library-filter")),
                )
                .inner;
            // Leave the original events for TextEdit, including IME preedit.
            let started =
                type_ahead && self.list_waits(ui) && !Self::window_in_front(ui) && Self::typing(ui);
            if started {
                ui.memory_mut(|m| m.request_focus(filter_id));
            }
            let show_hint =
                self.filter.text.is_empty() && !ui.memory(|memory| memory.has_focus(filter_id));
            let mut field = TextEdit::singleline(&mut self.filter.text)
                .id(filter_id)
                .desired_width(plan.filter_width);
            // egui picks the hint before it applies this pass's input, so a
            // focused field would show the hint instead of the first typed text.
            if show_hint {
                field = field.hint_text(t!("library-filter-hint"));
            }
            let response = ui.add(field).labelled_by(label.id);
            // Registered only while the list waits (see `draw`): a sidebar
            // or header button with the focus must not hold the device's
            // text input open.
            self.type_ahead = type_ahead.then(|| {
                let mut caret = response.rect;
                caret.set_width(1.);
                crate::bridge::TypeAhead {
                    field: filter_id,
                    caret,
                    started,
                    layer: ui.layer_id(),
                }
            });
            if response.changed() {
                self.changed = true;
                ui.ctx().request_repaint();
            }

            self.sort_trigger = None;
            if self.table_view().mode != ViewMode::Table {
                let (trigger, column) = presentation::sort_menu(ui, self.sort(), plan.compact);
                self.sort_trigger = Some(trigger);
                if let Some(column) = column {
                    self.sort_by(ui, column);
                }
            }
            if self
                .filter
                .facets
                .menu(ui, facets_id, &self.regions, plan.compact)
            {
                self.changed = true;
                ui.ctx().request_repaint();
            }
            self.refresh();
            let count = text::help(self.game_count_label());
            // The count and Refresh keep to the row's right end. A
            // right-to-left layout never wraps, so where they would reach
            // back over the view switch they start the next row instead,
            // and a row too narrow for both lets them wrap like the rest.
            let trailing = trailing_width(ui, &count);
            // A wrapping layout reports the whole row as available; what
            // is left is from the cursor to the right edge.
            let left = |ui: &Ui| ui.max_rect().right() - ui.cursor().min.x;
            let controls = presentation::SWITCH_WIDTH + ui.spacing().item_spacing.x + trailing;
            let spacer = left(ui) - controls - ui.spacing().item_spacing.x;
            if spacer > 0. {
                ui.add_space(spacer);
            }
            let mode = presentation::view_switch(ui, switch, self.view.mode);
            self.set_mode(ui, mode);
            if left(ui) < trailing {
                ui.end_row();
            }
            if left(ui) < trailing {
                ui.label(count);
                return self.draw_refresh(ui, refresh_id);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let refresh = self.draw_refresh(ui, refresh_id);
                ui.label(count);
                refresh
            })
            .inner
        })
        .inner
    }

    fn game_count_label(&self) -> String {
        let shown = self.rows.len();
        let total = self.counts.present[System::All as usize];
        if shown == total || self.asks_for_folder() {
            t!("library-game-count", total = total)
        } else {
            t!("library-game-count-shown", shown = shown, total = total)
        }
    }

    fn max_game_count_label(&self) -> String {
        let total = self.counts.present[System::All as usize];
        t!("library-game-count-shown", shown = total, total = total)
    }

    /// Keep the library controls on one line down to ~1000 pt windows by
    /// shrinking the filter field and tightening secondary spacing when needed,
    /// without hiding any control. Fall back to normal spacing when the row
    /// must wrap anyway.
    ///
    /// Every dynamic control is measured at its worst-case label (full
    /// `"{total} of {total} games"`, the icon-sized Refresh button,
    /// widest sort column, and `"Filters · 99"`) so the plan depends only on
    /// window width and library size and never shifts while typing, sorting,
    /// toggling filters, or scanning.
    fn toolbar_layout(&self, ui: &Ui) -> ToolbarLayout {
        const FULL_FILTER: f32 = 220.;
        const NORMAL_MIN_FILTER: f32 = 120.;
        const COMPACT_MIN_FILTER: f32 = 88.;
        const FILTER_FRAME_PAD: f32 = 8.;
        const SAFETY: f32 = 2.;

        let available = ui.available_width();
        let count = text::help(self.max_game_count_label());
        let filter_label = ui
            .painter()
            .layout_no_wrap(
                t!("library-filter"),
                text::regular(text::BASE),
                Color32::PLACEHOLDER,
            )
            .size()
            .x;
        let show_sort = self.table_view().mode != ViewMode::Table;
        let fixed_width = |compact: bool| {
            let gap = if compact { space::SM } else { space::MD };
            // Inter-item gaps between: Filter | field | [Sort |] Filters |
            // view switch | trailing. The gap inside trailing (between the
            // count and Refresh) is counted in `trailing_width_with`.
            // Recently played lives in the systems sidebar (UX-A5).
            let gaps = if show_sort { 5. } else { 4. } * gap;
            let sort = if show_sort {
                presentation::sort_menu_max_width(ui, compact)
            } else {
                0.
            };
            let filters = filters::Filters::max_menu_width(ui, compact);
            let trailing = trailing_width_with(ui, &count, gap);
            filter_label
                + FILTER_FRAME_PAD
                + sort
                + filters
                + presentation::SWITCH_WIDTH
                + trailing
                + gaps
                + SAFETY
        };

        let normal_other = fixed_width(false);
        if available >= normal_other + FULL_FILTER {
            return ToolbarLayout {
                filter_width: FULL_FILTER,
                compact: false,
            };
        }
        if available >= normal_other + NORMAL_MIN_FILTER {
            return ToolbarLayout {
                filter_width: (available - normal_other).clamp(NORMAL_MIN_FILTER, FULL_FILTER),
                compact: false,
            };
        }
        let compact_other = fixed_width(true);
        if available >= compact_other + COMPACT_MIN_FILTER {
            return ToolbarLayout {
                filter_width: (available - compact_other).clamp(COMPACT_MIN_FILTER, FULL_FILTER),
                compact: true,
            };
        }
        ToolbarLayout {
            filter_width: FULL_FILTER,
            compact: false,
        }
    }

    /// Rescan the library folders. The menu bar's View → Refresh library and
    /// the shell's F5 / Cmd+R shortcuts send the same command.
    fn draw_refresh(&self, ui: &mut Ui, id: egui::Id) -> Option<GameListCommand> {
        // The trailing controls may wrap differently in Table and List.
        ui.scope_builder(egui::UiBuilder::new().scope_id(id), |ui| {
            self.refresh_button(ui)
        })
        .inner
    }

    /// A compact icon button: its name is spoken and shown as its tooltip,
    /// so the count and the controls keep to one line (UX-A5).
    fn refresh_button(&self, ui: &mut Ui) -> Option<GameListCommand> {
        let scanning = self.status.scanning;
        let reason = if scanning {
            Some(t!("library-refresh-scanning"))
        } else if self.status.folders == 0 {
            Some(t!("library-refresh-no-folders"))
        } else {
            None
        };
        let response = ui.add_enabled(
            reason.is_none(),
            Button::new(()).min_size(vec2(size::CONTROL, size::CONTROL)),
        );
        let enabled = ui.is_enabled() && reason.is_none();
        let name = t!("library-refresh-library");
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name.as_str()));
        if let Some(reason) = &reason {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(reason.as_str());
            });
        }
        paint_refresh_icon(
            ui.painter(),
            response.rect.center(),
            if enabled { DARK.text } else { DARK.muted },
        );
        design::focus_ring(ui, &response);
        let response = match reason {
            Some(reason) => response.on_disabled_hover_text(reason),
            None => response.on_hover_text(name),
        };
        response.clicked().then_some(GameListCommand::Refresh)
    }

    fn draw_empty(&self, ui: &mut Ui) -> Option<GameListCommand> {
        let (message, hint) = if !self.filter.text.trim().is_empty() {
            (
                t!("library-empty-search", query = self.filter.text.trim()),
                if self.filter.recently_played {
                    t!("library-empty-search-recent-help")
                } else {
                    t!("library-empty-search-help")
                },
            )
        } else if self.filter.system != System::All || self.filter.facets.active() {
            (
                t!("library-empty-filters"),
                t!("library-empty-filters-help"),
            )
        } else if self.filter.recently_played {
            (t!("library-empty-recent"), t!("library-empty-recent-help"))
        } else if self.status.scanning {
            (
                t!("library-empty-scanning"),
                t!("library-empty-scanning-help"),
            )
        } else {
            (t!("library-empty"), t!("library-empty-help"))
        };
        ui.add_space(space::LG);
        ui.horizontal(|ui| {
            ui.add_space(space::SM);
            ui.vertical(|ui| {
                ui.label(text::label(message));
                ui.label(text::help(hint));
            });
        });
        None
    }

    /// Rebuild the visible rows after the catalog, the filter, the view or the sort changed.
    #[allow(clippy::too_many_lines)] // Keep row filtering, sorting and selection in one rebuild.
    fn refresh(&mut self) {
        let filters_changed = std::mem::take(&mut self.changed);
        if filters_changed {
            for entry in self.entries.values_mut() {
                entry.update_title(&self.database, !self.own_titles);
            }
        }
        let recently_played = self.filter.recently_played;
        let in_view = |entry: &Entry| {
            if recently_played {
                entry.last_played().is_some()
            } else {
                !entry.game.details.recent_only
            }
        };
        let matches_filters = |entry: &Entry, query: &str| {
            in_view(entry)
                && entry.matches(query)
                && self.filter.facets.admits(
                    entry.game.region.as_deref(),
                    entry.compatibility(&self.database),
                    entry.database(&self.database),
                    entry.has_saves,
                )
        };
        if filters_changed {
            self.tv_revision = self.tv_revision.wrapping_add(1);
            self.continue_playing =
                shelf::candidates(self.entries.values().map(|entry| &entry.game));
            let query = self.filter.text.to_lowercase();
            self.counts = systems::Counts::default();
            self.counts.recent = self
                .entries
                .values()
                .filter(|entry| entry.last_played().is_some())
                .count();
            self.regions.clear();
            for entry in self
                .entries
                .values()
                .filter(|entry| recently_played || !entry.game.details.recent_only)
            {
                self.counts.present[System::All as usize] += 1;
                let system = entry.game.catalogue_system as usize;
                self.counts.present[system] += 1;
                if let Some(regions) = &entry.game.region {
                    self.regions.extend(regions.split(", ").map(str::to_owned));
                }
                if let Some(record) = entry
                    .database(&self.database)
                    .and_then(|game| game.compatibility.as_ref())
                {
                    self.regions.extend(
                        record
                            .regions
                            .iter()
                            .map(|region| filters::region_name(region).to_owned()),
                    );
                }
                let matches = matches_filters(entry, &query);
                if let Some(board) = arcade::board(&entry.game) {
                    *self.counts.boards.entry(board).or_default() += usize::from(matches);
                }
                if matches {
                    self.counts.matching[System::All as usize] += 1;
                    self.counts.matching[system] += 1;
                }
            }
        }
        let selected = if self.counts.rows().any(|system| system == self.view.system) {
            self.view.system
        } else {
            System::All
        };
        let system_changed = selected != self.filter.system;
        if !filters_changed && !system_changed && self.arcade.active == self.arcade_table() {
            return;
        }
        self.filter.system = selected;
        if selected != System::Arcade
            || self
                .sidebar
                .board
                .is_some_and(|b| !self.counts.boards.contains_key(b))
        {
            self.sidebar.board = None;
        }
        let cascade = self.arcade_table();
        let query = self.filter.text.to_lowercase();
        self.rows.clear();
        let asks_for_folder = self.asks_for_folder();
        let mut grouped: BTreeMap<(System, String), Vec<GameId>> = BTreeMap::new();
        let mut ungrouped = Vec::new();
        for (&id, entry) in &self.entries {
            if asks_for_folder
                || !((selected == System::All || selected == entry.game.catalogue_system)
                    && matches_filters(entry, &query))
            {
                continue;
            }
            if self
                .sidebar
                .board
                .is_some_and(|board| arcade::board(&entry.game) != Some(board))
            {
                continue;
            }
            if !cascade && let Some((system, group)) = entry.version_group() {
                grouped
                    .entry((system, group.to_owned()))
                    .or_default()
                    .push(id);
            } else {
                ungrouped.push(id);
            }
        }
        self.rows.extend(ungrouped);
        for (group, mut ids) in grouped {
            ids.sort_by_key(|id| {
                let entry = &self.entries[id];
                let is_clone = entry
                    .game
                    .details
                    .neogeo
                    .as_ref()
                    .is_some_and(|meta| meta.parent.is_some());
                let set = entry
                    .game
                    .details
                    .neogeo
                    .as_ref()
                    .map_or("", |meta| meta.set.as_str());
                (is_clone, set, *id)
            });
            let chosen = self
                .version_selection
                .get(&group)
                .copied()
                .filter(|id| ids.contains(id))
                .unwrap_or(ids[0]);
            self.rows.push(chosen);
        }
        let sort = self.sort();
        self.rows.sort_unstable_by(|a, b| {
            let first = &self.entries[a];
            let second = &self.entries[b];
            if cascade && sort.column == Column::HeaderName {
                sort.values(
                    first.game.details.code.as_ref(),
                    second.game.details.code.as_ref(),
                )
                .then_with(|| a.cmp(b))
            } else {
                sort.compare(first, second, &self.database)
            }
        });
        self.arcade.rebuild(
            &self.entries,
            &mut self.rows,
            cascade,
            !query.trim().is_empty(),
        );
        self.rows_tall = self.rows.iter().any(|id| {
            cover::BoxAspect::of(self.entries[id].game.catalogue_system) == cover::BoxAspect::Tall
        });
        if system_changed {
            self.focus.keep_or_first(&self.rows);
        }
    }

    fn draw_headers(&mut self, ui: &mut Ui) {
        self.table_headers.fill(None);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            // The same inset as the cells, so a header lines up with its column.
            ui.spacing_mut().button_padding.x = CELL_INSET;
            let view = self.table_view();
            let mut grips = Vec::with_capacity(Column::ALL.len());
            for (column, cell) in view.visible() {
                let sort = self.sort();
                let active = sort.column == column;
                let label = arcade::label(&view, column);
                let text = if active {
                    let marker = if sort.descending { "↓" } else { "↑" };
                    format!("{label} {marker}")
                } else {
                    label.clone()
                };
                // A header is quieter than the rows; the sorted one is not.
                let text = RichText::new(text)
                    .font(text::semibold(text::SM))
                    .color(if active { DARK.text } else { DARK.muted });
                // Framed only when hovered or focused: the frame is the focus ring.
                let mut button = Button::new(())
                    .frame(true)
                    .frame_when_inactive(false)
                    .truncate()
                    .min_size(vec2(cell, size::ROW));
                button = if column == Column::Size {
                    button.right_text(text)
                } else {
                    button.left_text(text)
                };
                let response = ui.add_sized([cell, size::ROW], button);
                if response.gained_focus() {
                    response.scroll_to_me(None);
                }
                self.table_headers[column as usize] = Some(response.id);
                let (toggled, by_key) = if self.arcade_table() {
                    (None, false)
                } else {
                    presentation::columns_menu(ui, &response, column, &self.view)
                };
                if let Some(toggled) = toggled {
                    self.view.toggle(toggled);
                    if by_key && toggled == column {
                        // The header leaves with its column.
                        self.focus.enter();
                    }
                    ui.ctx().request_repaint();
                }
                let edge = response.rect.right_center();
                let grip = egui::Rect::from_center_size(edge, vec2(6., response.rect.height()));
                ui.painter()
                    .vline(edge.x, grip.y_range().shrink(space::SM), design::hairline());
                grips.push((column, response.id, response.rect.left(), grip));
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(label);
                    if view.system != System::Arcade {
                        node.set_description(t!(
                            "library-columns-shortcut",
                            key = presentation::COLUMNS_KEY
                        ));
                    }
                    if active {
                        node.set_sort_direction(if sort.descending {
                            accesskit::SortDirection::Descending
                        } else {
                            accesskit::SortDirection::Ascending
                        });
                    }
                });
                if response.clicked() {
                    self.sort_by(ui, column);
                }
            }
            // After every header, so a grip lies over both headers it
            // touches. It takes clicks as well as drags: a click on the edge
            // must not sort. It is not a stop for the Tab key.
            for (column, header, left, grip) in grips {
                let drag = ui
                    .interact(grip, header.with("resize"), Sense::CLICK | Sense::DRAG)
                    .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                if drag.dragged()
                    && let Some(pos) = drag.interact_pointer_pos()
                {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let width = (pos.x - left).round() as u16;
                    self.view.columns[column as usize].width = width.clamp(
                        *LibraryView::WIDTH_RANGE.start(),
                        *LibraryView::WIDTH_RANGE.end(),
                    );
                }
            }
        });
    }
}

struct ToolbarLayout {
    filter_width: f32,
    compact: bool,
}

/// The width the game count and the Refresh icon button need side by side.
fn trailing_width(ui: &Ui, count: &RichText) -> f32 {
    trailing_width_with(ui, count, ui.spacing().item_spacing.x)
}

fn trailing_width_with(ui: &Ui, count: &RichText, gap: f32) -> f32 {
    let label = WidgetText::from(count.clone())
        .into_galley(
            ui,
            Some(TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
        .size()
        .x;
    label + gap + size::CONTROL
}

/// A circular arrow: the Refresh button's icon, drawn at `center`.
fn paint_refresh_icon(painter: &egui::Painter, center: egui::Pos2, color: Color32) {
    use std::f32::consts::TAU;
    const STEPS: u8 = 16;
    let ring = 6.;
    let start = 0.15 * TAU;
    let sweep = 0.75 * TAU;
    let at = |angle: f32| center + ring * vec2(angle.cos(), angle.sin());
    let arc: Vec<_> = (0..=STEPS)
        .map(|step| at(start + sweep * f32::from(step) / f32::from(STEPS)))
        .collect();
    let stroke = egui::Stroke::new(1.5, color);
    painter.add(egui::Shape::line(arc, stroke));
    let end = start + sweep;
    let tip = at(end);
    let along = vec2(-end.sin(), end.cos());
    let out = vec2(end.cos(), end.sin());
    painter.line_segment([tip, tip - 3.5 * along + 3. * out], stroke);
    painter.line_segment([tip, tip - 3.5 * along - 3. * out], stroke);
}

/// The library before any folder: one sentence and its button, at the
/// place the list will be.
fn draw_first_run(
    ui: &mut Ui,
    focus: &mut ListFocus<GameId>,
    widget: &mut Option<egui::Id>,
    audience: crate::shell::Audience,
) -> Option<GameListCommand> {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::List);
        n.set_label(t!("library-collection"));
        n.set_size_of_set(0);
    });
    ui.add_space(space::XL);
    let mut command = None;
    ui.horizontal(|ui| {
        ui.add_space(space::SM);
        // Inside `ViewMode::Table`'s horizontal scroll area, `available_width()`
        // can exceed the visible viewport. Bound the first-run block to the
        // clip rect so help text wraps and the preference groups stay visible.
        let viewport = (ui.clip_rect().right() - ui.cursor().left() - space::SM * 2.)
            .min(ui.available_width())
            .max(0.);
        ui.allocate_ui_with_layout(vec2(viewport, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_max_width(viewport);
            ui.label(text::heading(t!("library-first-run-heading")));
            ui.add(egui::Label::new(text::help(t!("library-first-run-help"))).wrap());
            ui.add_space(space::MD);
            let label = t!("library-first-run-add-folder");
            let button = ui.add(design::Button::primary(&label));
            *widget = Some(button.id);
            if focus.take_focus_request() {
                button.request_focus();
            }
            if button.clicked() {
                command = Some(GameListCommand::AddFolder);
            }
            // Interface preferences follow the folder, one group each: the
            // view (UX-A1) and the language (UX-B0). The player may not read
            // English, so the Language picker is there before any folder.
            ui.add_space(space::LG);
            let audience_width = (viewport - 200.).clamp(240., 400.).min(viewport);
            ui.with_layout(
                Layout::left_to_right(Align::TOP).with_main_wrap(true),
                |ui| {
                    ui.allocate_ui_with_layout(
                        vec2(audience_width, 0.),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(audience_width);
                            if let Some(choice) = first_run_audience(ui, audience) {
                                command = Some(GameListCommand::SetAudience(choice));
                            }
                        },
                    );
                    ui.add_space(space::XL);
                    ui.vertical(|ui| {
                        if let Some(language) = crate::i18n::language_picker(ui, "first run") {
                            command = Some(GameListCommand::Language(language));
                        }
                    });
                },
            );
        });
    });
    command
}

/// "How will you use `TopEmu`?": Play games (the Player view, preselected)
/// or Make or debug games (the Developer view). Settings and Help change
/// it later.
fn first_run_audience(
    ui: &mut Ui,
    audience: crate::shell::Audience,
) -> Option<crate::shell::Audience> {
    ui.label(text::label(t!("library-first-run-audience")));
    let mut chosen = None;
    for choice in crate::shell::Audience::ALL {
        let label = match choice {
            crate::shell::Audience::Player => t!("library-first-run-audience-player"),
            crate::shell::Audience::Developer => t!("library-first-run-audience-developer"),
        };
        let radio = ui.radio(audience == choice, label);
        design::focus_ring(ui, &radio);
        if radio.clicked() && audience != choice {
            chosen = Some(choice);
        }
    }
    ui.add(egui::Label::new(text::help(t!("library-first-run-audience-help"))).wrap());
    chosen
}

pub(crate) fn format_size(bytes: u64) -> String {
    // Round using integers so even the largest file length is representable.
    let hundredths = (u128::from(bytes) * 100 + (1 << 19)) >> 20;
    format!("{}.{:02} MiB", hundredths / 100, hundredths % 100)
}

const ROW_HEIGHT: f32 = size::ROW;
/// How far a cell's content sits inside its column, on either side.
const CELL_INSET: f32 = space::SM;

fn remove_recent_shortcut_label(ui: &Ui) -> &'static str {
    if ui.ctx().os() == egui::os::OperatingSystem::Mac {
        "⌘⌫"
    } else {
        "Delete"
    }
}

fn remove_recent_shortcut(ui: &Ui, response: &Response) -> bool {
    let label = remove_recent_shortcut_label(ui);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description(format!(
            "{} {}",
            node.description().unwrap_or_default(),
            t!("library-remove-recent-shortcut", key = label)
        ));
    });
    let mac = ui.ctx().os() == egui::os::OperatingSystem::Mac;
    response.has_focus()
        && ui.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Delete)
                || (mac && input.consume_key(Modifiers::COMMAND, Key::Backspace))
        })
}

fn remove_recent_button(ui: &mut Ui) -> bool {
    ui.add(
        egui::Button::new(t!("library-remove-recent"))
            .shortcut_text(remove_recent_shortcut_label(ui)),
    )
    .clicked()
}

/// The pixel height the sidebar requests a picture at: the hero's cover
/// and the filmstrip share the front cover's request (UX-C3).
fn sidebar_height(ui: &Ui) -> u16 {
    media::pixel_height(ui, sidebar::THUMB_HEIGHT)
}

/// A spinner and "Loading…" over the entry being loaded, and the same
/// words in its accessible description.
fn draw_launching(ui: &Ui, response: &Response, title: &str) {
    let rect = response.rect;
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(design::radius::MD),
        design::DARK.surface.gamma_multiply(0.88),
    );
    let font = egui::TextStyle::Body.resolve(ui.style());
    let loading = t!("library-loading");
    let label = painter.layout_no_wrap(loading.clone(), font.clone(), design::DARK.strong);
    let size = (rect.height() - 2. * design::space::XS).clamp(8., 20.);
    let width = size + design::space::SM + label.size().x;
    let left = (rect.center().x - width / 2.).max(rect.left() + design::space::SM);
    let spinner = egui::Rect::from_min_size(
        egui::pos2(left, rect.center().y - size / 2.),
        egui::vec2(size, size),
    );
    design::Spinner::new(size).paint_at(ui, spinner);
    crate::i18n::paint_text(
        &painter,
        egui::pos2(spinner.right() + design::space::SM, rect.center().y),
        Align2::LEFT_CENTER,
        loading,
        font,
        design::DARK.strong,
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        let loading = t!("library-loading-title", title = title);
        let said = node
            .description()
            .map_or_else(|| loading.clone(), |row| format!("{loading} {row}"));
        node.set_description(said);
    });
}

/// How every row of one pass is drawn: the columns, and the grid's cards.
#[derive(Clone, Copy)]
struct RowStyle<'a> {
    view: &'a LibraryView,
    cards: grid::Cards,
    motion: Motion,
    child: bool,
}

#[allow(clippy::too_many_lines)] // Keep the cells of one row in column order.
fn draw_row(
    ui: &mut Ui,
    game: &Game,
    style: RowStyle<'_>,
    compatibility: Option<Compat>,
    index: usize,
    tab_stop: bool,
    cover: impl FnOnce(&Ui) -> media::CoverArt,
) -> Response {
    let view = style.view;
    let height = match view.mode {
        ViewMode::Table => ROW_HEIGHT,
        ViewMode::List => presentation::LIST_ROW_HEIGHT,
        ViewMode::Grid => ui.max_rect().height(),
    };
    let width = if view.mode == ViewMode::Table {
        view.visible()
            .map(|(_, width)| width)
            .sum::<f32>()
            .max(ui.available_width())
    } else {
        ui.available_width()
    };
    let (id, rect) = ui.allocate_space(vec2(width, height));
    let sense = if tab_stop {
        Sense::click()
    } else {
        Sense::CLICK
    };
    let response = ui.interact(rect, id, sense);
    if response.clicked()
        || ui.input(|input| input.has_accesskit_action_request(id, accesskit::Action::Focus))
    {
        response.request_focus();
    }

    let size = game.size_bytes.map(format_size);
    let selected = response.has_focus() || tab_stop;
    let compatibility_name = compatibility.map(Compat::name);
    describe_row(
        ui,
        &response,
        game,
        size.as_deref(),
        compatibility_name.as_deref(),
        selected,
    );

    if !ui.is_rect_visible(rect) {
        return response;
    }

    let art = cover(ui);
    match view.mode {
        ViewMode::List => {
            let truncated = presentation::paint_list_row(
                ui,
                &response,
                game,
                compatibility,
                selected,
                art.image,
            );
            return if truncated {
                response.on_hover_text(&game.title)
            } else {
                response
            };
        }
        ViewMode::Grid => {
            let state = compatibility.filter(|&state| state != Compat::Untested);
            let tile = grid::TileState {
                compatibility: state,
                selected,
                cards: style.cards,
                motion: style.motion,
            };
            grid::paint_tile(ui, &response, game, tile, art);
            return response.on_hover_ui(|ui| {
                ui.label(&game.title);
                if let Some(state) = state {
                    ui.label(state.name());
                }
            });
        }
        ViewMode::Table => {}
    }

    let fill = if selected {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else if index.is_multiple_of(2) {
        DARK.stripe
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, radius::MD, fill);
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }

    paint_cells(
        ui,
        &response,
        game,
        style,
        size.as_deref(),
        compatibility,
        selected,
    );
    table_title_tooltip(response, game, view)
}

fn table_title_tooltip(response: Response, game: &Game, view: &LibraryView) -> Response {
    let name = distinct_header_name(game);
    let archive = game.details.archive.as_deref();
    if (name.is_some() || archive.is_some() || game.details.disc.is_some())
        && let Some(pointer) = response.hover_pos()
    {
        let mut left = response.rect.left();
        for (column, width) in view.visible() {
            if column == Column::Title && (left..left + width).contains(&pointer.x) {
                let mut lines = Vec::new();
                if let Some(disc) = &game.details.disc {
                    lines.push(disc.detail.clone());
                }
                if let Some(name) = name {
                    lines.push(t!("library-tooltip-header-name", name = name));
                }
                if let Some(archive) = archive {
                    lines.push(t!("library-tooltip-archive", archive = archive));
                }
                return response.on_hover_text(lines.join("\n"));
            }
            left += width;
        }
    }
    response
}

pub(crate) fn disc_actions(ui: &mut Ui, game: Option<&Game>) -> Option<DiscChoice> {
    if let Some(game) = game {
        // Text in a menu sits at the inset of the items' own.
        design::menu_indent(ui, |ui| ui.label(text::label(&game.title)));
        if let Some(badge) = &game.details.disc {
            design::menu_indent(ui, |ui| ui.label(&badge.detail));
        }
        ui.separator();
    }
    let s32x = game.is_some_and(|game| game.catalogue_system == System::S32x);
    let paired = game.is_some_and(Game::has_mega_cd_pairing);
    let companion = !s32x && !paired;
    for (visible, label, choice) in [
        (s32x, "library-disc-pair-mega-cd", DiscChoice::Pair32x),
        (paired, "library-disc-unpair-mega-cd", DiscChoice::Unpair32x),
        (companion, "library-disc-auto", DiscChoice::Auto),
        (companion, "library-disc-cue", DiscChoice::File),
        (companion, "library-disc-off", DiscChoice::Off),
    ] {
        let label = t!(label);
        if visible && ui.button(label).clicked() {
            ui.close();
            return Some(choice);
        }
    }
    None
}

fn distinct_header_name(game: &Game) -> Option<&str> {
    game.details
        .header_name
        .as_deref()
        .filter(|name| *name != game.title)
}

fn describe_row(
    ui: &Ui,
    response: &Response,
    game: &Game,
    size: Option<&str>,
    compatibility: Option<&str>,
    selected: bool,
) {
    let last_played = game.last_played.as_ref().map(|date| date.label.as_str());
    let unknown = t!("library-value-unknown");
    let system = game.system.as_deref().unwrap_or(&unknown);
    let region = game.region.as_deref().unwrap_or(&unknown);
    let never = t!("library-value-never");
    let played = last_played.unwrap_or(&never);
    let bytes = size.unwrap_or(&unknown);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &game.title));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_selected(selected);
        node.add_action(accesskit::Action::Focus);
        let mut description = t!(
            "library-row-description",
            system = system,
            region = region,
            size = bytes,
            played = played
        );
        if game.details.xband {
            description.push(' ');
            description.push_str(&t!("library-row-xband"));
        }
        if game.details.sgb_enhanced {
            description.push(' ');
            description.push_str(&t!("library-row-sgb-enhanced"));
        }
        if game.details.no_boot_header {
            description.push(' ');
            description.push_str(&t!("library-row-no-boot-header"));
        }
        for (label, value) in [
            ("library-field-header-name", distinct_header_name(game)),
            ("library-field-archive", game.details.archive.as_deref()),
            (
                "library-field-companion-disc",
                game.details.disc.as_ref().map(|d| d.detail.as_str()),
            ),
            ("library-field-code", game.details.code.as_deref()),
            ("library-field-publisher", game.details.publisher.as_deref()),
            (
                "library-field-year",
                game.details.year.map(|year| year.to_string()).as_deref(),
            ),
            ("library-field-compatibility", compatibility),
        ] {
            if let Some(value) = value {
                use std::fmt::Write as _;
                let field = t!("library-row-field", label = t!(label), value = value);
                let _ = write!(description, " {field}");
            }
        }

        node.set_description(description);
    });
}

fn paint_cells(
    ui: &Ui,
    response: &Response,
    game: &Game,
    style: RowStyle<'_>,
    size: Option<&str>,
    compatibility: Option<Compat>,
    selected: bool,
) {
    let view = style.view;
    let painter = ui.painter();
    let rect = response.rect;
    // The title leads; metadata is quieter, and an absent value is a dash
    // in the same quiet colour. On the selected and the hovered row both
    // step up, and stay 4.5:1 on those fills (Q87).
    let (title, meta) = if selected || response.hovered() {
        (DARK.strong, DARK.text)
    } else {
        (DARK.text, DARK.muted)
    };
    let mut x = rect.left();
    for (column, cell) in view.visible() {
        let left = x;
        x += cell;
        let tags = |x: f32, width: f32| {
            let clip =
                egui::Rect::from_min_max(pos2(x, rect.top()), pos2(x + width, rect.bottom()));
            painter.with_clip_rect(clip.intersect(ui.clip_rect()))
        };
        match (column, &game.region, &game.system) {
            (Column::Compatibility, _, _) => {
                if let Some(state) = compatibility {
                    state.paint(
                        &tags(left, cell),
                        pos2(left + CELL_INSET, rect.center().y),
                        cell >= 88.,
                    );
                }
                continue;
            }
            (Column::Region, Some(regions), _) => {
                draw_regions(
                    &tags(left, cell),
                    pos2(left + CELL_INSET, rect.center().y),
                    regions,
                );
                continue;
            }
            (Column::System, _, Some(system)) => {
                Chip::new(system, Tone::Neutral)
                    .small()
                    .paint(&tags(left, cell), pos2(left + CELL_INSET, rect.center().y));
                continue;
            }
            _ => {}
        }
        let indent = arcade::indent(view, column, style.child);
        let left = left + indent;
        let mut cell = cell - indent;
        let flag = game.details.flag_badge();
        let badge = if game.details.xband {
            Some(("XBAND", Tone::Neutral))
        } else if let Some(disc) = &game.details.disc {
            Some((disc.label, Tone::Accent))
        } else {
            flag.as_deref().map(|label| (label, Tone::Accent))
        };
        if column == Column::Title
            && let Some((label, tone)) = badge
        {
            let badge = Chip::new(label, tone).small().layout(painter);
            let width = badge.size().x + CELL_INSET;
            if x - width >= left {
                badge.paint(painter, pos2(x - width, rect.center().y));
                cell -= width + CELL_INSET;
            }
        }
        let (value, color, font) = match column {
            Column::Title => (
                Some(game.title.as_str()),
                if style.child { meta } else { title },
                text::MD,
            ),
            Column::Size => (size, meta, text::BASE),
            Column::LastPlayed => (
                game.last_played.as_ref().map(|d| d.label.as_str()),
                meta,
                text::BASE,
            ),
            Column::HeaderName if view.system == System::Arcade => {
                (game.details.code.as_deref(), meta, text::BASE)
            }
            Column::HeaderName => (game.details.header_name.as_deref(), meta, text::BASE),
            Column::System | Column::Region | Column::Compatibility => (None, meta, text::BASE),
        };
        let galley = WidgetText::from(RichText::new(value.unwrap_or("\u{2014}"))).into_galley(
            ui,
            Some(TextWrapMode::Truncate),
            (cell - 2. * CELL_INSET).max(0.),
            text::regular(font),
        );
        let (anchor, edge) = if column == Column::Size {
            (Align2::RIGHT_CENTER, x - CELL_INSET)
        } else {
            (Align2::LEFT_CENTER, left + CELL_INSET)
        };
        let point = anchor
            .anchor_size(pos2(edge, rect.center().y), galley.size())
            .min;
        painter.galley(point, galley, if value.is_some() { color } else { meta });
    }
}

/// One small tag per region, by its two-letter code where it has one.
fn draw_regions(painter: &egui::Painter, mut at: egui::Pos2, regions: &str) {
    for region in regions.split(", ") {
        let code = match region {
            "Japan" => "JP",
            "USA" => "US",
            "Europe" => "EU",
            "Asia" => "AS",
            "Brazil" => "BR",
            other => other,
        };
        let tag = Chip::new(code, Tone::Neutral).small().layout(painter);
        at.x = tag.paint(painter, at).right() + space::XS;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_recent_is_unavailable_before_the_next_layout() {
        let id = GameId(1);
        let mut list = GameList {
            rows: vec![id],
            ..GameList::default()
        };
        list.focus.request(id);
        list.set_games([]);
        assert_eq!(list.selected_game(), None);
    }

    fn played(id: u64, system: System, seconds: Option<i64>) -> Game {
        Game {
            id: GameId(id),
            title: format!("Game {id}"),
            details: CartridgeDetails::default(),
            sha1: None,
            system: Some(system.info().short.into()),
            catalogue_system: system,
            region: None,
            size_bytes: None,
            date_added: None,
            favourite: false,
            last_played: seconds.map(|unix_seconds| LastPlayed {
                unix_seconds,
                label: String::new(),
            }),
        }
    }

    fn cabinet(id: u64, code: &str, parent: Option<&str>, board: &str) -> Game {
        let mut game = played(id, System::Arcade, None);
        game.details.code = Some(code.into());
        game.details.parent_set = parent.map(str::to_owned);
        game.details.arcade_board = Some(board.into());
        game
    }

    #[test]
    fn arcade_list_columns_clone_disclosure_orphans_and_search() {
        let parent = cabinet(1, "sf2ce", None, "cps1");
        let mut clone = cabinet(2, "SF2M7", Some("sf2ce"), "cps1");
        clone.title = "Champion Edition (M7)".into();
        for mode in [ViewMode::Table, ViewMode::List] {
            let mut list = GameList::default();
            list.view.mode = mode;
            let stored = list.view.columns;
            list.set_games([parent.clone(), clone.clone()]);
            list.choose_system(System::Arcade);
            let view = list.table_view();
            assert_eq!(view.mode, ViewMode::Table);
            assert_eq!(
                view.visible().map(|(column, _)| column).collect::<Vec<_>>(),
                [Column::Title, Column::HeaderName, Column::Compatibility]
            );
            assert_eq!(arcade::label(&view, Column::Title), "Name");
            assert_eq!(arcade::label(&view, Column::HeaderName), "Set");
            assert_eq!(list.rows, [parent.id]);
            for expanded in [true, false] {
                list.arcade.toggle(parent.id);
                list.changed = true;
                list.refresh();
                assert_eq!(list.rows.contains(&clone.id), expanded);
                if expanded {
                    assert_eq!(list.rows, [parent.id, clone.id]);
                    assert!(list.arcade.child(clone.id));
                }
            }
            for query in ["SF2M7", "champion edition"] {
                list.filter.text = query.into();
                list.changed = true;
                list.refresh();
                assert_eq!(list.rows, [clone.id]);
                assert!(!list.arcade.child(clone.id));
            }
            list.clear_filters();
            list.set_games([clone.clone()]);
            list.refresh();
            assert_eq!(list.rows, [clone.id]);
            list.choose_system(System::All);
            assert_eq!(list.table_view().columns, stored);
            assert_eq!(list.table_view().mode, mode);
        }
    }

    #[test]
    fn arcade_sidebar_counts_and_filters_boards_without_losing_clones() {
        let mut list = GameList::default();
        list.view.mode = ViewMode::Table;
        list.set_games([
            cabinet(1, "sf2ce", None, "cps1"),
            cabinet(2, "sf2hf", Some("sf2ce"), "cps1"),
            cabinet(3, "radm", None, "system32"),
            played(4, System::MegaDrive, None),
            cabinet(5, "dolphin", None, "atomiswave"),
            cabinet(6, "virnba", None, "naomi"),
            cabinet(7, "s1945ii", None, "psikyo_sh2"),
            cabinet(8, "ts2", None, "zn1_capcom"),
        ]);
        list.choose_system(System::Arcade);
        assert!(list.sidebar.boards_open);
        assert_eq!(list.counts.boards.len(), 6);
        assert_eq!(list.counts.boards["arcade-board-atomiswave"], 1);
        assert_eq!(list.counts.boards["arcade-board-naomi"], 1);
        assert_eq!(list.counts.boards["arcade-board-psikyo-sh2"], 1);
        assert_eq!(list.counts.boards["arcade-board-zn1-capcom"], 1);
        assert_eq!(list.counts.boards["arcade-board-cps1"], 2);
        assert_eq!(list.counts.boards["arcade-board-system32"], 1);
        list.select_board("arcade-board-system32");
        assert_eq!(list.rows, [GameId(3)]);
        list.select_board("arcade-board-cps1");
        assert_eq!(list.rows, [GameId(1)]);
        list.arcade.toggle(GameId(1));
        list.changed = true;
        list.refresh();
        assert_eq!(list.rows, [GameId(1), GameId(2)]);
        assert_eq!(list.table_view().visible().count(), 3);
        list.select_board("arcade-board-atomiswave");
        assert_eq!(list.rows, [GameId(5)]);
        list.select_board("arcade-board-naomi");
        assert_eq!(list.rows, [GameId(6)]);
        list.select_board("arcade-board-psikyo-sh2");
        assert_eq!(list.rows, [GameId(7)]);
        list.select_board("arcade-board-zn1-capcom");
        assert_eq!(list.rows, [GameId(8)]);
        list.choose_system(System::Arcade);
        assert_eq!(list.sidebar.board, None);
        assert_eq!(list.rows.len(), 7);
    }

    #[test]
    fn jaguar_titles_and_covers_require_the_matching_system_and_hash() {
        let mut game = played(1, System::JaguarCd, None);
        game.sha1 = Some([7; 20]);
        let id = game.id;
        let mut list = GameList::default();
        list.set_games([game]);
        let record = DatabaseGame {
            title: Some("Catalogued title".into()),
            media: vec![GameMedia {
                front: Some(MediaFile {
                    url: "https://example.invalid/cover.png".into(),
                    sha256: None,
                }),
                ..GameMedia::default()
            }],
            ..DatabaseGame::default()
        };
        list.set_database_system("jag", [([7; 20], record.clone())].into());
        list.refresh();
        assert_eq!(list.entries[&id].game.title, "Game 1");
        assert!(list.entries[&id].cover(&list.database, 100).is_none());
        list.set_database_system("jagcd", [([7; 20], record)].into());
        list.refresh();
        let entry = &list.entries[&id];
        assert_eq!(entry.game.title, "Catalogued title");
        assert_eq!(
            entry.cover(&list.database, 100).unwrap().game.system,
            "jagcd"
        );
        list.set_database_system("jagcd", HashMap::new());
        list.refresh();
        assert_eq!(list.entries[&id].game.title, "Game 1");
    }

    #[test]
    fn tdo_database_title_preserves_the_volume_label() {
        let mut game = played(1, System::Tdo, None);
        game.details.header_name = Some("CD-ROM".into());
        game.sha1 = Some([7; 20]);
        let id = game.id;
        let mut list = GameList::default();
        list.set_games([game]);
        list.set_database_system(
            "tdo",
            [(
                [7; 20],
                DatabaseGame {
                    title: Some("Catalogued title".into()),
                    ..DatabaseGame::default()
                },
            )]
            .into(),
        );
        list.refresh();
        let entry = &list.entries[&id];
        assert_eq!(entry.game.title, "Catalogued title");
        assert_eq!(entry.game.details.header_name.as_deref(), Some("CD-ROM"));
        list.set_database_system("tdo", HashMap::new());
        list.refresh();
        assert_eq!(list.entries[&id].game.title, "Game 1");
    }

    /// ADR-0066 step 11: one digest with three names.
    #[test]
    fn the_name_shown_follows_the_regions_of_the_game() {
        use NameRegion::{Brazil, Europe, France, Usa};
        const FRANCE: &[NameRegion] = &[France, Europe, Usa];
        const USA: &[NameRegion] = &[Usa, Europe];
        const BRAZIL: &[NameRegion] = &[Brazil, Usa, Europe];
        const NONE: &[NameRegion] = &[France];

        let mut game = played(1, System::Odyssey2, None);
        game.sha1 = Some([7; 20]);
        let mut plain = played(2, System::Odyssey2, None);
        plain.sha1 = Some([8; 20]);
        let (id, other) = (game.id, plain.id);
        let name = |region, name: &str| RegionName {
            region,
            name: name.into(),
        };
        let record = DatabaseGame {
            title: Some("Record title".into()),
            names: vec![
                name(Brazil, "Nome Um"),
                name(Europe, "Name Two"),
                name(Usa, "Name Three"),
            ],
            ..DatabaseGame::default()
        };
        let without = DatabaseGame {
            title: Some("Record title".into()),
            ..DatabaseGame::default()
        };
        let mut list = GameList::default();
        list.set_games([game, plain]);
        list.set_database_system("odyssey2", [([7; 20], record), ([8; 20], without)].into());
        list.refresh();
        let title = |list: &GameList| list.tv_game(id).unwrap().title.clone();
        assert_eq!(title(&list), "Game 1", "a family that gives no region");

        for (regions, shown) in [
            (USA, "Name Three"),
            (BRAZIL, "Nome Um"),
            (FRANCE, "Name Two"),
            (NONE, "Game 1"),
        ] {
            list.set_name_regions(id, regions);
            list.set_name_regions(other, regions);
            list.refresh();
            assert_eq!(title(&list), shown);
            assert_eq!(list.tv_game(other).unwrap().title, "Game 2");
            for query in ["nome um", "name two", "THREE", "game 1"] {
                let query = query.to_lowercase();
                assert!(list.entries[&id].matches(&query), "{query}");
                assert!(!list.entries[&other].matches(&query), "{query}");
            }
        }

        list.set_name_regions(id, USA);
        list.set_database_names(false);
        list.refresh();
        assert_eq!(title(&list), "Game 1");
        assert_eq!(list.entries[&id].name_region, None);
        assert!(list.entries[&id].matches("nome um"));
        list.set_database_names(true);
        list.refresh();
        assert_eq!(title(&list), "Name Three");
        assert_eq!(list.entries[&id].name_region, Some(Usa));

        // A title of the build brings its names with it.
        let mut card = played(3, System::Odyssey, None);
        card.details.built_in = true;
        card.details.name_regions = BRAZIL;
        card.details.names = vec![name(Usa, "Card"), name(Brazil, "Cartão")];
        list.set_games([card]);
        list.refresh();
        assert_eq!(list.tv_game(GameId(3)).unwrap().title, "Cartão");
    }

    fn grid_list(games: impl IntoIterator<Item = Game>) -> GameList {
        let mut list = GameList::default();
        list.view.mode = ViewMode::Grid;
        list.set_games(games);
        list.refresh();
        list
    }

    #[test]
    fn neogeo_version_choices_and_selection_stay_in_their_system() {
        let set = |id, system, clone: bool| {
            let mut game = played(id, system, None);
            game.title = "Shared".into();
            game.details.neogeo = Some(NeoGeoEntry {
                set: if clone { "clone" } else { "parent" }.into(),
                parent: clone.then(|| "parent".into()),
                ..Default::default()
            });
            game
        };
        let mut list = grid_list([
            set(1, System::NeoGeo, false),
            set(2, System::Arcade, false),
            set(3, System::NeoGeo, true),
            set(4, System::Arcade, true),
        ]);
        assert_eq!(list.rows, [GameId(1), GameId(2)]);
        let versions = |id| {
            list.version_choices(GameId(id))
                .into_iter()
                .map(|choice| choice.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(versions(1), [GameId(1), GameId(3)]);
        assert_eq!(versions(2), [GameId(2), GameId(4)]);
        list.version_selection
            .insert((System::Arcade, "parent".into()), GameId(4));
        list.choose_system(System::Arcade);
        assert_eq!(list.rows, [GameId(4)]);
        assert_eq!(list.selection(), Some(GameId(4)));
        list.choose_system(System::NeoGeo);
        assert_eq!(list.rows, [GameId(1)]);
        assert_eq!(list.selection(), Some(GameId(1)));
        list.choose_system(System::All);
        assert_eq!(list.rows, [GameId(1), GameId(4)]);
    }

    /// The shelf lists at most five played games, most recent first, and
    /// shows only in the Grid on All Games with no search or filter.
    #[test]
    fn continue_playing_shows_only_on_unfiltered_all_games() {
        let games = (0..8_u64).map(|id| {
            let system = if id % 2 == 0 {
                System::MegaDrive
            } else {
                System::GameGear
            };
            played(
                id,
                system,
                (id < 7).then(|| 1_000 + i64::try_from(id).unwrap()),
            )
        });
        let mut list = grid_list(games);
        assert_eq!(
            list.continue_playing()
                .iter()
                .map(|(id, _)| id.0)
                .collect::<Vec<_>>(),
            [6, 5, 4, 3, 2]
        );
        assert!(list.shows_continue_playing());

        list.view.mode = ViewMode::Table;
        assert!(!list.shows_continue_playing(), "Table");
        list.view.mode = ViewMode::List;
        assert!(!list.shows_continue_playing(), "List");
        list.view.mode = ViewMode::Grid;

        list.filter.text = "game".into();
        assert!(!list.shows_continue_playing(), "search text");
        list.filter.text = "  ".into();
        assert!(list.shows_continue_playing(), "blank search");
        list.filter.text.clear();

        list.choose_system(System::MegaDrive);
        assert_eq!(list.filter.system, System::MegaDrive);
        assert!(!list.shows_continue_playing(), "one system");
        list.choose_system(System::All);
        assert!(list.shows_continue_playing());

        list.filter.recently_played = true;
        assert!(!list.shows_continue_playing(), "Recently played");
    }

    #[test]
    fn continue_playing_is_hidden_when_nothing_was_played() {
        let list = grid_list((0..4).map(|id| played(id, System::MegaDrive, None)));
        assert!(list.continue_playing().is_empty());
        assert!(!list.shows_continue_playing());
    }

    /// A tall box anywhere in the rows gives the grid a tall slot; a
    /// single 3:4 system keeps the shorter one.
    #[test]
    fn the_cover_slot_follows_the_boxes_shown() {
        let mut list = grid_list([
            played(1, System::GameGear, None),
            played(2, System::MegaDrive, None),
        ]);
        assert!(list.rows_tall);
        list.choose_system(System::GameGear);
        assert!(!list.rows_tall);
    }

    /// The host's answer keeps the games that have a state, and an answer
    /// equal to the last changes nothing.
    #[test]
    fn recent_saves_keep_the_games_with_a_state() {
        let mut list = grid_list([played(1, System::MegaDrive, Some(5))]);
        let save = LatestSave {
            slot: crate::shell::SlotNumber::default(),
            unix_seconds: Some(5),
            saved: Some("Dec 20".into()),
            thumbnail: std::sync::Arc::new(egui::ColorImage::filled(
                [4, 3],
                egui::Color32::from_rgb(10, 20, 30),
            )),
        };
        let answer = || {
            [
                RecentSave {
                    game: GameId(1),
                    latest: Some(save.clone()),
                    unreadable: 0,
                },
                RecentSave {
                    game: GameId(2),
                    latest: None,
                    unreadable: 1,
                },
            ]
        };
        assert!(list.set_recent_saves(answer()));
        assert!(!list.set_recent_saves(answer()));
        assert_eq!(list.recent_saves.len(), 1);
        assert_eq!(list.recent_saves[&GameId(1)], save);
        assert!(list.set_recent_saves([]));
        assert!(list.recent_saves.is_empty());
    }
}
