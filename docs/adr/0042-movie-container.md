<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0042 — One movie container: recording, replay and the active-entry list

- Status: Proposed
- Date: 2026-12-23
- Deciders: owner, delegated to the architecture guardian, who approves or
  amends this text. Implementation threads are launched from §4 after that
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md) §3.6 and §7,
  [ADR-0003](0003-state-model.md) §5.4, §6.3, §7 and §10,
  [ADR-0005](0005-presentation-enhancement-integrity.md) §6, §8 and §10,
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §1.6 and §1.7,
  [ADR-0013](0013-debugger-stop-and-replay.md),
  [ADR-0022](0022-retroachievements.md) §5,
  [ADR-0040](0040-multi-machine-bench.md) §2.5, §2.9 and §2.10
- Issues: #162 (movie format and recording) and #175 (enhancement layer and
  policy: the list of active entries recorded in movies and states), design
  step only. #163 (input roll, scripting) is a consumer and is not designed
  here

Every statement about today's code was read at commit `26162cf19` and carries
a `file:line`. Nothing here was compiled or run. Every layout and signature is
a proposal until the step that lands it pins it with a golden test. What could
not be checked is marked **UNVERIFIED** and collected in §7.

## 0. Decision in brief

1. There is **one movie container** for every family and for the bench: the
   bench movie `TOPM` of ADR-0040, grown to **version 2**. A single game is a
   bench of one seat. No family owns a movie format.
2. A movie is a **manifest**, a **start**, a **log**, and optional
   **anchors**, **keyframes**, **counters** and **author metadata**, in
   tagged sections. The first three decide what the movie is. The rest can be
   dropped without changing it.
3. The manifest says, per seat, what a replay must rebuild: system, emulation
   law (core, behaviour epoch, schema digest, field cut), ordered media and
   firmware digests, the durable images the machine started with, the boot
   record, and the **active-entry list**: every option, hack, cheat, patch and
   pack that is active, with its class. That list is the #175 part. It is
   defined once, in `top-host-api`, and the same bytes serve states and the
   netplay handshake later.
4. The log is the bench log: accepted host events and bench events in
   acceptance order, keyed by the turn counter. An event may carry a time
   inside the field, so per-field and sub-field input are one record. Port
   and device changes, disc and tray changes, resets and power are already
   host events or bench events and need no new record. One record is new:
   **taint**.
5. The recorder sits at the **one door** (ADR-0003 §10). For a single game
   that is the two places where the runtime driver pushes a host event.
   Mega Drive recording changes nothing under `crates/top-core`.
6. Replay **checks itself** against state hashes at anchors. A mismatch stops
   the playback at a bench cut and reports the first anchor that differs. It
   never continues in silence and never repairs itself from an embedded
   state.
7. The existing per-family recordings are **ported and then removed**, one
   family per pull request. Their identity structs stay and produce the
   manifest. No importer is written for their private byte formats, because
   no shipped program ever wrote one for a user.
8. Community formats are read and written by a **separate tool**. Nothing in
   `top-core`, `top-session` or `top-workbench` knows them. The FM2 reader
   leaves `top-session`.
9. The file follows the **append-only** rule: a new row in
   `schemas/bench.lock`, version 1 keeps decoding, section tags, record tags,
   event tags and entry classes are never reused.
10. Mega Drive recording and desktop record and play come first (§4, steps 2
    to 6).

## 1. Context

### 1.1 What was asked

#162 asks for movies anchored at power-on or at a savestate, rerecords, frame
advance, a lag counter, and import and export of community formats where
feasible. #175 asks that enhancements be recorded in states, movies and
netplay. The owner's architecture goal is one reusable mechanism, not one
format per family. Deterministic replay is a base property of the kernel: no
wall-clock time, randomness or thread timing in `top-core` (`AGENTS.md`).

### 1.2 What exists

**The door and its bytes.** A machine changes only through runs, loads and
host events (ADR-0003 §10, `docs/adr/0003-state-model.md:1073-1108`). A
session takes an event with `CoreSession::push_event`
(`crates/top-host-api/src/lib.rs:87`); an event has an optional time and a
kind (`crates/top-host-api/src/lib.rs:227-232`), and one without a time is
stamped at the cut (`crates/top-session/src/md.rs:424-432`). The 38 kinds
(`crates/top-host-api/src/lib.rs:317`) already cover pads and every other
controller, `Reset`, `DiscEjected`, `DiscIndex`, option changes (which is how
a Mega Drive port changes device), and the attach events of the Atari and
Jaguar families. `top_host_api::wire` gives every kind stable bytes with
append-only tags, "for movies and netplay"; an older build refuses an unknown
tag and never skips it (`crates/top-host-api/src/wire.rs:2`, `:14-27`,
`:223`).

The desktop driver pushes host events in two places: commands
(`crates/top-runtime/src/driver.rs:1443-1446`) and the per-field input latch
(`crates/top-runtime/src/driver.rs:1738-1768`). The latch sends one pad event
per seat per field, stamped at the cut, whether or not anything changed
(`crates/top-runtime/src/input.rs:1268-1322`).

**The bench movie.** `top-workbench` already defines a movie: a starting cut
and the log from there (`crates/top-workbench/src/movie.rs:2-28`), magic
`TOPM`, version 1 (`:44-45`), pinned in `schemas/bench.lock` with a golden
fixture (`crates/top-workbench/tests/fixtures/movie-v1.hex`). The start is
power-on (identity and routes) or a bench file (`:54-61`). The log holds
`(turn, seat, HostEvent)` and seven bench events: route, reset, remove, hold,
release, import and a value from outside the bench
(`crates/top-workbench/src/log.rs:14-66`). It replays through a cursor
(`crates/top-workbench/src/log.rs:120-157`). The crate is kernel-free and
depends only on `top-time` and `top-host-api`
(`crates/top-workbench/Cargo.toml`). Nothing outside the crate writes or reads
a movie: the bench runtime only hands over the log
(`crates/top-runtime/src/bench/mod.rs:129`).

