<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0064 — One declaration per family on the desktop

- Status: Proposed
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: the registration lists in the pull requests #3772 (Game.com) and
  #3849 (Odyssey² / Videopac); [ADR-0023](0023-i18n-fluent.md) §3
  (a directory of catalogue files), [ADR-0048](0048-odyssey2-family.md),
  [ADR-0052](0052-gamecom-family.md); "Family debugger extensions" and
  "Registering family, chip and library crates" in
  [CONTRIBUTING](../../CONTRIBUTING.md)
- Amends: the sentence in CONTRIBUTING that says what a library crate may name
  (§2.2)

Every statement about today's code was read at commit `d916a73a5`. Nothing here
was compiled, run or measured. What rests on that is marked **UNVERIFIED**.

## 0. Decision in brief

1. A family writes one data file, `crates/top-families/src/family/<slug>.rs`.
   A build script reads the directory. No list names the family again.
2. `Family` and the library's `System` stay closed enums. Their variants come
   from the file names. Every saved name comes from a string in the file, never
   from a variant or its position.
3. Real code stays code. It sits in one file per layer, collected the same way:
   `crates/top-runtime/src/family/<slug>.rs` and
   `apps/top-app/src/family/<slug>.rs`.
4. Other per-family enums (`Slot`, `Layout`, `Profile`, `KeypadKind`, `Launch`,
   `ProblemKind`, `Command`, `performance::System`) keep the variants they have
   and gain **one** open variant for all declared families.
5. Eight steps, each without a behaviour change. A cartridge family stops
   needing a turn after step 7, or after step 8 if its controller has a keypad
   or keyboard. Disc families need one more step, which has no list yet (§6.3).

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
Intellivision controllers have keypads too, so this is a common case.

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

CONTRIBUTING says a library "names no chip, family or machine". The lint does
not check that sentence; review does. It gains: "`top-families` is the
exception: it holds names and other data about systems, and no behaviour."

### 2.3 Types

```rust
/// One row of the library.
pub struct SystemDecl {
    pub key: &'static str,        // "tiger.gamecom"; also "shader.tiger.gamecom"
    pub label: &'static str,      // sidebar name; the visible order sorts by it
    pub short: &'static str,
    pub mark: &'static str,
    pub colour: Colour,           // Rgb(r, g, b), or a slot of the theme
    pub cover: Cover,             // Tall or Standard
    pub report: Report,           // tag and label of a problem report; `mark` if unset
    pub aliases: &'static [&'static str],  // more names in cover catalogues
    pub settings: bool,           // has a settings page and stands in pickers
}

/// What the desktop knows about a family that has its own files.
pub struct FamilyDecl {
    pub key: &'static str,        // "gamecom"; every other saved name follows
    pub label: &'static str,      // name in messages and in the system picker
    pub frame_cut: u8,
    pub parts: Option<&'static str>,       // the console, on the performance page
    pub claims: Claims,                    // §5
    pub firmware: &'static [FirmwareRow],
    pub controls: Controls,
    pub keyboard: Option<&'static Keyboard>,
}

pub struct FirmwareRow {
    pub key: &'static str,        // "gamecom-internal"
    pub label: &'static str,      // English; translated through the key
    pub note: &'static str,
    pub revision: &'static str,
    pub len: u64,
    pub sha1: &'static str,       // the only image the slot takes
}

pub enum Controls {
    Older,                        // the hand-written match, for the 24 older families
    Like(Family),                 // the pages and defaults of another family
    Own(&'static OwnControls),
}

pub struct OwnControls {
    pub ports: &'static [&'static str],        // one title per port
    pub rows: &'static [(Pad, &'static str)],  // page order
    pub defaults: Defaults,
}

pub enum Defaults {
    TwelveButtons,                          // the shared twelve-button set
    /// Per port and row, a USB usage. Saved as pad button, key, next row.
    PerRow(&'static [&'static [u16]]),
}

pub struct Keyboard {
    pub size: KeySize,                              // Pad or Wide
    pub rows: &'static [&'static [(&'static str, u8)]],  // printed mark, code
    pub keys: &'static [(u8, &'static str, u16)],   // code, name, USB usage
}
```

