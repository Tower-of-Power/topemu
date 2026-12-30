<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0067 — Keypads and keyboards as guest input

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation. See the 2026-12-26 note on K7.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3341; the gaps coleco 6, intv 6, ngage 7, odyssey2 4, pippin K6 and
  dc G12 in `docs/research/<system>/plan.md`;
  [ADR-0065](0065-controls-pointers-and-vibration.md) (the sibling of this
  record; §9 draws the line), [ADR-0064](0064-family-declaration.md) §2.7 (the
  proposed shape), [ADR-0066](0066-content-identity-and-media-list.md) §2.7
  (what follows a medium, an entry or a locator),
  [ADR-0024](0024-living-room.md) (controllers in the interface),
  [ADR-0042](0042-movie-container.md) §2.6 (movie log); #3316 (screen overlay)
- Amends: [ADR-0040](0040-multi-machine-bench.md) §2.6 (how the first host
  player's keyboard is shared); decision D10 of the
  [ColecoVision plan](../research/coleco/plan.md) and the desktop surface of the
  [Intellivision plan](../research/intv/plan.md) (card pictures, C6)

Code references are repository-relative and were read at `7d3e86674`. Nothing
here was compiled or run: every signature, size and cost is **UNVERIFIED** until
its step lands. `api/` abbreviates `crates/top-host-api/src/`, `rt/`
abbreviates `crates/top-runtime/src/`, `session/` abbreviates
`crates/top-session/src/` and `desktop/` abbreviates `apps/top-app/src/desktop/`.

## Context

*A player starts a ColecoVision game. The title screen asks for a skill level, 1
to 8, on the keypad. The session already takes the key: it accepts `AtariKeypad`
(`session/coleco/input.rs`). Nothing on the desktop can send it. To add that, the
family would write a panel, a set of bindings, a runtime command and its routes,
an option for the card, and a rule for the host's keyboard. The Odyssey² wrote
all of that in 34 places for 49 keys (ADR-0064 §2.7). The Intellivision would
then write it again.*

### What exists: events

| Tag | Event | Used by | Form |
| --- | --- | --- | --- |
| 2 | `Ps2Byte` | PS/2 keyboard on the Mega Drive | One byte of the wire |
| 3 | `TenKey { port, rows }` | Mega Anser Ten Key Pad | All keys |
| 7 | `SaturnKey { port, code, down }` | Saturn keyboard on the Mega Drive | One transition |
| 8 | `XbandKey { port, scan }` | XBAND keyboard, Mega Drive and SNES | One make or break sequence |
| 12 | `ScKeyboard { rows: [u16; 7], reset }` | SC-3000; borrowed by the Odyssey² | All keys |
| 16 | `AtariKeypad { port, rows: [u8; 4] }` | Atari 2600 and 7800 keypads, Jaguar; accepted by ColecoVision and Intellivision | All keys |
| 18, 19 | `AtariCompuMateKey`, `AtariCompuMateModifiers` | Atari 2600 CompuMate | One transition; two levels |
| 21 | `NeoGeoMahjong { rows }` | Mahjong panel | All keys |
| 33 | `Atari5200`: the field `keys: u16` | Atari 5200 | All keys, with the stick |
| 34 | `Atari8Bit`: `Key`, `Console` | Atari XEGS | One transition |
| 38 | `JagTapKeypad { port, socket, rows }` | Jaguar Team Tap | All keys |

Twelve events, and no two of them alike. Only 38 names a nested place.

### What exists: the host side

- **The panel** (`crates/top-ui/src/keypad.rs`) is one window with three kinds:
  Atari 5200, Jaguar, Odyssey². Rows, marks, key size and place are `match` arms.
  It takes the mouse, and the controllers when it was opened from the quick menu.
- **The path from the panel to the machine** is one runtime command per family:
  `A5200Keypad`, `JagKeypad`, `Odyssey2Keyboard(u64)`
  (`desktop/a5200.rs`, `keys_command`). The latch joins these keys with the keys
  of the host, and only the resulting event is recorded.
- **The host's keyboard** has two capture modes in
  `crates/top-platform-sdl/src/controls.rs` (`capture_key`). In the first
  (SC-3000, Odyssey²) Escape leaves, and function keys and every chord with
  Ctrl, Alt or the system key stay with the desktop (`sc_reserved_usage`,
  `rt/input.rs`). In the second (Mega Drive and XBAND keyboards, CompuMate) every
  key goes to the guest, and Ctrl+Alt+Escape leaves. Which mode a game has is a
  list of families in `desktop/controls.rs` (`sc_capture`, `md_keyboard`).
- **The Odyssey² has a third rule**: its ten digits always reach the console,
  because every cartridge starts by asking for one (`rt/input/odyssey2.rs`).
- **The bench** gives the host keyboard to every running seat that the first
  host player drives (`rt/bench/input.rs`, `poll`).
- **Card names** exist for the Atari 5200 only, as text in a table keyed by
  SHA-1 (`crates/top-cart/src/a5200/fact_table.tsv`). **Card pictures** are a PNG
  that the player chooses, stored for each game under three different option
  names (`desktop/a5200.rs`, `overlay_key`).

### What several keys do

Four machines on main already answer this inside the guest, each in its own way:

| Machine | Several keys down | Where |
| --- | --- | --- |
| ColecoVision | The codes are ANDed, so some pairs read as a third key | `crates/top-coleco/src/controller.rs`, quirk 2 |
| Intellivision | The patterns of keys, disc and buttons are ORed | `crates/top-intv/src/controller.rs`, plan D11 |
| Odyssey² | A priority encoder reports the highest column of the row (U-4193) | `crates/top-odyssey2/src/lib.rs`, quirk 2 |
| Atari XEGS | A search through closed contacts finds the phantom keys | `crates/top-a8/src/keyboard.rs`, `KeyboardMatrix::scan` |

## Decision

A device declares its keys as constant data. One event carries the set of keys
that are down on one device. The runtime and the desktop build the panel, the
bindings, the host-keyboard rule and the card from the declaration. They have no
branch for a family.

### 1. What a device declares

```rust
// top-host-api, module `keys`, beside `controls`
pub struct DeviceKeys {
    /// Stable name in settings. The same as the device's `DeviceControls::key`
    /// when it has both.
    pub key: &'static str,
    pub size: KeySize,
    /// The panel, row by row.
    pub rows: &'static [&'static [Cap]],
    /// Every key once. Modifiers come first (N5).
    pub keys: &'static [KeySpec],
    /// Characters for layout by character (§4.4). Empty: by position only.
    pub characters: &'static [Stroke],
    /// The hardware sends keys one after the other, not as levels (§2, N4).
    pub serial: bool,
    /// Fields that a short press lasts at least: 1 or more.
    pub tap: u8,
}

pub enum KeySize { Pad, Wide }

pub enum Cap {
    /// `width` in quarters of a normal key.
    Key { mark: &'static str, code: u8, width: u8 },
    Gap { width: u8 },
}

pub struct KeySpec {
    /// Never changes meaning: movies hold it.
    pub code: u8,
    /// Stable name in settings, unique in the device, never all digits:
    /// "digit-1", "star", "reset".
    pub key: &'static str,
    /// English name: "Y / YES". The page looks for a translation first.
    pub label: &'static str,
    /// Default host keys by position, as USB keyboard usages; 0 is none.
    /// The second serves a second keypad (§4.3).
    pub usage: [u16; 2],
    /// A pad button to use as a default as well. Usually `Hint::None`.
    pub hint: Hint,
    /// Games ask for this key in play. It works without typing mode (§4.1).
    pub quick: bool,
    /// Shift, Control, Function: a click on the panel holds it for one key.
    pub modifier: bool,
}

pub struct Stroke { pub character: char, pub code: u8, pub with: Option<u8> }

pub trait PortSet {
    // existing methods and those of ADR-0065 unchanged, and:
    /// The keys of the device now at `path`.
    fn keys(&self, _path: DevicePath) -> Option<&'static DeviceKeys> { None }
    /// The keys the machine holds down now for that device.
    fn key_state(&self, _path: DevicePath) -> Option<KeySet> { None }
}
```

- K1. A declaration is constant data. For one device, a `code` and a `key` never
  change meaning. A new key takes a new code.
- K2. **A code is one contact or one line, not one mark.** Y and YES are two caps
  with one code, and one `KeySpec` with the label "Y / YES".
- K3. **A key that is not in the matrix is a key like the others.** RESET of the
  Odyssey² has a code, and the machine sends that code to its reset line. The
  declaration has no field for this, because nothing outside the machine would
  read it.
- K4. A keyboard on the machine's own case is at `DevicePath::CONSOLE`. Keypads
  on two controllers are two paths, each with its own declaration, its own held
  keys and its own settings.
- K5. A device that also has a stick has a `DeviceControls` at the same path. The
  two do not know each other.
- K6. The answer of `keys` may depend on the model that is running. The codes and
  names of shared keys stay the same between models.
- K7. **A check of one declaration**, in `top-host-api`, refuses: a cap with an
  undeclared code; a key without a cap; a code or a name twice; a name that is all
  digits or one of the words of §7; a stroke with an undeclared code; and one host
  key as the default of two keys. A test runs it over every declaration.
  *Added 2026-12-24, with step 3:* the check on main also refuses a `tap` of 0
  fields; a cap or a gap of width 0; a `hint` other than `Hint::None` or a pad
  button up to 15; a modifier after an ordinary key; a stroke held with a key that
  is not a modifier; and two strokes for one character.
  *Added 2026-12-26, with #4524:* a quick key other than a modifier can
  also carry `Hint::StartKey` or `Hint::Starts(0..=15)`. See the note on
  start keys in [ADR-0065](0065-controls-pointers-and-vibration.md) §11.
- K8. **A check against the desktop's defaults** refuses a quick key whose default
  is also a default shortcut or a default pad key of the same system. It is a test
  in `apps/top-app`, the lowest crate that sees both tables: the shortcuts are in
  `top-ui` (`Hotkeys`, `crates/top-ui/src/shell.rs`), the pad defaults in
  `top-runtime` (`rt/input.rs`), and neither crate depends on the other. The number
  row is free today: the state slots are on F1 to F4, and no default shortcut in
  play uses a digit. So nothing has to give way.
- K9. **The declaration is there without a session.** The mapping page for all
  games is open while no game runs, and `PortSet::keys` cannot be asked then. The
  `PortDecl` that `FamilyRuntime::ports` returns (ADR-0064 §2.5) carries, for each
  device a port takes, a `&'static DeviceKeys` beside its `&'static
  DeviceControls`. `CONSOLE` has an entry too. Both are the session's own
  constants, by reference. A test starts each device and compares this with the
  answer of the session's `PortSet::keys`. ADR-0064 names `PortDecl` and does not
  write its fields; whoever adds the type adds this
  field.

*Changes from the shape in ADR-0064 §2.7, and why:*

| Change | Reason |
| --- | --- |
| `KeySpec::key` is new | A settings key with a number could meet an old action number, which ADR-0065 §11 forbids. `input.jag-keypad.0.16` exists today |
| `Cap` replaces the pair of mark and code | The Odyssey² panel has a hole, and a computer keyboard has wide keys. Pairs can show neither |
| `usage` has two places | Two keypads on one keyboard: the Jaguar does this today with the number row and the numeric keypad |
| `quick` is new | It turns the Odyssey² digits from family code into data, and tells the controller picker which keys to offer (§5.3) |
| `characters`, `modifier`, `serial`, `tap`, `hint` are new | Layout by character, one-handed Shift, keyboards that send a stream, the four fields a 5200 tap lasts today, and the Jaguar's 4, 6 and 9 on the shoulders |

### 2. The event

```rust
/// Wire tag 44: path, then the set.
HostEventKind::Keys { path: DevicePath, down: KeySet }

/// Bit `code % 64` of word `code / 64`.
pub struct KeySet(pub [u64; 4]);
```

Wire fields in order: `port: u32`, `sockets: [u8; 3]`, `down: [u64; 4]`: 39 bytes
after the tag. The guardian assigned 44 to this ADR.

- N1. **One event is the whole set of keys that are down on one device.** Levels
  are set, so the same event twice changes nothing.
- N2. The session checks before it touches anything. A path without keys is
  `Unsupported`. An undeclared code is `Refused`. A time after the cut is
  `Refused`, as for `Device` (ADR-0065 R2).
- N3. **It is sent on change**, with the rules of ADR-0065 R3: at most one per
  device and field, stamped with the cut; one after each load; after `Full` or
  `Refused` the latch sends again in the next field. An accepted event is
  recorded, and playback refuses live ones. The machine holds the set as saved
  state (R4 there), and `key_state` answers from it.
- N4. **Order inside a field.** A set has no order. For a matrix that is right:
  the guest scans levels. A `serial` device sends a stream, and there "ab" and
  "ba" differ. For it the latch puts at most one transition in each field and
  keeps the rest in host order. That is what the Mega Drive and SNES keyboards
  do today (`rt/driver.rs`, `keyboard_capacity`, ends in `.min(1)`). It allows 30
  key presses per second at 60 fields.
- N5. The session of a serial device makes the stream from the difference between
  the held set and the new one: releases first, then presses, each in the order
  of `DeviceKeys::keys`. More than one difference comes only after a load or a
  loss of focus. Modifiers stand first in the table, so that Shift comes before
  its letter. If the whole difference does not fit in the device's queue, the
  answer is `Full` and nothing changes.
- N6. Repeat is made by the guest: by its keyboard hardware or its software. Host
  repeats are dropped.
- N7. A device born after this ADR takes its keys only from `Keys`. It has one
  door, as ADR-0065 E3 says for controls.

**Limits.** 256 codes and three nested sockets. A code is one byte, so no
declaration can pass the limit, and a family can use the codes of its hardware:
ADB uses 0 to 127, the Saturn table on main reaches `$8D`, and USB usages reach
`$E7`. Two words would have needed a second numbering for the last two. A device
with more than 256 keys gets a new tag.

**Older builds.** A build without tag 44 refuses the whole movie with
`WireError::UnknownTag(44)`. It does not skip the event, since the rest would play
to another state. Movies without the event are not affected.

*Why the set and not one event per key:* a chord would be several events, and a
queue that fills between them leaves half a chord. A lost release would leave a
key down for ever; with sets the next event corrects it.

### 3. Who resolves several keys

**The machine.** The event carries what the player holds, and nothing else.

- G1. The runtime does not limit, add or drop keys because of a matrix. The
  session gives the full set to the machine, and the read of the port gives what
  the wiring gives.
- G2. Where the hardware's answer is not known, the family files an unknown and
  chooses in its own crate. The movie stays right when the choice changes,
  because it holds the keys and not the ghosts.

I found no reason against this. The four answers in the context table are four
different rules, and the Intellivision one mixes keys with the disc. A host rule
could not see the disc.

The host's own keyboard can also lose or invent keys when three are down. Nothing
here can repair that. The panel and a controller do not have the limit.

### 4. The host's keyboard

The host keyboard belongs to the first host player, as today. It is in one of two
modes.

#### 4.1 Play mode, the default

- H1. The shortcuts, the pad bindings and the **quick** keys work together. Other
  keys of a guest keyboard are reached from the panel or in typing mode.
- H2. A device whose keys are all quick (every keypad here) never needs typing
  mode, and the desktop does not offer it.
- H3. If the player binds a quick key to a shortcut's key, the page reports the
  conflict as it does for pads, and the shortcut wins.

#### 4.2 Typing mode

- H4. It exists when the game has a device with a key that is not quick. The
  player **gives** the keyboard from the menu bar, the command palette, the quick
  menu or a button on the panel. There is also a shortcut, *Type in the game*,
  without a default key. With two keyboards, each of these lists both.
- H5. **One path has the keyboard.** While it does, pad bindings on the keyboard
  and quick keys of other devices are silent. Controllers work as before.
- H6. **What goes to the guest: a host key that is bound to a key of this
  device. Everything else stays with the desktop.** So the function keys still
  save and load on an Odyssey², which has none, and go to a Dreamcast keyboard,
  which has them. A chord with Ctrl or Alt stays with the desktop unless that
  modifier is itself bound to a guest key. This replaces `sc_reserved_usage` and
  the list of families.
- H7. Never given, whatever is bound: the system key (Command or Windows) and its
  chords, the media keys, and the exit chord. A guest key with that name gets
  another default. A controller's Guide button always opens the quick menu.
- H8. **Taking it back: Ctrl+Alt+Escape, always.** Plain Escape does it too when
  the device has no key bound to Escape. The menu, the palette and the panel's
  button do it as well. The Escape that leaves is not sent to the guest. On macOS
  the chord is Control+Option+Escape; Command+Option+Escape belongs to the system.
  The menu, the palette, the panel's button and the controller's Guide button never
  depend on the chord.
- H9. The mode ends when the window loses focus, the game closes or the device is
  unplugged. A dialog, a text field or an open menu suspends it, and it returns
  after. In each case all keys are released first. A pause also releases them;
  on resume the held keys are read again.
- H10. While it is on, the status line says which device has the keyboard and how
  to leave: the chord, and one way that does not depend on it, such as the menu.
- H11. An option per device, *Type when the game starts*, is off by default. It is
  for machines that are only a keyboard.

#### 4.3 Two keypads on one keyboard

The runtime lists the devices with quick keys that the host keyboard plays, in
the order of host player, seat and path. With one device in the list, both
columns of `usage` press its keys. With two, the first takes column 0 and the
second takes column 1: in practice the number row and the numeric keypad. A third
has no default keys. A binding that the player made replaces both defaults of
that key and does not depend on the list.

#### 4.4 By position and by character

- H12. **By position is the default.** The physical key decides, whatever the
  host's layout prints on it. It is right for games, for keypads, and for keys
  held together.
- H13. **By character** is a choice for a device with `characters`. When a key
  goes down, the character that the host made from it selects a stroke: a guest
  key, perhaps with one modifier. The choice lasts until that physical key is
  released, even if Shift is released before.
- H14. While a stroke is held, it decides the guest's modifiers, and the last
  stroke wins. The host's Shift is not passed along. On a guest where `"` is
  Shift+2 and on a host where it is another key, the player gets `"`.
- H15. A key without a character (arrows, Enter, function keys, a dead key) or
  with one that the table lacks goes by position.
- H16. A change of layout, of a binding or of an option acts at the next field.
  Nothing restarts the game. Held keys are released first.

None of this is recorded. The movie holds the guest keys.

### 5. The panel

One window for every `DeviceKeys`, from the declaration alone.

- P1. `rows` give the caps, `size` gives the key size and the place that `Pad` and
  `Wide` have today. A Wide panel shrinks to fit the window. If a key would become
  smaller than the design's touch target, the panel scrolls sideways instead.
- P2. The mark is drawn as declared. A key with one cap may have a translation in
  the family's `.ftl` file, `key-<device key>-<key>`; "Start" of the Atari 5200 is
  translated today and stays so. The translated label is also the text for a
  screen reader.
- P3. A row at the top selects the device when there are several: "Player 1",
  "Player 2", and the seat on the bench. Changing it releases the keys.
- P4. The panel shows the keys that are down, whatever pressed them, from
  `key_state`. A player sees that a key arrived, and sees a movie type.
- P5. The game keeps running and the host keyboard keeps its mode.

#### 5.1 Mouse

A key is down while the button is down. A click shorter than a field lasts `tap`
fields. A click on a modifier holds it until the next key was pressed and
released; a second click releases it.

#### 5.2 Touch

Each finger holds its own key, so two keys can be held. Whether the interface
toolkit reports two fingers to two buttons is **UNVERIFIED**. If it does not, the
panel reads the touch events itself.

#### 5.3 Controller

Two ways, both without a keyboard:

- **The panel from the quick menu**, as today: the direction pad moves, the south
  button presses, east or Guide closes. New: the key is down as long as the
  button is. A Pad panel closes when the button is released, as today it closes
  on the press; a Wide panel stays open for the next key.
- **The key picker**, for a key in the middle of play. The player holds one
  button. A small copy of the quick keys appears at that player's side of the
  screen, without a window. The direction pad or left stick moves, the south
  button presses, and letting go closes it. While it is open, that controller's
  other controls are neutral for the guest. The other player keeps playing, and
  can open their own picker.

The picker's button is a binding of the device. Its default is R3 when no control
of that player is on it, and otherwise none. Any key can also be bound to one
controller button on the mapping page, and `hint` gives such defaults where the
hardware suggests them.

#### 5.4 What step 4a leaves

*Added 2026-12-24, with step 4a:* the window reads a list of devices with their
`DeviceKeys` and knows no family. Four rules above need a device that answers
`PortSet::keys`, and none of the three panels of today does. They come with the
wiring from `FamilyRuntime::ports()` (ADR-0065) to the window:

- The keys that are down, from `key_state` (P4).
- A key held by the controller for as long as the button is, and a Wide panel that
  stays open (§5.3). Until then every panel closes on the press. Only a modifier
  leaves it open, because it waits for the next key.
- `Command::PanelKeys` in place of the three old commands.
- Two fingers on two keys (§5.2). The interface toolkit joins all touches into one
  pointer, so the panel has to read the touch events itself.

### 6. The printed card of a game

A card has names and a picture. They have different owners.

| | Names of keys | Picture |
| --- | --- | --- |
| What it is | A fact about the title: "1 = Fire", in the words of its manual | A file of the player |
| Who gives it | A table in the family's crate, each row with its source | The player chooses a PNG |
| Follows | **The hash of one medium**, as covers and cheats do (ADR-0066 §2.7) | **The key of the entry**, as settings do |
| Two copies of one file | Same names | Same picture |
| In a state, a movie or a key | Never | Never |

- C1. Names reach the desktop through one new method of `FamilyRuntime` with an
  empty default. They are keyed by `KeySpec::key`, for one device key and
  optionally one port, since a game can give each player another card:

  ```rust
  fn key_names(&self, _content: &ContentId) -> Vec<KeyNames> { Vec::new() }
  pub struct KeyNames {
      pub device: &'static str,
      pub port: Option<u32>,
      pub names: &'static [(&'static str, &'static str)],
  }
  ```

  The Atari 5200 table keeps its format, with marks, until that family moves.
- C1a. **What a row may hold.** It is keyed by the hash of the medium and has no
  title of a game. Its source is cited by the name of the document. A name is at
  most what is printed on the card. The Atari 5200 table is older than this rule:
  it is keyed and sourced this way, but it has a title column for its other facts.
  No new table copies that column.
- C2. Names are shown under the mark, on the panel, in the picker and beside the
  key on the page of that game. They are not translated, as today.
- C3. The picture is the option `card.<device key>`, or `card.<device key>.<port>`
  for one port, in the options of the game. The value is a path. The limits of
  today stay: PNG, 16 MiB, 4096 pixels a side. A message about a bad file does not
  show the path.
- C4. The three old option names are read when the new one is absent. They are not
  rewritten, so an older build still finds them. A new choice writes the new name.
- C5. The picture stands above the keys, as today. The player can choose **Keys on
  the picture**, which suits an Intellivision or ColecoVision card that slides over
  the keys: the caps become outlines on it. Four insets, as fractions of the
  picture, say where the key area is. They are stored in `card.<device key>.area`.
  A key on the picture takes clicks on 24 points or more a side. A picture so wide
  or so tall that it has no room for such keys stays above them, and a key area that
  the insets make too small is drawn at the smallest size that has room.
- C6. TopEmu ships no picture and no scan of a card. The lines of the ColecoVision
  and Intellivision plans that send card pictures through ADR-0043 are replaced by
  C3, and each plan has a dated note: a content overlay changes what
  the machine boots, and a card does not.

**The seam with #3316.** That issue is a picture over the *machine's* image: part
of the final presentation, one per entry, with position, size and opacity. A card
is a picture under the *panel's* keys. They share two pieces of code: the reader
of a picture file with its limits, and a rectangle in fractions. Whichever lands
first puts them where the other can use them. They share no setting, and neither
draws the other. A built-in entry's default screen overlay (ADR-0066 L5) belongs
to #3316 and not to the card.

### 7. Settings

```text
input.<device key>.<port>[-<socket>...].<key>       a Control, as JSON
input.<device key>.console.<key>
input.<device key>.<place>.layout                   "position" or "character"
input.<device key>.<place>.typing                   "start" or "menu"
input.<device key>.<place>.picker                   a Control, as JSON
card.<device key>[.<port>][.area]                   in the options of a game
```

This is the pattern of ADR-0065 §11: global or for one game, unknown names
skipped, the reader widened past port 1. `layout`, `typing` and `picker` join
`vibration` as words that no key or control may use. A `Control` is a host key or
a controller button, as today. The page has one section per device: the panel at
the top, where a click on a cap starts the capture for that key, and a list below
for a screen reader and for search.

### 8. The bench

ADR-0040 §2.6 changes as follows.

- B1. The host keyboard belongs to host player 1, and **follows that player's
  routes**, as today. In typing mode every running seat that this player drives
  and that has a keyboard gets the keys, each through its own declaration. Two
  copies of one game under one player can be compared while both are typed on.
- B2. When those seats are different machines, the player chooses one seat or all
  when giving the keyboard. The choice is a host setting of the session. It is not
  a bench event, because the movie holds the accepted `Keys` of each seat.
- B3. **Two host players, one keyboard.** In play mode the list of §4.3 covers the
  bench. Player 1 on a ColecoVision has the number row, and player 2 on an
  Intellivision has the numeric keypad. Seats that mirror each other for one
  player count as one device. This is the only case where a key of the host
  keyboard acts for host player 2.
- B4. Player 2 also has the picker on their own controller, and the panel's device
  row. Typing mode belongs to player 1 only. The other player's quick keys on the
  keyboard are silent while it is on (H5).
- B5. A held seat accepts nothing. It keeps the set it had, and gets the present
  one when it runs again. A seat that a route change takes away gets an empty set,
  held or not; H3 of ADR-0040 already lets that release through.
- B6. For a serial device, each seat has its own queue. A slow seat does not delay
  a fast one.

### 9. What happens to each old event and command

All tags keep decoding, and **every session keeps accepting the events that it
accepts today, with the same result**. A frozen event gets no new user.

| Event | Decision | When it moves |
| --- | --- | --- |
| `Ps2Byte` (2) | Frozen, stays | Never: it is the wire of a homebrew adapter |
| `TenKey` (3) | Frozen, stays | On request; it would gain the panel |
| `SaturnKey` (7) | Frozen, stays for the Mega Drive | On request. The Saturn's own keyboard is a new device and uses `Keys` |
| `XbandKey` (8) | Frozen, stays | On request |
| `ScKeyboard` (12) | Frozen. The SC-3000 sender moves; the Odyssey² stops borrowing it | Odyssey² in step 10, SC-3000 in step 11 |
| `AtariKeypad` (16) | Frozen | Jaguar in step 12. ColecoVision and Intellivision accept both from step 2. Atari 2600 and 7800 on request |
| `AtariCompuMateKey`, `…Modifiers` (18, 19) | Frozen, stay | On request |
| `NeoGeoMahjong` (21) | Frozen, stays | On request; it would gain the panel |
| `Atari5200` (33), its `keys` | Frozen | Done with the family's move to `Device` (ADR-0065 step 10) |
| `Atari8Bit` (34), its keys | Frozen, stay | When the XEGS gets a desktop entry |
| `JagTapKeypad` (38) | Frozen | Jaguar in step 12 |
| `SaturnLeds` (9) | Stays | It is not a key: it tells the keyboard its lock lights |

| Command | Decision |
| --- | --- |
| `Odyssey2Keyboard`, `JagKeypad`, `A5200Keypad` | Replaced by `PanelKeys { path, down: KeySet }`. Each is deleted when its family moves; `A5200Keypad` is gone |

A command is what the panel tells the latch. It is not in a movie, so deleting one
breaks nothing. `PanelKeys` has the same place in the movie door as the three
(`Door::Open`, `rt/movie/deck.rs`).

*Moving a sender is safe when the machine's state is the same for both events.* A
session that accepts both writes one set of held keys. The last event wins, and a
test compares the two.

### 10. The systems, written out

Codes are decimal unless they have a `$`. "Digits" have the number row and the
numeric keypad as defaults. `*` is `[` and the numeric `*`; `#` is `]` and the
numeric Enter (numeric `+` collides with Volume up).

**ColecoVision** (`crates/top-coleco/src/controller.rs`)

| Path | Keys |
| --- | --- |
| Ports 0 and 1: `coleco-hand` or `coleco-super-action` | Codes 0 to 9 the digits, 10 `*`, 11 `#`. Pad, all quick, levels, tap 2 |
| Port 0: `coleco-roller` | The same table, for the hand controller in its first cradle. Port 1 is then a `coleco-hand` |
| Port 0: Expansion Module #2 | None. The controller in port 1 keeps its own |

The three devices have their own keys in settings and share one table. Purple and
blue are ADR-0065, though they use the keypad's lines. The session gives the set
to the unit, which ANDs the codes. *Still lacks:* a desktop entry. Its firmware's
own scan rate is not measured, so tap 2 is a guess.

**Intellivision** (`crates/top-intv/src/controller.rs`)

| Path | Keys |
| --- | --- |
| Ports 0 and 1: `intv-hand` | Codes in the order of `Key`: 0 to 8 for 1 to 9, 9 Clear, 10 for 0, 11 Enter; names `digit-0` to `digit-9`, `clear` and `enter`. Clear is `[` and the numeric `*`; Enter is `]` and the numeric Enter. Pad, all quick, levels, tap 2 |
| The ECS keyboards (H4) | Each a device of its own, Wide, not quick, when that part exists |

The disc and the action buttons are ADR-0065. The conflicts between disc and keys
are in the port value (D11). Both controllers are wired to the console, so the
numeric keypad plays the second by default (§4.3, Q2). Declared in
`crates/top-session/src/intv/keys.rs`. How often the Executive reads the keypad is
not measured, so tap 2 is a guess. The host's keys, the panel with the player's
card (C3 to C5) and the page all serve both keypads.

**N-Gage** (no crate for its keys yet)

| Path | Keys |
| --- | --- |
| `CONSOLE`: `ngage-keypad` | Codes 0 to 9 the digits, 10 `*`, 11 `#`, 12 and 13 the left and right soft keys, by default `;` and `'`. Pad, all quick, levels, tap 2 |

The meaning of a soft key is a word on the screen, so it is a key and not a
control. The direction pad, and keys with a fixed function such as call and menu,
are ADR-0065. Games use some digits as fire buttons, so those get a `hint`; I
recall 5 and 7, which is **UNVERIFIED**. The scan codes for each model are U-5305.
The family translates codes to them, and they are not the codes of this table.

**Odyssey²** (`crates/top-odyssey2/src/controls.rs`)

| Path | Keys |
| --- | --- |
| `CONSOLE`: `odyssey2-keyboard` | 46 matrix codes, row × 8 + column, as `Key` has them; 48 is RESET. 49 caps: Y and YES are 44, N and NO are 45. Wide; the ten digits are quick; levels; tap 1 |

This is today's behaviour as data: the digits always arrive, the rest in typing
mode, Escape leaves. The joysticks stay as they are until the family moves to
`Device`. The old saved keys `input.odyssey2-keyboard.0.<number>` are read when
the new ones are absent.

**Pippin** (`top-adb` does not exist yet)

| Path | Keys |
| --- | --- |
| Port 0 or 1, and sockets for a chain: `adb-keyboard` | The hardware's 7-bit codes, 0 to 127. Wide, none quick, **serial** |

The part consumes the set: it queues the transitions and answers the bus with them.
From memory of Apple's *Guide to the Macintosh Family Hardware*, one answer holds
two transitions of seven code bits and a release bit; the ticket B-14 must check
it (**UNVERIFIED**). The guest's Command key cannot be the host's (H7): its
default is the left Alt key, and Option is the right Alt key. Caps Lock on some
models stays down mechanically. If B-14 models one, it adds a `latching` field to
`KeySpec`; this ADR does not add it without a user.

**Dreamcast** (`crates/top-maple`; function 6 is the keyboard)

| Path | Keys |
| --- | --- |
| Ports 0 to 3: `dc-keyboard` | USB usages, `$04` to `$E7`, modifiers `$E0` to `$E7`. Wide, none quick, levels |

The device reports the modifiers as bits and a short list of the other keys that
are down. I recall six places, and an error code in all of them when more are down
(**UNVERIFIED**; MPL-09 reads the specification). That limit is the machine's
answer (§3), so the event still carries all keys. The system keys `$E3` and `$E7`
have no host default. The regional layouts are declarations of their own with the
same codes, selected by the option that selects the keyboard.

**The existing ones**

| System | Declaration when it moves | What the player gains |
| --- | --- | --- |
| Jaguar | `jag-keypad`: codes 0 to 11 in the order `1 2 3 4 5 6 7 8 9 * 0 #`, Pad, quick, `hint` L, R and X on 4, 6 and 9. Team Tap: sockets of the path | Panel and card for the pads behind a tap, which have none today; the picker |
| Atari 5200 | `a5200-keypad`: codes 0 to 14 as `a5200::Key`, with Start 3, Pause 7, Reset 11. Pad, quick, tap 4 | Done: bindable keys, and with several keypads the number row plays the first and the numeric keypad the second (§4.3). Before, they were fixed and only jack 1 had them. Left: the picker for four players |
| Saturn (its own console) | `saturn-keyboard`: the codes of `api/keyboard.rs`, Wide, serial. A new device, so `Keys` from the start | A keyboard at all |
| Saturn keyboard on the Mega Drive | The same table | The panel; layout by character. On request |
| SC-3000 | `sc-keyboard`: row × 16 + bit, and `$70` for RESET, as the saved bindings have them. Wide, levels, none quick | The panel: today it has none. Layout by character |
| XBAND | `xband-keyboard`: the same codes as the Saturn table, serial; the session makes the Set 2 bytes, as the runtime does today | The panel. On request |

The 5200's Start is its keypad's, so its default pad button is the `hint` Start.

A Mega Drive with two keyboards sends each key to both today. With this rule one
path types at a time (H5). That is one more reason to leave those devices alone
until someone asks.

**Systems not listed.** Others have a keypad or an optional keyboard: FM Towns
Marty, CD-i, CD32 and more. Each declares its device by this record when its family
reaches it, and needs no amendment here.

### 11. Order of work

Each step is one pull request. "Turn" means that it touches the shared desktop or
runtime files and asks the guardian first.

| # | Content | Turn | Proof |
| --- | --- | --- | --- |
| 1 | Module `keys`, `KeySet`, tag 44, the two `PortSet` methods with defaults, the check of K7. Needs step 1 of ADR-0065 for `DevicePath` | No | A golden row for 44; the older golden rows unchanged; every existing session answers `Unsupported`; tests of K7 with a bad table for each rule |
| 2 | ColecoVision and Intellivision: declarations; the sessions accept `Keys` beside `AtariKeypad`. **Whoever takes this step tells the guardian first**: the threads of both families work in these files, and the guardian places the step with them. They write their declarations to the table of §10 | No, but see left | For each key and each pair of keys, both events give the same state hash. A state saved with a key down answers `key_state` after a load |
| 3 | The shared latch for keys: host keys, panel, taps, serial order, two columns; `Command::PanelKeys`. Needs step 3 of ADR-0065 | Yes: `rt/input.rs`, the command's routes | Tests with three test devices (Pad, Wide, serial); the latched events of every existing layout unchanged |
| 4a | The panel from a declaration. The three existing panels become tables drawn by it, still send their old commands and gain nothing | Yes: `keypad.rs`, `desktop/a5200.rs`, `crates/top-ui/src/shell.rs` | The three panels pixel-equal; every key of every declaration is offered; interface tests by mouse and controller |
| 4b | The picture options of C3 to C5, with **Keys on the picture** | Yes: `keypad.rs`, `desktop/a5200.rs` | The old option names show the same picture; a panel without a picture is pixel-equal; the insets read back |
| 5 | Mapping page and settings for declared keys, from the `DeviceKeys` reference in `PortDecl` (K9), so that the page works with no game running. With or after step 5 of ADR-0064, which owns the same page | Yes: `desktop/input_profiles.rs`, `controls.rs` | A stored file reads back; an older build keeps its other bindings; pages of existing systems pixel-equal; the page opens without a session; `PortDecl` and `PortSet::keys` agree for every device; the test of K8 |
| 6 | One rule for the host keyboard (§4.2). The two capture modes and the family lists are deleted; the old devices enter the same rule by a table of their keys | Yes: `crates/top-platform-sdl`, `shell.rs`, `desktop/controls.rs` | The capture tests of today with the differences below; for each device, the list of keys that stay with the desktop is recorded before and compared; on macOS, Control+Option+Escape arrives in the running application and leaves the mode |
| 7 | Layout by character | Yes, small: the platform crate, the latch | A French host layout types a sentence on a US guest table; Shift released early leaves no key down |
| 8 | The key picker, and names of keys (C1, C2) | Yes: the latch, `living_room`, `keypad.rs` | Two controllers pick at once; the picking controller is neutral for the guest |
| 9 | The bench (§8). Needs step 8 of ADR-0065 | Yes: `rt/bench` | Two different keypad machines, two players, one keyboard; the bench movie of today plays |
| 10 | Odyssey² moves; its command, its arms and its profile are deleted | Yes, deletions | An old movie plays to the same hash; an old and a new recording of the same keys reach the same state; old bindings still work |
| 11 | SC-3000 moves | Yes, deletions | The same |
| 12 | Jaguar, with the Team Tap | Yes, deletions | The same, and a keypad behind a tap |
| 13+ | Atari 5200 with ADR-0065's step for it (done); others on request | Yes | The family's movies are on the ADR-0042 container first |

- **A ColecoVision or Intellivision game can be started from its keypad:** in a
  test or a tool after step 2; **by a player after step 4a**, once the family has
  its desktop entry. Step 3 alone already gives the number row, without a panel.
- **A new family with a keypad writes nothing outside its own files after step
  5**, together with steps 5 and 7 of ADR-0064. Card names need step 8, and are
  then also in its own file.
- **A new family with a keyboard: after step 6** as well. Layout by character
  needs step 7.
- Until those steps are on main, a family with keys keeps the turn (ADR-0064
  §6.2).
- Step 4b does not hold up any other step. Steps 6 to 9 do not depend on each
  other. Steps 10 to 12 need 5 and 6.

*What changes for the player in step 6:*

| Today | After |
| --- | --- |
| Ctrl+Alt+Escape works only for Mega Drive, XBAND and CompuMate keyboards | It works everywhere; plain Escape still works where it does today |
| With those keyboards no shortcut works, even F11 when the device has no such key | A host key without a guest key keeps its shortcut |
| The Saturn table's two system keys take the host's | They have no default. The player can bind another key |
| Two Mega Drive keyboards both get each key | The player chooses one |

The third row takes a key away from a device that has it today. No game is known
here to need it, but that was not searched. The guardian accepted it (Q4).

## Consequences

- A new keypad is a table and one function from `KeySet` to the machine. The
  panel, the bindings, the picker, the card, the bench and movies come with it.
- There is one rule to explain for the host's keyboard, on every system.
- **Cost: two generations live side by side.** Twelve old events stay in the wire
  format for ever, and several old senders stay until someone asks.
- **Cost: a wide event for a small keypad.** 39 bytes for 12 keys. It is sent only
  on change: with the same record overhead as `Device` it is 52 bytes in a movie,
  and ten key presses per second for an hour are about 3.7 MB.
- **Cost: one transition per field on serial keyboards.** A burst arrives late by
  one field per key, as today.
- **Cost: defaults that depend on what is plugged in** (§4.3). The page shows the
  key that works now.
- Speed: one comparison per device and field, and at most one event.

| Item | Effect |
| --- | --- |
| Wire tags | 44 in step 1; 1 to 43 unchanged |
| Saved states of existing families | None. The levels are in their chunks already; no chunk, layout or epoch changes. For ColecoVision and Intellivision this was read, not tested |
| Saved states of new families | The held set is in the family's own chunk. A serial device also saves its queue |
| Movies | Old ones play. A new one with `Keys` is refused by an older build |
| Movie identity | None: declaration, panel, card and layout are not in it |
| Settings | New names in the existing pattern. Old names are read, never rewritten |
| Determinism | Only guest codes cross the door. Host layout, characters, taps and the picker act before the event exists |

## Alternatives considered

| Rejected | Reason |
| --- | --- |
| Keep `AtariKeypad` for the new keypads | It has 12 keys and no path. A soft key, Start or a tap socket does not fit, and the desktop side would still be written again by each family |
| Keys as actions of `Device` | 32 bits; a keyboard has more. A row on the page for each of 100 keys is not a panel |
| One event per key transition | Half a chord when a queue fills, and a lost release stays for ever |
| A list of the keys that are down, of any length | An allocation for each event, and several encodings of one set |
| `[u64; 2]`, 128 codes | Saves 16 bytes on a rare event. Saturn and USB codes would need a second numbering, with its own table and mistakes |
| Rows and columns in the event | An ADB, a Maple and an XBAND keyboard have no matrix that the guest sees. Y and YES would be a question for each family |
| The runtime resolves ghost keys | Four machines have four rules, and one includes the disc. The movie would hold a guess |
| Record characters, or host keys, in the movie | It would depend on the host's layout and on the mapping code of that version |
| Send text to the guest as timed key presses | Paste is useful, but it is a tool that produces `Keys`, not part of input. It can come later without a change here |
| Capture always on for machines with a keyboard | The shortcuts would be gone without a word. The Odyssey² needs only digits in most games |
| No capture: a chord with a host modifier for each shortcut | Every player would relearn the shortcuts for the few systems with keyboards |
| A list of reserved keys, as today | It keeps F1 from guests that have F1, and is a second place to edit |
| A family says "this device captures the keyboard" | It follows from `quick`. A second field could disagree |
| Pause the game while the panel is open | Several games time the menu, and the panel is also used in play |
| Card pictures keyed by the medium's hash | A picture is the player's choice for an entry. Settings follow the entry's key |
| Card pictures as the overlay of #3316 | That one covers the game's image. A player can want both at once, on two places of the screen |

No other emulator was read for this text. The hardware facts are from this
repository's crates and plans, or are marked as recalled.

## Acceptance tests

1. Golden bytes for tag 44 with codes 0, 63, 64 and 255. The rows for 1 to 43 do
   not change.
2. An undeclared code, a path without keys and a gap in a path are refused, and
   the state hash does not move.
3. The check function passes for every declaration in the repository. Each key of
   each declaration is offered on its panel, and each cap presses its code.
4. Two keys held on a ColecoVision keypad read as the AND of their codes, and a
   key held with the Intellivision disc reads as the OR, from the same event a
   player's keys make.
5. "ab" typed inside one field reaches a serial device as "ab", and "ba" as "ba".
   A load with Shift and A held gives Shift first.
6. A movie recorded with layout by character on one host layout plays to the same
   state on another.
7. With typing mode on: a host key without a guest key still runs its shortcut;
   one with a guest key does not; Ctrl+Alt+Escape leaves on every device; loss of
   focus leaves no guest key down.
8. Two controllers press a key on two keypads in the same field, from two pickers.
   Neither press reaches the other port.
9. On the bench, the number row plays the first player's keypad and the numeric
   keypad the second's. The movie of that session plays without a keyboard.
10. A settings file with the old picture names shows the same picture after step
    4b, and an older build still shows it.
11. Every movie of the Odyssey², SC-3000 and Jaguar recorded before their step
    plays to the same hash after it.
12. A test family with a keypad and a keyboard compiles, shows its panel, stores a
    binding and records a movie. Its diff touches only its own files.

## Unverified points and decided questions

Not checked: that every session's event match answers `Unsupported` for a new
event (step 1 shows it); two fingers on two buttons (§5.2); which character the
platform library gives for a key with a modifier on each system (step 7); whether
the host's operating system lets Ctrl+Alt+Escape through everywhere (step 6
checks macOS); all facts
marked recalled in §10; the tap lengths other than the 5200's.

The guardian decided these on 2026-12-24.

| # | Question | Decision |
| --- | --- | --- |
| Q1 | 256 codes, or 128 with a second numbering for the Saturn and Dreamcast? | 256. The cost is 16 bytes on change |
| Q2 | With two keypads, does the numeric keypad play the second one, or both columns the first? The Intellivision plan (D11) maps "the keypad" to it and does not say for which player | It plays the second. Two people can then share one keyboard, as on the Jaguar today |
| Q3 | Does plain Escape leave typing mode where the guest has no Escape key? | Yes. The Odyssey² and SC-3000 do this today |
| Q4 | May the system key never reach a guest, though the Mega Drive's Saturn and XBAND keyboards take it now? | Yes. A lost Command+Q or Windows key is worse, and another host key can be bound |
| Q5 | R3 as the picker's default button? | Yes, where nothing uses it. None of the keypad systems here has a second stick button |
| Q6 | Does the Odyssey² move before the Jaguar and the Atari 5200? | Yes. It borrows another machine's event, and it removes the most code |
| Q7 | Are **Keys on the picture** and its insets (C5) part of step 4, or later? | A pull request of its own, 4b, right after the panel. For the two consoles that need this ADR first, the card lies on the keys |