The identity a bench compares is thin for a movie. A seat is a system name and
three digests (`crates/top-workbench/src/seat.rs:24-33`). The desktop fills
`media` with the digest of the library key, and `options` with the options
chosen for that game and the board
(`apps/top-app/src/desktop/locked.rs:80-96`); `law` is the core name and the
behaviour epoch, or the version text when a session reports no epoch
(`crates/top-runtime/src/bench/seat.rs:55-65`,
`crates/top-runtime/src/session.rs:168-170`). A general option that changes
the machine is not in the identity; the comment says the state checks it at
load (`apps/top-app/src/desktop/locked.rs:76-79`). A movie from power-on has
no state to check it with.

**Per-family recordings.** Twenty-one types in `top-session`, each with its
own identity struct. Most have the same shape: a File checkpoint of the
start, then accepted inputs with the cut that accepted them and their time.
The Atari 5200, XEGS and Game Boy Advance ones start from a cold boot that an
identity describes, with no checkpoint:

| Type | Where | Own byte format |
|---|---|---|
| `NesMovie` | `crates/top-session/src/nes/movie.rs:23` | no |
| `GbMovie` | `crates/top-session/src/gb/movie.rs:22` | no |
| `GbPairMovie`, `GbQuadMovie` | `crates/top-session/src/gb_pair.rs:766`, `gb_quad.rs:689` | no |
| `GbaMovie` | `crates/top-session/src/gba/movie.rs:44` | `GBAMOV\x01` (`:17`) |
| `GbaLinkMovie` | `crates/top-session/src/gba/link/movie.rs:33` | `GBLKMOV\x01` (`:16`) |
| `SnesMovie` | `crates/top-session/src/snes/movie.rs:84` | `TOPSNESM` version 2 (`:24-25`) |
| `PceMovie` | `crates/top-session/src/pce/movie.rs:32` | `TOPPCEMV\x01` (`:20`) |
| `PcfxMovie` | `crates/top-session/src/pcfx/movie.rs:32` | `TOPPCFXM` version 1 (`:15-16`) |
| `LynxMovie` | `crates/top-session/src/lynx/movie.rs:27` | `TOPLYNXM` version 1 (`:12-13`) |
| `LynxLinkMovie` | `crates/top-session/src/lynx_link.rs:1210` | `TOPLXLKM` (`:46`) |
| `JagMovie` | `crates/top-session/src/jag/movie.rs:40` | `TOPJAGM\x01` (`:13`) |
| `TdoMovie` | `crates/top-session/src/tdo/movie.rs:20` | `TOPTDOM\x01` (`:16`) |
| `A2600Movie` | `crates/top-session/src/a2600/mod.rs:303` | no |
| `A5200Movie` | `crates/top-session/src/a5200/movie.rs:80` | `TOPA52MV` versions 1 and 2 (`:25-26`) |
| `A7800Movie` | `crates/top-session/src/a7800/movie.rs:23` | `A780M` (`:12`) |
| `A8Movie` | `crates/top-session/src/a8/movie.rs:31` | no |
| `NeoGeoMovie` | `crates/top-session/src/neogeo.rs:482` | no |
| `NgpMovie` | `crates/top-session/src/ngp.rs:292` | no |
| `PortMovie` (Mega Drive, Master System, 32X) | `crates/top-session/src/port_movie.rs:17` | no; port changes only |
| `CdSwapMovie` (Mega CD, Mega LD) | `crates/top-session/src/cd_movie.rs:27`, `mld/session.rs:474` | no; tray and disc only |

The thirteen `movie.rs` files, `port_movie.rs` and `cd_movie.rs` hold 4,525
lines; the recordings that live inside `neogeo.rs`, `ngp.rs`,
`a2600/mod.rs`, `gb_pair.rs`, `gb_quad.rs` and `lynx_link.rs` are not in that
count. Outside `top-session` they are used by the headless runner for two
families (`tools/top-run/src/a5200.rs:21`, `tools/top-run/src/lynx.rs:111-114`),
by one pass-through (`crates/top-runtime/src/launch/gb.rs:1161`), by
re-exports (`crates/top-runtime/src/lib.rs:97-104`) and by tests. The desktop
application has no command that records or plays.

The Mega Drive has no pad recording. `PortMovie` and `CdSwapMovie` record what
is already a host event (`HostEventKind::Option`, `DiscEjected`, `DiscIndex`).

What the family recordings know that the bench identity does not: seeds
(`crates/top-session/src/nes/movie.rs:26`, `gb/movie.rs:25`), real-time-clock
seeds and cabinet and card seals (`crates/top-session/src/neogeo.rs:454-465`),
a boot record and a flash digest (`crates/top-session/src/ngp.rs:231-244`),
digests of the initial durable bytes
(`crates/top-session/src/a2600/mod.rs:310`, `jag/movie.rs:33`), firmware
digests, the field-cut convention (`crates/top-session/src/nes/movie.rs:11`,
`gb/movie.rs:9`, `lynx/movie.rs:10`), and, in one family, cheat sets as
recorded events (`crates/top-session/src/gba/movie.rs:29-33`). Two families
already replay under a `Verify` claim. The Lynx compares its own cold boot
with the recording's checkpoint and never imports it
(`crates/top-session/src/lynx/movie.rs:56-70`); the Atari 5200 starts cold
from the identity (`tools/top-run/src/a5200.rs:175`).

There is an FM2 reader for the NES inside `top-session`
(`crates/top-session/src/nes/fm2.rs`, 898 lines, tests 700). It depends on the
NES session and kernel types (`:55-59`).