`SystemDecl::BASE` and `FamilyDecl::BASE` hold the defaults, and a file ends
with `..FamilyDecl::BASE`. A new field therefore touches no family file. Keys and
labels are empty in `BASE`, and the generated table refuses an empty one at
compile time.

`Pad` repeats the twelve names of `top_runtime::input::Button`, which saves
them through `serde`. One conversion in `top-runtime` joins the two.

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

Some older families break these rules (`bindings` for the Mega Drive, `sg1000`
against `sg` in the speed history). They keep their literal arms.

### 2.5 The code of a family

Each layer above has a directory of family files and an entry type. The same
short build script, included from one file, collects each directory.

```rust
// apps/top-app/src/family.rs. A family file exports `pub(crate) static ENTRY`.
pub(crate) trait FamilyEntry: Sync {
    fn stage(&self, request: &StageRequest<'_>) -> Result<FamilyStaged, Refusal>;
    fn headless(&self, config: &Config, key: &str, rom: &[u8]) -> io::Result<GameRuntime>;
    fn options(&self) -> (Vec<OptionCategory>, Vec<OptionDef>);
    fn cartridge_status(&self, _config: &Config, _key: &str, _rom: &[u8])
        -> Option<(String, bool)> { None }
}

/// A game ready to start; what `Launch::Family` holds.
pub(crate) trait FamilyStart: Send + Sync {
    fn spawn(&self, clock: BoxClock, options: RuntimeOptions, rom: Vec<u8>)
        -> io::Result<(Runtime, FrameReceiver)>;
    fn diagnostic(&self) -> FamilyDiagnostic;      // console name, firmware lines
}

/// A failure with words of its own, formatted again when the language changes.
pub(crate) trait FamilyProblem: fmt::Debug {
    fn text(&self, locale: &LocaleSnapshot) -> String;
    fn is_firmware(&self) -> bool { false }
}

// crates/top-runtime/src/family.rs. A family file exports `pub static HOOKS`
// and holds its `RuntimeSession` and rewind implementations.
pub struct RuntimeHooks {
    pub input: Option<fn() -> Box<dyn FamilyInput>>,   // only with a keyboard
}
```

Shared code then does once what every family copies today: the companion-disc
refusal, the file names, the seventeen fields of `Staged`, the headless runtime
with a silent audio device, and "no achievements, no Mega Drive settings, no
enhanced PSG".

`spawn` is generic over the clock today. `Clock` has two methods and is safe as
a trait object, so the entry takes a boxed one.

### 2.6 One open variant

| Enum | Variant | Table that replaces its arms |
| --- | --- | --- |
| `firmware::Slot` | `Own(Family, u8)` | `FamilyDecl::firmware[n]` |
| `input::Layout` | `Own(Family)` | `OwnControls` |
| `profiles::Profile` | `Own(Family)` | `Keyboard` |
| `KeypadKind` | `Own(Family)` | `Keyboard` |
| `performance::System` | `Own(Family)` | five common stages and `parts` |
| `Launch` | `Family(Box<dyn FamilyStart>)` | — |
| `ProblemKind` | `Family(Box<dyn FamilyProblem>)` | — |
| `runtime::Command` | `FamilyKeys(u64)` | — |

A `match` on these enums stays exhaustive. It has one arm for all declared
families, and a new family adds no arm.

## 3. What stays an enum

