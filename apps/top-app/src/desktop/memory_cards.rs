// SPDX-License-Identifier: MPL-2.0
//! The memory cards of a game (ADR-0070 step 8): which card is in each slot, in
//! the library and in the running game.
//!
//! # Rules
//!
//! 1. The slots, the kinds of card and the lists of files come from what a
//!    family declares. Nothing here asks which family it is.
//! 2. A change for the running game goes to the console at once, and the setting
//!    of the game follows when the console took it. The game does not pause.
//! 3. The rows over a running game show the cards as they are in the console.
//!    Those of the library show the files.

use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

use top_content::Family;
use top_host_api::{
    DevicePath, HostEvent, HostEventKind, SaveDecl,
    saves::{FirstImage, SaveSize},
};
use top_i18n::t;
use top_runtime::{
    Clock as _, Command, atomic_replace,
    config::Config,
    family::{FamilyRuntime, UnitFileError, UnitSlot, runtime},
    save_media::StoredMedium,
    save_names::{default_unit, new_unit, unit_tag},
    save_units::{self, Choice, Unit, UnitLabels, choice_key},
};
use top_ui::{
    game_list::GameId,
    living_room::Presentation,
    memory_cards::{Action, CardsWindow, Contents, File, FileAction, FileId, Pick, Slot},
    settings::{DataFolder, option_text::keyed},
    shell::{ShellCommand, SlotNumber},
};

use super::{Desktop, Dialog, Pending, input};
use crate::folders::Folders;

/// How often the window asks the console for its cards.
const REFRESH: Duration = Duration::from_secs(1);

/// The answer of a file dialog: the game, the slot, whether it is an export, and
/// the file.
type Answer = (Place, usize, bool, io::Result<Option<PathBuf>>);

pub(super) struct Cards {
    pub window: CardsWindow,
    pub rows: Vec<Slot>,
    /// When to ask the console again. `None` reads everything again.
    due: Option<Duration>,
    /// A row got other contents since the last poll: the window needs a new frame.
    changed: bool,
    /// Load this state once the console has taken the card.
    pub(super) state: Option<CardForState>,
    answers: (Sender<Answer>, Receiver<Answer>),
}

impl Default for Cards {
    fn default() -> Self {
        Self {
            window: CardsWindow::default(),
            rows: Vec::new(),
            due: None,
            changed: false,
            state: None,
            answers: channel(),
        }
    }
}

/// The change of cards that lets a state load (ADR-0070 T3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CardForState {
    state: SlotNumber,
    game: GameId,
    index: usize,
    choice: Choice,
}

impl CardForState {
    /// The dialog button, in the interface language.
    pub(super) fn label(self) -> String {
        if self.choice == Choice::Empty {
            t!("memory-cards-state-take-out")
        } else {
            t!("memory-cards-state-put-in")
        }
    }
}

/// A game whose console has slots for memory cards.
#[derive(Clone)]
pub(super) struct Place {
    family: Family,
    runtime: &'static dyn FamilyRuntime,
    /// The key of the game's settings.
    key: String,
    title: String,
    saves: PathBuf,
    labels: PathBuf,
}

/// The console has slots for memory cards.
pub(super) fn has_slots(family: Family) -> bool {
    runtime(family).is_some_and(|runtime| !runtime.unit_slots().is_empty())
}

impl Place {
    pub(super) fn new(
        family: Family,
        key: &str,
        title: String,
        folders: &Folders,
        config: &Config,
    ) -> Option<Self> {
        Some(Self {
            family,
            runtime: runtime(family).filter(|_| has_slots(family))?,
            key: key.to_owned(),
            title,
            saves: folders.path(DataFolder::Saves, config),
            labels: folders
                .path(DataFolder::Config, config)
                .join("save-units.toml"),
        })
    }

