<!-- SPDX-License-Identifier: MPL-2.0 -->
# State File format, container version 2

The byte format of a savestate file: the **File** form of ADR-0003 §5–§6, as
amended by ADR-0007 §12.1. ADR-0003 says what the format must guarantee and
why. This document says which bytes are written, so that a reader can be
built from it without reading `crates/top-state`.

- Implementation: `crates/top-state/src/snapshot/file/`, `codec.rs`,
  `memory.rs`.
- An independent implementation of this text, `tools/state_file_format.py`,
  rebuilds the frozen fixture `crates/top-state/tests/fixtures/test-v2.hex`
  byte for byte and recomputes the fixed layout digests of `schemas/*.lock`
  (`tools/tests/test_state_file_format.py`, run by CI). A change to the
  encoder that this text does not describe fails there.
- Status: **not frozen.** Before 1.0 the only promise is that a file loads
  on the build that wrote it (ADR-0003 §6.3). From 1.0 every rule here is a
  compatibility promise for the major version. §11 lists what is still
  expected to change.

All integers are big-endian. `XXH64(x)` is XXH64 with seed 0 over the bytes
`x`, stored as a big-endian `u64`.

## 1. File

```
file   := header chunk* end
header := "TOPS" format:u16 behaviour_epoch:u32 schema:u64 flags:u32      22 bytes
```

| field | value | a reader |
|---|---|---|
| `format` | 2, the container version | 0: refuse as malformed. 1: refuse as `OlderFormat(1)`. Above 2: refuse as *newer* |
| `behaviour_epoch` | the writer's behaviour epoch (ADR-0003 §6.3) | above its own: refuse, *newer*. Below: load, marked `Migrated` |
| `schema` | the writer's schema digest (ADR-0003 §5.1) | does not compare it with its own. It must equal the copy in the identity chunk (§3) |
| `flags` | 0 | not 0: refuse |

The header has no checksum of its own. The identity chunk repeats
`behaviour_epoch` and `schema` under one, and a reader refuses a file where
the two copies differ.

## 2. Chunk

```
chunk := type:[u8;4] path:[u8;4] kind:u8 version:u16 layout:u64 len:u32     23 bytes
         payload:[u8;len] sum:u64
sum   := XXH64(the 23 header bytes ‖ payload)
```

| `kind` | payload | `type` |
|---|---|---|
| 0 | identity (§3), or the end marker (§7) | `"IDEN"`, `"END "` |
| 1 | the scalars of one instance (§4) | the instance's chunk type, such as `"M68K"` |
| 2 | one memory block (§6) | `"MEM"` followed by the block's key as one byte |
| 0x80–0xFF | session data that is not machine state (thumbnail, output in progress) | the session's |

- `path` is the instance path (ADR-0003 §2.1): the keys from the system root
  down, zero-padded. A block's path is the path of the chip that owns it.
- **A chunk's key is `(type, path, kind)`.** No two chunks of a file share a
  key.
- `version` is the version of the chunk's payload layout. `layout` is the
  layout digest (§5) of the payload as the writer understood it.
- **Order.** The identity chunk is first and the end marker is last. A
  writer emits scalars in the composition's visiting order and blocks in
  ascending `(path, key)`. A reader accepts the chunks between the first and
  the last in any order.
- A chunk of kind 0x80 or above is skipped by the core, after its checksum
  and its key have been checked like any other.

## 3. Identity chunk

`type "IDEN"`, path 0, kind 0, version 1. The layout digest is fixed (§5).

```
identity := behaviour_epoch:u32 schema:u64
            major:u16 release:u32
            seed:u64 profile:u8
            fields:u16 (name_len:u16 name value_len:u32 value)*
            media:u16  (hash:[u8;32] len:u64)*
            fingerprint:[u8;16]
            cut
cut      := domain:u8 edge:u64
```

| field | meaning | a reader refuses when |
|---|---|---|
| `behaviour_epoch`, `schema` | copies of the header's | either differs from the header |
| `major` | the writer's major version | it is not the reader's |
| `release` | the writer's release number within the major | it is above the reader's: *newer* |
| `seed`, `profile` | the power-on seed and fill profile (ADR-0003 §9). Profile: 0 `Seeded`, 1 `Zeros`, 2 `Ones` | either differs from the machine's, naming `power-on seed` or `power-on profile` |
| `fields` | every `config` value of the machine (ADR-0003 §3.1), in an order the composition fixes: a name in UTF-8 and the value's bytes | the count differs, or a name or value differs, naming that field |
| `media` | the media manifest in order: each medium's hash and length. Media bytes are never in a file | the count differs, or an entry differs, naming its index |
| `fingerprint` | the 128-bit identity fingerprint | it differs from the machine's |
| `cut` | the canonical cut the state was taken at: time domain (0 Mega Drive master clock, 1 CD) and edge count | the domain is not a declared one |

