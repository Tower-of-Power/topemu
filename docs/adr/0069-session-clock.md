<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0069 — The session clock: where a calendar starts and how it goes on

- Status: Accepted (2026-12-24, by the architecture guardian under the owner's
  delegation, who read it whole at d1e21c489 and accepted it with edits, applied
  here)
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3393, epic #3062; [ADR-0003](0003-state-model.md) §10,
  [ADR-0005](0005-presentation-enhancement-integrity.md) §10,
  [ADR-0040](0040-multi-machine-bench.md) §2.9 to §2.11,
  [ADR-0042](0042-movie-container.md) §2.4 and §2.6,
  [ADR-0062](0062-zeebo-family.md) §6; the gaps cdi 6, dc G8 and saturn G8 in
  `docs/research/<system>/plan.md`; #3992 (one S-3511A crate)
- Amends: ADR-0042 §2.4 (names of two `boot` keys, and what the `options` digest
  leaves out); [ADR-0021](0021-neo-geo-cartridge-family.md) "Durable storage"
  rule 2 and its identity table (the clock policy leaves the identity; a new
  cabinet starts at local time); [ADR-0025](0025-game-boy-family.md) §7.1 (the two
  clock events); [ADR-0019](0019-neo-geo-pocket-family.md) "RTC lifecycle" rule 2
  (a fixed date is not saved)