    fn slots(&self) -> &'static [UnitSlot] {
        self.runtime.unit_slots()
    }

    fn decls(&self) -> &'static [SaveDecl] {
        self.runtime.saves()
    }

    fn decl(&self, slot: &UnitSlot) -> &'static SaveDecl {
        &self.decls()[usize::from(slot.at.decl)]
    }

    /// The name of a slot in the interface language.
    fn slot_name(&self, index: usize) -> String {
        let key = format!("{}-{}", self.family.key(), index + 1);
        keyed("memory-card-slot", &key, self.slots()[index].label)
    }

    fn choice(&self, config: &Config, slot: &UnitSlot) -> io::Result<Choice> {
        let options = config.game_options.get(&self.key);
        let value = options.and_then(|options| options.get(&choice_key(self.decls(), slot)));
        if value.is_none() && self.family == Family::Dc {
            return Ok(crate::launch::dc::default_slot_choice(
                config, &self.key, slot.at.at,
            ));
        }
        Choice::parse(value.map(String::as_str))
    }

    fn id(&self, choice: Choice, slot: &UnitSlot) -> Option<[u8; 16]> {
        choice.id(self.family.key(), self.decls(), slot)
    }

    fn tag(&self, slot: &UnitSlot, id: [u8; 16]) -> [u8; 32] {
        unit_tag(self.family.key(), self.decl(slot).key, id)
    }

    fn unit(&self, slot: &UnitSlot, id: [u8; 16], protected: bool) -> io::Result<Unit> {
        let slug = self.family.key();
        Unit::for_family(slug, self.runtime, slot.at, slot.device, id, protected)
            .map_err(|error| io::Error::other(format!("Memory card names: {error:?}")))
    }

    /// The file of a card. A size that does not fit has a text of its own.
    fn read(&self, slot: &UnitSlot, id: [u8; 16]) -> io::Result<Option<Vec<u8>>> {
        let unit = self.unit(slot, id, false)?;
        save_units::read(&self.saves, &unit).map_err(|error| match error.kind() {
            io::ErrorKind::InvalidData => io::Error::new(error.kind(), t!("memory-cards-damaged")),
            _ => error,
        })
    }

    /// The cards for a slot beside its own shared one, by title. The shared card
    /// of another slot and the card in use are there without a file too.
    fn cards(
        &self,
        labels: Option<&UnitLabels>,
        slot: &UnitSlot,
        chosen: Choice,
    ) -> io::Result<Vec<([u8; 16], String)>> {
        let decl = self.decl(slot);
        let mut ids = save_units::stored(&self.saves, self.family.key(), decl)?;
        let same = |other: &&UnitSlot| other.at.decl == slot.at.decl;
        let shared = self.slots().iter().filter(same);
        ids.extend(shared.filter_map(|other| self.id(Choice::Default, other)));
        ids.extend(self.id(chosen, slot));
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|&id| Some(id) != self.id(Choice::Default, slot));
        let mut cards: Vec<_> = ids
            .into_iter()
            .map(|id| (id, self.title(labels, slot, id)))
            .collect();
        cards.sort_by_cached_key(|(_, title)| title.to_lowercase());
        Ok(cards)
    }

    fn title(&self, labels: Option<&UnitLabels>, slot: &UnitSlot, id: [u8; 16]) -> String {
        let title = labels.map(|labels| labels.get(self.tag(slot, id)).title);
        if let Some(title) = title.filter(|title| !title.is_empty()) {
            return title;
        }
        let key = self.decl(slot).key;
        let shared = |other: &UnitSlot| default_unit(self.family.key(), key, other.at.at) == id;
        if let Some(index) = self.slots().iter().position(shared) {
            return t!("memory-cards-shared-of", slot = self.slot_name(index));
        }
        let number = u32::from_be_bytes([id[0], id[1], id[2], id[3]]);
        t!("memory-cards-numbered", number = format!("{number:08X}"))
    }

    /// The card with this tag, if it is there: how to choose it, and its title.
    fn find(&self, slot: &UnitSlot, tag: [u8; 32]) -> Option<(Choice, String)> {
        let shared = self.id(Choice::Default, slot);
        if shared.is_some_and(|id| self.tag(slot, id) == tag) {
            return Some((Choice::Default, t!("memory-cards-shared")));
        }
        let labels = UnitLabels::open(self.labels.clone()).ok();
        let cards = self.cards(labels.as_ref(), slot, Choice::Default).ok()?;
        let mut cards = cards.into_iter();
        let (id, title) = cards.find(|&(id, _)| self.tag(slot, id) == tag)?;
        Some((Choice::Unit(id), title))
    }

    /// The other slot that has the card of this choice.
    fn in_use(&self, config: &Config, index: usize, choice: Choice) -> Option<usize> {
        let id = self.id(choice, &self.slots()[index])?;
        self.slots().iter().enumerate().position(|(other, taken)| {
            let used = self.choice(config, taken).unwrap_or_default();
            other != index && self.id(used, taken) == Some(id)
        })
    }

    fn contents(&self, slot: &UnitSlot, image: Option<&[u8]>) -> Contents {
        let Some(image) = image else {
            return Contents::New;
        };
        match self.runtime.unit_files(slot.at.decl, image) {
            None => Contents::Unlisted,
            Some(list) if !list.formatted => Contents::New,
            Some(list) => Contents::Files {
                files: list
                    .files
                    .into_iter()
                    .map(|file| File {
                        id: file.id,
                        title: file.title,
                        blocks: file.blocks,
                    })
                    .collect(),
                used: list.used,
                free: list.free,
            },
        }
    }

    /// The rows as the settings and the files say. It reads files.
    pub(super) fn rows(&self, config: &Config) -> Vec<Slot> {
        let labels = UnitLabels::open(self.labels.clone()).ok();
        let row = |(index, slot): (usize, &UnitSlot)| {
            let choice = self.choice(config, slot);
            let id = choice.as_ref().map(|&choice| self.id(choice, slot));
            let contents = match id {
                Ok(None) => Ok(Contents::Empty),
                Ok(Some(id)) => self
                    .read(slot, id)
                    .map(|image| self.contents(slot, image.as_deref())),
                Err(_) => Err(io::Error::other(t!("memory-cards-setting"))),
            };
            let choice = choice.unwrap_or_default();
            Slot {
                label: self.slot_name(index),
                chosen: match choice {
                    Choice::Default => Pick::Shared,
                    Choice::Empty => Pick::Empty,
                    Choice::Unit(id) if Some(id) == self.id(Choice::Default, slot) => Pick::Shared,
                    Choice::Unit(id) => Pick::Card(id),
                },
                cards: self
                    .cards(labels.as_ref(), slot, choice)
                    .unwrap_or_default(),
                contents: contents.unwrap_or_else(|error| Contents::Refused(error.to_string())),
            }
        };
        self.slots().iter().enumerate().map(row).collect()
    }

    /// The id of a new card with this title. A second one gets a number.
    fn new_card(&self, slot: &UnitSlot, title: &str) -> io::Result<[u8; 16]> {
        let id = new_unit()?;
        self.name(slot, id, title)?;
        Ok(id)
    }

    fn name(&self, slot: &UnitSlot, id: [u8; 16], title: &str) -> io::Result<()> {
        let mut labels = UnitLabels::open(self.labels.clone())?;
        let there = self.cards(Some(&labels), slot, Choice::Default)?;
        let free = |title: &String| there.iter().all(|(_, other)| other != title);
        let title = std::iter::once(title.to_owned())
            .chain((2..there.len() + 3).map(|number| format!("{title} ({number})")))
            .find(free)
            .unwrap_or_default();
        let tag = self.tag(slot, id);
        let label = save_units::Label {
            title,
            ..labels.get(tag)
        };
        labels.set(tag, &label)
    }

    /// Deletes, copies or moves a file of the card in a slot. Both cards are
    /// locked until it is done. A move writes the other card first, so an error
    /// leaves the file on one of them, or on both.
    pub(super) fn change_file(
        &self,
        config: &Config,
        index: usize,
        file: &FileId,
        action: FileAction,
    ) -> io::Result<()> {
        let slot = &self.slots()[index];
        let decl = slot.at.decl;
        let mut card = self.open(slot, self.choice(config, slot)?)?;
        if let FileAction::Copy(other) | FileAction::Move(other) = action {
            let other = match other {
                Pick::Shared => Choice::Default,
                Pick::Card(id) => Choice::Unit(id),
                Pick::Empty | Pick::New => return Err(io::ErrorKind::InvalidInput.into()),
            };
            let mut other = self.open(slot, other)?;
            self.runtime
                .copy_unit_file(decl, &card.bytes, file, &mut other.bytes)
                .map_err(refused)?;
            if matches!(action, FileAction::Move(_)) {
                // Before the other card is written: a refusal changes neither.
                self.runtime
                    .remove_unit_file(decl, &mut card.bytes, file)
                    .map_err(refused)?;
            }
            other.write()?;
            if matches!(action, FileAction::Copy(_)) {
                return Ok(());
            }
        } else {
            self.runtime
                .remove_unit_file(decl, &mut card.bytes, file)
                .map_err(refused)?;
        }
        card.write()
    }

    /// Locks and reads a card that no machine has.
    fn open(&self, slot: &UnitSlot, choice: Choice) -> io::Result<StoredMedium> {
        let id = self.id(choice, slot).ok_or(io::ErrorKind::NotFound)?;
        let unit = self.unit(slot, id, false)?;
        match save_units::open_stored(&self.saves, &unit) {
            Ok(Some(card)) => Ok(card),
            Ok(None) => Err(refused(UnitFileError::Unformatted)),
            Err(error) => Err(match error.kind() {
                io::ErrorKind::ResourceBusy => io::Error::other(t!("memory-cards-busy")),
                io::ErrorKind::InvalidData => io::Error::other(t!("memory-cards-damaged")),
                _ => error,
            }),
        }
    }

    /// Makes a card of the plain contents in a file.
    fn import(&self, slot: &UnitSlot, path: &Path) -> io::Result<[u8; 16]> {
        let refuse = |text| Err(io::Error::new(io::ErrorKind::InvalidData, text));
        let decl = self.decl(slot);
        let SaveSize::Fixed(size) = decl.size else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let source = fs::File::open(path)?;
        let found = source.metadata()?.len();
        if found != u64::from(size) {
            return refuse(t!(
                "memory-cards-import-size",
                found = found,
                expected = size
            ));
        }
        let mut image = Vec::new();
        source.take(u64::from(size) + 1).read_to_end(&mut image)?;
        let list = self.runtime.unit_files(slot.at.decl, &image);
        if list.is_some_and(|list| !list.formatted) {
            let matches_first = match decl.first {
                FirstImage::Fill(fill) => image.iter().all(|&byte| byte == fill),
                FirstImage::Generated => {
                    self.runtime.unit_first_image(slot.at).as_deref() == Some(image.as_slice())
                }
            };
            if !matches_first {
                return refuse(t!("memory-cards-import-other"));
            }
        }
        let id = save_units::import(&self.saves, self.family.key(), decl, &image)
            .map_err(io::Error::other)?;
        let title = path.file_stem().unwrap_or_default().to_string_lossy();
        self.name(slot, id, &title)?;
        Ok(id)
    }
}

