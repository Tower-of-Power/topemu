<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0066 — Content: an identity and a list of media

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation.
  Amended 2026-12-24 in §2.13 F6 by [ADR-0070](0070-save-media.md)
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3372, epic #3062; [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0040](0040-multi-machine-bench.md),
  [ADR-0041](0041-pluggable-connections-mega-drive.md) §2.2 and §2.4–2.6,
  [ADR-0042](0042-movie-container.md) §2.4 and §2.15,
  [ADR-0043](0043-graphics-packs-and-content-overlays.md) §2.3, §2.5 and §8.3,
  [ADR-0047](0047-magnavox-odyssey-family.md) §3; the gaps odyssey K1 and
  zeebo KG5 in `docs/research/<system>/plan.md`
- Amends: ADR-0042 §2.4 (a clarification of what `DiscIndex` counts, §2.6 here)
- Neighbours, not decided here: #3352 (disc sets), #3287 (writable data of a
  title), #3401 (firmware catalogue), ADR-0064 (one declaration per family for
  the desktop, in preparation)

Code citations were read at `d916a73a5`. The keys and stems of §2.5 are pinned by
tests since step 1 (`apps/top-app/src/launch/identity_tests.rs`).
Step 2 put every form of §1.4 in `crates/top-runtime/src/content_key.rs`.
Added 2026-12-24: the role `floppy` (§2.13, step 10), asked for by the FM Towns
Marty; names by region (§2.14, step 11), asked for by the Odyssey².

## 0. Decision in brief

1. **Where a title is and what it is are two things.** A **locator** says
   where: a file, a member of an archive, or a built-in entry. A **content
   identity** says what: a profile and an ordered list of media, which may be
   empty and in which each medium has a role.
2. **A medium is the row ADR-0042 already defines**: role, digest scheme,
   digest, size. There is no second vocabulary.
3. **The key is not recomputed for anything that exists.** Each family's
   present key string is frozen as it is. New rules apply only to content that
   cannot be opened today, and their strings cannot collide with an old one.
4. **Settings follow the entry. Saves follow the medium that holds them.
   States follow the physical list.**
5. **An option the player can change is never part of the key**, because the
   option is stored under the key.
6. **ADR-0041 decides what is plugged where.** The list of media is a
   projection of that assembly, never a second description of it.
7. The Odyssey starts from the desktop at step 5 of nine.

## 1. Context

### 1.1 The scenario that fails

The Odyssey of 1972 runs on the kernel with saved states. Its cards hold no
program: a card is a set of links between 44 pins
(`crates/top-odyssey/src/card.rs:162`), and the build knows all twelve
(`card.rs:496`). There is no file to scan, so there is no library row, so there
is nothing to start. Four other families need something the same model lacks: a
description beside the program, a second slot, a directory.

### 1.2 How a file becomes an entry

| Step | Where | What it uses |
| --- | --- | --- |
| Find | `apps/top-app/src/library/scanner.rs` | a path, or a member of an archive |
| Name | `Source { path, member }`, `crates/top-content/src/archive.rs:331` | the locator of today; there is no other kind |
| Classify | `crates/top-content/src/{identify,classify}.rs`, `crates/top-cart/src/identify.rs` | extension, header, disc label |
| Row | `Listed`, `apps/top-app/src/library.rs:73` | the locator, the size, the system found |
| Session number | `id_for`, `scanner.rs:204` | one `GameId` per `Source`, not stored |
| Start | `Staged`, `apps/top-app/src/launch.rs`; `crates/top-runtime/src/launch/*.rs` | the bytes, the options, the key |

`crates/top-ui/src/game_list.rs:55` states it: two files with the same hash can
have distinct ids. A library row is a **file**, not a title.

### 1.3 What "identity" means today, and where it is kept

