<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0042 — One movie container: recording, replay and the active-entry list

- Status: Accepted. Amended 2026-12-23 in §2.3: no section count, and in §2.4:
  the class of an option's value. Notes of 2026-12-24 in §2.4: what `DiscIndex`
  counts, and the clock keys, amended by [ADR-0069](0069-session-clock.md).
  Amended 2026-12-24 in §2.4 by [ADR-0070](0070-save-media.md): what the seat
  digests take of save data. Note of 2026-12-25 in §2.4: Mega Drive
  composition role names, order, and lock-on patch chip representation.
  Notes of 2026-12-31 for the Neo Geo cut: the cabinet row in the table of
  L5, the cabinet commands in L7, and its row in §2.13; and for the Mega CD,
  32X CD and Mega LD cut: `CdSwapMovie` in §1.2 and its row in §2.13; and for
  the Game Boy Advance cut: `GbaMovie` in §1.2, the card row in the table of
  L5, the cheat list and the card swipe in L7, and its rows in §2.13; and for
  the Neo Geo Pocket cut: `NgpMovie` and `PortMovie` in §1.2 and its row in
  §2.13; and for the PC-FX cut: the note on port changes and `PcfxMovie` in
  §1.2 and its row in §2.13
- Date: 2026-12-23
- Deciders: owner, delegated to the architecture guardian, who approved the
  direction, named seven points (revision 2) and accepted revision 3 on
  2026-12-23 after one read-only review, confirming decisions 3, 13 and 14
  of §6. Implementation threads are launched from §4
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md) §3.6 and §7,
  [ADR-0003](0003-state-model.md) §5.4, §6.3, §7 and §10,
  [ADR-0005](0005-presentation-enhancement-integrity.md) §6, §8 and §10,
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §1.6 and §1.7,
  [ADR-0013](0013-debugger-stop-and-replay.md),
  [ADR-0022](0022-retroachievements.md) §5,
  [ADR-0040](0040-multi-machine-bench.md) §2.5, §2.9 and §2.10
- Amends: [ADR-0003](0003-state-model.md) §10 (admission of host events
  while a movie is active, §6 decision 13) and
  [ADR-0040](0040-multi-machine-bench.md) §2.10 (the bench movie grows to
  version 2; the seat digests of I4 follow the manifest, §6 decision 3)
- Issues: #162 (movie format and recording) and #175 (enhancement layer and
  policy: the list of active entries recorded in movies and states), design
  step only. #163 (input roll, scripting) is a consumer and is not designed
  here
- Revision 2 (2026-12-23): the guardian approved the direction and named
  seven points the text must settle. Added: the execution profile in the law
  and the fail-closed rule (§2.4, V1), the two clocks and what a coarser
  profile does with them (§2.6, L3), the table of event tracks (§2.6),
  consoles inside a seat and the line between a fused link and a bench of
  several machines (§2.4, §2.12), a start by reference (§2.5), a stated
  anchor interval and the cost when not recording (§2.7), what makes a movie
  not standard and how the claims read the same list (§2.4), one recorder
  path for the desktop, the headless runner and the bench (§2.2), and the
  size of each family cut (§2.13)
- Revision 3 (2026-12-23): answers the review of revision 1, whose nine
  findings were checked against the code and all held. Changed: the third
  way a driver changes a machine, a direct port-device call (§1.2, L7, §4
  step 10); the latch description (§1.2); the facts about `Verify`,
  `PortMovie` and `CdSwapMovie` (§1.2, §2.13); record 7 (L7, V6); admission
  inside a field, the queue capacity and timed resets (L3, L5); a log
  **position** for anchors, keyframes and going back (§2.1, §2.7, §2.10);
  the unbound manifest, the bytes of an embedded bench file, taint reasons,
  patched media, the bytes of the seat digests and who checks them (§2.4,
  §2.5, §2.6, §2.9); flash that lies over a base image (§2.4); the order of
  the sequence (§4, §6 decision 3)

Every statement about today's code was read at commit `26162cf19` and carries
a `file:line`. Line numbers, in code and in other ADRs, are those of that
commit. Nothing here was compiled or run. Every layout and signature is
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
   law (core, execution profile, behaviour epoch, schema digest, field cut),
   and per console the ordered media and firmware digests, the durable
   images the machine started with, the boot record and its ports. It also
   holds the **active-entry list**: every option, hack, cheat, patch and
   pack that is active, with its class, under ids that are settings keys and
   never labels. That list is the #175 part. It is defined once, in
   `top-host-api`; the same bytes serve states and the netplay handshake
   later, and the integrity claims read it through one function. A movie is
   bound to its execution profile and fails closed on another.
4. The log is the bench log: accepted host events and bench events in
   acceptance order, keyed by the turn counter. An event may carry a time
   inside the field, so per-field and sub-field input are one record. Port
   and device changes, disc and tray changes, resets and power are already
   host events or bench events and need no new record. One record is new:
   **taint**.
5. The recorder sits at the **one door** (ADR-0003 §10), in one module of
   `top-runtime` that the desktop, the bench and the headless runner all
   call. For a single game that is the two places where the runtime driver
   pushes a host event. A third way in, a direct port-device call, is shut
   while a movie is active until it is a host event. Mega Drive recording
   changes nothing under `crates/top-core`, and a machine that is not
   recording pays nothing.
6. Replay **checks itself** against state hashes at anchors: at the start,
   every 600 turns and at the end. A mismatch stops the playback at a bench
   cut and reports the first anchor that differs. It never continues in
   silence and never repairs itself from an embedded state.
7. The existing per-family recordings are **ported and then removed**, one cut
   per pull request in the order of §2.13. A fused link session and a bench of
   the same consoles write the same manifest and log shape. The identity
   structs of the families stay and produce the manifest. No importer is
   written for their private byte formats, because no shipped program ever
   wrote one for a user.
8. Community formats are read and written by a **separate tool**. Nothing in
   `top-core`, `top-session` or `top-workbench` knows them. The FM2 reader
   leaves `top-session`.
9. The file follows the **append-only** rule: a new row in
   `schemas/bench.lock`, the version 1 row stays and version 1 files keep
   playing as unchecked movies; section tags, record tags, event tags and
   entry classes are never reused.
10. Mega Drive recording and desktop record and play come first (§4, steps 2
    to 7).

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
(`crates/top-runtime/src/driver.rs:1738-1768`). For a native session the
latch sends at least one pad event per port per field, stamped at the cut,
even when nothing changed; on every layout but the plain Mega Drive one it
also sends one for each change of a port's buttons while it polls
(`crates/top-runtime/src/input.rs:1453-1487`; `:1280-1322` is the same for
the seats of a fused link session). Other device kinds have their own
branches in the same function.

**A third way in, which is not the door.** `Command::SetPortDevice` calls
the session's port control directly and pushes no event
(`crates/top-runtime/src/driver.rs:1144`, `:1407-1420`,
`crates/top-runtime/src/session.rs:187-192`). Some families change a port
through an option or attach event instead; the 3DO and the PC-FX have no
event for it (the PC-FX got one since: step 10 of
[ADR-0065](0065-controls-pointers-and-vibration.md) made its port change the `PortDevice`
event). A recorder that listened only at the two event sites would
miss such a change. The driver also accepts a command's event while the
machine stands inside a field at a debugger stop, where the bench refuses
(`crates/top-workbench/src/bench.rs:417-424`, `:994-999`).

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

**Per-family recordings.** Twenty-one types in `top-session`; several have
an identity struct of their own, the others keep the identity in fields or
in the checkpoint. Most have the same shape: a File checkpoint of the
start, then accepted inputs with the cut that accepted them and their time.
The Atari 5200, XEGS and Game Boy Advance ones start from a cold boot that an
identity describes, with no checkpoint:

