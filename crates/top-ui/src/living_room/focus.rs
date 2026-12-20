// SPDX-License-Identifier: MPL-2.0
//! The living room's focus model (ADR-0024 §3).
//!
//! `ListFocus` stays the desktop's list focus. The living room keeps a
//! stack of [`FocusEntry`]s instead, one per open screen, each naming its
//! focus by a stable `(screen, shelf, item)` identity rather than by a
//! position, so re-sorting, late artwork or a rescan never moves it.
//!
//! Rules (ADR-0024 §3.2), all deterministic and free of wall-clock time:
//!
//! 1. Identity, not position: the focus is a [`Target`] of data keys.
//! 2. A vertical move between shelves lands on the item of the target
//!    shelf in the on-screen column nearest the entry's column hint, ties
//!    to the left. A move along a shelf stops at its ends.
//! 3. The focused item is scrolled into view with the minimum shift that
//!    also shows one neighbour on each side ([`scroll_into_view`]).
//! 4. When the focused item disappears, the focus takes the item now at
//!    its index in the same shelf, else the last one; when the shelf is
//!    gone, the first item of the nearest shelf below, else above.
//! 5. A filter change is rule 4 against the new rows.
//! 6. Closing a screen pops its entry; the entry under it is validated
//!    with rule 4, so Back returns to the tile that opened the screen.
//!
//! References: `docs/adr/0024-living-room.md` §3; `crates/top-ui/src/list_focus.rs`
//! (the desktop's model, which this does not reuse).
use super::quick_menu::{DisplayOption, QuickAction, QuickPanel};
use crate::game_list::{GameId, System};
use crate::shell::SlotNumber;

/// A living-room screen. The focus stack holds one entry per open screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    Home,
    /// A game's page.
    Game(GameId),
    /// One of a game's pictures, full screen.
    Viewer(GameId),
    /// A recovery screen: first run, a missing BIOS, a media choice or a
    /// launch error.
    Recovery,
    /// The pad folder browser.
    Folders,
    /// The quick menu over the running game, or one of its panels
    /// (UX-D3). It sits over whatever screen launched the game.
    Quick(QuickPanel),
    /// The Home menu that Start opens (UX-D5): Return to game, Switch to
    /// desktop and Quit `TopEmu`.
    Menu,
    /// Settings: the pages beside the rows of the chosen one (UX-D4).
    Settings,
    /// A console's controllers: who plays on which port and with which
    /// buttons (UX-D4).
    Controllers(System),
    /// Search: the on-screen keyboard beside the games that match (UX-D4).
    Search,
}

/// A shelf, by a stable data key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShelfKey {
    /// Home: the games played last, with their latest states.
    Continue,
    /// Home: one console's games.
    System(System),
    /// Home: the games added last.
    RecentlyAdded,
    /// Home: the games marked as favourites.
    Favourites,
    /// A game page's actions.
    Actions,
    /// A game page's save states.
    States,
    /// A game page's soundtrack.
    Tracks,
    /// A game page's pictures.
    Pictures,
    /// A game page's cheats.
    Cheats,
    /// A recovery screen's or the folder browser's list, or the quick
    /// menu's Quit game question.
    Choices,
    /// The quick menu's actions.
    Menu,
    /// The quick menu's Controllers panel: each player's "use this
    /// controller" button.
    Assign,
    /// The quick menu's Controllers panel: each player's swap button.
    Swap,
    /// The quick menu's Display panel.
    Options,
    /// Settings: the pages, read top to bottom.
    Pages,
    /// Settings and Controllers: the rows of the page shown.
    Rows,
    /// Controllers: one card per player.
    Players,
    /// Search: one row of the on-screen keyboard, from the top.
    Keys(u8),
    /// Search: the games that match.
    Results,
}

impl ShelfKey {
    /// A console's shelf, which the shoulder buttons jump between on Home.
    #[must_use]
    pub const fn is_system(self) -> bool {
        matches!(self, Self::System(_))
    }
}