**Enhancement classes.** ADR-0005 §8 defines five classes and says which are
recorded and which decide compatibility
(`docs/adr/0005-presentation-enhancement-integrity.md:678-697`). In code,
every option may carry a class (`crates/top-host-api/src/lib.rs:569-578`,
`:717-723`) and a session answers an `IntegrityReport`
(`crates/top-host-api/src/lib.rs:125`, `:725-731`): option pairs without a
class, hack names, and a list of classes without the entry they belong to.
The Mega Drive builds it from its schema
(`crates/top-session/src/settings.rs:1519-1567`). Hack options have no class
at all (`crates/top-session/src/settings.rs:1754`). The achievements policy
reads the report (`crates/top-achievements/src/policy.rs:5-10`). The report is
never serialised. Cheats enter a session through `set_cheats`
(`crates/top-runtime/src/session.rs:327`), which is not a host event, and they
are not in the report.

**Missing.** A Mega Drive recording, a desktop command, a rerecord count, a
lag counter (no code observes whether the guest read its controllers), a
state hash behind a common trait (each session has its own inherent
`state_hash`; neither `CoreSession` nor `RuntimeSession` nor `Seat` has one),
and any reader of `.gmv` or `.bk2`.

### 1.3 Laws already in force

- Host events are the only door. Accepted events are applied in
  `(time, acceptance counter)` order, the counter is state, and a movie
  records acceptance order (`docs/adr/0003-state-model.md:1073-1090`).
- A run split at any bound equals one run
  (`docs/adr/0002-timebase-and-scheduling.md:976`).
- The state hash is defined at canonical cuts and is 64 bits, "for accidents,
  not adversaries"; an anchor file carries its hash and verification replays
  and compares (`docs/adr/0003-state-model.md:823-895`).
- Movie anchors are File states (`docs/adr/0003-state-model.md:644`). A
  `Migrated` or `Tainted` load makes no determinism claim (`:795-797`).
- Compatibility of a movie is decided by the content, configuration and
  machine-altering classes; presentation entries are listed only
  (`docs/adr/0005-presentation-enhancement-integrity.md:695-697`).
- A movie is *verified* when a replay from power-on, or from a checkpoint
  reproduced from that boot, reproduces every recorded digest inside a
  `Verify` claim (`docs/adr/0005-presentation-enhancement-integrity.md:952-957`).
  `Verify` takes input from the sealed log only and is not pace-bound
  (`:839-842`). Movie playback into live play is refused under the other
  claims (`:892`).
- Movie appends are edge effects, committed when their frame is confirmed
  (`docs/adr/0006-frontend-core-contract-and-video-backends.md:480`).
- On the bench the turn counter is the coordinate of the timeline, a turn of
  an unlinked seat is one field, and the host is sampled once per instant
  (`docs/adr/0040-multi-machine-bench.md:149-150`, `:254-256`). The bench
  identity is what a file cannot restore; routes and anchors are state
  (`:526-533`).

## 2. Decision

### 2.1 Vocabulary

- **Movie**: a manifest, a start and a log. Replaying the log from the start
  on machines that match the manifest reproduces every state.
- **Turn**: ADR-0040's coordinate. For one seat it is the number of complete
  fields since the bench was powered on.
- **Entry**: one active option, hack, cheat, patch or pack, with its class.
- **Anchor**: the state hashes of every seat at one turn. Evidence.
- **Keyframe**: a bench file at one turn, kept for seeking. A cache.
- **Binding** section: one that decides what the movie is. **Informative**
  section: one that can be dropped or ignored without changing it.

### 2.2 Where it lives

- `top-workbench` owns the container, the recorder and the player cursor. It
  stays kernel-free and family-free (ADR-0040 §2.2).
- `top-host-api` owns the entry type and its bytes, beside the event bytes.
- `top-runtime` drives recording and playback for the single driver and for
  the bench driver, and produces each seat's manifest.
- `top-session` and the family crates supply values (boot record, law,
  entries). They do not record, encode or play.
- `top-core` gains nothing.

### 2.3 Container, version 2

```text
movie    := "TOPM" version:u16 list(section) checksum:u64
section  := tag:4 body:bytes
```

Integers, lists, text and the checksum are those of
`crates/top-workbench/src/wire.rs`: big-endian, `u64` counts and lengths,
XXH64 with seed 0 over everything before the checksum. Version is 2.

| Tag | Content | Kind |
|---|---|---|
| `MNFT` | manifest (§2.4) | binding |
| `STRT` | start (§2.5) | binding |
| `ILOG` | log (§2.6) | binding |
| `anch` | anchors (§2.7) | informative |
| `keyf` | keyframes (§2.7) | informative |
| `stat` | counters (§2.8) | informative |
| `meta` | author metadata (§2.8) | informative |

- The three binding sections come first, in that order, once each. The others
  follow in any order, at most once each.
- The first byte of a tag says its kind: an upper-case letter is binding, a
  lower-case letter is informative. A reader refuses a binding tag it does not
  know. It keeps an informative tag it does not know, bytes untouched, and
  ignores it. This is the only place where a reader may skip something, and
  it is safe because nothing informative reaches a machine.
- Why sections: author text, counters, thumbnails and tool data will be added
  for years. Without the rule each addition would be a version that older
  builds refuse.

### 2.4 Manifest and the active-entry list

```text
manifest := identity seats:list(seat)
seat     := system:text law media:list(medium) firmware:list(medium)
            durable:list(image) boot:list(pair) entries:list(entry)
law      := core:text epoch:u32 schema:u64 field_cut:u8
medium   := role:text scheme:u8 digest:32 size:u64
image    := role:text sha256:32 bytes
pair     := key:text value:bytes
entry    := id:text kind:u8 class:u8 value:text default:u8 digests:list(32)
```

- `identity` is the bench identity of ADR-0040 I4, as in version 1. It keeps
  the law revision, rates, phases and cables.
- `law` is what the seat's results depend on besides its inputs: the core
  name, the behaviour epoch (ADR-0003 §6.3), the schema digest and the
  family's field-cut convention. A session that reports no epoch cannot
  record (§4, step 4).