| Type | Form | Where its identity is saved | Stable name |
| --- | --- | --- | --- |
| `Family` | Closed, generated | Settings, cache, file names, through `family_key` | `FamilyDecl::key` |
| `System` | Closed, generated | Settings, shader keys, library view | `SystemDecl::key` |
| `Slot` | Closed plus `Own` | `[bios]` in the config | `FirmwareRow::key` |
| `Layout` | Closed plus `Own` | Config table names | `FamilyDecl::key` |
| `Profile` | Closed plus `Own` | Settings | `<key>-keyboard` |
| Movie manifest | A string, `Family::label()` | `RecordFromPowerOn::system` | `FamilyDecl::label` |

`Family` stays an enum because code above it is right to ask for one system by
name, and a misspelt variant must not compile. It is not `serde`, it has no
`repr`, and no code casts it to a number (searched). Its variant order may
change. `System` is used as an array index and as a map key, both only in
memory.

**Proof that no saved name changes.** Step 1 records the names of every family
and system in one snapshot file each: keys, labels, slot keys and sizes, config
table names, default bindings as saved, profile and shader keys, file stems, and
the text ids built from keys. Later steps may not edit a recorded line. The
files are per family, so a new family adds a file and changes none.

Two more tests cover whole files: a config with one binding row for every
layout, for all games and for one game, reads and saves to the same bytes; and
a config without rows saves none.

## 4. Order

| Order | Comes from today | Afterwards | Same because |
| --- | --- | --- | --- |
| Sidebar, living room (`System::ROWS`) | Hand-written; a test checks it is by label | Sorted by label at compile time | Checked: the 34 rows are in order by ASCII-lower-case label, and no two labels are equal |
| Settings (`System::CATALOG`) | The same without `Atari8Bit` | `ROWS` filtered by `settings` | Checked: the same 33 rows in the same order |
| System picker (`CARTRIDGE_SYSTEMS`) | Hand-written, **no rule** | The 33 rows are frozen. A new family goes after `gamecom` and before the board profiles, by key | The old rows are not touched |
| BIOS page (`Slot::ALL`) | Hand-written | Legacy rows, then declared rows by key and position | Game.com's rows already stand before Odyssey²'s, at the end |
| Controls (`Layout::ALL`) | Hand-written | Legacy rows, then declared ones by key | Nobody sees it. The config goes through a sorted `toml::Table`; `preserve_order` is off in `cargo metadata` |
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
| **4. Firmware** | `Slot::Own`; Game.com and Odyssey² move | `firmware.rs`, its two family files, `bios.rs` | Five slots and their arms, `is_odyssey2` | Hashes equal the machine crates' own tables; the size rule below | Only with firmware |
| **5. Controls** | Config tables become one map; `Layout::Own`; two families move | `config.rs`, `input.rs`, `library.rs`, `controls.rs` | Forty fields, their defaults and accessors | The two config-file tests of §3 | Yes: eight places become none |
| **6. Detection** | `resolve_declared`; two families move | `identify.rs` | Two resolvers, the mark function and their list rows | §5.4 | Its resolver becomes `Claims` |
| **7. Code** | The two directories of §2.5; `Launch::Family`; two families move | `launch.rs`, `headless.rs`, `shading.rs`, `load_error.rs`, `settings_ui.rs`, `library_details.rs`, `session.rs` | Dispatch rows, the settings-page fields | The launch tests of both families move unedited | Moves two files |
| **8. Keyboards** | `Profile::Own`, `KeypadKind::Own`, `Command::FamilyKeys`; Odyssey² moves | `keypad.rs`, `a5200.rs`, `input.rs`, `profiles.rs`, `input_profiles.rs`, `driver.rs`, `deck.rs`, `bench/stage.rs` | The Odyssey² arms | Its input and keypad tests; movies record nothing new | Only with a keyboard |

Step 1 is useful alone: it ends the silent merge. Steps 4, 5 and 6 are
independent and can run in parallel after step 3.

*Size rule in step 4.* `detected` takes an unverified file for a slot when no
other slot has that size. Odyssey² slots are left out by name; the general rule
leaves out every slot that takes only a known hash. The answer changes for no
slot. Eight slots accept unverified files, and among the hash-only slots only
Odyssey²'s (1,024 bytes) and the Atari 5200's (2,048) share a size with one of
them. 2,048 bytes is not unique anyway: three of the eight have it.