Nothing may follow `cut`.

### 3.1 Cartridge Mega Drive

The composition writes major 0, release 1 (0.1.0), and its current
zero-fill power-on profile, seed 0. Its identity fields in wire order are:

| name | bytes |
|---|---|
| `MD board` | positional encoding of the board straps and refresh policies |
| `cartridge board` | the PCB fingerprint input, including mapper, save device, wiring and clock |
| `strict video` | one boolean byte |
| `table fingerprint` | four big-endian u64 values: composition table revision, then Fast, Exact and Audit resource fingerprints |
| `host-event capacity` | queue capacity as a big-endian u16 |

The manifest starts with the normalized cartridge, followed by TMSS
firmware and SVP IROM when installed, in that order. The MD reader checks
the identity cut against the restored mixer's MD master-clock position.
Before committing, it checks the 68000 and Z80 continuations against their
board transaction records. An active retry must identify the same request,
and a CPU waiting for a receipt must have one at the appropriate phase.
A reset-abandoned record still owes its bus effect. The CPU does not own its
result. The CPU clock grids, last receiving edges, outstanding bus deadlines
and next scheduled changes must also be consistent with the exclusive cut.
A CPU and the board must name the same settled reset capture, and the
capture and release latches of each reset record must be the ones its
receiver leaves for the level it shows.


## 4. Scalar chunk

`kind 1`. The payload is the instance's scalar struct in the **File
encoding**:

```
struct := (field_id:u16 wire:u8 len:u32 value:[u8;len])*      ascending field_id
```

Every field of the struct is present, once, in ascending id. `len` is the
length of `value`. A fixed field gets its length from its type. A final
variable section (ADR-0097) gets its entry count from this byte length.

| type | `wire` | `value` |
|---|---|---|
| `u8` `u16` `u32` `u64` | 1 2 3 4 | the integer |
| `i8` `i16` `i32` `i64` | 5 6 7 8 | two's complement |
| `bool` | 9 | one byte, 0 or 1 |
| `[T; N]` | 10 | N values of `T`, one after another, with no field header between them |
| `Option<T>` | 11 | one tag byte, 0 or 1, then the full width of `T`. For `None` those bytes are zero |
| a nested struct | 12 | a `struct` as above: the nesting repeats the field headers |
| a fieldless enum | 13 | its `repr` integer, `u8` or `u16` |
| `Epoch` | 14 | `ref_origin edge_origin num den phase`, five `u64` |
| `Ratio` | 15 | `p q`, two `u16` |

A variable section uses wire 10 and a positive fixed entry width. The
length must be an exact multiple of the entry width. A zero length means
an empty section. T340 v1 field 13 stores one `Option<GfxContinuation>`
per saved PC/ST frame, oldest first. Every value has one encoding.

A reader refuses, naming the chunk: a field id that is not the next one of
the struct, a `wire` or a `len` that is not the field's, a `bool` or an
`Option` tag other than 0 and 1, non-zero bytes after a `None` tag, an
undeclared enum discriminant, a value outside the field's declared range,
an index outside the table it indexes, and any byte after the last field.

### 4.1 A CPU's chunk

A CPU that runs from a generated table (the 68000, the Z80) does not write
its table indices. Its chunk is this struct:

```
cpu image := 1: latches       the CPU's scalar struct, with its two table indices written as 0
             2: address       a nested struct:
                  1: form:u16            the stable id of the instruction form (ADR-0003 §6.2)
                  2: digest:u64          the form's continuation digest in the writer's tables
                  3: behaviour_rev:u32   the writer's behaviour revision of this CPU (ADR-0007 §12.1)
                  4: segment:u8          which of the form's segments
                  5: step:u16            the micro-op, counted from the start of that segment
                  6: position:u8         the position inside the micro-op, equal to its latch when active
```

`segment` is 0 source operand, 1 destination operand, 2 execute for the
68000, and 0 normal, 1 interrupt-mode-0 for the Z80. Segment 255 is reserved
for an absent continuation. In that case every other address field is 0.
The reader compares this representation without looking up any entry or
micro-op. An active continuation always has a real segment, even if its
micro-op happens to occupy runtime table index 0.

The 68000 has no continuation at `Boundary`, including STOP, double-fault
halt and reset hold. The Z80 has no continuation at `Boundary`,
`EndBoundary`, `Reset` or `HaltSample`, or while waiting for an opcode or
acknowledge byte to select a form. A Z80 with a selected HALT dummy cycle
or a paused micro-op under BUSACK still carries its address. In an image
with no continuation the segment latch is 0 and the condition latch is
`Next`. Its id is 15 on the 68000 and 2 on the Z80.