| Type | Where | Own byte format |
|---|---|---|
| `NesMovie` | `crates/top-session/src/nes/movie.rs:23` | no |
| `GbMovie` | `crates/top-session/src/gb/movie.rs:22` | no |
| `GbPairMovie`, `GbQuadMovie` | `crates/top-session/src/gb_pair.rs:766`, `gb_quad.rs:689` | no |
| `GbaMovie` (now removed) | `gba/movie.rs` | 8-byte magic `GBAMOV…` |
| `GbaLinkMovie` (now removed) | `gba/link/movie.rs` | `GBLKMOV\x01` |
| `SnesMovie` | `crates/top-session/src/snes/movie.rs:84` | `TOPSNESM` version 2 (`:24-25`) |
| `PceMovie` | `crates/top-session/src/pce/movie.rs:32` | `TOPPCEMV\x01` (`:20`) |
| `PcfxMovie` (now removed) | `pcfx/movie.rs` | `TOPPCFXM` version 1 |
| `LynxMovie` | `crates/top-session/src/lynx/movie.rs:27` | `TOPLYNXM` version 1 (`:12-13`) |
| `LynxLinkMovie` | `crates/top-session/src/lynx_link.rs:1210` | `TOPLXLKM` (`:46`) |
| `JagMovie` (now removed) | `jag/movie.rs` | `TOPJAGM\x01` |
| `TdoMovie` | `crates/top-session/src/tdo/movie.rs:20` | `TOPTDOM\x01` (`:16`) |
| `A2600Movie` | `crates/top-session/src/a2600/mod.rs:303` | no |
| `A5200Movie` | `crates/top-session/src/a5200/movie.rs:80` | `TOPA52MV` versions 1 and 2 (`:25-26`) |
| `A7800Movie` | `crates/top-session/src/a7800/movie.rs:23` | 8-byte header `A780M…` (`:12`) |
| `A8Movie` | `crates/top-session/src/a8/movie.rs:31` | no |
| `NeoGeoMovie` | `crates/top-session/src/neogeo.rs:482` | no |
| `NgpMovie` (now removed) | `ngp.rs` | no |
| `PortMovie` (generic over native sessions; used by the Atari 2600 and Neo Geo Pocket recordings; now removed) | `port_movie.rs` | no; port changes only |
| `CdSwapMovie` (Mega CD, 32X CD, Mega LD; now removed) | `cd_movie.rs`, `mld/session.rs` | no; tray, disc and port changes |

The thirteen `movie.rs` files, `port_movie.rs` and `cd_movie.rs` hold 4,525
lines; the recordings that live inside `neogeo.rs`, `ngp.rs`,
`a2600/mod.rs`, `gb_pair.rs`, `gb_quad.rs` and `lynx_link.rs` are not in that
count. Outside `top-session` they are used by the headless runner for two
families (`tools/top-run/src/a5200.rs:21`, `tools/top-run/src/lynx.rs:111-114`),
by one pass-through (`crates/top-runtime/src/launch/gb.rs:1161`), by
re-exports (`crates/top-runtime/src/lib.rs:97-104`) and by tests. The desktop
application has no command that records or plays.

The Mega Drive has no pad recording. `CdSwapMovie` recorded what is already a
host event (`DiscEjected`, `DiscIndex`) and, like `PortMovie`, direct port
changes.

What the family recordings know that the bench identity does not: seeds
(`crates/top-session/src/nes/movie.rs:26`, `gb/movie.rs:25`), real-time-clock
seeds and cabinet and card seals (`crates/top-session/src/neogeo.rs:454-465`),
a boot record and a flash digest (`crates/top-session/src/ngp.rs:231-244`),
digests of the initial durable bytes
(`crates/top-session/src/a2600/mod.rs:310`, `jag/movie.rs:33`), firmware
digests, the field-cut convention (`crates/top-session/src/nes/movie.rs:11`,
`gb/movie.rs:9`, `lynx/movie.rs:10`), and, in one family, cheat sets as
recorded events (the Game Boy Advance, in the removed `gba/movie.rs`). Three
families already replay under a `Verify` claim. The Lynx compares its own
cold boot with the recording's checkpoint and never imports it
(`crates/top-session/src/lynx/movie.rs:56-70`), and its link session accepts
a sealed recording only (`crates/top-session/src/lynx_link.rs:1333`); the
Atari 5200 and the XEGS start cold from the identity
(`tools/top-run/src/a5200.rs:175`,
`crates/top-session/src/a8/movie.rs:177-192`).

There is an FM2 reader for the NES inside `top-session`
(`crates/top-session/src/nes/fm2.rs`, 898 lines, tests 700). It depends on the
NES session and kernel types (`:55-59`). It moved to
`tools/top-movie/src/fm2.rs` with the NES cut and writes movies of this
container now.

**Linked consoles.** A fused link session is one session that hosts several
consoles and takes each console's input by port number: port `n` is seat `n`
(`crates/top-session/src/gg_pair.rs:399-403`,
`crates/top-session/src/lynx_link.rs:1462-1470`). ADR-0040 puts such a session
on the bench as one seat with several screens until its family's cable moves
to the bench (`docs/adr/0040-multi-machine-bench.md:416-418`); the Game Boy
Advance link stays fused for now (`:407`).

**Execution profiles.** Pull request #2171, open when this was written and
merged since, makes the Jaguar's Play an execution profile beside Exact, with
the permanent tag `jag-play`, its own behaviour epoch range and its own save slots; a File state
of one profile names the profile it needs before it loads, and integrity
claims require Exact. A 3DO profile is planned in the same form. This is not
the `Play` and `Inspect` execution policies of the kernel, which give equal
results by law and are what the Mega Drive port test compares
(`port_movie.rs:114-171`; that test is in `crates/top-session/src/port_tests.rs`
now).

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
  `Verify` claim
  (`docs/adr/0005-presentation-enhancement-integrity.md:952-957`).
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
- **Position**: a turn and a record count, `(T, n)`: `T` turns are complete
  and the first `n` records of the log have been applied. A turn alone does
  not say where a log stands, because records are admitted at a boundary
  before its turn runs; the bench cut keeps the same pair
  (`crates/top-workbench/src/bench/cut.rs:13-20`).
- **Entry**: one active option, hack, cheat, patch or pack, with its class.
- **Anchor**: the state hashes of every seat at one turn. Evidence.
- **Keyframe**: a bench file at one turn, kept for seeking. A cache.
- **Binding** section: one that decides what the movie is. **Informative**
  section: one that can be dropped or ignored without changing it.

### 2.2 Where it lives

- `top-workbench` owns the container, the recorder and the player cursor. It
  stays kernel-free and family-free (ADR-0040 §2.2).
- `top-host-api` owns the entry type and its bytes, beside the event bytes.
- `top-runtime` drives recording and playback and produces each seat's
  manifest. One module there, `top_runtime::movie`, holds the glue between a
  session, the recorder and the player: opening a movie against a launch,
  the door table of §2.6, anchors, going back, the outcome. The desktop
  driver, the bench driver and the headless runner all call it; the runner
  already depends on `top-runtime` (`tools/top-run/Cargo.toml`). There is no
  second recorder for tools.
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

**Amendment, guardian decision of 2026-12-23** (found while implementing §4,
step 3). The sections have no count in front:

```text
movie    := "TOPM" version:u16 section* checksum:u64
```

The movie digest of §2.9 covers the file from the magic to the end of `ILOG`
and must not change when an informative section is added; a count inside that
range would change with it, and every body already carries its length. The
reader takes sections until exactly 8 bytes, the checksum, remain. A file with
fewer bytes than that, or with a section that runs past that point, is
refused.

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
manifest := 0 | 1 identity seats:list(seat)
seat     := system:text law entries:list(entry) consoles:list(console)
law      := core:text profile:text epoch:u32 schema:u64 field_cut:u8
console  := name:text media:list(medium) firmware:list(medium)
            durable:list(image) boot:list(pair) ports:list(u32)
