<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0043 — Graphics packs, content overlays and FMV replacement

- Status: Accepted
- Date: 2026-12-23
- Deciders: owner, delegated to the architecture guardian, who accepted this
  text on 2026-12-23 after one read-only review, with the seven decisions of
  §12 and two conditions on the Mega Drive `Tapped` instantiation (§7.2):
  the step that adds it lands after step 6 of
  [ADR-0041](0041-pluggable-connections-mega-drive.md), and the count of
  invariant I-1 changes only with the guardian's approval of the measured
  numbers. Implementation threads are launched from §10
- Inputs: [ADR-0003](0003-state-model.md) (identity),
  [ADR-0004](0004-cpu-core-form.md) §8 (execution policies),
  [ADR-0005](0005-presentation-enhancement-integrity.md) §6, §7, §8 and §10,
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §1.6,
  [ADR-0023](0023-i18n-fluent.md),
  [the 32X and SVP feasibility note](../research/32x-svp-hd-feasibility.md)
- Issues: #178 (tile and sprite replacement packs) and #179 (disc and ROM
  overlays, FMV replacement), design step only. #161 (patches) is the
  neighbour this text has to agree with
- Number: 0042 is the movie container ADR (pull request #2253)
- Revision 2 (2026-12-23): the read-only review (Muse Spark 1.3). The frozen
  definitions are now exact to the byte, with test vectors (§2.5, §3.1); a
  group needs one fetched neighbour (§3.2); the pack scale is separated from
  today's `Scale` type (§3.3); `lba` and the placement rule say which track
  and which bytes they mean, and what happens to a file with several names
  (§4.3, §4.5); the identity claim is qualified (§4.2). Two findings were
  not adopted and are answered in the pull request
- Revision 3 (2026-12-23): the guardian's acceptance. Status; the two
  conditions on the Mega Drive `Tapped` instantiation and the order they
  give the cut list (§7.2, §10); ADR-0042 is accepted, so the two places
  that said "if accepted" now rely on it (§6.1, §10); `top-content` is
  stated as a correction of the crate name ADR-0005 used (§1.2); §12 records
  the answers
- Amended on 2026-12-23: what the envelope cut had to decide where this text
  was silent ([amendment](#amendment-2026-12-23--what-the-envelope-decided))
- Amended on 2026-12-25: pack formats of other projects, read as they are
  ([amendment](#amendment-2026-12-25--foreign-pack-formats))

Every statement about today's code was read at commit `26162cf19` and carries
a path and line. Nothing here was compiled or run. Every key name, layout and
signature is a proposal until the step that lands it pins it with a test. What
could not be checked is marked **UNVERIFIED** and collected in §12. Titles and
hashes in the examples are invented: they name test media this project will
author (§9), not any published game.

## 0. Decision in brief

1. There are **two products and they never share a switch**. A **graphics
   pack** changes what the player sees and nothing the game can read. An
   **overlay** changes what the machine boots. ADR-0005 already put them in
   different classes (§8.1: informed presentation, and content); this ADR
   gives each a format.
2. Both travel in **one envelope**: a folder, or a zip of that folder, with a
   hand-written `pack.toml` at its root. `kind = "graphics"` or
   `kind = "overlay"` says which product it is (§2).
3. A pack names its game **by hash only**. It never carries a byte of the
   game: tiles are named by a 64-bit key of their bytes, files by their path
   on the disc, ROM ranges by their offset (§2.3, §3.1, §4).
4. A graphics pack rule replaces **a group of cells with one picture**: a PNG
   and a grid of cell keys. The author states whether the picture uses **the
   game's colours** (an indexed PNG that follows the game's palette, so fades
   and palette swaps keep working) or **its own colours** (RGBA) (§3).
5. A **dump mode** writes what is on screen as pictures plus the rules that
   match them, ready to paste. Dumped pictures are the game's own graphics and
   stay on the player's machine (§3.6).
6. A disc overlay is a **sector layer** over a `FrameSource`
   (`crates/top-disc/src/media.rs:61`). Layers form an ordered chain. The
   timeline does not change in format 1. The identity of the result is the
   ordinary `disc-canon-v1` fingerprint of the resulting disc, the value an
   image file holding that same disc would have (§4.1, §4.2).
7. Authors normally write a **file replacement**, not sectors: "this file on
   the disc, with this file of mine". TopEmu compiles it to a sector layer at
   load with a frozen, versioned placement rule, so the same description on
   the same disc gives the same identity on every machine and release (§4.3).
8. **A ROM has no second mechanism.** A ROM overlay is a link in the patch
   chain of #161: byte ranges written by hand, or an existing IPS, BPS, UPS or
   xdelta file wrapped in the envelope (§4.4).
9. **FMV replacement that the game reads is an overlay**, and it works in
   this first format. **FMV replacement drawn over the game's own playback
   is presentation** and is not designed here: §5 states what it needs and
   sends it to a separate issue.
10. **Integrity follows the class.** Graphics packs and the dump are informed
    presentation: no effect on states, rewind or replays, suspended inside an
    integrity epoch. An overlay is content: its result is a different game,
    with its own states, saves and replays, and it is admitted in an epoch
    under that identity (§6).
11. **No pack, no cost.** With no graphics pack a session runs `Play` exactly
    as today, and with no overlay a disc is the same frame source as today.
    The one new cost is in the build: the plain Mega Drive composition gains
    a `Tapped` instantiation (§7.2).
12. First system: **Mega Drive cartridges, then Mega CD**. §3.8 says which
    systems the same format fits later and which it will never fit.

---

## 1. Context

### 1.1 What the issues ask

Both issues are one line each, recreated from the old tracker with no
comments. #178 asks for tile and sprite replacement for the Mega Drive VDP in
the manner of the HD packs known from NES emulation, and for a look at the
32X frame buffer. #179 asks to replace files inside a disc filesystem or a
ROM without touching the original, and for research on FMV replacement.
Nothing in either is implemented, and nothing in either is obsolete.

The 32X question was answered on 2026-12-22 by the feasibility note: by the
time a 32X picture reaches the video chip it is pixels, with no cells and no
edges, and a generic path is a NO-GO. This ADR follows that note and offers
the 32X frame buffer no replacement format (§3.8).

### 1.2 What the code already has

| Need | What exists | Where |
|---|---|---|
| Know which pattern a pixel came from | Every Mode 5 pattern fetch is reported with layer, line, position, pattern address, row, attributes and **the whole pattern as it was at that fetch**. A sprite fetch carries its sprite table index. | `crates/top-bus/src/av.rs:89` and `:97`, `crates/top-bus/src/av/md_layers.rs:31`, `crates/top-vdp/src/ports/render.rs:867` |
| Know what the mux decided | One record per ordinary dot: the three layer inputs, the backdrop, shadow/highlight and the canonical output code. | `crates/top-bus/src/av/md_layers.rs:13` |
| Run fast with a presentation observer | `Tapped`: the `Play` tables and step count, plus the device telemetry an observer subscribes to. No bus record, probe or stop. | `crates/top-core/src/exec.rs:602` |
| A compositor outside the machine | `top-enhance` repeats the layer mux with finer pixels and gives back patches of `S × S` codes per native dot. It depends on `top-bus` only. | `crates/top-enhance/src/lib.rs:1`, `crates/top-enhance/src/compose.rs:80` |
| Paint an enlarged frame | The session enlarges the native surface and paints the patches over it. All of it is host state, never serialized. | `crates/top-session/src/hd.rs:1` and `:95` |
| Report the class | The Mega CD session reports `InformedPresentation` while its scaling option is on, and the achievements policy refuses Hardcore on that class. | `crates/top-session/src/mdcd.rs:730`, `crates/top-achievements/src/policy.rs:175` |
| A disc as a replaceable frame provider | `FrameSource`: `identity`, `media_digest`, `read(frame)`. `CdMedia::with_frame_source` attaches one. | `crates/top-disc/src/media.rs:61` and `:209` |
| Disc identity | `disc-canon-v1`: SHA-256 over the track table, indices and every sector with its subcode. Container-independent. Cached in the data folder. | `crates/top-content/src/disc/model.rs:55`, `crates/top-content/src/disc/stream.rs:66` |
| Mode 1 framing | `cook_mode1` builds sync, header, EDC and ECC around a 2,048-byte payload. | `crates/top-content/src/disc/coding.rs:135` |
| ISO 9660 reading | Primary volume and the files of the **root directory only**. | `crates/top-disc/src/iso9660.rs:117` and `:141` |
| ROM patches | IPS, BPS and UPS in memory, 64 MiB limit, with base and result digests. | `crates/top-content/src/patch.rs:1` and `:98` |
| A patched game as its own entry | The hacks browser launches a patched image under the hack's title; the image is the content. | `apps/top-app/src/desktop/hack_browser.rs:183`, `apps/top-app/src/launch.rs:375` and `:2259` |
| An external pack model | The MD+ soundpack: an immutable imported pack with its own fingerprint, paired to a game by an explicit per-game option. | `crates/top-content/src/disc/mdplus.rs:33`, `apps/top-app/src/desktop/mdplus.rs:19` |

Three gaps decide the work:

- `Tapped` is used by one session only, the Mega CD one
  (`crates/top-session/src/system.rs:575`). The plain Mega Drive session runs
  `Play` and nothing else (`crates/top-session/src/system.rs:443`).
- The compositor knows one source of finer pixels: cells that a Mega CD
  graphics operation produced. A pack is a second source.
- ADR-0005 §8.2 gives the content chain to a crate called `top-media`. No
  such crate exists. `top-content` does that job today (disc import, patches,
  archives), and this ADR places the overlay there. This corrects the crate
  name ADR-0005 used: where ADR-0005 §8.2 says `top-media`, read
  `top-content`.

### 1.3 What a good format has to survive

These are the cases the decisions below were tested against. Each is a way a
pack format fails its author or its player.

- (a) **The game fades to black.** The hero's palette changes every frame for
  half a second. A format that matches on colours loses the match and the
  redrawn hero flickers back to the original on every fade.
- (b) **The enemy is the hero's sprite with another palette.** A format with
  true-colour art only needs every enemy colour drawn again, and the author
  finds out after drawing the first.
- (c) **The author thinks in pictures, the hardware in 8 × 8 cells.** A
  format of one line per cell turns a 32 × 48 character into twenty-four
  entries pointing at twenty-four slivers of an image.
- (d) **The same cell is in two objects.** A patch of flat colour is part of
  the hero's coat and part of a wall. The author wants cloth in one place and
  brick in the other.
- (e) **The pack was made on Windows and is played on Linux.** `Art/Hero.png`
  and `art/hero.png` are the same file on one and not on the other.
- (f) **The player has another revision of the game.** Nothing matches, the
  screen looks stock, and there is no message.
- (g) **A translated file is longer than the original.** There is no room at
  the old position, and the game may read that file by sector number.
- (h) **A pack is shared with the game's graphics inside it.** A format whose
  natural working files are copies of the game's data will be shared that
  way.

---

## 2. The envelope

### 2.1 A folder, or a zip of it

```
pack-test-hd/
  pack.toml          the manifest: the only file with a fixed name
  art/hero-stand.png
  art/font.png
  README.md          optional, for people
```

- A pack is a folder with `pack.toml` at its root, or a `.zip` whose root
  holds `pack.toml`, or a `.zip` whose root holds exactly one folder that
  does. The third form is what most archivers produce.
- A zip uses stored or deflated members only. Assets are read by member, on
  demand; a pack is never unpacked to disk. A zip with two members of the
  same path is refused.
- Paths in the manifest are relative to the manifest, use `/`, and may not
  contain `..`, a drive letter, a leading `/` or a backslash. A file the
  manifest names must be a regular file inside the pack: a symbolic link is
  refused.
- **Names are case-sensitive on every host.** A path that differs from a
  present file only by case is an error that names both spellings (case (e)).
  Names are compared after Unicode normalisation to NFC, so a pack zipped on
  a system that stores decomposed names still finds its files.
- Never scanned or reported: names that begin with `.`, the `__MACOSX`
  folder, `Thumbs.db` and `desktop.ini`. Other files the manifest does not
  name (a README, an editor's working files) are allowed and ignored.

### 2.2 `pack.toml`: the common part

The manifest is [TOML](https://toml.io/en/v1.0.0). The configuration files of
this project already are, it allows comments, and it is comfortable to write
by hand.

```toml
format = 1
kind = "graphics"                    # or "overlay"

[pack]
id = "pack-test-hd"                  # lowercase letters, digits and hyphens
name = "Pack test cartridge, redrawn"
version = "1.0"                      # free text, shown to the player
authors = ["A. Author"]
description = "Hero, font and ground tiles at twice the detail."
url = "https://example.org/pack-test-hd"    # optional

[[game]]
title = "Pack test cartridge"        # a label for people, never compared
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"
```

| Key | Required | Meaning |
|---|---|---|
| `format` | yes | The version of this specification. `1` here. |
| `kind` | yes | `graphics` or `overlay`. Decides the tables that may follow and the class (§6). |
| `pack.id` | yes | Stable across versions of the same pack. Per-game settings remember a pack by it, so an updated pack stays enabled. |
| `pack.name`, `pack.version` | yes | Shown in lists and in error messages. |
| `pack.authors`, `pack.description`, `pack.url` | no | Shown in the pack's details. |
| `[[game]]` | yes, one or more | What the pack is for (§2.3). |

**The class never comes from the manifest's own claim.** ADR-0005 §8.1
resolves the class "from the capabilities an entry is granted". Here `kind`
selects the loader, and the loader decides the capability: a `graphics` pack
is handed layer records and nothing else; an `overlay` pack is handed to
media resolution at power-on and nothing else. No key lets a pack ask for
more.

### 2.3 Naming the game

A `[[game]]` table has one identity key and an optional `title`.

| Key | For | Value |
|---|---|---|
| `rom-sha1` | cartridges and cards | SHA-1, 40 hex digits, of the image exactly as the hacks library hashes it (`apps/top-app/src/desktop/hack_browser.rs:183`): the file's bytes after extraction from an archive, except where a family normalises the image before patching. Today that is one case: a PC Engine card is hashed without its copier header, in CPU order (`hack_browser.rs:169`). A pack and a hack for the same game therefore name the same hash. |
| `disc` | discs | The `disc-canon-v1` fingerprint, 64 hex digits (`crates/top-content/src/disc/model.rs:55`). It is the same for a CUE/BIN and a CHD of the same disc. |

- A pack may list several games: revisions, regions, or a patched result.
- The player does not compute anything. The game's details gain **Copy
  identity for packs**, which puts a ready `[[game]]` table on the clipboard,
  title included.
- **A graphics pack whose list does not match** is not applied, and the
  player is told why (case (f)). Adding it by hand to that game asks once
  whether to use it anyway; the answer is remembered per game. This is safe
  because a graphics pack cannot change the game.
- **An overlay whose list does not match is refused**, always. There is no
  "use anyway" for content.

A hash names a game without containing any of it. A title or a serial would
not identify a revision, and a header copy would be game data.

### 2.4 Versions, unknown keys and errors

- `format` is an integer. A pack with a higher `format` than the build knows
  is refused with "this pack needs a newer TopEmu".
- **An unknown key or table is an error**, reported with its line and, when
  one known key is close, a suggestion. In a hand-written file a misspelt key
  that is silently ignored costs an afternoon. The price is that a later
  build cannot add an optional key inside format 1 without older builds
  refusing packs that use it; the message for that case is the same "needs a
  newer TopEmu", which is true.
- A new key that changes meaning, and any change to a rule marked *frozen* in
  this text (§3.1 keys, §4.3 placement), is a new `format`.
- Every manifest error carries the pack name, the line, what was found and
  what was expected. §8.4 lists them.

### 2.5 The pack digest

`pack-digest-v1` (frozen) identifies what a pack does. It is what lists of
active entries record (ADR-0005 §8.1: "ordered asset or patch digests").

```
SHA-256( "TOP-PACK" 00 ‖ u32 1 ‖ u32 count
         ‖ for each file, in ascending order of its path bytes:
             u32 path length ‖ path ‖ u64 file length ‖ SHA-256(file) )
```

- **The files are `pack.toml` and every file the manifest names** (`image`,
  `with`, `file`, `patch`), each once however often it is named. Nothing
  else in the folder or zip enters: no other file, no directory, no
  timestamp, permission or compression setting.
- A path is the string written in the manifest, as its UTF-8 bytes; the
  manifest's own path is `pack.toml`. The path length counts those bytes.
  Order is by unsigned byte value, and a path that is a prefix of another
  comes first.
- Integers are little-endian. `count` is the number of files hashed.
- A pack that §2.1 refuses (a duplicate zip member, a link) has no digest.

So a folder and a zip of it have the same digest, and editing a README does
not change it. For an overlay this digest is evidence about the chain; the
identity of the game is the digest of the result (§4.2).

---

## 3. Graphics packs

### 3.1 What is matched: the cell key

The unit the hardware fetches is a **cell**: on the Mega Drive in Mode 5,
8 × 8 pixels of four bits, 32 bytes.

- **Cell key** (frozen): XXH64 with seed 0 of exactly 32 bytes, the cell's
  bytes in ascending VRAM address order from the cell's first address. Byte
  `4 × r + b` holds row `r` (0 is the top row): pixel `2 × b` in its high
  nibble and pixel `2 × b + 1` in its low nibble, counted from the left. The
  key is written as the 64-bit value in 16 lowercase hex digits, most
  significant digit first.
  - Today's fetch record hands over each 16-bit word low byte first
    (`crates/top-bus/src/av/md_layers.rs:32`). An implementation swaps each
    pair of bytes to get the order above before hashing.
  - Test vectors: 32 zero bytes give `f6e9be5d70632cf5`; the bytes `00`,
    `01`, … `1f` in that order give `cbf59c5116ff32b4`.
- **Palette key** (frozen): XXH64 with seed 0 of exactly 30 bytes: for each
  colour index from 1 to 15, in that order, two bytes, high byte first. If
  at least one of the cell's 64 pixels has that index, they are the colour
  RAM word of that index on the cell's palette line, as colour RAM was when
  the cell was fetched, ANDed with `0x0EEE`. Otherwise they are `FF FF`.
  Colours the cell does not use cannot break a match.
  - Test vector: a cell that uses indices 1, 2 and 3 only, with the colours
    `0EEE`, `0E00` and `000E`, hashes `0E EE 0E 00 00 0E` followed by 24
    bytes `FF`, and gives `6f1bb120173e5161`.
- The key is computed from the bytes **as they were at that fetch**
  (ADR-0005 §7.1). A cell rewritten half-way down the screen matches twice,
  each part with the bytes it had.
- `"blank"` may be written for the key of the all-transparent cell, the
  first test vector.
- Format 1 defines no key for the 64-byte cells of interlace mode 2; they
  are never replaced (§3.5).

Why a hash and not the bytes: 64 hex digits of cell bytes would be exact and
readable, and would be the game's graphics, in the manifest, in every pack
(case (h)). Why 64 bits: a false match shows the wrong picture on one cell
and can do nothing else, and at a hundred thousand distinct cells the chance
of one collision is below one in a billion. Why XXH64: the matcher hashes
every fetched cell, tens of thousands per field, and the project already
uses this function for its video digests (ADR-0005 §6).

What is deliberately **not** a key: the pattern's address in VRAM (games
move art around every frame), its position on screen, the frame number, and
any value in the machine's memory. The last one is the important refusal. A
condition on RAM would let a pack draw what the game is hiding, and would
make a presentation file depend on the debugger's reach. Format 1 has no
such condition.

### 3.2 A rule: one picture, a grid of cells

```toml
[graphics]
system = "md"
scale = 2
colours = "game"

[[replace]]
image = "art/hero-stand.png"
cells = [
  ["3f9a1c0e52b7d864", "7c01e4a9b3f2d516"],
  ["a2b4c6d8e0f13579", "09dd3b7a1e5c8f24"],
  ["51e0c7a2948b6d3f", "-"],
]
```

- `cells` is a grid: rows from top to bottom, keys from left to right. The
  picture is the grid drawn at the pack's scale: `columns × 8 × scale` pixels
  wide and `rows × 8 × scale` tall. Any other size is an error that states
  the size wanted. This is case (c): the author edits one picture of the
  whole object.
- `"-"` means "no cell here". That part of the picture is not used.
- `cell = "…"` is the short form of a grid of one.
- `match` says how the grid is used:
  - `match = "cell"` (the default): every cell of the grid is replaced
    wherever it is fetched, on its own. The grid is then a **sheet**: a font,
    a tile set. A blank cell in a `cell` rule is ignored with a warning,
    because it would repaint every empty cell of the game.
  - `match = "group"`: a cell is replaced only where its neighbours in the
    grid are its neighbours in the game. This is the neighbouring-pattern
    condition, written as the arrangement the author already has. It answers
    case (d), and it is the only way to draw into a blank cell of an object.

**How a group is compared.** For a plane, the neighbours of a cell are the
cells fetched next to it in the same plane, as displayed after scrolling. For
a sprite, they are the cells of the same sprite (same sprite table index).
The game may flip a whole object; a group is recognised in the four
orientations that produces. A neighbour position that was **not fetched**
(off the picture, masked, or dropped by the per-line sprite limit) counts as
agreeing: the hardware did not look there, so nothing contradicts the group.
A position where a **different** cell was fetched breaks it. Without this
rule an object would snap back to the original while it enters the screen.

**A group needs evidence.** At least one neighbour listed in the grid must
have been fetched and agree. A cell all of whose listed neighbours were not
fetched is not replaced by a group rule. Otherwise the flat cell of case (d)
would turn into cloth on the top row of every wall, where the position above
it is off the picture. The cost is small: an object entering with a single
row or column of cells in view shows the original for those cells until the
next row or column appears.

The decision is made once for each cell the game shows in a field (a cell of
a plane at one position, or one cell of one sprite), from the records of the
whole field, and it holds for every dot of that cell. Rule order (§3.4) then
picks among the rules that apply. The fallback of §3.3 is about what lies
under a transparent pixel and never changes which rule a cell took.

**Conditions.** All are optional. A rule applies where all of them hold.

| Key | Values | Holds when |
|---|---|---|
| `layer` | `"plane-a"`, `"plane-b"`, `"window"`, `"sprite"`, or a list of them | the fetch came from that layer |
| `priority` | `true`, `false` | the cell's priority bit has that value |
| `palette-line` | `0` to `3` | the cell uses that palette line |
| `palette` | a palette key (§3.1) | the colours the cell uses are exactly those |
| `flip` | `"none"`, `"h"`, `"v"`, `"hv"` | the cell is drawn with that flip |

`flip` also changes how the picture is drawn. Without it, the picture follows
the game's flip, like the original cell. **With it, the picture is shown as
drawn.** That is what a sign with writing on it needs: one rule with
`flip = "none"` and one with `flip = "h"`, each with a readable picture.

### 3.3 The picture: colours, scale and transparency

Pictures are PNG and nothing else: lossless, with both an indexed and an
RGBA form, and written by every editor.

**`colours = "game"`: the picture follows the game's palette.**

- The PNG must be indexed, with at most 64 palette entries.
- A pixel's value, reduced modulo 16, is a **colour index** of the game. The
  compositor shows whatever colour the game has in that index, on the cell's
  palette line, at that dot. The colours stored in the PNG's own palette are
  for the editor and are never shown.
- Index 0 is transparent, as on the hardware.
- Consequences: a fade fades the redrawn object (case (a)); a palette swap
  recolours it (case (b)); a palette change in the middle of the screen,
  shadow and highlight all act on it as on the original, through the same
  DAC profile (ADR-0005 §3.2).
- The modulo is there for the dump (§3.6): a sheet that mixes four palette
  lines is written with 64 entries, line × 16 + index, so its colours look
  right in an editor, and it can be edited in place.

**`colours = "own"`: the picture brings its colours.**

- The PNG is 8-bit RGB or RGBA (grey with alpha is accepted). Sixteen bits
  per channel are refused.
- Alpha 0 shows what the game has underneath. Alpha 255 covers it. Values
  between blend, per channel, as `(a × own + (255 − a) × under + 127) / 255`
  on the resolved 8-bit colours. Integer arithmetic only (ADR-0005 §8.3).
- Where the game shadows the dot, each channel is halved. Where it
  highlights, each channel is halved and 128 is added. This is a drawing
  rule for colours the hardware never had, not a model of the DAC; the
  measured ladder is not linear (U-0106).
- The game's palette no longer reaches this picture. During a fade, a rule
  with a `palette` condition stops matching and the original cell shows; a
  rule without one keeps its full colours while the rest of the screen
  fades. The author chooses which, per rule. This is the cost of own
  colours, and the reason `"game"` is the default the dump produces.

`colours` is stated once in `[graphics]` and may be overridden in a rule. It
is never guessed from the file: an editor that quietly converts an indexed
picture to RGBA would otherwise change the pack's behaviour. A picture whose
form does not match its rule is an error that says how to save it.

**Scale.** `scale` is one integer from 1 to 4 for the whole pack. Scale 1 is
a redraw at the original resolution. The limit comes from the compositor
running on the CPU (ADR-0005 §8.3) and from the largest frame a libretro
host must be told at load (ADR-0005 §5.3). Scales 5 to 8 are reserved.

Today's `top_enhance::Scale` has the values 2 and 4 only
(`crates/top-enhance/src/lib.rs:58`), because the Mega CD sampling shifts by
its logarithm. The pack scale is a separate integer. Step G2 makes the
compositor and the surface enlargement take it (the enlargement already
takes a plain factor, `crates/top-session/src/hd.rs:102`); the Mega CD option
keeps its two values.

**Transparency and what is underneath.** A replacement pixel may be
transparent where the original was opaque, and opaque where it was
transparent (redrawn art is rarely the same outline). The compositor then
shows the next layer the hardware fetched at that dot (ADR-0005 §7.1 records
sprites that lost for this purpose). **Where the records cannot say what is
underneath, that sub-pixel takes the colour of the native dot.** A pack
never shows a guess.

### 3.4 Precedence

- **Inside a pack**: rules are tried in file order. The first whose key and
  conditions hold wins. An author puts the specific rule above the general
  one.
- **Between packs**: the player orders the enabled packs of a game. For each
  fetched cell the first pack with a matching rule wins. A pack placed above
  another therefore overrides it cell by cell, which lets a small fix pack
  sit over a large one.
- **Scale between packs**: the session draws at the largest scale among the
  enabled packs and the Mega CD scaling option
  (`crates/top-session/src/settings.rs:808`). Every other one must divide
  it, and is then enlarged without filtering. A pack that does not divide
  (3 against 2) is left off with a message naming both.
- A cell that a pack matches takes the pack's picture even if a Mega CD
  graphics operation produced it; with no pack match the operation's finer
  pixels apply as today.

### 3.5 When the native picture stays

The rules of `top-enhance` (`crates/top-enhance/src/lib.rs:22`) and of
ADR-0005 §7.2 apply unchanged, and a pack adds none of its own:

- If the mux repeated on native inputs does not give the canonical code of a
  dot, the **whole field** is shown native.
- Interlace mode 2 (cells of 8 × 16), Mode 4 lines, 128 KiB VRAM and dots the
  VDP does not decide with the ordinary mux are never replaced. An
  interlaced field is shown native whole, as today
  (`crates/top-session/src/mdcd.rs:669`).
- A field that mixes dot clocks (the fine grid of ADR-0005 §3.2) is shown
  native.
- A picture that is not decoded yet is not waited for. Decoding runs off the
  emulation thread, and until it is done the cell is native. A pack can
  delay its own appearance; it cannot delay a frame (ADR-0005 §5.1).

Matching a pack needs no history: every field is composed from its own
records. So a loaded state, a rewind and a run-ahead frame show the pack at
once, unlike the Mega CD scaling, which must first see the game draw again
(`crates/top-session/src/hd.rs:6`).

### 3.6 The dump

An author's first question is "what is this thing on screen called". The
dump answers it with pictures.

**Tools → Graphics pack → Dump this screen** writes, for the frame on
screen:

```
Packs/_dumps/<game name>-<first 8 digits of its identity>/screen-0001/
  screen.png          the native picture, for reference
  plane-a.png         the visible cells of each layer, laid out as on screen
  plane-b.png
  window.png
  sprites/00.png …    one picture per sprite on screen, its cells as a grid
  rules.toml          one [[replace]] per picture, keys filled in
  README.txt
```

**Tools → Graphics pack → Record new cells** does the same continuously
while it is on: each sprite arrangement and each plane cell not seen before
in this recording is added to numbered sheets and to one `rules.toml`. This
is how the frames of an animation are collected.

- Pictures are written as **indexed PNG with the game's palette at that
  moment**, one native pixel per pixel. An author who enlarges one and keeps
  it indexed has a `colours = "game"` picture; one who paints over it in
  full colour has a `colours = "own"` picture.
- `rules.toml` contains complete rules: `image`, `cells`, `layer`, and as
  comments the palette key, the palette line and where the object was seen.
  The author copies the rules wanted into `pack.toml`, changes `image` to
  the redrawn file, and deletes the rest.
- **Dumped pictures are the game's graphics.** They are written under
  `_dumps`, which is never scanned as a pack, so zipping a pack folder
  cannot include them; and `README.txt` says in three lines that they are
  extracted from the player's own copy, are for editing, and are not to be
  shared (case (h)).
- **Why was this not replaced?** With a pack enabled and the game paused,
  pointing at a cell in the VDP viewer shows its layer, cell key and palette
  key, and for each rule with that key the condition that failed. Without
  this an author cannot tell a wrong key from a wrong condition.
- A pack loaded from a **folder** is reloaded when its files change, at the
  next frame cut. An author saves a picture and sees it.

The dump reads layer records. It is informed presentation like the pack
itself and is unavailable inside an integrity epoch (§6).

### 3.7 Worked example: `pack.toml` of a graphics pack

```toml
format = 1
kind = "graphics"

[pack]
id = "pack-test-hd"
name = "Pack test cartridge, redrawn"
version = "1.0"
authors = ["A. Author"]
description = "Hero, font and ground tiles at twice the detail."

[[game]]
title = "Pack test cartridge"
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[[game]]
title = "Pack test cartridge (revision A)"
rom-sha1 = "a1b2c3d4e5f60718293a4b5c6d7e8f9001122334"

[graphics]
system = "md"
scale = 2                  # every picture below has 16 pixels per cell side
colours = "game"           # indexed pictures that follow the game's palette

# The hero standing: a sprite two cells wide and three tall.
# art/hero-stand.png is 32 x 48 pixels. The bottom right cell is not part
# of the sprite. The bottom left cell is a flat colour that the brick wall
# also uses: group matching keeps the cloth on the hero and off the wall.
[[replace]]
image = "art/hero-stand.png"
layer = "sprite"
match = "group"
cells = [
  ["3f9a1c0e52b7d864", "7c01e4a9b3f2d516"],
  ["a2b4c6d8e0f13579", "09dd3b7a1e5c8f24"],
  ["6e6e6e6e11112222", "-"],
]

# The font is a sheet: each cell is matched on its own, wherever the game
# draws it. art/font.png is 64 x 32 pixels: four cells per row, two rows.
# A real font has more rows; the grid may be as large as the sheet.
[[replace]]
image = "art/font.png"
cells = [
  ["0a11c2d3e4f50617", "1b22d3e4f5061728", "2c33e4f506172839", "3d44f5061728394a"],
  ["4e55061728394a5b", "5f6617283940a5b6", "607728394a5b6c7d", "7188394a5b6c7d8e"],
]

# A sign with writing. The game also shows it mirrored; each direction gets
# its own readable picture, and neither is flipped by the compositor.
[[replace]]
image = "art/sign.png"
cell = "c4d5e6f708192a3b"
flip = "none"

[[replace]]
image = "art/sign-mirrored.png"
cell = "c4d5e6f708192a3b"
flip = "h"

# A painted sky with its own colours (an RGBA picture), shown only while the
# game uses the daytime palette. At dusk the original tile returns.
[[replace]]
image = "art/sky-day.png"
cell = "1122334455667788"
layer = "plane-b"
colours = "own"
palette = "99aabbccddeeff00"
```

### 3.8 Which systems fit this format

`[graphics] system` names the family, and each family that joins defines its
cell and its layer names in its own section of this specification. The key
is always XXH64 of the cell's bytes in that system's pattern memory order.

| System | Fit | Note |
|---|---|---|
| Mega Drive cartridge | **first** | This ADR. |
| Mega CD | **second** | The same VDP. `Tapped` already runs there. Coexists with the scaling option (§3.4). |
| Master System, Game Gear (Mode 4) | fits | Same VDP crate; cells of 8 × 8, four planar bits. Needs fetch records for Mode 4, which are "native-only in v1" in ADR-0005 §7.1. |
| NES, Game Boy, Neo Geo Pocket | fits | Cells of 8 × 8, two bits. Each needs fetch records from its picture chip. |
| PC Engine | fits | Background cells of 8 × 8 and sprite cells of 16 × 16: the cell size is per layer. |
| SNES, tile modes | fits | Cells of 8 × 8 at two, four or eight bits. Mode 7 planes and chip-rendered pictures do not. |
| Neo Geo | fits | Sprite tiles of 16 × 16 and fix-layer cells of 8 × 8; shrinking is then a property of the compositor, not of the pack. |
| Game Boy Advance, tile modes | fits in part | Regular tile backgrounds and regular objects. Affine and bitmap modes do not. |
| Virtual Boy | through a foreign format | Cells of 8 × 8, two bits, and no colours of its own. Players have colour packs already; they are read as they are ([amendment](#amendment-2026-12-25--foreign-pack-formats)). The manifest does not list the system. |
| The Mega Drive layer under a 32X | later | The pack format fits; the compositor has only the Mega Drive mux and would need the 32X select track (ADR-0005 §3.1). Its own issue. |
| 32X frame buffer, SVP | **never with this format** | No cells exist ([feasibility note](../research/32x-svp-hd-feasibility.md)). |
| 3DO, Jaguar, PC-FX | no | Pictures are built from display lists, textures and bitmaps of free size, not from a pattern memory. |
| Atari 2600, 5200, 7800, Lynx | no | Graphics come from registers and display lists read as the beam moves; there is no stable cell to name. |

"Fits" means the manifest and the matching rules of §3 apply as written. It
does not mean the work is small: each system needs its own fetch records, a
compositor for its mux, and a fast execution policy that can carry a
presentation observer.

---

## 4. Overlays

An overlay is **content** (ADR-0005 §8.1): "what the machine boots: a
read-only base image plus an ordered chain of patches or byte and sector
overlays, resolved … into a virtual image with its own identity". The base
file is never written.

### 4.1 The sector layer

The mechanism under every disc overlay is one thing: a **sector layer**, a
set of whole sectors that replace the sectors at the same positions of the
disc beneath.

- It is a `FrameSource` that wraps another `FrameSource`
  (`crates/top-disc/src/media.rs:61`). `read(frame)` returns the layer's
  sector if it has one for that frame, else asks the source beneath. The
  drive, the core and the savestate code see an ordinary disc.
- **The timeline is the base's, unchanged**: the same tracks, indices,
  CONTROL flags and lead-out. A layer cannot address a frame at or beyond
  the lead-out, and cannot change the kind of a sector (data stays data,
  audio stays audio).
- **Subcode is the base's.** A layer replaces the 2,352 main-channel bytes
  of a sector and leaves its 96 subcode symbols alone.
- A replaced sector comes in one of two forms:
  - `mode = "mode1"`: the author supplies the 2,048 user bytes. Sync,
    header, EDC and ECC are generated for that position by the routine the
    ISO importer already uses (`crates/top-content/src/disc/coding.rs:135`).
  - `mode = "raw"`: the author supplies all 2,352 bytes, used as they are.
    This is the form for audio sectors, for Mode 2 sectors, and for a sector
    whose error codes must stay as dumped.

Why the timeline is fixed in format 1: the track starts and the lead-out are
in the table of contents the game reads, and every later audio track would
move. A layer that lengthens a disc is a different disc layout and needs its
own rules for indices, pregaps and subcode. §4.6 lists it as refused, with
the message the author gets.

**Amendment (2026-12-23, step O1, issue #2294).**

- A sector written with `mode = "mode1"` always carries correct sync, header,
  EDC and ECC for its position. The codes of the sector it replaces are
  neither examined nor copied (U-3802).
- The `sectors` form holds its replaced sectors in memory, at most 256 MiB for
  one chain, counting 2,352 bytes per sector. This is a limit of this form.
  Large replacements, such as a movie, are what the `files` form is for.
- The cache key of §4.2 also holds the evidence digest of the base. A cooked
  and a raw image of one disc share a fingerprint but not their sector
  evidence, which the same cache entry stores.

### 4.2 The chain and the identity of the result

- A game entry is a base and an **ordered chain** of overlays. Each layer
  sits on the result of the ones before it; where two layers replace the
  same sector, the later one wins.
- **The identity of the result is `disc-canon-v1` computed over the
  resulting disc** (`crates/top-content/src/disc/model.rs:55`), and its
  `media_digest` likewise. Nothing new is defined. The fingerprint covers
  the track table, the indices, every sector and its subcode, and a layer
  changes sectors only. So an overlay result has the identity of any image
  file that holds the same disc: same layout, same subcode, same sector
  bytes. That is the equality ADR-0005 §8.1 argues for in its failing
  scenario (a). An image that differs in a gap, a flag or one subcode symbol
  is a different disc, with or without an overlay.
- The evidence recorded with states, movies and netplay is the triple of
  ADR-0005 §10.5: the base fingerprint, the `pack-digest-v1` of each link in
  order, and the result fingerprint.
- Computing the result's fingerprint is one pass over the whole disc, like
  the first import of any disc. It runs on a worker with progress, and it is
  cached in the existing identity cache
  (`crates/top-content/src/disc/stream.rs:66`) under a key made of the base
  fingerprint, the ordered pack digests and the placement rule version.
- The chain is fixed at power-on. Identity cannot change in a running
  machine (ADR-0005 §10.3), so changing an overlay means starting the game
  again.
- For a `sectors` overlay, `[[game]]` is compared with the identity of the
  disc **directly beneath it** in the chain: sector numbers mean nothing on
  any other disc. For a `files` overlay it is compared with the **base** of
  the chain, because a file is named by its path and stays findable after
  another overlay.
- An optional `result = "<identity>"` in `[overlay]` makes the pack refuse to
  run unless the result has exactly that identity. An author who wants "this
  overlay, on this disc, and nothing else" writes it.

### 4.3 File replacement

Authors of a disc translation or a mod think in files. A `files` overlay is
a description that TopEmu compiles to a sector layer when the disc is
mounted.

```toml
[overlay]
form = "files"
volume = "iso9660"

[[file]]
path = "TEXT/STORY.BIN"
with = "files/STORY.BIN"
```

- `path` is the file's path in the volume, with `/` between names, spelt as
  on the disc. A version suffix (`;1`) may be left out.
- `with` is the replacement, a file of the pack.
- `place` is `"auto"` (the default) or `"in-place"`.

**Why it is compiled at load and not shipped compiled.** A compiled layer
contains rewritten directory blocks, and those blocks are the game's data
with two numbers changed. The description and the author's own files contain
none of the game (§0, item 3). The player has the disc; the compiler needs
nothing else.

**The placement rule `iso-place-v1` (frozen).** The same description on the
same disc must give the same sectors forever, because the result's identity
is in every savestate made with it. The rule is therefore part of this
specification and never changes inside format 1:

1. **Which volume.** The volume is in the disc's first track, which must be
   a Mode 1 data track. Volume block `n` is the sector `n` after that
   track's INDEX 01, as the existing reader counts
   (`crates/top-disc/src/iso9660.rs:8`). Any other layout is refused (§4.6).
   Read the primary volume descriptor and walk the whole directory tree from
   the root, to a depth of eight. A directory extent reached twice is a
   malformed volume and is refused.
2. **Which record.** Take the `[[file]]` tables in manifest order. Find each
   file's directory record. Refuse a path that is not found, that is a
   directory, or whose record is multi-extent, interleaved, associated, or
   has an extended attribute record.
3. **Other names of the same file.** Every record in the tree with the same
   extent block and the same length as the named one is the same file under
   another name, and is rewritten together with it in step 7. If any record
   overlaps the extent in another way (another start inside it, or the same
   start with another length), the file is refused.
4. **In place.** If the replacement needs no more blocks than the old extent
   has, it is written at the same block. The rest of its last block, and any
   block of the old extent it no longer reaches, are zero-filled. A
   replacement of zero bytes keeps the extent block and sets the length to
   zero.
5. **Moved.** Otherwise, with `place = "auto"`, it goes to the
   lowest-numbered run of consecutive free blocks that holds it. A block is
   *free* when all of this is true:
   - it is below the volume space size the descriptor declares, and inside
     the first track's program area;
   - it is not one of blocks 0 to 15, not a volume descriptor up to and
     including the set terminator, and not a block of any of the four path
     tables the descriptor names;
   - it is in no extent of a file or directory reachable from the root,
     each extent counted as its length rounded up to whole blocks;
   - it was not given to an earlier `[[file]]` of this overlay;
   - in the disc beneath, the sector is Mode 1 and its 2,048 user bytes are
     all zero. Only the user bytes are examined.

   The old extent is left as it was and is not free. If the volume has a
   supplementary or enhanced volume descriptor, nothing is moved: a second
   directory tree would still point at the old extents.
6. **No room.** With `place = "in-place"`, or if no such run exists, or if
   moving is not allowed, stop with an error (§4.6).
7. **The records.** Rewrite the extent block and the length, each in both
   byte orders, in the records of step 3. Nothing else in a directory
   changes, so no directory grows or moves. The path tables stay correct
   without being touched: they list directories, not files, and no
   directory moved.
8. **The sectors.** Every block written is a Mode 1 sector as in §4.1.

**The compile report.** Compiling always produces a report, shown in the
overlay's details and printed by the command-line check (§8.5): for each
file, *in place* or *moved from block A to block B*, its other names if it
has any, and the free blocks left. A moved file carries a plain warning,
because of case (g):

> Many disc games read their files by sector number, not by name. Such a
> game will keep reading the old data of a moved file. If the change does
> not show up in the game, the replacement has to fit in the original space:
> set `place = "in-place"` and make the file no longer than the original.

That behaviour belongs to each game and cannot be known from the disc, so
the format gives the author the choice and the report gives the reason.

**Amendment (2026-12-23, step O2).** Implementing the rule met cases the text
above does not settle. They were decided before any build that places files
was released, so they are part of `iso-place-v1`:

- *An empty file* covers no block. It overlaps nothing, and other empty files
  that record the same block are not other names of it (steps 3 and 5).
- *An extent with an extended attribute record, or interleaved*, covers every
  block from its first to its last, gaps included, when free blocks are looked
  for (step 5).
- *An extent that shares blocks with the descriptors, a path table or the root
  directory*, or that does not lie in the first track, is refused.
- *A path that names several files*, for instance two versions of one, is
  refused until the manifest gives the version. An exact name wins over one
  without its version.
- *The same file named by two `[[file]]` tables*, also through another name,
  is refused.
- *A directory below the eighth level*, the root being the first, makes the
  volume malformed.
- *A sector about to be rewritten in place*, of a file or of a directory, must
  be a clean Mode 1 sector: sync, address, EDC and ECC. Otherwise the file is
  refused (U-3802). The free blocks a file moves to are not checked.
- *Memory.* A `files` overlay is held in memory while the limit of §4.1 allows
  it. A larger one goes to an unnamed temporary file in the identity cache's
  folder, which the system removes with the disc. A caller that gives no such
  folder, as the command line does today, refuses it with the message of §4.6.

**Adding, removing or renaming a file is not in format 1.** All three change
the size of a directory and need rules for moving directories and updating
path tables.

**Other volumes.** `volume` has one value in format 1. A disc with no
ISO 9660 volume, or a game that keeps its data outside the filesystem, uses
the `sectors` form. The 3DO filesystem is a candidate for a second value
(a reader exists in `crates/top-content/src/disc/operafs.rs`); it is its own
issue.

### 4.4 The ROM case, and patches

A cartridge image has no sectors and no files. It has bytes, and #161 has
already built the chain that changes them: IPS, BPS and UPS applied in
memory, base and result checked by digest, the patched image launched as
its own entry (`crates/top-content/src/patch.rs:1`,
`apps/top-app/src/launch.rs:375`).

**A ROM overlay is a link in that chain, not a second mechanism.** The
envelope adds two forms that both resolve through the patch code path to a
result image:

- `form = "bytes"`: byte ranges written by hand, each an offset and a file.
  It is to a binary patch what `files` is to a sector layer: the readable
  source. Ranges are applied in manifest order. Writing past the end needs
  `grow = true` in `[overlay]` and zero-fills any gap, as the IPS policy
  already does (`crates/top-content/src/patch.rs:46`); without it, a range
  that ends past the end of the image is an error.
- `form = "patch"`: an existing IPS, BPS or UPS file, given a name, a target
  and a place in the Packs folder by the envelope. Nothing about the patch
  format changes.

| | Patch from the hacks library | ROM overlay pack |
|---|---|---|
| Comes from | the online games index | the player's Packs folder |
| Names its base by | SHA-1 in the index entry | `rom-sha1` in `[[game]]` |
| Applied by | `top-content` patch code | the same code |
| Result | the patched image, own identity | the same |
| Export | **Export patched ROM** (pull request #2201) | the same command |

Consequences worth stating:

- The identity of a patched ROM is the identity of its bytes. A `bytes`
  overlay, an IPS file and a pre-patched ROM that give the same bytes are
  the same game to states, replays and achievements.
- The 64 MiB limit of the patch code applies
  (`crates/top-content/src/patch.rs:98`).
- `md-checksum = "fix"` in `[overlay]` recomputes the Mega Drive header
  checksum after the ranges are applied, the calculation of
  `testroms/fix_checksum.py`. A hand-edited ROM otherwise fails the check
  many games make at boot, and the author should not need a second tool.
  It is a key of the `bytes` form, it is part of the result's bytes, and it
  is refused when the base is not launched as a Mega Drive cartridge.
- A ROM overlay and library hacks may be chained; the order is the entry's
  chain order, and each link checks the identity beneath it.

The patch formats #161 leaves open (xdelta, patches made against a disc
image file) are importers that would produce a sector layer or a byte
overlay. They are not designed here.

**Amendment (2026-12-24, guardian decision).** `form = "patch"` also takes an
xdelta file (VCDIFF, RFC 3284) made for a cartridge image. #161 has since
added that format to the patch code, so a pack resolves through it like the
other three. This is part of format 1, decided before any release froze it. No
key changes: the first bytes of the file give its format. Many xdelta files
carry no checksum of their base, which is no loss here, because `rom-sha1`
already refuses another base. An xdelta file made against a disc image is still
not designed here.

### 4.5 Worked examples: `pack.toml` of each overlay form

**File replacement on a disc.**

```toml
format = 1
kind = "overlay"

[pack]
id = "overlay-test-english"
name = "Overlay test disc, English text"
version = "0.3"
authors = ["A. Author"]

[[game]]
title = "Overlay test disc"
disc = "5b0c9a7e3d1f4826a9c0e1d2f3b4a5968778695a4b3c2d1e0f9e8d7c6b5a4938"

[overlay]
form = "files"
volume = "iso9660"

[[file]]
path = "TEXT/STORY.BIN"
with = "files/STORY.BIN"

[[file]]
path = "MOVIE/INTRO.STR"
with = "files/INTRO.STR"
place = "in-place"         # the test program reads this one by sector number
```

**Sectors, for data outside a filesystem.**

```toml
format = 1
kind = "overlay"

[pack]
id = "overlay-test-menu"
name = "Overlay test disc, new menu block"
version = "1.0"

[[game]]
disc = "5b0c9a7e3d1f4826a9c0e1d2f3b4a5968778695a4b3c2d1e0f9e8d7c6b5a4938"

[overlay]
form = "sectors"

[[sectors]]
lba = 4210                 # the sector number disc tools show: 0 is the
mode = "mode1"             # first sector of the program area
file = "blocks/menu.bin"   # 4,096 bytes: sectors 4210 and 4211

[[sectors]]
lba = 20000
mode = "raw"
file = "blocks/jingle.raw" # a multiple of 2,352 bytes, here audio samples
```

**Bytes in a ROM.**

```toml
format = 1
kind = "overlay"

[pack]
id = "pack-test-title"
name = "Pack test cartridge, new title screen"
version = "1.0"

[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[overlay]
form = "bytes"
md-checksum = "fix"

[[bytes]]
at = 0x01A000
file = "data/title-tiles.bin"

[[bytes]]
at = 0x000150
file = "data/header-name.bin"
```

**An existing patch file, wrapped.**

```toml
format = 1
kind = "overlay"

[pack]
id = "pack-test-english"
name = "Pack test cartridge, English"
version = "2.1"

[[game]]
rom-sha1 = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c"

[overlay]
form = "patch"
patch = "english.bps"
result = "c0ffee11223344556677889900aabbccddeeff00"   # optional check
```

`lba` is one number for the whole disc, whatever its tracks: the absolute
frame of `top-disc` minus 150, so 0 is the first sector of the program area.
It is the number disc tools show for a sector, and the sector's offset in a
single-file raw image divided by 2,352. It is **not** counted per track. It
equals the ISO 9660 block number of §4.3 only because that rule requires the
volume to be in the first track; on a disc whose data begins in a later
track, the `sectors` form still addresses every sector by this one number.

### 4.6 What format 1 refuses, and what it says

| Situation | Message to the author or player |
|---|---|
| The disc or ROM is not one the overlay lists | "This overlay is for another disc. Yours is `5b0c…`. It lists: …" |
| A replaced file needs more room and none is free, or `in-place` was asked | "`TEXT/STORY.BIN` needs 12 more blocks than the original and the disc has 3 free. Shorten the file by 18,432 bytes." |
| A path is not in the volume | "`TEXT/STORY.BIM` is not on this disc. The folder `TEXT` holds: `STORY.BIN`, `NAMES.BIN`." |
| A sector at or beyond the lead-out, or a change of sector kind | "Sector 251000 is past the end of this disc (250112). An overlay cannot make a disc longer." |
| A `mode1` file that is not a multiple of 2,048 bytes | "`blocks/menu.bin` is 4,100 bytes: 4 more than two blocks." |
| A file record this version cannot rewrite (multi-extent, interleaved) | "`MOVIE/BIG.STR` is stored in several pieces. This version cannot replace it; use the `sectors` form." |
| The first track is not a Mode 1 data track, in the `files` form | "This disc does not keep its files in a Mode 1 first track. Use the `sectors` form." |
| A file whose extent overlaps another file's | "`DATA/A.BIN` shares part of its space with `DATA/B.BIN`. This version cannot replace it; use the `sectors` form." |
| A file must move and the volume has a second directory tree | "`TEXT/STORY.BIN` no longer fits, and this disc has a second file table that would still point at the old place. Make the file no longer than the original." |
| `result` is given and differs | "The result is not the one this overlay expects. The disc or the pack's files have changed." |

**Amendment (2026-12-23, step O1, issue #2294).** The `sectors` form also
refuses the following. Each refusal can be relaxed later without changing what
an accepted pack means.

| Situation | Message to the author or player |
|---|---|
| Two `[[sectors]]` tables of one pack replace the same sector (between packs, the later one wins) | "Sector 4211 is replaced twice in this pack." |
| A named file is empty | "`blocks/menu.bin` is empty." |
| A sector between two sessions of the disc | "Sector 5000 is between two sessions of this disc and belongs to no track." |
| `mode1` on a Mode 2 sector, which §4.1 gives to `raw` | "Sector 4210 is a Mode 2 sector, which `mode1` cannot build. Use `mode = \"raw\"` with all 2352 bytes instead of 2048." |
| A chain that replaces more than 256 MiB (§4.1) | "The overlays of this disc replace more than 256 MiB, the most this version holds." |

**Amendment (2026-12-23, step O2).** The message for a file without room now
gives the longest run of free blocks, because a file moves as a whole and
cannot use free blocks to extend its old place. The `files` form also refuses:

| Situation | Message to the author or player |
|---|---|
| No room | "`TEXT/STORY.BIN` needs 5 more blocks than the original, and the longest run of free blocks on the disc is 6. Shorten the file by 2048 bytes." |
| No room with `in-place` | "`TEXT/STORY.BIN` needs 1 more block than the original, and `place = \"in-place\"` keeps it where it is. Shorten the file by 904 bytes." |
| No ISO 9660 volume, or one whose tables contradict themselves | "This disc has no ISO 9660 file system in its first track. Use the `sectors` form." / "The file tables of this disc contradict themselves. Use the `sectors` form." |
| A path that names a folder | "`TEXT` is a folder, not a file." |
| A path that names several files | "This disc has several files named `TWO.BIN`. Add the version, as in `TWO.BIN;1`." |
| An associated file or one with an extended attribute record, with the multi-extent and interleaved ones | "`MOVIE/BIG.STR` is stored in several pieces or with extra attributes. This version cannot replace it; use the `sectors` form." |
| An extent outside the first track | "`OUT.DA` is not stored in the first track of this disc. Use the `sectors` form." |
| One file replaced by two tables | "`ALIAS.BIN` is replaced twice in this pack, perhaps under another name of the same file." |
| A sector to rewrite is not clean Mode 1 | "`TEXT/STORY.BIN` cannot be replaced: sector 25 would be rewritten, and its error codes or address are not those of a clean Mode 1 sector, perhaps on purpose. Use the `sectors` form with `mode = \"raw\"`." |

A refused overlay stops the launch of that entry. TopEmu never starts the
base game in its place: the player asked for a different game, and saves and
states would land in the wrong entry.

---

## 5. FMV replacement

Two different things are called FMV replacement.

**(1) The game reads the new video.** The movie file on the disc is replaced
by one in the game's own format: subtitled, re-encoded from a better source
at the same data rate. The game decodes it itself. This is an overlay (§4.3,
or §4.1 for streams outside the filesystem), it works in format 1, and it is
content: ADR-0005 §8.1 lists "a disc overlay that replaces a file or a movie
*the guest reads*" under that class. Nothing further is needed.

**(2) A better video is drawn over the game's playback.** The game keeps
decoding its own small, dithered video; the player sees a clean one in its
place. ADR-0005 §8.2 already fixes the contract: "Drawn in native
coordinates, synchronised to the emulated sector and decoder position,
respecting seeks, skips, occlusion and rollback. The native decode, drive
traffic and samples keep running. Without sync, native output." It is
informed presentation, and it may never become content: ADR-0005 §14 rejects
replacing sectors with decoded video because "a guest checksum or a timed
sector read sees different bytes".

Kind (2) is **not designed in this ADR**. It needs four things that do not
exist, and each is a decision of its own:

1. **A position to follow.** The only generic clock of a game's video is the
   disc: which sector the drive has just delivered. No presentation observer
   receives that today. Whether it is enough is not known: a game buffers
   ahead, drops frames and may repeat sectors (U-3804).
2. **A place on screen.** The video is decoded by the game's own code into
   ordinary cells. Following those cells by provenance is what ADR-0005 §8.2
   calls "an ambiguous CPU copy", which falls back to native. So the
   rectangle would be declared by the pack's author, and something has to
   prove per field that the game is showing its video there and not a pause
   menu over it.
3. **A decoder for the replacement.** A video codec in the host: a
   dependency, a binary size and a licence question, none of which a tile
   pack raises.
4. **A test.** An authored disc with a streaming player, so that seek, skip,
   pause, rewind and rollback can be tested without any published game
   (ADR-0005 gate H names exactly these).

**Decision: later, as a separate issue**, opened when (1) is measured on an
authored streaming disc. The envelope leaves room for it (`kind = "video"`
is reserved and refused in format 1), and its manifest would name clips by
sector range, the unit the first requirement points to. Until then the
answer to "can I improve this game's videos" is kind (1).

---

## 6. Integrity

Each row gives the class, what follows from it, and the statement of
ADR-0005 it rests on.

### 6.1 Graphics packs, the dump, and FMV drawn over playback

Class: **informed presentation**. ADR-0005 §8.1 lists "tile and sprite
packs" and "FMV overlay" under it, and §8.2 says "Tile and sprite packs
consume the layer tap".

| Subject | What happens | ADR-0005 |
|---|---|---|
| Content identity | Unchanged. The game is the same game. | §8.1: presentation is not "part of compatibility" |
| Machine state, state hash | Unchanged, bit for bit, pack on or off. The compositor is handed values and has no way to write. | §7.2 "State hash and both digests are identical with the tap on and off (gate L)"; §8.3 |
| Video and audio digests | Unchanged. They cover the canonical field, never the enhanced frame. | §6 "Not … any enhanced output" |
| Savestates | A state does not contain the pack or anything derived from it. A state made with a pack loads without it, and the reverse. The active packs are listed with the state, for information. | §8.1 "A missing presentation pack replays the same guest with the native picture"; recorded "(listed)" |
| Rewind, run-ahead | Work unchanged. Frames nobody sees run `Play`; the frame shown is composed from its own records (§3.5). | §7.3 "Hidden frames run `Play`"; §5.4 |
| Replays and movies | Play back with or without the pack. The pack is listed in the movie's entries and is not a condition for playing or verifying it. | §8.1; §10.5 "the presentation entries, listed" |
| RetroAchievements Hardcore | **Refused in v1.** Entering Hardcore suspends graphics packs and says so; enabling one inside an epoch is refused and the epoch continues. | §10.3 "informed presentation: refused in v1"; §10.2 rule 4 |
| Ranked, Verify | Refused in the same way. A verification runs without packs and loses nothing: the digests it compares never covered them. | §10.1 (purity is common to the three claims); §10.3 |
| Why refused at all | A pack can make a wall transparent. State and digests still match, and the player sees what the game hid. | §10.3 "Determinism does not imply fairness" |

The refusal is also structural. A pack runs under `Tapped`; an epoch runs
`Play` and instantiates nothing else (ADR-0005 §10.2 rule 3).

ADR-0005 §7.3 was written when a pack user had to run `Inspect`. `Tapped`
came later and replaces it for this purpose. Gate L applies to it unchanged:
`Play` contains no tap code, state hash and digests are equal with the
observer on and off, and the cost is measured per composition (U-3800).

The session reports the class through the existing path: an option that
carries `EnhancementClass::InformedPresentation`
(`crates/top-session/src/settings.rs:808`) and the integrity report
(`crates/top-session/src/mdcd.rs:730`). Each enabled pack is one listed
entry: class, `pack.id`, `pack.version`, `pack-digest-v1`. The list recorded
in movies and states is the active-entry list ADR-0042 defines.

### 6.2 Overlays, disc or ROM

Class: **content**. ADR-0005 §8.1: "a translation; a game hack as a library
entry; a disc overlay that replaces a file or a movie *the guest reads*".

| Subject | What happens | ADR-0005 |
|---|---|---|
| Content identity | **Changes.** The game is the result: `disc-canon-v1` of the resulting disc, or the hash of the resulting ROM. | §8.2 "An entry carries base digest, chain digests and the digest of the result" |
| Savestates | Belong to the result. A state of the base is refused by the overlay entry and the reverse, by the identity check every state load already makes. | §8.1: content is recorded in states and is "part of compatibility" |
| Saves on cartridge or backup RAM | Kept per entry, like a hack's. The base's saves are not used unasked. | §10.5 "the initial durable bytes … are reconstructed or validated" |
| Rewind | Unchanged: it is a game like any other. | — |
| Replays and movies | Record base, chain and result, and play only on the same result. | §10.5 "for patched content the base, the chain and the result" |
| RetroAchievements Hardcore | **Admitted**, under the result's identity. The set is the one RetroAchievements identifies for the resulting image, which may be a set for that translation, or none. | §10.3 "content class: admitted, under the identity of the result"; §10.5 "Achievements follow the content identity RetroAchievements computes for the resolved image. A virtual entry never inherits its base game's set." |
| Ranked, Verify | Admitted. Both sides must have the same result identity; how they got it (overlay or pre-patched file) does not matter. | §10.3; §10.5 |
| Changing the chain | Only at power-on. In an epoch it is a new cold boot and a new epoch. | §10.3 "identity cannot change after power-on anyway" |

One point is open and is recorded, not decided: RetroAchievements identifies
some disc systems from a small part of the disc. An overlay that changes
other sectors then has the base's RetroAchievements identity while having
its own TopEmu identity. This ADR does what ADR-0005 §10.5 says, compute
from the resolved image and never copy the base's answer by lineage, which
is also what happens with a pre-patched image on any emulator. Whether
RetroAchievements wants more from an emulator that knows the image is
overlaid is U-3803.

### 6.3 What a pack can never do

- A graphics pack cannot become content: it has no key that reaches media
  resolution, and `top-enhance` cannot name a machine (ADR-0005 §8.3; CI
  rejects a dependency on `top-core`).
- An overlay cannot act after power-on: it is resolved into the image before
  the machine exists.
- No pack carries code, a script or a condition on machine memory.

---

## 7. Where the code lives

### 7.1 Crates

| Piece | Crate | Why there |
|---|---|---|
| Envelope: folder and zip reading, `pack.toml` parsing, validation, `pack-digest-v1`, PNG decoding to plain arrays | `top-content`, new module `pack` | Host file formats live here; it already reads zip archives (`crates/top-content/Cargo.toml:26`). `png` is a test-only dependency of the crate today (`:30`) and becomes a normal one; it gains `toml`, which other crates of the workspace already use. |
| Cell and palette keys, rule matching, group matching, the two picture kinds in the mux | `top-enhance`, new module `pack` | It already repeats the mux with finer pixels. It stays `no_std`, integer-only and dependent on `top-bus` alone: it receives decoded pictures as arrays, never a file. |
| Lending the observer to a run, painting the enlarged frame, the dump's collection of cells | `top-session`, the module that is `hd.rs` today, generalised to "presentation" | It owns the journal and the surface (`crates/top-session/src/hd.rs:19`). |
| Sector layer, chain, result identity and its cache key | `top-content`, new module `disc/overlay` | It implements `FrameSource` beside the other providers and uses the importer's hashing pass. |
| Walking an ISO 9660 directory tree and locating a record | `top-disc`, `iso9660` | The reader is there and is pure: no I/O, a block callback (`crates/top-disc/src/iso9660.rs:22`). It reads the root only today. |
| `iso-place-v1`: free-block search, record rewriting, the report | `top-content`, `disc/overlay` | It is host policy, not media format. |
| ROM forms `bytes` and `patch` | `top-content`, beside `patch.rs` | Same chain, same limit, same digest checks. |
| Discovery in the Packs folder, per-game lists, folder watching | `top-runtime` | It owns configuration and per-game options (`game_options`, used at `apps/top-app/src/disc_target.rs:40`). |
| Lists, toggles, errors, dump commands, the "why not" view | `top-ui` and `apps/top-app` | As for hacks and MD+. |
| How a session receives its packs | `top-host-api` | One optional facet beside `layers()` (`crates/top-host-api/src/lib.rs:133`). Its signature is fixed by the first implementation step and is a decision the guardian reviews (§12). |

Nothing is added to `top-core` or to `crates/top-core/src/md`. The records a
pack needs are already emitted behind `VDP_LAYERS`
(`crates/top-core/src/md/chips.rs:1663`).

### 7.2 Zero cost when no pack is loaded

**At run time, graphics.**

- With no graphics pack enabled for the running game, the session takes the
  `Play` arm it takes today (`crates/top-session/src/system.rs:443` and
  `:586`). No pack code is constructed, no journal exists, no cell is hashed.
- With a pack, it takes a `Tapped` arm. `Tapped` uses the same tables and
  step count as `Play` (`crates/top-core/src/exec.rs:626`); the added work
  is the layer records, one hash per fetched cell and the compositor. Its
  cost against `Play` is unmeasured: U-3800.
- Pack files are opened only for the game being launched. The library scan
  reads `pack.toml` files and nothing else.

**At run time, overlays.**

- With no overlay, `CdMedia` holds the frame source it holds today.
- With one, each frame read makes one lookup in an ordered set of replaced
  sectors before reading beneath. No drive or core code changes.

**In the build.** This is the real cost and it is stated here so that it is
decided and not discovered.

- A graphics pack on a cartridge game needs the plain Mega Drive composition
  to run under `Tapped`. That is one more instantiation of the generic
  scheduler, and the release build is fat LTO with one codegen unit
  ([CONTRIBUTING.md](../../CONTRIBUTING.md), "Release-build and
  scheduler-instantiation budget").
- To keep it to one: the session has **one** presentation observer type for
  both sources of finer pixels (Mega CD operations and packs), with run-time
  subscription flags like the ones observers already have. The Mega CD
  composition then keeps its single `Tapped` instantiation, and the Mega
  Drive composition gains exactly one.
- The step that adds it measures wall time, peak memory and scheduler symbol
  counts of the release build before and after, as CONTRIBUTING requires,
  and reports the frame cost of U-3800. If either is over budget the step
  stops and the guardian decides between the cost and a narrower first
  target (Mega CD only, where the instantiation already exists).
- 32X compositions gain nothing from this ADR.

**Conditions of acceptance.** The guardian accepted the instantiation with
two conditions.

1. **Order.** The step that adds it (G2 in §10) lands after step 6 of
   ADR-0041 is on main. That step turns the four Mega Drive `Composition`
   implementations into one generic driver nest; an instantiation added
   before it would have to be rebuilt by hand.
2. **The count.** ADR-0041 keeps the number of scheduler-loop copies as
   invariant I-1, recorded as `n0` in `tools/md-tower-baseline.json` and
   counted by `tools/md-tower-specialisations.sh`. G2 changes that number.
   It reports the count, the build wall time, the peak memory and the frame
   cost before and after, and the baseline file is updated only when the
   guardian has approved those numbers. If one is over budget, G2 narrows
   to the Mega CD first, as written above, and the Mega Drive cartridge arm
   waits for a decision.

---

## 8. The desktop

### 8.1 Where the files go

- A new data folder, **Packs**, beside Saves, States and BIOS
  (`crates/top-ui/src/settings.rs:257`), movable like the others.
- Anything in it that is a pack (§2.1) is found, to a depth of three
  folders, so a player may sort packs by system or by game.
- Names that begin with `_` are never scanned. `_dumps` is where the dump
  writes (§3.6).
- **Add a pack…** in a game's settings accepts a folder or a zip anywhere
  else. It is remembered by path for that game, as the MD+ soundpack is
  (`apps/top-app/src/desktop/mdplus.rs:19`).

### 8.2 Graphics packs in the game's settings

- A game's settings gain **Graphics packs**: the packs that list this game,
  each with a switch, in an order the player can change (§3.4). Each row
  shows name, version, scale, and one line of status ("1,240 rules",
  "not used: scale 3 does not combine with 2").
- **Changes apply at once**, at the next frame cut. Nothing restarts.
- A key, unbound by default, switches all graphics packs off and on while
  playing. Comparing with the original is the first thing a player does
  with a pack.
- A master switch in Settings → Video turns the feature off for every game.
- While a pack is drawing, the status area shows it. In integrity mode the
  row reads "Suspended in integrity mode" and the switch stays as the player
  left it.

### 8.3 Overlays in the library

- An overlay is a different game, so it is not a switch on the running one.
  A game with overlays in the Packs folder shows them where it shows its
  hacks: as **variants** of the entry. A variant is a base and an ordered
  chain; it has its own saves, states and settings.
- Starting a variant for the first time shows the compile report (§4.3) once
  if any file moved, with the warning of §4.3.
- A variant's details show base identity, each link with its digest, and the
  result identity.
- **Export** writes the resulting ROM, as pull request #2201 does for a hack.
  Exporting a resulting disc image is not in the first cut.

**Amendment (2026-12-23, step O4, cartridges).** The library lists the
variants of a cartridge in its ROM hacks tab.

- **The chains are found, not composed.** Each ROM overlay lists the image
  beneath it, so the hashes give the order: a pack that lists the game's image
  begins a chain, and a pack that lists a result continues it. Every chain is
  shown, each after the one it continues. A result that is already an image of
  its own chain makes no variant.
- **Limits.** A chain has at most 8 links and a game shows at most 32
  variants. The command line has neither limit.
- **Add a pack…** (§8.1) is a button of that tab for a cartridge, since the
  result appears there. The paths are kept in the per-game option `packs`, one
  on each line, for overlays and graphics packs alike.
- An overlay that does not apply is shown with its reason and cannot be
  started. Packs with errors are listed in a fold of the same tab.

### 8.4 Errors a player can act on

Every message names the pack and says what to do. A graphics pack with an
error is left off and the game runs. An overlay with an error stops that
variant (§4.6).

| Cause | Message |
|---|---|
| Newer format | "*Name* needs a newer TopEmu (pack format 2, this version reads 1)." |
| Syntax or unknown key | "*Name*, `pack.toml` line 14: unknown key `colour`. Did you mean `colours`?" |
| Not for this game | "*Name* does not list this game. It lists: *titles*. Use it anyway?" (graphics only) |
| Missing picture | "*Name*: `art/hero.png` (line 20) is not in the pack. Found `art/Hero.png`: names are case-sensitive." |
| Wrong picture size | "*Name*: `art/hero-stand.png` is 32 × 40. Two by three cells at scale 2 need 32 × 48." |
| Wrong picture form | "*Name*: `art/font.png` is not an indexed picture. Save it with 16 colours, or set `colours = \"own\"` for this rule." |
| Scale conflict | "*Name* (scale 3) cannot be combined with *Other* (scale 2). Switch one off." |
| Too large | "*Name* needs 700 MiB of memory for its pictures. The limit is 512 MiB." |
| A rule that can never match | "*Name*, line 31: this rule replaces the empty cell everywhere. Use `match = \"group\"`." (warning) |

The decoded pictures of all enabled packs of a session are limited to
512 MiB. All of these strings are cross-system and go in the surface locale
files (ADR-0023).

### 8.5 Without the desktop

`topemu pack check <folder or zip>` validates a pack and prints every error
of §8.4. With `--base <game>` it also compiles an overlay and prints the
report and the result identity. Authors run it before sharing, and it needs
no window.

---

## 9. Tests

Every test uses media this project authors. No test needs a published game,
and the suite runs with no corpus.

**Authored media to add.**

- `testroms/packs/tiles.s`, a Mega Drive cartridge that draws a fixed scene
  from cells defined in its source: both planes and the window, sprites with
  each flip, both priorities, one cell on two palette lines, a fade, a
  palette change in mid-screen, shadow and highlight, a cell rewritten in
  mid-field, one flat cell used in two objects, and a sprite entering from
  each edge. Its cell keys are constants of the test, computed from the
  source.
- A generator, in test code, of a small ISO 9660 volume: nested folders,
  files of known bytes, free zero blocks, an aliased extent and a
  multi-extent file. It is wrapped as a disc by the existing cooked-ISO
  import.
- The existing authored disc of `testroms/mcd` (a Mode 1 track, an XA track
  and an audio track; `testroms/mcd/DISC.md`) for the sector form.

**What is tested.**

| Area | Test |
|---|---|
| Envelope | Each error of §8.4 from a minimal manifest, with its line. A folder and its zip give the same `pack-digest-v1`. Path escapes, links out of the pack and case mismatches are refused. |
| Keys | The three test vectors of §3.1, and the keys of the authored cells as constants written in the test, so the frozen definitions cannot drift. A digest vector for §2.5 from a three-file pack built in the test. |
| Recomposition | A pack whose every picture is the original cell enlarged gives exactly the native frame enlarged, on every scene of the test cartridge (the acceptance test of ADR-0005 §7.2). |
| Gate L | State hash, VID2 and AUD1 are equal with the pack on and off, over a run of the test cartridge. |
| Game colours | During the fade and across the palette change, each replaced pixel has the colour the game gives its index. |
| Own colours | Alpha 0, 255 and a middle value over a known background; shadow and highlight by the rule of §3.3. |
| Groups | The flat cell is cloth on the hero and untouched on the wall. A sprite half off each edge keeps its replacement. Each of the four flips is recognised. |
| Precedence | Rule order inside a pack, pack order, and a refused scale combination. |
| Fallbacks | An interlaced field and a field with a mux mismatch are native whole. An undecoded picture shows native and never stalls a frame. |
| Dump | Dumping a scene and using the written rules with the written pictures as a pack at scale 1 reproduces the native picture. |
| Sector layer | Replace a Mode 1 sector and read it back framed; replace an audio sector raw; refuse a change of kind and a sector at the lead-out; a later layer wins. The timeline and subcode equal the base's. |
| Identity | The result fingerprint of an in-place replacement equals the fingerprint of a disc generated directly with the new file. Two compiles give the same fingerprint. The identity cache hits on the same chain and misses when a pack file changes. |
| Placement | Shorter, equal, empty, longer into free blocks, no room, `in-place` refused, two names for one file rewritten together, an overlapping extent refused, multi-extent refused, a second directory tree forbids moving, a volume outside the first track refused, a block taken by an earlier file is not reused, old extent untouched after a move. |
| Guest view | An authored Mega CD program reads a file through the drive and reports a byte: the overlay's byte with the overlay, the original without. A state of one is refused by the other. |
| ROM forms | A `bytes` overlay and the IPS that encodes the same change give identical images. `md-checksum = "fix"` gives the value `testroms/fix_checksum.py` gives. |
| Integrity | With a graphics pack the report lists informed presentation and the Hardcore policy refuses (`crates/top-achievements/src/policy.rs:175`). With an overlay it lists content with base, chain and result, and does not refuse. |

Fuzzing the manifest and PNG readers with malformed input is wanted and is
its own task.

---

## 10. Pull requests

Sizes are changed lines including tests and locale files: **S** under 300,
**M** 300 to 800, **L** 800 to 2,000. They are estimates made without
compiling anything.

**Graphics packs (#178)**

| # | Content | Size | Needs |
|---|---|---|---|
| G1 | Envelope in `top-content`: folder and zip, manifest, errors with lines, `pack-digest-v1`, PNG decoding, `topemu pack check`. No effect on a running game. | L, about 1,300 | — |
| G2 | First picture on screen: keys and `match = "cell"` with `colours = "game"` in `top-enhance`; one presentation observer in `top-session`; the Mega Drive `Tapped` arm with the build and frame measurements of §7.2; the session facet; the authored test cartridge. | L, about 1,800 | G1; step 6 of ADR-0041 on main; the guardian's approval of the measured numbers before it merges (§7.2) |
| G3 | `match = "group"`, `flip`, `palette`, `palette-line`, `priority`. | M, about 700 | G2 |
| G4 | `colours = "own"`: blending, shadow and highlight rule, combining scales. | M, about 800 | G2 |
| G5 | Desktop: Packs folder, per-game list and order, live switch, key, status, every message of §8.4 in the five locales, folder reload. | L, about 1,500 | G2 |
| G6 | Dump: this screen, record new cells, `rules.toml`, the "why not replaced" view. | L, about 1,300 | G3, G5 |
| G7 | Mega CD: packs together with the scaling option. | S to M, about 400 | G4 |

Later, one issue each and not sized here: the Mega Drive layer under a 32X;
Mode 4 for Master System and Game Gear; every other system of §3.8.

**Overlays (#179)**

| # | Content | Size | Needs |
|---|---|---|---|
| O1 | Sector layer as a `FrameSource`, chain, result identity and cache key, the `sectors` form, launch of a disc with a chain from the command line. | L, about 1,200 | G1 (the envelope) |
| O2 | Directory tree walk in `top-disc`; `iso-place-v1`, the report and the `files` form in `top-content`; the ISO generator for tests. | L, about 1,500 | O1 |
| O3 | ROM forms `bytes` and `patch` through the patch chain; `md-checksum`. | M, about 500 | G1 |
| O4 | Desktop: overlay variants in the library, chain order, compile report, details, the messages of §4.6 in the five locales. | L, about 1,400 | O2, O3 |
| O5 | Evidence: base, chain and result in states, movies and the integrity report; achievements identification from the resolved image. | M, about 600 | O1; the active-entry list of ADR-0042 |

**FMV drawn over playback**: no pull request. One research issue with the
four requirements of §5.

About 13,000 lines in twelve pull requests. G1 comes first for both issues.
After it the two lines of work do not touch the same files and can run in
parallel. G2 is the step with risk: it is the only one that adds build cost
and the only one whose result (the frame cost) could change the plan.

Order. G1, O1 and O3 wait for nothing outside this list and start first. G2
waits for G1 and for step 6 of ADR-0041 (§7.2), and G3 to G7 follow it. O2,
O4 and O5 depend only on the overlay line and on G1.

---

## 11. Alternatives rejected

- **Adopt the HD pack format of the Mesen emulator.** As publicly described,
  it is a line-based text file made for NES and PC Engine tiles, it stores
  the tile's bytes in the file for games whose patterns live in RAM (case
  (h)), and its
  conditions include tests on machine memory, which §3.1 refuses. A converter
  from it to this format can be written for the systems of §3.8 when they
  arrive. This is recalled from the feature's public documentation, not
  checked for this ADR, and no source was read.
- **The cell's bytes as its key.** Exact and readable, and the game's
  graphics in every manifest.
- **SHA-256 keys.** Four times as long to write and far slower per fetch,
  for a property (resistance to deliberate collisions) that a presentation
  file does not need.
- **One rule per cell.** Case (c).
- **True colour only**, as the NES packs are. Cases (a) and (b): on a
  machine whose games recolour everything through the palette, it is the
  wrong default. **Game colours only** would forbid the painted backgrounds
  that are the reason some packs exist.
- **Guessing the picture kind from the PNG type.** An editor's export
  setting would silently change behaviour.
- **Conditions on position, frame number or memory.** §3.1.
- **JSON, YAML or XML for the manifest.** JSON has no comments and is
  unforgiving by hand; YAML's rules surprise authors; XML is heavy for
  twenty lines. TOML is already in the project.
- **Shipping compiled sector layers as the normal form.** They contain the
  game's directory blocks. The `sectors` form exists for data that has no
  file, and there the author supplies only their own sectors.
- **A binary disc patch format as the native overlay** (the formats used for
  patching disc image files). They address bytes of one particular image
  file, so they depend on the container, and a patch made against a BIN does
  not describe a CHD. Importers for them are possible later (§4.4).
- **Letting an overlay lengthen the disc.** §4.1.
- **Zero-filling the old extent of a moved file.** It would turn "the game
  shows the old text" into a crash for a game that reads by sector number.
  Leaving the old data is the smaller surprise; the report says what
  happened.
- **A separate overlay mechanism for ROMs.** Two chains for the same bytes,
  with two identity rules to keep equal (§4.4).
- **One pack that is both graphics and overlay.** Its two halves have
  different classes, and one switch could not be honest about both (§0,
  item 1). A project that has both ships two packs.
- **Treating a disc overlay as presentation** so that it could be switched
  while playing. The guest reads it. ADR-0005 §14.

---

## 12. Unknowns and what is unverified

Filed with this ADR:

| | Question |
|---|---|
| [U-3800](../unknowns/U-3800-packs-tapped-md-cost.md) | What does running the plain Mega Drive composition under `Tapped` with a pack cost, per frame and in the release build? |
| [U-3801](../unknowns/U-3801-overlay-hardcoded-sector-reads.md) | How common is reading files by fixed sector number, and can it be detected for one game? |
| [U-3802](../unknowns/U-3802-overlay-regenerated-sector-codes.md) | Can a game tell a regenerated Mode 1 header, EDC and ECC from the original's? |
| [U-3803](../unknowns/U-3803-overlay-retroachievements-disc-identity.md) | Which RetroAchievements disc identifications see an overlay's change, and what does RetroAchievements expect when they do not? |
| [U-3804](../unknowns/U-3804-fmv-sync-from-delivered-sectors.md) | Is the last delivered sector enough to synchronise a replacement video with a game's own playback? |

**UNVERIFIED**, to be settled by the step named:

- That `Tapped` instantiates on the plain Mega Drive composition with no
  change in `top-core`, and what it costs (G2, U-3800).
- That the records of `MdLayerEvent` let the compositor show the right layer
  under a transparent replacement pixel in every case. Today's compositor
  keeps the winning sprite and one "fringe" candidate per dot
  (`crates/top-enhance/src/compose.rs:61`). Where that is not enough, the
  rule of §3.3 applies: the native dot (G2, G3).
- The shape of the session facet that receives packs (G2).
- That the overlay's hashing pass can share the base import's pass, so that
  a first mount reads the disc once and not twice (O1).
- The ISO 9660 field positions used by the placement rule were written from
  memory of ECMA-119 and are checked against the standard in O2. The existing
  reader agrees on the two this ADR depends on: the volume space size and the
  directory and multi-extent flags (`crates/top-disc/src/iso9660.rs:127` and
  `:150`).
- The 512 MiB picture limit and the scale limit of 4 are chosen, not
  measured (G4, ADR-0005 gate H).
- The test vectors of §3.1 were computed for this ADR with a small XXH64
  written from the public algorithm description and checked against three
  published values. G2 confirms them with the workspace's own XXH64.

**Decisions the guardian checked**, because they reach outside the two
issues. All seven were accepted on 2026-12-23:

1. One more scheduler instantiation for the Mega Drive composition, with one
   shared presentation observer type (§7.2). Accepted with the two
   conditions of §7.2.
2. A new optional facet on `CoreSession` for handing packs to a session
   (§7.1). Accepted; G2 brings the signature to the guardian.
3. A new data folder, Packs (§8.1). Accepted.
4. Extending `top-disc`'s ISO 9660 reader to the whole directory tree (§7.1).
   Accepted, on the condition that it stays pure, with a block callback.
5. Overlays live in `top-content`, where ADR-0005 wrote `top-media` (§1.2).
   Accepted as a correction of that crate name.
6. The frozen definitions: the two keys of §3.1, `pack-digest-v1` and
   `iso-place-v1`. Accepted. They freeze when the steps that land them
   merge (G1, G2 and O2), and after that change only under a new version
   name.
7. An overlay result is treated by RetroAchievements identification exactly
   as a pre-patched image (§6.2, U-3803). Accepted; U-3803 stays open.

## 13. What this ADR does not decide

The replacement of music and voices (ADR-0005 §8.2, "Replacement audio"),
which needs stems and is a third product. The graphics pack sections for
systems other than the Mega Drive family. Importers that convert other
communities' pack and disc patch formats (reading one as it is has an
[amendment](#amendment-2026-12-25--foreign-pack-formats)). Any online index or download of packs: packs
are files the player brings. FMV drawn over playback (§5). The libretro
core's way of receiving a pack.

## Supersession

None. This ADR fills "the pack format", which ADR-0005 §13 left open, and
gives the content chain of ADR-0005 §8.2 its disc and ROM overlay forms. It
corrects one crate name of ADR-0005 §8.2 (§1.2) without editing that text.

## Amendment (2026-12-23) — what the envelope decided

Decided by the architecture guardian for
[#2295](https://github.com/Tower-of-Power/topemu/issues/2295). Cut G1 (pull
request #2298) met cases that this text does not settle. These are its answers.
None of them changes the key set of format 1 or `pack-digest-v1`.

1. **The digest vector of §9.** The three-file pack is `pack.toml`, the
   constant `DIGEST` of `crates/top-content/src/pack/tests.rs`, with the files
   it names: `z/é.bin` (the 256 byte values in order) and `a.bin` (the five
   bytes `first`). Its `pack-digest-v1` is
   `73d05749eb7aa677c475bfeda384878bb67beaefe34e3700d7e2ac7e40f5d9dc`.
2. **Two spellings of one file.** A manifest that names one file by two strings
   which only Unicode normalisation (NFC) makes equal is refused. The digest
   hashes the string as written, so it would count that file twice.
3. **Required keys.** `volume` in an overlay of form `files`, and `colours` in
   `[graphics]`, have no default.
4. **Games and forms.** The disc forms (`files`, `sectors`) list games by
   `disc`. The ROM forms (`bytes`, `patch`) list them by `rom-sha1`. The other
   key is an error, because it could never match.
5. **Ignored names.** A manifest cannot name a file that §2.1 ignores.
6. **An overlay with no entries is refused.** An overlay without one
   `[[file]]`, `[[sectors]]` or `[[bytes]]` table of its form changes nothing,
   and is an error of the pack in `topemu pack check` and at launch alike. The
   form `patch` always has its entry, because `patch` is a required key.

## Amendment (2026-12-25) — foreign pack formats

Decided by the architecture guardian. The owner asked for colour in Virtual
Boy games, for which players already have packs made for another project. §13
left such formats open. This text admits them, for any family.

**What it is.** A *foreign pack* is a graphics pack in a format this project
did not define. TopEmu reads the player's file as it is. It never writes one
and never converts one. A foreign pack is not an envelope of §2: it has no
`pack.toml`, and format 1 gains no key.

1. **The description is ours.** The reader is written from a description of
   the format in our own words, which stands in the reader's module header with
   its sources. No code of the other project is copied
   ([CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).
2. **No foreign content.** We ship no pack of theirs. Test packs are synthetic:
   a writer in the test builds them.
3. **Where the reader lives.** With the family, not in a kernel crate and not in
   `top-content::pack`. It gives the compositor of its family plain rules in
   memory.
4. **What rules can say.** §3 names a cell by its bytes, its palette and its
   layer. A rule may now also depend on:
   - **the map cell**: the place in the map memory from which a background
     cell was fetched. This is a place in the game's own drawing data, not a
     position on the screen, which §3.1 refuses;
   - **the context**: whether a cell that marks an object was drawn near this
     one in the frames shown last.

   Both are general capabilities of a rule in memory. They read what the picture
   chip fetched and never the processor's memory, so the refusal in §3.1 of a
   condition on RAM stands. The manifest of format 1 cannot write them; a later
   `format` may.
5. **Naming the game.** The key inside the foreign file is accepted as that
   format's key, even when it is weaker than SHA-1. It must agree with the image
   that was loaded.
   - In the Packs folder, a pack for another game is not used for this one, as
     with any pack.
     A file without a key is never used there, whatever its name.
   - Beside the ROM, a file with the ROM's name says which game the player
     means. If its key disagrees, the pack is refused and the player is told.
     If the format allows a file without a key, the name is enough.
6. **Discovery and precedence.** The Packs folder is searched as in §8.1, and
   the folder of the ROM for a file with the ROM's name. A native pack goes
   before a foreign one. Beside the ROM goes before the Packs folder. Two in the
   Packs folder go in the order of their paths.
7. **Identity.** `pack-digest-v1` (§2.5) over exactly one file: `count` is 1 and
   the path is a constant that the format's entry below fixes, because the
   player may give the file any name. A list of active packs names it by that
   digest.
8. **Integrity.** As a native graphics pack (§6.1): informed presentation,
   suspended in integrity mode, and no part of a state, a movie or a digest of
   the picture.
9. **Untrusted input.** A foreign file is refused above a size its entry fixes.
   Every count in it is checked against the bytes that are left before anything
   is allocated for it. A damaged file is refused whole and the player is told.

### Entries

| Family | Extension | Key | Digest path | Largest file | Versions read |
|---|---|---|---|---|---|
| Virtual Boy | `.vbcp` | CRC-32 and size of the ROM, at the end of the file; older files have none | `pack.vbcp` | 64 MiB | 1, 2 and 3 |

Virtual Boy: the format is that of VBoyColor
(<https://github.com/yuk27/VBoyColor>, read at commit `9d1e5178`). A pack holds
hashes of characters and the colours of their pixels. The console makes light
of one colour, so the colours replace nothing the game chose; fades of the game
still dim them. The technique is described in
[the colour note](../research/vb/colour.md).
