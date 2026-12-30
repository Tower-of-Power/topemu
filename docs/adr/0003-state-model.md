<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0003 — State model

- Status: **ACCEPTED** (revision 3), accepted on 2026-11-30 by the
  orchestrator under the owner's delegation. Owner questions: Q21 and Q22 as
  recommended (`docs/unknowns/OWNER-QUESTIONS.md`). §16 items 3–6 at
  acceptance: `syn`/`quote`/`proc-macro2` are allowed as build-time
  dependencies of the derive crate only; pages stay 4 KiB unless P3 (E2.0)
  measures a better size before the format freezes; the state hash stays
  64 bits, and movie verification may add a wider digest in the movie
  format; v1 user saves wait for the next frame boundary, and mid-frame
  files are deferred (debugger checkpoints use the Slot form).
  Amended by [ADR-0007](0007-amendments-from-first-implementation.md)
  (proposed).
  Amended by [ADR-0013](0013-debugger-stop-and-replay.md) (accepted r2) — §10: session-lent slot for debugger replay. Amended by [ADR-0042](0042-movie-container.md) (accepted) — §10: in a movie, a turn admits no more events for a machine than its queue holds, and nothing is admitted inside a turn.
  Amended by [ADR-0071](0071-large-states.md) (accepted) — §4, §5.4 and §11: a page stamp of 0, what rewind and rollback keep, who compresses a file.
  Proposed amendment to §§2.2, 4 and 5 in [ADR-0097](0097-variable-scalar-sections.md).
  Amended by [ADR-0099](0099-runtime-clock-rate-changes.md) — §3.1: the present ratio of a switched clock is a saved scalar, not identity.
  Note of 2026-12-23 in §11: the ARM64 Rust-versus-C++ tripwire is retired.
- Date: 2026-11-29
- Author: fable-5.2 (design sub-agent). Deciders: owner.
- Independent review (second architecture voice, per
  `docs/process/AGENT-ROUTING.md`):
  `docs/research/reviews/adr-0003-0004-review-astra.md` (gpt-6.2-astra),
  verdict *accept with changes*. Revision 2 applies it. §18 maps each
  required change to the rule that answers it; §19 lists where the remedy
  differs from the one the review proposes.
- Inputs: ADR-0001; ADR-0002 r4 (§2.4, §3.6, §4.3, §6, §7, §7.1, §8, §9,
  §14);
  ADR-0006 r2 (§1.2, §1.3, §1.5, §1.6, §1.7, §2.6, §4.2);
  `docs/research/reviews/stack-review-fable.md` §3 and §5;
  `docs/research/reviews/stack-review-astra.md` (savestates);
  `prototypes/p1-scheduler/REPORT.md` (savestate section);
  `crates/top-m68000/src/lib.rs` §1.2, §2.2; `crates/top-z80/src/lib.rs` §1.1, §1.2;
  U-0010; `tools/arch_lint.py`; the crates under `crates/`.
- Companion: ADR-0004 (CPU core form). The two were written together and
  refer to each other.

**Evidence tags.** As in ADR-0002: `official`, `consensus`, `single-source`,
`unknown` for hardware claims; `placeholder` for a value chosen so the
contract is complete. One more is used here: `estimate`, a size or cost
computed from assumed figures and not measured. Prototype P3 (Fable review
§6, R4) replaces every `estimate`. Nothing in this ADR is measured: the
four foundation crates are scaffolding and P1 exercised scripted masters.

---

## 0. Decision in brief

1. **Machine state is two kinds of thing.** *Scalars*: one `Copy` struct per
   chip, with a generated codec. *Memory blocks*: byte arrays with one stamp
   per page. Every other field of a system is identity, media or derived,
   and every field is tagged with which.
2. **No unsafe anywhere in the state path, and no exception is taken.** A
   fast snapshot is a typed copy: struct assignment for scalars,
   `copy_from_slice` for pages. Nothing ever views a struct as bytes, so
   padding is harmless and is not constrained.
3. **Three forms, one definition.** *Slot*: typed, in-process, incremental;
   for run-ahead, rollback and reverse-step. *Positional*: self-contained
   bytes for the same schema; for libretro buffers and netplay transfer.
   *File*: versioned chunks with field ids; for user slots and movie
   anchors.
4. **One store on the write path, and one history per machine.** A page
   stamp is the number of the last synchronisation of *this machine's*
   history, which has a **lineage**. A consumer is incremental only inside
   the lineage it last synchronised with; everywhere else it does a full
   copy. Every import from outside restamps every page.
5. **Every write is stamped over its whole range.** A store that spans two
   pages stamps both. The host never writes machine memory through a
   pointer: memory a frontend exposes is a mirror owned by the frontend
   crate, imported through the stamping API.
6. **The state hash is a tree of XXH64 digests** over the canonical
   encoding, incremental per page, defined only at canonical cuts. A
   confirmed frame keeps its own digest; a desync is diagnosed from the
   confirmed image, never from the live one.
7. **One canonical wire schema.** Chips are addressed by a stable instance
   path, blocks by a stable key, fields by id. A load validates everything
   and then commits; a failed load leaves the machine as it was.
8. **Compatibility.** Positional bytes load only into the same schema, the
   same behaviour epoch and the same machine identity. Files carry a
   version per chip and are migrated forward. A position inside an
   instruction is a **versioned continuation**; after 1.0 a release that
   changes one must keep loading it.
9. **State holds everything a continuation needs** (§3) **and no output.**
   The effect journal, the frame and audio in progress, and observer data
   are outside it. Media selection is state; the media manifest is
   identity; media bytes are neither, and a writable media image is stored
   as a patch against its base.
10. **Derived data is tagged, dropped on every load by one counter, and
    rebuilt lazily.** A structure may survive a load only if its key covers
    every input it was built from.
11. **Power-on contents are a pure function of a seed**, by a frozen
    function with golden bytes. The seed is machine identity.
12. **Sizes** (`estimate`): 0.16 MiB (Mega Drive) to 1.54 MiB (32X CD) per
    slot. A 32X CD save and load pair is 0.75 ms at 4 GiB/s. Speculation
    is enabled per system only by a measured end-to-end budget (§11).

---

## 1. Context

ADR-0001 deferred "POD, raw + versioned encodings, dirty pages" here. Three
later documents added obligations:

- ADR-0002 §14: state must include epochs, transaction records, receiving
  records, cost ratios and remainders, dormant flags, `TiePolicy` and the
  table fingerprint. Every stop point is a legal savestate point (§5,
  guarantee 2), so a state can hold an instruction or a bus cycle half done.
- ADR-0006 §4.2: this ADR must map its encodings to the five savestate
  contexts, give one size bound that never grows between load and unload,
  define the token for managed states, and say that the effect journal is
  outside machine state.
- `docs/adr/README.md`: host-event door, power-on seed, compatibility
  policy.

Constraints: `top-core` and below are `no_std`, forbid unsafe code, use no
floats and no external crate (`tools/arch_lint.py`, `ALLOWED_EXTERNAL_DEPS`
is empty). No ROM, BIOS or memory dump may enter the repository, which
binds the test fixtures of §13.

The question the task names: how is a snapshot fast without unsafe code?
The usual answer is a `memcpy` of a padding-free `#[repr(C)]` struct seen
as bytes, which needs one unsafe cast. This ADR does not need the byte
view. §2 and §4 show why.

---

## 2. What state is

### 2.1 Five tags, and instance paths

Every field of a chip struct and of a composition struct carries exactly one
tag. An untagged field is a compile error. The first three are machine
state.

| tag | meaning | snapshot | state hash | file |
|---|---|---|---|---|
| `scalars` | the chip's scalar machine state: one `Pod` struct | copied whole | yes | fields by id |
| `mem` | a `MemBlock`: RAM, save RAM, a writable media image | pages by stamp | yes | pages, or a patch |
| `child` | another `Stateful` (a chip inside a composition) | recursive | recursive | its own chunk |
| `config` | machine identity and the media manifest, immutable after power-on | no | no; it has its own fingerprint (§3) | identity chunk |
| `derived` | anything recomputable from the other four | no | no | no |

```rust
#[derive(Stateful)]
#[state(chunk = "VDP ", version = 1)]
pub struct MdVdp {
    #[state(scalars)]        st: MdVdpState,
    #[state(mem, key = 1)]   vram: MemBlock,
    #[state(config)]         cfg: MdVdpConfig,
    #[state(derived)]        cache: MdVdpCache,
}

#[derive(Stateful)]
#[state(chunk = "MCD ", version = 1)]
pub struct McdIsland {
    #[state(child, key = 1)] cpu: M68000,      // the sub-68000
    #[state(child, key = 2)] asic: McdAsic,
    // ...
}

#[derive(Clone, Copy, Pod)]
pub struct MdVdpState {
    #[id(1)] pub hcount: u16,
    #[id(2)] pub fifo: [FifoEntry; 4],
    #[id(3)] #[range(0..4)] pub fifo_head: u8,
    // ...
}
```

- **Instance path.** Every `child` and every `mem` has a `key`: a `u8`
  from 1 to 255, unique among its siblings and never reused; a removed
  one goes into `#[retired(..)]`. The **path** of a chip is the keys from
  the system root down to it, at most four deep, padded with zeros:
  `[u8; 4]`. The main 68000 and the sub-68000 are the same type with
  different paths. A block is named by `MemId = (path, key)`.

  *Failing scenario (review 3).* Main and sub 68000 share a chunk type, and
  so do the two SH-2s. In revision 1 a file was a list of chunks keyed by
  type alone: two individually valid chunks could be swapped, by a writer
  bug or by an edit, and each CPU loaded the other's registers. Now the
  path is in the chunk header and under its checksum (§6).
- Paths and keys are wire format. Type names, field names and declaration
  order are free to change.

### 2.2 Scalars: the `Pod` discipline

A `Pod` struct is `Copy` and is implemented only by the derive.

- **Allowed field types:** `u8`..`u64`, `i8`..`i64`, `bool`, fixed arrays of
  `Pod`, nested `Pod` structs, fieldless enums with an explicit `#[repr(u8)]`
  or `#[repr(u16)]` and explicit discriminants, `Option<T: Pod>`, and the
  `top-time` newtypes (`Time`, `Epoch`).