medium   := role:text scheme:u8 digest:32 size:u64
image    := role:text sha256:32 bytes
pair     := key:text value:bytes
entry    := id:text kind:u8 class:u8 value:text default:u8 digests:list(32)
```

- `identity` is the bench identity of ADR-0040 I4, as in version 1. It keeps
  the law revision, rates, phases and cables. A manifest has exactly one
  seat row per seat of the identity; a reader refuses another count.
- `0` is an **unbound** manifest: no identity and no seat. Only a converter
  writes it (§2.14), and only with start `0`. An unbound movie does not
  play. Binding it is an explicit act of `top_runtime::movie`: it takes the
  machines the user starts, writes their identity and seat rows, and saves a
  new file, which has another movie digest.
- `law` is what the seat's results depend on besides its inputs: the core
  name, the **execution profile tag** (`exact`, or a Play tag such as
  `jag-play`), the behaviour epoch (ADR-0003 §6.3), the schema digest and the
  family's field-cut convention. The tag is the permanent one that
  profile-tagged save slots use; a family with one profile writes `exact`. A
  session that reports no epoch cannot record (§4, step 4).
- A seat is one object on the bench and hosts one **console**, or several
  when it is a fused link session. `ports` lists, in the console's own port
  order, the seat's event port numbers that belong to that console; an empty
  list means all of them, which is the case of every seat with one console.
  §2.12 says why a fused session is written this way.
- `media` and `firmware` are ordered. `DiscIndex` events index `media`.
  *Note, 2026-12-24 ([ADR-0066](0066-content-identity-and-media-list.md) §2.6):
  `DiscIndex n` is the n-th medium of role `disc`, counting from zero, and not
  the n-th of the whole list. The two are the same for a list of discs only, and
  no movie written before this note holds another kind of list with a disc.*
  `scheme` says what the digest is: 1 for SHA-256 of the image bytes as
  loaded, 2 for the fingerprint the family already binds into its state
  identity (a disc's table-of-contents fingerprint, for example).
- A patched medium: `media` holds the image as loaded, which is the result.
  The patch is an entry of kind 4 and class 1 with the id `patch:<n>`, where
  `n` counts the seat's content patches from 0, in the order they apply. Its
  `digests` are the image beneath, the patch or patches in order, and the
  result, as ADR-0005 §10.5 requires. Patches applied from files are one row
  for the whole chain. Overlay packs are one row per pack, and each starts
  from the result of the row before. The last digest is that of the image as
  loaded.
- `durable` holds the save memory, memory card or flash the machine started
  with, by role. An empty list means pristine. The bytes are in the file
  because a replay from power-on needs them and a digest cannot supply them.
  For storage that lies over a third-party base image (a `MediaBacked`
  block, ADR-0003 §5.2, such as cartridge flash) the bytes are the XOR patch
  of that section, never the contents: no byte of a base image enters a
  movie. `sha256` is of the bytes as stored here.

  *Note, 2026-12-25 (Mega Drive compositions, #2381):* a Mega Drive console
  emits its media and firmware in the canonical order of
  `System<Md>::mounted_media()`, with no wire tag or container change:
  - `media`: `cartridge` (console-slot cartridge: single cartridge, XBAND
    modem, lock-on unit, or Power Base Converter SMS cartridge),
    `fitted_cartridge` (cartridge fitted to the pass-through edge on XBAND
    or lock-on), `card` (Sega Card in the Power Base Converter card slot).
  - `firmware`: `tmss` (console TMSS boot ROM), `svp` (SVP internal ROM).
  - `durable`: `save` (console-slot cartridge battery image), `fitted_save`
    (pass-through cartridge battery image on XBAND or lock-on).

  A lock-on unit keeps one combined `cartridge` entry holding the same bytes
  the savestate identity hashes (the 2 MiB base chip alone, or the 2 MiB base
  chip followed by the 256 KiB patch chip) so one physical unit keeps one
  identity. Single cartridges keep the `cartridge_board` and `straps` boot
  pairs; compositions record `composition` (`pbc`, `xband`, or `lock_on`),
  `pbc_board` (the two-byte SMS cartridge board identity on the Power Base
  Converter), and `straps`.
- `boot` is the family's boot record: the seed and its policy, the clock
  seed, seals, the jack profile. Keys are chosen and documented by the
  family; the bench stores and compares them. A value drawn from the host
  clock at boot is recorded here as the value that was used. The device in
  each port at the start is a binding entry where the family has an option
  for it and a `boot` pair where it has none. Wall-clock
  values that arrive later are host events already
  (`crates/top-host-api/src/lib.rs`, `GbRtcStart`, `GbRtcAdvance`).

  *Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) §6):* the
  clock seed is the same two keys for every family, `clock.start` and
  `clock.away.<role>`. A later change of a clock is the event `Clock` (wire
  tag 45); the two Game Boy events named above retire.
- `entries` is the **active-entry list** (#175):

  | Field | Content |
  |---|---|
  | `id` | Stable id: the option key; a hack's registry key; `cheat:<n>`; `patch:<n>`; a pack's id |
  | `kind` | 1 option, 2 hack, 3 cheat, 4 content patch, 5 pack, 6 firmware alternative |
  | `class` | 1 content, 2 configuration, 3 machine-altering, 4 final presentation, 5 informed presentation |
  | `value` | The chosen value key, the cheat as below, or the pack's parameters |
  | `default` | 1 when the entry is at its schema or registry default |
  | `digests` | Ordered asset or patch digests, empty for a plain option |

  - The list is built from the settings schema, one row per option with its
    class, and from the hack registry, the cheat set, the patch chain and the
    packs. An option without a class is a defect of its schema; the step that
    lands the list gives every hack option a class (configuration at its
    default, machine-altering away from it, as ADR-0005 §8.2 says).

    Amendment, guardian decision of 2026-12-23. The class of an option's row
    is that of the value in use, from the class its schema gives the option:

    | Class in the schema | At its default | Away from it |
    |---|---|---|
    | content, configuration, final presentation | the same | the same |
    | machine-altering | configuration | machine-altering |
    | informed presentation | final presentation | informed presentation |
    | none | configuration | machine-altering |

    An informed option at its default shows the native picture, so it neither
    binds a replay nor refuses a claim. An option without a class fails
    closed. A class that the report raises and no row explains, such as that
    of a debugger write, is listed as a row with the id `unlisted:<class>`
    (`unlisted:machine-altering`, for example), kind 1, value `on`, not at
    its default. The list so never admits what the report refuses.

    A key that the report carries and the schema does not know stays
    configuration for now, because reports still carry facts of the machine in
    `options`. The fail-closed rule for unknown keys lands with the step that
    removes `enhancements`, which also moves those facts out of `options`: they
    belong to the manifest fields of the seat above, not to this list.
    Amendment of 2026-12-23. The value of a cheat is the decoded patch, not
    the code the user typed: `rom:` or `ram:`, the address in hexadecimal and
    the value in two or four digits, as in `ram:FF0010:05`. A ROM byte that
    applies only over another one has that byte before the value:
    `rom:000010:A0?05`. Two codes with the same effect so give the same list.
    The number in `cheat:<n>` is the place in the set, which matters: the last
    of two patches at one address wins. A Game Boy Advance list is a program:
    each instruction is a row, written as `gba:` and the hexadecimal words of
    the encoding that states and movies already use.
  - Amendment of 2026-12-24. The host makes the row of a content patch, since
    a session only sees the result. The digest of an overlay pack is its
    `pack-digest-v1` (ADR-0043), and the `value` of its row is the pack's id
    and version with a space between them. The `value` of a patch from a file
    is empty: a title is a label.
  - `IntegrityReport` becomes a view of the list. The achievements policy
    reads classes from it. The loose `enhancements` list goes away.
  - Entries are sorted by `(class, kind, id)`, so two equal sets have equal
    bytes.
  - An id is the key the settings file and the option schema already use. It
    is never a label and never a translated string, so renaming a label or
    changing a locale file moves no movie.
  - **Standard.** A movie is *standard* when no seat has an entry of class 3
    (a cheat, an overclock, a firmware alternative, a hack away from its
    registry default) and the log has no taint record. Content patches keep a
    movie standard, under the identity of the patched result; so do both
    presentation classes, which cannot change the guest. The word is computed
    from the list and stored nowhere.
  - **One reader.** `top-host-api` gets one function over the list that
    answers what ADR-0005 §10.3 tabulates per claim: `Hardcore` and `Ranked`
    need no class 3 and no class 5; `Verify` needs a standard movie and the
    `exact` profile. The session gate, the achievements policy
    (`crates/top-achievements/src/policy.rs`) and the movie player call that
    function. None keeps a list of its own.
  - `kind`, `class` and the row layout are defined in `top_host_api::wire`
    with the same append-only rules as event tags.
- **What binds.** Playback compares the live seat's manifest with the movie's,
  field by field, and refuses with the name of the first field that differs
  (ADR-0003 §6.3). `system`, `law`, each console's `media`, `firmware`,
  `durable`, `boot` and `ports`, and the entries of classes 1 to 3 bind.
  Entries of classes 4 and 5 are listed: a missing pack replays the same guest
  with the native picture (ADR-0005 §8.1).

  Amendment, guardian decision of 2026-12-23. Entries of kind 4 (content
  patch) are the exception: they are provenance. The movie lists them, and
  they neither bind nor enter the `options` digest below. The `media` of the
  console binds, which is the digest of the result. A patched cartridge is the
  same medium whether the patch was applied on disk or at load, so a movie
  made with an overlay plays on the same image patched beforehand, and the
  reverse (ADR-0043 §6.2). Whatever a pack changes besides the bytes of an
  image, such as board straps, the region or the type of save memory, must be
  an entry of its own class or a field of the seat, and binds there. A content
  patch row never carries an option.
- **The manifest is also the recipe.** Playing from power-on builds each seat
  from it: the host finds the media by digest, starts the machine with the
  movie's binding entries, durable images and boot record, and leaves the
  user's own settings and save files untouched.
- **Profile and epoch fail closed.** A movie plays only under the profile and
  the epoch in its law. On a mismatch the player refuses and names the
  profile or the build line the movie needs, as a profile-tagged slot does.
  The user may then ask, outside any claim, for an **unchecked** playback on
  another profile or epoch: it is labelled on screen for its whole length, no
  anchor is compared (the hashes of another profile cannot match), and its
  outcome is always *unchecked* (§2.11). So a movie recorded under Exact may
  be watched under Play, and never reproduced or verified there.
- **Seat digests.** For a seat that gives a manifest, the three digests of
  its bench identity (`crates/top-workbench/src/seat.rs:24-33`) become
  functions of its manifest row, so the two cannot disagree. All three hash
  the bytes exactly as the manifest encodes them:
  - `law`: the first 16 bytes of SHA-256 of the encoded `law`;
  - `media`: SHA-256 of, for each console in order, its encoded `media`
    list, its encoded `firmware` list and, for each durable image, its
    encoded `role` (see the amendment below);
  - `options`: SHA-256 of the encoded entries that bind, then for each
    console in order its encoded `boot` and `ports`, without the
    `unit@<path>` pairs of `boot`.

    *Note, 2026-12-24 (architecture guardian, [ADR-0069](0069-session-clock.md) M2):* a
    seat digest names what a state cannot carry or check by itself. So the
    `boot` keys that begin with `clock.` and the entry of the clock option
    are left out here. A movie still compares them one by one.

  *Amended 2026-12-24 (ADR-0070 M5).* `media` also took the `sha256` of each
  durable image, so a bench file stopped loading as soon as one of its games
  had saved. A seat digest names what a state cannot carry or check by itself.
  The save bytes are in the state, and a load compares the units that the
  `unit@<path>` pairs name. A movie still binds every row of `durable` and
  `boot`. The code follows in step 13 of ADR-0070.

  `top-workbench` has no SHA-256 and takes none: its decoder checks the
  grammar and the seat count only. `top_runtime::movie` recomputes the three
  digests and every `image.sha256` when it opens a movie, and refuses a file
  in which the identity and the manifest disagree. Today's values are weaker
  (§1.2). A seat that gives no manifest keeps today's digests and cannot
  record. So bench files saved for a family stop loading when that family
  gains its manifest; see §6, decision 3.

States and netplay: a user slot's envelope and the netplay handshake carry
the same encoded `entries` list later. This ADR fixes its bytes and its
source and designs neither container.

### 2.5 Start

```text
start := 0 router
       | 1 file
       | 2 sha256:32 turns:u64