- `media` and `firmware` are ordered. `DiscIndex` events index `media`.
  `scheme` says what the digest is: 1 for SHA-256 of the image bytes as
  loaded, 2 for the fingerprint the family already binds into its state
  identity (a disc's table-of-contents fingerprint, for example). A patched
  entry lists base, chain and result, as ADR-0005 §10.5 requires.
- `durable` holds the save memory, memory card or flash the machine started
  with, by role. An empty list means pristine. The bytes are in the file
  because a replay from power-on needs them and a digest cannot supply them.
- `boot` is the family's boot record: the seed and its policy, the clock
  seed, seals, the jack profile. Keys are chosen and documented by the
  family; the bench stores and compares them. A value drawn from the host
  clock at boot is recorded here as the value that was used. Wall-clock
  values that arrive later are host events already
  (`crates/top-host-api/src/lib.rs`, `GbRtcStart`, `GbRtcAdvance`).
- `entries` is the **active-entry list** (#175):

  | Field | Content |
  |---|---|
  | `id` | Stable id: the option key; a hack's registry key; `cheat:<n>`; `patch:<n>`; a pack's id |
  | `kind` | 1 option, 2 hack, 3 cheat, 4 content patch, 5 pack, 6 firmware alternative |
  | `class` | 1 content, 2 configuration, 3 machine-altering, 4 final presentation, 5 informed presentation |
  | `value` | The chosen value key, the cheat code in the family's notation, or the pack's parameters |
  | `default` | 1 when the entry is at its schema or registry default |
  | `digests` | Ordered asset or patch digests, empty for a plain option |

  - The list is built from the settings schema, one row per option with its
    class, and from the hack registry, the cheat set, the patch chain and the
    packs. An option without a class is a defect of its schema; the step that
    lands the list gives every hack option a class (configuration at its
    default, machine-altering away from it, as ADR-0005 §8.2 says).
  - `IntegrityReport` becomes a view of the list. The achievements policy
    reads classes from it. The loose `enhancements` list goes away.
  - Entries are sorted by `(class, kind, id)`, so two equal sets have equal
    bytes.
  - `kind`, `class` and the row layout are defined in `top_host_api::wire`
    with the same append-only rules as event tags.
- **What binds.** Playback compares the live seat's manifest with the
  movie's, field by field, and refuses with the name of the first field that
  differs (ADR-0003 §6.3). `system`, `law`, `media`, `firmware`, `durable`,
  `boot`, and the entries of classes 1 to 3 bind. Entries of classes 4 and 5
  are listed: a missing pack replays the same guest with the native picture
  (ADR-0005 §8.1).
- **The manifest is also the recipe.** Playing from power-on builds each seat
  from it: the host finds the media by digest, starts the machine with the
  movie's binding entries, durable images and boot record, and leaves the
  user's own settings and save files untouched. An epoch that differs may be
  played after a warning; it is then never verified (§2.11).
- The seat digests of the bench identity
  (`crates/top-workbench/src/seat.rs:24-33`) become functions of the
  manifest, so the two cannot disagree: `media` is SHA-256 of the encoded
  `media`, `firmware` and durable digests; `options` is SHA-256 of the
  encoded binding entries and `boot`; `law` is the first 16 bytes of SHA-256
  of the encoded `law`. Today's values are weaker
  (§1.2). This changes the identity of bench files saved before the step and
  they stop loading; see §6, decision 3.

States and netplay: a user slot's envelope and the netplay handshake carry
the same encoded `entries` list later. This ADR fixes its bytes and its
source and designs neither container.

### 2.5 Start

```text
start := 0 router
       | 1 file
```

- `0` is power-on. The seats are built from the manifest and the routes are
  set before the first turn. Nothing is loaded.
- `1` is a bench file at a bench cut (ADR-0040 I1), for a movie that begins
  in the middle of a game. Its seat images are ordinary File states.
- Only a power-on movie can be verified (§2.11). A movie that starts at a
  file plays and checks itself, and says that it was not verified.

### 2.6 Log

```text
log    := end:u64 list(record)
record := 1 turn:u64 seat:u8 event        ; host event
        | 2 .. 8                          ; bench events, as in version 1
        | 9 turn:u64 seat:u8 reason:u8    ; taint
```

- L1. Records are in acceptance order and their turns never decrease. `end`
  is the number of completed turns when the recording stopped.
- L2. **Everything the door accepts is recorded, nothing is filtered.** An
  accepted event takes an acceptance counter, which is state; dropping an
  unchanged pad sample, or an option change that only alters the picture,
  would give another state hash. A refused event is not recorded.
- L3. An event is admitted at a turn boundary. Input inside a field is an
  event with a time after the cut, admitted at the boundary before it, as
  ADR-0003 §10 already allows. The cut that accepted an event is therefore
  the turn, and the separate "accepted at" time of the family formats is not
  needed. The bench refuses an admission inside a turn today
  (`crates/top-workbench/src/bench.rs:417-424`).
- L4. An event stamped exactly at its admission cut is written without a
  time; the two are equal by ADR-0003 §10. This takes a pad sample from 29
  to 19 bytes and keeps imported input free of absolute edges.
- L5. Resets and power are record 3. Disc, tray, port and device changes are
  host events. A disc that is not in the manifest's `media` list cannot be
  inserted while a movie is active.
- L6. **Taint** says that at this turn the seat's state changed by a route
  that the log does not hold (a debugger or tool write, for example). A
  player stops comparing anchors for that seat from there and labels the
  movie. A `Verify` claim refuses a movie that has one.
- L7. The doors while a movie is active:

  | Door | Recording | Playing |
  |---|---|---|
  | Host events from devices and commands | recorded | refused; only the log feeds |
  | Reset, power, disc, tray, ports, routes, hold, release, remove | recorded | from the log |
  | Load of a state on this movie's timeline, rewind, step back | truncate and count a rerecord (§2.10) | seek |
  | Load of any other state | refused | refused |
  | Cheat set change | refused until it is a host event (§4, step 11) | refused |
  | Memory write by debugger, tool or script | taint record | refused |
  | Any other entry that reaches the machine outside the queue | refused | refused |
  | Save of a state, pause, frame advance, speed | allowed | allowed |

  The step that lands the recorder lists every `RuntimeSession` method that
  can change a machine without an event and puts each in one of these rows
  (`set_cheats`, `set_gba_cheats`, `swipe_gba_cards`, `load_user`,
  `import_cd_bram` and the save-card methods are the known candidates,
  `crates/top-runtime/src/session.rs:146`). The proper end state is that each
  becomes a host event with a wire tag; refusing is the safe start.
- Size, from L4 and the latch of §1.2: two pads at 60 fields per second are
  about 8 MB per hour. That is the size class of the community's text
  formats. Version 2 does not compress (§3, F).

### 2.7 Anchors and keyframes

```text
anchors   := list(anchor)
anchor    := turn:u64 seats:list(mark)
mark      := 0 | 1 edge:u64 state:u64 (0 | 1 video:u64 audio:u64)
keyframes := list(turn:u64 file)
```

- A mark is one seat's cut and its state hash (ADR-0003 §7) at that turn,
  and optionally the video and audio digests of the seat's last complete
  field (ADR-0005 §6). `0` is a seat that was removed.
- The recorder writes an anchor at the start, at the end, whenever a state is
  saved during the recording, and at a period it chooses. The period is the
  recorder's policy, not format; each anchor names its turn.
- A keyframe is a bench file at a turn. A player may use one to seek. After
  loading it the state hashes must equal the anchor of that turn, or the
  keyframe is discarded and an earlier one or the start is used. A keyframe
  is never used inside a `Verify` claim.
- The hash is 64 bits. A wider digest of the end state is left open (§7).

### 2.8 Counters and author metadata

```text
counters := rerecords:u64 lag:list(0 | 1 count:u64)
metadata := list(key:text value:text)
```

- **Rerecords** counts how often recording went on from an earlier turn
  (§2.10). It is bookkeeping about how the movie was made and proves nothing.
- **Lag** is, per seat, the number of turns in which the guest did not read
  its controllers. It is a function of the run, so a player can recompute
  it; the stored value is for display without a replay. `0` means the seat
  cannot tell, which is every seat today. What "read its controllers" means
  per family is recorded as
  [U-3795](../unknowns/U-3795-lag-frame-definition.md). The signal must not
  be machine state: it is an output of a turn, like a frame digest, so it
  moves no savestate layout.
- Metadata keys in use from the start: `author`, `title`, `comment`,
  `created`, `writer` (program and version), `build`, `origin` (`recorded`,
  or `imported:<format>`). Text is UTF-8. The host supplies `created`; no
  clock is read below the runtime.

### 2.9 What identifies a movie

The **movie digest** is SHA-256 of the magic, the version and the bodies of
the three binding sections, in order. Adding an anchor, a keyframe, a
comment or a rerecord does not change it. The runtime and the tools compute
it; `top-workbench` exposes the three byte ranges and takes no new
dependency.

### 2.10 Recording and playing

One small state machine, the same for the single driver and for the bench
driver:

- **Idle to recording.** From power-on: the machines are restarted, the
  durable images they boot with are copied into the manifest, start is `0`.
  From here: a bench file is taken at the next bench cut, start is `1`. A
  seat that cannot give its manifest, cannot hash or has a cheat set active
  that step 11 has not yet made recordable refuses, and says why.
- **Recording.** The recorder appends what the door accepts. Per ADR-0006
  §1.7 an append belongs to a confirmed frame; a speculative or hidden frame
  appends nothing.
- **Going back while recording.** A rewind, a step back or the load of a
  state of this timeline moves the bench to an earlier turn `T`. The log is
  cut at `T` (`crates/top-workbench/src/log.rs:99`), anchors and keyframes
  after `T` are dropped, and `rerecords` grows by one; a held rewind is one
  rerecord, not one per field. A state belongs to the timeline when an anchor
  exists at its turn and its seat cuts and state hashes equal that anchor's.
  That is why a save during a recording writes an anchor.
- **Recording to idle.** `end` and the end anchor are written.
- **Idle to playing.** The manifest is compared (§2.4), the bench is put at
  the start, and the cursor feeds each turn its records before the turn runs.
  Live input is ignored. Rewind and state loads on the timeline are seeks.
- **End of the log.** Playback pauses and says that the movie ended. The
  user may go on playing live; the movie is not changed.
- **Playing to recording** ("take over"). The log is cut at the current turn
  and recording goes on from there. One rerecord.
- **Save files.** A playing or verifying session keeps its durable writes in
  memory and never commits them to the user's store. A recording session
  commits as a normal session does.

For a single game the recorder and the player sit in the driver at the two
event sites of §1.2: a command's event is recorded when the session accepts
it, and the input latch is replaced by the cursor while playing. The turn is
the driver's count of complete fields. Whether the driver later becomes a
bench of one (ADR-0040 §2.11) does not change the file.

### 2.11 How a replay checks itself

- V1. Before the first turn the manifest must match (§2.4). The user may
  override a mismatch outside a claim; the session is then labelled and
  claims nothing.
- V2. At every anchor turn the player compares each seat's cut and state
  hash, and the video and audio digests when both sides have them. Absence is
  not a match (ADR-0005 §6): a movie without anchors plays and is reported as
  unchecked.
- V3. **On a difference playback stops at that bench cut.** The report names
  the turn, the seat, the expected and the actual value, and the last anchor
  that matched. The user chooses: stop, continue unchecked (labelled), or
  take over. Nothing is repaired from a keyframe, because that would hide
  the defect the check exists to find.
- V4. After a taint record (L6) that seat is not compared any more.
- V5. The outcome of a complete playback is one of: *reproduced* (every
  anchor matched, the end anchor included, and no taint), *diverged at turn
  N*, or *unchecked*.
- V6. **Verified** (ADR-0005 §10.5) is *reproduced*, inside a `Verify` claim,
  from start `0`, with the first anchor at the start turn, on the epoch that
  recorded the movie, with no manifest override. The claim builds its own
  machines from the manifest and never loads bytes of state from the movie;
  the durable images and the boot record are inputs, named by digest in the
  binding manifest. On a difference the claim ends with the report of V3.
- V7. A divergence report is where the diagnosis of ADR-0003 §7 starts: the
  two runs to compare are the recording build and this one, between the last
  matching anchor and the first differing one. Denser anchors narrow it. No
  automatic bisection is designed here.

### 2.12 Interaction with the rest

- **Rewind.** While recording it is a rerecord, while playing a seek
  (§2.10). On a locked bench rewind is a bench operation already
  (ADR-0040 §2.9).
- **Savestates.** Saving is always allowed and adds an anchor. Loading
  follows L7. A state file stores no authority and no log; the movie holds
  the log.
- **Run-ahead and preemptive frames.** They stay private to a seat. The host
  gives input once at the entry cut
  (`crates/top-session/src/run_ahead.rs:40-41`), so the recorder sees one
  admission per turn and hidden frames append nothing. A player may leave
  run-ahead on; it cannot change a hash.
- **Debugger.** Reading is free. A write is a taint record while recording
  and refused while playing. Reverse-step replays inside the session
  (ADR-0013) and never touches the log.
- **`Hardcore` and `Ranked`.** Recording is allowed: it observes accepted
  events and changes nothing, like a state save. Playing a movie into a live
  session is refused (ADR-0005 §10.3). A movie recorded under a claim
  carries no authority.
- **`Verify`.** §2.11, V6. Headless, not pace-bound, trace-only observers
  allowed (ADR-0005 §10.2). On a bench of more than one seat every claim is
  refused today (ADR-0040 §2.9), so such a movie plays and checks itself and
  cannot be verified until that is designed.
- **Netplay, later.** The handshake compares manifests. Confirmed input is a
  stream of these records in the same event bytes, so a session can be kept
  as a movie by appending frames as they are confirmed. Desync reports use
  anchors. The netplay ADR may add records; it may not add a second event or
  identity encoding.
- **Fused link sessions.** A fused pair is one seat with several screens
  (ADR-0040 §2.8) and records as one seat. When a family's link moves to
  bench cables its movies change identity together with its savestates, in
  the same announced break.
- **Hosted third-party cores.** They have no cuts, hashes or events of ours
  (ADR-0005 §10.6). They do not record.

### 2.13 What the per-family recordings become

Three choices, with their cost read from §1.2:

| Choice | Cost | Result |
|---|---|---|
| Keep each as an importer of its own bytes | Eleven decoders, eleven converters and their tests kept for good | Reads files nobody has: no shipped program wrote one for a user; only the headless runner writes two of the formats, for developers |
| Keep each type as a face over the common recorder | Twenty-one public types, their re-exports and one recorder call per family stay in `top-session` | Two ways to record every family, for ever |
| **Port the tests, then remove** | One pull request per family: a manifest producer, the family's replay tests moved to the common recorder, the type and its bytes deleted | One mechanism; about 4,500 lines leave `top-session` |

Decision: the third.

- The family **identity** structs stay. They already hold what a replay must
  agree on (`NeoGeoReplayIdentity`, `NgpReplayIdentity`, `SnesReplayIdentity`,
  `JagReplayIdentity`, `TdoReplayIdentity`, `NgcdReplayIdentity`,
  `A5200Identity`, `GbaMovieManifest`) and become the source of `law`,
  `boot`, `durable` and `firmware`.
- The family **tests** are the value of the old code: they prove that Play
  and Exact replay to the same hash, that queued input survives a
  checkpoint, that a `Verify` replay refuses a foreign start. Each moves to
  the common recorder before its type is deleted. A test that admits an
  event inside a field is rewritten with a timed event at the boundary (L3).
- `PortMovie` and `CdSwapMovie` are deleted when Mega Drive and Mega CD
  recording land: their events are ordinary records.
- The headless runner's `--movie-in`, `--movie-out` and `--verify` flags keep
  their names and switch to the common file in the pull request of each
  family. Old files of the two private formats stop loading; they are
  developer artefacts and the pull request says so.
- No private format is extended from now on.

### 2.14 Community formats

- One tool crate, `tools/top-movie`, with the binary `top-movie`: `info`,
  `strip` (drop informative sections), `import <format>` and
  `export <format>`. It depends on `top-workbench` and `top-host-api` and on
  no kernel, session or family crate; `tools/arch_lint.py` gets that rule.
- A converter maps a foreign input log to host events at turn boundaries and
  writes `origin = imported:<format>`. It cannot know the law, the digests of
  the user's media or the options, so an imported movie has a **partial
  manifest**. The desktop binds it on first play: it fills the manifest from
  the machine the user starts, and writes the completed movie. An imported
  movie can be *reproduced on this implementation* after that. It is never
  presented as the original author's verified run.
- A format's meaning (where its frame ends relative to our field cut, how it
  counts lag, when a reset lands) is researched per format under the
  clean-room rules and written as the converter's module header, with
  citations and a confidence level. What is not known is an unknown:
  [U-3796](../unknowns/U-3796-community-movie-frame-alignment.md).
- Export refuses what the target cannot say (a timed event inside a field, a
  device change the format has no column for, several seats) and names it.
  It never approximates.
- Order: the FM2 reader moves out of `top-session` first (it exists), then
  `.gmv` for the Mega Drive, then `.bk2` one system at a time. Each is its
  own pull request and none blocks §4, steps 1 to 9.

### 2.15 Versioning and the append-only rule

- `schemas/bench.lock` gains the row `544f504d 2 <digest of the version 2
  layout string>`. The version 1 row stays. The decoder reads both; a version
  1 movie is a version 2 movie with an empty manifest, which plays on an
  equal bench identity and is never verified. A golden fixture pins version
  2 bytes, as `movie-v1.hex` pins version 1.
- Never reused or renumbered: section tags, record tags, event tags
  (`crates/top-host-api/src/wire.rs:20-22`), entry kinds and classes, `scheme`
  values. A section whose layout must change gets a new tag.
- The manifest's text keys (`role`, `boot` keys, entry ids, option value
  keys) are identity once a movie holds them. Before the first public
  release the only promise is that a movie plays on the epoch and build line
  that recorded it, which is ADR-0003 §6.3's promise for files. Pinning the
  binding option keys in a lock file is a release-checklist item (§6,
  decision 5).