/// An action of a game page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageAction {
    /// Bring the game running in the background back in front.
    Resume,
    /// Continue from the latest save state.
    Continue,
    /// Start the game afresh.
    Play,
    /// Mark or unmark the game as a favourite.
    Favourite,
    /// Set up the controllers for the game.
    Controllers,
}

/// An item of a shelf, by a stable data key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKey {
    Game(GameId),
    Action(PageAction),
    Slot(SlotNumber),
    Track(usize),
    Picture(usize),
    Cheat(usize),
    Choice(usize),
    /// A quick menu action.
    Quick(QuickAction),
    /// A player, by console port index (the Controllers panel).
    Player(usize),
    /// A Display panel option.
    Display(DisplayOption),
}

/// What focus knows of a shelf on this pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub key: ShelfKey,
    pub items: Vec<ItemKey>,
    /// A list read top to bottom: up and down move along it.
    pub vertical: bool,
    /// How many items the screen shows at once.
    pub visible: usize,
}

/// The focused item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub shelf: ShelfKey,
    pub item: ItemKey,
}

/// A pad or arrow-key direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// One open screen's focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusEntry {
    pub screen: Screen,
    /// `None` only while the screen has nothing to focus.
    pub target: Option<Target>,
    /// The on-screen column the focus had, for moves between shelves.
    pub column_hint: usize,
    /// Where the target stood when last seen, for rule 4.
    shelf_index: usize,
    item_index: usize,
    /// The first item each shelf shows.
    starts: Vec<(ShelfKey, usize)>,
}

impl FocusEntry {
    fn new(screen: Screen) -> Self {
        Self {
            screen,
            target: None,
            column_hint: 0,
            shelf_index: 0,
            item_index: 0,
            starts: Vec::new(),
        }
    }

    /// The first item `shelf` shows on this screen.
    #[must_use]
    pub fn start(&self, key: ShelfKey) -> usize {
        self.starts
            .iter()
            .find(|(existing, _)| *existing == key)
            .map_or(0, |(_, start)| *start)
    }

    fn set_start(&mut self, key: ShelfKey, start: usize) {
        if let Some(entry) = self
            .starts
            .iter_mut()
            .find(|(existing, _)| *existing == key)
        {
            entry.1 = start;
        } else {
            self.starts.push((key, start));
        }
    }

    /// Focuses item `item` of shelf `at` and scrolls it into view.
    fn place(&mut self, shelves: &[Shelf], at: usize, item: usize) {
        let Some(row) = shelves.get(at) else {
            return;
        };
        let Some(&key) = row.items.get(item) else {
            return;
        };
        self.target = Some(Target {
            shelf: row.key,
            item: key,
        });
        self.shelf_index = at;
        self.item_index = item;
        let start = scroll_into_view(self.start(row.key), item, row.items.len(), row.visible);
        self.set_start(row.key, start);
    }

    /// The on-screen column of the focus now.
    fn column(&self, shelves: &[Shelf]) -> usize {
        shelves.get(self.shelf_index).map_or(0, |shelf| {
            self.item_index.saturating_sub(self.start(shelf.key))
        })
    }
}

/// The shelf and item positions of `target` among `shelves`.
fn locate(shelves: &[Shelf], target: Target) -> Option<(usize, usize)> {
    let at = shelves.iter().position(|shelf| shelf.key == target.shelf)?;
    let item = shelves[at]
        .items
        .iter()
        .position(|item| *item == target.item)?;
    Some((at, item))
}

