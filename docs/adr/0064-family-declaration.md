<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0064 — One declaration per family on the desktop

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation.
  Amended 2026-12-24 in §2.5 by [ADR-0070](0070-save-media.md)
  and in §2.3 on 2026-12-26 by [ADR-0076](0076-execution-profiles-and-downgrade.md).
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: the registration lists in the pull requests #3772 (Game.com) and
  #3849 (Odyssey² / Videopac); the PC-FX desktop code on main (§6.3);
  [ADR-0065](0065-controls-pointers-and-vibration.md) (what a controller has),
  [ADR-0066](0066-content-identity-and-media-list.md) (what a title is made
  of); [ADR-0023](0023-i18n-fluent.md) §3
  (a directory of catalogue files), [ADR-0048](0048-odyssey2-family.md),
  [ADR-0052](0052-gamecom-family.md); "Family debugger extensions" and
  "Registering family, chip and library crates" in
  [CONTRIBUTING](../../CONTRIBUTING.md)
- Amends: the sentence in CONTRIBUTING that says what a library crate may name
  (§2.2)

Every statement about today's code was read at commit `d916a73a5`, and those
about PC-FX, ADR-0065 and ADR-0066 at `7e13a433f`. Nothing here was compiled, run
or measured. What rests on that is marked **UNVERIFIED**.

## 0. Decision in brief

1. A family writes one data file, `crates/top-families/src/family/<slug>.rs`.
   A build script reads the directory. No list names the family again.
2. `Family` and the library's `System` stay closed enums. Their variants come
   from the file names. Every saved name comes from a string in the file, never
   from a variant or its position.
3. Real code stays code. It sits in one file per layer, collected the same way:
   `crates/top-runtime/src/family/<slug>.rs` builds the session, and
   `apps/top-app/src/family/<slug>.rs` holds the family's own texts.
4. Other per-family enums (`Slot`, `Layout`, `Launch`, `ProblemKind`,
   `performance::System`, `DiscFamily`, `ListedDisc`, `DiscKind`, `ConsoleBoot`)
   keep the variants they have and gain **one** open variant for all declared
   families.
5. The declaration says nothing about controls: ADR-0065 declares them, once.
   What a title is made of has the meaning ADR-0066 gives it.
6. Steps 1 to 7 and 9, each without a behaviour change. A cartridge family stops
   needing a turn after steps 5 and 7, and a disc family after step 9. A family with a
   keypad or keyboard waits for #3341 (§2.7).

## 1. Context and inventory

*Failing scenario.* Two branches each add a family. Both raise
`Layout::ALL: [Self; 20]` to 21 and add a row at different lines. Git merges
them without a conflict. The array then has 22 rows and says 21. The other
places conflict: the Odyssey² branch met Game.com in 19 files.

### 1.1 Counts