- A behaviour change bumps the epoch as before. Old movies then warn and are
  no longer verifiable; resynchronising a movie across epochs is not
  designed.
- `LAW_REVISION` (`crates/top-workbench/src/identity.rs:16`) is unchanged by
  this ADR: no turn rule changes.

## 3. Alternatives rejected

**A. One format per family** (today). Twenty-one types, eleven byte formats,
no Mega Drive, no bench. Rejected by the owner's goal.

**B. A second container for single games beside the bench movie.** Two
formats, two recorders, and a movie of one game could not gain a second seat.
A single game is a bench of one seat; the turn is its field count.

**C. Wrap version 1 unchanged inside a new outer file.** Keeps `TOPM` 1
frozen. Rejected: two magics and two checksums for one object, the manifest
would not be bound to the log by one frame, and version 1 has no writer
outside its tests, so a new version costs nothing.

**D. Adopt a community format as the native one.** They are per-frame
columns for a fixed set of controllers. They cannot say a timed event inside
a field, a behaviour epoch, a schema digest, a boot record, several machines
or a cable, and their frame is another emulator's frame. They are the job of
the converters (§2.14).

**E. Record inside every session** (a common trait implemented by each
family). Twenty-odd implementations of the same append. The door is already
common; the recorder belongs where the door is called.