### 6.2 When the turn ends

- After **step 7**: cartridge families with a plain controller.
- After **step 8**: cartridge families with a keypad or keyboard.
- Until then the one-at-a-time rule stays. After step 1 a missed length can no
  longer merge silently, and after step 5 most conflicts are gone.

The 24 older families have a data file from step 2 on. Their other code moves
only when someone changes it for another reason. No step converts them all.

### 6.3 Disc families

About half of the waiting families start from a disc: PlayStation, Saturn,
Dreamcast, CD-i, CD32, Pippin and Marty. Neither list covers a disc, so this
inventory does not either. These places repeat a list of disc systems today:

| Type | Where |
| --- | --- |
| `DiscFamily`, with a hand-counted `ALL: [Self; 6]` | `crates/top-content/src/disc/family.rs:248` |
| `ListedDisc`, ten variants | `apps/top-app/src/library.rs:99` |
| `DiscKind`, seven variants | `crates/top-ui/src/shell/status.rs` |
| `DiscKind`, three variants | `apps/top-app/src/desktop/library_data/hashes.rs` |

They gain everything in steps 1 to 8 except identification and the disc picker.
A ninth step adds `disc: Option<DiscClaims>` once the first disc family delivers
its list. `DiscFamily::ALL` loses its length in step 1.

The Magnavox Odyssey has no program files, and Zeebo's titles are not
cartridges. Both need a library entry that does not start from a file. That is
outside this ADR.

## 7. What a new family writes

| File | Content |
| --- | --- |
| `crates/top-families/src/family/<slug>.rs` | The declaration |
| `crates/top-runtime/src/family/<slug>.rs` | Session glue, firmware search, keyboard input |
| `apps/top-app/src/family/<slug>.rs` | Stage, start, options, cartridge line, failure texts |
| `locales/<lang>/<slug>.ftl` and `.lock` | Texts, as today |
| `docs/compatibility/<slug>.md` | Its page, as today |
| Snapshot files | Its names and its detection |