- **Forbidden:** `usize` and `isize` (their width is the host's), floats,
  references, pointers, `Box`, slices, strings, tuples, unions, and enums
  that carry data other than `Option`. A state machine is a fieldless tag
  plus plain fields.
- **Every field has an `#[id(n)]`**, unique in its struct and never reused.
  A removed field's id goes into `#[retired(..)]`. Ids are the file format
  (§6); names and order are free to change.
- **An integer that indexes anything declares its range**: `#[range(a..b)]`,
  or `#[index(TABLE)]` for an index into a generated table. Decode checks
  it. An integer with neither is valid at every value, and the chip must
  treat it so (mask it where it is used).

  *Failing scenario (review 3).* A micro-position of 40,000 is a valid
  `u16` and passes a type check. Used as a table index at the next `run`
  it is out of bounds, or worse, lands inside another instruction. It must
  be refused by the load, before anything executes.
- **Cross-field validity** is one hand-written function per chip:
  `fn validate(s: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError>`.
  It is pure. It rejects combinations no execution reaches: a core at
  position `Finish` with no granted transaction of the same `seq`, a FIFO
  count above its capacity, a DMA running with no source. A chip with no
  such invariant says so by returning `Ok`; the derive does not supply a
  default.
- **Layout is not constrained.** No `#[repr(C)]`, no padding rule. Nothing
  reads a `Pod` as bytes: copies are assignments, and hashing and encoding
  go field by field. Padding is never observed.
- **Size cap:** the inline size of any system type is at most 256 KiB,
  asserted at compile time (`placeholder`). Anything of 4 KiB or more that
  is addressed as memory is a `MemBlock`. Scalars are moved only through
  `&mut` destinations, never returned by value.
- **No hidden state.** A value that can differ between two executions that
  the contract calls equal (a cache, a hint, a host pointer) is `derived`,
  not `scalars`.

```rust
// crate top-state (re-exports the derives of top-state-derive)
pub trait Pod: Copy + 'static {
    const FIELDS: &'static [FieldDef];      // id, wire type, since, range
    const WIRE_LEN: usize;                  // positional length, fixed (§5.1)
    fn put<W: Put>(&self, w: &mut W);       // every field, id order, big-endian
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError>;  // tags, discriminants, ranges
}
pub trait Stateful {
    type Scalars: Pod;                      // a composition's is generated from its children
    type Config;
    const CHUNK: ChunkId;
    const VERSION: u16;
    fn save_scalars(&self, out: &mut Self::Scalars);
    fn load_scalars(&mut self, src: &Self::Scalars);   // infallible; also drops derived data (§8)
    fn validate(s: &Self::Scalars, cfg: &Self::Config) -> Result<(), StateError>;
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F);       // fixed order: path, then key
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F);
}
```

### 2.3 Memory blocks and the write barrier

```rust
pub const PAGE: usize = 4096;                          // placeholder until P3; a power of two
pub enum MemClass { Volatile, Durable, MediaBacked }

pub struct MemBlock { /* id, class, data, stamp: one u64 per page, sync: u64 — private */ }
impl MemBlock {
    pub fn new(id: MemId, class: MemClass, len: usize) -> Self;  // the only allocation
    pub fn len(&self) -> usize;
    pub fn bytes(&self) -> &[u8];
    pub fn get(&self, i: usize) -> u8;
    pub fn set(&mut self, i: usize, v: u8);            // stamps the page of i
    pub fn set16(&mut self, i: usize, v: u16);         // big-endian, any i; stamps the pages of i and i + 1
    pub fn set16w(&mut self, word: usize, v: u16);     // bytes 2·word and 2·word + 1; one page, one stamp
    pub fn set_lane(&mut self, word: usize, v: u16, upper: bool, lower: bool);  // 68000 UDS/LDS
    pub fn write(&mut self, at: usize, src: &[u8]);    // stamps every page in at ..= at + len − 1
    pub fn fill(&mut self, at: usize, len: usize, v: u8);
}
```

- There is **no `&mut [u8]` accessor**. Every write path, DMA and fills
  included, goes through a method that stamps. That is how "DMA writes must
  mark pages too" (Astra) is enforced by the type and not by review.
- **A write stamps every page it touches.** `set16` stamps the page of its
  first byte and the page of its last; when they are the same page the
  second store rewrites the same value. `write` and `fill` stamp the pages
  `at / PAGE ..= (at + len − 1) / PAGE`, a partial last page included.
  **Zero length** touches no byte and stamps no page, and the last-page
  index is not computed for it. `set16w` and `set_lane` take a word index,
  so the two bytes cannot straddle a page while `PAGE` is even; a 16-bit
  bus uses them and pays one stamp. A lane write with neither strobe is a
  zero-length write.

  *Failing scenario (review 2).* `set16(4095, v)` under revision 1 changed
  bytes 4095 and 4096 and stamped page 0 only. A slot synchronised before
  the write then restored page 0 and left byte 4096 changed; a hash cache
  kept the old digest of page 1.
- Ranges are checked. A chip passes a masked index or a range inside the
  block and splits a transfer that wraps into two calls; an out-of-range
  call is a core bug, not guest-reachable.
- Contents are bytes in guest order. Chips that want words read two bytes.
- `Durable` is save RAM, EEPROM and backup RAM: machine state that the host
  also persists (§10). `MediaBacked` is a writable image of media, such as a
  flash cartridge's ROM: the block starts as the image, and both byte forms
  store it as a patch against that image (§5.2).
- Immutable media (ROM, disc sectors) is not state. Which media exist is
  `config`; which is selected is `scalars` (§3).
- The set of blocks and their lengths is fixed when the machine is built
  from its configuration.

### 2.4 Construction and power-on

A `Pod` struct has no `Default`. It is built only by a struct literal inside
the chip's `power_on(cfg, fill)`, so the compiler makes the author give
every field a value. The value is either a reset value from the spec, with
its citation in the spec, or a draw from the power-on fill (§9).

### 2.5 Memory the host can see

ADR-0006 §1.3 and §1.5 have the exported core publish RAM regions to
RetroArch through `SET_MEMORY_MAPS` and `retro_get_memory_data`. Those are
raw pointers the host may write: RetroArch copies a save-RAM file through
one before the first run, and a RAM cheat pokes through one between runs.
Neither calls anything in the core.

*Failing scenario (review 2).* The host writes 8 KiB of save RAM through
the pointer. No page is stamped. The next incremental save skips those
pages, the slot holds the old bytes, and a later load restores RAM that
was never there. The hash cache returns the digest of the old contents.
Marking the session tainted (revision 1) records that this happened and
repairs nothing.

**Rule: a host pointer never points into a `MemBlock`.** It cannot: the
block has no mutable accessor, and `top-state` forbids the unsafe code that
would lend its storage out.

- **Mirrors.** `top-libretro` owns one buffer per exposed region, the
  *mirror*, in the layout ADR-0006 §1.5 promises. It is allocated in
  `retro_load_game`; its address and length do not change until
  `retro_unload_game`. That is the pointer's lifetime.
- **The host mutation boundary.** The host may write a mirror only while no
  core call is executing. libretro's threading rule already gives this.
- **Import, at the entry of `retro_run`, `retro_serialize` and
  `retro_reset`:** each mirror page is compared with the block. A page that
  differs is copied in with `MemBlock::write`, which stamps it. The import
  is a state change from outside: it is applied at the cut the machine is
  standing on and reported to the integrity gate (ADR-0006 §1.6), except
  the first import of a `Durable` region before the first run, which is
  the save-RAM load.
- **Export, at the exit of `retro_run`, `retro_unserialize` and
  `retro_reset`:** the mirror is a consumer of stamps (§4). Pages changed
  since the last export are copied out.
- **Cost** (`estimate`): 32X CD exposes about 1.1 MiB. The import compares
  all of it once per call, about 0.13 ms at 8 GiB/s; the export copies
  what the frame wrote. P3 measures both. Only the libretro build pays.
- **The native frontend has no mirror.** Cheats, debugger and MCP writes
  are host events (§10) that end in `MemBlock::set`. Achievement code reads
  through a side-effect-free `peek`.

ADR-0006 must record this in its §1.3 and §1.5 (§17).

---

## 3. What must be in state

"State" is what a fresh instance needs to continue identically from any stop
point. A snapshot may be taken whenever `run` has returned.

| item | where it lives | required by |
|---|---|---|
| every master's `now`, its continuation (§6.2): position, latches, temporaries, counters, `seq` | the core's scalars | ADR-0002 §5 (1, 2); ADR-0004 §2 |
| a sample that is due or taken and not yet used: its edge and the value seen | the core's scalars | ADR-0004 §2.3 |
| the edge count of each edge-sensitive input that the core has accepted (`accepted`) | the core's scalars | ADR-0004 §2.3 |
| prefetch queue `IRC`/`IR`/`IRD`, `Tpend`, interrupt latches, `stopped`, `halted`, the retained attributes of a faulted access | 68000 scalars | crates/top-m68000/src/state.rs §2.2; ADR-0004 §3 |
| `WZ`, `Q`, `P`, EI delay, HALT latch, prefix state, `IFF1/2`, `IM` | Z80 scalars | crates/top-z80/src/state.rs §1.1 |
| SH-2 instruction step, pending write-back value and destination, time ledgers | SH-2 scalars | ADR-0004 §6 |
| transaction records: state, latched target, address, data, `grant`, `sample` and whether it was consumed, `effect`, `end` or open, charge, retained read data and status | composition scalars, one per master and per hold-engine beat | ADR-0002 §4.2, §4.3 |
| master records: Running, Posted, Granted, Dormant | composition scalars | ADR-0002 §3.1, §5.1 |
| cost ratio `p/q` and remainder per master | master record | ADR-0002 §9; ADR-0004 §2.4 |
| receiving records: the source level, the one before and the change time; the filter's taps and their edge; the received level, the one before and the edge of each; the edge count `edge_id` | composition scalars | ADR-0002 §6 |
| arbiter occupancy, holder, lock, refresh position | arbiter scalars | ADR-0002 §4.2 |
| each device's reached time | device scalars | ADR-0002 §3.1 |
| epoch origins `ref_origin`, `edge_origin` per foreign domain | composition scalars | ADR-0002 §2.3, §2.4 |
| map bits: bank registers, ownership, enables, write protects | the chip that holds them | ADR-0002 §3.4 |
| **media selection**: tray state, the index of the mounted medium in the manifest, a change in progress | the drive's or the slot's scalars | §3.1 |
| pending host events and the acceptance counter | composition scalars, fixed capacity 64 (`placeholder`) | §10; ADR-0002 §3.6 |
| every RAM, save RAM and writable media image | `MemBlock`s | — |

All times are stored as absolute edge counts with their domain, as ADR-0002
§2.4 requires.

### 3.1 Identity, selection and bytes

Revision 1 put "media identities" in `config` and stopped there. Three
different things were inside that phrase.

| what | example | kind | where |
|---|---|---|---|
| **identity** | system type, region, board tables, the clock table, `TiePolicy`, each epoch's `num`, `den` and `phase`, the power-on seed and profile (§9), chip variants, mapper type, host-event capacity | immutable after power-on | `config`; the 128-bit fingerprint |
| **media manifest** | the ordered list of media this session can mount, each by hash and length: cartridge, every disc of a set, the base image of a flash cartridge | immutable after power-on | `config`; inside the fingerprint |
| **media selection** | disc 2 is in the tray; the lid is open; a swap completes in 40 ms | changes during a run | `scalars` |
| **media bytes** | ROM contents, disc sectors | never in any state | the host supplies them by manifest index |

*Failing scenario (review 6).* Save with disc 2 inserted, swap to disc 1,
restore. Under revision 1 the restore brought back the drive's registers
and left the host reading disc 1, because which disc was mounted lived in
no tagged field. Now the selection is restored with the scalars, and
every system implements `media(&self) -> MediaSel`, which the host calls
after any load to re-bind its image handles, as it calls `levels()` (§10).
The handles themselves are `derived`.

- A load whose selection names a manifest entry the host cannot supply
  fails before commit (§5.3).
- Mounting a medium that is not in the manifest is a new power-on. The
  manifest is built from everything the content supplies (m3u, subsystem
  load). Whether a medium may be appended during a session is an owner
  question (§16, Q11).
- The fingerprint is in every positional buffer and the full identity is in
  every file (§6), so a file can rebuild the machine it was taken on. Cost
  ratios are the one identity item that can change during a run (ADR-0002
  §9); their current values are state and are also reported to the
  integrity gate.

**Not state:** the map-epoch counter of ADR-0002 §3.4 (it only validates
derived caches, §8), published frontiers and bounds (recomputed from
records on load, in time proportional to the number of masters and
devices), page stamps, the sync clock and its lineage (§4), hash caches,
host mirrors (§2.5), observer and probe data, the effect journal, and
output in progress (§10).

---

## 4. Page stamps, lineage and consumers

> **Amended 2026-12-24 by [ADR-0071](0071-large-states.md) §2.** Stamp 0 means
> that the page has held its origin (zero, or the page of the base image) since
> the block was built. Every write still stores a counter of at least 1, and no
> page goes back to 0.

Each machine owns one `SyncClock`: a lineage and a counter `e`, starting at
1. It is not state. Every block holds a copy of the counter, `sync`. A
write stores `sync` into the stamp of each page it touches (§2.3).

A **lineage** names one uninterrupted history of stamps. It is a
`(instance: u64, epoch: u32)` pair. `top-session` supplies `instance` when
it builds a machine, from a counter, so two live machines in one process
never share one; the core draws no randomness. The value 0 means "none".

A **consumer** is anything that wants to know which pages changed since it
last looked. It keeps a lineage and one number, `synced`. A new consumer
has lineage none.

> **Invariant.** For a consumer whose lineage equals the machine's and
> whose `synced` is s: every page whose stamp is less than s has the
> content the consumer last saw. For any other consumer nothing is known,
> and it treats every page as changed.

*Failing scenario (review 1).* Machine A saves into a slot at counter 100.
The slot is loaded into a fresh machine B of the same type and
configuration, whose counter is 1. Revision 1 called that slot valid for B.
Every page of B has a stamp below 100, so no page is copied: RAM stays B's
and the registers become A's. The same happens when a file is decoded into
a spare slot and that slot is loaded incrementally. With lineages the slot
belongs to A's history or to none, B's does not match, and the load copies
everything.

| operation | steps |
|---|---|
| `save` into slot k | *full* if the slot's lineage is not the machine's. Copy scalars; copy every page (full) or every page with `stamp ≥ s_k`; `e += 1`; `s_k = e`; the slot takes the machine's lineage; every block's `sync = e` |
| `load` from slot k | refuse, changing nothing, if the slot's identity fingerprint is not the machine's. *Full* if the lineage differs. `e += 1`; copy back every page (full) or every page with `stamp ≥ s_k`, and set its stamp to `e`; copy scalars; `e += 1`; `s_k = e`; the slot takes the machine's lineage; `sync = e`; bump the derived counter (§8) |
| **import** (positional or file decode, §5.3; a host mirror page, §2.5) | `e += 1`; every byte written goes through `write`, so every page it replaces gets stamp `e`; a decode replaces all pages of all blocks; `e += 1`; `sync = e`; bump the derived counter |
| `hash` | rehash every page with `stamp ≥ s_h` (all, if the lineage differs); `e += 1`; `s_h = e`; `sync = e` |
| `delta` (rewind, mirror export) | emit scalars and every page with `stamp ≥ s_c` (all, if the lineage differs); `e += 1`; `sync = e`; return a pending mark holding `e` |
| `ack` | `s_c =` the mark's `e`; the cursor takes the machine's lineage |

- **`load` and every import restamp what they replace**, so every other
  consumer of that machine sees those pages as changed. After a decode
  that is every page: each slot, hash cache and cursor does a full pass on
  its next use, which is what "the machine's content came from outside"
  means for them.
- **A delta is acknowledged.** `delta` does not move the cursor. The
  caller calls `ack` after its sink accepted the data. An unacknowledged
  delta is emitted again, as a superset, by the next call (§10).
- **The counter cannot silently wrap.** `e += 1` is a checked add. When it
  would overflow, the machine **rebases**: its lineage epoch is
  incremented, `e` and every stamp become 1, `sync = 1`. Every consumer's
  lineage then differs and each does one full pass. At a million
  synchronisations per second this happens after 584,000 years; the rule
  exists so that the invariant has no unstated bound, and a test builds a
  clock one step from the limit.
- A `Slot` never crosses a library image. A second-instance run-ahead host
  loads the library twice (ADR-0006 §1.5); each image has its own instance
  counter and its own slot pool, and the managed token's nonce (§5.4) is
  what refuses a token from the other image.

```rust
pub struct Lineage { instance: u64, epoch: u32 }
pub struct Synced<S: Stateful> { pub sys: S, /* clock: lineage, e — private */ }
impl<S: Stateful> Synced<S> { pub fn new(sys: S, instance: u64) -> Self; }

pub struct Slot<S: Stateful>  { /* scalars, pages, lineage, synced, identity, cut, hash */ }
pub struct HashCache          { /* one u64 per page, lineage, synced */ }
pub struct Cursor             { /* lineage, synced */ }
pub struct Pending(u64);

pub fn save<S: Stateful>(m: &mut Synced<S>, slot: &mut Slot<S>);
pub fn load<S: Stateful>(m: &mut Synced<S>, slot: &mut Slot<S>) -> Result<(), StateError>;
pub fn hash<S: Stateful>(m: &mut Synced<S>, h: &mut HashCache) -> StateHash;
pub fn delta<S: Stateful, D: DeltaSink>(m: &mut Synced<S>, cur: &Cursor, out: &mut D) -> Pending;
pub fn ack(cur: &mut Cursor, p: Pending);
pub fn hash_slot<S: Stateful>(slot: &Slot<S>) -> HashTree;      // from the image, no machine (§7)
```

Slots, hash caches and cursors are owned by `top-session`. The core never
allocates them. Scalars are always copied and hashed whole; they are tens
of kilobytes (§11).

---

## 5. Three forms

| form | what it is | valid for | made by |
|---|---|---|---|
| **Slot** | typed scalars plus a full page image, synchronised incrementally | the same machine type and identity, in this library image; incremental only in its lineage (§4) | `save` / `load` |
| **Positional** | header, then every scalar in schema order, then every block. Big-endian. Fixed length for a built machine | the same schema digest, behaviour epoch and identity, on any platform | `encode` / `decode` |
| **File** | header, then chunks by instance path: fields by id, blocks by page. Big-endian | any core that can migrate it (§6) | `encode` / `decode` |

```rust
pub enum Form { Positional, File }
pub fn encode<S: Stateful, W: Put>(m: &Synced<S>, form: Form, w: &mut W) -> Result<(), StateError>;
pub fn decode<S: Stateful>(m: &mut Synced<S>, form: Form, buf: &[u8],
                           scratch: &mut Scratch<S>) -> Result<LoadReport, StateError>;
pub fn size_bound<S: Stateful>(m: &Synced<S>) -> usize;
```

Both byte forms are produced by the same generated `put`, which costs one
call per scalar field and one `copy_from_slice` per block. Blocks dominate.

### 5.1 The canonical wire schema

There is one definition of how a value becomes bytes. Both byte forms and
the hash (§7) use it. It does not depend on the host's layout, endianness
or pointer width.

| type | bytes |
|---|---|
| `uN`, `iN` | N / 8 bytes, big-endian, two's complement |
| `bool` | one byte, 0 or 1. Any other value is an error |
| fieldless enum | its `repr` integer. A value that is not a declared discriminant is an error |
| `[T; N]` | N encodings of `T`, no length prefix |
| nested `Pod` | its fields in ascending id order |
| `Option<T>` | one tag byte, 0 or 1, then **always** the full width of `T`. For `None` those bytes are zero, and a decoder requires them to be zero |
| `Time`, `Epoch` | as the struct they are |

So every `Pod` has one fixed positional width, `WIRE_LEN`, and every value
has exactly one encoding.

*Failing scenario (review 3).* Revision 1 said a positional buffer has a
fixed length and said nothing about `Option`. A compact `None` and a full
`Some` cannot both be true of one fixed-length buffer; two writers would
have chosen differently and each refused the other's bytes.

```
positional := "TOPP" wire:u16 total_len:u32 behaviour_epoch:u32 schema:u64
              identity:[u8;16] cut:Time
              scalars blocks
scalars    := every instance in path order: its fields in ascending id order
blocks     := every block in (path, key) order
              Volatile, Durable: len bytes
              MediaBacked: its patch (§5.2), zero-padded to the patch bound
```

- `total_len` is the number of bytes this encoding uses. It is the same
  for every state of a built machine. A libretro buffer may be longer,
  because `size_bound` also covers the file form: an encoder writes zeros
  after `total_len`, so equal states give equal buffers, and a decoder
  ignores them. A buffer shorter than `total_len` is an error.
- **The schema digest** is XXH64 over a canonical descriptor string:
  `wire` (the version of this section's rules); then for every instance in
  path order its path, chunk type and version; for every field in
  ascending id order its id, its wire type written out recursively, its
  declared range, and for an enum its discriminant values in ascending
  order; for every block its key, class and length; the continuation
  digests of every CPU (§6.2); the host-event capacity; and the
  fingerprint of the composition's tables. Names are not in it. Host
  layout is not in it.
- Each instance also has its own digest over its part of that string, the
  **layout digest**. Files carry it per chunk (§6).

### 5.2 A writable media image is a patch

*Failing scenario (review 6).* A flash cartridge programs one byte. The
block's 4 KiB page is dirty. Revision 1's file wrote that page: one new
byte and 4,095 bytes of the original ROM. Its positional form wrote the
entire image. Both contradict "a savestate never contains the ROM", and a
fixture made that way would put ROM bytes in the repository.

```
patch := cell_bitmap cells
cell  := 64 bytes: block bytes XOR base-image bytes        (CELL = 64, placeholder)
```

- The bitmap has one bit per 64-byte cell of the block, set where the
  block differs from the base image. Only those cells follow, each as the
  XOR against the base. An unchanged byte inside a changed cell is zero:
  **no byte of the base image is ever written**.
- The base image is a manifest entry (§3.1). A patch loads only against a
  base with that hash.
- **Worst case**: every cell differs. The patch is then `len + len / 512`
  bytes. That is the bound; `size_bound` and the positional length include
  it for every `MediaBacked` block. A 4 MiB flash image adds 4 MiB of
  zero padding to every positional buffer of that configuration. This is
  the price of a fixed length; it is paid only by configurations that
  have such a block.
- The host's own save file for such a cartridge is the same patch.
- In a slot and in the hash the block is its plain contents. Neither
  leaves the process as bytes.
- A state of a configuration with a `MediaBacked` block over third-party
  media is derived from that media. It may not be a fixture and may not
  be attached to an issue. Fixtures use a base image of our own.

### 5.3 Validate, then commit

A load is two passes. The first reads and changes nothing. The second
cannot fail.

1. **Envelope.** Magic, `wire`, `total_len` against the buffer, behaviour
   epoch, schema digest, identity fingerprint. For a file: the chunk list
   (§6.1).
2. **Scalars** are decoded into `Scratch<S>`, a spare `S::Scalars` that
   `top-session` owns. `Pod::get` checks every tag byte, every
   discriminant, every `None` padding and every declared range.
3. **Cross-field validity**: `validate` of every instance, on the scratch
   copy (§2.2).
4. **Blocks.** Each length is compared with the configured block, never
   taken from the input. Page counts and patch sizes are computed with
   checked arithmetic. A patch's bitmap is checked against the block's
   cell count, and its base against the manifest.
5. **Media.** The selection in the scratch scalars names manifest entries
   the host can supply.
6. **Commit**: blocks through `write`, scalars by assignment, the import
   rule of §4. Nothing here returns an error.

*Failing scenario (review 1).* A positional buffer passes every header
check; its last field is an enum with an undeclared discriminant. Revision
1 decoded in place, so by then every block and most scalars had been
overwritten, and the machine was "poisoned" until another load or a
power-on: a corrupt buffer from a netplay peer destroyed a working
session. Now the error is found in pass 2 and the machine has not been
touched. There is no poisoned state any more.

A file is validated the same way; when chunks need migration they are
migrated into the scratch copy before step 3.

### 5.4 Who uses which

> **Amended 2026-12-24 by [ADR-0071](0071-large-states.md) §3, §7 and §8.**
> Rewind keeps one slot, the mirror, and undo records; no `delta`. A rollback
> window of a large machine is that mirror and its newest records. `top-runtime`,
> and not `top-session`, compresses a slot when it writes it to disk. The rows
> below change in the code with steps 4, 5, 7 and 8 of that record.

| consumer | form |
|---|---|
| run-ahead, preemptive frames: one save and one load per shown frame | Slot |
| rollback: a ring of prediction window + 1 slots | Slot |
| reverse-step and debugger stops (ADR-0004 §9) | Slot, then replay |
| rewind | `delta` into the session's ring; a slot never enters it |
| netplay state transfer (join, resync) | Positional |
| user save slots, movie anchors, bug reports | File |
| lockstep, determinism CI, desync detection | hash (§7) |

**libretro savestate contexts** (ADR-0006 §1.3):

| context | form |
|---|---|
| `NORMAL`, or the context query declined | File, uncompressed |
| `RUNAHEAD_SAME_INSTANCE` | Positional. The freedom to hold pointers is not used |
| `RUNAHEAD_SAME_BINARY` | Positional |
| `ROLLBACK_NETPLAY` | Positional. Big-endian, as that context requires (ADR-0006 `[V]`) |
| `SAME_INSTANCE_MANAGED`, after an accepted registration | a 16-byte token naming a Slot |

- **The size bound.** `size_bound` is the larger of the positional length
  and the largest possible uncompressed file. Both follow from the schema
  and the configured block lengths, so the bound is fixed when the machine
  is built and does not change until unload. The pending host-event queue
  has fixed capacity for this reason.
- **Compression** is not in the core. `top-session` may compress a file's
  chunks when it writes to disk. A file written through `retro_serialize`
  is uncompressed, so it can never exceed the bound.
- **The token** is `{ magic: u32, slot: u16, generation: u16, nonce: u64 }`.
  `top-session` owns a pool of 16 slots, the header's limit on live managed
  states. `release` frees the slot and bumps its generation. A token whose
  generation or nonce does not match is `StateError::BadToken`.

---

## 6. File format, continuations and compatibility

### 6.1 Chunks

```
file   := "TOPS" format:u16 behaviour_epoch:u32 schema:u64 flags:u32 chunk* end
chunk  := type:[u8;4] path:[u8;4] kind:u8 version:u16 layout:u64 len:u32
          payload xxh64:u64
          kind: 0 identity · 1 scalars · 2 block · 0x80.. session, skippable
          xxh64: over the chunk's header and payload
end    := a chunk of type "END " holding the count of chunks before it
scalar payload := (field_id:u16 wire:u8 len:u32 bytes)*    ascending id; a nested Pod nests
block payload  := key:u8 class:u8 len:u32 form:u8          0: page_bitmap pages · 1: patch (§5.2)
```

The first chunk is the identity: every `config` value and the media
manifest. Media are named by hash, never included. `top-session` may add
chunks that are not machine state (thumbnail, output in progress, §10);
their kind is 0x80 or above and the core skips them.

**What a reader checks before anything is committed** (§5.3, pass 1):

| input | answer |
|---|---|
| two chunks with the same `(type, path, kind)`, or two blocks with the same `MemId` | refuse |
| a chunk the built machine requires is absent | refuse, naming the path |
| a core chunk (kind below 0x80) whose `(type, path)` this machine does not have | refuse: the file is from another machine or a newer core |
| `kind` and payload shape disagree; `len` runs past the file; the `END ` count is wrong; bytes follow `END ` | refuse |
| a chunk's checksum fails | refuse, naming the chunk |
| a field whose `wire` and `len` do not match its declared type | refuse |
| an unknown field id in a chunk of the current version | refuse |
| same `version`, different `layout` digest | refuse as `SchemaDrift`, naming the chunk. The reader never guesses a mapping |
| older `version` | migrate (§6.3) |

The path is in the header and the header is under the checksum, so two
chunks swapped whole are routed to the right instances, and two payloads
swapped under each other's headers fail their checksums.

`SchemaDrift` is a build defect: a struct changed and its version did not.
The registry in `schemas/*.lock` lists the layout digest of every
`(chunk type, version)` ever written; CI fails when a digest changes under
an existing version (§17).

### 6.2 A position inside an instruction is a versioned continuation

Revision 1 named a micro-position in files as `(sequence id, step)`, with
the id retired when the sequence changed.

*Failing scenario (review 4).* A 68000 is saved inside a shared
effective-address routine: one read already done, a `MOVEM` mask half
consumed in a counter, the caller's next segment still to run. A later
core leaves that routine alone and changes the *caller*: the next segment
now expects the address in another latch. The saved routine id and step
are both still valid; the file loads; the instruction finishes with the
wrong operand. Nothing in the file said which caller, which meaning of the
latches, or which inline action it had been written for.

A **continuation** is everything a CPU holds between the first and the
last phase of one instruction: the dispatch context (which instruction
form, which of its segments), the step and the position inside it
(ADR-0004 §2.2), the operands, latches, temporaries and counters, the
sample state, and the `seq` of the outstanding transaction.

- **The unit of versioning is the instruction form**, not the shared
  routine. Each form in a CPU description has a **form id**, never reused.
- The generator computes a **continuation digest** per form over: the
  ordered micro-ops of every segment the form runs, the shared ones
  included (kinds, flags, sample contracts, declared next edges); the
  name and **revision** of every action they call; and the declared role
  of every latch and temporary on entry to each step. A change to the
  form, to a routine it calls, or to an action it uses changes the digest.
- **Actions are hand-written Rust, and a tool cannot hash what code
  means.** So each action has a `rev` in the description. The generator
  records a digest of each action's source arm in a checked-in
  `actions.lock`. When an arm's text changes, CI fails until the author
  either bumps the action's `rev`, or marks the change
  `same-continuation` with a reason. The check forces the decision; it
  does not make it.
- **In a file** a CPU that is inside an instruction writes
  `form_id, digest, segment, step, position` and then its latches as
  ordinary fields. In memory and in a positional buffer the position is a
  table index, which is safe there because the schema digest covers every
  continuation digest.
- **The SH-2** has no micro-program. Each of its instruction classes that
  can stop inside itself (ADR-0004 §6) has a class id and a `rev`
  declared next to its handler, under the same `actions.lock` check. The
  file stores `class_id, rev, step`.
- The outstanding transaction is the composition's, with its own chunk
  version. `validate` (§2.2) checks that the continuation and the record
  agree.

**On load:**

| the file's continuation | answer |
|---|---|
| form id known, digest equal | exact. The table index is recomputed from `(form, segment, step)`, so a reordered or regenerated table changes nothing |
| digest differs, and a migration `(form id, old digest) → new` exists | migrate; the load is marked `Migrated` |
| digest differs, and the old sequence is kept as a **legacy sequence** | load onto it. It finishes that one instruction with the old micro-ops and old action revisions, then decode continues on the current tables. Marked `Migrated` |
| neither | refuse, naming the CPU and the form |

A legacy sequence is reachable only from a load. Decode never produces it.

### 6.3 Compatibility policy

**Behaviour epoch.** One integer in `top-core`. A change that alters any
emulation result for any input bumps it in the same PR. CI catches the
changes its suite exercises: a golden hash of the determinism suite may
change only together with the epoch. A change in behaviour that no test
exercises is not caught by CI; the bump is then the author's and the
reviewer's duty, and the epoch is a declaration, not a proof.

| situation | Positional | File |
|---|---|---|
| same schema digest, epoch and identity | load, exact | load exact when each chunk layout and CPU continuation key also matches (§6.1–§6.2) |
| identity or manifest differs | refuse | refuse, naming the field |
| epoch differs, schema the same | refuse | load, marked `Migrated` |
| a chunk is older and every step to the current version has a migration | — | load, marked `Migrated` |
| a chunk is older and a migration is missing | — | refuse, naming the chunk |
| same chunk version, different layout digest | — | refuse, `SchemaDrift` |
| anything is newer than this core | refuse | refuse |
| a continuation's digest differs | — | §6.2: migrate, legacy sequence, or refuse |
| the selection names media the host cannot supply | refuse | refuse; a user override loads it marked `Tainted` |

- `Migrated` and `Tainted` are reported in `LoadReport`. Such a session
  makes no determinism claim: movie verification and integrity modes treat
  it as a state load from outside (ADR-0006 §1.6).
- A migration is a function from the old chunk's fields to the new ones,
  kept next to the struct, with a test.
- **Before 1.0** the only promise is the first row. Migrations are written
  where cheap, and a changed continuation is refused.
- **From 1.0** every file written by a released core loads on every later
  release with the same major version, **a file taken inside an
  instruction included.** Revision 1 made that promise and also refused
  retired sequence ids; the two contradict. The promise is kept, by an
  obligation on releases: a checked-in `continuations.lock` lists every
  `(form id, digest)` and `(class id, rev)` any release of the current
  major has shipped, and the generator refuses to emit tables unless each
  entry is current, has a migration, or has a legacy sequence. A major
  release clears the list.
- The cost is that a post-1.0 change to an instruction's sequence carries
  its old self, or a migration, until the next major. The cheaper
  alternative, to promise only files taken with every CPU between
  instructions, is not available: five CPUs are never all between
  instructions at one cut. The other alternative, to refuse those files
  and say so, is the owner's to choose (§16, Q1).
- A fixture corpus in CI holds one file per released epoch and system,
  and for each CPU at least one file taken inside an instruction.
- An older core never loads a newer file.

---

## 7. Hashing

**Definition.** XXH64, implemented in `top-state` from its public
specification and checked against its published test vectors. The state
hash is a **tree** of digests. It is not XXH64 of the positional bytes,
and has a different value.

```
page_hash(b, p)  = XXH64(seed = p, the bytes of page p of block b)
                   the last page of a block is hashed at its real length
block_hash(b)    = XXH64(seed = 0, path ‖ key ‖ len:u64 ‖ the page hashes of b, big-endian, in order)
scalar_hash(i)   = XXH64(seed = 0, path ‖ chunk type ‖ the positional encoding of instance i's scalars)
state_hash       = XXH64(seed = 0, schema digest ‖ scalar_hash of every instance in path order
                                   ‖ block_hash of every block in (path, key) order)
```

A `MediaBacked` block is hashed as its contents, not as its patch. One
golden vector, of a synthetic machine with a block whose last page is
partial, pins the whole tree end to end (§13).

The hash cache is a consumer (§4), so a hash rehashes the scalars and the
pages written since the previous hash. The result is the same as hashing
from nothing, which a test checks.

**When it means something.** Only at a canonical cut (ADR-0002 §7): every
device advanced to the cut, every dormant master skipped to its last grid
point. ADR-0004 §8 makes every state a run leaves a canonical cut,
debugger stops included, so every state the outside can see is hashable.
The one state that is not a cut is a provisional pass on the way to a
stop (ADR-0002 §7.1). It is never hashed, saved or shown: the only
operation defined on it is the load that replaces it.

**What it covers.** Scalars and blocks. Not identity (the fingerprint is
exchanged once), not derived data, not output. Frame and audio hashes are
separate and belong to ADR-0005.

**A hash belongs to a cut.** The value compared for frame N is computed
when frame N ends, and is stored with the frame number, the cut time and
the slot of that frame.

*Failing scenario (review 5).* Peers disagree on the hash of confirmed
frame 8. The live machine is at frame 10. Revision 1's `hash_tree` took
the live system: the page it names differs at 10, which may be another
page than the one that differed at 8, or no page at all.

**Diagnosis**, in this order:

1. Compare identity fingerprint, behaviour epoch, schema digest, and the
   cut (frame number and time). A difference here is not a desync of the
   emulation.
2. Compare `hash_slot` of the frame in dispute: per instance the scalar
   hash, per block the block hash, then per page. It is computed from the
   slot's image, with no machine. `top-session` does not reuse a slot
   whose hash has been sent and not yet answered.
3. A differing page is an **outcome, not a cause**. Both peers load the
   last anchor whose hash matched and replay to the disputed cut with the
   per-master and per-resource streams of ADR-0002 §7 enabled. The first
   event that differs, by exact time, is the report.

`top-session` keeps the last matching anchor for this. What to do after
the report (transfer state, or end) is the netplay ADR's decision.

**Uses.**

- Determinism CI: equal across x86-64 and ARM64, debug and release,
  traced and untraced, and across split schedules.
- Lockstep: state at canonical cuts (ADR-0002 §7, item 3).
- Netplay: peers compare `state_hash` of confirmed frames at a
  configurable interval, 1 by default.
- Movies: an anchor file carries its hash; verification replays and
  compares.

64 bits is for accidents, not adversaries. File chunks carry their own
checksum.

---

## 8. Derived data

Derived data is anything recomputable from scalars, blocks and identity:
decode page tables, pre-decoded SH-2 cache lines, pattern caches,
published frontiers, the map-epoch counter, host media handles.

- Each system has one `DerivedGen: u32`, never 0. It is not state. It is
  bumped by every `load` and import, and by every applied map effect
  (this is the map-epoch counter of ADR-0002 §3.4).
- A derived structure records the value it was built under; 0 means never
  built. On use it compares, and on a mismatch treats itself as empty and
  refills on demand.
- **The counter wraps, and the wrap is handled.** A game that changes a
  bank ten thousand times a second passes 2^32 in five days, and after
  that an entry built 2^32 bumps ago would compare equal again. When the
  counter would pass `u32::MAX`, every derived structure of the system is
  cleared in one explicit walk and the counter restarts at 1. The walk
  costs the size of the derived data, once per 2^32 bumps. A test starts
  a system with the counter one step from the limit.
- **A load runs no rebuild loop.** Its cost is the bytes copied plus work
  proportional to the number of masters and devices. A derived structure
  may clear itself on first use after a load only if it is 4 KiB or
  smaller; a larger one carries a stamp per entry.
- **A structure's key must cover every input it was built from.** A load
  replaces all scalars. So a structure with any scalar input is invalid
  after every load, and the global counter is its key.
- **Refinement, allowed where measured, for block-only structures:** a
  cache whose inputs are block bytes and identity, and nothing else, may
  key on a per-page restore counter that `MemBlock` exposes, and survive
  a load that did not replace its pages.

  *Failing scenario (review 7).* A pre-decoded SH-2 cache line is built
  from the line's 16 data bytes, its tag, its valid bit, the cache mode in
  `CCR` and the address partition. In this ADR the SH-2 cache is scalars
  (§11). A restore that brings back identical SDRAM and a different tag
  or `CCR` touches no page of any block, so the per-page counter says the
  decoded line is good, and the CPU runs instructions from another
  address. The refinement of revision 1 did not say which structures may
  use it. Pre-decoded SH-2 lines may not: they are dropped by every load
  and refilled on first use, at most 512 lines of 8 opcodes for the pair
  (`estimate`: tens of microseconds per load). P2 measures that under
  run-ahead.
- Writes during normal running invalidate derived data by the chip's own
  rules, which each spec lists. For the SH-2 cache: a line fill, a store
  that hits the line, a purge of the line or of the whole cache, an
  address-array or data-array write, and any `CCR` write
  (`sh2-deep-dive.md` §5). Page stamps are not write-version counters and
  must not be used as such: two writes between syncs leave the same stamp.

---

## 9. Power-on contents

Hardware state at power-on is undefined and its distribution is `unknown`
(U-0010). The CPU specs leave registers undefined too (crates/top-m68000/src/state.rs §1.2:
`D0–D7`, `A0–A6`, `USP`; crates/top-z80/src/state.rs §1.2: all but `AF` and `SP`).

**Every undefined value comes from one function, and the function is
frozen.** All arithmetic is modulo 2^64.

```
mix(x):   z = x + 0x9E3779B97F4A7C15
          z = (z ^ (z >> 30)) × 0xBF58476D1CE4E5B9
          z = (z ^ (z >> 27)) × 0x94D049BB133111EB
          return z ^ (z >> 31)                                  (the SplitMix64 output step)

FillId:   path[0] path[1] path[2] path[3] kind key_hi key_lo version     eight bytes, read big-endian
          kind: 1 a block, key = its key · 2 a scalar field, key = its field id
          version: 1, the version of this definition

stream(seed, id)   = mix(mix(seed) ^ id)
word(seed, id, i)  = mix(stream(seed, id) ^ i)
fill(seed, id, o)  = byte (o mod 8) of word(seed, id, o div 8), most significant byte first
```

- `o` is a byte offset: into the block, or into the field's positional
  encoding. So a region can be filled in any order with the same result,
  and two instances of one chip type get different contents because their
  paths differ.
- **Golden bytes.** For seed `0x546F7765724F6650`, path `[1, 0, 0, 0]`,
  kind 1, key 1 (`FillId = 0x0100000001000101`), offsets 0 to 15:
  `7C 4B EB 87 71 85 02 AD 26 C9 CE 4E 47 66 08 92`. Computed from the
  definition above by a script, not by an implementation; the test must
  reproduce it. `mix(0) = 0xE220A8397B1DCDAF`.
- A change to any of this is `version` 2. Version 1 stays.
- **The seed and the profile are machine identity.** They are in the
  fingerprint, in files, in movies and in the netplay handshake.
- **Profiles:** `Seeded` (the function above; uniform bytes are a
  `placeholder`, not a hardware claim), `Zeros`, `Ones`. A `Board(rev)`
  profile fitted to measurements replaces `Seeded` as the default when
  U-0010 is settled.
- **Default:** `Seeded` with seed `0x546F7765724F6650`, so two cold boots
  are identical and a bug report reproduces. A frontend option draws a
  new seed per boot. Whether that should be the default is an owner
  question (§16).
- **Precedence at power-on**, lowest first: the fill; then every power-on
  or reset value a spec defines; then durable data the host supplies.
  A `Durable` block for which the host has no data takes its spec's
  erased value where one exists (an EEPROM or flash reads `$FF`), else
  the fill.
- **Defined values win.** crates/top-z80/src/state.rs §1.2 measures `AF = SP = $FFFF` and
  leaves the other registers undefined, permitting either zeros or `$FF`
  bytes if applied consistently. This project takes zeros. That is a
  project choice within what the spec permits, not a hardware claim.
- **Warm reset fills nothing.** What reset changes is in each spec.
- **Lint.** Two runs that differ only in seed are compared on what a
  user or another machine could observe: frames, audio, staged effects,
  `Durable` blocks, and the event streams of ADR-0002 §7. A difference
  there means the program depends on undefined state. That is a
  hardware-lint finding, like a `TiePolicy` flip (ADR-0002 §8). The state
  hash is not the test: an unread byte of power-on RAM already changes
  it. Tracking which bytes were never written is the probe's shadow data,
  outside machine state.

---

## 10. Effects, persistence, output in progress and host events

**No effect queue is state.** ADR-0006 §1.7 has the core stage effects into
a sink, stamped with emulated time, and has `top-session` keep the journal.
The journal is outside machine state. What state must hold is what makes
staging a pure function of state and inputs:

- **Level effects** (rumble, LEDs) are functions of machine state. Every
  system implements `levels(&self) -> Levels`, which the host calls after
  any load to re-assert them. `media(&self)` is the same for image
  handles (§3.1).
- **Edge effects** are emitted when produced. Each carries
  `(time, source, ordinal)`: `ordinal` counts the effects of that source
  at that time, in the order the source produced them, which is
  deterministic because one source runs its own phases in order. At a cut
  at T every effect stamped before T has been emitted and none at or
  after T. Within one run the delivery order is unspecified, because
  masters run out of global order; the journal sorts by that key, and a
  replay regenerates the same keys.
- **Durable effects** are `Durable` blocks. They roll back with the
  machine.

**Persistence consumes confirmed images, never the live machine.**

*Failing scenario (review 5).* Frame 8 is confirmed with save-RAM byte A.
The live machine is at frame 10 and holds B, from a prediction that will
be rolled back. Revision 1 flushed with a cursor over the live system: it
wrote B to disk. And a cursor that advanced before the disk write failed
never offered A again.

- `top-session` keeps, per `Durable` and `MediaBacked` block, the
  **persisted image**: the bytes last written to disk with success.
- When a frame is confirmed, the session compares that frame's slot with
  the persisted image, page by page, and writes the pages that differ.
  With no predictive driver the confirmed frame is the live one at the
  frame's end, and the comparison may be narrowed by a cursor.
- The persisted image is updated **after** the write reports success. A
  failed write changes nothing and the same pages are offered at the next
  confirmation. A cursor is acknowledged the same way (§4).
- These blocks are small, so the comparison is cheap; no stamp is needed
  for correctness.

**Output in progress is not state.** At a cut inside a frame, the lines
already drawn, the samples already produced and the edge effects already
staged belong to the host. A slot taken there does not hold them, and the
drivers that use slots cut at frame boundaries. A file taken there may
carry them in a session chunk so the first frame after a load is whole.
Without the chunk that frame is partial; machine state is unaffected.

**Replay to a cut inside a frame** (reverse-step, a debugger stop). The
session loads an anchor at a frame boundary and runs to the cut T. Output
is a function of the anchor, the inputs and T: the lines completed before
T, the samples with a time before T, the effects with a key before T. The
partial output of the pass being replaced is discarded whole and replaced
by the replay's. Journal entries already committed are matched by key and
not committed twice.

**Host events are the only door.** Apart from `run`, `load`, an import and
power-on, machine state changes only through the host-event queue: pads,
reset, a media swap, option and cost-ratio changes, cheats, debugger
writes.

- An event carries a time at or after the current cut. One without a time
  is stamped with the cut. One with an earlier time is refused:
  `submit` returns `Err(Past)` and changes nothing. The queue accepts
  only while no run is in progress (ADR-0002 §3.6, rule 1).
- **Order.** Each accepted event gets the next value of an acceptance
  counter, which is state. Events are applied in `(time, counter)` order.
  A movie records them in acceptance order, so a replay assigns the same
  counters. At one instant, host events are changes under the instant law
  (ADR-0002 §3.2) and are applied before the changes of any master at
  that instant, and before any device output change or stage transition
  there (ADR-0002 §3.6, rule 5). That last order is this ADR's
  definition, part of the behaviour epoch; it is not a hardware claim.
- Its time is a change bound for every master it can influence. The
  scheduler's side of this, with the host as a source whose frontier is
  the run target, is ADR-0002 §3.6.
- Events accepted and not yet applied are state.
- **A full queue refuses.** `submit` returns `Err(Full)` and changes
  nothing. It never drops an event and never overwrites one.

  *Failing scenario (review 6).* A TAS submits 70 sub-frame inputs for
  one frame. Revision 1 gave the queue 64 places and no rule. Dropping
  the 65th changes what the game sees with no trace of why, and the movie
  no longer replays. Now the session sees `Full`, runs the machine to a
  target after the earliest pending event to make room (a cut at T comes
  before every change at T, ADR-0002 §7), and submits again; if it cannot (a
  movie that asks for more events at one instant than the capacity), it
  stops with an error that names the frame. The capacity is in the schema
  digest (§5.1), so two peers cannot disagree about it.
- Anything that alters state by another route marks the session tainted.

---

## 11. Size, cost and the gate on speculation

> **Amended 2026-12-24 by [ADR-0071](0071-large-states.md) §7.** Above 4 MiB of
> blocks, a rollback ring is one mirror and undo records instead of one slot for
> each frame, so a save copies the pages of one frame. The gate stays.

Block sizes are the nominal backing stores listed in
`stack-review-astra.md`; they are not re-verified here and the chip specs
replace them. Scalar sizes are guesses. Copy rates are the reviews'
assumptions. Everything in this section is `estimate`.

| system | blocks | pages | scalars | one slot | 9 slots | one full copy at 4 GiB/s | at 12 GiB/s |
|---|---:|---:|---:|---:|---:|---:|---:|
| Mega Drive | 136 KiB | 34 | ~32 KiB | 0.16 MiB | 1.5 MiB | 0.04 ms | 0.01 ms |
| 32X | 648 KiB | 162 | ~56 KiB | 0.69 MiB | 6.2 MiB | 0.17 ms | 0.06 ms |
| Mega CD | 992 KiB | 248 | ~48 KiB | 1.02 MiB | 9.1 MiB | 0.25 ms | 0.08 ms |
| 32X CD | 1504 KiB | 376 | ~72 KiB | 1.54 MiB | 13.9 MiB | 0.38 ms | 0.13 ms |

- Mega Drive blocks: work RAM 64, VRAM 64, Z80 RAM 8. Mega CD adds PRG-RAM
  512, Word RAM 256, PCM RAM 64, CDC buffer 16, backup RAM 8. 32X adds
  SDRAM 256 and two frame buffers of 128. The two SH-2 caches (4 KiB of
  data each, plus tags) are scalars. Cartridge RAM, RAM cartridges and
  writable flash images add to this per configuration.
- The stamp table is 8 bytes per page: 3 KiB for 32X CD.
- A hash costs about what a copy of the same pages costs. A positional
  encode or decode is one full copy plus the scalar fields.
- Sixteen managed slots for 32X CD are about 25 MiB.

**What speculation costs, at these assumptions** (the review's
arithmetic, checked):

- One save and one load of 32X CD, both full: 2 × 0.376 = **0.75 ms**. At
  60 displayed frames per second that is 185 MiB/s of copying.
- An eight-frame rollback window is nine slots: 13.9 MiB, before the live
  machine, output buffers, media and metadata.
- A displayed frame at 60 Hz has 16.67 ms. After that pair, one retained
  and two speculative advances leave at most **5.31 ms** per advance;
  one retained and four leave **3.18 ms**. Presentation comes out of the
  same budget.
- Eight replayed frames inside one display interval leave at most
  **2.08 ms** each, before the restore, the captures and the next live
  frame.

These are ceilings on what an advance may cost. They say nothing about
what an advance does cost; ADR-0004 §12 has that side.

**Incremental copies do not help a rotating ring.** A slot sees every page
written since *its own* last save. In a ring of nine, each slot is saved
once in nine frames, so its incremental save copies the union of nine
frames of writes. Revision 1's "three to five times less" assumed one
frame of writes. It holds for a slot saved and loaded every frame
(run-ahead) and for loads; for a rollback ring the budget is the full
copy.

**The gate.** A speculative feature (run-ahead depth, preemptive frames,
a rollback window) is offered for a system only at a depth that P3 and
P2 have measured to fit, end to end, on both reference hosts. The
measured quantity is the tail, not the mean:

    save + load + advances × t_advance + presentation ≤ display interval, at p99

Until those measurements exist the defaults are depth 0 and no claim.

> **Note of 2026-12-23** ([issue #185](https://github.com/Tower-of-Power/topemu/issues/185)).
> The ARM64 Rust-versus-C++ tripwire that would have shared the ARM64 host
> with these measurements is retired, because the Rust SH-2 core is the
> production one and speed is tracked by instruction budgets and the
> performance census. No ARM64 result for P3 is recorded. Pages stay 4 KiB, and the
> gate above still applies to any speculative feature.

**P3 measures**, on x86-64 and on ARM64, each separately:

1. Ordinary play with no consumer; a 2-frame and a 4-frame lead; an
   eight-frame catch-up; a cache rebuild after a load; a hash per frame;
   a positional buffer per frame.
2. Workloads: hot writes to one VRAM page, an SDRAM word stream,
   alternating frame-buffer banks, sparse random writes, a bulk DMA.
3. A real ring: nine slots reused in rotation.
4. Reported per consumer: bytes actually copied, and the p50, p99 and
   worst frame times.
5. **The barrier's own cost**: stamped stores against a build of
   `top-state` with the stamp store compiled out (a benchmark-only
   feature, `bench-nostamp`, that no shipped crate may enable; §17).
   Revision 1's fallback, "set every stamp so each sync is a full copy",
   still stamps every store and so cannot measure what the stamp costs.
6. Page size 1 KiB against 4 KiB; XXH64 throughput in safe Rust; the
   scalar codec's share of a positional encode; the mirror import of
   §2.5.

---

## 12. `no_std`, allocation and unsafe

- `top-state` stays `#![no_std]` and `#![forbid(unsafe_code)]`.
- **`alloc` is used at construction only.** `MemBlock::new` is the one
  allocation in the core layer, because block lengths depend on the
  configuration (cartridge RAM, flash images). After power-on the core does
  not allocate; a test runs every composition under an allocator that
  fails on any call. `Scratch<S>` (§5.3), slots and mirrors are allocated
  by `top-session` and `top-libretro`, above the core layer. The bare-wasm
  proof build links a trivial allocator in its harness, not in a core
  crate.
- **The derive is a proc-macro crate**, `top-state-derive`, outside the
  core layer and re-exported by `top-state`. Its dependencies (`syn`,
  `quote`, `proc-macro2`) run at build time only and never reach a core
  binary. It must be registered in `tools/arch_lint.py` (§17).
- **Why no unsafe is needed.** The three places a byte view would be used
  each have a safe equivalent of the same cost: a slot copy is an
  assignment per chip plus slice copies; a hash and an encode walk fields,
  and the fields are a few per cent of the bytes. The price is one
  generated call per scalar field on encode, decode and hash. Lending
  block storage to a host would need unsafe; §2.5 avoids it with a copy.
- **When this would be reopened.** If P3 shows the scalar codec above 20 %
  of a positional encode on any system (`placeholder` threshold), the
  remedy considered first is fewer, larger fields. A byte cast would be a
  separate crate outside the core layer, with `#[repr(C)]`, a
  compile-time no-padding assertion and its own review, and it would need
  a new ADR.

Determinism rules that follow from the above: no `usize` in state, no
address or pointer value stored as data, no iteration over a hash map
anywhere in the core, explicit wrapping arithmetic, overflow checks on in
tests (Fable review §3).

---

## 13. Tests that must exist

1. **Round trip, every form.** Save, run N, load, run N: streams, hashes
   and outputs equal the first pass. At random cuts, mid-instruction,
   mid-DMA and in an open wait included (ADR-0002 §11, test 9).
2. **Fresh instance.** Encode, build a new machine from the file's
   identity, decode, continue: equal to the uninterrupted run.
3. **Derived-drop invariance.** Drop all derived data at random cuts:
   identical results. With the derived counter one step from its wrap.
   For the SH-2: alias changes, purges, and a restore with identical
   backing RAM and different on-chip cache state.
4. **Stamp invariant, against a reference.** With several slots, a hash
   cache and a cursor active under random saves, loads, decodes and
   mirror imports, every consumer equals a **full-copy reference** of the
   same machine that uses no stamps. Includes: a slot saved on machine A
   and loaded on a fresh B; slot → positional decode → the old slot, with
   a live hash cache and cursor; a new consumer's first use; the sync
   counter one step from its rebase.
5. **Write barrier.** `set16` at `PAGE − 1`; each byte lane; `write` and
   `fill` that span two and three pages and end inside a page; zero
   length at offset 0, at a page boundary and at the block's end. After
   each, an incremental restore equals a full one.
6. **Host and DMA writes between two hashes.** A mirror write, and a VDP
   DMA, each between two hashes: the second hash equals a hash of a full
   copy.
7. **Incremental hash equals a hash from nothing.** XXH64 against its
   published vectors. The end-to-end golden of §7.
8. **Schema.** Ids, keys and paths unique and never reused; a changed
   schema changes the digest; a rename does not; positional decode
   refuses a foreign schema; the schema registry catches a layout change under
   an unchanged version.
9. **Wire fixtures.** Golden positional and file bytes of a synthetic
   machine, checked in, encoded and decoded byte-identically on x86-64,
   ARM64 and a 32-bit target.
10. **Hostile input.** Truncated, oversized and random buffers; duplicate,
    missing, unknown and swapped chunks; a payload under another chunk's
    header; kind and length mismatches; an undeclared discriminant in the
    last field; a non-zero `None` padding; an out-of-range table index;
    an impossible position and record pair; a page count that overflows;
    bytes after `total_len`. Each returns an error, never panics, and
    **leaves the machine's hash unchanged**.
11. **Continuations**, on a toy CPU description kept in the test crate: a
    reordered table loads a mid-instruction file identically; a changed
    form with a migration loads `Migrated`; one with a legacy sequence
    finishes on it; one with neither is refused by name; an edited action
    arm fails `actions.lock`.
12. **Compatibility table.** Every row of §6.1 and §6.3 has a case. Each
    migration has a fixture.
13. **Size bound.** No form exceeds `size_bound`, for every composition
    and configuration in the suite, a full-difference `MediaBacked` block
    included.
14. **Media.** Save with disc 2, swap to disc 1, restore: `media()`
    reports disc 2. A one-byte flash program produces a patch with no
    byte of the base image.
15. **Persistence.** Confirmed A, live B: the file holds A. A failed
    write is retried with the same pages.
16. **Desync diagnosis.** Two machines made to differ at frame 8 and
    compared at frame 10: the report names frame 8's page and the first
    differing event.
17. **Host events.** Same-time events apply in acceptance order; a full
    queue returns `Full` and changes nothing; an event stamped before the
    cut returns `Past` and changes nothing; a movie of them replays.
18. **No allocation after power-on.**
19. **Seed.** The golden bytes of §9; fill is order-independent; two
    machines with one seed are equal; two instances of one chip differ;
    durable data overrides the fill.

Fixtures are states of our own test programs. A state of a commercial
title is a memory dump and may not be committed; nor may a patch of a
third-party image (§5.2).

---

## 14. Consequences and known risks

- Chip authors write one tagged struct, a `power_on` and a `validate`.
  They do not write serialisers.
- A snapshot is safe Rust and should cost what a `memcpy` costs. That is
  the claim P3 has to confirm.
- The write path of every memory gains a store, two for an unaligned
  word. Unmeasured.
- Explicit field ids, keys and ranges are a small tax on every state
  field, for ever.
- After 1.0, changing an instruction's micro-sequence means carrying a
  migration or the old sequence until the next major (§6.3).
- `actions.lock` forces an author to decide whether an edit changes a
  continuation. It cannot check the decision.
- The libretro build compares every exposed region with its mirror on
  every call (§2.5). Unmeasured.
- A configuration with a `MediaBacked` block has positional buffers
  padded to twice the image (§5.2).
- At the assumed copy rate, four speculative frames of 32X CD leave 3.18
  ms per advance. Whether the cores fit is ADR-0004's open risk; this
  ADR enables nothing by default (§11).
- The fixed default seed hides bugs that depend on undefined memory until
  someone changes the seed. CI must run the suite under at least two
  seeds.
- Pre-decoded SH-2 lines are rebuilt after every load. Under run-ahead
  that is every frame.
- Positional buffers for libretro copy every block in full on every save.
  On stable RetroArch that is the cost of run-ahead; the managed token
  removes it only on the development build.

## 15. Alternatives considered

- **A raw byte copy of padding-free `#[repr(C)]` structs** (Fable review
  §3). Rejected: it needs unsafe, a padding rule on every struct, and
  explicit pad fields that then become state. The typed copy costs the
  same.
- **`bytemuck` or `zerocopy` in the core.** Rejected for now: an external
  crate in the core layer and a layout discipline, to remove a cost that
  is not yet shown to exist.
- **One hand-written serialiser per chip** (STACK.md rule 4). Rejected:
  three forms and a hash would be four hand-kept copies of every field
  list.
- **A dirty bit per page.** Rejected: it serves one consumer. A ring of
  slots, a hash cache and a rewind cursor each need their own view.
- **Full copies only** (Astra: "start rollback with preallocated full
  copies"). Kept as the reference implementation of test 4 and as the
  honest budget for a ring (§11).
- **Lending block storage to the host**, with every exposed page treated
  as dirty on every call. Rejected: the storage would have to sit behind
  unsafe code in `top-state`, and conservative invalidation makes every
  exposed region a full copy for every consumer, which is most of RAM.
- **A process-global generation instead of a lineage.** Rejected: it
  needs a shared mutable counter in the core and still mis-orders two
  machines whose slots were made before either was built.
- **Copy-on-write delta chains for rollback.** Rejected: a load would walk
  the chain; full-image slots load in time proportional to what changed.
- **A second emulator instance for run-ahead.** Rejected (Fable review §3):
  exact states make it unnecessary.
- **Field names as file keys.** Rejected: a rename would break files.
- **Chunk order as instance identity.** Rejected: it is what made the two
  68000 chunks swappable.
- **Files only at instruction boundaries.** Rejected: five CPUs are not at
  a boundary at one instant, and ADR-0002 makes every stop point a legal
  cut.
- **Raw differing pages for a writable media image.** Rejected: they
  carry the unchanged bytes of the image (§5.2).
- **FNV-1a for state**, as ADR-0002 uses for event streams. Rejected for
  speed: it takes one byte at a time. Streams keep it.
- **Zero-filled memory at power-on.** Rejected: it hides the bug class
  U-0010 is about.
- **`macro_rules!` in place of the derive.** Workable and free of external
  crates. Rejected for editor support and error messages; it is the
  fallback if build-time dependencies are refused.

## 16. Open questions

1. **Compatibility window after 1.0** (owner). "Every release of the same
   major, files taken inside an instruction included" is proposed, at the
   cost stated in §6.3. The cheaper promise refuses a file whose CPU was
   inside an instruction that later changed.
2. **Default seed** (owner). Fixed, as proposed, or drawn per boot?
3. **Build-time dependencies.** Are `syn`, `quote` and `proc-macro2`
   acceptable for the derive, or must it be `macro_rules!`?
4. **Page size.** 4 KiB is from the Fable review. P3 compares 1 KiB.
5. **Hash width.** 64 bits is proposed. Movie verification may want 128.
6. **Mid-frame files.** Should a user save wait for the next frame
   boundary, so no output-in-progress chunk is needed?
7. **Fill distribution.** `Seeded` is uniform bytes with no evidence
   behind it. U-0010 decides the real one.
8. **Host-event capacity.** 64 pending events is a guess; TAS input with
   sub-frame timestamps may need more, and the size bound depends on it.
9. **SH-2 cache as scalars.** 4 KiB of data per CPU is copied whole on
   every sync, and its decoded lines die on every load (§8). If P2 or P3
   shows either matters, the data becomes a block.
10. **Compression codec and container** for files on disk: `top-session`,
    a later ADR.
11. **Appending media during a session** (owner). libretro's disk control
    can add an image at run time. Proposed: not in v1; the manifest is
    fixed at power-on.
12. **Patch cell size.** 64 bytes is a guess between bitmap size and
    patch size.

## 17. Follow-ups outside this file

This ADR edits no other file. For the orchestrator:

- `tools/arch_lint.py`: register `top-state-derive` as a proc-macro crate
  that `top-state` may depend on, outside `CORE_LAYER`; reject the
  `bench-nostamp` feature in any manifest but the benchmark's; reject a
  `*mut u8` or `as_mut_ptr` taken from a `MemBlock` anywhere; check
  `schemas/*.lock`, `actions.lock` and `continuations.lock` are present and
  unchanged by a rebuild.
- `crates/top-state/Cargo.toml`: note that `alloc` is used at construction.
- ADR-0002: done in its revision 4. It says that the map-epoch counter
  is derived, not state (its §3.4, item 7), and that host events are
  change sources in the loop of its §3.5, ordered first at one instant,
  with their capacity bound (its §3.6).
- ADR-0005: frame and audio hashes; which load reports (`Migrated`,
  `Tainted`) an integrity mode accepts; the probe's shadow memory for
  uninitialised reads.
- ADR-0006 §1.3, §1.5: memory maps and `retro_get_memory_data` point at
  mirrors (§2.5); the import is an integrity event; disk control maps to
  media selection over a fixed manifest (§3.1). Its §4.2 lists four
  things this ADR owed it: they are in §5.4 (the context mapping, the
  size bound, the token) and §10 (the journal).
- Specs: every chip spec states the power-on and reset value of each
  register, or marks it undefined and links U-0010 or its own unknown;
  and lists what invalidates each derived structure it implies.
- The netplay ADR: what follows a desync report (§7).
- P3: the measurements of §11.
- `docs/adr/README.md`: move ADR-0003 to the index when accepted.

## 18. Review disposition

Every required change of `adr-0003-0004-review-astra.md` for this ADR is
applied. §19 lists where the remedy differs.

| # | required change | where | failing scenario it fixes |
|---|---|---|---|
| 1 | bind incremental consumers to a machine history; atomic import | §4 (lineage, import, rebase), §5.3 | slot of A at counter 100 loaded on fresh B at 1; a decoded spare slot loaded incrementally; a bad final enum poisoning a session |
| 2 | close the write barrier at both ends | §2.3, §2.5 | `set16` at byte 4095; a host write through an exported pointer |
| 3 | one canonical wire schema, instance paths, validation | §2.1, §2.2, §5.1, §5.3, §6.1 | two 68000 chunks swapped; `Option` in a fixed-length buffer; a valid integer as an invalid index |
| 4 | version the whole continuation | §6.2, §6.3 | a shared EA routine saved under a caller that later changed; "refuse retired ids" against "every file loads" |
| 5 | what confirmed persistence and replay consume | §4 (`ack`), §7, §10 | confirmed A and live B flushed as B; a failed write losing A; a tree of frame 10 blamed for frame 8 |
| 6 | identity, media selection, media bytes; host-event order and bounds | §3.1, §5.2, §10 | disc 2 saved, disc 1 mounted, restore; a one-byte flash program writing 4,095 ROM bytes; the 65th event dropped |
| 7 | invalidation and cold boot reproducible | §8, §9 | a derived entry valid again after 2^32 bumps; a decoded SH-2 line surviving a changed tag; a seed lint that an unread byte trips |
| 8 | gate speculation on end-to-end cost | §11 | a ring whose "incremental" save is nine frames of writes; a fallback that cannot measure the stamp |

Corrections applied: zero-filled Z80 registers are a project choice the
spec permits beside `$FF` (§9); the hash is a tree and §0 says so (§7);
CI detects exercised behaviour changes and does not enforce the epoch
(§6.3); the sync counter's wrap is specified (§4). The optional
suggestion, a same-instance full-copy reference, is test 4.

## 19. Disagreements with review

The eight required changes are all accepted as problems. In four places
the rule here is not the one the review proposes.

1. **A lineage mismatch makes `load` copy everything; it does not refuse**
   (review 1 asks to "restrict incremental load to that lineage"). The
   incremental path is restricted exactly so. But a full load of a slot
   of the same identity is correct on any machine, and the callers that
   meet a mismatch (a file decoded into a spare slot, a slot handed to
   another instance) want that load. A refusal would make each of them
   carry a second code path whose only content is "copy all pages".
   Identity mismatch is the case that refuses.
2. **The host gets a mirror, not conservative invalidation** (review 2
   offers either). Evidence: an invalidated region must be re-copied by
   every consumer on every call, and the exposed regions are most of RAM
   (about 1.1 of 1.5 MiB on 32X CD), so stamps would stop paying exactly
   in the libretro build that needs them for hashing. And invalidation
   presupposes that the host holds a pointer into a block, which needs
   unsafe code in `top-state`. The mirror costs one comparison of the
   exposed bytes per call (`estimate`, to be measured).
3. **The 1.0 promise is kept by retention, not narrowed** (review 4 offers
   either). A promise with an exception the user cannot predict ("unless
   a CPU happened to be inside an instruction we later touched") is not
   one a user can rely on, and the exception cannot be avoided by saving
   at a better moment. The cost falls on us and only when an instruction
   sequence changes after 1.0. The narrower promise is put to the owner
   (§16, Q1).
4. **The sync counter's wrap is specified and tested once, and is not
   treated as an operating condition** (the review's correction: "a u64
   does wrap"). It does, arithmetically, and revision 1's "never wraps"
   was the wrong sentence. The rebase rule removes the unstated bound.
   No budget, benchmark or fallback is designed around it: at 10^6
   synchronisations per second the counter lasts 584,000 years. The
   derived counter is a `u32` and does wrap in days; that one is treated
   as real (§8).

## Supersession

None.

## Revision history

- r1, 2026-11-29, fable-5.2: first proposal.
- r2, 2026-11-29, fable-5.2: applies `adr-0003-0004-review-astra.md`
  (accept with changes): lineages and restamping imports; a write barrier
  over whole ranges and host mirrors; instance paths, one wire schema, a
  schema digest and validate-then-commit loads; versioned continuations
  with a retention obligation after 1.0; persistence and desync diagnosis
  from confirmed images; media manifest, selection and patches; host-event
  order and backpressure; wrap rules for both counters; a frozen fill
  function with golden bytes; the speculation gate and its measurements.
  Disagreements in §19. Status stays PROPOSED.
- r3, 2026-11-29, fable-5.2: consistency with ADR-0002 r4; no decision
  changed. §3: the receiving-record row lists the r4 fields (`edge_id`
  in place of the edge latch, the filter's taps, the received level and
  the one before); the accepted-edge row says count. §7: "every return
  is a canonical cut" now excepts the provisional pass of ADR-0002 §7.1,
  which is never hashed. §10: an event stamped before the cut is refused
  with `Err(Past)`, which the text implied and did not say; making room
  in a full queue means running to a target *after* the earliest pending
  event, because a target is exclusive (the text said "to" it, which
  applies nothing); the same-instant order also names device and stage
  changes; ADR-0002 §3.6 is cited. §13 test 17 gains the `Past` case.
  §17: the follow-up for ADR-0002 is marked done. Inputs cite ADR-0002
  r4. Status stays PROPOSED.
- 2026-12-01, prior discussion (reference 174 O7), wording only: the first row of the
  §6.3 table said a File with the same schema digest, epoch and identity
  loads exact. It now adds the condition §6.1 and §6.2 already set, that
  each chunk layout and CPU continuation key also match. No decision
  changed, and the code followed §6.2 before the edit.