**F. Compress the log, or add a "repeat the last sample" record.** The pad
sample repeats every field (§1.2), so both would shrink a file a lot. A repeat
record needs the decoder to know which turns a seat is sampled in, which on a
bench of unequal rates depends on the turn rule; compression needs a
dependency in a `no_std` crate. At about 8 MB per hour neither is needed now.
Either can be added later under a new record tag or by the host compressing
the file in transit.

**G. Skip unchanged samples at the recorder.** Rejected: the acceptance
counter is state (L2).

**H. Embed the log in savestates**, as some tools do, so that any state can
resume any movie. Rejected: a state would carry a second, growing copy of the
log, and loading a state would silently replace a movie. An anchor at the
save turn gives the same resume with a hash check (§2.10).

**I. Repair a divergence from the next keyframe.** It makes a broken replay
look fine. A keyframe is for seeking only (V3).

**J. Keep the private formats as importers.** §2.13.

## 4. Implementation sequence

Each step is one small pull request. Steps 2 to 6 are the first deliverable:
Mega Drive recording and desktop record and play. No step touches
`crates/top-core`.

1. This ADR. Check: `python3 tools/arch_lint.py`.
2. **Entry list.** `top-host-api`: the entry type, `wire` rows for kinds and
   classes, a golden row, and a builder from an option schema plus today's
   `IntegrityReport`. Check: `cargo test -p top-host-api`.