The `cond` latch is a `u8` stable id declared in the CPU's
`microprogram.json` under `condition_ids`. That map is append-only: a
name keeps its id, a condition that is no longer used stays in the map with
its id reserved, and a new condition gets an unused id.
`tools/check_schema_history.py` enforces this against the merge base. The
supported ids are validated as scalar values; the layout descriptor covers
the field's width and never the current set of conditions.

A reader does the following.

1. Refuse nonzero table-index latches.
2. Require the absent address when the latch state has no selected form,
   or a real segment when a form has been selected.
3. For an active continuation, look up the form by id. If its digest and
   the CPU's behaviour revision match, recompute the indices from
   `(form, segment, step)` and require that re-encoding gives the same
   address. This is an **exact** continuation.
4. Otherwise refuse as *newer* if the CPU's behaviour revision in the
   address exceeds the reader's.
5. Otherwise use the migration or legacy sequence for
   `(form, digest, behaviour_rev)`, marking the load `Migrated`. If
   neither exists, refuse and name the CPU's chunk and form.

A Z80 whose data-timed fetch has received its byte holds both the decode
latch and the result latch. Its address is then the first micro-op of the
form that byte selects in the current opcode space, in the IM 0 segment
for an acknowledge byte. The reader refuses any other form, segment or
step there.

The SH-2 currently uses the positional scalar codec. Its saved class id,
class revision and behaviour revision are all zero in idle, sleep, reset
hold or double fault with no active CPU transfer. Reset entry, instruction
execution and unfinished transfers retain their class and revision checks.

## 5. Layout digest

The `layout` of a scalar chunk is `XXH64` of the **File descriptor** of its
payload type, the bytes this grammar produces:

```
integer   := "u8;" | "u16;" | "u32;" | "u64;" | "i8;" | "i16;" | "i32;" | "i64;"
bool      := "bool;"
array     := "[" N:u64 descriptor(T) "]"
sectioned := struct "section(" field_id:u16 descriptor(T) ")"
option    := "?" descriptor(T)
enum      := "enum(" descriptor(repr) discriminant* ")"     each discriminant as its repr integer, ascending
struct    := "{" (descriptor(field type) field_id:u16 bound? ";")* "}"     ascending field_id
bound     := "range" lo hi        both written as the field's type
           | "index"              a field that indexes a generated table
Epoch     := "epoch;"
Ratio     := "ratio;"
```

- Names are not in it. Renaming a type or a field changes nothing.
- **The length of an indexed table is not in it.** A table that is
  regenerated longer or shorter leaves the layout as it was, because a file
  never holds the index (§4.1). The positional form's schema digest does
  hold the length (`"index" len:u64`).
- An id, a type, a range, an enum's discriminant set, or the layout of any
  nested type changes it.

Three layouts are fixed strings:

| chunk | `layout` is `XXH64` of |
|---|---|
| `"IDEN"` | `epoch:u32 schema:u64 major:u16 release:u32 seed:u64 profile:u8 fields:u16 (name:u16+bytes value:u32+bytes)* media:u16 (sha256 len:u64)* fingerprint:16 cut:Time` |
| `"END "` | `count:u32` |
| every block | `key:u8 class:u8 len:u32 form:u8 bitmap cells` |

The registry in `schemas/*.lock` lists the digest of every
`(type, version)` ever written, blocks under the type `"MEM "`. A writer
does not write, and a reader does not read, a chunk whose `(type, version,
layout)` is not a row of it.

Each visible regular `.lock` file directly under `schemas/` contributes to one
global table. Append a new tag and version to the owning family's file, creating
it with the first layout. A new reusable chip gets its own file, named after its
crate (`schemas/top-t11.lock`), so that two chips added at the same time do not
conflict. `shared.lock` keeps the chips registered before that rule, with their
later versions. Use `format.lock` for framing, block and synthetic fixture
layouts. Each row contains an eight-digit hex tag,
decimal version and 16-digit hex digest separated by whitespace. Comments start with
`#` on their own line. Duplicate keys across files are errors even if the
digests match. The history check reads either the legacy root `schema.lock`
or all partitions at the trusted revision and compares the union by key.
Filenames and row order have no wire representation.

## 6. Block chunk

Both `Stateful` visitors must enumerate identical IDs in strictly increasing
(path, key) order with nonzero keys. `Synced::new` checks both traversals at
construction. The layout must stay fixed thereafter. For fixed fields, use
`top_state::ordered_blocks!` as in 3DO to generate both visitors from one
compile-time checked list. A field bound to the wrong constant panics.
Optional blocks and delegated subtrees use explicit visitors.

`kind 2`, version 1.

```
block := key:u8 class:u8 len:u32 form:u8 body
         class: 0 volatile · 1 durable · 2 media-backed
         form:  0 pages (class 0 and 1) · 1 patch (class 2)
```