**Lines outside the family's files: zero in code, one in `README.md`** (the
systems table). The compatibility index goes: the folder is the index. The
machine crate's line in `crates/top-systems` and its session module come earlier,
with the machine, and are not part of the desktop entry.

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
        FirmwareRow {
            key: "gamecom-internal",
            label: "Game.com internal ROM",
            note: "Needed to run Game.com games.",
            revision: "Stock",
            len: 0x1000,
            sha1: "03368237e8fed4a8724f3b4a1596cf4b17c96d33",
        },
        FirmwareRow {
            key: "gamecom-system",
            label: "Game.com system ROM",
            note: "Needed to run Game.com games.",
            revision: "Stock",
            len: 0x4_0000,
            sha1: "97f782e72d738f4d7b861363266bf46b438d9b50",
        },
    ],
    controls: Controls::Own(&OwnControls {
        ports: &["Game.com controls"],
        rows: &[
            (Pad::Up, "Up"),
            (Pad::Down, "Down"),
            (Pad::Left, "Left"),
            (Pad::Right, "Right"),
            (Pad::A, "A"),
            (Pad::B, "B"),
            (Pad::X, "C"),
            (Pad::Y, "D"),
            (Pad::Select, "Menu"),
            (Pad::Start, "Pause"),
            (Pad::L, "Sound"),
            (Pad::R, "Power"),
        ],
        defaults: Defaults::TwelveButtons,
    }),
    ..FamilyDecl::BASE
};
```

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
        FirmwareRow {
            key: "odyssey2-firmware",
            label: "Odyssey² / Videopac G7000 firmware",
            note: "Required 1,024-byte processor ROM of the Odyssey², the Videopac G7000 and the Brazilian Odyssey.",
            revision: "Odyssey² / G7000",
            len: 1024,
            sha1: "b2e1955d957a475de2411770452eff4ea19f4cee",
        },
        FirmwareRow {
            key: "odyssey2-c52-firmware",
            label: "Videopac C52 firmware",
            note: "Required 1,024-byte processor ROM of the Philips C52.",
            revision: "C52",
            len: 1024,
            sha1: "a6120aed50831c9c0d95dbdf707820f601d9452e",
        },
        FirmwareRow {
            key: "odyssey2-characters",
            label: "Odyssey² / Videopac character ROM",
            note: "Required 512-byte character ROM of the video chip, for every Odyssey² and Videopac.",
            revision: "8244 / 8245",
            len: 512,
            sha1: "415382715455b47b69401b3d60bd8f0036dd7fef",
        },
    ],
    controls: Controls::Own(&OwnControls {
        ports: &["Port 1", "Port 2"],
        rows: &[
            (Pad::Up, "Up"),
            (Pad::Down, "Down"),
            (Pad::Left, "Left"),
            (Pad::Right, "Right"),
            (Pad::B, "Fire"),
        ],
        defaults: Defaults::PerRow(&[
            &[0x52, 0x51, 0x50, 0x4f, 0x04],
            &[0x0c, 0x0e, 0x0d, 0x0f, 0x11],
        ]),
    }),
    keyboard: Some(&KEYBOARD),
    ..FamilyDecl::BASE
};

/// A code is `row × 8 + column` of the matrix; 48 is RESET. Y and YES are one
/// contact, and so are N and NO.
const KEYBOARD: Keyboard = Keyboard {
    size: KeySize::Wide,
    rows: &[
        &[("1", 1), ("2", 2), ("3", 3), ("4", 4), ("5", 5),
          ("6", 6), ("7", 7), ("8", 8), ("9", 9), ("0", 0)],
        &[("+", 16), ("-", 40), ("×", 41), ("÷", 42), ("=", 43),
          ("YES", 44), ("NO", 45), ("CLEAR", 46), ("ENTER", 47), ("RESET", 48)],
        &[("Q", 24), ("W", 17), ("E", 18), ("R", 19), ("T", 20),
          ("Y", 44), ("U", 21), ("I", 22), ("O", 23), ("P", 15)],
        &[("A", 32), ("S", 25), ("D", 26), ("F", 27), ("G", 28),
          ("H", 29), ("J", 30), ("K", 31), ("L", 14), ("?", 13)],
        &[("Z", 33), ("X", 34), ("C", 35), ("V", 36), ("B", 37),
          ("N", 45), ("M", 38), (".", 39), ("SPACE", 12)],
    ],
    keys: &[
        (0, "0", 0x27), (1, "1", 0x1e), (2, "2", 0x1f), (3, "3", 0x20),
        (4, "4", 0x21), (5, "5", 0x22), (6, "6", 0x23), (7, "7", 0x24),
        (8, "8", 0x25), (9, "9", 0x26), (12, "SPACE", 0x2c), (13, "?", 0x38),
        (14, "L", 0x0f), (15, "P", 0x13), (16, "+", 0x57), (17, "W", 0x1a),
        (18, "E", 0x08), (19, "R", 0x15), (20, "T", 0x17), (21, "U", 0x18),
        (22, "I", 0x0c), (23, "O", 0x12), (24, "Q", 0x14), (25, "S", 0x16),
        (26, "D", 0x07), (27, "F", 0x09), (28, "G", 0x0a), (29, "H", 0x0b),
        (30, "J", 0x0d), (31, "K", 0x0e), (32, "A", 0x04), (33, "Z", 0x1d),
        (34, "X", 0x1b), (35, "C", 0x06), (36, "V", 0x19), (37, "B", 0x05),
        (38, "M", 0x10), (39, ".", 0x37), (40, "-", 0x2d), (41, "×", 0x55),
        (42, "÷", 0x54), (43, "=", 0x2e), (44, "Y / YES", 0x1c), (45, "N / NO", 0x11),
        (46, "CLEAR", 0x2a), (47, "ENTER", 0x28), (48, "RESET", 0x4c),
    ],
};
```