The lists have 113 rows (#3772) and 126 rows (#3849). They cut the code at
different sizes, so this ADR merges them into **155 places in 42 files**. The
appendix has every place, its lines in both lists and its class.

| Class | Meaning | Game.com rows | Odyssey² rows | Places |
| --- | --- | ---: | ---: | ---: |
| a | Plain data about the family | 33 | 39 | 48 |
| b | A choice among shared behaviours | 12 | 20 | 20 |
| c | Real code of the family, or a call to it | 22 | 26 | 35 |
| d | An exhaustive `match` that is right to keep | 0 | 1 | 1 |
| e | The family list written again | 46 | 40 | 51 |
| | **Total** | **113** | **126** | **155** |

What the counts say:

- A third of the places (e) hold no information at all. Many are lists of
  families that do *not* have something: achievements, Mega Drive settings,
  enhanced PSG, a libretro core.
- Class d has one member, `door` in `crates/top-runtime/src/movie/deck.rs:238`.
  It decides for every `Command` whether a movie records it. It matches on
  commands, not on families.
- Most of class c is the call, not the code. The code is already in the
  family's own files, and `stage`, `spawn`, `save_files` and `headless` have the
  same signatures in both families.

The request for this ADR also names picture size, aspect and default shader as
data. Neither list has a place for them. A frame carries its own geometry, and
the shader row is one shared option. The declaration has no field for them.

### 1.2 What one list has and the other does not

84 places are in both lists, 29 only in Game.com's and 42 only in Odyssey²'s.

| Only in Game.com's list | Places | Why |
| --- | ---: | --- |
| Header mark: field, function, two hint lists, the scan | 5 | Odyssey² dumps have no signature |
| Changes inside its own session module | 5 | Follow-up work, not registration |
| Array lengths | 5 | #3849 names them in a note under its table |
| `runtime_rewind!` and the `RuntimeSession` implementation | 2 | Odyssey² needs the second too (`crates/top-runtime/src/session.rs:2728`). An earlier pull request added it |
| README and compatibility index | 3 | Odyssey² did not add itself to them |
| Listing detail: slot docs, two config rows, `ports`, button names, one options expression, one test list, a second match in `top-run`, the place of a test | 9 | The other list folds these into a neighbour row, or the default was right |

| Only in Odyssey²'s list | Places | Why |
| --- | ---: | --- |
| On-screen keyboard: `KeypadKind` and its overlay | 13 | Game.com has no keyboard |
| `Profile`: the keys as a bindable device | 5 | the same |
| `Input` state, the command and its routes | 10 | the same |
| Keyboard capture, reserved keys, titles | 5 | the same |
| Cartridge line on two pages, option prefix | 3 | Game.com has one plain cartridge type |
| Firmware that does not compete for a size | 2 | 1,024 bytes is also the size of a 32X BIOS |
| Performance label, two rows of the sweep's `--family`, the place of a test | 4 | Optional; Game.com left them out |

The first four rows are 33 of the 42 places. ColecoVision and
Intellivision controllers have keypads too, so this is a common case. #3341
decides it (§2.7).

#3849 also changed `crates/top-ui/src/shell.rs`, `crates/top-ui/tests/design.rs`
and `crates/top-session/src/odyssey2/`, which its table does not name.

### 1.3 Copies that neither list names

`System` in `apps/top-app/src/mcp.rs:119`, in `crates/top-cheats/src/lib.rs:268`
and in `crates/top-music/src/model.rs:12`; `database_system` in
`apps/top-app/src/desktop/library_data.rs`; `FAMILY_CHOICES` in
`crates/top-libretro/src/ffi/options.rs`; and, for discs, `DiscFamily`,
`ListedDisc` and two enums called `DiscKind` (§6.3). The first three are short
lists of what a feature *supports*. They are closed on purpose and stay.

## 2. The declaration

### 2.1 How the desktop finds it

| | (a) One table file, one line per family | (b) A build script reads a directory | (c) A trait in each session module and one generated list |
| --- | --- | --- | --- |
| Lines outside the family's files | 1 | 0 | 0 or 1 |
| Two families in parallel | Conflict on neighbouring lines | No conflict | As (a) or (b), by how the list is made |
| Seen by `top-cart` and `top-ui` | Yes | Yes | **No**: both are below `top-session` |
| Precedent here | `with_families!` in `crates/top-host-api/src/debug/family.rs` | `crates/top-i18n/build.rs`, `tools/arch_lint.d/`, the workspace globs | `CoreSession` |
| Cost | A turn for every family, though a short one | A build script; `cargo fmt` misses the files (§8) | Data split across layers |

**Chosen: (b).** It is the only one that removes the turn, and the repository
already registers catalogues, lint rows and crates this way. (c) fails on
layers: detection runs in `top-cart`, a chip crate, and the sidebar is in
`top-ui`. Neither may name a session.

The script never reads what is in a file. It takes the file names, sorts them
and writes three things: the `mod` lines, the enums and the tables. The variant
is the file stem in CamelCase: `gamecom` gives `Gamecom`, `odyssey2` gives
`Odyssey2`, `pc_engine` gives `PcEngine`. This rule reproduces all 26 variants
of `Family` and all 34 systems of `System` (checked with a script). One system
is renamed: `System::Gba` becomes `System::GameBoyAdvance`, as in `Family`.

A file with a wrong name, a missing constant or a wrong type does not compile.

### 2.2 The crate

`crates/top-families` is new, `layer = "library"`, `no_std`, and depends on
nothing. `top-cart` and `top-ui` depend on it; `top-cart` re-exports `Family`,
so `top_content::Family` keeps its path.

```text
crates/top-families/
  build.rs
  src/lib.rs            the types below, the generated enums, order and lookup
  src/family/*.rs       26 today: systems that have a `Family`
  src/listed/*.rs       8 today: library rows without one (Mega CD, 32X CD,
                        Mega LD, 3DO, PC Engine CD, LD-ROM², PC-FX, Jaguar CD)
```

A file in `family/` exports `SYSTEM` and `FAMILY`. A file in `listed/` exports
`SYSTEM` only. The directory decides membership, so the script needs no parser.

**`listed/` is frozen at these eight.** They are further profiles of a `Family`
that exists, or older disc systems that never got one. A new console gets a
`Family` and a file in `family/`, whether it starts from a cartridge, a disc, a
package or nothing.

CONTRIBUTING says a library "names no chip, family or machine". The lint does
not check that sentence; review does. It gains: "`top-families` is the
exception: it holds names and other data about systems, and no behaviour. It
depends on no workspace crate. No crate of the core layer (a chip, library,
family, os or machine crate) depends on it, except `top-cart`."

`top-cart` is the exception because it holds identification today, and
identification needs the names and the claims. A machine crate that read the
declarations would be rebuilt whenever any family changes a text, and could
start to depend on what the desktop calls things. A row in `tools/arch_lint.py`
checks both rules.

### 2.3 Types

```rust
/// One row of the library.
pub struct SystemDecl {
    pub key: &'static str,
    pub label: &'static str,
    pub short: &'static str,
    pub mark: &'static str,
    pub colour: Colour,
    pub cover: Cover,
    pub report: Report,
    pub aliases: &'static [&'static str],
    pub settings: bool,
}

/// What the desktop knows about a family that has its own files.
pub struct FamilyDecl {
    pub key: &'static str,
    pub label: &'static str,
    pub parts: Option<&'static str>,
    pub claims: Claims,                      // §5
    pub firmware: &'static [FirmwareSlot],
    pub content: ContentDecl,                // meaning: ADR-0066 §2.11
    pub disc: Option<DiscDecl>,              // §6.3, added by step 9
}

pub struct FirmwareSlot {
    pub key: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub images: &'static [FirmwareImage],
}
pub struct FirmwareImage {
    pub revision: &'static str,
    pub len: u64,
    pub sha1: &'static str,
}

pub struct ContentDecl {
    pub own: &'static [OwnMedium],
    pub slots: &'static [MediumSlot],
    pub sidecars: &'static [&'static str],
}
```

| Field | What it is |
| --- | --- |
| `SystemDecl::key` | Permanent text of the system, `tiger.gamecom`. Settings, `shader.<key>`, and the profile text of ADR-0066 (§3) |
| `label` | Name in the sidebar. The visible order sorts by it |
| `short` | Name where there is little room, and in cover catalogues |
| `mark` | Four or five letters in the round badge |
| `colour` | `Rgb(r, g, b)`, or a colour slot of the theme |
| `cover` | Shape of a box picture: `Tall` or `Standard` |
| `report` | Tag and label of a problem report; `mark` when it is not set |
| `aliases` | Further names of the system in cover catalogues |
| `settings` | Whether it has a settings page and stands in the pickers |
| `FamilyDecl::key` | The family's short word, `gamecom`. Every name of §2.4 follows from it. It is the `<slug>` in ADR-0066's key forms |
| `label` | Name in messages, in the system picker and in a movie |
| `single_file` | Whether one file can be a game of it, so that the picker offers it. Discs and titles of the build say no |
| `parts` | What the performance page calls the time spent in the console itself, such as "Console (8048, 8244 / 8245)". Without it the page uses the common label of that stage |
| `claims` | The evidence that selects the family for a file |
| `firmware` | The images the player supplies, one row per place in the machine |
| `FirmwareSlot::key` | Its key in `[bios]` of the settings, `gamecom-internal` |
| `label`, `note` | English texts of the row. The page looks for a translation by key first |
| `images` | Every image the slot accepts, the preferred one first. Nothing else is accepted |
| `revision` | What the page calls that image, such as "v1.01" |
| `len`, `sha1` | Exact length and hash of the image |
| `ContentDecl::own` | The medium of an entry: role and key form (bare, or `<slug>-<kind>-…`). More than one when the family starts from more than one kind of file |
| `slots` | Further media: role, label message, what is accepted, when it may change |
| `sidecars` | Extensions of files that describe the medium beside them |
| `disc` | How a disc of the family is known, and what the desktop offers for it |

`FamilyDecl` also has `frame_cut`: which revision of the frame-cut rule in
ADR-0005 a family uses. Only tests read it, and its default is right for a new
family.

`SystemDecl::BASE` and `FamilyDecl::BASE` hold the defaults, and a file ends
with `..FamilyDecl::BASE`. A new field therefore touches no family file. Keys and
labels are empty in `BASE`, and the generated table refuses an empty one at
compile time.

**Firmware.** PlayStation, Saturn, Dreamcast and CD32 have many revisions of one
image, so a slot takes a list. The BIOS page keeps one row for each slot. The
row shows the file in use and its revision. Its list offers every accepted
image found in the folder, with the revision as the name. The player's choice
wins; without one, the first of `images` that is present is used. A slot with
nothing shows `note`, and a refusal names the lengths and revisions it takes. An
image for one region is a slot of its own, as for the Mega CD.

**Content.** ADR-0066 owns the meaning of roles, key forms, slots, sidecars,
canonical forms, built-in entries and importers. This ADR owns where they are
written: the words are in `ContentDecl`, and the three that are code (canonical
form, list of built-in entries, importer) are functions of the family's runtime
file (§2.5).

#### Controls

There is one source for what a controller has: its `DeviceControls` (ADR-0065
§2), a constant next to the family's session. The declaration of a family holds
**no** control data. A new family writes no button names here, no binding table,
no default keys, no `Layout` row, no `Profile` value and no branch in `latch`:

| Thing | Comes from |
| --- | --- |
| Rows and their names | `ControlSpec::label`, or the text `control-<device key>-<control key>` |
| Default keys and buttons | `ControlSpec::hint` |
| Names in settings | `input.<device key>.<port>….<control key>` (ADR-0065 §11) |
| Which devices a port takes | `PortSet::devices` and `PortSet::controls` |
| Bits in the event | `ControlKind` |

The settings page for all games is open while no game runs, so no session can
be asked. The family's runtime file therefore gives the same constants by
reference (`FamilyRuntime::ports`, §2.5). A test compares them with what the
session's `PortSet` answers.

`Layout` gains one value, `Layout::Declared`. It has no table and no default of
its own. The code that asks for a layout gets it for every family that has no
older layout.

**Game.com and Odyssey² stay on the older path.** They keep their `Layout`, their
two tables in the settings and their pad events until a step 10 of ADR-0065
moves them, if one does. Step 5 does not touch them. Reasons:

- They would be moved twice otherwise: into a table of this ADR now, and to
  declared devices later.
- ADR-0065 moves an old family only when the player gains something. A
  direction pad with buttons gains nothing.
- The Game.com records movies in a private format, and such a family must be on
  the ADR-0042 container before its sender changes (ADR-0065 §10).
- Two rows that nobody edits cost no turn. No family after them adds a third.

The keys of the Odyssey² keyboard are #3341 (§2.7).

### 2.4 Names that follow from `key`

These rules already hold for both families, so the declaration does not repeat
them:

| Name | Rule | Game.com | Odyssey² |
| --- | --- | --- | --- |
| Config tables | `<key>_bindings`, `game_<key>_bindings` | yes | yes |
| Save and state files | `<key>-<game>` | yes | yes |
| Library cache, picker, sweep, speed history | `<key>` | yes | yes |
| Prefix of option keys | starts with `<key>` | `gamecom_model` | `odyssey2.model` |
| Device profile, overlay setting, window title id | `<key>-keyboard`, `<key>_keyboard_overlay`, `<key>-keyboard-title` | — | yes |
| Firmware text id | `settings-bios-slot-<row key>` | yes | yes |

The two rows about binding tables and keyboards describe the older path. A new
family has neither. Some older families break these rules (`bindings` for the
Mega Drive, `sg1000` against `sg` in the speed history). They keep their literal
arms.

**One name per new family.** For a family declared after this ADR, four strings
are equal: the file stem in `family/`, `FamilyDecl::key`, the `<slug>` of
`schemas/<slug>.lock` and the `<slug>` of `locales/<lang>/<slug>.ftl`. It is the
`<slug>` of `docs/research/<slug>/` too. A test in `top-families` checks this for
every file in `family/`. It has a list of the older families that differ, by
name (such as `atari7800`, `a78` and `a7800`). The list may only get shorter.

### 2.5 The code of a family

**Building a session from content belongs in `top-runtime`.** `top-app` keeps
what only a desktop has. Each has a directory of family files, collected by the
same short build script. A family with nothing to add in `top-app` has no file
there and gets the defaults.

```rust
// crates/top-runtime/src/family.rs
// A family file exports `pub static RUNTIME`, and holds the family's
// `RuntimeSession` and rewind implementations.
pub trait FamilyRuntime: Sync {
    /// The devices each port takes, by reference to the session's constants.
    fn ports(&self) -> &'static [PortDecl];
    /// Settings of the family, English, without a page.
    fn options(&self) -> Vec<OptionDef>;
    /// Read settings, firmware and content, and check them. Starts nothing.
    fn prepare(&self, start: &StartRequest<'_>)
        -> Result<Box<dyn FamilyStart>, StartError>;
    /// The parts of ADR-0066 that are code.
    fn built_in(&self) -> Vec<BuiltInEntry> { Vec::new() }
    fn canonical(&self, _medium: &Medium) -> Option<Vec<u8>> { None }
}

pub struct StartRequest<'a> {
    pub config: &'a Config,
    /// The settings key of the entry (ADR-0066 §2.4).
    pub key: &'a str,
    pub content: &'a Content,
    /// Folder of the firmware files. A choice of the player is in `config`.
    pub firmware: &'a Path,
}

/// What the entry and its settings resolved to (ADR-0066).
pub struct Content {
    pub id: ContentId,
    /// One for each `id.media`, in that order. May be empty.
    pub media: Vec<Medium>,
}
pub enum Medium {
    Bytes(Arc<[u8]>),
    Disc(ResidentDisc),
    /// A medium that is not a file, such as a card with links.
    BuiltIn,
}

/// A console ready to start, any number of times.
pub trait FamilyStart: Send + Sync {
    /// The session alone: a trial start, a tool, a test.
    fn session(&self) -> io::Result<Box<dyn CoreSession>>;
    fn spawn(&self, clock: BoxClock, save: Option<PathBuf>, options: RuntimeOptions)
        -> io::Result<(Runtime, FrameReceiver)>;
    /// Model, titles of the media, firmware in use: for logs and the status line.
    fn facts(&self) -> StartFacts;
}

pub enum StartError {
    /// A slot has no image, or one it does not take.
    Firmware { slot: Slot, found: FirmwareFault },
    /// A typed error of the family about its content.
    Content(Box<dyn std::error::Error + Send + Sync>),
    Start(io::Error),
}

// apps/top-app/src/family.rs. A family file exports `pub(crate) static DESKTOP`.
pub(crate) trait FamilyDesktop: Sync {
    /// Sort the settings into pages and give them longer texts.
    fn arrange(&self, rows: Vec<OptionDef>) -> (Vec<OptionCategory>, Vec<OptionDef>)
        { one_page(rows) }
    /// The line about the medium, and whether it states a problem.
    fn medium_line(&self, _config: &Config, _key: &str, _content: &Content)
        -> Option<(String, bool)> { None }
    /// Words of the family for a failure. `None` uses the shared text.
    fn problem(&self, _error: &StartError, _locale: &LocaleSnapshot)
        -> Option<String> { None }
}
```

*Amended 2026-12-24 (ADR-0070 §2.2).* `FamilyStart::spawn` takes
`save: Option<SaveFolder>` in place of `Option<PathBuf>`, because a family can have
several save media, and `FamilyStart::saves` answers which media the start has.
`FamilyRuntime` gets `saves()`, the list of them, beside `ports()`, and `console`,
`first_image`, `import` and `export`, all with defaults.

`Content` is there from the first version, and it may be empty. So a disc, a
package and a built-in entry change no signature: only a new kind of medium adds
a variant. `ContentId` and its parts are step 1 of ADR-0066, which step 7 needs.
`top-runtime` assembles the list, as ADR-0066 §2.12 says.

There is one definition of the resolved content. **ADR-0066 owns it**: `ContentId`
is its step 1, and the assembly in `top-runtime` is its step 2. If one of its
steps has a type for the opened media, step 7 uses that type and adds nothing
beside it. `Content` and `Medium` above then only say what the type must hold.

| Stays above, in `top-app` | Why |
| --- | --- |
| Pages, longer texts, the medium line, failure texts | They use the interface language, and `top-runtime` may not depend on `top-i18n` (`tools/arch_lint.py`). So failures go up as typed values |
| Which folders hold saves, states and firmware | The desktop's folder settings. The paths go down as arguments |
| The audio device, the controller input, the frame wake-up | The desktop's. They go down in `RuntimeOptions`, which has a silent device as its default |
| Library row, status bar, compare screen | Presentation |

I looked for a dependency that prevents the move and found none. `Config`,
`Clock`, `AudioDevice` and `RuntimeOptions` are in `top-runtime`, and the search
for firmware files is in `top-content`. `spawn` is generic over the clock today;
`Clock` has two methods and is safe as a trait object.

The box costs nothing that a player could measure. The loop of the runtime
already holds the clock as `&dyn Clock` (`Driver` in
`crates/top-runtime/src/driver.rs`, `Stage` in `bench/stage.rs`), so only the
parameter of `spawn` changes. The clock is asked a few times for each field (at
its start, when it is paced, and when a wait ends) and more often only while a
wait spins through its last 100 µs. Logs and the performance panel add a fixed
number for each field. It is never asked for each instruction: no `CoreSession`
receives a clock, in any family.

| Host | After step 7 |
| --- | --- |
| Desktop and headless | One lookup in the table |
| `top-run` | Already depends on `top-runtime`. It runs every declared family and refuses the older ones it refuses today |
| The compatibility sweep | The same. It gains a dependency on `top-runtime` without default features; today it has none |
| The bench stage | Holds no list of families. It takes any seat that `spawn` gives. Its only family arm is a keyboard command (§2.7) |
| The libretro export | **Cannot use this.** The lint forbids `top-libretro` to depend on `top-runtime`: front ends use the session layer. It keeps the short list of families it runs, and refuses all others by name (step 3). Exporting a family is separate work |

A family without its firmware is reported by a tool as "needs firmware" with the
slot, not as unsupported.

Shared code then does once what every family copies today: the companion-disc
refusal, the file names, the seventeen fields of `Staged`, the headless runtime
with a silent audio device, and "no achievements, no Mega Drive settings, no
enhanced PSG".

### 2.6 One open variant

| Enum | Variant | What replaces its arms |
| --- | --- | --- |
| `firmware::Slot` | `Own(Family, u8)` | `FamilyDecl::firmware[n]` |
| `input::Layout` | `Declared` | `DeviceControls` (ADR-0065) |
| `performance::System` | `Own(Family)` | five common stages and `parts` |
| `Launch` | `Family(Box<dyn FamilyStart>)` | — |
| `ProblemKind` | `Family(Family, StartError)` | `FamilyDesktop::problem` |
| `DiscFamily`, `ListedDisc`, `DiscKind`, `ConsoleBoot` | `Own(Family)` | `FamilyDecl::disc` (step 9) |

A `match` on these enums stays exhaustive. It has one arm for all declared
families, and a new family adds no arm. The controller enum
`top_runtime::input::profiles::Profile` gets none: a declared device has no
value there (ADR-0065 §11).

### 2.7 What #3341 needs from the declaration

**Not decided here.** ADR-0065 §9 gives keys whose meaning comes from a legend
or a character to #3341: "its own event and its own part of the declaration, at
the same `DevicePath`". This section is input for that design. It says what the
two registration lists show and proposes a shape. Until #3341 is decided, a
family with a keypad or a keyboard keeps the turn.

*What one keyboard cost.* Odyssey² edited 34 places for its 49 keys:

| Layer | Places | What they say |
| --- | ---: | --- |
| `keypad.rs` in `top-ui` | 9 | Rows, columns, marks, key size, place, title, window id, one test |
| `input.rs` | 6 | State of the keys, when the host keyboard is read, release, latch |
| `input/profiles.rs` | 5 | The keys as a bindable device: name, saved key, actions |
| Command and its routes | 4 | `Command`, dispatch, bench seat, movie door |
| Desktop | 10 | Overlay setting, capture, reserved keys, titles, bindable device |

Most of it is a table of keys written in several forms, and "this family has a
keyboard".

*Proposal: the shape.* A second constant beside `DeviceControls`, given by
`PortSet` at the same path. It is not a field of `FamilyDecl`: a controller has
its keys whichever family file names it, and controls have one source.

```rust
// top-host-api, beside `DeviceControls`
pub struct DeviceKeys {
    /// The same key as the device's `DeviceControls`.
    pub key: &'static str,
    pub size: KeySize,                                  // Pad or Wide
    /// The panel, row by row: printed mark and code. A code may stand twice.
    pub rows: &'static [&'static [(&'static str, u8)]],
    pub keys: &'static [KeySpec],
}
pub struct KeySpec {
    pub code: u8,              // stable: movies and settings hold it
    pub label: &'static str,   // "Y / YES"
    pub usage: u16,            // default key of the host, by position
}
// PortSet
fn keys(&self, _path: DevicePath) -> Option<&'static DeviceKeys> { None }
```

*Proposal: the event.* One event of its own holds all keys that are down for one
`DevicePath`, as `Device` holds one whole sample. It is not a runtime command
with a `u64`: 49 codes fit in 64 bits, an ADB keyboard's do not, and a command is
not in a movie. The architecture guardian assigns the tag.

| From the declaration | Then no family writes |
| --- | --- |
| `rows`, `size` | The panel, its place, its marks |
| `keys` | The bindable device, its names and its saved names |
| `keys(path)` is `Some` | Overlay setting, capture rule, window title, routes of the command |

*Facts from Odyssey² that the shape must hold.* Y and YES are one contact, and so
are N and NO, so one code has two marks. RESET is a key of the panel and not a
contact of the matrix. The keyboard belongs to the console and not to a port
(`DevicePath::CONSOLE`). Two joysticks work beside it.

*Left to #3341.*

- Which device has the host's keyboard, and which shortcuts stay with the
  desktop. This was behaviour in the family's code, and should be one rule.
- Layout by position or by character.
- A legend or a picture for each game (ColecoVision, Intellivision, Jaguar,
  Atari 5200 have them).
- Digits from a controller, for a player without a keyboard.
- Two keypads at once, one for each player.
- The ghost keys of a matrix: whether the machine or the event resolves them.
- When the older keypads and the Odyssey² keyboard move, if they do.

## 3. What stays an enum

| Type | Form | Where its identity is saved | Stable name |
| --- | --- | --- | --- |
| `Family` | Closed, generated | Settings, cache, file names, through `family_key` | `FamilyDecl::key` |
| `System` | Closed, generated | Settings, shader keys, library view | `SystemDecl::key` |
| `top_content::Profile` (ADR-0066) | A `System` that is not the row "All" | Content identities, `-set-` keys, movies | `SystemDecl::key` |
| `Slot` | Closed plus `Own` | `[bios]` in the config | `FirmwareSlot::key` |
| `Layout` | Closed plus `Declared`, which is never saved | Config table names of the older families | literal |
| `input::profiles::Profile` | Closed, no open variant | Settings of the older devices | literal |
| Movie manifest | A string, `Family::label()` | `RecordFromPowerOn::system` | `FamilyDecl::label` |

`Family` stays an enum because code above it is right to ask for one system by
name, and a misspelt variant must not compile. It is not `serde`, it has no
`repr`, and no code casts it to a number (searched). Its variant order may
change. `System` is used as an array index and as a map key, both only in
memory.

**There is no third list of systems.** `Family` comes from `family/`. `System`
comes from `family/` and `listed/` together. The content profile of ADR-0066 is
the text `SystemDecl::key` (its rule I8), so `top_content::Profile` is made from
`System` once step 2 has generated it, and the test that compares the two lists
goes. A row in `listed/` is a further profile: `sega.mcd` and `sega.32xcd` are
profiles of the Mega Drive's family, and the older disc systems are profiles
without a `Family`. `SystemDecl::key` is **permanent**, because ADR-0066 hashes
it into identities: it is never renamed and never used for another system. The
row "All" of the sidebar is not a system, has no file, and stays by hand.

The desktop has another type called `Profile`,
`top_runtime::input::profiles::Profile`. It names a controller and has nothing
to do with this one.

**A display name is an identity in one place.** A movie's manifest stores
`Family::label()`. That is a known weakness: a better name for a system would
make its old movies foreign. The profile key of ADR-0066 is the right value, and
the movie producers can take it when they move to that identity. Until then no
step here may change the label of an older family, and the snapshot holds every
label.

**Proof that no saved name changes.** Step 1 records the names of every family
and system in one snapshot file each: keys, labels, slot keys and sizes, config
table names, default bindings as saved, profile and shader keys, file stems, and
the text ids built from keys. Later steps may not edit a recorded line. The
files are per family, so a new family adds a file and changes none.

Two more tests cover whole files: a config with one binding row for every
layout, for all games and for one game, reads and saves to the same bytes; and
a config without rows saves none.

**Exceptions to "no saved name changes".** None in this ADR. If a step 10 of
ADR-0065 moves Game.com or Odyssey² to declared devices, their
`<key>_bindings` and `game_<key>_bindings` give way to `input.<device key>.…`.
That step states how the old tables are read, and is the only thing that may
edit those lines of the snapshot.

## 4. Order

| Order | Comes from today | Afterwards | Same because |
| --- | --- | --- | --- |
| Sidebar, living room (`System::ROWS`) | Hand-written; a test checks it is by label | Sorted by label at compile time | Checked: the 34 rows are in order by ASCII-lower-case label, and no two labels are equal |
| Settings (`System::CATALOG`) | The same without `Atari8Bit` | `ROWS` filtered by `settings` | Checked: the same 33 rows in the same order |
| System picker (`CARTRIDGE_SYSTEMS`) | Hand-written, **no rule** | The written rows are frozen. A new family goes after the written rows and before the board profiles, by key. ColecoVision, Intellivision, Virtual Boy and Channel F were written before this rule was in the code and keep their places | The old rows are not touched |
| BIOS page (`Slot::ALL`) | Hand-written | Legacy rows, then declared rows by key and position | Game.com's rows already stand before Odyssey²'s, at the end |
| Controls (`Layout::ALL`) | Hand-written | The older rows, frozen. `Declared` is not among them: it has no table | Nobody sees it. The config goes through a sorted `toml::Table`; `preserve_order` is off in `cargo metadata` |
| Device profiles | Sorted by group | The same sort | The sort key stays |
| Detection | The order of calls in `resolve_other` | §5.2 | §5.3 |

The performance page shows only the running game's system, so it has no order.

Two saved names are not `family_key` today and stay literal: the speed history
writes `sg1000` and `sc3000` where `family_key` says `sg` and `sc`. Two choices
do not read back: `family_choice` gives Auto for `32x` and `ngcd`. A search by
key would change that, so both are excluded by name.

## 5. Detection

### 5.1 Claims

```rust
pub struct Claims {
    /// Extensions that name this system and no other.
    pub extensions: &'static [&'static str],
    /// Extensions that another declared family also uses.
    pub shared_extensions: &'static [&'static str],
    /// Bytes at fixed offsets near the start. One match is enough.
    pub marks: &'static [Mark],
    /// For evidence that is not bytes at an offset, such as a checksum.
    pub evidence: Option<fn(head: &[u8], len: u64) -> bool>,
    /// What an extension is worth against the mark of another system.
    pub name: Name,               // Yields (the default) or Holds
    /// Whether a match in the cartridge database selects the family.
    pub database: bool,
}
```

There is no field for a size. A size alone is never evidence, because unsigned
families share sizes. `bin`, `rom`, `img`, `iso`, `cue`, `chd`, `zip` and `7z`
are refused as extensions of a declaration.

### 5.2 The rule

One function, `resolve_declared`, stands where Game.com's resolver stands, after
Lynx and before Jaguar. For all declared families together:

1. If the Mega Drive loader found another known system, a family takes part only
   when its own mark is present. This also holds for the player's choice, as
   today.
2. The player's choice wins.
3. A mark of one family selects it. Marks of two families are
   `FamilyError::Ambiguous`.
4. An extension selects its family. With `Name::Yields`, it does so only when
   there is no evidence of another system: a mark, or a match for an Atari 7800
   image. Such evidence also sets the conflict flag.
5. A shared extension without a mark is `Ambiguous` between its families.
6. The cartridge database selects a family that has `database: true`.
7. Otherwise the older resolvers continue, in their order.

`Ambiguous` is the refusal that offers the system picker today
(`apps/top-app/src/launch.rs:1806`). The player decides; the code never guesses.

The Mega Drive loader's own refusals, the list for the Power Base Converter and
the general hint ask the same claims. Each does so at the line where Game.com
stands today, because the converter's list has its own order and names the first
match in its message.

### 5.3 Equality with today

- **Game.com:** the same position, `Name::Holds`, `database: true`. The rule is
  its resolver.
- **Odyssey²:** `Name::Yields`, `database: false`. It moves from after Jaguar to
  before it. No file can reach both: `jaguar::classify` returns nothing for an
  extension the Jaguar does not own, and `.o2` is not one of them.
- **The other 24 families:** their resolvers do not change and are not
  converted. Their order has reasons (Atari 7800 evidence, Lynx, copier
  headers) that a table would hide.

### 5.4 Tests

| Test | Rule |
| --- | --- |
| Claims table | No extension is claimed twice, unless each claimant lists it as shared. The older extension list counts as a claimant. No generic extension. A mark has four bytes or more and is not part of another mark |
| Unsigned dump | For every declared family without a mark: zeros and a counting pattern, at every length its cartridge decoder accepts, under `.bin`, `.rom` and no name, never resolve to it on Auto |
| Foreign mark | Each family's extension with each other system's mark gives what `name` says |
| Detection snapshot | Recorded in step 1 for each family: its names, its marks and the older systems' marks, on Auto and by choice, with and without a database match. It holds family, provenance, conflict flag or error |

The third test runs over all pairs and records nothing, so a new family does not
change another family's snapshot.

## 6. Migration

### 6.1 Steps

Each step is one pull request without a behaviour change. The snapshots of step
1 pass unedited in every later step. "Rebase" is for a family whose desktop
entry is open at that time.

| Step | Work | Files | Deleted | Proof besides the snapshots | Rebase |
| --- | --- | --- | --- | --- | --- |
| **1. Lengths and snapshots** | The six arrays become slices, so no length is written. The snapshots are recorded | `firmware.rs`, `input.rs`, `input/profiles.rs`, `content.rs`, `systems.rs`, their readers | Six lengths | The snapshots are made from the code before the change | Six lines; drops its lengths |
| **2. The crate** | `top-families` with 26 + 8 files; `Family` and `System` generated; labels, keys, colours move | new crate; `identify.rs`, `content.rs`, `systems.rs`, `shading.rs`, `library/cache.rs` | Two enums, `ROWS`, `CATALOG`, `info`, `family_key`, `shader_key`, `system_for_family`, the cache list | Order test of §4 | Yes: its enum rows become one file |
| **3. Copies** | Class e and the "has none" lists read the declaration or a catch-all | `compare.rs`, `performance.rs`, `cover.rs`, `sidebar/content.rs`, `cheats.rs`, `launch.rs`, `ffi.rs`, both tools | 25 places | The refused families of each host, recorded before | Deletes rows |
| **4. Firmware** | `Slot::Own`, with a list of images; Game.com and Odyssey² move | `firmware.rs`, its two family files, `bios.rs` | Five slots and their arms, `is_odyssey2` | Hashes equal the machine crates' own tables; the size rule below | Only with firmware |
| **5. Declared devices** | `Layout::Declared` is the answer for a family without an older layout; pages, port titles, reset and the settings page for all games read `FamilyRuntime::ports`. `config.rs` and `profiles.rs` are closed for new rows. Game.com and Odyssey² do not move. It makes the directory `top-runtime/src/family/` with `ports` alone, unless step 7 came first. Needs steps 3 and 4 of ADR-0065; if they already bring a part of this, the step is the rest. **Both change the same pages.** When both are open, the first to land writes `FamilyRuntime::ports` and the second adapts to it. The two threads tell each other when the work starts, not at the rebase | `input.rs`, `library.rs`, `controls.rs`, `desktop.rs`, `game_switch.rs` | Nothing. The forty fields of `config.rs` stay and get no neighbour | The two config-file tests of §3. A test family with a declared device writes `input.` keys and no table; no page of an older system changes | Yes: it drops its layout, its profile, its tables and its button names, and keeps its `DeviceControls` |
| **6. Detection** | `resolve_declared`; two families move | `identify.rs` | Two resolvers, the mark function and their list rows | §5.4 | Its resolver becomes `Claims` |
| **7. Code** | The two directories of §2.5; `Launch::Family`; sessions are built in `top-runtime` from ADR-0066's content; Game.com and Odyssey² move. `top-run` and the sweep run every declared family. The test-family and merge checks of §10. Needs step 1 of ADR-0066 | `launch.rs`, `headless.rs`, `shading.rs`, `load_error.rs`, `settings_ui.rs`, `library_details.rs`, `session.rs`, `game_switch.rs`, both tools | Dispatch rows, the settings-page fields, the tests of a game's key by its prefix | The launch tests of both families move unedited; both tools give the same results for the older families | Moves two files |
| **9. Discs** | `FamilyDecl::disc`; `Own(Family)` in `DiscFamily`, `ListedDisc`, `DiscKind` and `ConsoleBoot`; probes collected from `disc/family/`. No older disc system moves (§6.3) | `disc/family.rs`, `library.rs`, `launch.rs`, `settings_key.rs`, `layout.rs`, `loading.rs`, `library_view.rs`, `game_switch.rs`, `game_list.rs`, `shell.rs`, `status.rs` | Nothing of the older systems. A declared family writes 42 places less | §6.3 | A disc family: 42 places become one field and, if it needs one, a probe |

Note of 2026-12-24 on the order: step 7 goes ahead of steps 4 and 5. Until those
are done, firmware stays on the rows of `Slot`, and `Launch::Family` keeps the
borrowed layout.

Note of 2026-12-24 on step 7: it is two pull requests. The first has the common
start with Game.com alone: `crates/top-runtime/src/start.rs`, `family.rs` in
both crates, and `Launch::Family`. The second moves Odyssey² and Intellivision,
and has the tools, the build script that collects the files, and the checks 2 and
3 of §10. Until it is on main, a family adds its row by hand, and a new entry of
the desktop may have a `Launch` variant of its own. The code differs from §2.5 in
these points:

- `StartError::Firmware` holds every missing image at once, as Game.com lists
  them today, and `StartError::NoSlot` is the refusal of ADR-0066 §3.3.
- `FamilyRuntime::check_medium` looks at one medium alone, because the player
  attaches a cartridge before anything starts.
- `FamilyDesktop::slots` has the places of ADR-0066 §2.8. Their names are messages
  of the catalogue, so they are in `top-app`.
- `Medium` has `Bytes` alone, and `built_in`, `canonical` and `medium_line` are
  left out, until a family needs them.

Note of 2026-12-25 on the second pull request of step 7. The Odyssey² moved, and
two build scripts collect `top-runtime/src/family/` and `top-app/src/family/`.
The code differs from §2.5, and from the note above, in these points:

- A family file exports a reference, `pub static RUNTIME: &dyn FamilyRuntime`, so
  that its type stays private. `DESKTOP` is the same.
- `FamilyDesktop::medium_line` is there now. `unused_firmware` and `achievements`
  joined it: the BIOS page leaves out the ROMs of The Voice until a game has it,
  and the family has achievement sets.
- `StartFacts` has the model, the modules and the firmware in use. An image that
  was taken by its content has no file there, and a log gives its digest.
- `FamilyRuntime::starts` tells a family with a start here from one that only
  lists its ports.
- `top_runtime::tool` is what the three tools share: the family by its key, the
  start of a cartridge with the default settings, and a frame with the digests of
  its picture and its sound. `top-run` and `top-bench` have `--family` for it. The
  sweep recognises the family of a file by itself.
- The Intellivision waits for step 8 of ADR-0066, because its board can be in a
  `.cfg` file beside the image. ColecoVision, Channel F and Virtual Boy follow in
  pull requests of their own.

Note of 2026-12-24 on step 5: its `ports` part comes with step 4a of ADR-0065.
That is the trait `FamilyRuntime` with its first method, in
`crates/top-runtime/src/family.rs`, and `PortDecl`: a path, a label and its
devices, each with an id, a label, and optional references to its
`DeviceControls` and its `DeviceKeys`. `check_ports` there is the comparison with
the session of §2.3. What remains of step 5 is `Layout::Declared` and the
generated parts. No older family moves.

**Step 3 as it was done, 2026-12-24.** It is wider than its row in the table:
every table of the desktop that a new cartridge family edits, and that has an
answer right for a new family, now gives that answer without a line.

| Table | Answer for a new family |
| --- | --- |
| Name beside a comparison, picker row, name in a sweep, performance recording | The declaration |
| Stages of the performance page | The common ones |
| Cheats, older controller profiles, enhanced PSG, achievements | None |
| Advance one frame | Runs one field; the older list names the families that step in the debugger |
| Bindings table | Borrowed; a new family declares its ports |
| Save file and state slots | `<key>-<game>.sav` and `<key>-<game>.slotN.state` |
| "Has a save" in the library | Those files |
| BIOS rows of its page | The slots whose key starts with `<key>-` |
| Settings page | The shader row only, until step 7 gives it options |
| Box shape, tag of a problem report | `Standard`, and `mark` |
| `top-libretro`, `top-run`, the sweep | Refused by name |

The compiler no longer stops at these tables, so a wrong default could pass
unseen. The snapshot file of a family holds most of these answers (line kinds `family`, `files`, `play`, `bios`, `page`, `options`), and
the tests fail for a family without it. The line `sample` describes a cartridge
for the test of the settings window. The older families keep their written
answers. `aliases`, `cover`, `report` and `parts` are not fields yet: no family
needs them.

There is no step 8. It was the keyboards, which are #3341 now (§2.7).

Step 1 is useful alone: it ends the silent merge. Steps 4, 5 and 6 are
independent. They can be *written* at the same time after step 3, and land one
after the other.

**Added to step 7 on 2026-12-24.** The headless runner has no start for
seven systems, because each start is written by hand. The step gives a start to
every family with a runtime file, through `FamilyStart::session()`:

- The Intellivision's start moves too, beside Game.com's and Odyssey²'s.
- `top-bench` uses the same table as `top-run` and the sweep. Its benches for one
  family stay.
- The three tools take two shared arguments: the family by `FamilyDecl::key`, and
  the folder of firmware files. A missing image is reported as "needs firmware",
  with the slot.
- Four systems are not reached by the step alone. ColecoVision, Magnavox Odyssey,
  Virtual Boy and PlayStation each need a declaration and a runtime file. The
  Odyssey also needs `built_in()`. The PlayStation needs step 9 before a disc is
  recognised; until then the family is named on the command line. An entry that
  lands before step 7 is moved afterwards.

**Later, after the present steps.**

- `Composition::device_can_stop` becomes a required method, without a default
  body, so that a machine that never answered the question does not compile
  (#4072, second half). The first half is on main (#4115, 737e134c5: an
  undeclared `RunFault` from `run_interval` ends the run with
  `StateError::IncompatibleOption(UNDECLARED_FAULT)`; `Execution::stop_device`
  without a recovery mark keeps the stop at its own cut and returns
  `RunOutcome::DeviceStopped` so machines that cannot save recovery in `Play`,
  such as a 32X with a Pro cartridge accelerator, continue to stop cleanly). At
  0dfe5b02b there were 43 implementations, 34 in library code, 24 of which gain
  an explicit `false`; count again when the step starts (53 implementations, 35
  without `device_can_stop`, at 8f726a33b). It is one pull request that changes
  every implementation, and it runs when few branches that add a composition are
  open.

**Turns.** Steps 1 to 7 and 9 all edit files that the desktop entry of a family
edits. Each asks the architecture guardian for the turn before its last rebase,
and names the open desktop entries that it will meet.

**Step 2 has a pass or fail rule.** The generated `mod` lines hold the path of
the checkout, and the shared build cache may take that as a difference. Measure
it: two worktrees at one commit, build the first, then the second. In the second
the cache must hit for `top-cart` and every crate above it as it does on main
before the step. If it does not, the same pull request uses one hand-written
`mod` line per layer instead, without asking again.

**Step 4 and #3401.** The step does not close that issue. It gives declared
families one catalogue: role, accepted images by hash, order of preference, and
one row on the page. #3401 keeps: images that must fit together, images that
stand in for each other, which are needed for a model or a region, packages of
many files under one hash, and one message for all systems that names role, model
and region. The separate catalogues of the older families stay with it too.

The hash of an image is also in the machine crate, which may not name
`top-families`. The test that compares both is in `top-content`: it is above the
machine layer, sees the machine crates through the facade `top-systems` (the
lint lets crates above that layer name the facade), and sees the declarations
through `top-cart`.

*Size rule in step 4.* `detected` takes an unverified file for a slot when no
other slot has that size. Odyssey² slots are left out by name; the general rule
leaves out every slot that takes only a known hash. The answer changes for no
slot. Eight slots accept unverified files, and among the hash-only slots only
Odyssey²'s (1,024 bytes) and the Atari 5200's (2,048) share a size with one of
them. 2,048 bytes is not unique anyway: three of the eight have it.

### 6.2 When the turn ends

| Family | The turn ends |
| --- | --- |
| Starts from a cartridge, a card, a package or a built-in entry | After steps 5 and 7, whichever is later. Step 5 waits for ADR-0065; step 7 does not wait for step 5 |
| Starts from a disc | After step 9 as well |
| Has a keypad or a keyboard | When #3341 is on main; the rest of its entry ends as above |

Until then the one-at-a-time rule stays. After step 1 a missed length can no
longer merge silently, and after step 5 most conflicts are gone.

The 24 older families have a data file from step 2 on. Their other code moves
only when someone changes it for another reason. No step converts them all.

### 6.3 Disc families (step 9)

Seven waiting families start from a disc: PlayStation, Saturn, Dreamcast, CD-i,
CD32, Pippin and Marty. PC-FX is the newest disc system on main (its variant of
`DiscFamily` was added last), so its code is the list. It never had one: the
places below were found by reading every line on main at `7e13a433f` that names
it.

**170 places in 43 files.** The appendix has each one.

| Class | Places | | Step | Places |
| --- | ---: | --- | --- | ---: |
| a, data | 27 | | 2 to 7, the same as a cartridge | 90 |
| b, a choice among shared behaviours | 34 | | **9, only for a disc** | **42** |
| c, real code, or a call to it | 52 | | #3287, storage of its own | 30 |
| d, a `match` to keep | 1 | | stays: debugger, movie door, README | 8 |
| e, the family list again | 56 | | | |

Not counted: tests of its own, the panels of its debugger, and its libretro
export, which is a separate core.

*What the list shows.*

- Half of the disc places say "PC-FX is one of the disc systems" in another
  enum: `DiscFamily`, `ListedDisc`, `DiscKind`, `ConsoleBoot`.
- PC-FX has no `Family`. Its games carry `Family::NeoGeoCd` as a placeholder, so
  eleven lines ask instead whether the game's key is one of PC-FX's. The 3DO does
  the same. That debt is
  [#3902](https://github.com/Tower-of-Power/topemu/issues/3902). A new console
  has a `Family` (§2.2) and needs none of them.
- Thirty places are its two memories. The common start takes **one** save file
  for a session, so a console with one memory of its own writes none of these.
  More than one, or one that is shared between games, is #3287 and not this
  step. A family that needs it takes a turn for those files only.

*The declaration.*

```rust
pub struct DiscDecl {
    /// Bytes at a fixed place in a data track. One match is enough.
    pub marks: &'static [DiscMark],
    /// Offered for a disc that has only audio tracks.
    pub audio: bool,
    /// The console starts without a disc, from the menu.
    pub empty: bool,
}
pub struct DiscMark {
    pub sector: u32,              // from INDEX 01 of the track
    pub at: u16,                  // in the 2,048 bytes of user data
    pub bytes: &'static [u8],
}
```

PC-FX would write
`marks: &[DiscMark { sector: 0, at: 0, bytes: b"PC-FX:Hu_CD-ROM" }]`,
`audio: true`, `empty: true`, and in `ContentDecl::own` the kinds `disc` and
`exe`.

*Evidence that is not a mark* is code, such as a file in the root directory, a
partition map or a marker in the second session. It goes in
`crates/top-content/src/disc/family/<slug>.rs`, which is collected like the other
two directories. The file exports one function, which reads user data or raw
sectors and answers yes or no. What it learns beyond that is not carried along:
the family reads its boot record again in `prepare`. So `DiscEvidence` gets no
field for each family.

*The rule.*

1. Every data track is looked at, for marks first and then with the family's
   function. A read error of the medium stops the import, as today.
2. One family found: it is the answer. Two or more: `Ambiguous`, and the player
   chooses in the dialog of today. The order is the six older families, then
   the declared ones by key.
3. A playlist belongs to the declared family of its first disc. Without one it
   is a Mega CD set, as today. This is PC-FX's rule with the name taken out.
4. A disc with only audio offers the systems of today in today's order, then the
   declared ones with `audio: true`.
5. An explicit choice of Mega CD for a disc of a declared family is refused, as
   for PC-FX.
6. The key is `<slug>-disc-<fingerprint>` and, without a disc, `<slug>-empty`
   (ADR-0066 K2, K5).

`DiscFamily::bit` uses the position in `ALL` instead of the variant's number,
and a constant check stops the build at more than 128.

*Not in this step.* No older disc system moves: the eight files in `listed/` and
their arms stay. `hashes::DiscKind` stays too: it lists what one online service
supports. Several drives, changing discs and swapping sets are what the session
and `MediaControl` offer.

*What it needs first.* PlayStation and CD-i discs have Mode 2 sectors. On that
commit `top-disc` can read them: `mode2::format` tells Mode 1, formless, Form 1
and Form 2 apart from the bytes of a frame, and `mode2::data` gives the user data.
`SectorKind` stays as it is, because its `Mode1` means "data" there. Two things
in `top-content` are missing:

- The CUE and CHD readers take only Mode 1 and audio tracks. The CHD reader
  refuses Mode 2 by name.
- The reader for probes (`mode1_payload` in `disc/family.rs`) checks only
  `SectorKind` and always takes bytes 16 to 2063. In a Form 1 sector the user data
  starts at byte 24, so a probe would get eight bytes of subheader first. It has
  to ask `mode2::format`.

The first family with such a disc brings both. A family whose discs are Mode 1
does not wait for them.

*Proof.*

| Test | Rule |
| --- | --- |
| Older discs | Recorded before the change: one synthetic disc for each older signature, for each pair of two, audio only, empty, and data without a signature. Family, candidates and their order, diagnostics, library row and offered systems are the same afterwards |
| Marks table | No mark is part of another family's mark, and each has eight bytes or more |
| Foreign disc | Each declared family's mark together with each older signature is `Ambiguous` |
| Test family | A family that exists only in the test, with a mark and `empty: true`, gets a library row, a key, a menu item, a place in the dialog, and starts |

**Entries without a file.** ADR-0066 answers them. A built-in entry (Magnavox
Odyssey) or an imported package (Zeebo) is content like any other: the family
declares it (§2.3), `prepare` gets it, and step 7 is enough. Neither needs this
step.

## 7. What a new family writes

| File | Content |
| --- | --- |
| `crates/top-families/src/family/<slug>.rs` | The declaration |
| `crates/top-runtime/src/family/<slug>.rs` | Firmware search, start, options, session glue, built-in entries |
| `apps/top-app/src/family/<slug>.rs` | Only if it has words of its own: pages, medium line, failure texts |
| `crates/top-content/src/disc/family/<slug>.rs` | Only if a mark cannot identify its disc |
| `locales/<lang>/<slug>.ftl` and `.lock` | Texts, as today |
| `docs/compatibility/<slug>.md` | Its page, as today |
| Snapshot files | Its names and its detection |

**Lines outside the family's files: zero in code, one in `README.md`** (the
systems table). The compatibility index goes: the folder is the index. The
machine crate's line in `crates/top-systems` and its session module come earlier,
with the machine, and are not part of the desktop entry. The `DeviceControls` of
its controllers are in the session module.

### 7.1 Game.com

```rust
// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Game.com Pocket Pro (ADR-0052).
use crate::*;

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "tiger.gamecom",
    label: "Tiger - Game.com",
    short: "Game.com",
    mark: "GCOM",
    colour: Colour::Rgb(150, 172, 104),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gamecom",
    label: "Game.com",
    claims: Claims {
        extensions: &["tgc"],
        // A cartridge of 256 KiB or less and a partial dump of 1.75 MiB
        // start with the header.
        marks: &[Mark { at: 5, bytes: b"TigerDMGC" }],
        name: Name::Holds,
        database: true,
        ..Claims::BASE
    },
    firmware: &[
        FirmwareSlot {
            key: "gamecom-internal",
            label: "Game.com internal ROM",
            note: "Needed to run Game.com games.",
            images: &[FirmwareImage {
                revision: "Stock",
                len: 0x1000,
                sha1: "03368237e8fed4a8724f3b4a1596cf4b17c96d33",
            }],
        },
        FirmwareSlot {
            key: "gamecom-system",
            label: "Game.com system ROM",
            note: "Needed to run Game.com games.",
            images: &[FirmwareImage {
                revision: "Stock",
                len: 0x4_0000,
                sha1: "97f782e72d738f4d7b861363266bf46b438d9b50",
            }],
        },
    ],
    ..FamilyDecl::BASE
};
```

`ContentDecl::BASE` is one cartridge with the bare key, so the file does not
name it. Its second slot, `cartridge.2`, is step 7 of ADR-0066 and adds
`content: ContentDecl { slots: &[…], ..ContentDecl::BASE }`. The buttons stay
where they are today (§2.3).

### 7.2 Odyssey² / Videopac

```rust
// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey², Philips Videopac and the Brazilian Odyssey (ADR-0048).
use crate::*;

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "magnavox.odyssey2",
    label: "Magnavox / Philips - Odyssey² / Videopac",
    short: "Odyssey²",
    mark: "O²",
    colour: Colour::Rgb(206, 170, 108),
    report: Report::Tag("O2"),
    aliases: &["Odyssey² / Videopac"],
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "odyssey2",
    label: "Odyssey² / Videopac",
    parts: Some("Console (8048, 8244 / 8245)"),
    // A dump is program code from its first byte: there is no mark.
    claims: Claims { extensions: &["o2"], ..Claims::BASE },
    firmware: &[
        FirmwareSlot {
            key: "odyssey2-firmware",
            label: "Odyssey² / Videopac G7000 firmware",
            note: "Required 1,024-byte processor ROM of the Odyssey², the Videopac G7000 and the Brazilian Odyssey.",
            images: &[FirmwareImage {
                revision: "Odyssey² / G7000",
                len: 1024,
                sha1: "b2e1955d957a475de2411770452eff4ea19f4cee",
            }],
        },
        FirmwareSlot {
            key: "odyssey2-c52-firmware",
            label: "Videopac C52 firmware",
            note: "Required 1,024-byte processor ROM of the Philips C52.",
            images: &[FirmwareImage {
                revision: "C52",
                len: 1024,
                sha1: "a6120aed50831c9c0d95dbdf707820f601d9452e",
            }],
        },
        FirmwareSlot {
            key: "odyssey2-characters",
            label: "Odyssey² / Videopac character ROM",
            note: "Required 512-byte character ROM of the video chip, for every Odyssey² and Videopac.",
            images: &[FirmwareImage {
                revision: "8244 / 8245",
                len: 512,
                sha1: "415382715455b47b69401b3d60bd8f0036dd7fef",
            }],
        },
    ],
    ..FamilyDecl::BASE
};
```

Its joysticks and its keyboard keep their code of today until ADR-0065 or #3341
moves them.

## 8. Costs

| Cost | Size | Answer |
| --- | --- | --- |
| Rebuilds | An edit to any declaration rebuilds `top-cart` and the 41 workspace packages above it (counted with `cargo metadata`). Today an edit to a BIOS note rebuilds only `top-app` | A family's entry already edits `identify.rs`, with the same reach. Later edits to texts are rare. Moving identification out of `top-cart` would shorten it, and is not part of this |
| First build | One small crate and two more build scripts. **UNVERIFIED** | Measure in step 2 |
| Binary size | 34 constant rows and one table per trait. Expected to be a few tens of KiB at most. **UNVERIFIED** | Measure in steps 2 and 7 |
| Formatting | `cargo fmt` does not follow `mod` lines written by a build script; `family.rs` in `top-host-api` keeps its `mod` lines by hand for that reason | `tools/arch_lint.py` runs `rustfmt --check` on the collected directories |
| Editor support | Go-to-definition on a generated enum opens a generated file. **UNVERIFIED** in the editors used here | The module header says where the files are |
| Absolute paths | The generated `mod` lines carry the checkout's path. The effect on shared build caches is **UNVERIFIED** | Step 2 measures it with a pass or fail rule (§6.1) |
| Reading | `match family` shows every answer on one screen; a table does not | Snapshot files show one family at a time, which a `match` does not |
| Lost compiler errors | A new family no longer stops the build at every `match` | Each default is the safe answer: no cheats, no achievements, refused by hosts that do not run it. An empty required field does not compile |
| A hash in two places | Firmware hashes are also in the machine crate, which the declaration cannot name | One test in `top-content` compares them (§6.1) |
| The sweep links `top-runtime` | More to build for that tool. **UNVERIFIED** | It is a tool, and it ends a list of refused families |

**Debugger:** nothing changes. `with_families!` lists chips as well as families,
and its rows name Rust types. It keeps its hand-written table and stays outside
this ADR.

**Translation tools:** nothing changes. `tools/i18n/sync.py` compares catalogue
files with each other. Ids built from a key exist today (`settings-bios-slot-…`).

**Saved states, determinism and speed:** none. No core crate reads a declaration
while a game runs, and no layout or tag changes.

## 9. Alternatives refused

| Alternative | Why not |
| --- | --- |
| Link-time registration (constructor sections, `inventory`-style crates) | It behaves differently per platform, can be dropped by the linker, and hides the order |
| One table file | It still needs a turn: neighbouring lines conflict (§2.1) |
| Associated constants in the session module | `top-cart` and `top-ui` are below `top-session` |
| A proc-macro crate | It would only list a directory. A build script does that without `syn` |
| TOML files read by the build script | A second language for the same data, a parser, and worse error messages. Rust constants are checked by type |
| A `Family` that is a string or a pointer to its declaration | Every place that rightly asks for one system would lose the compiler's check |
| The declarations inside `top-cart` | `top-ui` would depend on a chip crate to draw a sidebar |
| A build script that parses the constants, to sort or to generate `Slot` variants | It is fragile. Sorting is done by `const fn`, and `Slot::Own(Family, u8)` needs no names |
| Trait objects for the data too | Constant tables can be read in `const` code and by tests that loop over all families |
| Converting all 26 families at once | A large change with no user benefit, in the files that everyone edits |
| Moving the older resolvers into claims | Their order encodes evidence that took bug reports to find (§5.3) |
| Controls in the declaration too | ADR-0065 declares them. Two sources would disagree, and a table made now would be migrated again |
| Building sessions in `top-app` | Every other host would keep a list of families it cannot run |
| A field per family for what a disc probe learned | It would bring back a shared struct that every disc family edits |
| Only fixing the array lengths | It ends the silent merge, not the turn. It is step 1 |

## 10. Acceptance

1. The snapshots of step 1 are unedited after step 9.
2. A test family, added only as files in a temporary copy of the tree, appears
   in the sidebar, the settings, the picker and the BIOS page, and its device,
   declared once by its session, has a mapping page.
3. Two branches that each add a family merge without a conflict in code, in
   either order, and the result compiles.
4. No array of families, systems, slots, layouts, profiles or disc families has
   a written length.
5. No file outside a session module names a button of a declared family.
6. `top-run` and the sweep start every declared family, or name the firmware
   slot it lacks.
7. CONTRIBUTING describes the files of §7, and the turn rule ends as in §6.2.

Numbers 2 and 3 need a whole build of the desktop. They run **once**, at step 7,
on a turn for measurements that the architecture guardian places, and not in the
worktree of the step.

## 11. Questions and answers

The architecture guardian answered on 2026-12-24.

| | Question | Answer |
| --- | --- | --- |
| Q1 | May a library crate hold data about systems? | Yes, `top-families` only, by name in CONTRIBUTING, with the limits of §2.2 |
| Q2 | Generated `mod` lines, or one hand-written line per layer? | Generated, if step 2 passes its rule. Otherwise the hand-written line, in the same pull request |
| Q3 | Two directories, or a `Family` for the eight listed systems? | Two directories. `listed/` is frozen |
| Q4 | Should Game.com's extension yield to another system's mark, as Odyssey²'s does? | Yes, in its own pull request after step 6. `Name::Holds` exists only to keep today's answer |
| Q5 | Do families wait for these steps? | No. One family at a time continues, and each rebases as §6.1 says |
| Q6 | Who delivers the disc list? | This ADR, from PC-FX (§6.3) |
| Q7 | Does the README line stay? | Yes |

## Appendix: every registration place

Numbers are the lines given in the two pull requests, not lines on main. Classes
are those of §1.1. "Step" is the step of §6.1 after which a **new** family does
not write the place. "K" is #3341 (§2.7), "S" is #3287, and "—" means that the
place stays. For the controls (step 5) and the keyboard (K) the two families
themselves keep their rows (§2.3).

### Cartridge families: Game.com and Odyssey²

**`crates/top-cart/src/identify.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ROM_EXTENSIONS` | 44 | 44 | a | 6 | the frozen list, then `claims.extensions` of every declaration |
| `identify`: the Mega Drive loader refuses the file | 142 | 145 | a | 6 | one loop over the claims, where the Game.com line stands |
| `Family` | 355 | 363 | e | 2 | generated from the file names |
| `Family::label` | 408 | 416 | a | 2 | `short` or `long_name` |
| `FamilyCandidates`: header mark, field | 548 | — | a | 6 | `marked: Option<Family>`, one field for all |
| `resolve_launch`: families with a mark | 599 | — | e | 6 | reads `marked` |
| `resolve_launch`: families the Power Base Converter refuses | 650 | 659 | e | 3 | the five families it does not refuse here are named instead |
| `strong_family_hint` | 875 | — | e | 6 | reads `marked` |
| `resolve_other`: dispatch | 886 | 901 | b | 6 | one call of `resolve_declared` |
| the family's own resolver | 952 | 993 | b | 6 | the shared rule with `Claims` as its input |
| the header mark, function | 1594 | — | a | 6 | `claims.marks` |
| `extension_family` | 1632 | 1670 | a | 6 | `claims.extensions` |
| `identify_family`: fills the mark | 1731 | — | a | 6 | the shared scan of `claims.marks` |
| test of the rule | 2029 | — | c | 6 | the family's detection snapshot |

**`crates/top-content/src/identify.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| test of the rule | — | 643 | c | 6 | the family's detection snapshot |

**`crates/top-content/src/firmware.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| module docs: list of slots | 35 | — | e | 4 | deleted |
| module line | 318 | 327 | e | 4 | collected from the declaration |
| `Slot` variants | 365 | 373 | a | 4 | `Slot::Own(Family, u8)` |
| `Slot::ALL` length | 382 | — | e | 1 | a slice |
| `Slot::ALL` rows | 405 | 416 | e | 4 | legacy rows, then `firmware` of every declaration |
| `Slot::key` | 435 | 449 | a | 4 | `FirmwareSlot::key` |
| `Slot::size` | 459 | 476 | a | 4 | the lengths of `images` |
| `Slot::is_odyssey2` | — | 493 | e | 4 | deleted; its three readers use "hash only" |
| `Dump::identify` | 938 | 965 | b | 4 | one lookup by length and hash |
| `validate_slot`: accepted by hash only | 966 | 986 | b | 4 | always true for a declared row |
| `candidates`: accepted by hash only | 1128 | 1143 | b | 4 | the same rule |
| `detected`: does not compete for a size | — | 1196 | b | 4 | true of every hash-only row |

**`crates/top-runtime/src/config.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| import or module line | 18 | 21 | e | 5 | deleted |
| field, every game | 226 | 218 | a | 5 | none: a declared device has no table |
| field, one game | 282 | — | a | 5 | none |
| default, every game | 340 | 340 | a | 5 | `Hint` (ADR-0065) |
| default, one game | 365 | — | a | 5 | none |
| `bindings` | 398 | 400 | e | 5 | none |
| `bindings_mut` | 422 | 425 | e | 5 | none |
| `game_bindings` | 447 | 451 | e | 5 | none |
| `game_bindings_mut` | 471 | 476 | e | 5 | none |

**`crates/top-runtime/src/content.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `CARTRIDGE_SYSTEMS` length | 20 | — | e | 1 | a slice |
| `CARTRIDGE_SYSTEMS` row | 42 | 40 | a | 3 | frozen rows, then declared families |
| `family_key` | 86 | 88 | a | 2 | `FamilyDecl::key` |
| `family_choice` | 131 | 134 | e | 3 | search by `key` |

**`crates/top-runtime/src/input.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| module lines | — | 13 | e | K | collected from the directory |
| `Layout` | 137 | 143 | a | 5 | `Layout::Declared` |
| `Layout::ALL` length | 142 | — | e | 1 | a slice |
| `Layout::ALL` row | 161 | 167 | e | 5 | none |
| `Layout::ports` | 173 | — | a | 5 | `PortSet` |
| `Layout::config_keys` | 199 | 206 | a | 5 | none |
| `Hint` (ADR-0065) | 252 | 244 | a | 5 | `Hint` (ADR-0065) |
| default controls, function | 532 | 475 | a | 5 | `Hint` (ADR-0065) |
| `Input`: the family's state | — | 1202 | c | K | state of the common key panel |
| `Input::for_layout` | — | 1249 | c | K | the same |
| `Input::reads_matrix` | — | 1260 | c | K | `PortSet::keys` answers |
| `Input::loaded` | — | 1349 | c | K | the common key panel |
| `Input::latch` | — | 1434 | c | K | the common key event |

**`crates/top-runtime/src/input/profiles.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `Profile` | — | 51 | a | K | none |
| `Profile::ALL` | — | 90 | e | K | none |
| `Profile::name` | — | 130 | a | K | none |
| `Profile::key` | — | 171 | a | K | made from `key` |
| `Profile::actions` | — | 263 | a | K | `DeviceKeys::keys` |

**`crates/top-runtime/src/launch/mod.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| module line | 9 | 15 | e | 7 | collected from the directory |

**`crates/top-runtime/src/session.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `runtime_rewind!` row | 123 | — | c | 7 | moves to the family's runtime file |
| `RuntimeSession` implementation | 2598 | — | c | 7 | moves to the family's runtime file |

**`crates/top-runtime/src/driver.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| command dispatch | — | 1253 | c | K | one arm for the common command |

**`crates/top-runtime/src/lib.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `Command` | — | 180 | c | K | one common command |

**`crates/top-runtime/src/bench/stage.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `seat_command` | — | 1410 | c | K | one arm for the common command |

**`crates/top-runtime/src/movie/deck.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `door`: which commands a movie records | — | 238 | d | K | stays exhaustive over `Command` |

**`crates/top-session/src/gamecom/mod.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| exports | 38 | — | c | — | the family's own file already |
| imports | 42 | — | c | — | the family's own file already |
| button bits | 381 | — | c | — | the family's own file already |
| option labels | 564 | — | c | — | the family's own file already |
| choice labels | 574 | — | c | — | the family's own file already |

**`crates/top-ui/src/game_list/systems.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `System` | 55 | 56 | e | 2 | generated from the file names |
| `ROWS` length | 83 | — | e | 1 | a slice |
| `CATALOG` length | 332 | — | e | 1 | a slice |
| `System::info` | 320 | 170 | a | 2 | `SystemDecl` |
| `ROWS` row | 117 | 94 | e | 2 | generated, sorted by label |
| `CATALOG` row | 364 | 349 | e | 2 | the rows with `settings: true` |

**`crates/top-ui/src/game_list/cover.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `BoxAspect::of` | 68 | 69 | a | 3 | `SystemDecl::cover` |
| `system_of` | 113 | 115 | a | 3 | `short`, `label` and `aliases` |
| test list | 509 | 495 | e | 3 | loops over every system |

**`crates/top-ui/src/game_list/sidebar/content.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `report_system` | 1129 | 1130 | a | 3 | `mark`, or `report` when it differs |

**`crates/top-ui/src/keypad.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `KeypadKind` | — | 49 | a | K | one panel for every `DeviceKeys` |
| rows | — | 129 | a | K | `DeviceKeys::rows` |
| columns | — | 136 | a | K | `DeviceKeys::rows` |
| key size | — | 143 | b | K | `DeviceKeys::size` |
| place | — | 152 | b | K | `DeviceKeys::size` |
| title | — | 159 | a | K | a string id made from `key` |
| marks | — | 171 | a | K | `DeviceKeys::rows` |
| window id | — | 344 | a | K | made from `key` |
| test | — | 606 | c | K | every key of every declared keyboard is offered once |

**`crates/top-libretro/src/ffi.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| refused families | 308 | 323 | e | 3 | a catch-all arm that refuses by name |

**`apps/top-app/src/bios.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `bios_row_belongs_to` | 999 | 1000 | e | 4 | the slot knows its family |
| `slot_label` | 1080 | 1083 | a | 4 | `FirmwareSlot::{label, note}` |

**`apps/top-app/src/desktop/a5200.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ODYSSEY2_OVERLAY_KEY` | — | 59 | a | K | made from `key` |
| `overlay_key` | — | 65 | a | K | made from `key` |
| `keys_command` | — | 76 | c | K | the common command |
| `keypad` | — | 103 | b | K | the device has keys |

**`apps/top-app/src/desktop/cheats.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `cheat_system`: none | 50 | 50 | b | 3 | a default of `None` |

**`apps/top-app/src/desktop/compare.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `system_name` | 384 | 388 | e | 3 | `Family::label` |

**`apps/top-app/src/desktop/controls.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `input_layout` | 293 | 292 | b | 5 | the default, `Layout::Declared` |
| `sc_capture` | — | 334 | b | K | the device has keys |

**`apps/top-app/src/desktop/game_runtime.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| frame-by-frame advance | 886 | 894 | b | 7 | the default; a family with an instruction debugger is listed |

**`apps/top-app/src/desktop/input_profiles.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ports` | — | 36 | b | K | none |
| `group` | — | 164 | a | K | the label |
| `compatible_profiles` | 251 | 241 | b | K | none |
| `capture_device` | — | 514 | b | K | the reserved-key rule of every declared keyboard |

**`apps/top-app/src/desktop/layout.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| the keyboard-capture title | — | 127 | b | K | the device has keys |

**`apps/top-app/src/desktop/library_data/hashes.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| "has a saved state" filter | 473 | 476 | a | 7 | `key` |

**`apps/top-app/src/desktop/library_details.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `save_files` | 222 | 223 | a | 7 | made from `key` |
| `read_board` | — | 252 | c | 7 | `FamilyDesktop::medium_line` |

**`apps/top-app/src/desktop/library_view_tests.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| test list, `System` to `Family` | 830 | 831 | e | 2 | loops over every family |

**`apps/top-app/src/desktop/performance.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `performance::System` | 28 | 40 | e | 3 | `Own(Family)` |
| `for_game` | 66 | 78 | e | 3 | `Own(family)` |
| `includes` | 115 | 119 | b | 3 | the five common stages |
| `label` | — | 238 | a | 3 | `FamilyDecl::parts` |
| key of the history file | 660 | 662 | e | 3 | `family_key`, with the two exceptions of §4 |

**`apps/top-app/src/desktop/settings_ui.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| cartridge page | — | 735 | c | 7 | `FamilyDesktop::medium_line` |
| which game a changed setting reaches | — | 979 | a | 7 | the prefix `key` |

**`apps/top-app/src/headless.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| dispatch | 658 | 646 | c | 7 | one lookup in the entry table |
| headless launch | 1054 | 1079 | c | 7 | one function; the family gives the session |

**`apps/top-app/src/launch.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| module line | 42 | 55 | e | 7 | collected from the directory |
| `Launch` | 430 | 432 | e | 7 | `Launch::Family(Box<dyn FamilyStart>)` |
| `sms_settings` | 797 | 800 | e | 3 | catch-all: not a Sega 8-bit family |
| stage a file | 1862 | 1871 | c | 7 | one lookup in the entry table |
| `diagnostic_media` | 2515 | 2529 | c | 7 | `FamilyStart::facts` |
| `achievement_media`: none | 2882 | 2893 | b | 3 | a default of `None` |
| `md`: none | 3144 | 3156 | e | 3 | a default of `None` |
| `enhanced_psg`: none | 3178 | 3191 | e | 3 | a default of `false` |
| start the runtime | 3317 | 3352 | c | 7 | `FamilyStart::spawn` |

**`apps/top-app/src/library.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| button names | 1282 | — | a | 5 | `ControlSpec` |
| `binding_section` | 1401 | 1411 | a | 5 | `ControlSpec` |
| `port_title` | 1483 | 1473 | a | 5 | `PortSet` |
| layouts without a choice of device | 1659 | 1672 | b | 5 | `PortSet::devices` |

**`apps/top-app/src/library/cache.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| families the cache can hold | 258 | 254 | e | 2 | search by `key` |

**`apps/top-app/src/load_error.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ProblemKind` | 44 | 46 | c | 7 | `Family(Family, StartError)` |
| texts | 245 | 248 | c | 7 | one arm each |
| firmware text | 409 | 446 | c | 7 | `FamilyDesktop::problem`; `None` uses a shared text |
| constructors | 790 | 840 | c | 7 | one constructor |
| test list | 1906 | — | e | 7 | loops over the declared families |

**`apps/top-app/src/shading.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `shader_key` | 66 | 67 | e | 2 | `"shader."` and the system key |
| `system_for_family` | 287 | 289 | e | 2 | generated |
| settings page: struct field | 321 | 324 | c | 7 | one map, `System` to page |
| settings page: local | 408 | 412 | c | 7 | the same map |
| settings page: struct expression | 476 | — | c | 7 | the same map |
| settings page: function | 585 | 603 | c | 7 | `FamilyRuntime::options`, `FamilyDesktop::arrange` |
| settings page: `resolve` | 917 | 935 | c | 7 | the same map |
| test list | 1138 | 1159 | e | 7 | loops over the declared families |

**`tools/compat-sweep/src/main.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| usage text | — | 24 | e | 3 | built from the families |
| `--family` | — | 140 | e | 3 | search by `key` |
| `name` | 538 | 540 | e | 3 | `family_key` |
| `route`: skipped families | 579 | 583 | e | 3 | catch-all: unsupported |

**`tools/top-run/src/main.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| refused families, first match | 147 | 149 | e | 3 | the four families it runs are listed instead |
| refused families, second match | 166 | — | e | 3 | the same function |

**`README.md`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| systems table | 19 | — | a | — | stays a line in the README (§7) |
| note under the table | 23 | — | a | — | stays a line in the README (§7) |

**`docs/compatibility/README.md`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| index row | 23 | — | e | 7 | deleted: the folder is the index |

### Disc family: PC-FX

Numbers are lines on main at `7e13a433f`. A row covers the lines that stand
together with it.

**`crates/top-content/src/disc/family.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| module line and exports | 241 | e | 9 | collected from the directory |
| `DiscFamily` | 254 | e | 9 | `DiscFamily::Own(Family)` |
| `DiscFamily::ALL` row | 264 | e | 9 | the six rows, then families with `disc` |
| `DiscFamily::label` | 280 | a | 9 | `FamilyDecl::label` |
| `DiscEvidence`: the family's field | 506 | c | 9 | none: the family reads its record again when it starts |
| `no_data`: the field | 632 | c | 9 | none |
| `identify_tracks`: probe call | 683 | b | 9 | one loop over marks and probes |
| `identify_tracks`: candidate bit | 690 | e | 9 | the same loop |

**`crates/top-content/src/disc/mod.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| exports | 144 | e | 9 | none |

**`crates/top-content/src/lib.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| module line of the program reader | 49 | c | — | the family's own file already |
| exports | 69 | e | 9 | none |

**`crates/top-content/src/firmware.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| module line of the firmware list | 328 | e | 4 | `FamilyDecl::firmware` |

**`crates/top-runtime/src/config.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| field, every game | 244 | a | 5 | none: a declared device has no table |
| field, one game | 300 | a | 5 | none |
| default, every game | 352 | a | 5 | `Hint` (ADR-0065) |
| default, one game | 378 | a | 5 | none |
| `bindings` | 412 | e | 5 | none |
| `bindings_mut` | 437 | e | 5 | none |
| `game_bindings` | 463 | e | 5 | none |
| `game_bindings_mut` | 488 | e | 5 | none |

**`crates/top-runtime/src/input.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `Layout` | 133 | a | 5 | `Layout::Declared` |
| `Layout::ALL` row | 163 | e | 5 | none |
| `Layout::config_keys` | 202 | a | 5 | none |
| `Layout::defaults` | 220 | a | 5 | `Hint` (ADR-0065) |
| `latch`: switches above the pad buttons | 1466 | b | 5 | action bits 16 and up |
| `latch`: the mouse | 1724 | c | 5 | `ControlKind::Relative` |

**`crates/top-runtime/src/input/profiles.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `Profile` | 44 | a | 5 | none: a declared device has no profile |
| `Profile::ALL` | 86 | e | 5 | none |
| `Profile::name` | 126 | a | 5 | none |
| `Profile::key` | 167 | a | 5 | none |
| `Profile::attached` | 215 | b | 5 | none |
| `Profile::actions` | 288 | a | 5 | `ControlSpec` |

**`crates/top-runtime/src/lib.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| module line | 45 | e | 7 | collected from the directory |
| exports | 77 | e | 7 | none |
| `Command`: count activity for a panel | 138 | c | — | family debugger, outside this ADR |
| `Command`: export the memory card | 197 | c | S | #3287 |

**`crates/top-runtime/src/session.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `runtime_rewind!` row | 115 | c | 7 | moves to the family's runtime file |
| `RuntimeSession`: three storage methods | 601 | c | S | #3287 |
| `RuntimeSession`: export the memory card | 679 | c | S | #3287 |

**`crates/top-runtime/src/driver.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `AuxiliarySave` | 62 | c | S | #3287 |
| `SavePath` | 71 | c | S | #3287 |
| `start` | 86 | c | S | #3287 |
| `open_save` | 169 | c | S | #3287 |
| `open_session_with` | 275 | c | S | #3287 |
| `open_auxiliary` and `open_pcfx_backup` | 394 | c | S | #3287 |
| `command`: count activity | 1206 | c | — | family debugger, outside this ADR |
| `command`: export the memory card | 1264 | c | S | #3287 |
| `offer` | 2747 | c | S | #3287 |
| `acknowledge` | 2805 | c | S | #3287 |

**`crates/top-runtime/src/io_worker.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `SaveSource` | 26 | c | S | #3287 |
| two start functions | 59 | c | S | #3287 |

**`crates/top-runtime/src/io_worker/ngcd_card.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `ProfileCard`: field and open | 66 | c | S | #3287 |
| `open_store` | 96 | c | S | #3287 |
| length error | 157 | c | S | #3287 |
| `replace_locked` | 216 | c | S | #3287 |
| conflict text | 291 | c | S | #3287 |

**`crates/top-runtime/src/movie/deck.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `door`: which commands a movie records | 221 | d | — | stays exhaustive over `Command` |

**`crates/top-runtime/src/performance.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| stages of the family | 26 | a | 3 | the five common stages |
| length of a field | 40 | a | 3 | the session's frame rate |

**`crates/top-ui/src/game_list.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `ConsoleBoot` | 226 | e | 9 | `ConsoleBoot::Own(Family)` |
| `ConsoleBoot::ALL` | 236 | e | 9 | the five rows, then families with `empty` |
| `message_id` | 247 | a | 9 | made from `key` |

**`crates/top-ui/src/game_list/cover.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `BoxAspect::of` | 86 | a | 3 | `SystemDecl::cover` |
| `system_of` | 134 | a | 3 | `short`, `label` and `aliases` |

**`crates/top-ui/src/game_list/sidebar/content.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `report_system` | 1146 | a | 3 | `mark`, or `report` when it differs |

**`crates/top-ui/src/game_list/systems.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `System` | 50 | e | 2 | generated from the file names |
| `ROWS` row | 98 | e | 2 | generated, sorted by label |
| `System::info` | 135 | a | 2 | `SystemDecl` |
| `CATALOG` row | 353 | e | 2 | the rows with `settings: true` |

**`crates/top-ui/src/shell.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `debugger_available` | 205 | b | 9 | no debugger, unless the family has one |
| `events_available` | 236 | b | 9 | the same |
| `ShellCommand`: export the memory card | 377 | c | S | #3287 |
| `ShellCommand`: start the console | 380 | e | 9 | `StartConsole(ConsoleBoot)` |
| disc menu | 2441 | b | 9 | one arm |
| memory-card menu | 2487 | c | S | #3287 |
| `console_command` | 3480 | e | 9 | none |

**`crates/top-ui/src/shell/status.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `DiscKind` | 203 | e | 9 | `DiscKind::Own(Family)` |
| `supports_rewind` | 220 | b | 9 | one arm, true |
| `debugger_notice` | 231 | b | 9 | one arm, none |

**`tools/top-run/src/ngcd.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| refused disc families | 201 | e | 3 | a catch-all arm that refuses by name |

**`apps/top-app/src/bios.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `pcfx_board`: slot by key | 24 | a | 4 | `FirmwareSlot::key` |
| `Picker` | 549 | e | 4 | `Slot::Own` |
| `edit` | 664 | e | 4 | the same |
| `show_picker` | 705 | e | 4 | the same |
| `choose` | 737 | b | 4 | one check by length and hash |
| `store` | 803 | e | 4 | search by key |
| `bios_row_belongs_to` | 984 | e | 4 | the slot knows its family |
| `snapshot`: rows | 1150 | e | 4 | one loop over the slots |

**`apps/top-app/src/desktop.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `is_pcfx` | 781 | e | 7 | the family of the running game |
| `input_layout` | 805 | b | 5 | the default, `Layout::Declared` |
| `poll_choices`: file for the card | 1505 | c | S | #3287 |
| `about`: rewind note | 1705 | b | 9 | one arm |
| command: export the card | 1997 | c | S | #3287 |
| command: start the console | 2001 | e | 9 | one arm |

**`apps/top-app/src/desktop/bram.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `choose_bram`: file name | 41 | a | S | #3287 |
| two functions of the card | 55 | c | S | #3287 |
| `bram_choice` | 108 | c | S | #3287 |
| `refuse_live_backup` | 129 | c | S | #3287 |

**`apps/top-app/src/desktop/cheats.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `sync_cheats`: none | 421 | b | 3 | a default of `None` |

**`apps/top-app/src/desktop/compare.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `system_name` | 361 | e | 3 | `Family::label` |
| name of the storage | 403 | a | S | #3287 |
| `shared_store` | 423 | b | S | #3287 |
| `staged_store` | 435 | b | S | #3287 |

**`apps/top-app/src/desktop/controls.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `relative_mouse` | 375 | b | 5 | a device with `ControlKind::Relative` |
| `game_family`: excluded by key | 939 | e | 7 | the family of the running game |
| `game_system` | 978 | e | 7 | the same |
| `controls_page`: port options | 1154 | b | 5 | `PortSet::devices` |
| `controls_page`: device without a pad page | 1251 | b | 5 | the page of ADR-0065 |
| `reset_game_input` | 1876 | b | 5 | keys that start with `input.` |

**`apps/top-app/src/desktop/game_runtime.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| ask for the activity counts | 293 | c | — | family debugger, outside this ADR |

**`apps/top-app/src/desktop/game_switch.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| title of the game | 536 | c | 7 | `FamilyStart::facts` |
| hash for cheats | 555 | b | 7 | the medium of ADR-0066 |
| started without a disc | 595 | b | 7 | the media list is empty |
| publish symbols | 711 | c | — | family debugger, outside this ADR |
| `start_options`: layout | 746 | b | 5 | the default, `Layout::Declared` |
| `staged_disc` | 1241 | c | 9 | one arm from `FamilyStart::facts` |

**`apps/top-app/src/desktop/input_profiles.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `group` | 162 | a | 5 | none |
| `compatible_profiles` | 239 | b | 5 | none |
| `pad_layout` | 286 | b | 5 | none |
| `standard_pad` | 302 | b | 5 | none |

**`apps/top-app/src/desktop/layout.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| systems offered for an audio disc | 1541 | e | 9 | the list, then families with `audio` |

**`apps/top-app/src/desktop/library_view.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `system_label` | 43 | e | 9 | one arm |
| `catalogue_system` | 248 | e | 9 | one arm |

**`apps/top-app/src/desktop/library_view_tests.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| test list, `System` to disc | 849 | e | 2 | loops over every system |

**`apps/top-app/src/desktop/loading.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| start the console | 458 | c | 9 | one function for every declared family |

**`apps/top-app/src/desktop/performance.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `performance::System` | 37 | e | 3 | `Own(Family)` |
| `for_game` | 45 | e | 3 | `Own(family)` |
| `includes` | 96 | b | 3 | the five common stages |
| `view`: length of a field | 442 | b | 3 | the session's frame rate |
| key of the history file | 636 | e | 3 | `FamilyDecl::key` |

**`apps/top-app/src/desktop/settings_ui.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `refresh_cartridge_page`: none | 584 | b | 7 | the default |
| `apply`: port choice of one game | 1130 | b | 5 | `PortSet::set_device` |
| `running_system` | 1333 | e | 7 | the family of the running game |

**`apps/top-app/src/headless.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `open`: which files are discs | 580 | e | 9 | the content kind of ADR-0066 |
| headless launch | 823 | c | 7 | one function; the family gives the session |

**`apps/top-app/src/launch.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| module lines | 60 | e | 7 | collected from the directory |
| `is_single_rom`: a program file | 270 | b | 9 | `Claims::extensions` and a mark |
| `Launch` | 421 | e | 7 | `Launch::Family(Box<dyn FamilyStart>)` |
| `stage_game_traced`: a program file | 954 | c | 9 | `Claims::extensions` and a mark |
| `stage_disc`: a playlist of the family | 1077 | b | 9 | the family of the first disc, when it is declared |
| `stage_disc`: "open it again" text | 1141 | e | 9 | one text with the label |
| `stage_disc`: not an explicit Mega CD | 1150 | e | 9 | any family but the older three |
| `stage_selected_disc` | 1273 | c | 9 | one arm, `Own` |
| `diagnostic_media` | 2496 | c | 7 | `FamilyStart::facts` |
| titles and card of a start | 2595 | c | 7 | `FamilyStart::facts` |
| two functions for symbols | 2603 | c | — | family debugger, outside this ADR |
| `system_label` | 2679 | e | 7 | `Family::label` |
| `achievement_media`: none | 2899 | b | 3 | a default of `None` |
| `md`: none | 3146 | e | 3 | a default of `None` |
| `enhanced_psg`: none | 3181 | e | 3 | a default of `false` |
| start the runtime | 3254 | c | 7 | `FamilyStart::spawn` |

**`apps/top-app/src/launch/settings_key.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| the key of a disc | 43 | c | 9 | `ContentDecl::own` (ADR-0066 K2) |

**`apps/top-app/src/library.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `ListedDisc` | 104 | e | 9 | `ListedDisc::Own(Family)` |
| `inspect_disc`: identified | 362 | e | 9 | one arm |
| `inspect_disc`: a playlist of the family | 397 | b | 9 | the family of the first disc, when it is declared |
| `classify`: a program file | 591 | c | 9 | `Claims::extensions` and a mark |
| `disc_system` | 647 | e | 9 | `Family::system` |
| button names | 1366 | a | 5 | `ControlSpec::label` |
| `binding_section` | 1414 | a | 5 | `ControlSpec` |
| `port_title`, two matches | 1474 | a | 5 | `PortSet` |
| ports with a choice of device | 1657 | b | 5 | `PortSet::devices` |
| test list | 3502 | c | 9 | the family's detection snapshot |

**`apps/top-app/src/shading.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| `shader_key` | 84 | e | 2 | `"shader."` and the system key |
| settings page: struct field | 305 | c | 7 | one map, `System` to page |
| settings page: rows | 437 | c | 7 | `FamilyRuntime::options` |
| settings page: struct expression | 471 | c | 7 | the same map |
| settings page: `resolve` | 916 | c | 7 | the same map |
| test list | 1165 | e | 7 | loops over the declared families |

**`apps/top-app/src/launch/pcfx.rs`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| a cartridge family as a placeholder | 664 | b | 2 | the family has its own `Family` |

**`README.md`**

| Place | Line | Class | Step | Afterwards |
| --- | ---: | --- | --- | --- |
| systems table | 15 | a | — | stays a line in the README (§7) |