3. **Container version 2.** `top-workbench`: sections, manifest, anchors,
   keyframes, counters, metadata, taint record, the three byte ranges of the
   movie digest; decoder for versions 1 and 2; golden `movie-v2.hex`; the row
   in `schemas/bench.lock`. A recorder and a player cursor that do not need a
   `Bench`. Checks: `cargo test -p top-workbench`,
   `python3 tools/check_schema_history.py`.
4. **Seat values.** `RuntimeSession` gains `state_hash`, `replay_law` and
   `manifest_parts` (media, firmware, durable, boot, entries) with defaults
   that mean "cannot record". Implemented for the Mega Drive session first,
   from its existing settings and identity. `Seat` gains `manifest` and
   `digest`. Check: `cargo test -p top-runtime` for the new unit tests.
5. **Recorder and player in the driver.** Commands record (from power-on,
   from here), stop, play, take over; status events; the door table of L7
   with the method census; scratch save context for playing. Headless tests
   on the test-pattern session and on a synthetic Mega Drive image: record,
   replay under Play and under Exact, equal hashes at every anchor; a mutant
   that drops one record and one that reorders two must fail. Check:
   `cargo test -p top-runtime movie`.
6. **Desktop.** Menu commands and shortcuts, file open and save, an
   on-screen indicator (recording, playing, ended, diverged) with turn and
   rerecord count, the divergence dialog, strings in the cross-system locale
   files. Checks: the interface gallery test, `tools/i18n/sync.py lint`.
7. **Going back.** Rewind, step back and state loads while a movie is
   active: truncation, rerecord count, anchor on save. The bench driver gets
   the same commands (its `TakeLog` becomes a movie). Check:
   `cargo test -p top-runtime movie`, `cargo test -p top-runtime bench`.
8. **Verify, headless.** A generic `--movie-in`, `--movie-out`, `--verify`
   path in the headless runner on the common file, Mega Drive first. Check:
   the runner's tests.
9. **Families**, one pull request each (§2.13): manifest producer, tests
   ported, private type deleted. Atari 5200 and Lynx first, because the
   runner uses them; Master System, 32X and Mega CD with `PortMovie` and
   `CdSwapMovie`; then the rest in any order. Checks: the family's session
   tests.
10. **Lag counter**, after U-3795 has an answer for the family: the turn
    reports whether the guest read its controllers; Mega Drive pilot. This
    needs a signal from the machine and is the first step that may ask the
    Mega Drive tower thread for something.
11. **Cheats as a host event.** A new event kind and wire tag for a cheat set
    change; the door of L7 opens. The Game Boy Advance recording already
    models this (`crates/top-session/src/gba/movie.rs:29-33`).
12. **`tools/top-movie`**: `info` and `strip`; the FM2 reader moved out of
    `top-session`; then `.gmv`, then `.bk2` per system, each after its
    research note (§2.14).