/// Rule 4: where the focus goes when its item is gone.
fn recover(
    shelves: &[Shelf],
    shelf: Option<ShelfKey>,
    shelf_index: usize,
    item_index: usize,
) -> Option<(usize, usize)> {
    if let Some(at) = shelf.and_then(|key| shelves.iter().position(|shelf| shelf.key == key))
        && let Some(last) = shelves[at].items.len().checked_sub(1)
    {
        return Some((at, item_index.min(last)));
    }
    let below = (shelf_index..shelves.len()).find(|&at| !shelves[at].items.is_empty());
    let above = || {
        (0..shelf_index.min(shelves.len()))
            .rev()
            .find(|&at| !shelves[at].items.is_empty())
    };
    below.or_else(above).map(|at| (at, 0))
}

/// The first item a shelf of `len` items, `visible` at a time, shows so
/// that item `index` is on screen with one neighbour on each side where
/// there is one, moving the window from `start` as little as possible.
#[must_use]
pub fn scroll_into_view(start: usize, index: usize, len: usize, visible: usize) -> usize {
    let visible = visible.max(1);
    if len <= visible {
        return 0;
    }
    let last_start = len - visible;
    let index = index.min(len - 1);
    // With fewer than three columns a neighbour would push the item out.
    let pad = usize::from(visible >= 3);
    let low = index.saturating_sub(pad);
    let high = (index + pad).min(len - 1);
    let mut start = start.min(last_start);
    if low < start {
        start = low;
    } else if high >= start + visible {
        start = high + 1 - visible;
    }
    start.min(last_start)
}

/// The living room's focus stack (ADR-0024 §3.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TvFocus {
    root: FocusEntry,
    above: Vec<FocusEntry>,
}

impl Default for TvFocus {
    fn default() -> Self {
        Self::new(Screen::Home)
    }
}

impl TvFocus {
    /// A stack with one screen and nothing focused yet.
    #[must_use]
    pub fn new(screen: Screen) -> Self {
        Self {
            root: FocusEntry::new(screen),
            above: Vec::new(),
        }
    }

    /// The root screen's entry: Home's, under any screen opened over it.
    #[must_use]
    pub fn root(&self) -> &FocusEntry {
        &self.root
    }

    /// The front screen's entry.
    #[must_use]
    pub fn entry(&self) -> &FocusEntry {
        self.above.last().unwrap_or(&self.root)
    }

    fn entry_mut(&mut self) -> &mut FocusEntry {
        self.above.last_mut().unwrap_or(&mut self.root)
    }

    /// The front screen.
    #[must_use]
    pub fn screen(&self) -> Screen {
        self.entry().screen
    }

    /// The focused item of the front screen.
    #[must_use]
    pub fn target(&self) -> Option<Target> {
        self.entry().target
    }