`key`, `class`, `len` and `form` must be those of the machine's block with
that path and key. `len` is never used to size anything.

**Form 0, pages.** A page is 4096 bytes; the last page of a block has the
block's remaining length.

```
body := bitmap pages
```

`bitmap` has one bit per page, `ceil(pages / 8)` bytes. Page *i* is bit
`i mod 8` of byte `i div 8`, least significant bit first. The bit is set
when the page has a non-zero byte. `pages` holds the set pages only, in
ascending order, at full length. A page whose bit is clear is all zeros.

**Form 1, patch** (ADR-0003 §5.2). The same shape with 64-byte cells:

```
body := bitmap cells
```

A cell's bit is set when the cell differs from the base image, and the cell
is then stored as its bytes XOR the base's. No byte of the base image is in
the file. The base is the manifest entry the identity chunk names, and the
fingerprint covers it.

A reader refuses, naming the block: a set bit past the last page or cell, a
present page or cell that is all zeros (the state then has a second
encoding), a body shorter or longer than its bitmap announces.

## 7. End marker

`type "END "`, path 0, kind 0, version 1. The payload is one `u32`: the
number of chunks before it, session chunks included. Nothing follows it.

A slot on disk may be this file inside another one: with a label and a picture
around it (`crates/top-session/src/state.rs`), and packed if it is longer than
1 MiB (`crates/top-runtime/src/slot.rs`, ADR-0071 §8). A reader of slots opens
those first. This format does not change with them.

## 8. What a reader does

A load is validate, then commit (ADR-0003 §5.3). Everything below happens
before the machine is touched, and a refusal leaves it exactly as it was.

1. Header (§1).
2. Walk the chunks to the end marker: each `len` against the remaining
   bytes, each checksum, the first chunk's key, the count, no byte after
   the marker, no duplicate key. The reader allocates nothing: the
   directory it fills has a capacity fixed when the machine was built, and
   a file with more chunks is refused.
3. Identity (§3).
4. For each instance the machine has: its chunk must exist; a `version`
   above the reader's is *newer*; an equal version must have the reader's
   `layout`, else `SchemaDrift`; a lower version is migrated step by step,
   each step by the function kept for it, and a missing step is refused by
   the chunk's name and version. A CPU's address is then resolved (§4.1).
5. The cross-field check of the whole machine (ADR-0003 §2.2), then
   the checks that tie chunks to each other and to the cut (ADR-0003
   §6.2). On the cartridge MD they are listed after this list.
6. The media selection the scalars now name must be one the host can
   supply. A user override loads it marked `Tainted`.
7. For each block the machine has: its chunk must exist and pass §6.
8. A chunk of kind below 0x80 that no step used is refused: the file is
   from another machine.
9. Commit. The report says `Exact` or `Migrated`, and whether `Tainted`.

On the cartridge MD, step 5 also requires, at the image's cut:

- **CPUs against the board.** Each CPU's continuation agrees with its
  transaction record: retry token, request, receipt, settled reset
  capture, scheduler mode and clocks (reference 174 O8). A Z80 at `Finish` holds
  its sample exactly when the record's sample edge came before the
  effect, and a Z80 in or after its cycle knows the record's effect
  unless it saw the wait open. A Z80 sampling an internal cycle ends it
  one clock later. A Z80 sampling between HALT dummy cycles is halted.
- **Dormant CPUs.** A dormant Z80 stands in reset, between HALT dummy
  cycles, or holding the bus. Unless a wake is scheduled, it stays there
  under the lines it receives: no bus request and no interrupt it can
  take while halted, the bus request still asserted while it holds the
  bus. Holding the bus, its clock has moved only to the cut since it
  acknowledged.
- **Lines against their sources.** The Z80's bus acknowledge is the
  board's, at once or at its scheduled edge. The 68000's received
  interrupt level is the one the VDP's pending interrupts drive. The
  Z80's INT stands only while the VDP's V counter holds 224 or 240: the
  raster raises it at H=1 of the first blank line and drops it at the
  next V step, so V cannot have moved while it stands, whatever the mode
  registers did since (F2b). Bus
  request, bus acknowledge, IPL and Z80 INT are direct lines: their
  stage latches hold their power-on values, a line that counts no edges
  has none, and the Z80's sampled inputs from them carry no edge or time;
  NMI is not connected. No line changed after the cut, and a reset
  record that has seen a change holds the level before it.
- **Bus holds.** The DMA master holds the 68000 bus exactly while the
  arbiter records its hold, and only while the VDP requests the bus. Its
  outstanding read is the one in its record, and that record's pending
  effect is not before the cut. The main bus's read-modify-write lock
  stands exactly from the grant of a 68000 `TAS` read to the grant of its
  write, and the sound bus's only then.