```

- `0` is power-on. The seats are built from the manifest and the routes are
  set before the first turn. Nothing is loaded.
- `1` is a bench file at a bench cut (ADR-0040 I1), for a movie that begins
  in the middle of a game. Its seat images are ordinary File states. `file`,
  here and in a keyframe, is `bytes` that hold one complete bench file as it
  is saved on its own: magic `TOPB`, version, identity, state, checksum
  (`crates/top-workbench/src/file.rs:2-33`). It repeats the identity, which
  must equal the manifest's, and it carries its own version, so a movie and
  a slot hold the same bytes. Version 1 wrote the bare body; that grammar is
  unchanged for version 1 files.
- `2` is the same bench file kept outside the movie, named by the SHA-256 of
  its bytes and by its turn counter. The player asks for the file and
  refuses another one. It is for a set of movies that share one large start,
  and for tools.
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
- L3. **Two clocks stamp a record, and only two.** The turn counter stamps
  its admission: every record is admitted at a turn boundary. An event may
  also carry a time, which is an edge of its own seat's domain inside the
  field that follows. No record carries host time.
  - Input inside a field is an event with a time after the cut, admitted at
    the boundary before it, as ADR-0003 §10 already allows. The cut that
    accepted an event is therefore the turn, and the separate "accepted at"
    time of the family formats is not needed. The bench refuses an admission
    inside a turn today (`crates/top-workbench/src/bench.rs:417-424`).
  - A turn boundary is a cut in every execution profile. A record without a
    time therefore means the same in all of them. Everything the input latch
    produces is of that kind (`crates/top-runtime/src/input.rs:1293`).
  - A timed event names an exact edge. A profile whose cuts are coarser than
    that edge applies it at its first cut at or after it; that rounding is
    the profile's law and part of its epoch. A movie is bound to its profile
    (§2.4), so recording and replay round the same way. An unchecked
    playback on another profile hands the event over as written and claims
    nothing.
  - **Nothing is admitted inside a field while a movie is active.** The
    bench already refuses it. The single driver does not today (§1.2): with
    a movie active it refuses a command's event while the machine stands at
    a stop inside a field, and says so. Otherwise the record would carry a
    turn whose boundary has passed.
  - **A turn takes no more records for a seat than the seat's event queue
    holds.** ADR-0003 §10 lets a session that meets a full queue run to a
    cut inside the field and submit again
    (`docs/adr/0003-state-model.md:1094-1104`). That needs an admission
    inside a turn, which this log does not have. A recording cannot exceed
    the capacity, since a refused event is not recorded (L2). A movie made
    by a tool that does is refused at that turn, with the turn named, which
    is the fallback the same paragraph already gives. An admission inside a
    turn would be a new record tag; it is not designed here (§6, decision
    13).
- L4. An event stamped exactly at its admission cut is written without a
  time; the two are equal by ADR-0003 §10. This takes a pad sample from 29
  to 19 bytes and keeps imported input free of absolute edges.
- L5. **Everything that is not a pad sample is a track of the same log, on
  the same two clocks.** None has a file or a side list of its own:

  | What happens | Record |
  |---|---|
  | Pad, keyboard, mouse, gun, paddle, sensor and every other controller sample | 1, host event of its kind |
  | A port changes device (Mega Drive and Master System pad options, the Atari and Jaguar attach events) | 1, `Option` or the attach event |
  | Tray opened or closed, disc selected | 1, `DiscEjected`, `DiscIndex` |
  | Tape deck key, console switches, pause button | 1, the event of that kind |
  | Real-time-clock values from the host | 1, the event of that kind |
  | What the outside service of a Mobile Adapter GB tells it | 1, `GbMobileService` (wire tag 49) |
  | Coin, service, test and game-select switches of a Neo Geo cabinet; its memory card goes in, comes out or changes its write protection | 1, `NeoGeoCabinet` (wire tag 50); a card goes in with its bytes. A press is one record: it closes its switch for two fields, whatever else is pressed, and is refused while that switch is closed |
  | A dot-code strip goes through the e-Reader of a Game Boy Advance | 1, `GbaCardSwipe` (wire tag 51), one for each strip that the machine takes. It has the length and the digest of the strip and never its dots, so a player needs the card file |
  | Soft reset of a single game, with or without a time inside the field | 1, `Reset` |
  | Reset or power cycle of a seat as a bench operation, at the boundary | 3 |
  | A control is routed to another seat | 2 |
  | One side is held or released (ADR-0040 §2.9.1), a seat is removed | 5, 6, 4 |
  | A single-machine state is loaded into a seat | 7 |
  | A value arrives from outside the bench on a cable | 8 |

  A power cycle keeps the seat's durable storage as it stands, as on the
  hardware. A seat that cannot do that refuses the command while a movie is
  active; the Mega Drive session refuses a power-on reset today
  (`crates/top-session/src/md.rs:472-496`), so its first deliverable records
  soft resets only. A disc that is not in the manifest's `media` list cannot
  be inserted while a movie is active. An action that has no host event kind
  today (a cartridge pulled or pushed while running, a lid) is a closed door
  of L7 until it has a wire tag; it then needs no change to this file.

  **Personal data.** A `GbMobileService` record holds what an outside service
  or another player sent: addresses and the bytes of a transfer. Together with
  the adapter's memory in `durable`, which has the settings of the player's
  account, such a movie can hold personal data. The boot key `link.mobile`
  marks it in the manifest (`crates/top-runtime/src/launch/gb/link.rs`,
  `holds_service_data`), and whatever shares a movie must warn on that mark.
  A session with an adapter gets no `Verify` claim, because nothing vouches
  for what the service sent.
- L6. **Taint** says that at this turn the seat's state changed by a route
  that the log does not hold. `reason` is 1 for a debugger write, 2 for a
  tool or script write and 3 for anything else; it is for the label only,
  and a reader shows a value it does not know as a number. A player stops
  comparing anchors for that seat from there and labels the movie. A
  `Verify` claim refuses a movie that has one.
- L7. The doors while a movie is active:

  | Door | Recording | Playing |
  |---|---|---|
  | Host events from devices and commands | recorded | refused; only the log feeds |
  | Reset, power, disc, tray, ports, routes, hold, release, remove | recorded | from the log |
  | Load of a state on this movie's timeline, rewind, step back | truncate and count a rerecord (§2.10) | seek |
  | A direct port-device command (§1.2) | recorded as the host event `PortDevice` (§4, step 10) | from the log |
  | Import of a state into an unlinked seat of a bench (ADR-0040 H6) | recorded with its bytes, record 7 | from the log |
  | Load of any other state | refused | refused |
  | Cheat set change | recorded as the host event `Cheats` (§4, step 11). A Game Boy Advance keeps its list in the machine, so a state of the timeline brings the list back with it, and the state a movie starts from keeps the list it holds | from the log |
  | Memory write by debugger, tool or script | taint record | refused |
  | Any other entry that reaches the machine outside the queue | refused | refused |
  | Save of a state, pause, frame advance, speed | allowed | allowed |

  The single driver offers no import while a movie is active: with one seat
  it is the load of a foreign state. A movie that holds a record 7 replays
  and checks itself, and is never verified (V6).

  The step that lands the recorder lists every `RuntimeSession` method and
  every driver command that can change a machine without an event and puts
  each in one of these rows. Known candidates: `set_port_device`,
  `set_cheats`, `set_gba_cheats`, `swipe_gba_cards`, `load_user`,
  `import_cd_bram` and the save-card methods
  (`crates/top-runtime/src/session.rs:146`); the commands for the Neo Geo
  cabinet, a palette edit and a PC Engine save import, and the Mega LD
  message (`crates/top-runtime/src/driver.rs:848`, `:1106`, `:1155`,
  `:1159`). The proper end state is that each becomes a host event with a
  wire tag; refusing is the safe start.

  The commands for the Neo Geo cabinet have reached it: a switch and a card
  change are `NeoGeoCabinet`, a DIP switch is an `Option`. So have
  `set_gba_cheats`, which is `Cheats`, and `swipe_gba_cards`, which is a
  `GbaCardSwipe` for each strip. A recording does not start from the middle of a
  game with a card in the reader: the start state would need its dots. A session
  that writes the player's save folder refuses to play a movie; the launch from
  a manifest starts one that has no folder.
- Size, from L4 and the latch of §1.2: two pads at 60 fields per second and
  one sample per pad per field are about 8 MB per hour. That is the size class
  of the community's text formats. Version 2 does not compress (§3, F).

### 2.7 Anchors and keyframes

```text
anchors   := list(anchor)
anchor    := turn:u64 records:u64 (0 | 1 saved:u64) seats:list(mark)
mark      := 0 | 1 edge:u64 state:u64 (0 | 1 video:u64 audio:u64)
keyframes := list(turn:u64 records:u64 file)
```

- An anchor stands at a position (§2.1): `turn` turns are complete and the
  first `records` records of the log are applied. A player compares it
  exactly there, which for records of the anchor's own turn means between
  two admissions. An event that is accepted and not yet applied is state
  (ADR-0003 §10), so the hash before and after an admission differs.
- A mark is one seat's cut and its state hash (ADR-0003 §7) at that
  position, and optionally the video and audio digests of the seat's last
  complete field (ADR-0005 §6). `0` is a seat that was removed.
- The recorder writes an anchor at the start; **every 600 turns**, which is
  ten seconds at 60 fields per second, at the boundary before any record of
  that turn; whenever a state is saved during the recording, where it
  stands; and at the end, after the records that follow the last turn
  (`crates/top-workbench/src/log.rs:152-167`). Each anchor names its
  position, so a recorder may be given another interval for a heavy family
  without a format change.
- An anchor written for a saved state carries `saved`, the XXH64 of the
  saved file's bytes. It is how a later load of that file finds its place
  (§2.10).
- **When nothing records and nothing plays, this costs nothing in a machine.**
  No hash is computed, nothing is copied and nothing is allocated. What
  remains is one test of an empty option at each place of §1.2 where the
  driver changes a machine, outside every kernel loop. The kernel and the
  sessions hold no recorder code, so no committed instruction baseline can
  move.
- A keyframe is a bench file at a position. A player may use one to seek. After
  loading it the state hashes must equal the anchor of that position, or the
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

The **movie digest** is SHA-256 of the file's bytes from the magic to the
end of the `ILOG` section: magic, version, and the three binding sections
with their tags and lengths as written. Adding an anchor, a keyframe, a
comment or a rerecord does not change it. The runtime and the tools compute
it; `top-workbench` exposes that byte range and takes no new dependency.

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
  state of this timeline moves the bench to an earlier position `(T, n)`.
  The log keeps its first `n` records
  (`crates/top-workbench/src/log.rs:99`), anchors and keyframes beyond that
  position are dropped, and `rerecords` grows by one; a held rewind is one
  rerecord, not one per field. A rewind capture knows its position: the
  bench cut holds the record count
  (`crates/top-workbench/src/bench/cut.rs:134-137`), and the single driver
  keeps the count beside each capture.
- **Which saved state belongs to the timeline.** A state file holds no turn
  and no record count. The recorder finds it by the XXH64 of its bytes among
  the `saved` values of the anchors (§2.7), before anything is loaded, so a
  foreign file never touches the machine. After the load the seat cuts and
  hashes are compared with that anchor as in V2; on a difference the state
  from before the load is put back and the load is refused. That is why a
  save during a recording writes an anchor, and why a movie whose anchors
  were stripped accepts no state load while it is extended.
- **Recording to idle.** `end` and the end anchor are written.
- **Idle to playing.** The manifest is compared (§2.4), the bench is put at
  the start, and the cursor feeds each turn its records before the turn runs.
  Live input is ignored. Rewind and state loads on the timeline are seeks.
- **End of the log.** Playback pauses and says that the movie ended. The
  user may go on playing live; the movie is not changed.
- **Playing to recording** ("take over"). The log is cut at the current
  position and recording goes on from there. One rerecord.
- **Save files.** A playing or verifying session keeps its durable writes in
  memory and never commits them to the user's store. A recording session
  commits as a normal session does.

All of this is `top_runtime::movie` (§2.2). For a single game it is called
from the driver at the two event sites of §1.2: a command's event is recorded
when the session accepts it, and the input latch is replaced by the cursor
while playing. The turn is the driver's count of complete fields. Whether the
driver later becomes a bench of one (ADR-0040 §2.11) does not change the file.

### 2.11 How a replay checks itself

- V1. Before the first turn the manifest must match (§2.4). Profile and
  epoch fail closed. Outside a claim the user may ask for an unchecked
  playback of a movie whose law differs; it is labelled and claims nothing.
  A mismatch of media, firmware, durable images, boot record or binding
  entries has no override: the player builds the machine from the manifest
  or does not play.
- V2. At every anchor position the player compares each seat's cut and state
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
  from start `0`, with the first anchor at the start, of a standard movie
  (§2.4) whose log holds no record 7, on the `exact` profile and the epoch
  that recorded it. The claim
  builds its own machines from the manifest and never loads bytes of state
  from the movie; the durable images and the boot record are inputs, named by
  digest in the binding manifest. On a difference the claim ends with the
  report of V3.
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
  allowed (ADR-0005 §10.2). `top_runtime::movie` has one command for it. It
  checks the conditions of V6 before the first field, each with its own
  refusal, and enters the claim on the session last. A movie that turns
  cheats on is refused with them. A movie of zero turns is refused as well
  (`nothing to verify`); it still plays outside the claim. The claim gives
  the player a value, the
  only right to feed the session; the session refuses live input, a port
  change, a reset and a state load from everyone else, and the player refuses
  a seek and a take-over. The claim ends when the playback stops or goes
  live, at the first difference, and at an end that is not *reproduced*. A
  session that refuses the claim, or that has no gate for it, gives that
  refusal, and the movie does not play unclaimed instead. On a bench of more
  than one seat every claim is refused today (ADR-0040 §2.9), so such a movie
  plays and checks itself and cannot be verified until that is designed.
- **Netplay, later.** The handshake compares manifests. Confirmed input is a
  stream of these records in the same event bytes, so a session can be kept
  as a movie by appending frames as they are confirmed. Desync reports use
  anchors. The netplay ADR may add records; it may not add a second event or
  identity encoding.
- **Linked consoles: one shape, and where the line is.** Consoles joined by
  a link appear in a movie in the same way whether one fused session hosts
  them or the bench joins separate machines with a cable:
  - every console has its own `console` row in the manifest, with its own
    media, firmware, durable images and boot record;
  - every input is a record 1 whose seat and port lead to exactly one
    console, through `ports`;
  - a component takes its turn as a whole and all its consoles are sampled
    at that boundary (`docs/adr/0040-multi-machine-bench.md:259`), which is
    what a fused session's slice already is.

  The two forms differ in one thing, which the bench identity states and
  which cannot be hidden: **who holds the state.** A fused session is one
  seat with `n` consoles and one state image (the Game Boy pair and quad,
  the Game Gear pair, the Lynx link and the Game Boy Advance link today). A
  bench component is `n` seats with one console each and a cable in the
  identity (the Neo Geo Pocket link when it returns, and each family after
  its migration). So the manifest and the log are the same data in both,
  apart from the seat and port numbers that `ports` translates. The
  **evidence** is not: start files, keyframes and state hashes are of one
  form and mean nothing to the other.

  Consequences. A movie replays only on the form that recorded it. When a
  family's link moves to the bench, `top-movie` can rewrite a power-on movie
  of the fused form into the bench form by renumbering seats and ports from
  the `ports` table and dropping anchors and keyframes; it is then
  *unchecked* until it has been replayed once and anchored again. Whether
  that replay follows the same timeline is exactly the differential proof
  ADR-0040 §2.7 demands of the family before its fused form is deleted. A
  movie that starts at a fused state file cannot be moved. The Game Boy
  Advance link stays in the fused form for as long as ADR-0040 C8 keeps it
  fused.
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
  `A5200Identity`, `GbaIdentity`) and become the source of `law`,
  `boot`, `durable` and `firmware`.
- The family **tests** are the value of the old code: they prove that Play
  and Exact replay to the same hash, that queued input survives a
  checkpoint, that a `Verify` replay refuses a foreign start. Each moves to
  the common recorder before its type is deleted. A test that admits an
  event inside a field is rewritten with a timed event at the boundary (L3).
- `CdSwapMovie` goes with the Mega CD cut and `PortMovie` with the last of
  its two users. Both hold direct port changes, so both wait for step 10.
- The headless runner's `--movie-in`, `--movie-out` and `--verify` flags keep
  their names and switch to the common file in the pull request of each
  family. Old files of the two private formats stop loading; they are
  developer artefacts and the pull request says so.
- No private format is extended from now on.

The cuts, with the lines each removes (counted in the files named in §1.2;
"inline" means the recording lives inside a larger session file and was not
counted) and the step each waits for:

| Cut | Removes | Lines | Waits for, or why here |
|---|---|---|---|
| Mega Drive | nothing; it has no private recording | 0 | It is steps 4 to 7 |
| Master System, 32X | nothing | 0 | Manifest producers and launch only |
| Atari 5200 | `a5200/movie.rs` | 510 | The headless runner uses it, with `Verify` |
| Lynx, Lynx link | `lynx/movie.rs`, part of `lynx_link.rs` | 267 + inline | The headless runner uses it; first fused form |
| XEGS | `a8/movie.rs` | 277 | Third family with `Verify` |
| Game Boy, pair, quad | `gb/movie.rs`, parts of `gb_pair.rs`, `gb_quad.rs` | 122 + inline | Clock events and the runtime pass-through |
| Mega CD, 32X CD, Mega LD | `cd_movie.rs` | 283 | Done. It waited for step 10: it held direct port changes |
| Atari 2600 | part of `a2600/mod.rs` | inline | Done |
| Neo Geo Pocket | part of `ngp.rs`, then `port_movie.rs` | inline + 210 | Done for one console with a cartridge, `PortMovie` included. Linked consoles and a console without a cartridge do not record yet |
| Atari 7800 | `a7800/movie.rs` | 378 | |
| SNES | `snes/movie.rs` | 677 | Done for cartridges. The Super Game Boy, the XBAND, the MSU-1, the ST018, the Satellaview and the Sufami Turbo do not record yet |
| NES | `nes/movie.rs` | 117 | Done for cartridges and the Famicom Disk System. Family BASIC does not record yet; the loader has no Famicom Network System, VS. System or PlayChoice-10 |
| PC Engine | `pce/movie.rs` | 296 | |
| PC-FX | `pcfx/movie.rs` | 268 | Done for the PC-FX and the PC-FXGA, with discs, a direct upload or an empty tray. The desktop does not offer a movie for an empty tray |
| Game Boy Advance | `gba/movie.rs` | 463 | Done, with cheat lists (step 11) and card swipes |
| Game Boy Advance, link | `gba/link/movie.rs` | 265 | Done, for two to four consoles in the fused form. The link window has no control for it yet, as the other link windows have none |
| Jaguar | `jag/movie.rs` | 219 | Done for cartridges on their own board, in the Exact profile. The machines that do not record yet are named below |
| 3DO | `tdo/movie.rs` | 187 | Step 10 |
| Neo Geo | part of `neogeo.rs` | inline | Done for AES and MVS cartridges. Neo Geo CD and linked cabinets do not record yet |

The runtime refuses to record these machines of the Jaguar and names the part:

- A **Jaguar CD**. A movie of one needs the discs of the set in the manifest,
  the ROM of the CD unit, the ROM and the chip of a Memory Track cartridge, and
  the saves of the unit and of that cartridge next to the EEPROM of a game
  cartridge. The desktop, the headless runner and MCP then have to find the
  discs again. None of that is decided here.
- A **development upload** and the **Skunkboard** and **GameDrive** boards. They
  read files of a connected computer or of a memory card while the game runs,
  or start at a point that no cartridge has, and no part of the manifest
  describes that.
- The **Play** profile, as in every family (§2.4).

Each cut also adds the family's manifest producer and its launch from a
manifest (what step 5 does for the Mega Drive), and moves its tests; the net
size of a cut was not estimated. Bench files saved for the family stop
loading at its cut (§6, decision 3). The two families the runner uses go
first; after them the order is free among the rows whose step has landed.

### 2.14 Community formats

- One tool crate, `tools/top-movie`, with the binary `top-movie`: `info`,
  `strip` (drop informative sections), `import <format>` and
  `export <format>`. It depends on `top-workbench` and `top-host-api` and on
  no kernel, session or family crate; `tools/arch_lint.py` gets that rule.
- A converter maps a foreign input log to host events at turn boundaries and
  writes `origin = imported:<format>`. It cannot know the law, the digests of
  the user's media or the options, so an imported movie has an **unbound
  manifest** (§2.4), start `0` and default routes for the seats the format
  declares. The user binds it once: `top_runtime::movie` fills the manifest
  from the machine the user starts and writes the bound movie, without
  anchors. An imported movie can be *reproduced on this implementation*
  after it has been played once and anchored. It is never
  presented as the original author's verified run.
- A format's meaning (where its frame ends relative to our field cut, how it
  counts lag, when a reset lands) is researched per format under the
  clean-room rules and written as the converter's module header, with
  citations and a confidence level. What is not known is an unknown:
  [U-3796](../unknowns/U-3796-community-movie-frame-alignment.md).
- Export refuses what the target cannot say (a timed event inside a field, a
  device change the format has no column for, several seats) and names it.
  It never approximates.
- Order: the FM2 reader moves out of `top-session` first (done), then
  `.gmv` for the Mega Drive, then `.bk2` one system at a time. Each is its
  own pull request and none blocks §4, steps 1 to 13.

### 2.15 Versioning and the append-only rule

- `schemas/bench.lock` gains the row `544f504d 2 <digest of the version 2
  layout string>`. The row `544f504d 1 e56b6e8e37eb46b8` stays as it is, and
  so do the version 1 layout string and the fixture `movie-v1.hex`. A golden
  fixture pins version 2 bytes the same way.
- **What a version 2 reader does with a version 1 file.** Today the reader
  refuses any version but its own (`crates/top-workbench/src/wire.rs:48-56`).
  The version 2 reader branches on the version word and reads a version 1 body
  with the version 1 grammar, unchanged. In memory it becomes a movie with the
  bench identity of its start, **no seat rows** (a shape no version 2 file may
  have), start `0` or `1` as recorded, the log as recorded, and no anchors,
  keyframes, counters or metadata. No seat rows means "unknown", not "nothing
  active". Such a movie plays by the version 1 rule, on a bench of equal
  identity (`crates/top-workbench/src/movie.rs:98-110`). Its outcome is always
  *unchecked*; it is never standard, never verified and never admitted to a
  claim, because it carries no evidence. The reader does not invent a manifest
  from the bench it plays on.
- **Version 1 is never written again.** A take-over of a version 1 movie
  (§2.10) writes a version 2 file whose manifest comes from the live seats.
- **A version 1 build given a version 2 file** refuses it by its version
  word, which is the existing behaviour. Nothing is half-read.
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

**K. A second movie shape for fused link sessions** (one seat, with the
console hidden in the port number and nothing in the manifest). It is what
the bench log would give with no further thought. Rejected: the same two
consoles would be described in two ways depending on who hosts them, and a
movie could never follow its family to the bench. The `ports` table costs a
few bytes and makes the difference explicit (§2.12).

**L. Check a replay on another execution profile.** A Play profile has its
own epoch range and its own states, so its hashes cannot equal Exact's. A
check that can only fail is noise. The playback is offered unchecked and
labelled, or not at all (§2.4).

## 4. Implementation sequence

Each step is one small pull request. Steps 2 to 7 are the first deliverable:
Mega Drive recording and desktop record and play. No step touches
`crates/top-core`.

1. This ADR. Check: `python3 tools/arch_lint.py`.
2. **Entry list.** `top-host-api`: the entry type, `wire` rows for kinds and
   classes, a golden row, the one reader of §2.4 and a builder from an
   option schema. `top-session`: every hack option gets a class
   (`crates/top-session/src/settings.rs:1754`) and `IntegrityReport` is
   built from the list. The achievements policy calls the reader. Checks:
   `cargo test -p top-host-api`, `cargo test -p top-achievements`, the
   settings tests of `top-session`.
3. **Container version 2.** `top-workbench`: sections, the bound and unbound
   manifest, anchors and keyframes with positions, counters, metadata, the
   taint record, the byte range of the movie digest; a reader for versions 1
   and 2; golden `movie-v2.hex`; the row in `schemas/bench.lock`. A recorder
   and a player cursor that do not need a `Bench`. Checks:
   `cargo test -p top-workbench`,
   `python3 tools/check_schema_history.py --base <merge base>`.
4. **Seat values.** `RuntimeSession` gains `state_hash`, `replay_law`
   (profile tag included) and `manifest_parts` (consoles with media,
   firmware, durable, boot and ports; entries) with defaults that mean
   "cannot record". Implemented for the test-pattern session and for the
   Mega Drive session, from its existing settings and identity. `Seat` gains
   `manifest` and `digest`, and the seat digests follow §2.4 for a seat that
   has a manifest. Checks: `cargo test -p top-workbench` and the new unit
   tests of `top-runtime`.
5. **Launch from a manifest, Mega Drive.** The Mega Drive launch path builds
   a session from a manifest: binding entries as its options, durable
   images, boot record, and a save context that commits nothing. Recording
   and playing from power-on are a launch through it, since the session has
   no power-on reset (`crates/top-session/src/md.rs:472-496`). Check: the
   launch tests of `top-runtime`.
6. **Recorder and player in the runtime.** The module `top_runtime::movie`
   and its use by the driver. Commands record (from power-on, from here),
   stop, play, take over, bind; status events; the door table of L7 with the
   census of methods and commands; the refusals of L3 (an event inside a
   field, a direct port-device command). Headless tests on the test-pattern
   session and on a synthetic Mega Drive image: record, replay under Play
   and under Exact, equal hashes at every anchor; a mutant that drops one
   record and one that reorders two must fail. The Exact run needs the
   execution switch that sits behind a bench feature today
   (`crates/top-session/src/md.rs:83-84`); the step says how its test
   reaches it. Check: `cargo test -p top-runtime movie`.
7. **Desktop.** Menu commands and shortcuts, file open and save, an
   on-screen indicator (recording, playing, ended, diverged, unchecked) with
   turn and rerecord count, the divergence dialog, strings in the
   cross-system locale files. Checks: the interface gallery test,
   `tools/i18n/sync.py lint`.
8. **Going back.** Rewind, step back and state loads while a movie is
   active: positions, truncation, rerecord count, the save anchor and its
   lookup. The bench driver gets the same commands (its `TakeLog` becomes a
   movie). Check: `cargo test -p top-runtime movie`,
   `cargo test -p top-runtime bench`.
9. **Verify, headless.** A generic `--movie-in`, `--movie-out`, `--verify`
   path in the headless runner on the common file, through
   `top_runtime::movie`, Mega Drive first. Check: the runner's tests.
10. **Port device as a host event.** A new event kind and wire tag for "this
    port now holds this device", admitted at a boundary. The driver's
    `SetPortDevice` sends it and the door of L7 opens. Check:
    `cargo test -p top-host-api` and the port tests of the sessions it
    touches.
11. **Cheats as a host event.** A new event kind and wire tag for a cheat
    set change; the door of L7 opens. The Game Boy Advance uses the same event
    for its lists of instructions.
12. **Families**, one pull request per row of the table in §2.13: manifest
    producer, launch from a manifest, tests ported, private type deleted. A
    row waits for the step it names. Checks: the family's session tests.
13. **Lag counter**, after U-3795 has an answer for the family: the turn
    reports whether the guest read its controllers; Mega Drive pilot. This
    needs a signal from the machine and is the first step that may ask the
    Mega Drive tower thread for something.
14. **`tools/top-movie`**: `info` and `strip`; the FM2 reader moved out of
    `top-session`; then `.gmv`, then `.bk2` per system, each after its
    research note (§2.14).
15. Later, in their own designs: the entry list in the user-slot envelope,
    the netplay handshake, claims on a bench of several seats, admission
    inside a turn, the input roll and scripting of #163.

Steps 10, 11, 13 and 14 do not depend on one another, and 12 runs in
parallel by row.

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
  user's store. That is the real per-family cost of step 12, and step 5 for
  the Mega Drive.
- Option keys and value keys of binding entries, media roles and boot keys
  become long-lived names.
- About 4,500 lines and twenty-one public types leave `top-session` over
  step 12. The risk is losing a test on the way; each family's pull request
  lists the tests it moved.
- Files are larger than a compressed text log (§3, F).
- Risk: a door that the census of step 6 misses lets a recording diverge. The
  anchors turn that into a report at the next anchor instead of a silent
  wrong replay.
- Risk: a state hash at every anchor may cost too much on a heavy family.
  The period is the recorder's policy and can be widened per family.

## 6. Decisions taken (the guardian or the owner may override)

The guardian confirmed decisions 3, 13 and 14 by name at acceptance.

1. The common container is the bench movie at version 2, not a new file
   type.
2. Per-family recordings are removed after their tests are ported; no
   importers for private formats (§2.13).
3. The seat digests of the bench identity become functions of the manifest
   for a seat that gives one (§2.4). **Bench save slots of a family stop
   loading when the family gains its manifest**: the Mega Drive in step 4,
   every other family at its cut of step 12, each named in its pull request.
   The bench is days old and ADR-0040 accepted such breaks. Taking the break
   once for all would need a manifest from every family in one step, which
   is the size of step 12. The alternative keeps today's digests for bench
   files and compares only the manifest for movies; a movie that starts at a
   bench file would then break whenever the digest recipe moves.
4. A divergence stops playback; nothing resynchronises by itself (V3).
5. Before the first public release a movie is promised to play only on the
   build line that recorded it. Pinning binding option keys in a lock file
   joins the release checklist instead of blocking this work.
6. Playing never writes the user's save files; recording writes them as
   normal play does (§2.10).
7. While a movie is active, cheat changes are refused until step 11.
8. The file extension is `.topmovie`.
9. A movie is bound to its execution profile and epoch and fails closed on
   both. A playback on another profile or epoch exists only as an explicit,
   labelled, unchecked mode outside every claim (§2.4).
10. A fused link session is written with one console row per console and a
    port table, so that its log and manifest equal those of the same
    consoles on bench cables; only the state evidence is bound to the form
    (§2.12).
11. A movie that starts at a state may embed the bench file or name it by
    SHA-256 (§2.5).
12. The default anchor interval is 600 turns.
13. A turn admits no more events for a seat than its queue holds, and
    nothing is admitted inside a turn. This narrows, for movies, the rule of
    ADR-0003 §10 that lets a session drain a full queue inside a field: a
    tool-made movie that needs it is refused with the turn named (L3).
14. The direct port-device call is shut while a movie is active and becomes
    a host event in step 10. It does not get a movie record of its own.
15. An imported movie is unbound until the user binds it, and binding writes
    a new file (§2.4, §2.14).
16. A movie whose log imports a state (record 7) replays and checks itself
    and is never verified (V6).
17. A saved state is tied to its recording by the XXH64 of its file in a
    save anchor. State files gain no field (§2.7, §2.10).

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
- How a Play profile treats a host event timed inside a field. The rounding
  rule of L3 is ADR-0002's; the Jaguar profile of #2171 was not read for this
  decision, and it does not record.
- That every fused link session addresses its consoles by event port alone.
  Read for the Game Gear pair and the Lynx link; the Game Boy pair and quad
  and the Game Boy Advance link were not read.
- That a fused session's slice and the bench component's turn grid give the
  same boundaries for a family. That is ADR-0040's proof obligation, per
  family, and the rewrite of §2.12 depends on it.
- The net size of each family cut (§2.13). Only the lines removed were
  counted.
- That every native layout stamps its latch events at the cut. Read for the
  pad paths (`crates/top-runtime/src/input.rs:1280-1322`, `:1453-1487`); the
  other device branches were not read.
- That one port-device event can be applied by every session at a boundary
  with the effect of today's direct call. Read for no family.
- Which families need step 10 beyond those named in §2.13. The table names
  the ones whose code or whose review showed a direct port change.
- That a power cycle can keep a seat's durable storage in every family
  (L5). The Mega Drive session has no power-on reset.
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
- Family recordings: the table of §1.2;
  `crates/top-session/src/gb/movie.rs:81-86`,
  `crates/top-session/src/lynx/movie.rs:56-70`,
  `crates/top-session/src/nes/fm2.rs:55-59`,
  `tools/top-run/src/a5200.rs:21`, `:175`, `tools/top-run/src/lynx.rs:111-114`,
  `tools/top-run/Cargo.toml`.
- Review of revision 1: `crates/top-runtime/src/driver.rs:848`, `:1106`,
  `:1144`, `:1155`, `:1159`, `:1407-1420`;
  `crates/top-runtime/src/session.rs:187-192`;
  `crates/top-runtime/src/input.rs:1453-1487`;
  `crates/top-workbench/src/bench.rs:994-999`;
  `crates/top-workbench/src/bench/cut.rs:13-20`, `:134-137`;
  `crates/top-workbench/src/log.rs:152-167`;
  `crates/top-session/src/a8/movie.rs:177-192`,
  `crates/top-session/src/lynx_link.rs:1333`,
  `crates/top-session/src/a2600/mod.rs:438`,
  `crates/top-session/src/ngp.rs:485`,
  `crates/top-session/src/md.rs:83-84`, `:472-496`;
  `docs/adr/0003-state-model.md:575-596`, `:1094-1104`.
- Linked consoles: `crates/top-session/src/gg_pair.rs:399-403`,
  `crates/top-session/src/lynx_link.rs:1462-1470`.
- Execution profiles: pull request #2171 (open).
- Settings and policy: `crates/top-session/src/settings.rs:1519-1567`,
  `:1754`; `crates/top-session/src/md.rs:424-432`, `:610-625`;
  `crates/top-achievements/src/policy.rs:5-10`;
  `crates/top-session/src/run_ahead.rs:40-41`.
- ADRs: `docs/adr/0003-state-model.md:644`, `:774-797`, `:823-895`,
  `:1073-1108`; `docs/adr/0005-presentation-enhancement-integrity.md:542-572`,
  `:678-697`, `:813-957`;
  `docs/adr/0006-frontend-core-contract-and-video-backends.md:480`;
  `docs/adr/0040-multi-machine-bench.md:149-150`, `:254-256`, `:259`,
  `:407`, `:416-418`, `:421-455`, `:515-540`.