Which keys reach the console while the keyboard is not captured is behaviour. It
stays in the family's `FamilyInput`.

## 8. Costs

| Cost | Size | Answer |
| --- | --- | --- |
| Rebuilds | An edit to any declaration rebuilds `top-cart` and the 41 workspace packages above it (counted with `cargo metadata`). Today an edit to a BIOS note rebuilds only `top-app` | A family's entry already edits `identify.rs`, with the same reach. Later edits to texts are rare |
| First build | One small crate and two more build scripts. **UNVERIFIED** | Measure in step 2 |
| Binary size | 34 constant rows and one table per trait. Expected to be a few tens of KiB at most. **UNVERIFIED** | Measure in steps 2 and 7 |
| Formatting | `cargo fmt` does not follow `mod` lines written by a build script; `family.rs` in `top-host-api` keeps its `mod` lines by hand for that reason | `tools/arch_lint.py` runs `rustfmt --check` on the three directories |
| Editor support | Go-to-definition on a generated enum opens a generated file. **UNVERIFIED** in the editors used here | The module header says where the files are |
| Absolute paths | The generated `mod` lines carry the checkout's path. The effect on shared build caches is **UNVERIFIED** | Measure in step 2; the fallback is one hand-written `mod` line per layer |
| Reading | `match family` shows every answer on one screen; a table does not | Snapshot files show one family at a time, which a `match` does not |
| Lost compiler errors | A new family no longer stops the build at every `match` | Each default is the safe answer: no cheats, no achievements, refused by hosts that do not run it. An empty required field does not compile |
| A hash in two places | Firmware hashes are also in the machine crate, which the declaration cannot name | One test in `top-content` compares them |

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
| Only fixing the array lengths | It ends the silent merge, not the turn. It is step 1 |

## 10. Acceptance

1. The snapshots of step 1 are unedited after step 8.
2. A test family, added only as files in a temporary copy of the tree, appears
   in the sidebar, the settings, the picker and the BIOS page.
3. Two branches that each add a family merge without a conflict in code, in
   either order, and the result compiles.
4. No array of families, systems, slots, layouts or profiles has a written
   length.
5. CONTRIBUTING describes the three code files of §7, and the turn rule ends.

## 11. Open questions for the guardian

| | Question | Recommendation |
| --- | --- | --- |
| Q1 | May a library crate hold data about systems (§2.2)? | Yes, `top-families` only, by name in CONTRIBUTING. The alternative makes `top-ui` depend on `top-cart` |
| Q2 | Generated `mod` lines and a `rustfmt` check in the lint, or one hand-written `mod` line per layer? | Generated. Hand-written lines bring back three places that conflict |
| Q3 | Two enums from two directories, or give the eight disc systems a `Family`? | Two directories. A new `Family` variant changes what `game.family` says for Mega CD and 3DO, which is behaviour |
| Q4 | Should Game.com's extension yield to another system's mark, as Odyssey²'s does? | Yes, but in its own pull request after step 6. `Name::Holds` exists only to keep today's answer |
| Q5 | Do families wait for steps 1 to 8? | No. One family at a time continues, and each rebases as §6.1 says. Steps 1 to 3 go first because they shorten every later entry |
| Q6 | Who delivers the disc list for step 9? | The first disc family to reach the desktop writes its list in its pull request, as Game.com did |
| Q7 | Does the README line stay? | Yes. It is one obvious line of prose for readers, and a wrong merge there breaks nothing |

## Appendix: every registration place