- **VDP.** An open wait on the data port means the port is not ready,
  and a data-port write whose effect is scheduled has a free FIFO entry
  in an unlocked port. Its DMA may have become unsupported since the
  grant, which a scheduled write does not wait for. The last dot started before the cut, the next one not before it, and
  a dot is at most 30 ticks.
- **Deadlines.** The I/O chip's next output change is not before the cut
  and the edge it has reached is not after it.
- **One spelling.** The scheduling latches a writer settles (§9) are
  settled.

`Migrated` is: an older behaviour epoch, an older chunk version, or a
continuation that was not exact. Such a session makes no determinism claim
(ADR-0003 §6.3).

## 9. What a writer does

A writer runs only at a canonical cut (ADR-0002 §7): it refuses a
provisional pass. A state has **one** file: equal states of equal machines
give equal bytes, and a reader accepts no second spelling of a chunk. The
largest file of a machine with fixed fields is fixed when it is built.
For a variable section, call `file::buffer_requirements` at the cut being
saved. No file exceeds the bound for that cut.

Some board latches are cleared lazily, when the scheduler next enters
the CPU they belong to, so their live value depends on where a run call
ended and is not the same under Play and under Exact. The cartridge MD
writes them settled: a CPU that is not dormant and has reached its wake
has none. Settled, they change no schedule (reference 174 O11). A CPU's reset wait
is cleared in its exit phase (reference 251), so a CPU out of reset awaits no
release, and the reader refuses an image where one does.

## 10. Changing a chip

| change | what it needs |
|---|---|
| rename a type or a field; reorder declarations | nothing |
| regenerate a CPU table; reorder it; change its length | nothing in the chunk. The form digests decide §4.1 |
| add, remove or retype a field; change a range or an enum's discriminants; change a nested type | a higher chunk `version`, a new row in `schemas/*.lock`, the old struct kept next to the new one, and a migration from it with a fixture. A removed id goes into `#[retired(..)]` and is not used again |
| change what a hand-written action or helper does | the action's `rev` or the CPU's `behaviour_rev` (ADR-0007 §12.1). Every continuation of that CPU is then a new one |
| change an instruction form's sequence | a new continuation digest. From 1.0, a migration or a legacy sequence for the old one |
| add a CPU condition | an unused id in `condition_ids` (§4.1). An assigned id never changes and is never reused |
| change any emulation result | the behaviour epoch |

CI holds the first two columns of that table together: `schemas/*.lock` and
the `condition_ids` maps may only gain rows relative to the merge base
(`tools/check_schema_history.py`), and a struct that changed under its
version cannot write or read a chunk.

The MD `MACH` chunk v2 adds the PSG filter history at field 11. Loading
v1 preserves all timing and mixer counters and starts the missing history
at silence. After 64 native samples (under 0.3 ms) every history entry
comes from the restored chip. The File reader reports a migrated load.
Positional and rollback images require the matching layout and epoch.
The projection changes the MD, Mega CD and 32X behaviour epochs to
4, 6 and 11 respectively. The VA3 midband PSG gain advances them to
5, 7 and 12. MACH v3 adds unscaled FM partial sums by output cell and
64 native PSG samples by section at field 12. File migration from v2
preserves the aggregate FM and PSG history for uninterrupted default
playback. Both v1 and v2 start missing per-source history at zero.
It fills within one PCM interval for FM and 64 native samples for PSG.
Profile, gain and mute settings belong to the host. A File load and a
same-instance rewind use the destination's current mix settings.

MACH v4 saves the debug selector at field 13. Older images migrate to
selector zero, matching the only debug register those writers addressed.
The MD, Mega CD and 32X behaviour epochs are 6, 9 and 13 respectively
after the plane-size and debug-register changes.

MACH v5 adds complete-frame FM reconstruction at field 14: converter fill
phase, partial per-source pin sums, held frame sums, partial output-interval
areas and the separately tracked OPN2 slot phase. Power-on/reset holds the
+3 pin pedestal; reset preserves the unfinished converter frame and prior
output area. V1–v4 Files seed missing reconstruction history from the
restored OPN2 slot in `load_scalars` and use the current projection. The
reader reports `Migrated`; it promises no deterministic continuation of
old audio. There is one playback path for Play and Exact. The behaviour
epochs are MD **9**, Mega CD **13**, 32X **22** on GRID / **21** on the
legacy epoch grid, and PBC **7** (alternate warm-reset policy: **8**).
PBC retains its content/reset-profile fingerprint seed (5 / 6) so matching
v4 Files can migrate; a different reset policy is still refused. Positional
and rollback images require the current descriptor and epoch. The refreshed
MD audio-headroom peak golden (8805 → 8346) records the new projection,
without changing the board or host gain.

