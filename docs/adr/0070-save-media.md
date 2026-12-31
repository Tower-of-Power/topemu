<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0070 — Save media: what a machine keeps, whose it is, and where it is written

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3287, epic #3062; [ADR-0003](0003-state-v2.md) §2.3 and §10
  (`Durable`, `MediaBacked`, confirmed images),
  [ADR-0005](0005-presentation-enhancement-integrity.md) §8.2 (content is never
  written), [ADR-0040](0040-multi-machine-bench.md) (seats),
  [ADR-0041](0041-pluggable-connections-mega-drive.md) §2.5,
  [ADR-0042](0042-movie-container.md) §2.4 and §2.10,
  [ADR-0064](0064-family-declaration.md) §2.3 and §2.5,
  [ADR-0065](0065-controls-pointers-and-vibration.md) §1 and §7,
  [ADR-0066](0066-content-identity-and-media-list.md) §2.7, §2.9 and §2.13; the
  gaps dc G9, gamecom 2, ngage 4, psx KG7, wswan 4, marty 3 and 4 in
  `docs/research/<system>/plan.md`
- Amends: ADR-0064 §2.5 (the save functions of `FamilyRuntime` and
  `FamilyStart`), ADR-0066 §2.13 F6 (the event for a change of floppy, §2.4
  here), ADR-0042 §2.4 (the seat's `media` digest and `options` digest, §2.11
  here), decision D11 and gap KG7 of the
  [PlayStation plan](../research/psx/plan.md) (a card is imported, §2.6 here)
