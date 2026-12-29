<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0071 — States of machines with many megabytes of memory

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's
  delegation. Read whole by the guardian at `c12c67340` and accepted with seven
  edits (O11, F1 and its table, `forget`, the bench in §5.3, Z6, step 5, the
  amendment lines) and five more to R1 and §6 from the ADR-0068 thread's reading,
  which were all made after that read. See the 2026-12-28 measurement note in §5.5.
  Proposed amendment to §3 in [ADR-0097](0097-variable-scalar-sections.md).
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: #3388, #2313, epic #3062; [ADR-0003](0003-state-model.md),
  [ADR-0040](0040-multi-machine-bench.md) §2.9,
  [ADR-0042](0042-movie-container.md) §2.7,
  [ADR-0068](0068-rendering-numbers-threads-and-gpu.md) §3.2 and §6.4; the
  consequences sections of ADR-0053 to 0060 and 0062; gaps n64 G9 and pippin K5
  and D14 in `docs/research/<system>/plan.md`; the guardian's ruling of
  2026-12-24 that a Zeebo state uses arenas of fixed capacity
- Amends: ADR-0003 §4 (one stamp value gets a meaning), §5.4 (rows "rewind" and
  "rollback", and which crate compresses files) and §11 (what a rollback ring
  holds); ADR-0068 §6.4 A5 item 1 and A6 (what an anchor is and who pays for it)