MACH v6 adds the canonical MD output projection at field 15 (`u8` enum):
**0** retains raw-slot averaging at the old ×32 pin scale; **1** retains
v5 complete-frame reconstruction at that scale; **2** selects the adopted
2528/15 mean-pin and 2,588,593/720,000 PSG reference conversions. Cold
machines select 2. File v1–v4 migration selects 0, preserving partial raw
pin sums and per-source history; v5 selects 1, preserving all converter
history. This supersedes v5's migration-to-current-output policy above.
A v6 resave retains the selection, including after reset, and Positional,
rollback and state hashes carry it. Missing pre-v3 stem/filter histories
still warm up as documented above. Source percentages and mutes remain
host settings. `System::audio_projection()` exposes the saved compatibility
key on MD/PBC, Mega CD and both 32X compositions; movie/netplay admission
must compare it with the configuration fingerprint and behaviour epoch.

The reference-level change advances MD to **10**, Mega CD to **14**, 32X
to **23** on GRID / **22** on the legacy epoch grid, and PBC to **9**
(alternate warm-reset policy: **10**). PBC skips 8 to avoid reusing the
prior alternate-policy epoch; its content/reset fingerprint remains 5 / 6.
Matching PBC v4 (epoch 5 / 6) and v5 (7 / 8) Files remain loadable.
The six-voice-plus-PSG acceptance golden now reaches both signed PCM rails
(peak 32768, RMS 27582.6386, 33690 rail-valued samples out of 96000).
This overload clipping is permitted by the adopted reference contract;
source gains and expansion units are unchanged. Desktop makeup is unity
for MD/PBC, Mega CD and 32X.

Standalone PSG normalization supersedes the former 79/15 desktop boost
for Sega 8-bit systems. The canonical PCM change advances SMS/GG to epoch
19, Enhanced PSG to 20 (revision 2), SG/SC to 21, the linked GG pair to 2,
ColecoVision to 3 and Pyūta Jr. to 2. Mixer layouts retain unscaled areas
and grid phase. Older compatible Files migrate at the new gain. The GG
pair requires its exact epoch and Enhanced PSG requires its matching
revision.

A warm reset of a single Sega 8-bit console now keeps the devices and the
held buttons at its controller ports. That advances SMS/GG to epoch **22**,
Enhanced PSG to **23** and SG/SC to **24**. No chunk layout changes, and Files
of the earlier epochs load as `Migrated`. The linked GG pair stays at 2.

MACH v7 records the shared fast VDP DMA and first-rise six-button timing
on native MD and cartridge 32X. It reads the v6 payload as-is and reports
`Migrated`. Positional images bind MD epoch **12** and 32X epochs **37**
(legacy), **38** (grid), **39** (peer), and **40** (cooperative). Mega CD,
which already uses both timing rules, and the Z80-only Power Base
Converter use MACH v6.

MACH v8 appends the board output filter to the timing block: the selected
board, a `seeded` flag and 13 signed 64-bit history values
(`crates/top-audio/src/md/filter.rs`). Native MD and cartridge 32X, which
were one revision ahead, write the same layout as v9. Mega CD, 32X CD, Mega
LD and the Power Base Converter write v8. Revisions 6 and 7 load with the
bypass and an unseeded history, report `Migrated`, and go on with the sound
they were saved with. No behaviour epoch changes: the chunk revision and
the Positional descriptor, which includes the timing layout, both move.
The filter is output shaping for the host, so the state hash of every
machine that contains the timing block reads field 16 as the unseeded
bypass. Files, rollback slots and Positional images carry the real value.

MACH v10 wraps the v8/v9 clock with the 44.1 kHz reconstruction state
for Mega CD, 32X CD and MD+ with resident audio. It saves the FIR window,
queued pairs, phase, running flag, last admitted MD+ position and pending
CD-DA flag. The MCD accumulator still orders tied changes and retains the
post-fader pair. Older Files start with an empty filter. Other profiles,
including the PAC with its own routed stems, keep their v8/v9 clock chunks.
The shared MD Positional descriptor changes the schema digest in File
headers even on plain MD and cartridge 32X. The PAC keeps its original
Positional layout because its bridge supplies both disc stems. The filter
advances even when output is discarded and participates in the state hash.

Mega CD's `mcd-cd-boot-nonstrict-v2` / `msu-md-physical-nonstrict-v2`
reset and CDD contract advances its behaviour epoch to **15**, after the
reference-level audio epoch above. MCD v8 removes the RES0 busy deadline and
adds independent IFL2 and first-command state. Earlier profile Files are
refused through the normal identity check; no migration is supplied for
this pre-release change ([CD boot §9](../../crates/top-core/src/mcd/mod.rs)).