/// Why a file of a card does not change, for the player.
fn refused(error: UnitFileError) -> io::Error {
    io::Error::other(match error {
        UnitFileError::Missing => t!("memory-cards-file-gone"),
        UnitFileError::Exists => t!("memory-cards-file-there"),
        UnitFileError::Unformatted => t!("memory-cards-file-new-card"),
        UnitFileError::Full { needed, free } => {
            t!("memory-cards-file-full", needed = needed, free = free)
        }
        UnitFileError::Damaged | UnitFileError::Unsupported => t!("memory-cards-file-damaged"),
    })
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// A library game, or the running one.
    fn card_place(&self, id: Option<GameId>) -> Option<Place> {
        let config = &self.config.settings;
        let Some(id) = id else {
            let game = self.game.as_ref().filter(|game| game.hosted.is_none())?;
            let title = game.title.clone();
            return Place::new(game.family, &game.key, title, &self.folders, config);
        };
        let game = self.library.game_of(id)?;
        let local = self.library_data.local(id)?;
        let title = game.source.title();
        Place::new(game.family?, &local.save_key, title, &self.folders, config)
    }

    /// The rows and the offer of [`Self::state_needs_card`] belong to the game that
    /// closes. The next poll builds new rows.
    pub(super) fn drop_card_rows(&mut self) {
        self.memory_cards.due = None;
        self.memory_cards.state = None;
        self.dialog
            .take_if(|dialog| dialog.card_for_state.is_some());
    }

    pub(super) fn toggle_memory_cards(&mut self) {
        let open = !self.memory_cards.window.is_open();
        self.memory_cards.window.set_open(open);
        self.memory_cards.due = None;
        if open {
            self.poll_memory_cards();
        }
    }

    pub(super) fn memory_card(
        &mut self,
        id: Option<GameId>,
        action: Action,
        window: &top_platform_sdl::Window,
    ) -> io::Result<()> {
        let Some(place) = self.card_place(id) else {
            return Ok(());
        };
        let (index, export) = match action {
            Action::Choose(index, pick) => return self.choose_card(&place, index, pick),
            Action::Import(index) => (index, false),
            Action::Export(index) => (index, true),
            Action::File(index, file, change) => {
                return self.change_card_file(&place, index, &file, change);
            }
        };
        let Some(slot) = place.slots().get(index) else {
            return Ok(());
        };
        let decl = place.decl(slot);
        let name = format!(
            "{}-{}-{}.{}",
            place.family.key(),
            decl.key,
            index + 1,
            decl.extension
        );
        let send = self.memory_cards.answers.0.clone();
        let finished = move |path| {
            let _ = send.send((place, index, export, path));
        };
        if export {
            top_platform_sdl::choose_export(window, &name, decl.extension, finished)
        } else {
            top_platform_sdl::choose_firmware(window, finished)
        }
    }

    pub(super) fn change_card_file(
        &mut self,
        place: &Place,
        index: usize,
        file: &FileId,
        action: FileAction,
    ) -> io::Result<()> {
        let done = place.change_file(&self.config.settings, index, file, action);
        // Also after an error: a move can end between the two cards.
        self.memory_cards.due = None;
        self.invalidate_library_details();
        done?;
        let message = match action {
            FileAction::Delete => t!("memory-cards-file-deleted"),
            FileAction::Copy(_) => t!("memory-cards-file-copied"),
            FileAction::Move(_) => t!("memory-cards-file-moved"),
        };
        self.notify(message, 4.);
        Ok(())
    }

    pub(super) fn choose_card(
        &mut self,
        place: &Place,
        index: usize,
        pick: Pick,
    ) -> io::Result<()> {
        let Some(slot) = place.slots().get(index) else {
            return Ok(());
        };
        let choice = match pick {
            Pick::Shared => Choice::Default,
            Pick::Empty => Choice::Empty,
            Pick::Card(id) => Choice::Unit(id),
            Pick::New => Choice::Unit(place.new_card(slot, &place.title)?),
        };
        self.put_card(place, index, choice)
    }

    /// Puts a card into a slot, or takes the one there out.
    fn put_card(&mut self, place: &Place, index: usize, choice: Choice) -> io::Result<()> {
        let config = &self.config.settings;
        let slot = &place.slots()[index];
        let id = place.id(choice, slot);
        if let Some(other) = place.in_use(config, index, choice) {
            let slot = place.slot_name(other);
            return Err(io::Error::other(t!("memory-cards-in-use", slot = slot)));
        }
        let mut unit = None;
        if let Some(id) = id {
            place.read(slot, id)?;
            let labels = UnitLabels::open(place.labels.clone())?;
            let protected = labels.get(place.tag(slot, id)).protected;
            unit = Some(place.unit(slot, id, protected)?);
        }
        let running = self.game.as_mut().filter(|game| {
            game.hosted.is_none() && game.family == place.family && game.key == place.key
        });
        let Some(game) = running else {
            return self.save_card_choice(place, index, choice);
        };
        let mut tag = game.core.send(Command::Input(HostEvent {
            at: None,
            kind: HostEventKind::Attach {
                path: slot.at.at,
                device: 0,
            },
        }))?;
        if let Some(unit) = unit {
            game.pending.insert(tag, Pending::MemoryCardOut);
            tag = game.core.send(Command::InsertUnit(Box::new(unit)))?;
        }
        game.pending.insert(tag, Pending::MemoryCard(index, choice));
        Ok(())
    }

    fn save_card_choice(&mut self, place: &Place, index: usize, choice: Choice) -> io::Result<()> {
        let slot = &place.slots()[index];
        let name = choice_key(place.decls(), slot);
        let stored = if place.family == Family::Dc
            && choice == Choice::Default
            && crate::launch::dc::default_slot_choice(&self.config.settings, &place.key, slot.at.at)
                == Choice::Empty
        {
            place.id(Choice::Default, slot).map_or(choice, Choice::Unit)
        } else {
            choice
        };
        self.save_mdplus_option(&place.key, &name, stored.text().as_deref())?;
        self.memory_cards.due = None;
        self.invalidate_library_details();
        Ok(())
    }

    /// The running console took the card, or did not.
    pub(super) fn card_answer(&mut self, index: usize, choice: Choice, taken: bool) {
        self.memory_cards.due = None;
        let running = self.game.as_ref().map(|game| game.id);
        // The answer to another change leaves the state waiting for its own.
        let wanted = self.memory_cards.state.take_if(|wanted| {
            running == Some(wanted.game) && (wanted.index, wanted.choice) == (index, choice)
        });
        let Some(place) = self.card_place(None) else {
            return;
        };
        if !taken {
            self.report(t!("memory-cards-refused", slot = place.slot_name(index)));
            return;
        }
        if let Err(error) = self.save_card_choice(&place, index, choice) {
            self.report(error);
        }
        if let Some(wanted) = wanted
            && let Err(error) = self.game_command(ShellCommand::LoadSlot(wanted.state))
        {
            self.report(error);
        }
    }

    /// A state does not load with the cards in the console. The desktop offers to
    /// change them and to load it then.
    pub(super) fn state_needs_card(
        &mut self,
        state: SlotNumber,
        at: DevicePath,
        unit: Option<[u8; 32]>,
    ) {
        let message = self.other_card(state.get(), at, unit);
        let offer = self.card_for_state(state, at, unit);
        // The living room shows no dialog of this kind.
        let shown = self.presentation == Presentation::Desktop && self.dialog.is_none();
        let Some(offer) = offer.filter(|_| shown) else {
            self.report(message);
            return;
        };
        self.dialog = Some(Dialog {
            card_for_state: Some(offer),
            ..Dialog::plain(&t!("memory-cards-title"), vec![message])
        });
    }

    fn card_for_state(
        &self,
        state: SlotNumber,
        at: DevicePath,
        unit: Option<[u8; 32]>,
    ) -> Option<CardForState> {
        let game = self.game.as_ref()?.id;
        let place = self.card_place(None)?;
        let index = place.slots().iter().position(|slot| slot.at.at == at)?;
        let choice = unit.map_or(Some(Choice::Empty), |tag| {
            Some(place.find(&place.slots()[index], tag)?.0)
        })?;
        let config = &self.config.settings;
        place
            .in_use(config, index, choice)
            .is_none()
            .then_some(CardForState {
                state,
                game,
                index,
                choice,
            })
    }

    /// The player takes the offer of [`Self::state_needs_card`].
    pub(super) fn change_card_for_state(&mut self, wanted: CardForState) -> io::Result<()> {
        let running = self
            .game
            .as_ref()
            .is_some_and(|game| game.id == wanted.game);
        let Some(place) = self.card_place(None).filter(|_| running) else {
            return Ok(());
        };
        self.put_card(&place, wanted.index, wanted.choice)?;
        self.memory_cards.state = Some(wanted);
        Ok(())
    }

    /// The contents of a card in the running console. `None` for an empty slot.
    pub(super) fn card_image(&mut self, index: usize, image: Option<&[u8]>) {
        let Some(place) = self.card_place(None) else {
            return;
        };
        if let (Some(row), Some(slot)) = (
            self.memory_cards.rows.get_mut(index),
            place.slots().get(index),
        ) {
            let contents = match image {
                Some(image) => place.contents(slot, Some(image)),
                None => Contents::Empty,
            };
            self.memory_cards.changed |= row.contents != contents;
            row.contents = contents;
        }
    }

    /// Takes the answers of the file dialogs and keeps the window up to date.
    pub(super) fn poll_memory_cards(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.memory_cards.changed);
        while let Ok((place, index, export, answer)) = self.memory_cards.answers.1.try_recv() {
            let done = match answer {
                Ok(None) => Ok(()),
                Ok(Some(path)) if export => self.export_card(&place, index, &path),
                Ok(Some(path)) => self.import_card(&place, index, &path),
                Err(error) => Err(error),
            };
            if let Err(error) = done {
                self.report(error);
            }
            changed = true;
        }
        if !self.memory_cards.window.is_open() {
            return changed;
        }
        let Some(place) = self.card_place(None) else {
            self.memory_cards.window.set_open(false);
            return true;
        };
        let now = self.clock.now();
        if self.memory_cards.due.is_some_and(|due| now < due) {
            return changed;
        }
        if self.memory_cards.due.is_none() {
            self.memory_cards.rows = place.rows(&self.config.settings);
            changed = true;
        }
        self.memory_cards.due = Some(now.saturating_add(REFRESH));
        let Some(game) = &mut self.game else {
            return changed;
        };
        let waiting = |pending: &Pending| matches!(pending, Pending::MemoryCardImage(_));
        if game.pending.values().any(waiting) {
            return changed;
        }
        for (index, slot) in place.slots().iter().enumerate() {
            if let Ok(tag) = game.core.send(Command::ExportSave(slot.at)) {
                game.pending.insert(tag, Pending::MemoryCardImage(index));
            }
        }
        changed
    }

    pub(super) fn import_card(
        &mut self,
        place: &Place,
        index: usize,
        path: &Path,
    ) -> io::Result<()> {
        let id = place.import(&place.slots()[index], path)?;
        self.put_card(place, index, Choice::Unit(id))
    }

    /// Writes a copy of the card. Another program can read it.
    pub(super) fn export_card(
        &mut self,
        place: &Place,
        index: usize,
        path: &Path,
    ) -> io::Result<()> {
        let folder = path.parent().and_then(|folder| folder.canonicalize().ok());
        let saves = place.saves.canonicalize().ok();
        if folder
            .zip(saves)
            .is_some_and(|(folder, saves)| folder.starts_with(saves))
        {
            return Err(io::Error::other(t!("memory-cards-export-live")));
        }
        let slot = &place.slots()[index];
        if let Some(game) = self.game.as_mut().filter(|game| {
            game.hosted.is_none() && game.family == place.family && game.key == place.key
        }) {
            let tag = game.core.send(Command::ExportSave(slot.at))?;
            let pending = Pending::ExportMemoryCard(path.to_owned());
            game.pending.insert(tag, pending);
            return Ok(());
        }
        let choice = place.choice(&self.config.settings, slot)?;
        let image = match place.id(choice, slot) {
            Some(id) => place.read(slot, id)?,
            None => None,
        };
        let image = image.ok_or_else(|| io::Error::other(t!("memory-cards-export-empty")))?;
        self.write_card(path, &image);
        Ok(())
    }

    pub(super) fn write_card(&mut self, path: &Path, image: &[u8]) {
        match atomic_replace(path, image) {
            Ok(()) => self.notify(t!("memory-cards-exported"), 2.),
            Err(error) => self.report(error),
        }
    }

    /// Why a state does not load while other cards are in the console.
    pub(super) fn other_card(&self, state: u8, at: DevicePath, unit: Option<[u8; 32]>) -> String {
        let place = self.card_place(None);
        let found = place.as_ref().and_then(|place| {
            let index = place.slots().iter().position(|slot| slot.at.at == at)?;
            Some((place, index))
        });
        let Some((place, index)) = found else {
            return t!("memory-cards-state", number = state);
        };
        let slot = place.slot_name(index);
        let Some(unit) = unit else {
            return t!("memory-cards-state-empty", number = state, slot = slot);
        };
        let card = place.find(&place.slots()[index], unit);
        card.map_or_else(
            || {
                t!(
                    "memory-cards-state-missing",
                    number = state,
                    slot = slot.clone()
                )
            },
            |(_, card)| {
                t!(
                    "memory-cards-state-other",
                    number = state,
                    slot = slot.clone(),
                    card = card
                )
            },
        )
    }
}