- Not decided here: save media (ADR-0070, #3287), the renderers (ADR-0068)

Code was read at `efc2d0daf`. Nothing here was compiled or run. Numbers marked
*computed* follow from sizes, or from a model of the present codec over
synthetic bytes. Every time is an **estimate** unless it says *measured* (§10.1).

## 0. Decision in brief

1. **A page nobody has written costs nothing.** Its stamp is 0. Saves, loads,
   files and hashes know its content without reading it.
2. **Rewind keeps one mirror and a list of undo records.** There are no
   keyframes. A cut costs the pages that changed, never the size of the machine.
3. **One mirror for each machine.** Rewind, run-ahead, fault recovery and the
   anchors of ADR-0068 use the same one, and pay from one budget.
4. **The budget is bytes.** When it is short, old history gets coarser, then
   shorter, then rewind goes off. The desktop says which, in one sentence.
5. **Default:** on where the family's cost was measured and passes. Families on
   main keep what they have. Every setting applies live.
6. **Files keep their format.** A slot longer than 1 MiB is the same file inside
   a deflate envelope, for every family. No codec enters the core.
7. **Run-ahead and rollback** are not offered above 4 MiB until measured.
8. **No File image, hash or identity changes**, for any family.

## 1. Context

### 1.1 The scenario that fails

A Dreamcast has 26 MiB of memory. With the present ring
(`crates/top-session/src/rewind.rs`) one second of play goes like this:

- Every 60th cut is a keyframe: `positional_checkpoint` copies the whole machine
  on the core thread. That is 2.1 ms at 12 GiB/s and 6.3 ms at 4 GiB/s
  (*computed* from the rates of ADR-0003 §11), out of a field of 16.7 ms. The
  player gets a hitch each second.
- Ten seconds need up to 11 keyframes, because the oldest group stays whole:
  286 MiB before packing, out of 512, without one changed page.
- One step back unpacks a keyframe, applies up to 59 deltas and decodes the whole
  machine (`Ring::restore`). The decode stamps every page and the ring forks, so
  the next capture is a keyframe again.

With a 160 MiB machine the same keyframe takes 13 to 39 ms. A field does not
have that.

### 1.2 Sizes

| Machine | Memory in a state | Pages | Source |
| --- | ---: | ---: | --- |
| FM Towns Marty | 5 MiB, 2.2 MiB of them for writes on a floppy (corrected 2026-12-24, #4240; the text had 2.7 MiB) | 1,270 | ADR-0055 |
| Saturn | 5 MiB | 1,280 | ADR-0056 |
| Pippin | 6 to 37 MiB | 1,536 to 9,472 | ADR-0058, plan K5 |
| Neo Geo CD, **on main** | 7.25 MiB | 1,856 | `crates/top-core/src/ngcd/board.rs:1008` |
| Nintendo 64 | 9 MiB: 8 of RDRAM, 1 of ninth bits | 2,304 | ADR-0059 |
| Dreamcast | 26 MiB | 6,656 | ADR-0060 |
| Zeebo | up to 32 MiB of heap, plus an arena for OpenGL ES objects; the board has 160 MiB in all | up to 40,960 | ADR-0062, plan |

PlayStation and CD-i stay below 4 MiB. They gain from the rules and need none of
them. The Neo Geo CD is large today, so it is the first test of the design.

### 1.3 What the code does with a page that is all zero

| Consumer | Today | Cost for an empty 160 MiB block |
| --- | --- | --- |
| File form (`MemBlock::put_file`) | one bit for each page, zero pages left out | 5 KiB on disk; reads all 160 MiB twice |
| File load (`import_file`) | writes zeros over the whole block | makes the host commit 160 MiB |
| Positional form | every byte | 160 MiB |
| Rewind keyframe | positional, then the worker's run-length codec at 64 bytes for each page | 2.5 MiB kept, 160 MiB for a moment |
| `Slot`, first save | copies every page | commits 160 MiB more |
| Hash, first pass | hashes every page | reads 160 MiB once |

So the hardest requirement, a mostly empty arena, already holds for the bytes on
disk. It fails for time and for host memory.

### 1.4 What changes in a field

Lower bounds from the size of the picture alone (*computed*):

| Writer | Pages stamped | Bytes that can differ |
| --- | ---: | ---: |
| PlayStation, 320 × 240 × 16 in rows of 2,048 bytes | 120 | 150 KiB |
| Nintendo 64, colour and depth of 320 × 240 × 16 with ninth bits | 86 | 338 KiB |
| Dreamcast, 640 × 480 × 16 | 150 | 600 KiB |
| Saturn VDP1, one bank | 64 | 256 KiB |
| Pippin, 640 × 480 at 8 or 16 bits | 75 or 150 | 300 or 600 KiB |

Display lists, sound memory and the program's heap come on top and are unknown.
Scattered writes are the worst case: 5,000 random words in 16 MiB touch 2,909
pages, and 965 if four in five go to 2 % of the memory (*computed*).

Two things follow. A dirty page often holds few changed bytes, so records must
store differences. And 600 fields of a changing 600 KiB picture are 351 MiB
before packing, so on these machines **the history is made of changes, not of
keyframes**. A better keyframe alone would not solve it.

## 2. Pages that still have their origin

- **O1. Origin.** The origin of a page is zero in a `Volatile` or `Durable`
  block, and the page of the base image in a `MediaBacked` block.
- **O2. Stamp 0** means: this page has held its origin since the block was
  built. `MemBlock::new` and `media_backed` start with 0 instead of 1. Every
  write stores `sync`, which is at least 1, so the write path has no new work.
- **O3.** `Synced::new` and the rebase of the counter set a stamp to 1 only if it
  is not 0. A page never goes back to 0: another consumer would miss the change.
- **O4. Writing zero to an origin page** through `fill` in a block without a base
  does nothing and leaves the stamp. So an allocator may clear a range that was
  never used.
- **O5. An image in a slot** has one bit for each page: "origin". A full copy
  between two origin pages does nothing. A full copy of an origin page into a slot
  only sets the bit, and the bytes of that page in the slot then mean nothing. A
  full copy of one into the machine writes the origin, with a stamp.
- **O6. File.** The encoder writes the bit 0, or no cells, for an origin page
  without reading it. The decoder leaves an origin page alone when the file says
  origin. **The bytes are those of today**, for every machine.
- **O7. Hash.** The digest of an origin page is computed from a constant page of
  zeros or from the base. The value is the same. ADR-0003 §7 does not change.
- **O8. Positional** stays as it is, with every byte. Its fixed length is a
  promise to libretro and netplay. No path of ours makes one for each field or on
  a timer when the blocks are larger than 4 MiB in total.
- **O9. Host memory.** A block and a slot image are allocated zeroed and touched
  only where O2 to O6 touch them. On the desktop hosts such memory is not
  committed before the first write; step 0 checks that on Linux and macOS.
- **O10. Changed back to origin.** A page that was written and is zero again is
  found by reading it, as `put_file` does today. Only pages with a stamp above 0
  are read.
- **O11. An empty socket.** The `Durable` block of a socket with no unit in it
  (ADR-0070 T6) is all origin, so it costs its bits and stamps and not its length.

`needs_block_wire` expands a block to its full length on a load
(`file_wire`). A block that can be large must not ask for it. Its check reads
the block in the validation of the family instead.

### 2.1 What an arena must do

For the Zeebo, and any other block that is an allocator's memory:

1. The capacity is a value of `Config`, so it is in the identity. The block has
   that length.
2. It starts at zero under every power-on profile. It is our allocator's memory
   and not a chip whose power-on content is unknown.
3. The table of the allocator is outside the arena, in scalars or a small block.
   No header is written into free space.
4. Placement is by lowest address first. That is deterministic, and it keeps the
   used pages together.
5. A freed range is filled with zero before the call returns.
6. Offsets and lengths are checked on load, before anything is changed.

An arena of 160 MiB with 4 MiB in use then costs 4 MiB and its tables, in the
file, in the mirror and in time: 320 KiB of stamps, 5 KiB of bitmap, 320 KiB of
digests if a hash is kept (*computed*). The scan of 40,960 stamps for each
consumer and cut is the one cost that follows the capacity. It takes 0.06 ms
(*measured*, B4), below the limit of 0.1 ms, so there is no summary of the stamps.
That time was taken under load, and the run on a quiet machine must confirm it.

### 2.2 Power-on content of real memory

`PowerOn::byte` gives noise under the default profile `Seeded`. In 16 MiB of
memory that a game never touches, the noise is saved in every file and no codec
can shrink it. None of the new large crates fills its memory today, and none has
a state yet, so this is the time:

- **F1.** A block of hardware RAM of **1 MiB or more** in a **new** family takes
  its fill from `PowerOn::page_byte`. It is the frozen function of ADR-0003 §9 with
  the offset reduced to `(offset & !4095) | (offset & 63)`: 64 bytes that differ
  for each page and repeat inside it. The table below names the blocks. A machine
  crate that fills one of them with `PowerOn::byte` changes before or with its
  first identity vector.
- **F2.** Reads of memory that nobody has written still differ by address and
  seed, and deflate shrinks such a page to about 100 bytes (*computed*).
- **F3.** Families that already have an identity keep their fill. It is identity.

| Family | Blocks of F1 | Note |
| --- | --- | --- |
| Saturn | the two work RAMs, 1 MiB each; a RAM cartridge | video, sound and disc RAM are below 1 MiB |
| PlayStation | main RAM, 2 MiB; video RAM, 1 MiB | it has a state on main, with the profile `Zeros`. `page_byte` gives zero there too, so using it moves nothing |
| Nintendo 64 | RDRAM, 4 or 8 MiB, and its ninth bits | the block of ninth bits follows its data, also at 512 KiB |
| Dreamcast | main 16 MiB, texture 8 MiB, sound 2 MiB | |
| Pippin | system RAM, video RAM of 1 MiB | |
| CD32 | Chip RAM, 2 MiB; expansion RAM, if a profile has it | |
| FM Towns Marty | main RAM, 2 MiB | video RAM of 512 KiB and smaller blocks use `byte` |
| Zeebo | none so far | the heap and the OpenGL ES memory are arenas (§2.1) and start at zero; real RAM that a later milestone adds is under F1 |

The CD-i is not in the list: its banks are 512 KiB each. Save memory, which is
`Durable`, is never under F1: ADR-0003 §9 says what it holds.

## 3. The history: one mirror and undo records

### 3.1 Form

- **H1. The mirror** is a `Slot` (ADR-0003 §5) that holds the newest cut.
- **H2. A record** holds what turns one cut into the cut before it: the cut's
  time, the exclusive-or of the scalars in positional encoding, and for each
  page that differs its block, its number and the exclusive-or of old and new.
- **H3. Capture.** For each page that is stamped since the mirror's last save:
  compare with the mirror. Equal pages are skipped. Others put the difference
  into the record and are copied to the mirror. A renderer that draws the same
  picture again therefore stores nothing.
- **H4. Going back** by *n* cuts applies the newest *n* records to the mirror and
  then loads the mirror. The load copies the pages the machine wrote since the
  capture and the pages that the records touched. The rest keeps its stamp.
- **H5. After going back,** the mirror equals the machine. The next capture is an
  ordinary one. There is no fork and no new full copy.
- **H6. Dropping the oldest cut** drops one record. Nothing depends on it.
- **H7. Joining** two neighbouring records: pages in both are combined by
  exclusive-or, and the others are kept. The result goes from the newer end to
  the older end in one step.
  - Every 4th cut also gets one joined record for the 4 cuts before it, every
    16th one for 16 and every 64th one for 64. Going back uses the longest that
    does not lead too far, so no jump of up to 600 cuts takes more than 25
    records once the worker has joined them. The single records stay, so each cut
    can still be reached.
  - The worker joins them in the job that packs the cut. When that job is lost,
    going back uses the shorter records.
- **H8. Packing** runs on the worker as today, and a late or lost result changes
  only the size, and how many records it takes to go back far (H7). The codec is `lz4_flex` (MIT, Rust), on the whole record at once.
  The present one (`rewind::pack`) finds runs of one byte, and the difference of a
  picture with 16-bit pixels has few of them: on synthetic pictures `lz4_flex`
  leaves a fifth to a twelfth of its size for a fifth to a ninth of its
  instructions (*measured*, B7). When every word of a page changed at random, no
  codec saves anything, and a record that does not shrink stays raw.
  - It packs the history in memory and nothing else. Its output is never written
    to a file and enters no identity, so its format is not a contract. The
    envelope of §8 stays deflate.
  - Only the safe encoder and decoder are used. The unchecked ones need a measured
    row that misses the budget without them.
  - The pictures of B7 repeat inside a page, which favours it. The ratio is
    measured again on the first real family of step 5, before the run-length codec
    is deleted.
- **H9. Trust.** Records never leave the process and are not validated like a
  file. A record that does not unpack ends the history. The mirror is dropped
  with it, and the running machine is untouched, because the load comes last.

### 3.2 Contract

```rust
// top-state
/// The way from one cut of a slot back to an older one: the exclusive-or of the
/// scalars, and of each page that differs.
pub struct UndoRecord { /* from, to, scalars, places, bytes */ }
impl UndoRecord {
    /// One record for two neighbours (H7).
    pub fn join(&self, older: &Self) -> Result<Self, StateError>;
}
/// `save`, with the way back to what the slot held before. Equal pages are not
/// in the record.
pub fn save_with_undo<S: Stateful>(m: &mut Synced<S>, slot: &mut Slot<S>)
    -> Result<UndoRecord, StateError>;
/// Apply a record to a slot, or change nothing. Its pages are marked, so that the
/// next `load` copies them even if the machine has not written them.
pub fn undo<S: Stateful>(m: &Synced<S>, slot: &mut Slot<S>, record: &UndoRecord)
    -> Result<(), StateError>;
impl<S: Stateful> Slot<S> {
    /// Pages that are not origin. What the slot costs in host memory.
    pub fn committed_pages(&self) -> usize;
}

// top-session, in place of `Ring<P>`
pub struct History<S: Stateful, P> { /* mirror, records, pictures, budget */ }
impl<S: Stateful, P> History<S, P> {
    pub fn capture(&mut self, m: &mut Synced<S>, picture: Option<Arc<P>>) -> Captured;
    /// To the newest kept cut at or before `cut`.
    pub fn back_to(&mut self, m: &mut Synced<S>, cut: Time) -> Result<Time, StateError>;
    pub fn cuts(&self) -> impl Iterator<Item = Time>;
    /// Drop every record and keep the mirror: no way back from here.
    pub fn forget(&mut self);
    pub fn set_budget(&mut self, bytes: usize);
}
```

`forget` is for ADR-0070 U13: a change of unit or floppy ends the history. The
mirror stays, so the next capture is an ordinary one and not a first copy.
Anchors are records too and go with them; the session takes a new one there.

`RuntimeRewind::rewind(fields)` stays and means the newest kept cut at least that
many cuts of the field grid back. The bench (ADR-0040 §2.9) and movies go back by
cut.

### 3.3 One mirror, several users

| User | Needs | Gets |
| --- | --- | --- |
| Rewind | the newest cut | the mirror and the records |
| Fault recovery: `System::run_until` saves a slot before each run of a composition whose drive can stop | the cut at which the run starts | the mirror. It stands there already, so a page is copied only if the session wrote it after the capture (M2) |
| Run-ahead of one frame | the confirmed cut | the mirror. The save copies no page. The load copies what the hidden frame wrote |
| Anchor of ADR-0068 | an old cut with its hash | a kept cut (§6) |

- **M1.** The mirror only ever holds a confirmed cut. A hidden frame never saves
  into it. A second hidden frame on a machine with fault recovery needs a second
  slot; §7 does not offer that for large machines.
- **M2.** A run can end inside a field, and the host can change the machine at a
  cut after the capture: an input, a cheat, a disc. A recovery point must hold
  that change. So a user that needs the present state brings the mirror to it,
  and the closed cut stays within reach. The slot does this itself: after
  `Slot::hold`, each `save` keeps the pages of the held cut that it replaces, once
  for each page. The capture at the next field boundary (`save_with_undo`) leads
  back to the held cut and closes it. The list has only field cuts.
- **M3.** With rewind off, the mirror exists only if another user needs it.

### 3.4 Pictures

A family that can draw a field from the restored memory stores no picture with a
cut. That is expected of every family of §1.2: after going back, the session
draws one from the frame buffer, or for the Saturn from the video memory. A
raster effect inside the field can be missing in it. It is shown through
`restored_picture` until the next field and is never evidence: it gets no digest.

Other families keep their packed pictures. The 1.4 MB cuts of #2313 are most
likely pictures: a user state there is 66 to 182 KiB. #2354 packs them, and that
issue closes with a census run, not here.

### 3.5 Compared

| Design | Capture | One step back | Ten seconds of a 26 MiB machine, before packing |
| --- | --- | --- | --- |
| Keyframe every 60 cuts, today | a full copy each second | keyframe, up to 59 deltas, full decode | 286 MiB and the changes |
| Longer key interval | the same hitch, less often | up to several hundred deltas | less, but the oldest whole group stays |
| Shared pages with a table for each cut | changed pages | changed pages | 26 MiB and whole changed pages, not differences |
| **Mirror and undo records** | changed pages | changed pages of one cut | 26 MiB and the differences |

## 4. Memory that a renderer writes, and extra bits

- **R1. A cut sees settled memory.** ADR-0068 Q3 item 6 draws and merges every
  queued job before a run call returns. A capture happens only at a canonical cut
  after that, so it needs no lock and knows no thread. For overlapped jobs
  (ADR-0068 §3.3) the run call also waits. If the output is not yet visible at the
  cut, the family keeps what is needed to finish it in its state. No thread or job
  is ever part of a cut. How a family does it belongs to step 11 of ADR-0068. For a
  GPU engine with authority the run call waits too.
- **R2. Stamps.** All merged bytes go through `MemBlock`. A band writes the rows
  it changed, not the whole buffer. A range that is too wide is correct and costs
  time: H3 finds the pages equal.
- **R3. Not state:** surfaces on a GPU, decoded textures, band copies, the queue.
- **R4. Extra bits** are a block of their own with the next key on the same path,
  eight to a byte. The Nintendo 64 gets 8 MiB and 1 MiB. Storing nine bits in a
  sixteen-bit cell would double the machine.
- **R5.** One write changes both blocks in the same call. A page of ninth bits
  covers eight pages of data, so sequential writes add one page in eight. The
  family may skip the store when the bit already has its value.
- **R6.** The capture order of blocks is path and key, as everywhere. No rule
  says that two blocks are related; the composition's `validate` does not need it,
  because every value of a ninth bit is legal.

## 5. One budget

### 5.1 What counts

`HISTORY_BYTES` replaces `PlaybackConfig::REWIND_BYTES` and keeps its value,
512 MiB for each running game, shared equally by the seats of a bench. It counts:
the committed pages of the mirror, all records, pictures, anchors, and the slot
behind "undo load". The machine itself is not in it.

A new setting, **Rewind memory**, offers 128, 256, 512, 1,024, 2,048 and
4,096 MiB. It does not follow the memory of the host by itself, because then the
same game would behave differently for no visible reason.

### 5.2 How it gives way

In this order, each only when the step before is not enough:

1. **Coarser.** In the part older than the newest 120 cuts, which are two
   seconds or more (§5.3), the joined record of four cuts (H7) takes the place of its parts,
   oldest first. The three cuts between go, with their pictures. The worker has
   joined that record already, so this costs the core thread no work. A group
   whose job was lost or late stays as it is. This saves memory where the same pages
   change again and again, which is what a frame buffer does.
2. **Shorter.** The oldest records go.
3. **Off.** If the mirror and one second of records do not fit, rewind stops and
   its memory is freed.

A cut further back may then be up to three fields earlier than asked, and a held
rewind waits for as many fields as it went back, so its speed stays the same.

A bench does step 2 and 3 only, because its machines must keep the same cuts. So
does a session with a movie, which knows its own cuts. They say it with each
capture (`RewindCapture::keep_every_cut`).
Anchors (§6) are not joined away and not dropped. They exist only while the
player uses the GPU engine with authority.

### 5.3 Time

The budget does not protect against a slow capture. The runtime measures each
capture with the host's clock; that clock never reaches the machine. A window of
120 captures is slow when its 99th percentile is above 10 % of a field. After two
slow windows in a row, the session captures every second field; after two more,
every fourth; after two more, rewind stops. One slow window alone changes
nothing, because a single pause of the host can cause it. Rewind tries again when
the player changes a rewind setting or starts the game, not by itself, so it never
flips back and forth. The kept cuts depend on the host; the content of a cut does
not.

The driver makes the capture of every field that a run returns to it, so it can
measure and space all of them (#4398). A session keeps a cut by itself in two
cases only. One is a history that holds no cut, as after a load or a power
cycle: it takes the cut at which the machine stands. The other is a field that
ends inside a debugger run and does not return to the driver.

**On a bench** the guard acts for the whole bench. Every machine is measured by
itself, against its own field, and the one with the slowest captures sets the
spacing for all, as §5.2 does for memory. The machines count the same cuts, so a
spaced bench captures all of them at one turn: the last one before a machine
would run more fields than the spacing since the cut before. After a change every
machine is measured afresh. When rewind stops, it stops for the whole bench
(#4431).

### 5.4 Defaults

| Family | Rewind when the player has not chosen |
| --- | --- |
| On main today, Neo Geo CD included | on, 10 seconds, as today |
| New, 4 MiB of blocks or less | on, 10 seconds |
| New, more than 4 MiB | off until its row of §5.5 passes, then on, 10 seconds |

"Blocks" is the capacity, known when the machine is built. The setting
`rewind_enabled` keeps its key and values. Absent now means the default of the
family; `true` and `false` mean what they say for every family. So a player can
switch on rewind for an unmeasured family, and §5.2 and §5.3 protect the game.
Pippin decision D14 becomes the third row.

**Live.** Seconds, budget and the switch act at the next field. A smaller budget
gives way at once by §5.2. A larger one keeps what exists and lets it grow.
Nothing restarts the game.

### 5.5 The row a family owes

Measured in play on two hosts, x86-64 and ARM64, over at least 1,200 fields:
pages stamped and pages changed for each field (median and 99th percentile),
record size after packing, capture cost, seconds that fit in 512 MiB.
**Pass:** capture at the 99th percentile is at most 5 % of a field, and at least
five seconds fit. The row goes into the family's module header.

**State on 2026-12-25.** No family has its row yet.

| Family (§1.2) | State | Row |
| --- | --- | --- |
| Neo Geo CD | its session has a history | [x86-64 disc measurement](../../crates/top-session/src/ngcd.rs) meets both limits. Gameplay confirmation and ARM64 remain open (#4428) |
| Nintendo 64 | has a session, without a history | when the session gets one |
| Dreamcast | has a session, without a history; work paused | when the session gets one |
| FM Towns Marty, Saturn, Pippin | a machine crate, no session | when the session gets a history |
| Zeebo | no machine crate; work paused | when the session gets a history |

For Neo Geo CD there are two **synthetic** programs only, 700 fields each on
x86-64 (#4254). A capture took 0.27 % of a field on average with the program that
writes few pages and 0.67 % with the one that writes many. That is not play, and
no 99th percentile was taken, so it does not fill the row.

**Measurement note, 2026-12-28 (#4428).** The Neo Geo CD session header
now records the synthetic control from #4691 and a release run with a stock
CDZ and disc A. Over 1,200 fields on x86-64, p99 capture took 4.666 % of a
field. All 20.134 seconds fit in 512 MiB. The 200.722 seconds in the table
are a projection from that sample. The disc program responded to input in
each third, but the interval has no independent gameplay confirmation.
No authorized ARM64 host had the disc. The two-host test remains open
and the existing ten-second default in §5.4 stays in effect.

### 5.6 What the desktop says

One line on the settings page that holds the rewind switch, from the running
game, in place of the estimate and its warning. Without a running game there is
no line. The two forms about memory end in another way when **Rewind memory** has
its largest value, so the player is never told to raise what cannot be raised:

| State | Text |
| --- | --- |
| Full | Rewind keeps the last 10 seconds of this game (140 of 512 MiB). |
| Given way | Rewind keeps only the last 6 of 10 seconds of this game. Raise Rewind memory to keep more. |
| Given way, largest value | Rewind keeps only the last 6 of 10 seconds of this game: the memory limit is reached. |
| Off by default | Rewind is off for this console until you turn it on: it may slow the game down. |
| Stopped for memory | Rewind stopped: this game needs more memory than Rewind memory allows. Raise it to try again. |
| Stopped for memory, largest value | Rewind stopped: this game needs more memory than rewind can use. |
| Stopped for time | Rewind stopped: it was slowing this game down. Change a rewind setting to try again. |

Coarser steps are part of the form "given way" and are not explained.

## 6. Anchors of ADR-0068

ADR-0068 §6.4 keeps three slots of a Dreamcast, 78 MiB, besides whatever rewind
keeps. Both are history of the same machine.

- **A1.** An anchor is a kept cut of §3 with its state hash and the host events
  that follow it. It is no longer a slot of its own.
- **A2.** When the visible history is shorter than the oldest anchor, the records
  between two anchors are joined into one. It holds each page that changed in
  those 600 fields once. Three of them can never be larger than three images, so
  78 MiB is the upper bound for a Dreamcast and not the price.
- **A3.** The repair takes the mirror back to the oldest anchor (H4) and compares
  its hash with the stored one **before** the load into the machine, as in H9. A
  wrong hash means damaged history: the session says so, does not replay, and the
  running machine is untouched. Otherwise it loads the mirror and replays. Going
  back uses up the records, so the later anchors are no longer cuts then. Their
  hashes, and all host events up to the present, survive `back_to` until the
  replay ends, because ADR-0068 A5 item 2 compares each of them.
  `top_state::hash_slot` hashes a slot without a machine and gives the value of
  `hash` at the same cut (L7).
- **A4.** The spacing of 600 fields and the count of three stay provisional. They
  are constants of the history now. The limit of 30 seconds of replay stays with
  ADR-0068.
- **A5.** With the authority of the GPU on, anchors are paid before visible
  history. If the mirror and three anchors do not fit in the budget, the session
  does not offer the engine. That is the last sentence of ADR-0068 A6 with a
  number in it.
- **A6.** ADR-0068 F3 is unchanged: it goes back to the newest kept cut.
- **A7.** When the player rewinds or loads a state, the anchors and the events
  after that cut go. If no anchor is left, the landing cut becomes the first one.
- **A8.** With the authority of the GPU on and visible rewind off (§5.2 step 3 or
  §5.3), the mirror and the anchor captures go on.

## 7. Run-ahead and rollback

The gate of ADR-0003 §11 stays. It is measured from end to end at the 99th
percentile on both hosts.

- **S1.** A family with more than 4 MiB of blocks does not list a run-ahead
  option before its row passes the gate. After that it may list **one** frame.
  More needs a second slot (M1) and its own row.
- **S2.** The copies are the small part. With the shared mirror, one hidden frame
  costs the pages it wrote, once. The whole frame runs twice, with its drawing
  (ADR-0068 P3). A family that needs more than half of a field for one frame
  cannot pass.
- **S3. A rollback window** is the mirror and its newest records, and not one slot
  for each frame. For a Dreamcast, nine slots are 234 MiB, and each save copies
  the pages of nine frames. The mirror is 26 MiB, and each save copies the pages
  of one.
- **S4.** No large family offers rollback before a row for eight replayed frames
  in one display interval passes. Until then its netplay is lockstep with input
  delay, which copies no state.
- **S5. Joining a netplay session** transfers a positional image. The transport
  packs it. An empty arena packs to 64 bytes for each page with the present codec.
- **S6. libretro.** `NORMAL` is the File form in a buffer of `size_bound`, which
  is the capacity. A frontend that asks for run-ahead or rollback contexts gets a
  correct positional image at full cost, or a token where it has registered for
  managed states (ADR-0003 §5.4).

## 8. Files

- **Z1. The File form does not change.** `docs/specs/STATE-FILE-FORMAT.md` keeps
  container version 2. An empty arena of 160 MiB is a block chunk of about 5 KiB
  (*computed*).
- **Z2. An envelope** for user slots on disk, written by `top-runtime`
  (`crates/top-runtime/src/slot.rs`):

  ```
  sealed := "TOPZ" version:u16 codec:u8 zero:u8 file_len:u64 file_xxh64:u64
            front_len:u32 front frame*
  front  := a `TOPWRAP` envelope of `top-session` with no file
  frame  := raw_len:u32 packed_len:u32 packed          raw_len is at most 1 MiB
  ```

  All integers are big-endian. `version` is 1 and `codec` 1 is raw deflate
  (RFC 1951). The frames together give the slot. `packed_len == raw_len` means a
  stored frame. A slot is a File image with its own `META` and `THMB` chunks, or
  any other file of a session inside a `TOPWRAP` envelope
  (`crates/top-session/src/state.rs`).
- **Z3. The front** lets the slot list read about 21 KB and not the whole file. It
  has one form for both kinds of slot, and the function that lists a slot reads
  it. After unpacking, its number, content hash, label and picture must equal
  those of the slot, or the file is refused.
- **Z4. Codec: deflate through `flate2` with `zlib-rs`.** It is already in
  the build (`top-content`), is Rust only, and has the licences MIT or
  Apache-2.0 (`flate2`) and Zlib (`zlib-rs`). Unpacking gives the same bytes on
  every platform, because the format defines them. Packing may give other bytes in
  another version of the library, so **nothing may compare or hash packed bytes**.
  Level 1, on up to four host threads, which take whole frames, and never on
  the core thread.
- **Z5.** Movie anchors keep hashing the File image (`xxh64` in
  `driver/movie.rs`), before it is sealed and after it is opened.
- **Z6. Who writes and who reads.** There is no constant for each family. The
  writer seals when the slot is longer than 1 MiB, for every family, and
  writes plain `TOPS` otherwise. So the Neo Geo CD gets small slots too. One
  function in `top-runtime` opens both, by the first four bytes, and every reader
  goes through it: the load command, the slot list of the desktop, the load of a
  slot into a seat of a bench, `top-run`. The desktop packs a slot as it writes
  it. A state that a script or a tool writes stays plain, and so do the images
  inside a bench file, a movie and a recovery point. Name and extension of a slot do not change. Golden files
  are File images and do not move. A test that compares a slot compares the opened
  image. An older build cannot open a sealed slot.

  `tools/top-run` reads slots too and depends on `top-runtime` already, so it
  uses the same function. The one exception is the libretro core: it does not
  depend on `top-runtime`, its states come from the frontend, and they are plain
  images in both directions.
- **Z7. Limits.** `file_len` may not be above 256 MiB. That is one limit for every
  machine, because neither the list nor the driver knows the `size_bound` of a
  session. The buffer grows with the frames and not with `file_len`. A frame that
  unpacks to another length is refused. All of this comes before the machine is
  touched, and the session still checks the image against its own bound.
- **Z8.** Memory of a save: the File buffer has the length of the bound, and only
  the used part is touched. It is returned shrunk.

| Codec | Why not |
| --- | --- |
| `zstd` | the crate in our lock file builds C code; the Rust port in it is a pre-release |
| `lz4_flex` (MIT, Rust) | larger files. It packs the history instead (H8) |
| Our own codec | a run-length code does nothing for code and textures |
| None | a Dreamcast slot would be up to 26 MiB, ten slots 260 MiB for each game |

## 9. Order of work

Each step is one pull request, except 5 and 10, and leaves main green.

| # | Content | Touches | What proves it |
| --- | --- | --- | --- |
| 0 | Benchmark of the present code: §10 | an example in `top-state` | the table of §10, as the first amendment here |
| 1 | Origin pages: O1 to O7, O10 | `top-state` | golden files and hashes unchanged; a machine with origin pages equals one with all stamps 1, for every consumer; §10 again |
| 2 | `PowerOn::page_byte` | `top-state` | golden vector. **Before the first state of a large family** |
| 3 | `save_with_undo`, `undo`, `UndoRecord::join` | `top-state` | random writes, saves and steps back against a full copy without stamps; `hash_slot` equals `hash` (L7) |
| 4 | `History`, used by Neo Geo CD | `top-session` | old ring and new history give equal states at every cut; the cost table before and after |
| 5 | The other native sessions, one pull request for each family or for each group that shares a session file. `Ring`, `positional_delta` and `positional_checkpoint` go with the last | `top-session`, `top-core` | the rewind tests of each family, unchanged |
| 6 | Budget, defaults, time guard (on a bench: #4431), setting, the sentence | `top-runtime`, `top-app`, `top-ui`, locales. Needs the desktop turn | tests with an injected clock and small budgets; each setting applied during play |
| 7 | Fault recovery and run-ahead use the mirror. Neo Geo CD first, then Mega CD, 32X CD and Mega LD; the other drives when their sessions have a history | `top-state`, `top-session` | run-ahead hashes unchanged; a disc fault in a hidden frame |
| 8 | The envelope, for every slot above 1 MiB | `top-runtime`, slot reading in `top-app`, the format document | round trip, hostile input, plain files still load, both sides of 1 MiB |
| 9a | Coarser steps (the joined records of H7 come with step 4) | `top-session` | a joined history reaches the same states |
| 9b | Anchors. They land with the pull request that opens step 14 of ADR-0068, their first user, and §6 is the contract | `top-session` | acceptance test 11 |
| 10 | One row of §5.5 for each large family. None is written yet; §5.5 says who owes one | the family thread | the row |

The order at the start is 2, 0, 1, 3: step 2 depends on nothing and the new
families wait for it. Step 8 needs none of the others. The ring for foreign libretro cores
(`hosted_rewind.rs`) stays: their states are opaque bytes without stamps.

## 10. Measurements that are missing

Step 0 fills this table with instruction counts, and with clock time where memory
speed is the question. Sizes are 8, 16, 32 and 160 MiB. A clock time is the
smallest of five runs and says under which load it was taken; a row marked "under
load" is measured again on a quiet machine.

| # | Case | Answers |
| --- | --- | --- |
| B1 | First save into a slot; full positional image | §1.1 |
| B2 | Save with 150 pages stamped (a picture), 1,000 and 3,000 (a scattered heap) | cost of a stamped page, H3 |
| B3 | The same with all stamped pages equal | what H3 saves |
| B4 | Scan of the stamps with nothing written | §2.1, the summary |
| B5 | File save and load, full and with 4 MiB of 160 used; hash, first and next | O6, O7 |
| B6 | Committed host memory after building, saving and loading an empty 160 MiB block, Linux and macOS | O9 |
| B7 | Codec on differences of synthetic pictures: a scroll, a fade, noise | H8, `lz4_flex` or not |

Not measurable before a family runs a game: how many pages a real field stamps.
That is §5.5. No number of this ADR that depends on it is more than a bound.

Two runs are owed (2026-12-25): the clock times on a quiet machine, which must
confirm the scan of the stamps (B4), and B6 with the cost table on macOS. The Mac
is closed to checks at present. Until then every clock time here is one "under
load", and nothing is claimed for macOS.

### 10.1 First results, 2026-12-24

Taken with `large_state` (an example in `top-state`) on the code before step 1:
`x86-64`, Linux, release build, one thread. Instructions are user-space ones.
Clock times are the smallest of five runs **under load** (load average 45 on 12
threads) and will be taken again on a quiet machine. macOS is still missing.

| Case | 8 MiB | 16 MiB | 32 MiB | 160 MiB |
| --- | ---: | ---: | ---: | ---: |
| B1 save into a new slot, whose memory the host commits here, ms | 1.6 | 4.4 | 21.6 | 123 |
| B1 positional image, into memory in use, ms | 1.0 | 2.4 | 4.2 | 50 |
| B4 save with no page stamped, ms | 0.02 | 0.02 | 0.02 | 0.06 |
| B2 save, 150 pages, ms | 0.04 | 0.04 | 0.05 | 0.09 |
| B2 capture as in H3, 150 pages, ms | 0.06 | 0.07 | 0.08 | 0.11 |
| B2 save, 1,000 pages, ms | 1.1 | 1.1 | 1.0 | 1.9 |
| B2 capture as in H3, 1,000 pages, ms | 1.8 | 1.5 | 1.6 | 3.5 |
| B2 capture as in H3, 3,000 pages, ms | | 4.3 | 5.4 | 7.4 |
| B3 capture, 1,000 equal pages, ms | 0.7 | 0.7 | 0.7 | 1.2 |
| B5 file save, full, ms | 2.9 | 5.7 | 14 | 125 |
| B5 file load, full, into memory in use, ms | 2.8 | 5.7 | 13 | 112 |
| B5 first hash, ms | 1.0 | 2.3 | 4.7 | 32 |
| B5 next hash, 150 pages, ms | 0.09 | 0.14 | 0.13 | 0.54 |

| Instructions for one more stamped page | Save | Capture as in H3 | Capture, equal |
| --- | ---: | ---: | ---: |
| 16 MiB, from 150 to 1,000 pages | 420 | 2,033 | 601 |

| 160 MiB with 4 MiB used | Instructions | ms |
| --- | ---: | ---: |
| File save | 1,804,892,357 | 173 |
| File load | 15,671,314 | 39 |

B6, Linux: a block, a slot and a file buffer of 160 MiB take no resident memory
when they are built, and writing the file takes none. The first save into the slot
takes 160 MiB, and so does the file load.

B7, 153,600 bytes of the difference of two synthetic pictures of 320 × 240 × 16,
packed page by page:

| Difference | Present codec, bytes | `lz4_flex`, bytes | Present codec, instructions | `lz4_flex`, instructions |
| --- | ---: | ---: | ---: | ---: |
| Scroll by 1 pixel | 60,389 | 12,285 | 2,733,502 | 517,240 |
| Scroll by 16 pixels | 103,954 | 12,158 | 3,648,814 | 516,421 |
| Fade by one step | 128,639 | 10,648 | 4,473,806 | 583,273 |
| Noise | 154,800 | 154,275 | 5,050,395 | 550,064 |

The pictures repeat inside a page, which favours `lz4_flex`.

What follows:

- The estimate of 1 to 3 ms for 1,000 changed pages holds up to 32 MiB; at 160 MiB
  it is 3.5 ms. A picture of 150 pages costs 0.1 ms, which is no problem. A
  scattered heap of 1,000 pages costs a tenth to a fifth of a field and would not
  pass §5.5. The plain copy alone is more than half of that, so moving the
  comparison to the worker would save the smaller part. H3 stays on the core
  thread until a family's row says otherwise.
- The file save of an almost empty block is the worst case of today: it reads 160
  MiB of zeros twice, byte by byte. Step 1 removes that.
- The scan needs no summary.

### 10.2 Step 4 on Neo Geo CD, 2026-12-24

The bar was a capture at most 0.3 % of a field dearer than the old ring's, and no
jump back more than 10 % dearer. Two rows of the program that writes many pages
missed it and were accepted by the guardian: a capture costs 0.341 % more, and
going back 200 cuts 14.9 % more. The table is in pull request #4092. The
follow-up drops one copy of each changed page and joins records at closer
distances; its bar is the original one.

The follow-up (#4254) met it. On the program that writes many pages a capture
costs 0.18 % of a field more than the old ring's (0.24 % against the ring's lower
mean of the run before), and on the one that writes few it costs less than the
ring's. Going back 1, 60, 200 and 600 cuts is cheaper than the ring in every row.
The history holds 2.4 and 5.9 MB, 1.3 and 1.2 times what #4092 held.

### 10.3 The codec on real programs, 2026-12-25

H8 asked for the ratio on the first real family of step 5. Two Neo Geo cartridges
ran on the MVS board from power-on without input for 3,600 fields. Each field gave
one undo record, packed with both codecs. Means for each field, in bytes:

| Program | Record | `lz4_flex` | Run-length codec |
| --- | ---: | ---: | ---: |
| A | 124,229 | 20,423 (16 %) | 47,468 (38 %) |
| B | 130,080 | 17,935 (14 %) | 45,419 (35 %) |

In the last 1,800 fields a record is about 177,000 bytes and packs to 32,000. A
field changes 131,000 to 160,000 bytes there (median). `lz4_flex` was the larger one
in 11 of the 3,600 fields of each program, all in the first ten seconds. The
run-length codec went with the old ring, in the last pull request of step 5. The
ring for foreign cores packs with `lz4_flex` too, and the codec for picture
pixels (`picture_codec.rs`) stays.

The archives by SHA-1: A `cc3c8f501ecb0365e5fe20080da2e908da404c17`,
B `6b5efc7d62c41a996944df2f768e2230bfd563df`.

## 11. What changes for families on main

| Family | Saved bytes | Behaviour |
| --- | --- | --- |
| All | none: File image, positional, hash, schema digest and identity are equal. A slot above 1 MiB is sealed (Z6) | step 5 replaces the memory form of rewind. Same cuts, less memory for machines with large blocks |
| Neo Geo CD | none in the image; its slots are sealed | no copy of 7.25 MiB each second |
| Cartridges with a writable media image | none | a changed page costs one page in the history, not the whole patch |
| Machines with a drive | none | recovery copies nothing at the start of a run |

Movies hold no history and no budget. A movie played on another host may have
other kept cuts to go back to; what it plays is the same.

## Consequences

- A capture costs what the field changed. The size of the machine matters once,
  for the first copy, which happens at the start of play.
- Host memory: one more machine for the mirror. Today the keyframes take several.
- One history is a single chain. A defect in a record damages all older cuts. H9,
  the hash at anchors and the tests of step 3 are the answer to that.
- H3 reads the live page and the mirror and writes twice. For 1,000 changed pages
  that is 1.5 to 3.5 ms (*measured*, under load).
- **Savestate identity:** none. **Determinism:** no input of the machine depends
  on the budget, the clock or a page's origin.

## Alternatives considered

| Alternative | Why not |
| --- | --- |
| A block whose length is part of the state | Ruled out on 2026-12-24. It would make buffer bounds, the schema digest and slots depend on the run |
| A sparse positional form | Its length must be fixed (ADR-0003 §5.1) |
| A new File form for blocks, "page equals its fill" | An identity change for a file that §2.2 already makes small |
| Pages of 64 KiB for large blocks | Fewer stamps, but a scattered heap would copy sixteen times as much |
| Compress in `top-state` | A dependency or a large codec in the core, and the libretro form must stay plain |
| Leave frame buffers out of the state and draw them again | The guest reads them, and the commands that made them are gone |
| A budget that follows the free memory of the host | The history would change while another program runs |
| Rewind on by default everywhere, with only the time guard | The first thing a player of a new console sees would be the hitch |
| Slots for anchors, as ADR-0068 has it | Two histories of one machine, each with its own budget |

## Acceptance tests

1. Golden files, positional images and hashes of every family are byte for byte
   the same before and after steps 1, 3, 5 and 7.
2. For random writes, fills with zero, saves, loads, imports and a rebase of the
   counter, each consumer with origin pages equals a full copy without stamps.
3. A block of 160 MiB with 4 MiB used gives a File below 4.1 MiB. Saving, loading
   and capturing it commit less than 16 MiB beyond the block's own pages.
4. Going back by 1, 59, 60, 61 and 599 cuts, then forward with the same input,
   gives the hashes of the first pass. So does going back twice.
5. A joined record leads to the same state as its parts.
6. A field that stamps pages and leaves them equal adds no page to the history.
7. With a budget that halves during play, the count never exceeds it, the newest
   two seconds stay field by field while anything is left to join or drop, and the
   game does not restart.
8. An injected slow clock leads from every field to every second, to every
   fourth, to off, and the sentence follows.
9. A capture after a run with the shuffling executor of ADR-0068 §3.5 equals one
   with `Serial`.
10. A sealed file with a wrong length, hash, front or frame is refused and the
    machine's hash does not move. A plain file of any length still loads.
11. A wrong byte planted in a record between two anchors is reported by A3.

## Open questions

| # | Question | Who settles it |
| --- | --- | --- |
| L1 | Is H3 cheap enough on the core thread? | for a picture yes; for a scattered heap the row of the family says it (§10.1) |
| L2 | Does zeroed memory stay uncommitted on both desktop hosts, through `Box<[u8]>`? | Linux: yes. macOS: B6 there |
| L3 | How many pages does a real field change on each large machine? | §5.5, each family |
| L4 | Is joining worth its work, or is a shorter history enough? | settled by step 9: the records are joined for H7 in any case, and using them here is free |
| L5 | The capacity of the Zeebo's OpenGL ES arena | the Zeebo family |
| L6 | Are 5 %, 10 %, two seconds and five seconds the right limits? They are choices | the first two family rows |
| L7 | Is the root of `hash_slot` equal to `hash` at the same cut? | settled: yes. The tests of step 3 compare them at every cut, also after going back |

This text raises no question about hardware, so it files no unknown.