- Neighbours, not decided here: ADR-0069 (session clock, #3393), ADR-0071 (size
  of states, #3388), firmware (#3401), desktop pages, formats of single cards

Code was read at `efc2d0daf`. Nothing here was compiled or run: every signature
and size is **UNVERIFIED** until its step lands.

## 0. Decision in brief

1. **A save medium is a writable memory that outlives the power switch.** Each
   has exactly one owner: the **console**, a piece of **content**, or a **unit**
   the player plugs in. The owner decides the file. Nothing else does.
2. **The family declares its media in one list.** The kernel has one writer and
   one pair of calls for all of them, and no enum of stores.
3. **A memory card is an object with an identity of its own.** Its contents
   change with every save, so a hash of them cannot name it. The state names the
   card in each slot, and a state made with another card is refused.
4. **What the user supplied is never written.** A card image is copied in
   (import). A medium that is also content, such as a floppy, keeps its writes in
   a file of their own, named by the medium's digest.
5. **One physical object is in one machine.** A second machine on the bench gets
   its own copy of the console and of the game's memory, never the same card.
6. **No existing save file changes its name or its format.**

## 1. Context

### 1.1 The scenario that fails

*The WonderSwan is about to get its session. It has an EEPROM in the console,
shared by all games of one model, and a cartridge that may have battery RAM or
an EEPROM, a clock, and a flash memory. `SaveStoreId`
(`crates/top-session/src/persistence.rs:146`) offers `Cartridge` and `CdBram`.
The driver has room for a main file and two more (`AuxiliaryPaths`,
`crates/top-runtime/src/driver.rs:76`), and each further store is a variant of
`AuxiliarySave`, a variant of `SaveSource`, two methods of `RuntimeSession` and
two arms of the driver. The Dreamcast then needs a flash and up to eight memory
units, which come and go while it runs.*

### 1.2 What is on main

| Piece | What it does |
| --- | --- |
| `SaveRam`, `persistence.rs:55` | Compares a confirmed image with the persisted one by page. Offers one batch at a time. The base moves only after the disk confirms |
| `SaveSource`, `crates/top-runtime/src/io_worker.rs:21` | Eight ways to open a file, one per idea of a family |
| `AuxiliarySave`, `driver.rs:54` | Ten kinds of second file |
| `RuntimeSession` | Twelve pairs of `…_write` and `acknowledge_…` |
| `crates/top-ngp/src/persist/` | Console profile and cartridge flash as one transaction, two generations, a manifest: 2,608 lines |
| `crates/top-session/src/neogeo_persist/` | The same protocol again for cabinet, cards and cartridge RAM: 2,320 lines |
| `bram_backup.rs` | A copy before a restored state replaces the Mega CD file; the last ten are kept |

Four questions have several answers today:

| Question | Answers on main |
| --- | --- |
| Two writers of one file | Nothing, the last one wins (`Regular`); refused at start (Atari 7800, RAM cartridges); found at the write by a generation (PC Engine, Jaguar, PC-FX, Neo Geo CD); found by a manifest (Neo Geo, Neo Geo Pocket) |
| A state is loaded that holds other save data | The file takes it (Mega Drive, Master System); it takes it after a backup (Mega CD); the file is left alone and the session is **detached** (all the others I read, and the Virtual Boy in #3988) |
| A second machine with the same cartridge | Its own file, seeded from the first (`-link-b`, `-link-2`); on the bench, nothing |
| Whose memory is it | The console: PC Engine, Neo Geo CD, 3DO, PC-FX, Neo Geo Pocket, SaveKey, Mega CD. The cartridge: most. A card: only Neo Geo |

The detach answer, the seeded copy and the confirmed image are good, and this
document makes them the rule. It adds what is missing: a list, cards, writes over
an image, and a generated memory.

## 2. Decision

### 2.1 Terms

- **Save medium**: a writable memory that keeps its bytes without power, as one
  physical part: a battery RAM, an EEPROM, a flash, a card, the writes to a
  floppy.
- **Clock part**: the second part of a medium whose battery also runs a clock.
- **Unit**: a save medium the player plugs in and pulls out.
- **Base**: an image the user supplied and the machine writes over.
- **Working image**: the bytes in the running machine. **Confirmed image**: the
  bytes at the last confirmed cut (ADR-0003 §10). **Persisted image**: the bytes
  the disk has confirmed.

Firmware is not a save medium. A memory that starts from generated bytes and is
then written, such as the Dreamcast's flash, is one.

### 2.2 The declaration

```rust
// top-host-api, beside DeviceControls: no family, no file and no clock in it.
pub struct SaveDecl {
    /// Permanent: file names, states of units and movies hold it. a-z 0-9 '-'.
    pub key: &'static str,          // "flash", "eeprom", "cartridge", "card"
    pub label: &'static str,
    pub owner: SaveOwner,
    pub size: SaveSize,
    pub form: SaveForm,
    pub clock: ClockPart,           // §2.8
    pub extension: &'static str,    // of the memory file: "sav", "eep", "card"
    pub first: FirstImage,
}
pub enum SaveOwner { Console, Content { role: &'static str }, Unit }
pub enum SaveSize {
    Fixed(u32),
    /// The content says: header, board or table. No memory gives no medium.
    ByContent { most: u32 },
    /// A body with a length of its own, up to this many bytes.
    UpTo(u32),
}
pub enum SaveForm {
    /// The bytes of the part, as other programs write them.
    Raw,
    /// Writes over a base, in units of this many bytes (§2.6).
    Sectors(u32),
    /// Writes over a base, or a set of files, in the family's canonical bytes.
    Family,
}
pub enum FirstImage { Fill(u8), Generated }
pub enum ClockPart {
    None,
    /// In a file of its own beside the memory. For new families.
    Beside,
    /// Among the bytes of the memory file. Only the family's codec finds it.
    Inside,
}
```

The list, and what needs code, are functions of `FamilyRuntime` (ADR-0064 §2.5).
Each has a default, so a family without saves writes none of them:

```rust
/// The save media the family's machines can have. The saves page reads it while
/// no machine runs, as the controls page reads `ports()`.
fn saves(&self) -> &'static [SaveDecl] { &[] }
/// Which physical console these settings describe: "swan", "eu-pal".
fn console(&self, _config: &Config, _key: &str) -> &'static str { "" }
/// The first image of a medium. A pure function. The default is the image of
/// `Fill`; a family with a `Generated` medium writes its own.
fn first_image(&self, decl: &SaveDecl, console: &str, config: &Config) -> Vec<u8>;
/// The file of another program as an image of `decl`. The default refuses.
fn import(&self, decl: &SaveDecl, file: &[u8]) -> Result<Vec<u8>, SaveRefusal>;
/// An image as a file for other programs. The default is the image itself.
fn export(&self, decl: &SaveDecl, image: &[u8]) -> Vec<u8>;
```

`FamilyStart::spawn` takes `save: Option<SaveFolder>` instead of
`Option<PathBuf>`; `None` is a start without files (§2.10). The start answers which
media it has:

```rust
// FamilyStart
fn saves(&self) -> Vec<SaveId>;

/// One medium of one start.
pub struct SaveId {
    pub console: u8,        // 0; a later console of a fused link session
    pub decl: u8,           // index in the family's list
    pub at: DevicePath,     // the socket of a unit; CONSOLE for the rest
}
```

- **S1. One row is one physical part.** A cartridge with RAM and a separate
  EEPROM has two rows. A second cartridge slot is a second row with the role
  `cartridge.2`, because ADR-0066 I7 names slots so. A list index is safe in
  `SaveId`, which lives as long as a session; the **key** is what gets stored.
- **S2. The owner is decided by the hardware, not by convenience.** The test:
  *pull the cartridge and put it in another console. Do the bytes go along?* Then
  it is content. *Sell the console with nothing in it. Do they go along?* Then it
  is the console. *Can you put it in your pocket alone?* Then it is a unit.
- **S3.** The list is static and says what can exist. The start resolves it: a
  cartridge without a battery gives no medium, and no file.
- **S4.** One shared test function, `check_saves`, runs over every family's list, as
  `check_ports` does for controls: unique keys, the allowed characters, and at most
  one row for each role whose file name has no key (§2.3).

*Rejected:* a third and fourth variant of `SaveStoreId`. It fixes the WonderSwan
and leaves the same work for the next six families. *Rejected:* the machine crate
declares its media. A page that lists saves is open while no machine exists, and
the machine must not know files. *Rejected:* a field of `FamilyDecl`. That type is
in `top-families`, which depends on no crate of the workspace.

### 2.3 The three owners and their files

All files are in the folder of saves. `<slug>` is the family's short word, `<K>`
the declaration's key, `<x>` the extension.

| Owner | Name | One per |
| --- | --- | --- |
| Console | `<slug>-<K>-<console>.<x>` | physical console, as the family's `console` answers |
| Content, the first row of a role, raw | `<slug>-<64 hex>.<x>` | medium, by the digest of ADR-0066 |
| Content, further rows | `<slug>-<64 hex>-<K>.<x>` | the same |
| Content, writes over a base | `<slug>-<role>-<64 hex>.topw` | medium. The role is without the number of a second place, as in ADR-0066 F5 |
| Unit | `<slug>-<K>-<32 hex>.<x>` | unit, by its id (§2.4) |
| Clock part of any of them | the same stem, `.rtc` | medium |

- **N1. The console key holds only what makes another physical console**: the
  model, and the region or standard where that is another machine. Never the
  title, the firmware revision, or an option that the player changes on the same
  console. Neo Geo CD (`ngcd-front-jp`), 3DO and PC Engine already follow this.
- **N2.** A save follows **its** medium, not the entry (ADR-0066 §2.7). The save
  of `cartridge.2` has the digest of the second cartridge, so it is the same file
  when that cartridge is started alone. The number of a place and the key of a
  whole combination are in no file name. The first user is the Mega Drive tower of
  ADR-0041: a modem cartridge or a lock-on cartridge sits in the console, and the
  game with the battery sits on top of it, in the second place.
  *One battery memory* in the second place has the first form of the table and
  needs nothing more; its row has the extension of the first place. *Two in one
  cartridge* need a name for the second: its row in `cartridge.2` takes the `<K>`
  of the same part in `cartridge`, never a key of its own. `check_saves` refuses
  that second row until a family declares it. The step of the tower that needs it
  lifts the refusal, with a test that the game alone and the game on top of
  another cartridge open the same files. A cartridge that is a unit belongs to the
  unit (§2.4), and this rule is not for it.
- **N3.** The name is made by one function in `top-runtime`, next to
  `content_key.rs`, from the declaration and the identity. A family writes no
  file name.
- **N4.** The hexadecimal name of a unit is not for reading. The desktop shows a
  title that the player gives. Titles and the write-protect switch are kept in
  `save-units.toml` in the folder of settings. If that file is lost, the cards
  are still there and are listed by number.

*Rejected:* a folder per game with every medium inside. The console's memory
would be there once per game, which is the error D14 of the WonderSwan plan
names.

### 2.4 Units: cards in sockets

**Where a card sits.** At a `DevicePath`, like any other device.

- **U1.** A slot for cards on the console's own case is a **port with a number of
  its own**, after the controller ports. ADR-0065 §12 did this for the
  PlayStation: ports 2 and 3 are its card slots, `{ port: 2, sockets: [n, 0, 0] }`
  those of a multitap. A drive for floppies gets a port in the same way.
- **U2.** A card inside a controller is a socket of that controller. The
  Dreamcast's eight are `{ port: 0..3, sockets: [1 or 2, 0, 0] }`.
- **U3.** A cartridge that only holds memory, such as the Saturn's, is a unit in a
  slot that changes with the power off (ADR-0041 D5). It is a unit because it
  belongs to no game. Its place is `CONSOLE` until the slot has a number.
- **U4.** `PortSet::socket_devices` answers which sockets take which device. A
  device that stores is named by the `SaveDecl` with the same key. A unit can also
  have controls, as the Dreamcast's memory unit has buttons; those are its
  `DeviceControls` and are not touched here.

**What a card is.**

- **U5.** A unit has a random 16-byte id, made by the host when the card is
  created. No core code draws it. The **tag** that machines, states and movies
  hold is

  ```
  tag = SHA-256( "topemu/unit/v1" 00 ‖ text(slug) ‖ text(key) ‖ id )
  ```

  with `text` as in ADR-0066 K3.
- **U6. The default card.** A family can say that a socket holds a card when the
  player has chosen nothing. Its id is not random: it is the first 16 bytes of
  `SHA-256("topemu/unit-default/v1" 00 ‖ text(slug) ‖ text(key) ‖ u32 port ‖ sockets)`.
  So a deleted settings file finds the same card again, and all games share it, as
  on a console whose card is never taken out. The file appears with the first
  write.
  *Added 2026-12-24:* `text` is as in ADR-0066 K3, a big-endian `u64` length and
  the UTF-8 bytes; `u32 port` is big endian; `sockets` is the path's three bytes
  in order, unused ones 0. `save_names::default_unit` in `top-runtime` is the one
  function that computes this id. For slug `n1`, key `card`, port 2 and sockets
  1, 0, 0 it is `02b50feff0b7a0842b9651193808ea47`.
- **U7.** Which card is in which socket is a setting of the entry, stored under
  its key as ADR-0066 B6 stores attachments, with the unit id instead of a digest.
  A card per game is therefore a choice and needs no other rule.

**In and out while the machine runs.** `Attach` (wire tag 43) carries a path and a
device number. For a card that is not enough: a replay must see the same bytes. So
there is one more event:

```rust
/// Wire tag 46: path, device, medium, image, protected, away.
HostEventKind::Insert {
    path: DevicePath,
    device: u32,
    /// Which medium: the tag of a unit, or the digest of a base.
    medium: [u8; 32],
    /// SHA-256 of the image it holds now (§2.5), all parts.
    image: [u8; 32],
    protected: bool,
    /// Seconds the clock part of this unit was away; 0 without one.
    away: u64,
}
```

- **U8.** The bytes do not travel in the event. The host first gives them to the
  session (`shelve`), which keeps them by digest. An `Insert` that names an image
  not on the shelf is refused with `Refused`, and nothing changes. `Attach` with
  device 0 takes anything out, and also plugs units that hold no data.
  `away` is computed on the host side by `resolve` of ADR-0069, from the stamp in
  the unit's clock part, and is recorded with the event. The machine gets the
  seconds and never the stamp. Playback takes the recorded value. In a session that
  started with a fixed or an entered date `away` is 0 and the unit keeps its own
  date; a unit without saved clock data starts as shipped (ADR-0069 A3).
- **U9.** It acts at a cut, like every input of ADR-0065 R2. The path, the device
  and the length are checked before anything changes.
- **U10. Taking out** confirms first: the image at that cut is the last image of
  the card, it is queued, and the lock is kept until the disk has it. Putting the
  same card back in the same session takes the newest image the session has, not
  the one on disk. `NeoGeoSaves::mount_card` does this today.
- **U11.** What the guest sees (a "new card" flag, a detect line, a unit that
  answers nothing for some time) belongs to the family.
- **U12.** A **floppy** uses the same event with `medium` = its digest (scheme 1)
  and `image` = the digest of its writes. This is the event that ADR-0066 F6 says
  is missing. `DiscIndex` stays for discs.
- **U13. A change of unit ends the rewind history**, on the machine or bench where
  it happens. A card that left can be in another machine a moment later, and a
  rewind to when it was here would make two of it. Run-ahead and rollback only
  repeat admitted events, and the writer sees confirmed cuts only. This holds for a
  floppy too, although a game on the Marty asks for changes of floppy during play:
  the rule is the same and needs no exception. The desktop says nothing; the rewind
  simply ends at the change. `History` of ADR-0071 has the call that drops its
  records.
- **U14.** A machine that also answers its own debugging call, such as
  `Machine::set_card` of the PlayStation, keeps it as the inside of this event.

*Rejected:* the bytes in the event. A 128 KiB card in a log of 56-byte rows, and
again at every change. *Rejected:* the card named by a hash of its contents. The
player saves, and the state from a minute ago names a card that no longer exists.

### 2.5 States

- **T1. No format of the container changes**, and no existing layout. All working
  images are in the state already: a raw medium is a `Durable` block, writes over
  a base are `MediaBacked` or the block of §2.6.
- **T2.** The chunk of a unit holds its tag, 32 bytes, zero for an empty socket.
  It is a scalar of the chunk and not part of the machine's identity, because the
  identity is fixed at power-on and a card is not.
- **T3. A load compares the tags before it changes anything.** If one differs, the
  state is refused with the text of ADR-0066 S7: the slot, the title of the card,
  and what to do. The card does not enter the stem of the slots, for the same
  reason as S7. Three kinds of mismatch, three answers:

  | The state has | Now in the socket | Answer |
  | --- | --- | --- |
  | card A | nothing, or card B | refused: "Put card A in and load the state again" |
  | nothing | card B | refused: "Take the card out" |
  | card A | card A, with newer contents | loads; the medium is detached (T4) |

  The desktop can offer to do it in one step: put the card in, then load.

  The place for this check is one hook, `FileMachine::admits_file` in `top-state`,
  and neither a session nor the runtime writes a check of its own. A machine
  compares the tags of the state with those in its sockets there and refuses with
  `IncompatibleOption`. The session then calls `SaveSet::same_units`, which only
  finds the socket and the tag for the text (`StateError::OtherUnit`). Every load
  of a state file asks the hook, also one that the same run saved into a slot.
  Going back to a snapshot in memory (rewind, run-ahead) does not ask: a change of
  unit has ended that history (U13).

  `Stateful::validate_attachments` is another question. It asks whether this machine
  has the parts that the state needs, such as the sensor of a cartridge. Snapshots in
  memory ask it too, and no change of a card makes such a state fit. After a refusal
  by `admits_file` the player can put the other card in and load again.
- **T4. A load that brings other save data detaches.** If the working image after
  the load is not the confirmed image, the medium is **detached**: the game goes
  on with the bytes of the state, the file stays as it is, and the player is told
  once. What the guest had saved before the load, and the disk does not have yet,
  is still written. A rewind, run-ahead or a rollback inside the session's own time does not
  detach (`Lineage::Retained`).

  The old answer, where the file takes the bytes of the state, is wrong for a
  shared medium: a state of game A from last month would erase what game B saved
  on the same card since.
- **T5. A detached medium can be kept.** The command *Keep these saves* writes
  the working image to the file, after a backup, and attaches it again. Today a
  detached session can only lose its progress or export it. It is a host command
  and changes nothing in the machine, so an integrity claim does not refuse it.
  A sealed session does (C6).
- **T6. The cost.** The set of blocks is fixed when a machine is built (ADR-0003
  §2.3). So a family has one block for each socket that its start can fill, and
  the length of the empty ones counts too: 1 MiB for eight Dreamcast units.
  A family limits this by building only the sockets of the controllers it
  starts with, and by the size it declares. ADR-0071 (O1 and O5) decides what is
  stored: the block of an empty socket is all origin, and then costs nothing in a
  file, in the history or in host memory.
- **T7.** Class `Durable` for everything raw, whoever owns it. `MediaBacked` where
  the machine holds the whole base in memory: a cartridge flash, a Famicom disk.
  `Durable` for the pool of §2.6.

### 2.6 Writes over a supplied image

**When there is a difference file, and when a copy.**

| The supplied file is | Then |
| --- | --- |
| a memory card or a battery image: contents only, no identity of its own | **import**: its bytes become a new unit, or the image of a console or cartridge medium. The file is never opened again |
| content that the machine also writes: a floppy, a Famicom disk, a game card of the N-Gage, a flash cartridge | **writes file**: the base stays, the difference is kept by the base's digest |

A card needs no difference file to be safe: after the import nothing holds its
path. A difference would make it worse. It would tie the player's saves to a file
that they may move or replace, and save 128 KiB. This narrows KG7 of the
PlayStation plan, whose aim, *the original is never altered*, is kept.

**The file of writes**, extension `topw`, all integers big endian:

```
"TOPW" ‖ u16 version = 1
‖ text(slug) ‖ text(role)
‖ u8 scheme ‖ digest[32] ‖ u64 size          the base, as its MediumId (ADR-0066)
‖ u8 protected                               the player's switch
‖ u8 form                                    1 sectors, 2 family
‖ u64 length ‖ body
‖ SHA-256 of everything before
sectors := u32 sector size ‖ u64 count ‖ count × (u64 index, ascending ‖ patch)
```

- **W1. The body is a patch, never contents**: each byte is XORed with what the
  base has at that place, or with zero where it has none. So no byte of a
  supplied image enters a file of writes, a state or a movie. ADR-0042 §2.4 asks
  this of a movie; a player also sends states and saves to others. A sector equal
  to the base is not in the body.
- **W2.** The same holds for the family form. For a floppy the body is the export
  of `top-floppy` (its rule 10). That export has the bytes of a whole written
  track, so the layer XORs a track with the one the image gives, if both have the
  same length and settings. A track written again from index to index has another
  layout and nothing of the image.
- **W3.** A file is refused if the base differs, if the last hash is wrong, or if
  an index is outside the base. The refusal leaves it untouched and says so.
- **W4. Canonical**: one state of a medium has one encoding. Tests, movies and the
  check "did anything change" compare bytes.
- **W5. The working form.** A base that fits is held whole as `MediaBacked`. A
  large one is not: the N-Gage's card would put its whole size in every state. For
  it the machine has a fixed **pool** of sectors and an index, in `Durable`
  blocks, with the size as a constant of the family. A write that finds the pool
  full fails as the protocol of the card reports a failed write, and the player is
  told. The size is part of the layout, so making it larger is an announced break.
- **W6.** The pool and the sector body are a new library crate, `top-overlay`
  (`no_std`, no clock, no bus). It takes the base as a function that reads a
  sector, so a machine can stream it. `top-floppy` stays as it is.
- **W7. Two entries, one floppy**: one digest, one file, as ADR-0066 F5 says. **Two
  machines, one floppy**: §2.7.
- **W8.** `fds-<key>.fdsd` keeps its name and format. It already is such a patch
  (`crates/top-cart/src/nes/fds/media.rs:189`).

*Rejected:* the difference beside the image. The image can be in an archive or a
folder that cannot be written (ADR-0066 F5). *Rejected:* a copy of the whole
image. A copy of every game card that ever wrote a byte, and content in the
folder of saves.

### 2.7 One object, one machine

Physical objects settle the question. A card is in one machine at a time. Two
consoles of one model are two consoles, and two copies of one game have two
batteries.

- **O1. A unit is in one seat.** The second machine that asks for it starts with
  that socket empty and says where the card is. A live `Insert` is refused before
  it becomes an event.
- **O2. Console and content media of a later seat are a copy.** If two seats of
  one bench name the same file, the first in seat order has it. The next has
  `<stem>.seat2.<x>`, then `.seat3`. A missing copy starts from the bytes of the
  first file at that moment, and from then on is its own. This is what
  `GgPairSession::boot` does with `-link-b`; the old names of link sessions stay.
- **O3. Order decides, not time.** Which seat gets which file follows from the
  order of the seats, when they start. So a bench started again finds the same
  files.
- **O4. Another process.** Each medium has a lock, `<file>.lock`, for as long
  as it is attached. The file is that of the memory, or of a clock without one;
  a clock part beside a memory has no lock of its own. If it is taken, the medium starts **detached**, with
  the bytes of the file, and the player is told. If the file system has no locks,
  O5 is what remains.
- **O5. Every write compares.** Before it replaces the file, the writer reads it
  and checks that it still is the persisted image. If somebody replaced it, the
  medium detaches and the foreign file stays. `A7800BatteryFile`
  (`io_worker.rs:298`) already has O4's lock and this check; it becomes the one
  writer for the new media.

*Rejected:* one image shared live by two seats. Neither console could cache, the
order of writes would need a rule, and no hardware does it. *Rejected:* a refused
start for a console or cartridge medium. Two windows with one game would then be
impossible, and so would two machines with one game on a bench.

### 2.8 The boundary with the clock (ADR-0069)

- **C1. This ADR says where clock data is kept, ADR-0069 what it is.** The clock
  part is opaque bytes: registers, phase, and a host time, the **stamp**. What the
  guest set is in the registers and nowhere else. ADR-0069 encodes and reads them.
- **C2. Host time never goes from here to a machine.** Before power-on, ADR-0069
  resolves the bytes into a start record: date, source, and how long the clock was
  away. That record is a session input. A movie holds it; a state does not, because
  a state holds the running clock itself (ADR-0069 S6). A machine never sees a
  stamp. For writing, the store passes the host's `now` to ADR-0069's encoder, which
  computes the stamp; a paused or slow session is made up for there.
- **C3. The encoder can answer with new bytes, or with "keep the part as it
  was".** A session started on a fixed date must not write that date over the
  player's clock. The store then leaves the `.rtc` file alone, or for a clock
  inside the memory asks the codec to put the old clock bytes into the new image.
- **C4. When.** A clock that only ticks makes nothing dirty. Its part is written
  with the next write of its memory, when a unit is taken out, and at close. A
  guest **write** to the clock (time, control or alarm) does make the medium dirty,
  so a time set in the firmware's menu survives a crash. The store sees a write of
  the time or date through the counter of date writes that the chip keeps in its
  state (ADR-0069 K3). It sees a change of the control or alarm cells by comparing
  the clock part with the ticking cells masked (C7).
- **C5. No transaction.** Memory and clock part are taken at the same cut and
  written as two files, the memory first. If the second write is lost, the clock
  part is an older pair of value and stamp, and the catch-up gives the same time,
  except for a time the guest set in that moment. A file with a clock and no
  stamp opens with the guest's time and no catch-up.
  *Note, 2026-12-26:* Each `SaveOffer` carries its confirmed `revision` and
  non-ticking `sidecar` bytes, and `SaveMedia::offer` queries
  `RuntimeSession::save_clock_revision(id, revision, sidecar, utc)` rather than
  live `save_clock(id, utc)`. Retried offers and pre-load flushes after a
  foreign detach therefore pair with the exact confirmed clock/sidecar snapshot
  of that cut (or suppress the clock write under the default implementation)
  instead of reading newer or foreign live machine state.
- **C6. A sealed session has no write authority.** A session is sealed when its
  start comes from a record: a playing or verifying movie, a netplay peer that
  received its media, a compared bench. It is given the recorded bytes unchanged
  and opens **no** file and no lock. What the guest writes stays in the working
  image, in the states and in the rewind history, and is dropped at close. It is
  never written through, neither memory nor clock, and *Keep these saves* is
  refused. Export to another file stays possible. A session that **records** is not
  sealed: it writes as in normal play.
- **C7. A clock inside the memory** (the footer of a Game Boy save, a chip whose
  clock cells are part of its RAM as in the CD-i) is one medium and one file. For
  the question "did it change", the codec masks the clock cells, so that a running
  clock does not write the file every second. A clock part `Beside` its memory is
  compared with the same mask.
- **C8.** A clock with its own battery and no memory is a medium with an empty
  memory and only a clock part.
- **C9.** A family declares its clocks beside its saves, in `FamilyRuntime::clocks`
  (ADR-0069). The two rows describe one chip from two sides, and the **role** ties
  them: the clock row has the path and the declaration's key of the medium that
  holds its clock part, and the two give the text of M1.

### 2.9 First image and factory reset

- **G1.** With no file, a medium starts from `Fill` or from `first_image`. That is
  a pure function in the family crate: the same console key and settings give the
  same bytes. It draws no random number. A console that has a serial number gets a
  fixed one, or one made from the console key.
- **G2. The generated image is written with the first change by the guest**, not at
  the start. Until then a better generator improves it for everyone. After that
  it is the player's, and no version of the program generates it again.
- **G3.** A setting that the generator uses and the guest can change later, such as
  the language of the Dreamcast, counts only for a first image. The page says so. A
  setting that makes another console, such as its region, is in the console key
  (N1) and gives another file.
- **G4.** A user's dump of such a memory is an import, checked by the family. It is
  never required.
- **G5. Factory reset** is per medium: the file goes to the backups, and the next
  start has no file. It needs the power off; for a running machine the command
  says that it will switch it off and on. It covers the clock part. It never
  touches another medium: resetting a console erases no game and no card. Neo Geo
  Pocket's *Restore factory profile* has this meaning and keeps its code.
- **G6.** Formatting a card is the guest's business. *New card* makes a new unit
  with the first image of its declaration.

### 2.10 Writing, backups, export and import

A start without a `SaveFolder` (`None`: the headless runner, tests, benchmarks)
gives every medium its first image and opens no file and no lock.

```rust
// top-session. One for a session, whatever the number of media.
pub struct SaveSet { /* per medium: confirmed, persisted, pending, detached */ }
impl SaveSet {
    /// At a confirmed cut only (ADR-0003 §10).
    pub fn confirm(&mut self, id: SaveId, image: &[u8]);
    pub fn confirm_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8]);
    pub fn restored(&mut self, id: SaveId, image: &[u8], lineage: Lineage);
    pub fn restored_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8], lineage: Lineage);
    pub fn touch(&mut self, id: SaveId);                  // C4: a write to the clock
    /// What is due, with a number that changes with each change (B2), and
    /// whether the unit is out of its socket.
    pub fn waiting(&self) -> impl Iterator<Item = Waiting>;
    // A `SaveKey` is a `SaveId` or the tag of a unit, in or out of a socket.
    pub fn offer(&mut self, key: impl Into<SaveKey>) -> Option<SaveOffer>;
    pub fn acknowledge(&mut self, key: impl Into<SaveKey>, write: u64, ack: WriteAck);
    pub fn detach(&mut self, key: impl Into<SaveKey>, why: DetachReason);
    pub fn put_in(&mut self, id: SaveId, unit: UnitTag, image: &[u8]) -> bool;
    pub fn take_out(&mut self, id: SaveId) -> Option<UnitTag>;
    pub fn shelve(&mut self, image: Arc<[u8]>) -> ImageDigest;
    pub fn keep(&mut self, id: SaveId, image: &[u8]) -> bool; // T5; false if sealed
    pub fn keep_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8]) -> bool;
    pub fn sidecar(&self, key: impl Into<SaveKey>) -> Option<&[u8]>;
    pub fn revision(&self, key: impl Into<SaveKey>) -> Option<u64>;
    pub fn pending_revision(&self, key: impl Into<SaveKey>) -> Option<u64>;
    pub fn take_notice(&mut self) -> Option<SaveNotice>;
}
// RuntimeSession: the one accessor that replaces the pairs of methods.
fn saves(&mut self) -> Option<&mut SaveSet> { None }
// The open files, once, after the start; and C3's encoder.
fn take_save_store(&mut self) -> Option<SaveStore> { None }
fn save_clock(&mut self, id: SaveId, utc: u64) -> Option<Vec<u8>> { None }
fn save_clock_revision(&mut self, id: SaveId, revision: u64, sidecar: &[u8], utc: u64) -> Option<Vec<u8>> { /* defaults to save_clock only when attached and at revision */ }
fn save_kept(&mut self, id: SaveId, revision: u64) {}
```

The start of a family opens a `SaveStore` (`top-runtime::save_media`) with its
folder and attaches each medium: that takes the lock and reads the files. The
writer remembers a digest of what it read or wrote last, and O5 compares with
that. The confirmed image would not do, because a file can hold more than the
memory (a card format, a clock inside).

- **B1.** A write replaces the file by a stage file, a sync and a rename, as
  `atomic_replace` does. A failed write is offered again with the same bytes.
- **B2.** The runtime writes a medium when it has been unchanged for half a
  second, and at the latest three seconds after the first change. It writes at
  once when a unit leaves, on a held machine, and at close. A guest that programs
  a flash byte by byte then causes a few writes and not sixty a second. This is
  host time and reaches no machine. So `SaveSet` says which media wait and the
  runtime picks one; a set that chose by itself would need the time.
- **B3. A backup before the first write.** The first time a session replaces an
  existing file, the old one is copied to
  `backups/<stem>.<39 digits>.<x>` in the folder of saves, the form of
  `bram_backup.rs`. An import, *Keep these saves* and a factory reset always make
  one. The last ten are kept for each file, or the last three above 1 MiB; a
  memory and the clock part beside it are two files. If the
  copy fails, the write does not happen.
- **B4. A file that does not fit is never touched.** If the length or the format
  is wrong, the start is refused and names the file, with an offer to start
  without it. It then runs with a first image, detached.
- **B5. Export** gives the confirmed image in the raw form, or in a card format
  that the family knows. For writes over a base it can also give the **result**:
  the whole image with the writes, to another file. The base is refused as the
  target (ADR-0005 §8.2).
- **B6. Import** goes through the family's `import`, then B3. For a unit it makes a
  **new** card and replaces none. For console and content media it needs the power
  off, as G5. The older families keep the live import they have.
- **B7.** An import is an outside write for the integrity gate, and a claim refuses
  it. In a sealed session (C6) the `SaveSet` has no sink and offers nothing.

### 2.11 Movies

- **M1.** Each medium that is present at the start and not equal to its first
  image is a row of `durable`. The role is the key of the declaration, for a unit
  with its path: `flash`, `card@2`, `memory-unit@0.1`. Existing roles stay. One
  function beside the declaration, in `top-host-api`, makes this text:
  `SaveId::role(&self, decls: &[SaveDecl]) -> String`. ADR-0069 S10 means this
  function, for its `away` rows and for `clock.away.<role>`. Keys are unique (S4)
  and a socket holds one unit, so no role comes twice in one console. In a fused link session nothing goes before the role:
  each console has its own row in the manifest, with its own `durable` and `boot`
  (ADR-0042 §2.4), and `SaveId::console` selects that row.
- **M2.** Writes over a base are the body of §2.6, which holds no byte of the base.
  A clock part beside its memory is not a `durable` row: the start record is in
  `boot`, as ADR-0069 says. One inside the memory is there with it.
- **M3.** The tags of the units at the start are pairs of `boot`,
  `unit@<path>`. They bind, because the states of the movie hold them.
- **M5. The seat digests of a bench leave save data out.** A seat digest names what
  a state cannot carry or check by itself. So the `media` digest of ADR-0042 §2.4
  takes only the **role** of each durable image and no longer its `sha256`: the
  bytes are in the state. With the hash inside, a bench file stops loading as soon
  as one of its games has saved. The `unit@<path>` pairs stay out of the `options`
  digest: T3 compares the tags at the load and has the better message. A movie
  still binds every row of `durable` and `boot`, so it loses no check.
- **M4.** A unit that comes in later needs its image in the file, and ADR-0042 has
  no place for it: the manifest is written before the first turn. Until it has
  one, a recording refuses an `Insert` whose image was not in a socket at the
  start, and says so. Taking a card out and putting the same one back is allowed:
  the session shelves the last image of whatever leaves, so playback makes the same
  bytes itself. A seek that lands while the card is out has not made them, and
  starts from the last anchor at which it was in. For a floppy this keeps what F6
  says.

### 2.12 Where the code lives

| Crate | Holds |
| --- | --- |
| `top-host-api` | `SaveDecl`, `SaveId`, the event `Insert` |
| `top-overlay` (new, library) | the sector pool, the canonical sector body |
| family crate | the generator, the codecs of its cards; kernel-free, no file |
| machine crate | the working images and tags as state; `Insert` to the hardware |
| `top-session` | `SaveSet`, the shelf, the comparison of tags at a load |
| `top-runtime` | names, locks, the one writer, backups, the `topw` envelope, `import` |
| `top-app`, `top-ui` | which card is where, titles, the commands and messages |

`top-core` learns nothing. `RETAINED` manifests of two generations are not copied
to the new media: they exist to keep two files consistent, which C5 does not need,
and B3 gives the older copies.

## 3. The families

### 3.1 New families

| Family | Row (`key`) | Owner | Form | Note |
| --- | --- | --- | --- | --- |
| WonderSwan | `eeprom` | console, one per model | raw | first image `Generated`: the factory image of plan D6 |
| | `cartridge` | content | raw, by content | battery RAM **or** EEPROM, with the clock part if the cartridge has the chip |
| | `flash` | content | sectors | a flash cartridge: what was programmed over the image |
| Dreamcast | `flash` | console, by region and standard | raw, 128 KiB | `Generated` (D11). U-5282 stays open: fields that are not known are written as the generator documents |
| | `memory-unit` | unit, up to eight | raw, 128 KiB | in sockets 1 and 2 of each controller; has a clock part |
| Game.com | `extended-ram` | console, one per model | raw, 8 KiB | U-4451: whether other RAM is kept too |
| PlayStation | `card` | unit | raw, 128 KiB | ports 2 and 3; default card in slot 1 |
| N-Gage | `internal` | console | family | the internal drive |
| | `card` | content, role `card` | sectors of 512 | the pool of W5 |
| Zeebo | `files` | content, role `package` | family | what an applet writes in its own directory |
| | `shared-files` | console | family | the rest of the console's storage |
| CD32 | `nvram` | console | raw, 1 KiB | |
| Saturn | `backup` | console, by region | raw | the clock part is the battery-kept memory and clock of its controller chip |
| | `backup-cartridge` | unit, power off | raw, by its size | |
| Pippin | `flash`, `parameter-ram` | console | raw | the clock belongs to the second |
| FM Towns Marty | `settings`, `backup` | console | raw | which of them shares the clock's battery is for the family to say |
| | `floppy` | content, role `floppy` | family | ADR-0066 §2.13 |
| CD-i | `nvram` | console | raw, 8 KiB | the chip is RAM and clock in one: the clock is `Inside` |
| Virtual Boy | `cartridge` | content | raw, 8 KiB | `vb-<key>.sav` of #3988 is already the name of §2.3 |

The files of a Zeebo applet are per package: the canonical body is the list of
paths, lengths and bytes in the order of ADR-0066 §3.4. The family declares a limit
of 64 KB for each title, whose files are in a directory of its own (from the Zeebo
thread). **UNVERIFIED**: whether titles read each other's files; no official source
says so. If they do, those files are in the second row.

### 3.2 Existing families: names and formats stay

They keep their files, their locks and what they do at a load. The table is what I
found on main; step 1 pins each row by a test, and a row I missed is added there.

| Family | Files today | Owner in the new terms | At a load that differs |
| --- | --- | --- | --- |
| Mega Drive, 32X | `<save name>.sav`; before the migration `games/<key>/save.ram`; `<key>.pro.ram`; the files of the RAM cartridges | content; unit | follows the state |
| Mega CD, Mega LD | `mega-cd-<region>.brm`, `sega-pac-<region>.bram` | console | follows, after a backup |
| Master System family | `sms-…`, `gg-…`, `sg-…`, `sc-….srm`, `…-link-b.srm` | content | follows the state |
| Atari 2600 | `atari-2600-savekey.eeprom` | unit with one fixed file | detaches |
| Atari 7800 | `a7800-<key>.ram`, `a7800-hsc-<std>.ram`, `a7800-<std>-savekey.eeprom` | content; unit; unit | detaches |
| Lynx | `lynx-<key>[-link-n].e2p`, `.nvram` | content | detaches |
| Game Boy | `<key>-<profile>-<mapper>-<ram>[-link-…].sav` with its footer, `mobile-adapter-gb-<colour>.sav` | content; unit | detaches |
| Game Boy Advance | `<stem>-<chip>.sav`, `<stem>.rtc` | content with a clock part | as today |
| NES, Famicom Disk System | `nes-<key>.sav`, `fds-<key>.fdsd` | content; writes over a base | as today |
| SNES | the save key's name; the `.rtc` files of its two clock chips, S-RTC and RTC-4513; the modem's and its game's files | content, with a clock part | as today |
| PC Engine | `pce-bram-<console>-<unit>-<region>.srm`, `pce-tennokoe-bank.srm`, `pce-memory-base-128.srm` | console; unit; unit | detaches |
| PC-FX | `pcfx-internal.bkp`, `pcfx-fxbmp.bkp` | console; unit | detaches |
| 3DO | `tdo-<model>.nvram` | console | detaches |
| Jaguar, Jaguar CD | `jag-…-eeprom.srm`, `jag-cd-butch2-…` | content; console; unit | as today |
| Neo Geo CD | `ngcd-<board>-<region>.srm` | console | detaches |
| Neo Geo | the store with `neogeo-saves.manifest` | console, unit, content in one transaction | detaches |
| Neo Geo Pocket | `ngp-saves/` with its manifest | console, content in one transaction | detaches |

"As today" means that I did not read that path to its end.

- **E1.** A row of this table becomes a `SaveDecl` with a **fixed name function**
  beside it, in the table of step 1. The general names of §2.3 are only for new
  families, and cannot collide: they start with a slug that no old family uses.
- **A name to migrate.** A dump of a lock-on cartridge together with the game on
  top is one image today, so its save has the key of the combination. The modem
  sessions of Mega Drive and SNES already open the file of the game alone. When the
  tower splits such a dump (ADR-0041 §2.2.1), the save of the combination is offered
  to the game on top once, after a backup, and an existing file of the game wins.
- **E2.** `Follow` and `FollowWithBackup` stay as a property of the old rows in that
  table. No new family can choose them. Whether a family leaves them is a change
  the player sees, and is not made by a refactoring.
- **E3.** Neo Geo and Neo Geo Pocket keep their two stores. Their formats are on
  disk, and joining their code is not a gain a player sees. They are reached
  through `poll_durable` as now. Joining the two copies of the protocol is a
  separate cleanup, without a date.
- **E4.** A family moves to `SaveSet` in a pull request of its own, and deletes its
  variants of `AuxiliarySave` and `SaveSource`. The thirty places that ADR-0064
  counts as "S" end with the last one.

## 4. Order of work

Each step is one pull request.

| # | Step | Touches | Proof |
| --- | --- | --- | --- |
| 1 | Pin what exists: for each row of §3.2 the file names, from synthetic content, and one file of each format read back | tests in `top-app` and `top-runtime` | the vectors pass on the code as it is; later steps do not edit them |
| 2 | `SaveDecl`, `SaveId` with `validate()`; `check_saves`; the names of §2.3 | `top-host-api`, `top-runtime` | vectors for each owner; keys and slugs checked; no new name equals a row of step 1 |
| 3 | `SaveSet` | `top-session` | failed write offered again; a prediction is never offered; retained and foreign load; keep; ten media in one set |
| 4 | The one writer: lock, compare, replace, backup, and the driver's list beside the old fields | `top-runtime` | a taken lock detaches; a replaced file is left; a crash between backup and rename loses nothing; limits of ten and three |
| **5** | **WonderSwan: console EEPROM and cartridge** (its thread). With the clock part when ADR-0069 has its type | family files | two games of one model see one EEPROM; two models see two; save, close, start |
| 6 | First image, factory reset, *Keep these saves*, with Game.com's extended RAM as the first console memory | `top-runtime`, `top-app`, Game.com | an unchanged first image leaves no file; a reset touches one file; its old states load |
| 7 | Units: ids, default card, `save-units.toml`, `Insert` (wire tag 46), the shelf, the tags in states | `top-host-api`, `top-session`, `top-runtime` | golden row; unknown image refused; a state of card A with B in the slot refused before any change |
| 8 | PlayStation cards in both slots (its thread), import and export of the raw form | family files | out and in during play; reinserted card has the newest bytes; two titles share a card |
| 9 | `top-overlay` and the `topw` envelope | new crate, `top-runtime` | canonical; wrong base refused; a base of zeros and one of random bytes; no base byte in the body |
| 10 | Floppy: the live slot and its writes. **This is step 10b of ADR-0066** and stays with its thread | as there | as there, and W2's patch |
| 11 | Seats: `.seat2`, one unit in one seat | `top-runtime::bench` | two seats with one game write two files, in the same order after a restart; a card refused in the second |
| 12 | Dreamcast flash and memory units (its thread) | family files | eight units; flash made once |
| 13 | Movies: roles, `boot` tags, M4's refusal; the seat digests of M5 | `top-runtime::movie`, `top-workbench` | record and play with a card taken out and put back; a bench file loads after one of its games has saved |
| 14 | The older families, one pull request each, smallest first. For Mega Drive with the lock-on name of §3.2 | the driver, `io_worker`, the family | step 1, unedited; the game alone and on top of another cartridge open the same file |

Steps 4, 6, 7, 11, 13 and 14 touch `driver.rs`, `io_worker.rs` or a desktop file.
Each asks the guardian for its turn before the final rebase.

`spawn` is a method of a trait only from step 7 of ADR-0064 on. If a step here needs
`saves()` earlier, it adds the function to the trait that step 4a of ADR-0065 makes,
and step 7 of ADR-0064 takes over the new parameter of `spawn`.

M5 changes the digests of seats that give a manifest, so bench files of those
families stop loading once. ADR-0069 M2 changes one of the same digests; the two
changes go in one pull request if both are ready.

Steps 1 to 4 are for this thread. Steps 5, 8, 10 and 12 belong to family threads.
Steps 9 and 10 do not wait for 5 to 8, except that 10 needs `Insert` of 7. The
other new families of §3.1 can start after 4 for a raw console or cartridge
memory.

**State on 2026-12-25.** Steps 1 to 4 are on `main` (#4038, #4060, #4097, #4107),
and step 7 (#4275, #4278, #4280). The desktop tells the player when a game's saves
no longer reach their file, and why (#4220).

The PlayStation is the first family that declares its saves (#4231) and the first
with units that go in and out during play (#4281): two games share a card, a state
with other cards is refused, and the runtime imports and exports the raw form.
The desktop part of step 8 is one list of slots in two places: the Saves tab of a
library game, and a window over the running one, where a change goes to the console
at once (U7, U9). A file to import or export is the raw form. In the Saves tab a
single save on a card can be deleted, copied and moved to another card. This works
on the files of cards that no machine has: a card in a running console is refused.
Both cards are locked until it is done, each rewrite makes a backup by B3, and a
move writes the other card first. A family gives the lists and the changes
(`unit_files`, `remove_unit_file`, `copy_unit_file`). When a state needs other
cards, a dialog offers to change them and to load it (T3). The write-protect switch
of N4 comes with the first family of units whose card has one; the PlayStation's has
none. The Neo Geo's card has a switch, and its own store keeps it
(`neogeo_saves.rs`), but the card is not a unit here yet: the family has no save
declaration and no slot for units, and its session takes the card by events of its
own and not by `Insert`. Those events are the card acts of `NeoGeoCabinet`
(wire tag 50); if the card becomes a unit, new recordings use `Insert` (46) and
`Attach` (43), and the card acts of tag 50 stay readable. The same holds for the
e-Reader of the Game Boy Advance, whose card is no unit either: a swipe is
`GbaCardSwipe` (wire tag 51), which has the digest of the strip and no data; if the
card becomes a unit, the swipes of tag 51 stay readable.

The runtime part of step 6 has the factory reset of one medium and the command of
*Keep these saves*. The Game.com's extended RAM is the first console memory, one file
for each model. Its first image is `Fill(0)`, what the machine has at power-on, so
the function for a `Generated` first image comes with the first family that needs
one. The offer of B4 is there for the Game.com and the Virtual Boy: a file of a wrong
size refuses the start before the running game is touched, and *Start without it*
begins with a new save and leaves the file. No other family has the offer yet.

The desktop starts the Game.com with its file. *Keep these saves* is in the Game
menu while a medium is detached, and the messages for T4 and O5 name it. The factory
reset is in the Saves tab of a library game. It asks to close a running game first and
does not switch the console off and on by itself (G5).

**Next step.** Step 5 belongs to the thread of the WonderSwan, and brings the first
`Generated` first image. Step 10b of ADR-0066 has the `Insert` it waited for.

## 5. Consequences

- **Easier.** A family writes a list and only the functions it needs. The driver, the worker and
  `RuntimeSession` stop growing.
- **Savestates.** No layout of an existing family changes. A family with cards has
  the 32 bytes of T2; for the PlayStation, whose states no release has written, it
  is one new layout in its lock file.
- **Determinism.** Ids and dates come from the host and enter only by `Insert`
  and by the start record of ADR-0069. Whether a file could be read decides a start
  image, which a movie holds.
- **Speed.** One comparison per medium and confirmed field. Eight memory units are
  1 MiB to compare; a machine that has a write counter for a medium can skip it.
  Not measured.
- **Costs.** Two ways to name files and two rules at a load stay for the older
  families. Players of a new family see a refused state when another card is in.
- **Risk.** A key is permanent once a file has it. The pool of W5 has a limit that
  the hardware does not have.

## 6. Alternatives rejected

- **One archive with every save of a game.** Easy to copy, but console and card do
  not belong to a game, and other programs cannot read it.
- **The state as the only place of a card**, the interim of KG7. A card then has no
  life outside a state.
- **The file follows the state, with a backup, for all families** (as Mega CD). It
  reads well for one game with one battery. For a shared memory it damages other
  games, and the backup only helps who notices in time.
- **A card named by its file name.** Renaming it would break states and settings.
- **Existing families move to the new names**, with a migration. Every player's
  folder is rewritten for no visible gain.
- **The transaction store of Neo Geo for all.** It keeps several files consistent
  in one commit. After C5 no new medium needs that, and its members are not raw
  files.

## 7. Acceptance tests

1. Every name and format of §3.2 is the same before step 2 and after step 14.
2. A bit changed in a supplied image, card or floppy, by any path: none. The tests
   compare its hash after a session with writes, a reset and an export.
3. A state with card A is refused with card B in the slot, and the machine, both
   files and both cards are unchanged after the refusal.
4. A state from before a save loads; the file still has the save; *Keep these
   saves* replaces it and leaves a backup.
5. Two seats with one game run, save and close. Each file has its own seat's save.
6. A sealed session leaves every file, date and lock in the folder of saves as it
   was, while the guest writes memory and sets its clock.
7. A session on a fixed date saves its memory and leaves the player's clock, both
   beside the memory and inside it.
8. No byte sequence of 16 bytes from a random base occurs in the `topw` file, the
   state or the movie of a session that wrote parts of its sectors.
9. A start without a `SaveFolder` runs, saves in the guest and closes, and creates
   no file and no lock.

## 8. Questions, answered

The guardian answered on 2026-12-24.

| # | Question | Answer |
| --- | --- | --- |
| Q1 | A supplied memory card: import, or a difference file as KG7 says? | Import (§2.6) |
| Q2 | Is a state refused when another card is in the slot, or loaded and detached? | Refused (T3), as ADR-0066 S7 |
| Q3 | Second seat: a copy for console and content, refusal for a card? | Yes (§2.7) |
| Q4 | The wire tag of `Insert` | 46 |
| Q5 | Does step 10 stay with the thread of ADR-0066? | Yes |

## 9. Unverified

- Of §2 only what steps 1 to 4 name is built (§4). The half second and three seconds of B2, the limits of
  B3 and every size of a pool are choices without a measurement.
- Hardware facts of §3.1 come from the plans of the families and were not checked
  again. The open ones have their unknowns: U-4451 and U-5282. This ADR files none.
- `DevicePath` numbers of card slots and drives of the Dreamcast, Marty and Saturn
  are the families' to fix.