Numbers are the lines given in the two pull requests, not lines on main. Classes
are those of §1.1. "Step" is the step of §6.1 that removes the place; "—" means
that it stays.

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
| `Slot::key` | 435 | 449 | a | 4 | `FirmwareRow::key` |
| `Slot::size` | 459 | 476 | a | 4 | `FirmwareRow::len` |
| `Slot::is_odyssey2` | — | 493 | e | 4 | deleted; its three readers use "hash only" |
| `Dump::identify` | 938 | 965 | b | 4 | one lookup by length and hash |
| `validate_slot`: accepted by hash only | 966 | 986 | b | 4 | always true for a declared row |
| `candidates`: accepted by hash only | 1128 | 1143 | b | 4 | the same rule |
| `detected`: does not compete for a size | — | 1196 | b | 4 | true of every hash-only row |

**`crates/top-runtime/src/config.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| import or module line | 18 | 21 | e | 5 | deleted |
| field, every game | 226 | 218 | a | 5 | a row of one map, under `<key>_bindings` |
| field, one game | 282 | — | a | 5 | a row of one map, under `game_<key>_bindings` |
| default, every game | 340 | 340 | a | 5 | `Layout::defaults` |
| default, one game | 365 | — | a | 5 | empty map |
| `bindings` | 398 | 400 | e | 5 | map lookup |
| `bindings_mut` | 422 | 425 | e | 5 | map lookup |
| `game_bindings` | 447 | 451 | e | 5 | map lookup |
| `game_bindings_mut` | 471 | 476 | e | 5 | map lookup |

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
| module lines | — | 13 | e | 8 | collected from the directory |
| `Layout` | 137 | 143 | a | 5 | `Layout::Own(Family)` |
| `Layout::ALL` length | 142 | — | e | 1 | a slice |
| `Layout::ALL` row | 161 | 167 | e | 5 | legacy rows, then families with `Controls::Own` |
| `Layout::ports` | 173 | — | a | 5 | the length of `OwnControls::ports` |
| `Layout::config_keys` | 199 | 206 | a | 5 | made from `key` |
| `Layout::defaults` | 252 | 244 | a | 5 | `OwnControls::defaults` |
| default controls, function | 532 | 475 | a | 5 | `OwnControls::defaults` |
| `Input`: the family's state | — | 1202 | c | 8 | `Box<dyn FamilyInput>` |
| `Input::for_layout` | — | 1249 | c | 8 | `RuntimeHooks::input` |
| `Input::reads_matrix` | — | 1260 | c | 8 | `FamilyInput::reads_keyboard` |
| `Input::loaded` | — | 1349 | c | 8 | `FamilyInput::release` |
| `Input::latch` | — | 1434 | c | 8 | `FamilyInput::latch` |

**`crates/top-runtime/src/input/profiles.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `Profile` | — | 51 | a | 8 | `Profile::Own(Family)` |
| `Profile::ALL` | — | 90 | e | 8 | legacy rows, then families with a keyboard |
| `Profile::name` | — | 130 | a | 8 | made from the label |
| `Profile::key` | — | 171 | a | 8 | made from `key` |
| `Profile::actions` | — | 263 | a | 8 | `Keyboard::keys` |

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
| command dispatch | — | 1253 | c | 8 | one arm, `Command::FamilyKeys` |

**`crates/top-runtime/src/lib.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `Command` | — | 180 | c | 8 | `Command::FamilyKeys(u64)` |

**`crates/top-runtime/src/bench/stage.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `seat_command` | — | 1410 | c | 8 | one arm, `Command::FamilyKeys` |

**`crates/top-runtime/src/movie/deck.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `door`: which commands a movie records | — | 238 | d | 8 | stays exhaustive over `Command`; one arm for all families |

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
| `KeypadKind` | — | 49 | a | 8 | `KeypadKind::Own(Family)` |
| rows | — | 129 | a | 8 | `Keyboard::rows` |
| columns | — | 136 | a | 8 | `Keyboard::rows` |
| key size | — | 143 | b | 8 | `Keyboard::size` |
| place | — | 152 | b | 8 | `Keyboard::size` |
| title | — | 159 | a | 8 | a string id made from `key` |
| marks | — | 171 | a | 8 | `Keyboard::rows` |
| window id | — | 344 | a | 8 | made from `key` |
| test | — | 606 | c | 8 | every key of every declared keyboard is offered once |

**`crates/top-libretro/src/ffi.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| refused families | 308 | 323 | e | 3 | a catch-all arm that refuses by name |