| Store | Compared by |
| --- | --- |
| Library cache (`apps/top-app/src/library/cache.rs:19`, version 4) | path, file stamp, companion file stamps; dropped when a game's path is not its key (`:125`) |
| Recent, favourite, date added, chosen system (`apps/top-app/src/desktop/library_meta.rs:187`) | the path as text, plus `#index:name` for an archive member |
| Hash index (`apps/top-app/src/desktop/library_data/hashes.rs:103`) | SHA-256 of the path and member; it holds the payload hashes and the save key |
| Settings of a game, bindings, board choice (`crates/top-runtime/src/config.rs`) | the **game key**, a string (§1.4) |
| Save names of a game (`apps/top-app/src/folders/migration.rs:230`) | the game key, only 64 hex digits or `jag-disc-` and 64 |
| State slots and save files | a stem made of the game key, or of a digest of the machine and its media |
| Inside a state (`crates/top-state/src/snapshot/file/mod.rs:189-208`) | named identity fields, an ordered list of hash and length, a fingerprint |
| Movies (`crates/top-workbench/src/manifest.rs:104`) | role, scheme, digest and size of each medium; the Mega Drive session is the only producer |
| Cheats; covers and backdrops; compatibility notes | the SHA-1 the family gives its medium (the cartridge bytes, or a disc's data track); system and SHA-1 for the last two |
| Graphics packs (ADR-0043 §2.3) | `rom-sha1`, or the canonical disc fingerprint |
| Achievements (`crates/top-achievements/src/media.rs`) | SHA-256 of the resolved bytes, and the hash the service defines for the system |

So the desktop already separates the two ideas, without names for them:
everything in the first three rows follows the locator, everything below
follows the content. Moving a file loses its favourite mark and keeps its saves
and settings. This document keeps that and writes it down.

### 1.4 The keys on main

`game_key` (`apps/top-app/src/main.rs:699`) is the SHA-256, in hex,
of the bytes the start uses. `launch/settings_key.rs` answers the same question
for a title that is not running. The other forms are built where each family
starts:

| Content | Key |
| --- | --- |
| One cartridge or disk image of Mega Drive, 32X, Master System, Game Gear, SG-1000, SC-3000, Atari 2600, 5200 and 7800, XEGS, Lynx, Game Boy, Game Boy Color, Game Boy Advance, NES, Famicom Disk System, SNES, PC Engine, SuperGrafx, Jaguar, Neo Geo Pocket, Game.com, Odyssey², Intellivision | 64 hex digits of SHA-256, no prefix |
| Neo Geo set | `neogeo-<set name>`: the name, not the bytes (`launch/neogeo.rs:894`) |
| Neo Geo cabinet built by the player, up to six slots | `cabinet-<16-byte id>` (`launch/neogeo.rs:1327`) |
| Neo Geo CD | `ngcd-disc-<fingerprint>`; `ngcd-player` with no disc |
| 3DO | `tdo-disc-<fingerprint>`; `tdo-empty` |
| Jaguar CD; command-line Jaguar starts | `jag-disc-<fingerprint>`; `jag-direct-…` |
| PC Engine CD; PC Engine LD-ROM² | `pcecd-<SHA-1>`; `pceld-<manifest SHA-256>` |
| PC-FX | `pcfx-disc-<…>`, `pcfx-exe-<SHA-256>`, `pcfx-empty` |
| XEGS with no cartridge | `a8-empty` (built-in game), `a8-basic` (BASIC) |
| Mega LD | `mega-ld-<package digest>`; `mega-ld-player-<…>` |
| Mega CD | `mega-cd-<machine fingerprint>` (`launch.rs:341`), and beside it `mega-cd-disc-<…>` over the ordered discs (`:147`); `mega-cd-<region>` with an empty tray |
| 32X CD | `32x-cd-<…>` over the ordered discs (`launch.rs:1331`) |
| Another project's core | `libretro-<core>-<key>`, `libretro-path-<…>`, `libretro-nogame-<core>` |

Three things follow. Starting with **no medium** already exists, for five
consoles through `ConsoleBoot` (`crates/top-ui/src/game_list.rs:221`) and for
Mega CD. **Several media** already exist, each time solved for one case. And
the Mega CD row is the warning: its key follows the machine, so it could not
name the choice that decides the machine, and a second key (`machine_key`,
`launch.rs:410`) had to be added.

### 1.5 The cases with more than one file on main

| Case | How the second medium is found | Settings under | State slots under |
| --- | --- | --- | --- |
| Disc set | an ordered playlist, or the player's set | the ordered set | the same |
| Neo Geo set | the files of the set, by the family's rules | the set name | the set name |
| MSU-1 | files named after the cartridge | the cartridge | the cartridge; the state identity includes the MSU-1 manifest (`crates/top-core/src/snes/state.rs`) |
| MD+ | files named after the cartridge | the cartridge | a folder `mdplus-<firmware>-<pack fingerprint>` (`desktop/mdplus.rs:56`) |
| Cartridge with a disc in the Mega CD | an option that holds a **path** (`companion_cue`, `apps/top-app/src/pairing.rs:11`) | the cartridge | a folder `cd-<…>` over the key, the machine, the disc, the BIOS and the profile (`desktop/disc.rs:98`) |
| 32X cartridge with a disc | the same screen, `x32cd_mode1_v1` (`pairing.rs:162`), path and fingerprint | the cartridge | `32x-cd-mode1-<…>` over machine and tray (`launch/mode1.rs:473`) |
| Modem cartridge with a game on it | chosen at start | the modem | `xband-<game key>` (`launch/xband.rs:79`); the game's save stays under the game |
| Neo Geo cabinet | a list the player builds | the cabinet id | the cabinet id |
| Two Game Gears on one link, in one session | chosen at start | the first cartridge | `gg-link-<…>` over the pair (`launch.rs:2360`) |

`MediaControl` (`crates/top-host-api/src/lib.rs:668`) is the run-time side: a
tray that opens, a number of images, an index. It changes one drive. It does
not say what the other media are.

The rows with a disc, MD+ and the modem already separate settings and states in
the way rule 4 of §0 says, and the modem row the saves too. This ADR takes that rule from the
code.

## 2. Decision

### 2.1 Terms

- **Medium**: something the player puts in the machine that is not part of the
  console: a cartridge, a card, a disc, a package. Firmware is not a medium
  (#3401), nor is a save (#3287).
- **Role**: the place of the medium in the machine, as text.
- **Own media**: what the library entry itself is. None, one, or an ordered set
  of discs.
- **Attached media**: what the player adds to that entry before power-on.
- **Unit**: hardware with no content supplied by the player, such as the 32X, a
  converter or a rifle. It is configuration, not a medium.

### 2.2 Locator

```rust
pub enum Locator {
    File(Source),          // path and archive member, as today
    BuiltIn(BuiltInId),    // family slug and a stable entry id
}
```

- L1. A locator says where to get the title. It is never hashed into a content
  identity, a state or a movie.
- L2. Library rows, recent, favourite, date added and the system a file last ran
  as (§2.5) store a locator. For `File`, every stored string stays byte for byte what
  `library_meta.rs:187` writes today.
- L3. A built-in id is text such as `odyssey/card-1`. It is permanent once
  released: it can be retired, never reused.
- L4. Two locators may have the same content identity. They are two rows with
  the same settings, saves and states, as two copies of one file are today.
  Starts with no medium are the exception: their identity is the same empty
  list, and the word of K5 keeps them apart.
- L5. **Presentation data belongs to the built-in locator**, not to the
  identity: its name message now, and later things such as a default screen
  overlay (#3316). Two game rows that share one card differ only there. A
  difference of name or picture never makes another card, and none of it goes
  into a key, a state or a movie. What the player changes is a setting and
  follows the key.

### 2.3 Content identity

```rust
pub struct ContentId {
    pub profile: Profile,         // the system, one of a closed list (I8)
    pub media: Vec<MediumId>,     // in the order of §2.6; may be empty
}
pub struct MediumId {
    pub role: String,
    pub scheme: DigestScheme,     // 1 SHA-256 of the bytes, 2 family fingerprint
    pub digest: [u8; 32],
    pub size: u64,
}
```

- I1. `MediumId` has the four fields of the movie's `Medium`, with the same
  meaning. The type lives in `top-content`, which knows files and no movie;
  `top_runtime::movie` converts. ADR-0042 scheme values are used and none is
  added.
- I2. Scheme 1 is for a medium whose image is one run of bytes. Scheme 2 is for
  anything else that the family can put in one canonical form: a disc, a link
  set, a package. The family writes that form in its module header, starts it
  with a domain string of its own, and freezes it with a test vector.
- I3. **The profile is the system and nothing the player can set.** Board run,
  model, region, controller and accessories are options. They are stored under
  the key, so they cannot be in it (§1.4, Mega CD). They still bind: the state
  identity carries the machine that was built, and a movie carries the options
  that change results.
- I4. **An empty list is a valid identity**: the console alone.
- I5. **A description is not a medium.** A file that tells how a program's
  cartridge is wired gives a fact about that cartridge. What binds is the
  resolved wiring, in the state identity and in the movie's boot record. The
  text of the file is never hashed into the key.
- I6. A patched title is one medium with the digest of the **result**, as
  ADR-0043 §8.3 has it. The chain of patches is a movie entry, not media.
- I7. A role is short lower-case ASCII, permanent once a movie or a key holds
  it (ADR-0042 §2.15). Mega Drive keeps `cartridge`. A family with one place of
  a kind uses the plain name; a second place adds a number: `cartridge.2`. The
  first is never renamed.
- I8. **The text of a profile is the key of the system in the library**, the
  string `System::info().key` gives
  (`crates/top-ui/src/game_list/systems.rs`): `sega.md`, `sega.32x`,
  `sega.mcd`, `sega.32xcd`. It is the system and not the family, because one
  family has several. `all` is a row of the sidebar and not a system. This text
  is already on disk in `library-meta.toml`. It is permanent like a role: a key
  of the list is never renamed, and never used again for another system.
  - The closed list is `Profile` in `top-content`, which cannot see `top-ui`. A
    test compares the two lists. When ADR-0064 generates the systems, both come
    from its `SystemDecl::key`, and the texts stay.
  - The profile of a list is the system of the assembled machine, so one stack
    has one profile whichever medium was the entry.
  - The `<slug>` in a key is the family's short word (`gamecom`), as in the file
    names of today. It is not the profile.
  - For an image that two systems can run, the player's choice settles the
    profile before the identity exists. The choice stays under the bare key,
    which has no profile in it (§2.5).

### 2.4 The key

The key is the string that settings and file stems use. It is derived from the
**own** media only.

- K1. **Every form in §1.4 is frozen.** The function that builds it moves to
  one table, unchanged. No key is computed from a `ContentId` where one exists
  today.
- K2. **A new form is `<slug>-<kind>-<64 hex>`.** For one medium the digits are
  its digest. The slug is that of the family, and `kind` is the role or a word
  the family fixes.
- K3. **A list of media** is written `<slug>-set-<64 hex>`, with

  ```
  SHA-256( "topemu/content/v1" 00
           ‖ text(profile)
           ‖ u64 count
           ‖ per medium: text(role) ‖ u8 scheme ‖ digest ‖ u64 size )
  ```

  where `text` is a `u64` length and the UTF-8 bytes, and all integers are big
  endian. **This ADR defines these bytes and test vectors pin them.** From
  `count` on they equal what `put_media` writes today
  (`crates/top-workbench/src/manifest.rs:278`). A test checks that, but it is no
  dependency: if the movie container gets a new version, the key does not move
  and that test goes.
- K4. A new family whose title is one ordinary cartridge file uses the bare 64
  digits, like the others. Settings files, save names and the hash index
  already handle that form.
- K5. An entry with no medium that a family starts today keeps its word
  (`tdo-empty`). A new one is `<slug>-empty`. A family with a second start that
  has no medium names it by the title's own word, `<slug>-<word>` (XEGS:
  `a8-basic`).

### 2.5 Why every existing identity stays

The rule is K1: no input and no output of an existing key changes. Three
arguments complete it.

**New strings cannot equal old ones.** A bare key has 64 hex digits and no
hyphen, and every new prefixed form has one. The prefixes in §1.4 start with
`neogeo-`, `cabinet-`, `ngcd-`, `tdo-`, `jag-`, `pcecd-`, `pceld-`, `pcfx-`,
`mega-ld-`, `mega-cd-`, `32x-cd-` and `libretro-`. A new family's slug is none
of these. An existing family gains only the `-set-` form, only in a file stem,
and only for a start that is impossible today.

**Predicates on keys keep their answers.** `content_key`
(`crates/top-runtime/src/config/games.rs:20`) and `valid_key`
(`folders/migration.rs:230`) accept the same strings. A new prefixed form is
refused by both, so its settings stay in the main configuration file, as those
of a disc do, and it needs a fixed stem instead of a save name chosen from the
file name.

**Stored locators keep their text** (L2), and built-in entries go to a separate
table (§2.8), so a path can never be read as a built-in id.

Family by family:

| Family | Own media as a `ContentId` | Key | Slot stem | What changes |
| --- | --- | --- | --- | --- |
| Mega Drive, 32X | `cartridge`, scheme 1 | bare | the recorded save name | nothing |
| Master System, Game Gear, SG-1000, SC-3000 | `cartridge`, scheme 1 | bare | family stem and key | nothing |
| Atari 2600, 5200, 7800, Lynx | `cartridge`, scheme 1 | bare | `<family>-<key>` (`a26`, `a5200`, `a7800`, `lynx`) | nothing |
| XEGS | `cartridge`, scheme 1 | bare | `a8-<key>` | nothing: added when the desktop began to start it (#1832) |
| Game Boy, Color, Advance | `cartridge`, scheme 1 | bare | `<family>-<key>` | nothing |
| NES; Famicom Disk System | `cartridge` or `disk`, scheme 1 | bare | `<family>-<key>` | nothing |
| SNES | `cartridge`, scheme 1 | bare | `snes-<key>` | nothing; MSU-1 stays a companion of the cartridge |
| PC Engine, SuperGrafx | `cartridge`, scheme 1 | bare | `pce-<key>` | nothing |
| Neo Geo Pocket, Game.com, Odyssey², Intellivision | `cartridge`, scheme 1 | bare | `<family>-<key>` | nothing with one cartridge |
| Neo Geo set | `cartridge`, scheme 2 | `neogeo-<name>` | `neogeo-neogeo-<name>`: the prefix is there twice | nothing: the key stays the **name**, not the digest |
| Neo Geo cabinet | `cartridge.1` to `cartridge.6` | `cabinet-<id>` | `neogeo-cabinet-<id>` | nothing: the id names an object the player made, with its own backup memory |
| Neo Geo CD, 3DO, PC-FX disc, Jaguar CD | `disc`, scheme 2 | as §1.4 | as today, over the machine where it is so | nothing |
| PC-FX executable | `program`, scheme 1 | `pcfx-exe-…` | as today | nothing |
| PC Engine CD, LD-ROM² | `disc`, scheme 2 | as §1.4 | as today | nothing |
| Mega LD | `disc`, scheme 2, the package digest | `mega-ld-…` | as today | nothing |
| Mega CD | one `disc` per disc, scheme 2 | both keys, as today | as today | nothing |
| 32X CD | one `disc` per disc, scheme 2 | `32x-cd-…` | as today | nothing |
| Another project's core | what the start was given | `libretro-…` | as today | nothing |
| No disc | empty list | the fixed words | as today | nothing |

The bare key does not say the system, and one image can be run as more than one
system. The choice is stored **under** the key today. It stays there: adding the
profile to the key would lose the choice and every setting beside it.

Two records on main sound like "the chosen system". They are different, and
neither moves:

| Record | Kept by | Written | Read by |
| --- | --- | --- | --- |
| `cartridge_system`, in the settings of the game | the key | when the player chooses | the **scan**, to classify the file (`library/scanner.rs:580`), and the **start** (`launch.rs:658`) |
| `system`, in `library-meta.toml` | the locator | at a start, for a file the scan could not settle (`game_switch.rs:832`) | only the list, to put the row under a system (`library_view.rs:349`) |

This is an argument from reading the code. The proof is step 1 of §4: fixed
vectors for each row, written against the code before it moves.

### 2.6 Order, roles and the physical machine

ADR-0041 describes a machine as a tree of units on connectors. A list of media
must not answer "what is plugged where" a second time.

- P1. **The assembly is the source.** The list is computed from the assembled
  machine by walking it in ADR-0041's structural order (D1: console, slot chain
  from the console outwards, expansion, ports) and writing one row for each
  unit that holds a medium.
- P2. **The role is the place**, so the walk gives each row its role. Units
  without a medium give no row. They are in the machine's identity (ADR-0041
  S4) and in the movie's boot record.
- P3. **Starting goes the other way once.** The entry's own media propose a
  default assembly, the attached media fill named connectors, and the result is
  checked by the family. This is ADR-0041 §2.4: content proposes, the player's
  attachment choice may override.
- P4. An assembly that cannot exist on the hardware is refused before anything
  starts (ADR-0041, decision 4).
- P5. A family without a connector tree has one or more named slots and the
  same rules. It does not need ADR-0041's types.

| Physical case | Own medium | Attached | Units without a medium | List |
| --- | --- | --- | --- | --- |
| Lock-on cartridge with a game on top | the lower cartridge | the upper cartridge | the optional chip on the upper one is part of that medium | `cartridge`, `cartridge.2` |
| The same stack, opened from the upper cartridge | the upper cartridge, role `cartridge.2` | the lower cartridge, role `cartridge` | as above | `cartridge`, `cartridge.2`: the same list |
| The same from one combined dump | the dump | none | none | `cartridge`: one file, its own key, as today |
| 32X with its cartridge | the cartridge | none | the 32X | `cartridge` |
| Cartridge with a disc in the Mega CD | the cartridge | the disc | the CD unit | `cartridge`, `disc` |
| Modem with a game on it | the modem | the game | none | `cartridge`, `cartridge.2` |
| Two systems side by side | – | – | – | **two lists** |

**The role comes from the place in the assembled machine; "own" only decides the
key.** So the two lock-on entries have different settings and share their
states. The upper cartridge started alone sits in the console's slot, and its
role is then `cartridge`.

The last row is ADR-0040's: two seats, each with its own content identity,
joined by the bench identity. A list of media never spans two consoles. For a
fused link session, ADR-0042 already has one media list per `Console`.

**Clarification of ADR-0042 §2.4.** It says that `DiscIndex` events index
`media`. With a cartridge and a disc set in one list that would count the
cartridge. The rule becomes: `DiscIndex n` is the n-th medium **of role
`disc`**, counting from zero. For a list that holds only discs the two readings
are the same. No existing movie changes: the only session that fills the list
today is a Mega Drive with one cartridge and no drive
(`crates/top-runtime/src/session.rs:987`).

### 2.7 What each thing follows

| Thing | Follows | Consequence |
| --- | --- | --- |
| Recent, favourite, date | the locator | as today |
| Settings, bindings, attachments | the key of the entry | adding a second medium loses no setting |
| A save in a cartridge | that cartridge | the same save whether it is started alone or on a pass-through |
| What a machine writes to a floppy | that floppy (§2.13) | the same writes with any game that uses the floppy |
| Storage in the console | the console (#3287) | not decided here |
| State slots | the own key with nothing attached, else the whole list (§2.9) | the same stack shares its states from whichever entry it was opened |
| Cheats, packs, achievements, covers, compatibility | the hash of **one medium** | a list has none; a medium with no bytes has none |

Achievements for a title with attached media are off unless the service defines
a hash for that combination. ADR-0022 decides that, not this list.

### 2.8 The library

- B1. **Built-in entries come from the build.** Each family may declare a
  function that returns its entries: id, name message, content identity. The
  library merges them with the scanned rows. They never enter the scan cache,
  so its version stays 4, and no folder has to be configured.
  While no folder is set, All Games asks for one, whatever the build brings
  (2026-12-24). The entries are then under their system, in a search and in
  Recently played, and All Games lists them once a folder is set.
- B2. They are listed with the family's system, and hidden with it. A built-in
  entry has no path, no size, no "show in folder" and no file hash. Those
  commands are absent, not disabled with a fake value. The fake
  `Source::file("Mega CD")` of the empty tray is not copied.
  An entry may name a message with what its original package held. The game's
  details show it (2026-12-24).
- B3. Their recent, favourite and date go to a separate table `builtin` in
  `library-meta.toml`, with the id as key. The table `games` is unchanged. An
  older version of the program ignores `builtin` when it reads the file and
  drops it when it writes, because it writes `games` alone
  (`library_meta.rs:55`). The loss is the marks of built-in entries only.
- B4. **A sidecar is a dependency of the row**, stamped in the cache like the
  companions of today. Editing it rebuilds the row.
- B5. **The second medium is chosen on the game's page**, in one "Attached"
  group with one line per slot the family declares. The picker lists library
  entries that the slot accepts, then "choose a file". The choice is a setting
  of the game and takes effect at the next power-on. A family that allows a
  live change says so for that slot; today that is disc trays only.
- B6. **An attachment is stored as role, scheme, digest and size, with the last
  locator as a hint.** At start: try the hint and check the digest, else look
  the digest up in the hash index, else refuse. A file that moved is found; a
  file that changed is not silently accepted. The option is `attached.<role>`
  under the key of the entry. A value there that cannot be read stops the start,
  because a start without the medium would show other slots.
- B7. **A refusal names the role, the size and the hash, never a path**:

  > This game was set up with a second cartridge that is not in the library.
  > Slot: cartridge 2. Size: 1,048,576 bytes. SHA-256: `9f2c…` (copy).
  > Choose the file, or start without it.

  With several missing media it lists each. "Start without it" is offered only
  when the machine can start that way. The text goes in `locales/`, and the
  role is shown through the family's label for the slot, not as its identity
  text. A disc or package fingerprint is labelled as such, not as SHA-256 of a
  file.
- B8. Starting a console with nothing in it stays a menu command
  (`ConsoleBoot`). It has an identity (I4), not a library row.
  A start that runs a title inside the console, such as the XEGS's built-in
  game or BASIC, may be a built-in entry. The menu command then starts that
  entry.

### 2.9 States

- S1. **No state format changes.** The container already has an ordered list of
  hash and length, and named fields.
- S2. A new family puts its media in that list in the order of §2.6, with a
  zero hash and length for an empty slot, as Game.com does. Roles are not
  stored: the family's schema fixes what each position is. A medium with no
  bytes goes in a named field instead, as the Odyssey's `card links` does.
- S3. **What a load compares** is what it compares now: all identity fields,
  the list and the fingerprint. This is what refuses a wrong medium. File names
  only keep the player from meeting the refusal.
- S4. **With nothing attached, the slot stem is exactly today's.** With an
  attachment it is `<slug>-set-<…>` (K3) over the complete list, except for S7.
  The same title with another second medium therefore shows other slots, and
  finds its old ones when the first medium is put back.
- S5. Frozen exceptions, because their stems exist: the modem's `xband-…`, the
  32X `32x-cd-mode1-…`, the folder `cd-…` of a cartridge with a disc in the Mega
  CD, the folder `mdplus-…`, the cabinet id, the link's `gg-link-…`, and the
  cartridge key for MSU-1.
- S6. An option of the machine (board run, model) does not enter the stem. A
  state of another run is in the same slots and is refused by S3 with the
  option named. A family where that is common may add the option to its stem, as
  Jaguar does with its profile folder.

- S7. **An attached medium that can be put in after the start never enters the
  stem.** This is the exception to S4, for every family and every such slot:
  putting one in must not move the player's states. S3 still binds it. The
  refusal says what the state wants, by the slot's label and the hash, and by
  the name in the library if a medium with that hash is there:

  > This state was saved with another floppy in the drive: "Data disk",
  > SHA-256 `9f2c…` (copy). Put it in and load the state again.

  For an empty slot it says to take the medium out. As in B7, no path is shown.
  The stems of S5 stay.

### 2.10 Movies

- M1. The `media` of a console is the complete list in the order of §2.6. It
  binds. `compare` already refuses and names the first role that differs
  (`crates/top-runtime/src/movie.rs:164`).
- M2. A medium with no bytes is a row like any other, with scheme 2. The
  Odyssey's card is `card`, with the size of its canonical form.
- M3. The resolved wiring of a cartridge goes in `boot`, as the Mega Drive's
  `cartridge_board` does.
- M4. A movie opened from the library looks for its media by digest, as B6. A
  missing one gives B7. The movie never contains a locator.
- M5. Producers are added family by family in ADR-0042's sequence.

### 2.11 What a family declares

For the declaration ADR-0064 defines, the content part is:

| Item | Odyssey | Intellivision | Game.com | Zeebo |
| --- | --- | --- | --- | --- |
| Own medium and role | `card`, no bytes | `cartridge` | `cartridge` | `package` |
| Key form | `odyssey-card-…` | bare | bare, as today | `zeebo-package-…` |
| Canonical form for scheme 2 | link set | – | – | package manifest |
| Further slots | none | none | `cartridge.2`, power-on | none |
| Sidecars | none | `.cfg`: wiring | none | none |
| Built-in entries | twelve cards | none | none | none |
| Importer | none | none | none | directory to package |

A slot declares its role, its label message, what it accepts, and when it may
change. ADR-0064 owns how the declaration is written and read. This ADR owns
what these words mean. Nothing here needs ADR-0064 to exist first: until then a
family fills the same table by a function in its launch module.

### 2.12 Where the code lives

| Crate | Holds |
| --- | --- |
| `top-content` | `Locator`, `ContentId`, `MediumId`, the K3 encoding, sidecar and package readers |
| family crate | its canonical form, its built-in entries as data |
| `top-runtime` | the key table, the assembly from own and attached media, the conversion to a movie manifest |
| `top-app` | the library rows, the stores, the search by digest, the refusal |
| `top-ui` | the row, the "Attached" group; no path logic |

`top-core` and the machine crates learn nothing. They receive bytes or a
configuration, as today.

### 2.13 Floppy disks (added 2026-12-24)

The FM Towns Marty has a CD drive and one floppy drive (#3800). Its images are
plain sector dumps and D88 containers, which `top-floppy` reads.

- F1. **The role is `floppy`.** A second drive is `floppy.2` (I7). The Famicom
  Disk System keeps `disk`. A floppy is a row of its own in the list and never
  a part of a disc's fingerprint.
- F2. **The medium is one floppy, not one file.** Scheme 1, over the bytes of
  that floppy: a whole sector dump, or the part of a D88 file that its header
  gives. A file with three floppies gives three media, and filler after the last
  is in none. The same floppy as a dump and as D88 is two media.
- F3. Alone it is an own medium with the key `<slug>-floppy-<64 hex>` (K2), over
  the first floppy of the file. Beside a disc it is attached, and the key stays
  that of the disc.
- F4. **It can change while the machine runs**, as a disc can: the slot is
  declared so (B5). By S7 it does not enter the slot stem. The state's own list
  names the floppy in the drive, or a zero row.
- F5. **Writes follow the floppy, as a save follows its cartridge.** The image is
  never changed. The writes are a file in the folder of saves with the stem
  `<slug>-floppy-<64 hex>`, not a file beside the image: the image can be in an
  archive or a folder that cannot be written. The file holds the digest of its
  image and is refused for another. `fds-<key>.fdsd` is the precedent. It is
  written when the floppy leaves the drive and whenever a cartridge save would
  be. Two images with equal bytes are one floppy, and two entries that use it
  share one file of writes, as two games would that share one battery: what the
  player saves in one is there in the other. The floppy's line on the game's
  page says that its writes are shared by every game that uses it.
  The protection flag of a D88 file is in the hashed bytes. A protection that
  the player sets is kept with the writes and does not change the digest.
- F6. The state holds the written sectors, because they are part of the machine.
  In a movie the writes present at the start bind as other save data does.
  `DiscIndex` counts only discs, so a change of floppy needs an event of its
  own; until ADR-0042 has one, a recording refuses the change.
  *Amended 2026-12-24:* the event is `Insert`, wire tag 46 (ADR-0070 §2.4, U12).
  A recording refuses only a floppy whose image was not in a drive at the start
  (ADR-0070 M4). The change ends the rewind history (U13).
- F7. **The reader is in `top-content`**, over `top-floppy`, and gives each
  floppy with its digest and size. No family has a probe of its own. A D88 file
  is known by its header and its lengths. A sector dump has no mark, so its size
  counts only together with a floppy extension or the player's choice. The
  reader says "a floppy". Which system runs it comes from the slot it is put in,
  or for a file alone from the systems that declare a floppy drive.

### 2.14 Names by region (added 2026-12-24)

One dump can be the North American, the European and the Brazilian release under
three names (KERNEL-GAP 3 of `docs/research/odyssey2/plan.md`). The library
shows the name for the region of the model that the entry is set to.

- N1. **The names live in the published game database**, in the record it has for
  a digest: an optional list `names`, each item one region, one name and the
  source it was read from, which the library does not show. They
  are presentation data (L5) and are never in an identity, a key, a state or a
  movie. Regions are a closed list of words. Brazil and France are regions
  of their own.
- N2. **The family says which region counts**, with one function from its
  settings to an ordered list of regions. The model or region of an entry is a
  setting (I3), so changing it changes the name and nothing else: key, saves and
  states stay.
- N3. **The first region of that list with a name gives the name.** With none,
  the row keeps the title it has today. The name is never empty and never a
  guess.
- N4. **Search finds every name**, whichever is shown. Sorting uses the name
  shown. The details panel lists the other releases with their regions, and the
  file name.
- N5. **One option for the whole application, "Use database names", on by
  default.** It acts only on a record with a `names` list, so no row changes on
  the day this is built: rows change as their records gain names. With it off,
  every row shows its file or header title. This also covers a file that the
  player renamed by hand: its name gives way while the option is on, and is
  still in the details. The owner can reverse this default.
- N6. **A built-in entry uses the same rule** with catalogue messages: its `name`
  is the title of N3, and a family with regional names adds a list of region and
  message.
- N7. **The name is worked out when the row is shown**, from the record and the
  setting. It is not in the scan cache, whose version stays 4. The database is
  asked by the hash of the content, so a row shows its file title until it is
  hashed, and also offline with no stored database.

## 3. The five cases

The profiles of the Odyssey, the Intellivision and the Zeebo are examples until
the family registers its system. The others are on main.

### 3.1 A built-in entry with no file: Odyssey

The library shows twelve rows from the build, `odyssey/card-1` and so on.

```
locator   BuiltIn("odyssey/card-1")
profile   magnavox.odyssey
media     [ card, scheme 2, SHA-256("topemu/odyssey-card/v1" 00 ‖ 64 link bytes), 64 ]
key       odyssey-card-<the same 64 digits>
slots     odyssey-card-<…>.slotN.state
```

The 64 bytes are the eight nets of `LinkSet::canonical()` as big-endian `u64`,
the same bytes the state identity holds as `card links`
(`crates/top-machine-odyssey/src/state.rs:104`). The machine already uses the
canonical order (`machine.rs:87`), and a test checks that the order of links
makes no other card (`run_tests.rs:206`). The twelve cards in `card.rs` were
compared for this document with a script over the source: twelve different link
sets.

The card **number** is in the locator and not in the identity. A custom card
with the links of card 1 is card 1. The board run and the vertical lock are
options with a default. They are in the state's `geometry` field, as ADR-0047
§3 asks, and in a movie's options, but not in the key (I3): #3372 says "profile
and link set", and this is the one place where this document narrows it. The
rifle is an accessory: configuration.

Games that share a card are text on the card's page at first. If they become
rows later, each is another locator with the same identity (L4), and they share
settings and states, which is true of the hardware.

A saved state from before this step has no slot name to keep: the desktop has
never started this family.

### 3.2 A program with a description beside it: Intellivision

`game.bin` holds words with no addresses, and `game.cfg` says where they go.
`top_content::intv::cartridge(bytes, description)` already resolves the two and
reports the source of the map (`crates/top-content/src/intv.rs:19`, `:79`).

```
locator   File(game.bin)       sidecar: game.cfg, stamped in the row
profile   mattel.intv
media     [ cartridge, scheme 1, SHA-256(game.bin), size ]
key       <64 hex>             the program only
state     geometry field = the resolved map; manifest = the image
```

- Correcting a comment in the `.cfg` changes nothing. Correcting an address
  changes the machine: settings stay and an old state is refused by its
  geometry.
- Adding the `.cfg` later loses no settings. This is why it is not in the key.
- A `.bin` is proposed as Intellivision only on the evidence of the sidecar or
  of a known hash. The extension alone says nothing.
- The same program in a `.rom` container is another file with another key.
- A program that needs a map and has none refuses, or starts with the default
  map and says so. The family decides; the map's source is reported either way.

### 3.3 Two slots of one kind: Game.com

```
entry     File(first cartridge)
media     [ cartridge, scheme 1, A ]                                  alone
          [ cartridge, scheme 1, A ][ cartridge.2, scheme 1, B ]      with B
key       <64 hex of A>        in both cases
slots     gamecom-<A>.slotN.state                                     alone, as today
          gamecom-set-<K3 over A and B>.slotN.state                   with B
```

B with A in the second slot is another list, and on the console another
arrangement. The state's own list already has a place for each slot. A model
with one slot refuses the second cartridge by name (`LaunchError::NoSlot`)
before starting. The choice is made with the power off. Whether the console
allows a change while it runs is a question for the family, not for this ADR.

### 3.4 A directory imported as one package: Zeebo

The importer reads a directory once and writes one package file. The library
lists the package, never the directory.

```
locator   File(the package)
profile   zeebo.zeebo
media     [ package, scheme 2, D, total size of the files ]
key       zeebo-package-<D>

D = SHA-256( "topemu/zeebo-package/v1" 00 ‖ u32 count
             ‖ per file, by ascending path bytes:
                 u32 path length ‖ path ‖ u64 length ‖ SHA-256(file) )
```

- The shape is that of `pack-digest-v1` (ADR-0043 §2.5). The domain string
  makes it another digest.
- Compression, dates, permissions and the order in the package do not enter.
  Packing the same files again gives the same title.
- Paths are normalised by the importer. The family fixes separators, letter
  case and what is refused (absolute paths, `..`, two names that become one).
- **Data the title writes is not in D.** It is durable storage (#3287). A
  directory that already holds such data imports without it, or offers it
  separately; the family's importer says which files those are.
- Mega LD is the precedent: a package on main whose key is a digest of a
  manifest and not of the file.

Nothing of this is built. It is **UNVERIFIED** that the family needs no second
package, such as a shared library, to start a title. If it does, that is an
attached medium with a role of its own.

### 3.5 One ordinary cartridge file: no change

```
locator   File(game.md)                      library-meta key: the path, as today
profile   sega.md
media     [ cartridge, scheme 1, SHA-256(bytes), size ]
key       <64 hex>                           the same as today
slots     the recorded save name, as today
movie     the same `cartridge` row the session writes today
```

The new types describe it and add no file, no field and no hash pass.

## 4. Migration

Each step is a pull request (step 10 is two). None changes the behaviour of an existing family.

| # | Step | Proof |
| --- | --- | --- |
| 1 | `ContentId`, `MediumId` and the K3 encoding in `top-content`. Tests pin today's key and slot stem for every row of §2.5, with synthetic bytes, against the code as it is | the vectors pass before any code moves; the row bytes equal those of `put_media`; K3 vectors include one list under two profiles of one family (`sega.md`, `sega.32x`), with different results |
| 2 | One key table in `top-runtime`; the family modules call it | the vectors of step 1, unedited |
| 3 | `Locator` in library rows, recent, favourite and start requests, with `File` only | a stored `library-meta.toml` and a version 4 cache read and write back byte for byte |
| 4 | Built-in entries: the declaration, the merge into the list, the `builtin` table, the row without a file | with no family declaring any, the list is unchanged; a test family gives one row that can be marked and that survives a rescan |
| **5** | **Odyssey: twelve entries, the key, slots, the start from the desktop** | twelve different keys; save, close, load; a state of another card is refused; no ROM folder is needed |
| 6 | Attachments: the stored form of B6, the search by digest, the refusal of B7, the `-set-` stem | with nothing attached, stems equal step 1; a moved file is found; a changed file is refused; the refusal contains no path |
| 7 | Game.com second slot, with synthetic cartridges, and what a host needs for any slot: the "Attached" group, the lookup in the hash index, the text of B7 | one cartridge: same key and stem; two: other slots, same settings |
| 8 | Intellivision: the sidecar as a dependency, with the family's desktop entry | adding or editing the `.cfg` keeps the key; an address change refuses the old state |
| 9 | The options that hold a path today (`companion_cue`, `x32cd_mode1_v1`, the modem's game) read as attachments, with ADR-0041's assembly | old settings files still start the same machine; the stems of S5 are unchanged |
| 10 | Floppy (§2.13): the reader in `top-content` (10a), then the drive as a slot with live change and the file of writes (10b) | a D88 file with two floppies gives two digests; a dump of a listed size without a floppy extension is not taken; a change of floppy keeps key and stem; the image is the same after a write, and the writes come back with another disc |
| 11 | Names by region (§2.14): the field `names` in the `games` repository, as its own pull request, then the family function, the option, the name shown and the search | with synthetic records: one digest with three names shows the right one for each model; a missing region falls back in the family's order; search finds all three; a record without the list and the option off both show today's title; keys, stems and the version 4 cache are the same bytes; a build from before the field reads a record that has it |

**Step 5 lets the Odyssey be started from the desktop.** It needs 1, 3 and 4.
Step 2 can follow later without delaying it. The step also needs the family's
session and desktop registration, and its picture and inputs, which have their
own issues. Without inputs it starts and cannot be played.

**Step 10a needs only step 1**, so a family can have it early. Step 10b needs 6
and the desktop entry of the family.

**Step 11 comes after step 5** and needs none of 6 to 10. Its first user is the
Odyssey². The Master System and the Mega Drive add only their function.

**Turns.** Steps 3, 4, 9 and 11 change the desktop across many files, and each asks
for the guardian's turn. Step 1 needs none.

The Zeebo package comes with the family's importer and is not a step here. It
needs 1 to 3.

## 5. Consequences

- **Easier.** A family with a new shape of content declares it, instead of
  adding a case to the scanner, the settings, the slots and the movie.
- **Savestates.** No format, layout or epoch changes. No existing file moves.
- **Determinism and speed.** None in the machine. At start, an attached medium
  is hashed once; the hash index usually has the result already.
- **Costs.** 77 files of `top-app` mention `Source`, so step 3 is wide and
  dull. Two kinds of key stay for ever, the frozen ones and the new ones, and
  the table must say so. The settings of an entry without a bare key stay in
  the main file. A file that moves still loses its favourite mark.
- **Risk.** A role is chosen once. A bad name in the first movie stays.

## 6. Alternatives rejected

- **One new hash for every title, with a migration of stored data.** Cleaner
  to describe. It rewrites settings, save names, slots and the index of every
  player, and cannot reach states and movies kept elsewhere. It gains nothing a
  player sees.
- **The profile in every key.** It would separate one image run as two systems,
  and lose the stored choice of system (§2.5).
- **Options in the key** ("board run and link set are the identity"). Changing
  the option would hide the setting that was changed. Mega CD shows the cost.
- **The complete list as the settings key.** Every attachment would start with
  empty settings, and the attachment itself could not be stored.
- **State slots under the entry's key with an attachment too.** One slot list
  for several machines, most of them refused at load.
- **A small file for each card**, so that nothing changes in the library. The
  player would have to add files that carry nothing the program lacks, and a
  file format would exist only to avoid a type.
- **The description as a medium.** Two copies that differ in a comment would be
  two games, with separate settings and states.
- **A connector tree in the content identity.** A second answer to ADR-0041's
  question, for families that mostly have one slot.
- **Loose directories at run time.** The title could change under a running
  game, and every start would hash every file.
- **A new digest scheme per kind of medium.** Scheme 2 already means "what the
  family binds", and the role says which form it is.
- **Amending ADR-0042 instead of a new ADR.** That ADR is about movies. The
  library, the settings and the slots are most of this one.

## 7. Acceptance tests

1. For each row of §2.5, the key and stem from the new table equal the vector
   recorded from the old code.
2. No key of a new form is accepted by a test for an old form.
3. The K3 vectors hold. While the movie container has its present version, the
   K3 bytes from `count` on equal its encoding of the same list.
4. A `library-meta.toml` written before step 3 is unchanged after a load and a
   save.
5. The Odyssey starts with no library folder configured.
6. A refusal for a missing medium contains role, size and hash, and no part of
   the stored path.
7. With a cartridge and two discs in the list, `DiscIndex 1` selects the second
   disc.

## 8. Questions and answers

The guardian answered on 2026-12-24.

| # | Question | Answer |
| --- | --- | --- |
| Q1 | Are the board run and vertical lock of the Odyssey outside the key? #3372 reads as if they were inside | Outside (I3). They bind states and movies. Inside, the setting is lost when it is changed |
| Q2 | Twelve card rows, or one row per game? | Cards first. Game rows later as further locators with the same identity |
| Q3 | State slots by list or by entry when something is attached? | By list. By entry only for the frozen cases of S5 |
| Q4 | Does ADR-0064 or this ADR own the slot declaration? | ADR-0064 the form, this one the meaning. If 0064 changes the table of §2.11, it says so |
| Q5 | Do steps 1 to 5 wait for ADR-0064? | No. The Odyssey's function moves into the declaration later |
| Q6 | Should a console with nothing in it be a library row? | Not now. The menu command works, and a row can be added as a built-in entry |
| Q7 | Should favourites follow the content, so that they survive a moved file? | Not here. It is a change of behaviour and needs the hash of every file first |
| Q8 | Is the note on `DiscIndex` accepted as an amendment of ADR-0042? | Yes. ADR-0042 §2.4 has the dated note |
| Q9 | Should a file that the player renamed keep its own name (§2.14)? | Not while "Use database names" is on and its record has a `names` list. One option for the whole application, on by default, reported to the owner |

## 9. Unverified

- Steps 1 to 4 and 10a are built (4 in `apps/top-app/src/library/built_in.rs`,
  10a in `crates/top-content/src/floppy.rs`). Of step 5 the shared part is
  built: a prepared and a running game hold a `Locator`, and an entry has the
  start that its family declares. The Odyssey's cards are the first
  entries (`apps/top-app/src/launch/odyssey.rs`).
- Step 6 is built in `crates/top-runtime/src/attachment.rs`: the stored form, the
  check of a cartridge file, the refusal as data and the stem. The host gives the
  search its candidates.
- Step 7 is built. The Game.com is the first user: its slots are in
  `apps/top-app/src/family/gamecom.rs`, and what any slot needs is in
  `apps/top-app/src/attached.rs` and `apps/top-app/src/desktop/attached.rs`. A
  start reads the place in the hint. Only a start that fails there looks in the
  library: files with the digest, and files of the same size whose hash is not
  known yet. "Start without it" empties the slot, as "Nothing" on the page does,
  so the game does not ask again. The mark for a game with saves in the library
  looks at the plain stem only.
- Step 8 is built, in `crates/top-content/src/intv.rs` and
  `apps/top-app/src/library.rs`. A description counts as evidence when its
  `[mapping]` has at least one range and fits the image, and only if the image does
  not say itself which system it is for. The row stamps the place of the `.cfg`
  also while there is none, so a `.cfg` added later is seen.
- Step 9 (2026-12-28). The runtime projects the existing Mega CD, 32X CD and
  pass-through assemblies after power-on (`crates/top-runtime/src/launch/tower.rs`).
  The desktop uses that list in preference to the entry alone. This includes
  launches from `companion_cue`, `x32cd_mode1_v1` and the modem's game. Their
  stored forms, settings keys and S5 stems stay as they were. Reading these
  choices through a common attachment resolver at power-on still needs the
  assembly of ADR-0041 step 8. The projection makes no connector choices.
- Step 10b (2026-12-28). The Marty session and the file of floppy writes are
  built (`crates/top-session/src/marty/saves.rs`,
  `crates/top-runtime/src/family/marty.rs`). The live slot and changes during
  play remain with DESK1 in `docs/research/marty/plan.md`. The desktop entry
  and live changes still need the proofs of F4 to F6.
- The vectors of step 1 corrected three rows of the first version of this
  document: the XEGS (it has a key and does not start), a cartridge with a disc
  in the Mega CD, and MD+ (both have a folder of their own for states, not the
  stem of the cartridge).
- Step 11 is built: the field in the `games` repository, the names and the
  search in `crates/top-ui/src/game_list/names.rs` and `game_list.rs`, the
  option and the family function in `apps/top-app/src/desktop/names.rs`. The
  Odyssey² is the only family with a function, and no title of the build has
  regional names yet. The published database has no record with `names`, so this
  is proved with synthetic records only. The field is additive: a reader without
  it reads the same record, and a file whose `schema_version` is not 1 is
  refused, so the version stays 1.
- That the Zeebo family needs only one package per title (§3.4).