13. Later, in their own designs: the entry list in the user-slot envelope,
    the netplay handshake, claims on a bench of several seats, the input
    roll and scripting of #163.

## 5. Consequences

- The Mega Drive, and every family whose session reports a law and a hash,
  records and plays through code that names no family.
- One file plays a single game, a split screen and, later, linked consoles.
- The active entries of #175 have one definition and one encoding. The
  integrity report, the achievements policy, movies, and later states and
  netplay read the same list.
- A movie is a recipe: it can start its own machine without touching the
  user's settings or saves. The launch path of each family must accept
  options, durable images and a boot record from a caller instead of from the
  user's store. That is the real per-family cost of step 9.
- Option keys and value keys of binding entries, media roles and boot keys
  become long-lived names.
- About 4,500 lines and twenty-one public types leave `top-session` over
  step 9. The risk is losing a test on the way; each family's pull request
  lists the tests it moved.
- Files are larger than a compressed text log (§3, F).
- Risk: a door that the census of step 5 misses lets a recording diverge. The
  anchors turn that into a report at the next anchor instead of a silent
  wrong replay.
- Risk: a state hash at every anchor may cost too much on a heavy family.
  The period is the recorder's policy and can be widened per family.

## 6. Decisions taken (the guardian or the owner may override)

1. The common container is the bench movie at version 2, not a new file
   type.
2. Per-family recordings are removed after their tests are ported; no
   importers for private formats (§2.13).
3. The seat digests of the bench identity become functions of the manifest
   (§2.4). **This stops bench save slots written before the step from
   loading.** The bench is days old and ADR-0040 accepted such breaks. The
   alternative keeps today's digests for bench files and compares only the
   manifest for movies; a movie that starts at a bench file would then break
   whenever the digest recipe moves. Recommended: take the break once, in
   step 4.
4. A divergence stops playback; nothing resynchronises by itself (V3).
5. Before the first public release a movie is promised to play only on the
   build line that recorded it. Pinning binding option keys in a lock file
   joins the release checklist instead of blocking this work.
6. Playing never writes the user's save files; recording writes them as
   normal play does (§2.10).
7. While a movie is active, cheat changes are refused until step 11.
8. The file extension is `.topmovie`.

## 7. Unverified

- Nothing was compiled, run or measured.
- That every native session can give a state hash and a File state at its
  power-on cut. Two families already compare a File state at edge zero
  (`crates/top-session/src/lynx/movie.rs:56-64`); the others were not read.
- The cost of a state hash per family at an anchor period, and the size
  figure of §2.6, which is arithmetic on the encoding and the latch, not a
  measurement.
- Which `RuntimeSession` methods change a machine without an event. The
  names in L7 are candidates read from the trait, not a census.
- That every option that only alters the picture is handled outside the
  event queue or, if not, that recording it (L2) is harmless to a viewer.
- That a cheat set can be rebuilt from text in every family (entry kind 3).
- That each family's launch path can take durable images and a boot record
  from a caller. Read for no family.
- That a per-medium SHA-256 is affordable at record start for disc images;
  `scheme` 2 exists for that case.
- Whether 64 bits of state hash are enough for a published "verified"
  result, or the end anchor should also carry a SHA-256 of the end state's
  File bytes (ADR-0003 §16, question 5).
- The meaning of a frame, a lag frame and a reset in every community format
  (U-3796).
- What counts as a lag frame per family and how a machine reports it without
  new state (U-3795).

## 8. References

- Door and bytes: `crates/top-host-api/src/lib.rs:87`, `:125`, `:227-232`,
  `:317`, `:569-578`, `:717-731`; `crates/top-host-api/src/wire.rs:2-30`,
  `:223`.
- Bench movie: `crates/top-workbench/src/movie.rs`,
  `crates/top-workbench/src/log.rs:14-157`,
  `crates/top-workbench/src/file.rs:2-33`,
  `crates/top-workbench/src/seat.rs:24-33`, `:113-148`,
  `crates/top-workbench/src/identity.rs:16`,
  `crates/top-workbench/src/bench.rs:417-424`, `:727`, `:803`,
  `crates/top-workbench/src/wire.rs:37-60`, `schemas/bench.lock`,
  `tools/check_schema_history.py`.
- Runtime: `crates/top-runtime/src/driver.rs:1443-1446`, `:1738-1768`;
  `crates/top-runtime/src/input.rs:1268-1322`;
  `crates/top-runtime/src/session.rs:146`, `:168-170`, `:276`, `:315-316`,
  `:327`, `:419`; `crates/top-runtime/src/bench/mod.rs:129`;
  `crates/top-runtime/src/bench/seat.rs:41-65`;
  `apps/top-app/src/desktop/locked.rs:76-96`.
- Family recordings: the table of §1.2; `crates/top-session/src/port_movie.rs`,
  `crates/top-session/src/cd_movie.rs`,
  `crates/top-session/src/gb/movie.rs:81-86`,
  `crates/top-session/src/lynx/movie.rs:56-70`,
  `crates/top-session/src/nes/fm2.rs:55-59`,
  `tools/top-run/src/a5200.rs:21`, `:175`, `tools/top-run/src/lynx.rs:111-114`.
- Settings and policy: `crates/top-session/src/settings.rs:1519-1567`,
  `:1754`; `crates/top-session/src/md.rs:424-432`, `:610-625`;
  `crates/top-achievements/src/policy.rs:5-10`;
  `crates/top-session/src/run_ahead.rs:40-41`.
- ADRs: `docs/adr/0003-state-model.md:644`, `:774-797`, `:823-895`,
  `:1073-1108`; `docs/adr/0005-presentation-enhancement-integrity.md:542-572`,
  `:678-697`, `:813-957`;
  `docs/adr/0006-frontend-core-contract-and-video-backends.md:480`;
  `docs/adr/0040-multi-machine-bench.md:149-150`, `:254-256`, `:421-455`,
  `:515-540`.