**`apps/top-app/src/bios.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `bios_row_belongs_to` | 999 | 1000 | e | 4 | the slot knows its family |
| `slot_label` | 1080 | 1083 | a | 4 | `FirmwareRow::{label, note}` |

**`apps/top-app/src/desktop/a5200.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ODYSSEY2_OVERLAY_KEY` | — | 59 | a | 8 | made from `key` |
| `overlay_key` | — | 65 | a | 8 | made from `key` |
| `keys_command` | — | 76 | c | 8 | `Command::FamilyKeys` |
| `keypad` | — | 103 | b | 8 | `keyboard` is declared |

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
| `input_layout` | 293 | 292 | b | 5 | `FamilyDecl::controls` |
| `sc_capture` | — | 334 | b | 8 | `keyboard` is declared |

**`apps/top-app/src/desktop/game_runtime.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| frame-by-frame advance | 886 | 894 | b | 7 | the default; a family with an instruction debugger is listed |

**`apps/top-app/src/desktop/input_profiles.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ports` | — | 36 | b | 8 | one arm, `Profile::Own` |
| `group` | — | 164 | a | 8 | the label |
| `compatible_profiles` | 251 | 241 | b | 8 | the family's own profile, when declared |
| `capture_device` | — | 514 | b | 8 | the reserved-key rule of every declared keyboard |

**`apps/top-app/src/desktop/layout.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| the keyboard-capture title | — | 127 | b | 8 | `keyboard` is declared |

**`apps/top-app/src/desktop/library_data/hashes.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| "has a saved state" filter | 473 | 476 | a | 7 | `key` |

**`apps/top-app/src/desktop/library_details.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `save_files` | 222 | 223 | a | 7 | made from `key` |
| `read_board` | — | 252 | c | 7 | `FamilyEntry::cartridge_status` |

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
| cartridge page | — | 735 | c | 7 | `FamilyEntry::cartridge_status` |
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
| `diagnostic_media` | 2515 | 2529 | c | 7 | `FamilyStart::diagnostic` |
| `achievement_media`: none | 2882 | 2893 | b | 3 | a default of `None` |
| `md`: none | 3144 | 3156 | e | 3 | a default of `None` |
| `enhanced_psg`: none | 3178 | 3191 | e | 3 | a default of `false` |
| start the runtime | 3317 | 3352 | c | 7 | `FamilyStart::spawn` |

**`apps/top-app/src/library.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| button names | 1282 | — | a | 5 | `OwnControls::rows` |
| `binding_section` | 1401 | 1411 | a | 5 | `OwnControls::rows` |
| `port_title` | 1483 | 1473 | a | 5 | `OwnControls::ports` |
| layouts without a choice of device | 1659 | 1672 | b | 5 | the default for `Layout::Own` |

**`apps/top-app/src/library/cache.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| families the cache can hold | 258 | 254 | e | 2 | search by `key` |

**`apps/top-app/src/load_error.rs`**

| Place | Game.com | Odyssey² | Class | Step | Afterwards |
| --- | ---: | ---: | --- | --- | --- |
| `ProblemKind` | 44 | 46 | c | 7 | `Family(Box<dyn FamilyProblem>)` |
| texts | 245 | 248 | c | 7 | one arm each |
| firmware text | 409 | 446 | c | 7 | `FamilyProblem::text`; a new family may use a shared text |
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
| settings page: function | 585 | 603 | c | 7 | `FamilyEntry::options` |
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