- Neighbour: ADR-0070 (save media, #3287) decides where clock data is kept. §5
  draws the line. Both records call the host time beside a clock's data the
  **stamp**

Code was read at `efc2d0daf`. Nothing here was compiled or run: signatures and
sizes are **UNVERIFIED** until their step lands.

## 0. Decision in brief

1. A session gives a machine a **start record**: a date and time, where it came
   from, and how many seconds each kept clock was away. It is a session input,
   not identity.
2. The quantity is **civil time**: whole seconds since 1970-01-01 00:00:00 on the
   player's wall. No time zone enters a machine.
3. After tick 0 only emulated time moves a clock. The one exception is an event
   that the player asks for and the movie holds (wire tag 45).
4. One function at session level turns the host's time and a save's time stamp
   into the record. No machine sees either. Playback and peers do not call it.
5. What the guest sets stays in the chip's own registers and is saved with them.
   There is no second offset beside the chip.
6. Every file that a player has keeps its name and format, and no clock jumps at
   adoption.

## 1. Context

### 1.1 What fails today

*A player starts a Neo Geo MVS game for the first time, saves a state and closes.
The next day the state is refused.* The clock policy is a byte of the machine's
identity (`CabinetConfig::identity`, `crates/top-core/src/neogeo/mod.rs:432`). It
is `Virgin` in the first session and `Retained` in every later one
(`resolve_rtc`, `crates/top-session/src/neogeo_saves.rs`). The SNES has the same
defect in a stronger form: the fingerprint of a cartridge with a clock includes
the saved registers and the seconds away (`crates/top-core/src/snes/state.rs:2550`),
so almost no state loads in a later session. The Neo Geo Pocket had this too and
removed it (#2279). These are readings of the code, not test results.

The second failure is the one in the issue: the CD-i, WonderSwan, Dreamcast,
Saturn, Marty, Pippin and Zeebo machines need a start value now, and there is no
type to take it from.

### 1.2 The families that have a clock

The issue names four. The SNES is a fifth.

| Family | Start type | New clock starts at | Kept clock | "Fixed" option | Saved in |
| --- | --- | --- | --- | --- | --- |
| Game Boy, and in a Super Game Boy | `GbRtcStart`, `GbRtcAdvance` | the chip's power-on value | file's registers plus seconds away | none | footer of the save |
| GBA | `RtcSeed`, `GbaClockStart` | host, local time | same | 2000-01-01, not saved | `.rtc` |
| Neo Geo MVS | `RtcChoice`, `RtcSeed` | host, **UTC** | same | 2026-01-01, saved | cabinet |
| Neo Geo Pocket | `RtcChoice`, `Inputs` | host, local time | same | 2000-01-01, saved | console profile |
| SNES (S-RTC, RTC-4513) | `RtcBootPolicy` | as shipped, not set | same | none | battery file of the clock |

- All five compute the seconds away as the host's time minus a stamp in the file,
  never below zero. The five copies agree on this.
- The calendar arithmetic from a count of days exists at least four times
  (`crates/top-neogeo/src/rtc.rs:427`, `crates/top-cart/src/gba/cart/rtc.rs`,
  `apps/top-app/src/launch/gba.rs`, `crates/top-cart/src/snes/bsx.rs:489`).
- The stamp is the host's time at the write. A game that was paused for two hours
  is two hours late for good.
- A fixed date is written over the player's clock on the Neo Geo and the Neo Geo
  Pocket. The next start with host time goes on from 2000 or 2026.

### 1.3 The new customers

| System | Clock | Today |
| --- | --- | --- |
| CD-i | `top-m48t08`, BCD registers in battery RAM | `Launch::date` and `Launch::battery` exist; seconds come from the board's grid (`crates/top-machine-cdi/src/machine.rs`) |
| WonderSwan | `top-wswan::rtc`, S-3511A | starts as after a battery change |
| FM Towns Marty | `top-msm58321` | "the session gives the starting date with `set_time`" |
| Pippin | `top-cuda`, seconds since 1904 | the owner sets it |
| Saturn | `top-smpc` | SETTIME is ticket SMPC-05 |
| Dreamcast | `top-aica`, seconds since 1950; also a clock in each memory unit (from memory, **UNVERIFIED**) | ticket AICA-15 |
| Zeebo | none: a call returns the time of day | `Clock::time_base_ms`, `crates/top-brew/src/state.rs` |
| CD32, Nintendo 64 | clocks in cartridges or add-ons, if modelled | tickets |

`top-m48t08` is the direction for all of them: the chip has registers and one call
for "a second has passed", and knows nothing of a host.

## 2. Decision: the quantity

```rust
// top-time, module `civil`
/// Whole seconds since 1970-01-01 00:00:00 on the player's wall.
pub struct CivilTime(u64);

/// A date with a four-digit year. Weekday 0 is Sunday.
pub struct Civil {
    pub year: u16, pub month: u8, pub day: u8, pub weekday: u8,
    pub hour: u8, pub minute: u8, pub second: u8,
}

impl CivilTime {
    pub const Y2000: Self;                       // 2000-01-01 00:00:00
    pub const fn new(seconds: u64) -> Option<Self>; // up to 9999-12-31 23:59:59
    pub const fn seconds(self) -> u64;
    pub fn civil(self) -> Civil;
    pub fn from_civil(date: &Civil) -> Option<Self>; // the weekday is ignored
}
```

- Q1. **It is what a clock on the wall shows, as one number.** A console's
  calendar has no zone: people set it to their wall. So one number is enough, and
  a movie does not tell where its author lives.
  *Rejected:* UTC with a zone beside it. Each chip would add the two, and one
  would forget. The Neo Geo did.
- Q2. **A guest that asks for UTC or a zone** (an operating system may) gets civil
  time as UTC with a zone of zero, or the zone that the guest itself stores.
- Q3. **It starts on a whole second.** Tick 0 is the beginning of the second. The
  part below a second lives in the chip, in ticks of the machine's domain, and is
  saved there. The record has none.
  *Rejected:* a fraction in the record. A new clock has no use for the host's
  fraction, and a kept clock brings its own phase from its battery data.
- Q4. **The calendar rules stay in the chip.** Two-digit years, leap rules, the
  range, a weekday that counts on its own, 12 hours: the chip or its family turns
  a `Civil` into registers. A chip with two digits takes the year modulo 100. One
  that cannot hold the year takes the nearest date that it can, and its header
  says so.
- Q5. The module is in `top-time` because chips, families, machines and sessions
  may all name that crate without a new edge in the lint. It is arithmetic; it
  reads no clock. Chips keep their own register types.

## 3. Decision: the start record

```rust
// top-host-api, module `clock`
/// One reading of the host, taken by the frontend.
pub struct HostInstant { pub utc: u64, pub offset_seconds: i32 }

pub enum ClockSource { Host = 1, Fixed = 2, Entered = 3 }

pub struct ClockStart {
    pub source: ClockSource,
    pub now: CivilTime,
    /// One row for each clock that had saved data, by the role of its medium.
    /// Sorted by role, no role twice.
    pub away: Vec<(String, u64)>,
}

pub enum ClockNotice { HostWentBack, NoStamp }

/// The only reader of a stamp and of a host instant.
pub fn resolve(
    choice: ClockChoice,                // Host(HostInstant), Fixed(..), Entered(..)
    kept: &[(&str, Option<u64>)],       // role, stamp
) -> Result<(ClockStart, Vec<(String, ClockNotice)>), RoleTwice>;
```

- S1. **The issue asks for four origins; two of them are not origins.** "Kept with
  the save" is a property of one clock: it has an `away` row. "Sealed by a movie"
  is how the record arrives: the source inside stays what it was. If playback
  changed `Entered` to `Sealed`, a claim could no longer refuse it.
- S2. **What a machine receives** is `now` and, for each clock, its battery bytes
  with a number of seconds. A machine crate does not know `ClockStart`; it takes a
  `CivilTime` and a `u64` in its launch parameters. It never sees a stamp, a UTC
  value or the source.
  *Note, 2026-12-24 (with step 2):* the seconds are an `Option<u64>`. `Some` means
  "go on from your saved registers by this much". `None` means "take `now`": for a
  clock without saved data, and for a saved one under `Fixed` or `Entered`. An `away`
  of 0 alone could not tell a machine to replace the date.
- S3. **What a clock does at power-on:**

  | Clock | `Host` | `Fixed` or `Entered` |
  | --- | --- | --- |
  | No saved data | `now`, or as shipped (S4) | `now` |
  | Saved data | its own registers, advanced by `away` | its other registers, with the date replaced by `now`; `away` is 0 |
  | A counter without a date (MBC3) | the same as above | its saved value, `away` 0 |
  | No clock chip (Zeebo) | `now` as the base of the call | the same |

  *Note, 2026-12-25 (with step 7):* of the Game Boy's clocks only TAMA5 has a date.
  HuC3 counts days and minutes, so it is a counter like MBC3.

- S4. **As shipped or set?** A clock without saved data starts as shipped if the
  machine's own software asks for the date, or if a game keeps its own offset.
  Otherwise it starts at `now`. The family's ADR says which. The five families keep
  what §1.2 shows.
- S5. **The advance over `away` belongs to the chip**: a stopped clock stands
  still, an alarm may match. It must not take one step per second: at most one per
  day. Ten years are 315 million seconds. Where a chip gives an interrupt for a
  match while it was off, the result must be that of counting.
- S6. **It is not identity.** The start record, the source and the seconds away
  enter no machine identity, fingerprint or key. A state holds the running clock
  itself: registers and phase, or the base of a machine without a chip. Loading a
  state gives the clock of the state.
- S7. **One instant for one start.** The frontend reads the host once. All clocks
  of a machine use that instant, also when loading takes seconds.
- S8. `Entered` is a one-time act: "start with this date". The date is saved like
  one that was set in the firmware, and the next start goes on from it. `Fixed` is
  a setting: the same date each time.
- S9. `Fixed` **saves nothing of the clock.** The clock part of the save stays as
  it was before the session, with its stamp. The GBA does this today. So a player
  can try a fixed date and get their own clock back.
  *Note, 2026-12-24 (with step 4):* a format that keeps the clock in one file with
  other data has to write something on the first save. The Neo Geo Pocket writes
  the stamp 0 there, which means "no clock was saved": the next start with `Host`
  takes `now` and keeps the rest of the file. A restore of the factory profile with
  a `Fixed` date does the same.
  *Note, 2026-12-25 (with step 5):* the Neo Geo cabinet does the same. Its stamp was
  0 in every file before this step, because no host gave the session its time.
  *Note, 2026-12-25 (with step 7):* the clock chips of HuC3 and TAMA5 also hold an
  alarm and free cells. A Game Boy save keeps them in the clock part, so with a
  `Fixed` date they stay as they were too.

*Rejected: one counter in the kernel that all chips read.* Chips stop, divide,
halt their registers and get set by the guest, each in its own way. A shared
counter would need an offset for each chip, and that offset would be a second copy
of the chip's registers.

- S10. **`away` is sorted by role and holds no role twice.** `resolve` sorts the
  rows and refuses a double. The text of a role is that of ADR-0070 M1: the key of
  the medium's declaration, for a unit with `@` and its path. One function beside
  that declaration makes it, for `durable` rows and for this list. This record does
  not define the text again and no code here builds one, so the two cannot differ.
- S11. **Headless programs and tests start with `Fixed`.** `top-run`, `top-bench`
  and every test harness use it unless a flag asks for the host. Otherwise two runs
  of one bench row would differ by the date.
- S12. **A stored witness of the clock.** *Added 2026-12-25, for the Dreamcast.* Some
  firmware keeps its own copy of the date and judges the clock by it: if the two
  disagree, it takes the battery for dead and asks for the date. The machine brings
  that copy up to date at power-on.
  - It runs once, at power-on, from the start record. A soft reset and a loaded state
    never run it. A power cycle inside a session (A2) is a power-on: it runs again,
    with the date that the clock kept and never the host's time. A movie replays it
    the same way, because that date comes from the clock, which is in the record.
  - Its only input is the date the clock itself starts at. That may differ from `now`,
    because a kept clock may be set to another date than the player's wall. No host
    time enters, so a movie replays it.
  - It changes the witness field and the check value that covers it, and nothing else
    in the stored unit. The family names both in its declaration of the unit. The
    kernel offers the hook and knows no formats.
  - The unit is changed in memory for the session. Whether the change reaches the file
    follows the ordinary write rule of ADR-0070 for that unit. There is no special
    path, for any of the three sources. If a `Fixed` session does write the unit, the
    copy need not be put back, because each start brings it up to date again.
  - A clock that the guest left stopped or invalid is left as it is, and so is its
    copy. The firmware then asks for the date, as the console does.
  - A family uses this only with a cited reason that its firmware judges the clock by
    that copy. The Dreamcast is the first user.

## 4. Decision: going on

- A1. **Only emulated time.** Fast-forward makes a clock run fast and a pause stops
  it. Nothing corrects it while the machine runs. A soft reset does not touch it.
- A2. **A power cycle inside a session** keeps the clocks that have a battery at
  their present value, with `away` 0. A machine without a clock chip gets `now`
  plus the emulated seconds since its first tick 0. The host is not read again, so
  a movie can hold a power cycle.
- A3. **Catch-up happens in two places: the start, and the insertion of a unit.**
  At the start the seconds away are computed once, stand in the record, are shown
  in the session's information and are in the movie. A unit with a clock that comes
  in while the machine runs was away too: the event `Insert` of ADR-0070 §2.4 (wire
  tag 46) has a field `away: u64`. The host side computes it with the same `resolve`
  before it sends the event, and it is recorded with the event. Its layout is
  ADR-0070's. In a session that started with `Fixed` or `Entered` it is 0 and the
  unit keeps its own date; a unit without saved clock data starts as shipped.
  Loading a state, resuming a pause, waking the host and releasing a bench seat add
  nothing.
- A4. **The host's clock went back** (the stamp is later than now): `away` is 0,
  the clock keeps its value, and the player gets one notice.
- A5. **The explicit change** is one event:

```rust
/// Wire tag 45: path, act, value.
HostEventKind::Clock { path: DevicePath, act: ClockAct }

pub enum ClockAct {
    /// Tag 1. Set the date. The other registers stay.
    Set(CivilTime),
    /// Tag 2. As if this many seconds had passed with the power off.
    Advance(u64),
}
```

- A6. It is admitted exactly where `Device` and `Keys` are: at the cut, by a
  session that has a clock at that path, and recorded when accepted. A live event
  is refused during playback; the log's own is applied. A session without a clock
  there answers `Unsupported`. A counter without a date answers `Unsupported` to
  `Set`.
- A7. `path` is the console for a clock in the console or its cartridge, and the
  device's own path for a clock in a memory unit. In a fused link session it is the
  port number of that console, as for other events (ADR-0042 §2.4, `ports`).
  Two clocks can answer to one path, one in the console and one in the cartridge.
  `Set` and `Advance` go to every clock under that path that is not a device at a
  deeper path.
- A8. The desktop builds three commands from it: *Set the clock to now*, *Set the
  clock…* and *Advance the clock…*. The last one is useful with a counter that has
  no date.

| Where | `Set` | `Advance` |
| --- | --- | --- |
| Bench, one seat | allowed, logged for that seat | allowed |
| Bench with "same clock" (B2) | goes to every seat at one boundary; refused if a seat is held | the same |
| Netplay, not ranked | allowed as a confirmed input of both peers | allowed |
| `Hardcore`, `Ranked` | refused | refused |
| `Verify` | only from the sealed log | only from the sealed log |

*Note, 2026-12-25 (with step 9):*

- The netplay sessions (GBA, linked GBA and SNES) exchange inputs of the console
  only. The event is not part of them until they carry host events, so the netplay
  row holds from then on.
- The second begins at the cut of a `Set`. The Satellaview receiver is the
  exception: it counts from power-on, so it keeps its place inside the second, up to
  one second off. It shows no date when its count no longer fits the calendar.
- The sessions of the GBA own their playback and refuse a live event during it. In
  the other families the host drives the replay, so the host must not send live
  events then; a claim refuses them in the session, as it does for pads.
- A new `Set` during play starts the base of K3 again, so the stamp is the host's
  time at the change. An `Advance` leaves the base and the next stamp alone.

## 5. Decision: the save, and the line to ADR-0070

ADR-0070 owns **where** clock data is kept: a second part of the medium whose
battery it shares, or a medium of its own. It captures and writes the part, and
treats it as opaque bytes. This record owns **what** the bytes mean.

- K1. **The guest's setting lives in the chip.** When the guest sets the clock it
  writes registers. The chip's battery data holds them, with the phase where the
  format has one. The difference to the host's time is never stored: it follows
  from the registers and the stamp.
- K2. **The stamp** is a UTC time in seconds, host data of the save. It is

  ```text
  stamp = min(host now, host time at the base + emulated seconds since the base)
  ```

  The reason: with the plain time of the write, a game that was paused, slow or
  held for two hours would start two hours late from then on; this way the next
  start adds them. The `min` protects against fast-forward: without it the stamp
  would lie in the future, and another emulator that reads the same file could
  turn the clock back.
- K3. **The base** is a pair (host time, cut) at which the guest's clock and the
  host's are taken to run side by side. It is set at the start, and for a unit that
  comes in later at its insertion. It is set again
  when a state of another session is loaded, when the guest writes the date, and
  after `Clock::Set`. `Advance` does not move it.
  *Why the guest's write counts:* a player pauses for two hours and then sets the
  right time in the game. With the old base the next start would add two hours that
  they already corrected. The session sees the write through the **date-write
  counter** that the chip keeps in its state. It counts guest writes that load the
  time or date counters, and nothing else. ADR-0070 C4 uses the same word for the
  same counter.
- K4. **When it is written.** A clock that only ticks does not make a medium dirty.
  A step of the date-write counter does. So does a changed value in a control or
  alarm cell: ADR-0070 finds that by comparing the cells that do not tick, not by
  the counter. So a game that writes the same control register in every field
  neither moves the base nor writes the file each time. The part is also written
  with the next real write, when a unit is taken out, and at close.
- K5. **The encoder may answer "keep the part as it was"** (S9). In a file where
  the clock's registers lie among other data, such as an M48T08 image, the family's
  codec puts the old cells back.
- K6. **A file without a stamp** (a raw image from elsewhere) opens with the
  guest's date, `away` 0 and the notice `NoStamp`. *Set the clock to now* is there
  for the player.
- K7. **Sealed runs.** For playback, a netplay peer and a bench that rebuilds a
  recorded start, this side ignores the stamp: `resolve` is not called, and `away`
  comes from the record, for a unit that comes in later from its `Insert` in the
  log. ADR-0070's side hands over the recorded bytes unchanged
  and gives that session no right to write.

## 6. Decision: movies, bench, netplay and claims

- M1. **Two keys in the `boot` list** of the manifest's console (ADR-0042 §2.4):

  | Key | Value |
  | --- | --- |
  | `clock.start` | source: `u8`, then civil seconds: `u64`, big-endian |
  | `clock.away.<role>` | seconds: `u64`, big-endian; `<role>` is S10's text for the medium that the clock belongs to. A clock part beside its memory has no `durable` row of its own (ADR-0070 M2) |

  They bind like the rest of `boot`. The player starts from them and does not read
  the host. A console without a clock writes neither.
- M2. **A seat digest names what a state cannot carry or check by itself; what the
  state carries (running clocks, working images) or checks at a load stays out.** So
  the `options` digest leaves out the keys that begin with
  `clock.` and the rows of the clock option. That digest is in the bench identity
  and a bench file loads only on an equal one. With the date inside, a bench file of
  two GBA games would never load on another day. A movie still compares the keys one
  by one, so it loses no check.
  *Note, 2026-12-25 (with step 8):* `ClockStart::to_boot` and `from_boot` write and
  read the keys of M1, and `is_start_key` names what M2 leaves out: `clock.*`, an
  option `<slug>.rtc` or `<slug>.rtc_*`, and the older `neogeo_rtc`. No family with a
  manifest had one of these rows, so no digest changes. The report of the Neo Geo
  Pocket also holds the date inside `ngp.boot_record`; it leaves that row when the
  family gets its manifest. The names that the desktop gives a machine without a
  manifest follow with step 10.
  *Note, 2026-12-31 (with the movies of the Neo Geo Pocket):* `ngp.boot_record` and
  `ngp.flash_record` are out of the report. The start is in the keys `ngp.rtc`,
  `ngp.rtc_backup` and `clock.*` of the manifest, and the save is in its images.
- B1. **The bench reads the host once** for all seats, when it is built. Two copies
  of one game with one save then start with equal clocks. Two games with their own
  saves start with the clocks that their players left in them.
- B2. **"Same clock"** is an option of the bench: every seat starts at one `Fixed`
  or `Entered` date, and `Clock` events go to all. It is off by default, since it
  sets kept clocks aside. A player who wants two different dates gives each seat its
  own. Each seat's record is in its own row, so a replay needs no bench rule.
- B3. **A held seat's clock stands still**, as its machine does. Releasing it adds
  nothing. Locking two running games together loads their states, so their clocks go
  on from there.
- N1. **Netplay.** The host peer resolves once and sends the record with the bytes
  of the saves. Each peer starts from them. A linked session does the same with one
  `now` and an `away` for each console.
- I1. **The report** lists the source as a configuration row: the family's clock
  option, or `clock.start` where it has none, with the value `host`, `fixed` or
  `entered`. The seconds away are a fact of the start and not an option.
- I2. **Claims.** `Host`, with any `away`, and `Fixed` are admitted. `Entered` is
  refused by `Hardcore` and `Ranked` and admitted and recorded by `Verify`. This is
  the rule for a typed seed (ADR-0005 §10.3) and the Neo Geo's rule today. It is one
  line in the one function that reads the entries (ADR-0042 §2.4). The Game Boy
  refuses a claim today when the clock got any start value; it gets this rule.

## 7. The five families

### 7.1 No clock jumps

A start with saved data uses the difference of two UTC values and the guest's own
registers. No zone takes part, so a change of zone or of summer time never moves a
kept clock, and neither does this adoption.

Only a **new** Neo Geo cabinet changes: it starts at local time and no longer at
UTC. An existing cabinet that was once set from UTC keeps its difference. The
desktop does not correct it unasked, because it cannot tell that difference from
one that an operator set. *Set the clock to now* repairs it. So the desktop needs
no message at adoption.

The libretro library has no source of a local zone without a new dependency. It
passes an offset of 0 and stays at UTC for new clocks. Its documentation says so.

### 7.2 What changes

| Family | Files | Player sees | Machine identity | Removed |
| --- | --- | --- | --- | --- |
| GBA | `.rtc` unchanged | nothing | none | `GbaClockStart`, `rtc_seed`, two calendar functions; `RtcSeed` stays as the chip's register type |
| Neo Geo Pocket | profile unchanged | a fixed date no longer overwrites the clock | none (since #2279) | `RtcChoice` |
| Neo Geo | cabinet unchanged | the same; a new cabinet has local time; states load in later sessions | the policy byte becomes the constant 2, `Retained` | `RtcChoice`, `RtcPolicy`, `NeoGeoRtcOrigin`; `RtcSeed` stays inside until the movie moves |
| SNES | battery file unchanged | gets the option host or fixed; states load in later sessions | the clock part becomes the constant `FactoryCold` | the host half of `RtcBootPolicy` |
| Game Boy, Super Game Boy | footer unchanged | gets the option host or fixed; claims with a clock cartridge | none; the header of a state keeps its layout | `RtcInputs` as a second record |

- **Why constants and not a new identity.** A state from a session with a kept
  cabinet has the byte 2 today, and a SNES state from a first session has
  `FactoryCold`. With those constants they load after the change. No epoch changes.
  Each constant leaves the identity the next time that family's epoch changes for
  another reason.
- **What is lost:** Neo Geo states from a first session (byte 1) and from sessions
  with a fixed date (byte 0). The first kind is refused in every later session
  today. The second kind loads today in another session with a fixed date, and will
  not any more. Step 5 names this in its release note. A SNES state from a session
  with a kept clock is refused today unless the seconds away are the same.
- The Satellaview receiver takes a time of its own (`BsxClockSeed`, UTC seconds,
  also in the fingerprint). It moves with the SNES step: it takes `now`, and leaves
  the fingerprint the same way, with the constant that its default start has today.
  *Note, 2026-12-25 (with step 6):* the date was in the identity alone, so a state
  could not tell a machine with another start what time it is. The state now holds it
  as a small memory block of its own, which only a machine with the receiver has. No
  frontend starts such a machine yet, so there are no older states to keep.
- *Note, 2026-12-25 (with step 6):* two netplay peers whose cartridge clocks start
  differently were refused by the fingerprint. The peer identity of the SNES now
  names the start of the clock, until N1 sends the record.
- The option keys `gba.rtc`, `ngp.rtc` and `neogeo_rtc` stay, with the values `host`
  and `fixed` and each family's own fixed date. A family without one gets
  `<slug>.rtc` and `CivilTime::Y2000`. (`gba.clock` says whether the cartridge has a
  clock, so that name is not free.)

### 7.3 The two Game Boy events

`GbRtcStart` (tag 24) and `GbRtcAdvance` (tag 25) **retire**. No session accepts
them as live input today. Code builds them only for the start list of `GbMovie`
(`crates/top-session/src/gb/movie.rs:92`), which has no byte format of its own.
*Note, 2026-12-25 (with step 7):* no code builds them any more. `GbMovie` holds the
start record.

- The start list becomes the start record and later M1's keys. A change during play
  is tag 45.
- The two tags keep decoding, so that no log becomes unreadable, and a session
  answers `Unsupported` as it does now. They are never sent and never reused.

*Rejected: wrap them.* They carry a Unix stamp into the event stream, which §3
keeps out of a machine, and they name a seat instead of a path.

## 8. The desktop

The choice between host time and a fixed date says how a clock **starts**, so it
acts at the next start. The page says "from the next start" and offers no restart.
What a player wants at once is a change of the running clock, and the three commands
of A8 do that live, on every system with a clock, without a restart. A console whose
clock hangs on its firmware's own settings page is set there as well; both write the
same registers. The information page of a session shows the source of the date, the
seconds away at the start and the present date of the guest.

The option row (`<slug>.rtc`), its fixed date and the three commands come from **a
declaration** and not from desktop code for each family. No desktop file names a
family for the clock. The runtime's family file answers it, beside `ports()`:

```rust
// FamilyRuntime (ADR-0065 step 4a)
fn clocks(&self) -> &'static [ClockDecl] { &[] }

// top-host-api, module `clock`
pub struct ClockDecl {
    pub path: DevicePath,
    /// The key of the medium that the clock's data belongs to (ADR-0070).
    pub role: &'static str,
    pub kind: ClockKind,
}
pub enum ClockKind {
    /// It has a date. `fixed` is where the option "fixed" starts it.
    Date { fixed: CivilTime },
    /// It counts and has no date (MBC3): no `Set`.
    Counter,
}
```

There is one row per clock. The slug is that of `FamilyDecl::key`. The row is not in
`FamilyDecl` itself, because that crate may depend on no workspace crate and the row
holds a `DevicePath` and a `CivilTime`. ADR-0070's list of media is on the same
trait, and the role ties a medium's clock part to its clock row.

The trait method is the contract. Five systems have a clock and no row in the
runtime's list of families yet: Game Boy, Game Boy Advance, SNES, Neo Geo and Neo Geo
Pocket. A private table beside that list answers for them, with clocks only, and a
test fails when a family is in both. The table ends with step 10 of ADR-0065. The
desktop asks one function, which looks at the trait first.

A row says which clocks a system **can** have. The running session says what it
**has**: one reading for each clock, with its path, how it started (the source, the
seconds away and the notice of `resolve`) and its present date or count. A Game Boy
cartridge can have a date or a counter, so the reading decides whether the date can
be set.

*Note, 2026-12-25 (with step 10):*

- `family::clock_start_option` builds the row from the declaration, and
  `family::fixed_clock` gives a launch its date. The text of the row is in the
  catalogue once, for every key that `is_start_key` knows.
- The page is a window over the running game, *Clock* in the Game menu. It is there
  when the running machine has a clock, not when its system can have one.
- A desk for linked Game Boy or Game Boy Advance consoles starts them with the
  option of each cartridge, and all of them take one reading of the host. It has no
  such window yet, although its session gives the readings.

*Note, 2026-12-25 (with step 11):* "Same clock" is a button beside the pictures
while two games share one timeline, and is there when both have a clock that shows a
date. The bench starts from machines that already run, so the option acts when the
player turns it on: it sets every such clock to one reading of the host, which is
the `Entered` date of B2 given as one `Clock` event per seat. As in the Clock
window, that is the clock the save keeps. From then on a change made for one game
goes to all, also to a clock that only counts. A load and a rewind treat these
events like any other input. If one clock refuses what another has taken, the option
ends and the player is told. The option lasts as long as the bench and is not kept.

## 9. Order of work

"Turn" means that the step touches shared desktop, runtime or movie files and asks
the guardian first.

| # | Content | Touches | Turn | Proof |
| --- | --- | --- | --- | --- |
| 1 | `civil`, and `clock` with `ClockStart`, `resolve`, the base of K3 and `ClockDecl` | `top-time`, `top-host-api` | no | every day from 1970 to 2199 goes there and back; `civil` agrees with the four present copies on fixed dates; tables for `resolve`: kept, new, no stamp, host went back, fixed, entered, unsorted roles, a role twice; K2 with pause, fast-forward, rewind and guest write |
| 2 | CD-i, the first customer: launch takes `CivilTime` and the seconds away; the chip gets an advance that is not one step per second | `top-m48t08`, `top-machine-cdi`; placed with the CD-i thread | no | advance equals counting over month, year and leap ends; a stopped clock stands; two host dates with one record give one state hash |
| 3 | **GBA, the first of the five** | `top-session/src/gba`, `top-runtime/src/launch/gba*`, `apps/top-app/src/launch/gba.rs` | yes, small | the present file tests unchanged; the same file, time and zone give the same registers as before, except for K2's stamp after a pause |
| 4 | Neo Geo Pocket | its session, runtime and launch files | yes, small | the same; a session with a fixed date leaves the clock part of the profile byte-equal |
| 5 | Neo Geo, with the libretro launch | the same, and `top-core/src/neogeo` | yes, small | a state of a first session loads in a second one; a recorded state from before with the byte 2 still loads; a kept cabinet does not move by the zone |
| 6 | SNES and the Satellaview seed | the same, and `top-core/src/snes` | yes, small | a state loads after a start with other seconds away; one from before with `FactoryCold` still loads |
| 7 | Game Boy and Super Game Boy | the same, and the claim rule I2 | yes, small | every footer form imports as before; a claim starts with a kept clock and refuses `Entered` |
| 8 | M1 and M2 | `top-runtime/src/movie.rs`, the function that makes the digests | yes | one movie on two host dates gives equal hashes; a bench file of two clock games loads on another day; `boot` still binds in a movie |
| 9 | The event, **wire tag 45** (assigned to this record, not on main), in the sessions of steps 3 to 7 | `top-host-api/src/wire.rs`, those sessions | no | golden bytes for 45, older rows unchanged; admission as in A6; a recorded change replays |
| 10 | The option row, the commands and the information page of §8, from `clocks()` | `FamilyRuntime`, the family files, desktop, `locales` | yes | each command makes one event; no desktop file names a family for the clock; a settings change offers no restart |
| 11 | "Same clock" on the bench | `top-runtime/src/bench`, desktop | yes | two seats, one date; refused while a seat is held |

- **The GBA is first** because its clock has a file of its own, its option already
  has the wanted meaning, it uses local time, its identity is not touched, and its
  resolve step is one function. It proves the type and nothing else.
- A new family needs step 1 only. WonderSwan, Marty, Saturn, Dreamcast, Pippin and
  Zeebo take their start from it in their own files. The one S-3511A crate (#3992)
  takes a `Civil` and the seconds away, for the GBA and the WonderSwan alike.
- Step 8 waits for no family. A family writes the keys when it writes its manifest.
- A family's own movie format keeps its bytes until ADR-0042 replaces it.
- Files of ADR-0070 are not needed before the session of a new family saves. The
  five families keep their present writers.

## Consequences

- A new clock chip needs three functions: take a date, advance by seconds, count
  date writes. The rest exists.
- **Savestate identity:** no epoch and no chunk layout changes in steps 1 and 8 to
  11. K3's counter of date writes adds a field to the clock chunk of each of the
  five families when it moves, with the usual new chunk version. A family may
  instead use a write counter that it has, as the SNES does.
  *Note, 2026-12-25 (with step 6):* the counter of the SNES also counted ticks and
  writes of settings, so its file was written every second. It keeps its place in the
  state and now counts date writes only. A changed setting makes the clock dirty
  without counting; `HOLD`, which a game sets for each read, does neither.
  *Note, 2026-12-25 (with step 7):* the state of a Game Boy cartridge is part of the
  one chunk of a SNES, for the Super Game Boy, and of the state of four linked
  consoles. A new field would have changed the layout of each state of a SNES. The
  chunk already held the registers with which an MBC3 clock started, and nothing read
  them. The phase of that record is the counter now, for all three clock chips, so no
  layout and no version changes. A count that wraps is harmless, because it is only
  compared.
- **Determinism:** the host's time ends in one function outside the machine. The
  start is data.
- **Speed:** none. The chips count as they do today.
- **Cost:** a player who always runs fast-forward has a clock that is ahead for
  good, as today.
- **Cost:** after a pause the guest's clock is late until the next start. A3 forbids
  a silent correction, and the command is one click.
- **Cost:** a clock that was wrong by a zone stays wrong until the player acts.

## Alternatives considered

| Rejected | Reason |
| --- | --- |
| Let the clock follow the host while playing | A movie, a rewind and a peer would each see another time |
| Record host time as an event every second | Same picture as emulated time, a growing log, and a jump after each pause |
| Catch up when a state is loaded | A state from last month would run a month of events unasked. The player has `Advance` |
| Store "guest minus host" as an offset | A second copy of the registers, wrong as soon as the guest writes one field or stops the clock |
| Seconds since 2000 | Four of the five families and all their files count from 1970. The guest epochs (1904, 1950, 1980, 2000) differ anyway |
| Ticks of the machine's domain as the quantity | The same date would be another number on each machine, and useless on a bench |
| A trait for clock chips | Nothing is generic over clock chips. Three functions by convention do it |
| A new library crate for the calendar | One module of arithmetic; every user already has `top-time` |
| Apply the setting to a running game | The setting says how to start. The event says what to change, and a movie can hold it |
| Refuse to save after `Entered` | It is the same act as setting the clock in the firmware |

No other emulator was read for this text.

## Acceptance tests

1. One movie from power-on, played on hosts with different dates and zones, gives
   the recorded hashes, for each family with a clock.
2. For each of the five families, a save written by today's build opens with the
   same guest date as in today's build, at the same host time, in the zones UTC−8,
   UTC and UTC+9.
3. A state saved in a first session loads in a second one, for each family.
4. Pause for two hours, close, open: the guest's date agrees with the host's
   difference from before. The same with fast-forward: the clock never goes back.
5. A guest that sets its clock keeps the setting over a restart and over a crash
   after the next confirmed write.
6. A session with a fixed date leaves the player's clock data byte-equal.
7. No crate of the core layer names `HostInstant` or a stamp. The existing lint on
   dependencies already keeps `top-host-api` out of them.
8. `Hardcore` starts with a kept clock and refuses `Entered` and tag 45.
9. `top-run` and `top-bench` give equal results for one row on two host dates when
   no flag asks for the host.
10. A unit with a clock that is put in during play goes on by the seconds it was
    away, and the recorded log gives the same date on another day.

## Unverified and open questions

| # | Question | Who settles it |
| --- | --- | --- |
| O1 | Do the state files of the Neo Geo and SNES fail as §1.1 reads? | steps 5 and 6, with a test written before the change |
| O2 | How does another emulator treat a stamp in the future? K2 avoids the case and does not depend on it | nobody needs to |
| O3 | Which machine's software asks for the date itself (S4), and which years does it accept? A firmware of 1994 may refuse 2026 | each family, in its ADR or its chip's header |
| O4 | Does each Dreamcast memory unit have a clock? *Settled 2026-12-24: yes. Each unit reports a clock function, and its date is set and read per port and unit (year in 16 bits, month, day, hour, minute, second, weekday from Monday = 0, in whole seconds). Source: KallistiOS, `kernel/arch/dreamcast/include/dc/maple/vmu.h` and `hardware/maple/vmu.c`. So A3, A7 and K7 apply to each unit. Not known: its date with an empty battery, and its crystal* | the Dreamcast family |
| O5 | The seconds away change the guest's alarms: is the wake of a powered-off machine modelled? | the Neo Geo Pocket has [U-1333](../unknowns/U-1333-ngp-rtc-crystal-and-off-domain.md); no other family needs it now |
| O6 | The `media` digest of a seat has the hashes of its saves | assigned to ADR-0070 by M2's principle: the `sha256` of a durable image leaves that digest |

No new hardware unknown was found that needs a number.