The timer/stopwatch contract ([CD boot §14](../../crates/top-mcd/src/gate.rs))
advances Mega CD to epoch **16**, with `mcd-cd-boot-nonstrict-v3` /
`msu-md-physical-nonstrict-v3`. Odd-byte timer reloads and phase-preserving
stopwatch clears change execution; the scalar layout remains MCD v8 and
its historical schema rows are unchanged. Earlier profile Files are refused
with the normal identity message before scalar decoding. Strict Files also
bind epoch 16, reflecting the narrower stopwatch/timer access boundary.

## 11. Pre-1.0 compatibility

Version 2 refuses version 1 files at the header before consulting chunk
migrations. Version 1 was written under the pre-1.0 policy, which guaranteed
loads on the writing build. The CPU chunk versions increase to 4 for
`M68K` and 3 for `Z80 ` for the stable condition id and absence rules.
The SH-2 scalar chunk increases to version 5 for the dormant key.

Cartridge MD identity fields are specified in §3.1. A future SH-2 File
adapter maps `form` to the class id and `digest` to the class revision,
using the absent address when no class is live.

**Mega CD M2e CD player.** `MCD ` v9 adds the CDD's two stored DEF bits
and the CD-DA box accumulator (previous output-grid tick, elapsed drive
subticks, signed stereo area and held pair). Both expansion accumulators also
store their common subtick denominator. CD-DA normally uses the drive's
16.9344 MHz epoch; an asynchronous RES0 mute incorporates the CD oscillator's
exact phase by scaling to their least common denominator, without rounding
to a future drive edge. Once an output box is complete, its empty accumulator
returns to the primary clock denominator (CD for PCM, drive for CD-DA), so
past secondary-clock publications do not remain in canonical state. Restore
checks its cursor against the MD audio grid and its held pair against the
stream. This preserves a partially mixed output interval through File,
rollback and positional images, including during seeks and fades.

Mega CD advances to behaviour epoch **17** and the non-strict identities
`mcd-cd-boot-nonstrict-v4` / `msu-md-physical-nonstrict-v4`. Both bind the
12-report-plus-distance seek model, paused/no-move track jump, stored DEF
without a filter and interval-averaged CD-DA output at 48 kHz
([`crates/top-mcd/src/cdd.rs` §4–5](../../crates/top-mcd/src/cdd.rs)).
Earlier profile identities are refused before scalar decoding; strict
identities also bind epoch 17. Pre-release v8 Files are not migrated.


**Mega CD M2d tray and disc sets.** `MCD ` v10 adds board field 16,
`inserted: Option<u32>`. The CDD's existing state 5 is the open tray; the
selected member (or none), TOC acquisition, head, CDC and audio continuation
are ordinary saved state. Validation checks the selected index against the
prepared immutable set before applying any state. A load invalidates the
host-only frame cache and refetches from the restored member.

The machine and File identities bind `top-disc-set-v1`: SHA-256 of that ASCII
domain, a big-endian u32 member count, then the ordered 32-byte canonical
`disc-canon-v1` fingerprints. The empty set has count zero. The inserted
member's TOC and media digest no longer bind configuration identity. A state
therefore loads from any initially inserted member of the same ordered set;
a different, missing or reordered set is refused. MSU-MD uses a one-member
set through the same provider interface (CUE now, CHD when available).

The profiles advance to `mcd-cd-boot-nonstrict-v5` and
`msu-md-physical-nonstrict-v5`, behaviour epoch **18**. Pre-release v9 and
earlier identities are refused; there is no migration. Earlier schema registry
rows remain for format history. Positional images require the new layout.

The BIOS CD player fix advances both non-strict identities to v6 and the
behaviour epoch to **20**. The CDD now retains the TOC state for a loaded
disc until a transport command changes it. The `MCD ` v10 field layout
still applies. Earlier identities are refused before scalar decoding.
See the BIOS player follow-up.

The CDC streaming correction and DMA fixes advance both non-strict identities to
v7 and the behaviour epoch to **21**. `MCD ` v11 adds two optional 16-bit
CDC SRAM pointers, field 24 for the in-flight capture and field 25 for the
last complete captured block. The captured bytes already live in saved CDC
SRAM. Pre-release v10 and earlier identities are refused.