    /// How many screens are open above the root.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.above.len()
    }

    /// The screens from the root to the front.
    #[must_use]
    pub fn screens(&self) -> Vec<Screen> {
        std::iter::once(&self.root)
            .chain(&self.above)
            .map(|entry| entry.screen)
            .collect()
    }

    /// Opens a screen over the front one.
    pub fn push(&mut self, screen: Screen) {
        self.above.push(FocusEntry::new(screen));
    }

    /// Closes the front screen; the root stays. Returns the closed screen.
    /// The entry under it is validated on the next pass (rule 6).
    pub fn pop(&mut self) -> Option<Screen> {
        self.above.pop().map(|entry| entry.screen)
    }

    /// Closes every screen above the root and makes `screen` the root.
    pub fn reset(&mut self, screen: Screen) {
        self.above.clear();
        if self.root.screen != screen {
            self.root = FocusEntry::new(screen);
        }
    }

    /// Closes the front screens down to the newest `screen`, if it is open.
    pub fn close_to(&mut self, screen: Screen) {
        while self.screen() != screen && self.pop().is_some() {}
    }

    /// The first item `shelf` shows on the front screen.
    #[must_use]
    pub fn start(&self, key: ShelfKey) -> usize {
        self.entry().start(key)
    }

    /// Keeps the focus on an item that exists (rules 4 to 6), updates where
    /// it stands and keeps it in view. Call it with the front screen's
    /// shelves on every pass, before moving or drawing.
    pub fn validate(&mut self, shelves: &[Shelf]) {
        let entry = self.entry_mut();
        let found = entry.target.and_then(|target| locate(shelves, target));
        let at = found.or_else(|| {
            recover(
                shelves,
                entry.target.map(|target| target.shelf),
                entry.shelf_index,
                entry.item_index,
            )
        });
        match at {
            Some((row_index, item)) => {
                let moved = found.is_none();
                entry.place(shelves, row_index, item);
                if moved {
                    entry.column_hint = entry.column(shelves);
                }
            }
            None => entry.target = None,
        }
    }

    /// Focuses `target` if it exists among `shelves`.
    pub fn set_target(&mut self, target: Target, shelves: &[Shelf]) -> bool {
        let Some((row_index, item)) = locate(shelves, target) else {
            return false;
        };
        let entry = self.entry_mut();
        entry.place(shelves, row_index, item);
        entry.column_hint = entry.column(shelves);
        true
    }

    /// Moves the focus one step (rule 2). Returns whether it moved.
    pub fn step(&mut self, direction: Direction, shelves: &[Shelf]) -> bool {
        self.validate(shelves);
        let entry = self.entry_mut();
        if entry.target.is_none() {
            return false;
        }
        let (at, item) = (entry.shelf_index, entry.item_index);
        let Some(current) = shelves.get(at) else {
            return false;
        };
        let along = if current.vertical {
            matches!(direction, Direction::Up | Direction::Down)
        } else {
            matches!(direction, Direction::Left | Direction::Right)
        };
        let forward = matches!(direction, Direction::Down | Direction::Right);
        if along {
            let next = if forward {
                item + 1
            } else if let Some(previous) = item.checked_sub(1) {
                previous
            } else {
                return false;
            };
            if next >= current.items.len() {
                return false;
            }
            entry.place(shelves, at, next);
            entry.column_hint = entry.column(shelves);
            return true;
        }
        let next = if forward {
            (at + 1..shelves.len()).find(|&next| !shelves[next].items.is_empty())
        } else {
            (0..at).rev().find(|&next| !shelves[next].items.is_empty())
        };
        next.is_some_and(|next| land(entry, shelves, next))
    }

    /// Jumps to the next or previous shelf `wanted` accepts, keeping the
    /// column (the shoulder buttons on Home). Returns whether it moved.
    pub fn jump(
        &mut self,
        forward: bool,
        shelves: &[Shelf],
        wanted: impl Fn(ShelfKey) -> bool,
    ) -> bool {
        self.validate(shelves);
        let entry = self.entry_mut();
        if entry.target.is_none() {
            return false;
        }
        let at = entry.shelf_index;
        let usable = |next: &usize| wanted(shelves[*next].key) && !shelves[*next].items.is_empty();
        let next = if forward {
            (at + 1..shelves.len()).find(usable)
        } else {
            (0..at).rev().find(usable)
        };
        next.is_some_and(|next| land(entry, shelves, next))
    }

    /// Scrolls the focused shelf by `steps` items without moving the focus
    /// (the right stick). The next focus move brings the focus back into
    /// view.
    pub fn scroll(&mut self, shelves: &[Shelf], steps: isize) {
        let entry = self.entry_mut();
        let Some(row) = shelves.get(entry.shelf_index) else {
            return;
        };
        let last_start = row.items.len().saturating_sub(row.visible.max(1));
        let start = entry.start(row.key);
        let moved = if steps < 0 {
            start.saturating_sub(steps.unsigned_abs())
        } else {
            start.saturating_add(steps.unsigned_abs())
        };
        entry.set_start(row.key, moved.min(last_start));
    }
}