The stopped-drive transport rules advance both non-strict identities to v15
and the behaviour epoch to **29**, and 32X CD to `0x3243_4409`. The CDD
accepts pause and resume in every closed-tray state with a disc, and a stop
returns the head to 00:02:00. Field layouts are unchanged. Earlier
identities are refused before scalar decoding.
See [`crates/top-mcd/src/cdd.rs`, "Pause, resume and
scan"](../../crates/top-mcd/src/cdd.rs).

SH2 v6 drops fields 4 (retirement count) and 29 (last accepted interrupt).
They are observations, not state. With it the SH7604 DMAC reads DS from CHCR
bit 6 and DL from bit 5. Positional 32X images bind epochs **42** (legacy),
**43** (grid), **44** (peer), **45** (cooperative) and **46** (PRO cart), and
32X CD advances to `0x3243_440a`. No migration is supplied for this
pre-release change.

SH2 v7 adds field 59 (`left_power_on_reset`), recording whether the chip has
left its power-on reset so `warm_restart_vectors` selects vectors 8 and 12 on
subsequent external resets without relying on power-on reset being edge 1.
Positional 32X images bind epochs **47** (legacy), **48** (grid), **49**
(peer), **50** (cooperative) and **51** (PRO cart), and 32X CD advances to
`0x3243_440b`. No migration is supplied for this pre-release change.

Z80 and VDP DMA reads of the 32X PWM registers (`$A15130–$A15139`) now cross
to the PWM device in serial mode instead of returning zero. Field layouts are
unchanged. Positional 32X images advance to epochs **52** (legacy), **53**
(grid), **54** (peer), **55** (cooperative) and **56** (PRO cart), and 32X CD
advances to `0x3243_440c`.

Cooperative Play now runs both SH-2s up to an adapter control write with
the old map and preserves the interrupt entry kind across a cut in the
existing `SH2 ` v8 field 46. Cartridge 32X advances to **57** (cooperative)
and **58** (PRO cart). Its serial epochs stay at 52–54. Both 32X CD profiles
share the new epoch `0x3243_440d`. Chunk layouts are unchanged.

An SH-2 turn of cooperative Play is now up to 200 clocks long and ends at the
registers that both CPUs share (`cooperative/4`). The saved turn counter can
therefore hold more than 10. A multi-clock step of the SH7604 free running timer
now keeps the clocks after a compare A clear, as one-clock steps do; an older
Play state would continue with another count. Cartridge 32X advances to **59**
(cooperative) and **60** (PRO cart), and both 32X CD profiles to `0x3243_4410`.
Chunk layouts are unchanged. Older states of these schedules are refused in both
profiles: a cartridge File names the schedule in its `32X Play timing` field, a
32X CD File requires its exact epoch, and a positional image requires its epoch
and identity. With strict video a cartridge runs the serial schedule and has no
timing field: a plain cartridge keeps epoch **53**, and a PRO cart still uses
**60**, so its older File loads as migrated while its older positional image is
refused.

Front-panel media inputs are admitted only at the current exclusive cut.
A movie records admitted tray and disc-index events as host events of its log
([ADR-0042](../adr/0042-movie-container.md)).
Prepared sets remain fixed for one session. Adding unrelated media to an
already running no-disc session is future work.

The SH timer acknowledgement change advances cartridge 32X behaviour epochs
from 24/25/26 to **27/28/29** for legacy, grid and development peer boards,
respectively. The existing WDT read-history byte now also records a read of
RSTCSR.WOVF in bit 0. Earlier writers left that bit zero.

`SERX` v21 (legacy non-grid), v22 (peer), v23 (cartridge 32X) and v24 (32X CD)
add field 11 (`metadata_written: u8`) to the DREQ0 FIFO to track which of the
four metadata registers the 68000 has written for strict U-0205 reporting. No
emulated value changes, so no behaviour epoch moves. Pre-release v14–v20 Files
are refused; `BoardStateV13` keeps the ten-field `LegacyFifo` layout for its
existing v13 migration.

Mega CD and Mega LD states write three values in one spelling, so that the
line slices and the serial path save equal states (#5459). The Word RAM view
of the Sub (`MCD ` field `lines.word_mode`) and its select
(`lines.arbitration`) hold the gate's mode and nothing, unless a granted Sub
access to Word RAM is in flight. A pending read of the boot ROM by a Mega
Drive master has the undriven slot as its target on both paths. Nothing reads
the earlier spellings, no emulated value changes and no layout changes, so the
behaviour epoch stays at **29** and earlier Files still load. An anchor of a
movie is a hash of the state, so the law of a Mega CD or Mega LD movie names
the epoch plus one: a movie of the earlier form is refused by its epoch.

The Mega CD line slices now share the CD memory as the serial path does. A
beat of the stamp job waits while a Sub cycle has Word RAM, and a CDC DMA beat
waits when a Sub cycle moves its data in the same memory at that edge. This
moves stamp pixels, the end of a job with its interrupt, and DMA beats, so the
behaviour epoch of Mega CD and Mega LD advances to **30**, and the law of their
movies names **31**. The fastest profile of the 32X CD runs the same code, so
both of its profiles advance to `0x3243_440f` (`0x3243_440e` was never
released). The serial path does not change. Chunk layouts are unchanged. Earlier
Files are refused.