/// Lands on shelf `next` in the column nearest the hint, ties to the left.
fn land(entry: &mut FocusEntry, shelves: &[Shelf], next: usize) -> bool {
    let Some(shelf) = shelves.get(next) else {
        return false;
    };
    let Some(last) = shelf.items.len().checked_sub(1) else {
        return false;
    };
    let start = entry
        .start(shelf.key)
        .min(last.saturating_sub(shelf.visible.max(1).saturating_sub(1)));
    let item = (start + entry.column_hint).min(last);
    let hint = entry.column_hint;
    entry.place(shelves, next, item);
    // A move between shelves keeps the column it started from.
    entry.column_hint = hint;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn games(key: ShelfKey, ids: std::ops::Range<u64>, visible: usize) -> Shelf {
        Shelf {
            key,
            items: ids.map(|id| ItemKey::Game(GameId(id))).collect(),
            vertical: false,
            visible,
        }
    }

    fn home() -> Vec<Shelf> {
        vec![
            games(ShelfKey::Continue, 0..3, 5),
            games(ShelfKey::System(System::MegaDrive), 10..30, 5),
            games(ShelfKey::System(System::MasterSystem), 30..32, 5),
            games(ShelfKey::RecentlyAdded, 40..50, 5),
        ]
    }

    fn at(shelf: ShelfKey, id: u64) -> Target {
        Target {
            shelf,
            item: ItemKey::Game(GameId(id)),
        }
    }

    #[test]
    fn the_first_item_takes_the_focus_and_moves_stop_at_the_ends() {
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.validate(&shelves);
        assert_eq!(focus.target(), Some(at(ShelfKey::Continue, 0)));
        assert!(!focus.step(Direction::Left, &shelves));
        assert!(!focus.step(Direction::Up, &shelves));
        assert!(focus.step(Direction::Right, &shelves));
        assert!(focus.step(Direction::Right, &shelves));
        assert!(!focus.step(Direction::Right, &shelves));
        assert_eq!(focus.target(), Some(at(ShelfKey::Continue, 2)));
    }

    #[test]
    fn vertical_moves_keep_the_column_and_clamp_ties_to_the_left() {
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.validate(&shelves);
        focus.step(Direction::Right, &shelves);
        focus.step(Direction::Right, &shelves);
        assert!(focus.step(Direction::Down, &shelves));
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MegaDrive), 12))
        );
        // Two items only: the nearest column is the last one.
        assert!(focus.step(Direction::Down, &shelves));
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MasterSystem), 31))
        );
        // The hint survives the short shelf.
        assert!(focus.step(Direction::Down, &shelves));
        assert_eq!(focus.target(), Some(at(ShelfKey::RecentlyAdded, 42)));
    }

    #[test]
    fn scrolling_shows_a_neighbour_and_moves_as_little_as_possible() {
        assert_eq!(scroll_into_view(0, 0, 20, 5), 0);
        assert_eq!(scroll_into_view(0, 3, 20, 5), 0);
        assert_eq!(scroll_into_view(0, 4, 20, 5), 1);
        assert_eq!(scroll_into_view(1, 2, 20, 5), 1);
        assert_eq!(scroll_into_view(5, 5, 20, 5), 4);
        assert_eq!(scroll_into_view(0, 19, 20, 5), 15);
        assert_eq!(scroll_into_view(9, 0, 3, 5), 0);
        // One or two columns keep only the item itself in view.
        assert_eq!(scroll_into_view(0, 1, 20, 1), 1);
        assert_eq!(scroll_into_view(0, 2, 20, 2), 1);
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.validate(&shelves);
        focus.step(Direction::Down, &shelves);
        for _ in 0..6 {
            focus.step(Direction::Right, &shelves);
        }
        let shelf = ShelfKey::System(System::MegaDrive);
        assert_eq!(focus.target(), Some(at(shelf, 16)));
        assert_eq!(focus.start(shelf), 3);
        assert_eq!(focus.entry().column_hint, 3);
    }

    #[test]
    fn a_removed_item_gives_the_focus_to_its_index_then_the_shelf_below() {
        let mut shelves = home();
        let mut focus = TvFocus::default();
        focus.set_target(at(ShelfKey::RecentlyAdded, 45), &shelves);
        shelves[3]
            .items
            .retain(|item| *item != ItemKey::Game(GameId(45)));
        focus.validate(&shelves);
        assert_eq!(focus.target(), Some(at(ShelfKey::RecentlyAdded, 46)));
        shelves[3].items.truncate(2);
        focus.validate(&shelves);
        assert_eq!(focus.target(), Some(at(ShelfKey::RecentlyAdded, 41)));
        // The Master System shelf goes: the shelf below it takes the focus.
        focus.set_target(at(ShelfKey::System(System::MasterSystem), 31), &shelves);
        shelves.remove(2);
        focus.validate(&shelves);
        assert_eq!(focus.target(), Some(at(ShelfKey::RecentlyAdded, 40)));
        // The last shelf goes: the one above it.
        shelves.remove(2);
        focus.validate(&shelves);
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MegaDrive), 10))
        );
        focus.validate(&[]);
        assert_eq!(focus.target(), None);
    }

    #[test]
    fn closing_a_screen_returns_to_the_tile_that_opened_it() {
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.set_target(at(ShelfKey::System(System::MegaDrive), 17), &shelves);
        let start = focus.start(ShelfKey::System(System::MegaDrive));
        focus.push(Screen::Game(GameId(17)));
        assert_eq!(focus.screen(), Screen::Game(GameId(17)));
        assert_eq!(focus.target(), None);
        assert_eq!(focus.pop(), Some(Screen::Game(GameId(17))));
        assert_eq!(focus.pop(), None);
        focus.validate(&shelves);
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MegaDrive), 17))
        );
        assert_eq!(focus.start(ShelfKey::System(System::MegaDrive)), start);
    }

    #[test]
    fn shoulders_jump_between_system_shelves_only() {
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.validate(&shelves);
        assert!(focus.jump(true, &shelves, ShelfKey::is_system));
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MegaDrive), 10))
        );
        assert!(focus.jump(true, &shelves, ShelfKey::is_system));
        assert_eq!(
            focus.target(),
            Some(at(ShelfKey::System(System::MasterSystem), 30))
        );
        assert!(!focus.jump(true, &shelves, ShelfKey::is_system));
        assert!(focus.jump(false, &shelves, ShelfKey::is_system));
        assert!(!focus.jump(false, &shelves, ShelfKey::is_system));
    }

    #[test]
    fn the_right_stick_scrolls_without_moving_the_focus() {
        let shelves = home();
        let mut focus = TvFocus::default();
        focus.validate(&shelves);
        focus.step(Direction::Down, &shelves);
        focus.scroll(&shelves, 4);
        let shelf = ShelfKey::System(System::MegaDrive);
        assert_eq!(focus.start(shelf), 4);
        assert_eq!(focus.target(), Some(at(shelf, 10)));
        focus.scroll(&shelves, 99);
        assert_eq!(focus.start(shelf), 15);
        focus.scroll(&shelves, -99);
        assert_eq!(focus.start(shelf), 0);
    }

    #[test]
    fn vertical_lists_move_with_up_and_down() {
        let list = vec![Shelf {
            key: ShelfKey::Choices,
            items: (0..4).map(ItemKey::Choice).collect(),
            vertical: true,
            visible: 3,
        }];
        let mut focus = TvFocus::new(Screen::Recovery);
        focus.validate(&list);
        assert!(!focus.step(Direction::Right, &list));
        assert!(focus.step(Direction::Down, &list));
        assert!(focus.step(Direction::Down, &list));
        assert!(focus.step(Direction::Down, &list));
        assert!(!focus.step(Direction::Down, &list));
        assert_eq!(
            focus.target(),
            Some(Target {
                shelf: ShelfKey::Choices,
                item: ItemKey::Choice(3)
            })
        );
        assert_eq!(focus.start(ShelfKey::Choices), 1);
        focus.reset(Screen::Home);
        assert_eq!(focus.screens(), [Screen::Home]);
    }
}
