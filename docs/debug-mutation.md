<!-- SPDX-License-Identifier: MPL-2.0 -->
# Debug mutation contract — A0-mut, schema 1

Status: proposed contract for B6, 2026-12-13. This specifies the *admitted
mutation* half of the debugger (the A0-obs observation contract specified reads;
this specifies writes). All API names, caps, counting rules and refusal choices
below are **design decisions**, not hardware evidence, and are labelled as such.
Every hardware or existing-code statement cites a local TopEmu file with exact
`file:line` and inherits that source's confidence; no external emulator source
was opened for this document and no new hardware measurement is claimed.

This extends [ADR-0013](adr/0013-debugger-stop-and-replay.md) (§§1–3, 6),
the archived A0-obs observation contract (implemented across
`crates/top-host-api/src/observe.rs` and `crates/top-session/src/observe.rs`),
and the existing session palette-edit and RAM-import paths cited below.

## 1. Scope, layer boundaries, non-goals, clean-room notice

A0-mut covers every way a host may change emulated machine state at a
debugger cut: physical and logical memory pokes, 68000 and Z80 register pokes,
palette edits, RAM/VRAM freezes, and GDB-protocol writes. It does not cover
read paths (peeks, listings, last-writer queries — A0-obs and
`crates/top-host-api/src/debug.rs:435-629`), rules/steps (ADR-0013 §3), or
host-event submission such as input and reset pins (ADR-0013 §6, ADR-0002 §3.6).

Ownership (design choice, following the A0-obs split):

| Layer | Owns in A0-mut |
|---|---|
| `top-core` | The canonical machine and the mutation primitives that write it through the state write barrier. Stays independent of `top-probe`; knows nothing of transcripts, locks, GDB or undo. |
| `top-probe` | Nothing in A0-mut v1. No predicate may mutate (A0-obs §6: evaluation is pure). Freeze application never runs inside an observer callback. |
| `top-session` | Admission (integrity gate, canonical-cut check, validation), the transcript/undo model (§5), the lock table (§6), `outside_writes` accounting, and application of palette/freeze edits at field boundaries. |
| `top-host-api` | Chip-independent records crossing the facet: `Probe::write`, `DebugError`, `AddressSpace`, `Register`, `Location`, `LastWriter`/`WriterOrigin` (`crates/top-host-api/src/debug.rs:11-12,275-327,620-629`). |
| `top-runtime` | Transfers ownership of session records to hosts; performs no mutation itself. |
| `top-ui` | Formats commands and results; decodes nothing about hardware mappings beyond what the facet reports. |

Non-goals for A0-mut v1 (design choice):

- **No Lua VM and no cheat-code decoders.** The transcript `origin` enum
  (§5) reserves `FutureLua`, but no scripting surface, and no cheat format
  (Game Genie-style or otherwise), is defined here. A debug freeze (§6) is
  session-local and deliberately separate from a cheat code: it is never
  exported, never recorded in a movie, and never persisted.
- **No ROM patching.** There is no patch overlay in v1 (§3 refuses ROM).
- **No memory-mapped I/O pokes.** Ports are never ordinary byte writes (§3).
- **No mid-instruction mutation.** Every admitted mutation lands at a
  canonical cut between runs (§2); §4 turns that into exact per-CPU tables.
- **No savestate involvement.** The transcript, undo stack and lock table
  are session metadata only (§2, savestate purity).

Clean-room notice: this contract was written from local TopEmu sources only.
Statements about the 68000/Z80/VDP below describe what *this* code does
(cited `file:line`), which is the authority B6 implements against; they are
not claims re-derived from any other emulator's source. Where v1 refuses a
mutation that hardware could in principle represent (for example a direct
prefetch-register poke, §4.1), that is recorded as a design choice, not a
hardware limitation.

Determinism: nothing here uses wall-clock time, randomness or thread timing.
Transcript sequence numbers, caps and eviction are pure functions of the
admitted mutation history (`AGENTS.md:16-17`).

## 2. Admission & integrity contract

All of this section is the **admission pipeline** (design choice in
structure; the individual rules cite the existing mechanisms they reuse).
A mutation is admitted only between core runs, on the session-owning thread,
through `top-session`. The facet already states the shape of this contract:
"Operations are admitted between runs. Refused mutations leave the cut and
rules untouched." (`crates/top-host-api/src/debug.rs:339-346`), and ADR-0013
§6 requires checking capability and integrity "at the point of every
attachment, rule change, debug continue, step, pause, poke or user load.
Refusal leaves the cut and rules untouched."
([ADR-0013 §6](adr/0013-debugger-stop-and-replay.md:271))

The pipeline, in order. Any step may refuse; a refusal at any step applies
**nothing** (atomic refusal, zero partial writes — the same rule
`System::import_ram` already documents: "A refusal changes nothing."
`crates/top-core/src/md/machine.rs:2083-2085`):

1. **Integrity gate.** If `integrity_gate.forced`, refuse with
   `DebugError::Refused`. The gate check is
   `IntegrityGate::check` (`crates/top-session/src/lib.rs:384-390`, field
   `forced` at `crates/top-session/src/lib.rs:366-371`), and the session
   already maps it to `DebugError::Refused` in `admit_debug`
   (`crates/top-session/src/debug.rs:1103-1105`). `DebugError::IntegrityRequiresColdBoot`
   (`crates/top-host-api/src/debug.rs:323`) is reserved for operations whose
   refusal reason is specifically that the enhanced configuration needs a
   cold boot, following its existing uses; A0-mut v1 does not need it for a
   plain poke, which is simply `Refused` while the gate is closed. Enabling
   integrity also detaches debug state and clears palette locks/pending
   today (`crates/top-session/src/debug.rs:970-978`); §6 extends that to the
   general lock table.
2. **Canonical-cut check.** The machine must stand at a canonical cut.
   `Synced::canonical()` refuses a provisional cut
   (`crates/top-state/src/snapshot.rs:148-161`: `begin_provisional` at
   `crates/top-state/src/snapshot.rs:149-151` marks a pass from which "no
   snapshot or hash may escape"). Every state operation already refuses
   provisional cuts on this basis (for example `System::delta`,
   `crates/top-core/src/md/machine.rs:2034-2044`, and
   `RamImportError::Provisional`, `crates/top-core/src/md/machine.rs:194-196`).
   A mutation is therefore *never* admitted during a provisional pass
   (discovery, equality check, run-ahead prediction) or mid-execution; the
   session APIs are only callable between runs, which is exactly the facet's
   "admitted between runs" rule above.
3. **Validate the whole transaction before writing anything** (§3 spaces
   and masking; §4 register admissibility; prefetch readability). Validation
   computes the complete before/after image per change, including any
   prefetch refill (§4.1.1) and any aliased prefetch-window re-derivation
   (§4.1.2), using only side-effect-free reads.
4. **Drop no-op components.** A component whose post-masking value equals
   the current stored value is not a change. **If every component is a
   no-op, the transaction succeeds as `Ok(())` and changes nothing: no
   epoch increment, no `outside_writes` increment, no transcript entry, no
   resume-key invalidation.** (Design choice, and a behaviour change B6 must
   make for palette edits: `edit_palette` currently increments
   `outside_writes` at admission for every `Set`, even before application
   and even if the word is unchanged —
   `crates/top-session/src/debug.rs:941-948`. §6 redefines palette counting
   to match this rule.)
5. **Apply atomically** through `top-core` primitives behind the state
   write barrier, then account (§2.1) and record (§5).

### 2.1 Accounting on a changing transaction

A transaction that changes at least one stored byte or register value is
accounted exactly once, regardless of how many components it has (design
choice; existing single-call paths already bump once per call —
`System::import_ram` bumps `debug_epoch` once when a page differs,
`crates/top-core/src/md/machine.rs:2110-2113`, and only then does the
session count it, `crates/top-session/src/memory.rs:36-40`):

- **`debug_epoch` increments by 1.** `debug_epoch` is a `System` field
  (`crates/top-core/src/exec.rs:2129-2134`), not machine state; it already
  increments on decode, import, save import, MegaNet exchanges
  (`meganet_exchange`), CRAM debug writes, and slot load
  (`crates/top-core/src/md/machine.rs:2021,2113,2364,2386,2624,2724` and
  `crates/top-core/src/exec.rs:2468`).
  B6 must batch a multi-component transaction behind a single epoch
  increment (a core primitive that applies the transaction and bumps once),
  not one increment per component.
- **`outside_writes` increments by 1.** This is the session's
  debug-modified marker: "External writes admitted since power-on…
  The marker survives state loads and rewind; replay tooling must treat a
  nonzero value as debug-modified."
  (`crates/top-session/src/memory.rs:69-75`). Guard precedent: MegaNet
  exchange counts only when bytes actually moved
  (`crates/top-session/src/md.rs:144-150` checking `taken != 0` at
  `crates/top-session/src/md.rs:147-149`), and host RAM import counts only
  on a differing page (`crates/top-session/src/memory.rs:36-40`).
  The no-op rule in step 4 is the generalisation of both precedents.
- **Resume keys are invalidated.** Any epoch change already discards
  boundary receipts (`validate_receipts` resets `BoundaryHistory` when the
  epoch differs, `crates/top-core/src/exec.rs:2178-2182`) and a stale
  history epoch invalidates stop history while an admissions change clears
  resume keys (`crates/top-core/src/md/debugger.rs:311-320`). A0-mut adds:
  the session clears its outstanding resume set and cancels any armed step
  on a changing transaction (design choice; `DebugState::loaded` already
  cancels step and history on load, `crates/top-session/src/debug.rs:263-274`).
  Rationale: ADR-0013 §3 scopes resume keys "to the cut and accepted
  history" and a mutation rewrites that history's future
  ([ADR-0013 §3](adr/0013-debugger-stop-and-replay.md:185)).
- **Run-ahead prediction is discarded.** A prediction computed from the
  pre-mutation cut is stale the moment the machine changes. The session
  drops its run-ahead state (`staging.run_ahead`, pattern at
  `crates/top-session/src/run_ahead.rs:110-115` and
  `crates/top-session/src/state.rs:471-472`) on a changing transaction;
  the next retained run re-predicts from the mutated cut. The private
  prediction pass itself already suspends and restores the observation
  journal around its slot load (`crates/top-session/src/run_ahead.rs:141-199`);
  a mutation never runs inside that pass (step 2).
- **Mid-field output prefix is preserved verbatim.** A mutation at a
  canonical mid-field cut changes storage and registers from that cut
  onward; dots and samples already emitted in the current field are not
  redrawn or re-emitted. This is ADR-0013 §2's rule: "red pixels emitted
  before S can be absent from every palette entry at S… Never substitute a
  redraw from current VRAM."
  ([ADR-0013 §2](adr/0013-debugger-stop-and-replay.md:98-100)). The session
  already retains the partial field prefix across a mid-field stop
  (`crates/top-session/src/md.rs:710-712`). Palette edits keep their
  existing deferred application (§6); all other mutations take effect at
  the cut for future reads.
- **Savestate purity.** The transcript, undo/redo stacks and lock table
  live in session debug state (the existing `DebugState`,
  `crates/top-session/src/debug.rs:103-120`), exactly as palette locks
  already do ("session metadata, never part of a machine state",
  `crates/top-session/src/debug.rs:928-929`; "separate from emulated state
  and savestates", `crates/top-host-api/src/debug.rs:446-449`). Neither
  `debug_epoch` nor any A0-mut record enters a machine save, a File image,
  or `schemas/*.lock`; a File load starts a new debug history
  ([ADR-0013 §1](adr/0013-debugger-stop-and-replay.md:92)). No chunk
  version bump and no `schemas/*.lock` change are needed or permitted for
  A0-mut (`AGENTS.md:20-22`).

Error mapping (design choice, following existing conventions —
`admit_debug` maps gate refusal to `Refused`
[`crates/top-session/src/debug.rs:1103-1105`], `edit_palette` uses
`InvalidTarget` for a bad index/word
[`crates/top-session/src/debug.rs:941-943`], peek uses `Unavailable` for a
missing view [`crates/top-session/src/debug.rs:1455-1478`],
`DebugError` itself is `crates/top-host-api/src/debug.rs:316-327`):

| Condition | Error |
|---|---|
| Integrity gate closed; policy refusal (ROM, MMIO, mid-instruction, direct internal-register poke, freeze creation in integrity mode) | `Refused` |
| Out-of-range address/index, odd 68000 PC, PC above 24 bits, `IM > 2`, oversized transaction | `InvalidTarget` |
| Absent SRAM, unmapped target, unreadable prefetch word on a PC poke, admissible-position violation discovered at validation | `Unavailable` |
| Unsupported composition/space family (e.g. PBC physical storage today, `crates/top-session/src/debug.rs:1108-1110`) | `Unsupported` |
| Past timestamp on a GDB write (§5.3) | `Refused` |

## 3. Writable spaces & refusal policy

Two families of views exist today and A0-mut keeps them distinct
(`crates/top-session/src/debug.rs:33-41,1107-1128`):

### 3.1 Physical storage views (writable, subject to masking)

Byte offsets into backing storage, resolved with no bus behaviour at all.
`physical_storage` today returns exactly these views for reading
(`crates/top-session/src/debug.rs:1111-1127`):

| Space | Storage | Size | Writable in A0-mut |
|---|---|---|---|
| `WORK_RAM` | 68000 work RAM (`$FF0000` base, `crates/top-core/src/md/machine.rs:156-159`) | 64 KiB | Yes, byte/lane writes |
| `Z80_RAM` | Z80 RAM, 68000 sees it at `$A00000` (`crates/top-core/src/md/machine.rs:161-163`) | 8 KiB | Yes |
| `VRAM` | `MemBlock` key 1 (`crates/top-vdp/src/ports.rs:226`) | 65,536 B | Yes, raw bytes |
| `CRAM` | `MemBlock` key 2 (`crates/top-vdp/src/ports.rs:227`) | 128 B (64 words) | Yes, word-masked (§3.3) |
| `VSRAM` | `MemBlock` key 3 (`crates/top-vdp/src/ports.rs:230`) | 80 B (40 words) | Yes, word-masked (§3.3) |
| `SRAM` | Cartridge SRAM image (`debug_cart_sram`, `crates/top-session/src/debug.rs:1122-1125`); absent ⇒ `Unavailable` | device-sized | Yes, when parallel SRAM is fitted (`debug_cart_sram` exposes parallel SRAM only, `crates/top-cart/src/lib.rs:932-939`; flash and EEPROM saves already report `Unavailable` at `crates/top-session/src/debug.rs:1122-1125`). Battery-backed bytes are machine state from the cut onward and reach durable export only through the normal field-confirmation path (ADR-0013 §6); the poke itself fabricates no durable write. |
| `ROM` | Cartridge image (`crates/top-session/src/debug.rs:1112-1115`) | — | **Refused** (`Refused`), unless a future explicit patch-overlay design admits one. Read-only peeks keep working. |

Lane order (existing facet documentation): "VRAM and cached SAT words use
low-byte-first lanes; CRAM/VSRAM use big-endian words."
(`crates/top-host-api/src/debug.rs:347-348`; the session repeats the
big-endian note at `crates/top-session/src/debug.rs:1119-1121`.)

On Mega CD and Exact 32X CD, `Sub 68000 PRG RAM` accepts physical byte
offsets `0..0x80000` in native big-endian order at the current stopped cut.
Like physical Word RAM edits, these go through the state write barrier without
issuing a bus cycle. They bypass gate-array write protection and bus ownership.
CPU aliases still participate in prefetch validation. An incompatible in-flight
instruction refuses the whole edit. A changing PRG edit records one transcript
entry, counts one outside write and invalidates movie recording, rewind and
debugger history. Neither CD probe offers undo, redo or a code and data log.
Integrity claims refuse edits. No-op writes leave history intact.

### 3.2 Logical CPU views (resolved side-effect-free, backing storage only)

`M68K_SPACE` (24-bit) and `Z80_SPACE` (16-bit)
(`crates/top-session/src/debug.rs:33-34`). Resolution uses the same pure
route computation as the read path — board route plus chip route
(`crates/top-core/src/md/debugger.rs:240-241`) — but **never issues a bus
cycle**: no `CycleReq` is driven, no read-to-clear status is consumed, no
FIFO/latch/DMA state moves. The read path's own classification is the
authority for what a logical address resolves to
(`crates/top-core/src/md/debugger.rs:44-79`): `WorkRam` masks to
`& 0xffff` (`crates/top-core/src/md/debugger.rs:56`), `SoundRam` to
`& 0x1fff` (`crates/top-core/src/md/debugger.rs:55`), and the existing
`debug_ram_offset` resolver returns exactly those two RAM targets
(`crates/top-core/src/md/debugger.rs:171-181`). A0-mut write policy
(design choice): a logical write is admitted **iff** it resolves to
`WorkRam` or `SoundRam` backing; the before-image is read from that
backing storage directly (by construction equal to a side-effect-free
byte read). Everything else is refused:

- **ROM and TMSS firmware** (`Target::Cartridge`/`Target::TmssRom`,
  `crates/top-core/src/md/debugger.rs:57,61-73`): refused. SRAM behind a
  cartridge mapper is **not** written through the logical view in v1 —
  the mapper aperture is board-specific; use the physical `SRAM` space.
- **Unmapped / open / floating targets** (`Target::Open | Float |
  SoundFloat`, `crates/top-core/src/md/debugger.rs:75`): refused
  (`Unavailable`).
- **All device ports**: VDP data/control, I/O ports, YM2612, PSG (both
  CPUs' aliases), Z80 bus-request/reset control ports, cartridge mapper
  registers. These are `Target::DevicePort` territory in the read
  classification (`crates/top-core/src/md/debugger.rs:76` →
  `PeekError::DevicePort`, `crates/top-core/src/md/debugger.rs:39`).
  **Ports are never ordinary byte pokes**: a port write synthesises no
  bus cycle, no FIFO entry, no latch flip, no interrupt — so A0-mut
  refuses the address outright rather than pretending. (The observation
  contract records real port writes from execution; A0-mut creates none.)

### 3.3 Exact masking rules

Masking is applied at validation, before the no-op comparison (§2 step 4),
so a poke whose masked value equals storage is a no-op.

- **CRAM words: `value & 0x0eee`.** This is the existing debug-write mask:
  `debug_set_cram` masks with `0x0eee`, writes big-endian via `set16`,
  and mirrors into the derived palette array
  (`crates/top-vdp/src/ports.rs:526-537`, mask at
  `crates/top-vdp/src/ports.rs:533`, write at
  `crates/top-vdp/src/ports.rs:534-535`); the palette rebuild applies the
  same mask (`crates/top-vdp/src/ports.rs:238-245`, `& 0xeee` at
  `crates/top-vdp/src/ports.rs:244`), and normal CRAM stores keep
  `& 0xeee` in the palette mirror
  (`crates/top-vdp/src/ports.rs:648-651`). `0x0eee` is the mask for the
  whole word (all four nibbles contribute). Guest stores with M5 clear
  convert the Mode 4 packing to this same view first (`cram_word()` in
  `crates/top-vdp/src/ports.rs`); the debug path always takes the Mode 5
  view. A0-mut CRAM writes, including
  single-byte pokes, go through the word path: assemble the word from
  current bytes, replace the addressed byte lane, mask `& 0x0eee`,
  `set16` big-endian, update `palette[index]`. Index must be `< 64`
  (`crates/top-vdp/src/ports.rs:530-532`;
  `InvalidTarget` otherwise, matching `edit_palette` at
  `crates/top-session/src/debug.rs:941-943`). A CRAM poke must never leave
  the derived `palette[]` mirror stale.
- **VSRAM words: `value & 0x03ff`.** Guest scroll stores mask exactly so:
  `data & 0x03ff` (`crates/top-vdp/src/ports.rs:653-657`), and reads mask
  with `0x03ff` (`crates/top-vdp/src/ports.rs:675-678`). Byte pokes
  assemble the big-endian word, mask `& 0x03ff`, and splitting back keeps
  stored bits always inside the mask — no unreachable `0xfc00` bits can be
  created by a poke. Word index `< 40` (80 bytes,
  `crates/top-vdp/src/ports.rs:230`).
- **VRAM bytes: raw.** No narrowing mask exists on the guest store path
  for VRAM bytes; physical byte pokes write the byte as-is through the
  write barrier (§3.4). VRAM word pokes are low-byte-first lanes (§3.1).
- **Work/Z80/SRAM bytes: raw.** No masking beyond address wrap already in
  the resolver (`& 0xffff` / `& 0x1fff`, §3.2).

### 3.4 Write-barrier coherence

Every admitted storage change is copied in **through the `MemBlock` write
barrier**, so "every slot, hash cache and cursor sees it as changed"
(`crates/top-core/src/md/machine.rs:2076-2079`). Direct slice writes into
a `MemBlock`'s bytes are forbidden: they would bypass dirty stamping and
leave state hashes and snapshot cursors blind to the change. CRAM writes
additionally go through the existing `debug_set_cram` semantics above
(dirty stamp from `set16` plus palette mirror,
`crates/top-vdp/src/ports.rs:526-537`). A0-mut writes synthesise **no**
bus transaction, raster event, DMA beat, FIFO entry or IRQ of any kind.

### 3.5 Master System and Game Gear

The probe of the Sega VDP boards takes raw bytes at physical offsets:

| Space | Size | Writable |
|---|---|---|
| `WRAM` | 8 KiB | Yes, raw bytes |
| `VRAM` | 16 KiB | Yes, raw bytes |
| `CRAM` | 32 bytes, 64 on Game Gear | Yes. A Master System byte keeps bits 5–0. On Game Gear an even byte is raw and an odd byte keeps bits 3–0 |
| `SRAM` | cartridge RAM size | Yes, raw bytes. `Unavailable` when the cartridge has none |
| `Cartridge ROM banks` | cartridge size | No (`Refused`). Memory search still reads it |

An edit that changes only CRAM bits without storage is a no-op. MCP
`memory.write` reports `verified: false` when CRAM drops some of the requested
bits, because the bytes that it reads back differ.

The Z80 bus and I/O port views are not edited (`Unsupported`). Steps 1 to 4 of
§2 and the epoch, outside-write and resume rules of §2.1 apply. There is no
transcript, undo or freeze. A locked palette entry gets its locked colour back
at the next retained field. SG-1000 and SC-3000 boards have no debugger probe.

## 4. 68000, Z80 and TLCS-900/H register-poke and prefetch contract

Register pokes are admitted only from the position tables below (design
choice in the tables themselves; the position/run-state meanings and the
invariants they rest on are cited from the implementations). "Admitted"
means the value is written to architectural state exactly as a guest
instruction writing that register at this cut would leave it, with the
documented side effects (SP swap on supervisor toggle, §4.1; none for
others). Everything not listed as admitted is refused with `Unavailable`
(position/run-state violation) or `Refused` (direct internal-register
poke) per §2's mapping, atomically with the rest of the transaction.

Why mid-instruction pokes are refused wholesale (implementation fact):
a 68000 instruction in flight carries pending writebacks that commit
after the cut — `commit_reg`/`commit_flags` apply in `commit_latches`
(`crates/top-m68000/src/engine.rs:879-884`) and `result_reg`/
`result_flags` apply at the boundary exit
(`crates/top-m68000/src/engine.rs:926-933`) — so a poke to the destination
register would be silently overwritten, and a poke to any other register
would race EA/operand latches already consumed. The Z80 has the same
shape (`result` latch, `word`/`byte` fetch latches,
`crates/top-z80/src/state.rs:204-241`). B6 v1 therefore admits register
pokes only where no instruction form is selected: the engines themselves
encode exactly that distinction in `has_selected_form`
(`crates/top-m68000/src/state.rs:264-266`;
`crates/top-z80/src/state.rs:453-461`).

### 4.1 The 68000

Register file as projected today (`m68k_registers`,
`crates/top-session/src/debug.rs:1567-1590`): `D0..D7`, `A0..A6`, `USP`,
`SSP`, active `A7`, `AU`, `SR`, `IRD`, `IRC`, and `PC` when a location is
known (`crates/top-session/src/debug.rs:1583-1588`). `Registers`
(`crates/top-m68000/src/state.rs:32-43`) is the read-only snapshot (`d[8]`,
`a[7]`, `usp`, `ssp`, `sr`, `au`, `ird`, `irc`; no separate `ir`); internally
the engine's `Scalars` (`crates/top-m68000/src/state.rs:169-177`) stores
`a[8]` (with active SP at `a[7]`), `inactive_sp`, and a separate `ir`
register distinct from `ird` (projected into `ird` at `Boundary` by
`registers()`, `crates/top-m68000/src/engine.rs:292-299`). `a[7]`/`inactive_sp`
are swapped by `SR.S` (`SUPERVISOR = 0x2000`,
`crates/top-m68000/src/state.rs:11`; the read projection picks `ssp`/`usp`
by the same bit, `crates/top-m68000/src/state.rs:47-61` and
`crates/top-session/src/debug.rs:1577`).

**Admissibility table** — `Position`
(`crates/top-m68000/src/state.rs:63-72`: `Boundary`, `Pre`, `Start`,
`InCycle`, `Finish`) crossed with `RunState`
(`crates/top-m68000/src/state.rs:74-82`: `Running`, `Stopped`, `Halted`,
`InReset`). Reachable combinations at a canonical cut are read off the
engine: a selected form requires `Running` (validation,
`crates/top-m68000/src/engine.rs:1265-1271`); `Stopped` is entered only
at `Boundary` (`crates/top-m68000/src/engine.rs:958-960`); `Halted` is
entered only at `Boundary` (`halt`,
`crates/top-m68000/src/engine.rs:663-666`); `InReset` sits at `Boundary`
after the reset scalars are built (`crates/top-m68000/src/state.rs:295,298`
via `Scalars::new`, gated at `crates/top-m68000/src/engine.rs:400-404`).

| Position × RunState | D0..D7, A0..A6, USP, SSP, A7, SR | PC |
|---|---|---|
| `Boundary` × `Running` | **Admitted** | **Admitted with refill (§4.1.1)** |
| `Boundary` × `Stopped` | **Admitted** | Refused `Unavailable` in v1 (design choice: the STOP-dormant boundary's prefetch presentation is the stale-`ird` path, `crates/top-m68000/src/engine.rs:292-299`; B6 v1 does not poke PC into a dormant CPU) |
| `Boundary` × `Halted` | **Admitted** (inert until load/reset; values are inspectable and undoable) | Refused `Unavailable` in v1 (a halted CPU is never resumed by execution — `dormant` returns false, `crates/top-m68000/src/engine.rs:1057` — so a PC poke would claim a resume that cannot happen) |
| `Boundary` × `InReset` | Refused `Unavailable` (reset entry reloads SP/PC from vectors on exit, `crates/top-m68000/src/engine.rs:1019-1042`; poking SP beforehand would corrupt the reset fetch) | Refused |
| `Pre`/`Start`/`InCycle`/`Finish` × `Running` (incl. exception entry in progress, `exception=true`) | Refused `Unavailable` | Refused |

Rules for admitted 68000 pokes:

- **SR** is masked with `SR_MASK = 0xa71f`
  (`crates/top-m68000/src/state.rs:10`) exactly as `set_sr` masks on every
  guest write (`crates/top-m68000/src/state.rs:344-352`) and as
  `Scalars::new` masks at construction
  (`crates/top-m68000/src/state.rs:275`); load validation rejects any
  stored SR outside the mask (`crates/top-m68000/src/engine.rs:1279`).
  Bits above the mask in a poke are discarded, not refused (design
  choice, matching `set_sr`). The poke applies the *same* `set_sr`
  semantics: toggling `SUPERVISOR` swaps `a[7]` and `inactive_sp`
  (`crates/top-m68000/src/state.rs:345-347`), and raising the interrupt
  mask to 7 records `mask_raised` (`crates/top-m68000/src/state.rs:348-350`).
  The internal trace latch is **not** rewritten by a poke: it belongs to
  the just-retired instruction and is re-latched from `SR.TRACE`
  (`TRACE = 0x8000`, `crates/top-m68000/src/state.rs:12`) only when the
  next instruction starts (`crates/top-m68000/src/engine.rs:633-636`),
  after the pending trace check (`crates/top-m68000/src/engine.rs:598-608`).
  Poking `SR.TRACE` therefore takes effect from the next instruction,
  never retroactively for the retired one.
- **A7** addresses the *active* stack pointer under the SR in force at
  application time. Intra-transaction field order is pinned (design
  choice): **SR first, then USP, then SSP, then A7**. If the transaction
  flips `SR.S` and also pokes A7, A7 writes the post-flip active SP; the
  other SP received the old active value through the `set_sr` swap. If a
  transaction pokes both A7 and the explicit USP/SSP naming the same
  post-flip slot, A7 (applied last) wins.
- **USP/SSP** poke their named slots directly (the inactive slot is
  `inactive_sp`; `registers()` already projects both by un-swapping,
  `crates/top-m68000/src/engine.rs:279-283`).
- **No-op comparison** uses post-mask values: an SR poke equal after
  masking (and causing no swap) is a no-op component (§2 step 4); a PC
  poke equal to the current PC **at `Boundary`×`Running`** is a no-op
  only if the refill words computed in §4.1.1 also equal the current
  `ir`/`irc` (they must, absent an intervening memory poke — §4.1.2).

#### 4.1.1 PC poke and the prefetch refill

At `Boundary` the machine stands at a "prefilled instruction boundary,
with AU pointing two words ahead" (`crates/top-m68000/src/state.rs:32`):
`debug_pc()` is `au - 4` (`crates/top-m68000/src/engine.rs:267-274`),
the presented opcode register is `ir` (the boundary special case in
`registers()`, `crates/top-m68000/src/engine.rs:292-299`), and `instr_pc`
is seeded as `au - 4` (`crates/top-m68000/src/state.rs:319`). The refill
contract (design choice, built on that verified invariant):

1. The new PC must satisfy `pc & 1 == 0` and `pc <= 0x00ff_ffff`;
   otherwise `InvalidTarget`, atomically. (Odd-PC faults are guest
   behaviour; a debugger poke must not manufacture an address-error
   frame.)
2. Read both prefetch words **side-effect-free, before applying
   anything**: `IRD = word(pc)`, `IRC = word(pc+2)`, where
   `word(a) = debug_byte(a & 0xffffff) << 8 | debug_byte((a+1) & 0xffffff)`
   (big-endian: the engine reports `irc`/`ir` as `to_be_bytes`, e.g.
   `crates/top-m68000/src/engine.rs:625-627,1172-1175`). Reads use the
   storage view (`debug_storage_byte`,
   `crates/top-core/src/md/debugger.rs:191-202`), which refuses device
   ports (`PeekError::DevicePort`,
   `crates/top-core/src/md/debugger.rs:58-60`) — never `read_driven`, never
   a bus cycle, no latch/FIFO/status effects. Addresses wrap in the
   24-bit space per byte, matching the `& 0xff_ffff` presentation masks
   (`crates/top-core/src/md/debugger.rs:121-122`).
3. If **either** word is unreadable (unmapped, device port, partially
   driven — the `PeekError` cases,
   `crates/top-core/src/md/debugger.rs:34-41`), refuse the **whole
   transaction** with `Unavailable` and apply nothing.
4. On success, set atomically: `ir = ird = word(pc)`, `irc = word(pc+2)`,
   `au = pc.wrapping_add(4)` (u32, unmasked — `au - 4` wrapping is the
   invariant the code uses everywhere, e.g.
   `crates/top-m68000/src/engine.rs:269-270,613`; bus issue masks AU to
   24 bits at `crates/top-m68000/src/engine.rs:425`),
   `instr_pc = pc`. No other scalar moves: `announced`, `stop_pending`,
   `retiring`, `trace`, `pending`/`inl`/`polled_ipl` and the selected-form
   fields stay exactly as they were (at `Boundary`, `has_selected_form` is
   already false purely because `pos == Position::Boundary` at
   `crates/top-m68000/src/state.rs:264-266`; `clear_phase` at
   `crates/top-m68000/src/engine.rs:457-469` clears phase latches while
   canonical saves zero a copy of unselected form fields at
   `crates/top-m68000/src/engine.rs:1254-1258`).
5. **Direct `IRD`/`IRC`/`AU` pokes are refused in B6 v1** (`Refused`).
   They are exposed read-only in the register projection
   (`crates/top-session/src/debug.rs:1578,1583`) for inspection, but
   writing one alone would desynchronise the prefetch triple
   (`irc`→`ir` prefetch shift at `crates/top-m68000/src/engine.rs:836-838`,
   `ir`→`ird` decode load via `LOAD_IRD` at
   `crates/top-m68000/src/engine.rs:639,1149-1151`, `irc` load at
   `crates/top-m68000/src/engine.rs:839-841`, `au += 2` on `ADV` at
   `crates/top-m68000/src/engine.rs:842-849`) with no architectural
   instruction to blame. Architectural PC pokes (§4.1.1) keep the triple
   coherent by construction; a future design that needs raw prefetch
   pokes must specify its own refill invariants.

#### 4.1.2 Memory pokes that alias the prefetch window

A memory poke can affect a queued instruction or a compatible first
fetch. The following rules cover the full refill between instructions.

1. **Scope:** Prefetch re-derivation runs **only** when the 68000 stands
   at `Boundary`×`Running` *and* at least one resolved target byte of the
   transaction aliases the 4-byte window `pc..pc+4` (24-bit wrapped per
   byte: `(pc + i) & 0xff_ffff` for `i in 0..4`). Note that `WORK_RAM`
   and `Z80_RAM` physical pokes can alias `M68K_SPACE` addresses inside
   that window (`$FF0000..$FFFFFF` and `$A00000..$A0FFFF`), whereas an
   unrelated memory poke that does not touch `pc..pc+4` never reads or
   touches prefetch and succeeds even if PC currently points into a
   device-port or open-bus region.
2. **Prevalidation in §2 step 3 (before writing anything):** Whenever a
   transaction aliases `pc..pc+4` at `Boundary`×`Running` (and does not
   also poke PC, which already validates its new window in §4.1.1 step 3),
   validation computes the full 4-byte post-transaction image of
   `pc..pc+4` side-effect-free — taking the transaction's post-write
   byte for each aliased offset and `debug_storage_byte` for each
   non-aliased offset in `pc..pc+4`. If any non-aliased byte in
   `pc..pc+4` is unreadable (`PeekError::DevicePort` for cartridge/device
   ports at `crates/top-core/src/md/debugger.rs:58-60,76` or
   `PeekError::Unmapped` at `crates/top-core/src/md/debugger.rs:75`),
   refuse the **entire transaction** atomically with
   `DebugError::Unavailable` and apply nothing.
3. **Post-apply re-derivation:** Once prevalidated and applied, update
   `ir = ird = word(pc)` and `irc = word(pc+2)` from the
   post-transaction image (`au` and `instr_pc` already describe that PC
   and do not move).

The transcript (§5) records the memory change only. The refill follows
from the edit.

**Already started at a breakpoint (#2343).** When a bus commit and an
instruction start share an edge, ADR-0013 §3 keeps the commit visible.
The stop has `pending = false`. On Mega Drive, Mega CD (both 68000s),
Neo Geo and Neo Geo CD, a debugger RAM write changing an opcode byte can
still replace the instruction on the first continue if both instructions
are `NOP`, `MOVEQ`, or register-source `MULU.W` or `MULS.W`. Their first
fetch must still be outstanding, with identical request and sampling
flags. Only the staged result, flags and multiply count are recomputed.
Bytes outside the edit retain their latched values. The CPU keeps its
original interrupt sample and bus transaction. The trace of the original
start remains part of the history before the edit.

An incompatible edit returns `Unavailable` before any byte or CPU changes.
For example, a predecrement may already have changed an address register.
After further bus cycles the 68000 still guards the original two words
and subsequent sequential refills, including consumed extensions.
Validate every CPU that sees a changed byte, including through mirrors.
An unchanged byte still follows the no-op rule in §2.

- **Z80.** The instruction probe precedes the first M1 read. That read
  samples edited RAM even when issued on the previous store's commit
  edge. Each sampled instruction byte becomes unavailable for editing,
  including prefixes, the opcode, displacements and immediates.
- **PC-FX V810.** An unsampled fetch reads edited storage. Update hits in
  the instruction cache and rebuild an unexecuted decode from the edited
  halfwords. Preserve an outstanding extension fetch if still required.
  Refuse an edit that would discard an issued transfer, overwrite a
  delivered beat or undo partially executed work. A conflicting freeze
  skips that application and retries at the next field boundary.

These are debugger storage edits. Guest stores and scheduled host bus
writes keep the machine's ordinary prefetch and cache behaviour.

### 4.2 The Z80

Register file (`crates/top-z80/src/state.rs:65-90`): `A`, `F`, `BC`,
`DE`, `HL`, `AF'`, `BC'`, `DE'`, `HL'`, `IX`, `IY`, `SP`, `PC`, `I`, `R`,
`IFF1`, `IFF2`, `IM`, plus internal `WZ`, `ei`, `p`, `q`. The session
projection exposes all architectural fields including `WZ`, but not
`ei`/`p`/`q` (`crates/top-session/src/debug.rs:1592-1617`); the engine's
own register snapshot likewise excludes `wz`/`q`/`ei`/`p`
(`crates/top-z80/src/state.rs:92-113`).

**Admissibility table** — `Pos`
(`crates/top-z80/src/state.rs:153-170`: `Boundary`, `Pre`, `Start`,
`Open`, `InCycle`, `Finish`, `Reset`, `HaltSample`, `EndBoundary`),
overlaid by the `busack`, `halt`, `special_reset_pending` and
`instruction_active` scalars (`crates/top-z80/src/state.rs:231-241`).
`debug_location` (`crates/top-core/src/md/debugger.rs:270-273` →
`crates/top-z80/src/state.rs:286-292`) uses a receipts-based
not-active/not-owed test to present `regs.pc` (it does not inspect
`busack`). A0-mut defines its plain pokable boundary as
`Pos::Boundary && !busack && !special_reset_pending &&
!instruction_active && !halt`.

| Position (canonical cut) | Architectural pokes (below) | PC poke |
|---|---|---|
| `Boundary` (not busack, not reset-pending, not active, not halt) | **Admitted** | **Admitted** (§4.2.1) |
| `Boundary` with `halt = true` (not busack, not reset-pending, not active) | **Admitted** except PC (a HALT-dummy boundary; `begin_fetch` routes halted CPUs to the halt form, `crates/top-z80/src/engine.rs:522-528`) | Refused `Unavailable` |
| `Boundary` with `instruction_active = true` | Refused `Unavailable` (an instruction is still active; no clean boundary for register pokes) | Refused `Unavailable` |
| `HaltSample` | **Admitted** except PC (dormant HALT sampling: `crates/top-z80/src/state.rs:424-426,434-443`; each sample advances `R`, `crates/top-z80/src/engine.rs:203-217`) | Refused `Unavailable` |
| `EndBoundary` | Refused `Unavailable` (a sample is already taken and owed to `end_boundary`, `crates/top-z80/src/engine.rs:193-197`; poking `IFF1`/`IM` would race the pending acceptance decision at `crates/top-z80/src/engine.rs:990-1022`) | Refused |
| `Pre`/`Start`/`Open`/`InCycle`/`Finish` | Refused `Unavailable` (mid-instruction; decode/latches selected, `crates/top-z80/src/state.rs:453-461`) | Refused |
| `Reset` | Refused `Unavailable` (reset entry `Assert` clears the register file, `crates/top-z80/src/execution.rs:145-156`) | Refused |
| any `Pos` with `busack` or `special_reset_pending` | Refused `Unavailable` (bus held / reset-fetch machinery armed; release paths consume boundary state, `crates/top-z80/src/engine.rs:973-983,964-971`) | Refused |

Rules for admitted Z80 pokes:

- **Pokable fields:** `A`, `F`, `BC`, `DE`, `HL`, `AF'`, `BC'`, `DE'`,
  `HL'`, `IX`, `IY`, `SP`, `PC` (per table), `I`, `R`, `IFF1`, `IFF2`,
  `IM`. `AF'` is the whole alternate pair (`af_alt`,
  `crates/top-z80/src/state.rs:73`); poking `A`/`F` writes the primary
  bytes, matching the `pair(a, f)` layout (`crates/top-z80/src/execution.rs:681-684`).
- **IM validation:** `IM <= 2`, else `InvalidTarget` atomically. The
  serialized domain is `0..3` excludable (`crates/top-z80/src/state.rs:149`,
  validation `im >= 3` rejected at `crates/top-z80/src/state.rs:565`);
  the `IM` opcode itself maps its operand to only `{0,1,2}`
  (`crates/top-z80/src/execution.rs:705-711`).
- **IFF1/IFF2** poke directly and independently. A poke never sets the
  internal `ei` latch: `ei` is set only by executing `EI`
  (`crates/top-z80/src/execution.rs:699-704`) and cleared at the next
  instruction start (`crates/top-z80/src/execution.rs:630-636`) and at
  interrupt acceptance (`crates/top-z80/src/engine.rs:1000-1002`).
  Prompt eligibility follows the engine rule as-is (`int && iff1 && !ei`,
  `crates/top-z80/src/engine.rs:987`) with no invented EI delay.
- **Direct `WZ`, `q`, `ei`, `p` pokes are refused** (`Refused`, design
  choice). They are internal latches (refresh temp, flag temp, delayed-EI,
  and the PV-stash — all excluded from the register snapshot,
  `crates/top-z80/src/state.rs:92-113`). A PC poke (§4.2.1) leaves them
  untouched; the next instruction's execution clears/overwrites them in
  the ordinary way (`crates/top-z80/src/execution.rs:630-636`).
- **R** pokes the full byte; refresh drives only `r & 0x7f`
  (`crates/top-z80/src/engine.rs:596-598`) and increments preserve bit 7
  (`next_r`, `crates/top-z80/src/engine.rs:40-42`).

#### 4.2.1 Z80 PC poke

There is **no prefetch refill**: the Z80 fetches from `regs.pc` when the
next instruction starts (`begin_fetch` records `instruction_pc = pc`
and probes `Insn`, `crates/top-z80/src/engine.rs:530-546`), so a poke is
just `regs.pc := value` plus `instruction_pc := value` (keeping
`debug_location` coherent, `crates/top-z80/src/state.rs:286-292`). Any
16-bit value is admitted — the fetch is a real bus cycle when execution
resumes and reads whatever the bus returns; A0-mut invents no readability
requirement. The poke changes **nothing else**: `halt` (PC pokes while
halted are refused above), `wz`, `q`, `ei`, `p`, `iff1`, `iff2`, `im` and
`instruction_active` all keep their values, so an interrupt-pending
(non-halted) CPU keeps its exact pending semantics and fetches from the
poked PC unless redirected by an accepted interrupt (a halted CPU's PC
poke is refused above). Unlike the 68000, a memory poke to the
bytes at the next PC needs no refill either — the fetch happens after
the poke, in execution order.

### 4.3 The TLCS-900/H (Neo Geo Pocket family)

Status: design choices for F-NGP-DBG2 (#347), extended by F-NGP-DBG2b (#1082) with the
K2GE aperture (§4.3.2) and the cartridge flash (§4.3.3). The code is
`crates/top-tlcs900/src/debug.rs` (register file, queue), `crates/top-core/src/ngp/mutation.rs`
(admitted primitives) and `crates/top-session/src/debug/ngp/mutation.rs` (transcript, undo,
freezes, search, last writer). Nothing here is hardware evidence. §§2, 5 and 6 apply
unchanged, with these differences: the NGP facet has no integrity gate, so
`outside_writes` is a session counter only (`NgpDebugSession::outside_writes`), and the
write barrier is `MemBlock::write` on the two RAM blocks.

**Writable views (§3.1/§3.2 for this machine).**

| Space | Storage | Size | Writable |
|---|---|---|---|
| `WORK_RAM` (physical) | main work RAM, logical `$4000..=$6FFF` | 12 KiB | Yes, raw bytes |
| `SHARED_RAM` (physical) | RAM shared with the sound Z80, logical `$7000..=$7FFF` | 4 KiB | Yes, raw bytes |
| `NGP_VIDEO` (physical, id 8) | the K2GE aperture as stored, logical `$8000..=$BFFF` | 16 KiB | Yes, bytes the chip would store (§4.3.2) |
| `NGP_FLASH0`, `NGP_FLASH1` (physical, ids 2 and 3) | the cartridge flash array of each chip select, chip-relative | the fitted array | Yes, raw cells (§4.3.3) |
| `TLCS900H_SPACE` (logical, 24-bit) | resolved side-effect-free to the views above | 16 MiB | Yes, only bytes that resolve to a view |

A logical byte outside the views is refused (`Refused`), and one such byte refuses the
whole range: the I/O page `$000000..=$0000FF`, the BIOS `$FF0000..`, and a cartridge address
that no fitted chip select answers. Ports are never byte pokes (§3.2). The K2GE aperture
`$008000..=$00BFFF` and the cartridge window resolve to the video and flash storage of
§§4.3.2 and 4.3.3. One logical range names one kind of storage, so a range that mixes RAM,
video and flash is `Refused`, and a range that leaves its chip or wraps a repeated array is
`Refused`. A logical range that crosses `$6FFF`/`$7000` is one transaction of two changes. An
address at or above `$1000000` is `InvalidTarget`, as is a range past a physical view,
overlapping writes in one batch, or more than 4096 bytes.

A refusal that names a reason (`DebugError::RefusedBecause`) carries a short fixed sentence
for the host to show. A plain `Refused` is a range the map has no storage for.

**Registers.** The pokable names are those of the register projection: `PC`, `SR`, `F'`,
`RFP`, the sixteen bank registers `XWA.n`, `XBC.n`, `XDE.n`, `XHL.n` (n = 0..=3) and
`XIX`, `XIY`, `XIZ`, `XSP`. The DMA registers, `INTNEST` and the decode latches have no
poke. Masking follows the guest write path, and is applied before the no-op comparison
(§2 step 4):

- `SR`: a value above `$FFFF` is `InvalidTarget`; fixed bits are forced as `LDC`/`POP SR`
  force them, `(value & $73D7) | $8800`.
- `F'`: a value above `$FF` is `InvalidTarget`; bits 5 and 3 are cleared, `value & $D7`.
- `RFP`: 0..=3, replacing SR bits 9:8. One batch may not name both `SR` and `RFP`
  (`InvalidTarget`), so the recorded before and after images stay exact.
- `PC`: at most `$FFFFFF`. Any value is admitted, aligned or not, mapped or not. The
  fetch is a real bus beat on resume, so the poke invents no readability rule (the
  Z80 rule of §4.2.1).
- Bank and index registers take all 32 bits.

**Admission table.** A register changes only where no instruction work depends on it. The
engine keeps decode results (operand address, branch target, condition, pre/post-modified
base) and bus beats in flight, all derived from the registers, so a poke mid-instruction
would leave a stale latch. `Cpu::debug_quiescent` names the admitted state: no bus beat in
flight, no pending multi-beat transfer, an empty decode (no byte consumed, nothing
executing, no vector entry), no accepted or selected interrupt, and either between
instructions or held at a HALT gate.

| Position | Register pokes | PC poke |
|---|---|---|
| Between instructions, nothing in flight | **Admitted** | **Admitted** (flush below) |
| Held at an IDLE or STOP gate after `HALT` | **Admitted** | **Admitted** |
| `HALT RUN` spin (halted, not gated) | Refused `Unavailable` | Refused |
| Anything else: a beat in flight, a started decode, an executing instruction, a vector entry, an accepted interrupt, a DMA or a restart in progress | Refused `Unavailable` | Refused |

A cut inside a running instruction stream is almost never quiescent: the CPU consumes
queued bytes and starts execution within the same tick. A stop on an instruction
(`Insn` site) leaves its first byte consumed, so it is not quiescent either. The
admitted cut a debugger meets in practice is a CPU held at an IDLE or STOP gate (the usual
wait for the frame interrupt). A refusal is the normal answer elsewhere. It is atomic, counts nothing, and a host that wants a poke runs to a gate.

**PC poke and the prefetch queue (the TLCS-900/H refill rule).** The core's `pc` is the
address of the next *unconsumed* code byte, and the four-byte queue holds the bytes at
`pc..pc+count`. A PC poke sets `pc` and the instruction origin to the new value and
empties the queue, exactly as a taken jump does (`redirect`). The next fetch then
demand-fills from the new address on the bus. No memory is read when poking, so no
side-effect-free read can fail, and the timing of the first fetch is the one a jump would
pay (the refill schedule itself is U-1300). Nothing else moves: `SR`, the banks, the
interrupt state and the HALT gate stay as they were, so a gated CPU still wakes through
its normal path and then fetches from the poked address. A PC poke equal to the current
`pc` is a no-op and does **not** flush the queue.

**Memory pokes that alias the queue.** A write that changes a byte in `pc..pc+count`
patches the queued copy in place, so the next instruction decodes the written byte
without a refetch and without any timing change (design choice; a flush would add fetch
beats the machine never had). The patch needs no instruction fetch in flight, because
an in-flight fetch has already sampled its bytes. When a changed byte lies in the
four-byte lookahead `pc..pc+4` and a Demand or Refill beat is in flight, the whole
transaction is refused `Unavailable` and nothing is applied. A byte outside that window
never reads or touches the queue, and a no-op byte never counts as aliased. A straight run
of short instructions keeps a refill in flight on nearly every state, so editing the code
right at the program counter is admitted mainly at a gate. This is the TLCS analogue of
§4.1.2.

**Freezes.** Physical views only (`WORK_RAM`, `SHARED_RAM`). A logical freeze is refused
`Refused`. Admission captures the stored bytes, changes no storage and counts nothing,
with the caps of §6 (256 entries, 64 KiB, `QueueFull`). Application is at the end of a
`run_until` that reaches its target, never inside a run, at a stop, or at a provisional
cut; a run that stops on a rule or a step leaves frozen bytes alone, so inspecting a stop
shows what the guest wrote. A reassertion that the queue rule below refuses (a changed
byte inside the code lookahead with a fetch in flight) is deferred: the freezes stay
registered and the next run that reaches its target tries again. Later freezes win an overlap. A reassertion that changes at
least one byte is one accounting update (§6) and writes transcript entries of at most
4096 changed bytes each.

**Search and last writer.** Memory search runs over the two physical views, with the
formats and refinements of the Mega Drive search. A search result can be frozen through
`freeze_memory_search_result`. Last-writer tracking is opt-in. While it is on, every run
is observed, so the last write beat to each byte of the two views is kept with its
instruction address, or, for a micro-DMA beat, its edge; a Z80 write to shared RAM is
recorded with the sound CPU as its source. The recorded `value` is the byte stored
and `lanes` is 0. Coverage starts at the cut where tracking was switched on, and a byte
nobody wrote since then reports `UnknownBeforeCoverage`. A debug write never enters the
table (§5.3).

**After a changing transaction** the facet cancels an armed step, forgets resume keys and
deferred matches, drops the instruction-stop location and the call history gap marker
(so a stale `PC` row is never shown), and bumps the core debug epoch once. Resume keys are
therefore gone, so the next run may report the stop site at the cut again, as §2.1 states
for the Mega Drive.

#### 4.3.1 The sound Z80 of the Pocket (F-NGP-DBG1f, #1091)

The Pocket's Z80 is a second source of the same mutation facet. It takes the memory edits of
§4.3 through its own map, the register table of §4.2, and the same transcript, undo, redo,
freezes and accounting. Code: `crates/top-core/src/ngp/mutation.rs` (the admitted
primitives `ngp_sound_debug_poke` and `ngp_sound_debug_register`) and
`crates/top-session/src/debug/ngp/mutation.rs`.

**Edits through the Z80's map** (`NGP_SOUND_Z80_SPACE`, 16 bits). The shared RAM sits at
`$0000`–`$0FFF`, so a range inside it is one write of the physical view `SHARED_RAM` at the
same offset, and the transcript entry names the physical view, as an edit through the main
CPU's `$7000` window does. The mailbox latch (`$8000`), the sound chips (`$4000`, `$4001`),
the interrupt latch (`$C000`) and every open address are never byte pokes: one such byte
refuses the whole range (`Refused`), and a range past `$FFFF` is `InvalidTarget`. A frozen
logical range is `Refused` for both CPUs, so a freeze is created on the physical view. The
Z80 has no prefetch queue. It reads an opcode or an operand in the bus cycle that fetches it,
so a byte edited between two cycles is the byte the next cycle reads, with no refill and no
timing change, and no edit is refused for aliasing a Z80 fetch. The main CPU's queue rule of
§4.3 still applies to a byte it is about to fetch from the shared RAM.

**Registers.** The names are the Mega Drive Z80's (`A`, `F`, `BC`, `DE`, `HL`, `AF'`, `BC'`,
`DE'`, `HL'`, `IX`, `IY`, `SP`, `PC`, `I`, `R`, `IM`, `IFF1`, `IFF2`), poked with the Z80 as
the source. `WZ`, `Q`, `EI` and `P` name internal latches and are `Refused`. A value wider
than its register, `IFF` above 1 or `IM` above 2 is `InvalidTarget`. A batch names one CPU,
so a batch that mixes the Z80 with the main CPU, or any other source, is `InvalidTarget`.
The core validates the batch and applies it afterwards, so a refusal applies nothing, and a
register named twice takes its last value.

**Admission.** §4.2's table holds: a poke is admitted at a boundary, halted or in HALT
sampling, with `PC` refused while halted, and refused anywhere inside an instruction,
including every cut at an instruction stop (the stop has begun the instruction), where the
Z80 is held in reset, or while a bus request holds it. The board adds one rule. While the
sound gate holds the CPU off (before the main CPU writes `$55` to `$B9`, or after it writes
`$AA`), a poke is `Unavailable`: the gate rebuilds the Z80 from its power-on image whenever
it is written, so a change made in the meantime would be erased by the next write. The
Z80 stands between instructions at the edge an instruction starts at, before the next one
begins: a cut there, taken without running past it, is the admitted cut a debugger meets in
practice. A poke that changes nothing is admitted without any accounting, so it also tells
whether a poke would be.

**Undo and redo.** A change records the CPU it belongs to, and undo and redo check and write
that CPU's register. The stored image must still be the current value, exactly, as for
memory. A batch of registers is one entry.

**After a changing poke** the facet cancels an armed step, forgets resume keys, drops the
instruction-stop location of both CPUs, and bumps the core debug epoch once. A poke of
`PC` writes the fetch pointer and the instruction address and nothing else (§4.2.1), so the
next instruction starts at the new address. The profiler ends the stack context at that
instruction (`ngp_profiler`, a start that did not follow the previous one).

#### 4.3.2 The K2GE aperture (F-NGP-DBG2b, #1082)

The video space `NGP_VIDEO` is the chip's 16 KiB aperture as it is stored, offset 0 at `$8000`.
An edit is accepted exactly where the chip would accept the same byte write from the bus, and
is refused with the chip's reason where it would not. The classification is the pure function
`top_k2ge::access` of the crate header, and the stored value is what `Kge::debug_store` returns,
so the debugger and the bus share one rule table (K2GE quirks 1, 5, 7 and 10).

| Class | Offsets | Edit |
|---|---|---|
| Stored | sprite records, selectors and their repeat addresses (K2GE), tile maps, patterns, palette RAM (K2GE), shade LUTs, window, scroll, sprite offset, plane order, background, outside index, LED | Accepted. |
| Scalar | `$8000` control, `$8006` terminal line, `$87E0` graphics reset | `RefusedBecause`: the write has pin and timing effects, not a stored byte. |
| Read-only | `$8008`, `$8009`, `$8010`, `$87FE` | `RefusedBecause`: the chip loses the write. |
| Reserved | the six pixel-zero shade slots | `RefusedBecause`: the chip loses the write. |
| Privileged | `$87E2` MODE and `$87F0` gate (U-1340) | `RefusedBecause`: the chip takes MODE from a privileged bus beat only and an edit has none. The gate is refused by design until its authorisation is settled. |
| Absent | unmapped offsets, and every K2GE-only aperture on a K1GE | `RefusedBecause`. |

**Stored value.** The chip normalises before it stores. The odd byte of a palette word keeps
its low nibble, an LED control byte keeps bits 2:0 high, and a write to a sprite-selector
repeat address (`$8C40..=$8CFF`) is stored at the selector its low six bits name. A change
records the stored offset and the stored before and after images, so the transcript, undo and
redo are exact.

**Effect on the picture.** Latched registers (window, scroll, sprite offset, plane order,
background control, outside index) and the sprite records take effect at the next line, as the
chip samples them at line start (quirk 10). Palette words, shade LUTs, tile maps and patterns
take effect for the columns not yet drawn: an edit first brings the line buffer up to the column
the cut falls in, with the old contents, exactly as a bus write does, and then stores. A cut
in the blanking interval changes the next line. An edit that changes no stored byte changes
nothing, counts nothing, and does not move the raster state.

**Atomicity and admission.** The whole batch is classified before any byte is stored, so one
byte the chip would not take refuses the range. A range past the aperture or two writes that
touch one byte is `InvalidTarget`. A provisional cut is `Unavailable`. No prefetch rule applies:
a program does not run from the aperture, and a queued byte read from it is not patched.

**Undo and redo.** The stored images go back byte for byte at the recorded offsets. A restore
that the chip would store differently (a byte it normalises, or a repeat address) is
`Unavailable`, and so is a head whose stored images are no longer the current ones. There are
no freezes and no searches of the aperture (`Unsupported`): the guest rewrites it every frame.

#### 4.3.3 Cartridge flash (F-NGP-DBG2b, #1082)

A debugger flash edit is a **raw cell write into the array**. It is not a command on the flash
bus: it never advances a command sequence, never sets or clears a lock, and is not subject to
the program rule (a program can only clear bits, an edit can raise them). It is the debugger's
patch of the cartridge, the one thing a Pocket's own device protocol cannot do.

**Spaces.** `NGP_FLASH0` and `NGP_FLASH1` address the array of each chip select, chip-relative.
The main CPU's map reaches the same cells through the chip selects as the guest programmed them
(`System::ngp_flash_locate`), and a smaller array repeats through its 2 MiB window, so every
repeat of a cell names the same cell. A byte on a select with no fitted chip is `Refused`.

**Admission.** An edit is admitted only when all of these hold:

1. The cut is canonical (not provisional).
2. A chip is fitted at the select (`RefusedBecause`: no chip), and its profile is a supported
   one (`RefusedBecause`: read-only). An unknown ID exposes its array read-only (cartridge spec
   quirk 2), and the debugger does not widen that.
3. The range lies inside the chip's array (`InvalidTarget` otherwise), one chip per write, no
   two writes touching one byte.
4. No timed program or erase owns the chip (`Unavailable`): its completion would write a cell
   computed from the array as it stood, and an edit under it would be lost or doubled.
5. No changed byte lies in a protected block (`RefusedBecause`). The debugger honours the
   lock bits the guest or the BIOS set. This is a design choice, not hardware evidence: it
   keeps a protected block the way the cartridge spec (quirk 4) describes it.
6. The prefetch queue rule of §4.3 holds. A flash byte the CPU holds in its queue is patched in
   place when the chip answers reads from its array, and an edit of a byte in the code
   lookahead `pc..pc+4` with an instruction fetch in flight is `Unavailable`.

A write that changes no byte is admitted and counts nothing. A refusal applies nothing.
Command phase is not an admission condition: an edit leaves the command state untouched, so a
program or erase sequence in progress continues over the edited array.

**Integrity: the save file.** The durable flash save is a versioned diff of the array against
the hash-identified base image (cartridge spec quirk 7, ADR-0019 D9), bound to the resolved
geometry, and the console profile shares its commit generation (D7, D8). A debugger edit would
otherwise become a replacement block in that diff, and a patched code byte would shadow the
cartridge in every later boot. So:

- The first admitted edit **freezes the durable images**: the machine keeps the console profile
  and the flash save of that cut, and from then on `System::ngp_flash_save` and
  `System::ngp_capture` answer with those, never with the edited array or with the guest's
  later progress. The hold is session metadata: it is not part of any state, it survives a
  state load and an undo, and it ends only with the machine.
- The pair is held together, so the files the confirmed writer commits (`NgpSaves::confirm`,
  the Power path included) are a profile and a flash save of one cut, as D8 requires. The
  writer itself is unchanged, and an edit reaches no file by any other route.
- The edit is part of the running machine, so savestates, movies and the viewers (dirty
  blocks) see it. `ngp_flash_held` tells a host that this session's later saves are held.
  This is the NGCD shared-card precedent (D7) applied to an edited private copy.

**Undo and redo.** An edit is one transcript entry with the stored before and after images of
each changed range, in the space of its chip (`NGP_FLASH0` or `NGP_FLASH1`). Undo and redo
check that the stored images are still the array's, exactly, then re-run the admission above,
so a chip that became busy or locked since refuses (`Unavailable` or a reason) and changes
nothing. Undo does not release the hold. There are no freezes or searches of flash
(`Unsupported`).

### 4.4 The 6507 (Atari 2600)

Status: design choices for M-A26 DBG-5 (#404). For the user-facing steps see the
[Atari 2600 debugger guide](debug-atari-2600.md#change-a-value). The code is `crates/top-6502/src/cpu.rs`
(`Cpu::debug_poke`), `crates/top-core/src/a2600/mutation.rs` (admitted primitives) and
`crates/top-session/src/debug/a2600_edit.rs` (transcript, undo, freezes, search, last
writer). Nothing here is hardware evidence. §§2, 5 and 6 apply, with these differences:
the A2600 session gates on its integrity claim (`Refused` while one is held, and opening the
debugger leaves it), `outside_writes` is `A2600Session::outside_writes`, and the write barrier
is `MemBlock::write` on RIOT RAM and cartridge RAM.

**Writable views.**

| Space | Storage | Size | Writable |
|---|---|---|---|
| `RAM` (physical) | the 128 bytes of RIOT RAM, logical `$0080..=$00FF` and mirrors | 128 B | Yes, raw bytes |
| `CART_RAM` (physical) | the cartridge's RAM in bank order | 0 to many KiB | Yes, raw bytes; absent on most cartridges (`InvalidTarget`) |
| `BUS` (logical, 16 bits decoded on 13) | resolved side-effect-free to `RAM` | 64 KiB | Yes, only bytes that resolve to RIOT RAM |
| `ROM`, `TIA_WRITES`, `RIOT` | the cartridge image, the write shadow, the RIOT registers | | No (`Refused`) |

A logical byte that resolves to the TIA, the RIOT registers or the cartridge window is
refused, and one such byte refuses the whole range. Those are ports and hotspots, and a
poke would invent a bus effect. Cartridge RAM sits behind write ports that differ by
scheme, so it is edited through its own view. A range past a view, two writes of one
batch that overlap, an address at or above `$10000` and more than 4096 bytes are
`InvalidTarget`. The 6507 has no prefetch queue, so an edit of the byte an instruction is
about to fetch needs no patch: the fetch reads storage when its cycle strobes.

**Registers.** The pokable names are those of the register projection: `PC`, `A`, `X`,
`Y`, `S` and `P`. `PC` takes up to `$FFFF` and the others up to `$FF`, and a wider value is
`InvalidTarget`. `P` keeps the six live flags `N V D I Z C`, as a pull from the stack does
(`value & $CF`), and the masked value is what is compared for the no-op rule.

**Admission table.** A register changes only where no instruction work depends on it. The
core keeps the decoded operand, the effective address and the read-modify-write result in
latches that derive from the registers.

| Position | Register pokes |
|---|---|
| Between two instructions, the next opcode fetch proposed | **Admitted** |
| Between two instructions, the next opcode fetch granted and not yet strobed | **Admitted** (below) |
| Inside an instruction: after an operand, data, stack or vector cycle | Refused `Unavailable` |
| A reset or interrupt sequence, a jam | Refused `Unavailable` |

An instruction stop leaves the 6507 in one of the first two rows, which is the normal place
to poke. A stop after a read or write cycle is inside the instruction and refuses. The
opcode fetch reads its address from `PC` when it strobes, so a `PC` poke at a granted
fetch redirects that fetch. The registers and the timing equal a hand-built state with
those registers and the same fetch pending. The event stream does not: the `Insn` and
`Before` events of a granted fetch were raised with the old address before the stop, and
are not raised again. The instruction at the new address runs, but an execute rule on it
does not see it, no trace entry or profile row describes it, and its writes have an unknown
origin in the last-writer table. The other registers, and a `PC` poke at a fetch that is
not yet granted (a cut at a `WSYNC` release), have no such gap.

**Freezes.** Physical views only (`RAM`, `CART_RAM`). A logical freeze is `Refused`.
Admission captures the stored bytes, changes no storage and counts nothing, with the caps
of §6. Reassertion is at a field start, where the cheats of the session apply too. A
reassertion that changes at least one byte is one accounting update and writes transcript
entries of at most 4096 changed bytes each, with origin `Freeze`. The entries of one
reassertion form one batch: undo and redo take the whole batch together, as the count
does. It cancels no step. A
stop inside a field leaves the frozen bytes alone, so inspecting it shows what the guest
wrote. A session with freezes does not run ahead.

**Search and last writer.** Memory search runs over `RAM` and `CART_RAM` with the formats
and refinements of the Mega Drive search. A result can be frozen through
`freeze_memory_search_result`. Last-writer tracking is opt-in. While it is on every run is
observed, and each write cycle is kept with the address of the instruction that issued it.
The table covers RIOT RAM and the 64 TIA write registers. `TIA_WRITES` reads the last value
the program wrote to each register since coverage began, and is `Unavailable` while tracking
is off. A register the program has not written reads as zero, and its last-writer query
answers `UnknownBeforeCoverage`. Cartridge RAM and the RIOT registers are not tracked. A
debug write never enters the table (§5.3).

**A power cycle** restarts every chip and re-seeds the RAM, so accepting one drops the
memory search, restarts the writer tables at the cut and marks the transcript entries
historical. Rules, traces and logs stay, as they do across a load. The freezes stay too.

**After a changing transaction** the session cancels an armed step, forgets the resume keys,
drops a published prediction, ends a recording and leaves the cold-boot timeline, so no
integrity claim can follow. The stopped field keeps the picture it had drawn: the poke
changes the pixels from the cut on. A stop at an instruction rule is cut at the fetch, so
the next run may report that stop site again, as §2.1 states for the Mega Drive.

### 4.5 The 65SC02 (Atari Lynx)

Status: design choices for M-LYNX DBG-7 (#429). For user-facing workflows see
the [Atari Lynx debugger guide](debug-atari-lynx.md#saves-memory-tools-cdl-profiler-and-disassembly-export).
The implementation lives in `crates/top-core/src/lynx/mutation.rs` (admitted
primitives) and `crates/top-session/src/debug/lynx_memory.rs` (transcript,
undo/redo, freezes, search, last writer). §§2, 5 and 6 apply unchanged, gated on
`LynxSession`'s integrity claim (`Refused` while a claim is active; opening the
debugger leaves it).

**Writable views.**

| Space | Storage | Size | Writable |
|---|---|---|---|
| `DRAM` (physical) | 64 KiB physical DRAM (`$0000..=$FFFF`), bypassing `MAPCTL` overlays | 64 KiB | Yes, raw bytes |
| `CART_NVRAM` (physical) | Bank-1 NVRAM / `LNX2` persistent RAM in save-file bank order | board size | Yes, when fitted (`Unavailable` if absent) |
| `EEPROM` (physical) | Serial Microwire `93C46`–`93C86` array | chip size | Yes, when fitted (`Unavailable` if absent) |
| `BUS` (logical, 16-bit) | Resolved side-effect-free through live `MAPCTL` | 64 KiB | Yes, only when every byte in the range decodes to `Dram` |
| `CART_ROM`, `BOOT_ROM`, `MIKEY_REGS`, `SUZY_REGS` | Cartridge ROM, boot ROM, Mikey and Suzy MMIO | | No (`Refused`) |

Nothing in the edit path synthesises a bus cycle, shifts the `74HC164`/`74HC4040`
cartridge counters, clocks Microwire EEPROM pins, pops `SERDAT`, latches Suzy
`UNSAFE` or fabricates durable disk writes.

**Registers.** `PC`, `A`, `X`, `Y`, `S` and `P` on `CPU` are pokable only when
`System<Lynx>::lynx_debug_quiescent()` holds: canonical cut, CPU awake (not in
`CPUSLEEP`), standing between instructions, and no opcode fetch effect already
latched. Poking `PC` resets cached DRAM page-mode row state (`row = None`,
`jmp = false`). `MAPCTL`, Suzy and Mikey register pokes are refused.

**Freezes, search and last writer.** Physical views only (`DRAM`, `CART_NVRAM`,
`EEPROM`; logical `BUS` freezes are `Refused`). Freezes reassert atomically at
logical field boundaries, never inside a mid-frame stop. Last-writer tracking is
opt-in over `DRAM`, `CART_NVRAM` and `EEPROM`, recording 65SC02 instructions,
Suzy DMA writes (`WriterOrigin::Dma`) and admitted debug mutations.

### 4.6 Atari 5200 (SALLY)

See the [Atari 5200 debugger guide](debug-atari-5200.md#find-and-hold-a-value) for the corresponding workspace controls.

For the XEGS workspace controls, see the [Atari XEGS debugger guide](debug-atari-xegs.md#find-and-hold-a-value).

Physical DRAM and the logical bus range `$0000..=$3FFF` address the same
16 KiB block. Validate a whole request before writing through its page
barrier. Refuse ranges touching ROM, BIOS, chip ports or undriven addresses.
The physical ROM image uses payload offsets, and BIOS and chip shadows
collapse their bus mirrors. Shadow bytes are known after the corresponding
guest write is observed. Memory search and freezes target physical DRAM.

Use the [shared 6502 register boundary and status mask](../crates/top-6502/src/cpu.rs)
from §4.4. A changed transaction
uses one epoch, one outside-write count and the shared transcript. It ends
a cold-boot recording and cancels outstanding resume receipts and steps.
Freezes reassert at a retained field start and preserve an armed step.
State loads clear freezes, while rewind retains them. Claim admission clears freezes, and debugger
mutation under a claim is refused at dispatch as specified by
[ADR-0036 §8](adr/0036-atari-5200-family.md#8-integrity-and-acceptance).

## 5. Bounded transcript & undo/redo model

Every changing transaction (§2) appends one transcript entry. The
transcript is session-local debug history: it is what the UI shows as
"what did I poke, when, from where", and it is the undo substrate. It is
never serialised into a savestate (§2.1).

### 5.1 Entry shape and caps (design choices)

One entry = one atomic transaction:

```
entry := {
  seq:     u64              // monotonic, never reused within a session
  cut:     Time             // canonical cut at admission
  epoch:   u64              // debug_epoch AFTER this entry's increment
  origin:  Origin           // see below
  changes: [Change],        // non-empty after no-op dropping (§2 step 4)
}
Change :=
  | Memory { space, offset, before: bytes, after: bytes }   // physical
  | Memory { cpu_space, address, resolved_offset,           // logical,
             before: bytes, after: bytes }                  // resolved (§3.2)
  | Register { cpu, name, before: u64, after: u64 }         // masked values
  | Registers { cpu, items: [Register…] }                   // one register txn
Origin := UserEdit | RegisterPoke | PaletteEdit | Freeze | GdbWrite | FutureLua
```

`Origin` is a closed enum in v1 with `FutureLua` reserved (no Lua API is
defined; §1). A transaction mixing memory and register changes carries
the caller's origin (`UserEdit`/`GdbWrite`) with heterogeneous
`changes`; palette application (§6) uses `PaletteEdit`, freeze
application uses `Freeze`, a pure register transaction uses
`RegisterPoke`.

Caps (design choices; change only with the same review bar as the
A0-obs journal caps):

| Limit | Value |
|---|---|
| Retained entries | **1024** |
| Retained payload | **256 KiB**, weighing each memory byte 2 (before+after) and each register change 8 |
| Single entry / transaction | Caller-submitted transactions are capped at **4096 changed bytes** (before-side) — larger caller requests are refused `InvalidTarget` and the caller splits them. 4096 matches the state page size (`PAGE`, `crates/top-state/src/memory.rs:5`) used by the existing host-mirror import path. A field-boundary freeze application (§6) may reassert more than 4096 bytes across its lock table; when it does, the logger splits its transcript record into chunks of at most **4096 changed bytes** per entry sharing that boundary's `cut` and post-apply `epoch` (with monotonically increasing `seq`). Every transcript entry therefore has at most 4096 changed bytes. |
| Eviction | Oldest entries first, only when the *next* entry would exceed a cap. Evicted entries are counted in `lost_entries` + `lost_bytes` (exact integers, surfaced to the UI); a transcript with `lost > 0` must report the gap, never present itself as complete. Eviction never touches the newest entry (every single entry always fits: 4096 bytes × 2 = 8 KiB ≪ 256 KiB cap). |

Allocation failure while recording refuses the transaction *before*
application (§2 step 3 reserves the entry), so a recorded change and an
applied change can never diverge.

### 5.2 Undo/redo validity (design choices)

Undo and redo are themselves transactions recorded as new entries
(`origin` inherited from the entry being undone/redone); the log is
append-only and no entry is ever rewritten or deleted by undo.

- **Head rule.** Only the newest changing entry (the undo head) may be
  undone, and only an entry that was itself produced by an undo (the
  redo head) may be redone. Undo moves the head to the entry's
  `before` image; redo re-applies `after`. A new non-undo transaction
  clears the redo head (standard linear history; there is no branching
  undo in v1).
- **Same-cut rule.** Undo/redo is valid only while `cut` and `epoch`
  still equal the head entry's (`cut`, `epoch`-after/before respectively).
  Forward execution of any length, a user rewind, a savestate load or
  undo-load, and any power-on/reset replacement all break it: entries
  become **historical** (retained for display until evicted, never
  undoable). This mirrors the existing session behaviour of cancelling
  steps and invalidating history on load
  (`crates/top-session/src/debug.rs:263-274`) and on epoch change
  (`crates/top-core/src/md/debugger.rs:311-320`).
- **Value-match check.** Before applying undo/redo, B6 re-reads every
  changed location (storage bytes / register values) and requires exact
  equality with the expected `after` (undo) or `before` (redo) image,
  under §3 masking and §4 semantics. Any mismatch ⇒ `Unavailable`,
  nothing applied, head unchanged. Register undo restores through the
  same paths as a poke (SR via `set_sr` swap semantics; 68000 PC via the
  §4.1.1 refill, revalidated against current storage; Z80 PC as a plain
  register write). Undo of a PC poke whose target bytes were since
  changed by a *later* entry is unreachable by the head rule — the later
  entry must be undone first.
- **Accounting.** A successful undo/redo is a changing transaction:
  `epoch += 1`, `outside_writes += 1`, resume keys invalidated,
  run-ahead discarded (§2.1). Its transcript entry's `changes` are the
  inverse (or re-applied) images. Undoing when storage already equals
  `before` is impossible by the value-match check (equality with `after`
  and `after ≠ before` per change), so no no-op undo path exists.
- **Caps interaction.** Undo/redo entries count against the same caps;
  eviction of the head entry makes undo `Unavailable` (reported via the
  lost counters). Eviction never evicts the head.

### 5.3 Interaction with last-writer and the observation journal; GDB writes

- **LastWriter is never forged.** Guest last-writer history records
  *applied bus writes* with an instruction/DMA provenance
  (`WriterOrigin::Instruction { pc }` / `Dma { beat }`, else `Unknown`,
  `crates/top-host-api/src/debug.rs:282-292`), populated from board
  applications during runs (`crates/top-session/src/debug/writers.rs:2-4,57-84`).
  An A0-mut write applies **no bus transaction** (§3.4), so it must not
  enter that journal at all: a poked byte still reports its last
  *guest* writer, or `UnknownBeforeCoverage`
  (`crates/top-host-api/src/debug.rs:304-314`;
  `crates/top-session/src/debug/writers.rs:91-103`). In particular a
  debug write is never recorded as `WriterOrigin::Instruction` — there
  is no instruction. The transcript (§5.1) is the authority for debug
  provenance; fingerprinting a poke *through* last-writer would both lie
  about origin and evict true guest provenance (design choice: v1 does
  not extend `WriterOrigin` with a debug variant; if a future design
  wants last-writer to answer for pokes, it must do so additively).
- **Observation journal.** A0-mut writes generate no observation event:
  there is no bus effect to observe, and provisional-pass records never
  publish (A0-obs §4). The journal and the transcript are separate
  session histories with separate caps; erasing either must not affect
  the other, and capture on/off must not change mutation behaviour.
- **GDB writes (`Probe::write`).** The facet entry point is
  `write(space, address, lanes, value, at)`
  (`crates/top-host-api/src/debug.rs:620-629`); the current session stub
  refuses everything (`crates/top-session/src/debug.rs:1559-1562`), and
  ADR-0013 §6 frames host writes as timestamped events admitted at their
  stamp ([ADR-0013 §6](adr/0013-debugger-stop-and-replay.md:254)).
  A0-mut v1 contract (design choice): a GDB write is admitted **iff**
  `at` equals the current canonical cut exactly (same domain and edge)
  *and* the session stands between runs — i.e. the GDB client has
  paused first (pause admits at a canonical cut, ADR-0013 §6). It then
  runs the §2 pipeline as one transaction with `origin = GdbWrite`;
  multi-byte GDB packets become one transaction (subject to §5.1 caps).
  `at` in the past ⇒ `Refused`. `at` in the future ⇒ refused
  `InvalidTarget` in v1: scheduling a mutation for a future cut is a
  host-event queue feature (the `debug_admissions` machinery,
  `crates/top-core/src/md/mod.rs:424,448`), not a poke, and is out of
  A0-mut scope. A GDB disconnect changes nothing about locks or the
  transcript (§6); only session teardown does.

## 6. Freeze/lock contract

Palette locks exist today as 64 optional CRAM words plus 64 pending
words in session state (`crates/top-session/src/debug.rs:104-105,127-128`),
applied at field boundaries: pending edits before a fresh field runs
(`apply_pending_palette`, `crates/top-session/src/debug.rs:225-234`,
called at `crates/top-session/src/md.rs:674-676` only when no partial
field prefix is retained and integrity is off), and pending-or-lock
values after a field completes (`apply_palette`,
`crates/top-session/src/debug.rs:235-251`, called at
`crates/top-session/src/md.rs:744-746`). Admission never mutates CRAM
itself ("Never mutate CRAM on command admission, even at a paused field
cut", `crates/top-session/src/debug.rs:951-952`).

A0-mut unifies this with general freezes under **one bounded
session-local lock table** (design choice):

```
LockEntry := {
  space:   // WORK_RAM | Z80_RAM | VRAM | CRAM | VSRAM | SRAM (physical only)
  offset:  u64,  len: u16,           // byte range in that space
  value:   bytes,                    // frozen image (masked per §3.3 at admission)
  origin:  PaletteEdit | Freeze,
}
```

Rules:

- **One table, palette entries included.** A palette lock from
  `edit_palette(Set { locked: true })` registers as a `PaletteEdit`
  lock entry over the 2-byte CRAM word (with the existing
  pending-beats-lock precedence at application,
  `crates/top-session/src/debug.rs:240`). `PaletteEdit::ResetLocks`
  removes all `PaletteEdit` entries. General freezes (`Freeze` origin)
  may cover any physical writable space (§3.1), including CRAM/VSRAM
  ranges outside the palette-lock API. Logical-space freezes are not
  admitted in v1 (a frozen logical range would silently follow bank
  changes; freeze physical storage).
- **Admission** captures the frozen image (post-masking, §3.3) into the
  table and changes no machine storage, epoch, or `outside_writes` —
  locks are session metadata (§2.1 purity). Admission is refused in
  integrity mode (`Refused`, §2 step 1). The table is bounded (design
  choice): at most **256 entries**, **64 KiB** total frozen bytes;
  overflow ⇒ `QueueFull` (`crates/top-host-api/src/debug.rs:326`),
  nothing registered. Palette locks count toward both bounds (a full
  64-word palette = 64 entries / 128 bytes; the existing fixed arrays
  `crates/top-session/src/debug.rs:104-105` remain the storage for the
  palette sub-table, unified by origin, not by representation).
- **Application points** mirror the palette precedent exactly, at
  canonical boundaries only: (a) before a fresh field's retained run
  when no partial-field prefix is retained, and (b) at field completion.
  A freeze never applies mid-instruction, mid-field between emitted
  dots, or inside a provisional/predicted pass. Application writes each
  entry's frozen bytes through the §3.4 barrier (CRAM entries through
  the §3.3 word path, palette mirror included).
- **Zero cost when empty.** If the table is empty and no palette edit is
  pending, the run entry points take the existing fast path with one
  emptiness test at field/run entry — no per-instruction, per-byte or
  per-dot work is added anywhere. This is the §7 zero-disabled-cost
  obligation applied to locks.
- **Counting.** Registration counts nothing. Each field-boundary
  application that changes at least one stored byte performs **one**
  accounting update for the entire boundary batch (`epoch += 1`,
  `outside_writes += 1`, §2.1) and appends transcript entries grouped by
  `origin` (`PaletteEdit` vs `Freeze`), carrying the actual before/after
  bytes — including when a freeze reasserts a byte the guest just rewrote.
  When a batch's changed bytes exceed 4096, the logger splits it into
  chunks of at most 4096 changed bytes per transcript entry sharing that
  boundary's `cut` and post-apply `epoch` (§5.1) — one entry in the
  common ≤4096-byte case. An application that finds storage already equal
  to the frozen image changes nothing: no epoch, no `outside_writes`,
  no transcript entry (the §2 no-op rule, per batch). This supersedes
  both the admission-time increment in `edit_palette`
  (`crates/top-session/src/debug.rs:944-945`) and the unconditional
  per-word epoch bump inside `debug_set_cram` when the word is unchanged
  (`crates/top-vdp/src/ports.rs:529-537` returns `true` for any
  in-range index; `crates/top-core/src/md/machine.rs:2721-2727` bumps on
  `true`). B6 must add the equality check so identical-word application
  is observably a no-op everywhere.
- **Lifecycle** (design choices):
  - *Guest warm reset during execution* (ordinary emulated activity):
    locks persist and keep applying — that is the intent of a freeze.
  - *Content (re)load / power-on* (new session state): locks, pending
    edits and (per §5.2) undo validity are cleared; transcript restarts.
  - *Savestate load / undo-load*: locks and pending edits are **cleared**
    (frozen bytes captured from the discarded timeline must not silently
    apply to the loaded one — a deliberate B6 behaviour change from
    today's palette locks surviving `loaded()`,
    `crates/top-session/src/debug.rs:263-274`, which does not clear them);
    transcript entries become historical (§5.2).
  - *User rewind*: locks persist with their admitted images (explicit
    user intent survives time travel), transcript entries become
    historical. The rewind restores machine state; the next boundary
    application reasserts freezes as a counted transaction if bytes
    differ.
  - *Integrity mode enabled*: locks and pending edits are cleared
    (extending `crates/top-session/src/debug.rs:970-978`) and freeze
    creation/application is refused while the gate is closed.
  - *Detach / GDB disconnect*: locks persist in the session (they are
    session-owned, not client-owned); explicit clear is the only removal
    besides the lifecycle events above.
- **Boundary with cheat codes.** A freeze is a *debugger* feature:
  session-local, reset on the lifecycle events above, never exported to
  a file, movie or savestate, and never decoded from any external cheat
  format (§1). A future cheat-code feature must be designed separately
  and must not reuse this table's persistence semantics.

## 7. Zero disabled cost & B6 acceptance test matrix

### 7.1 Zero disabled cost (design obligation, B6 must evidence it)

Following the A0-obs §8 rule (no construction, branch or allocation in
Play when the feature is off):

- Mutation code runs only at session boundaries between runs. No new
  branch, counter, allocation or callback may appear in any emulated hot
  loop (`docs/process` targets in ADR-0013's cost section apply
  unchanged).
- The lock-table application check is a single emptiness test at field/
  run entry (§6); with an empty table the generated Play path is
  byte-identical to baseline. Transcript allocation happens only on an
  admitted changing transaction.
- Evidence required at B6 merge: before/after Play retired-instruction
  counts and hot-loop codegen diff on a matched workload (the A0-obs
  §8 method), plus: a session with A0-mut compiled but no mutation ever
  admitted produces savestate bytes, hashes and confirmed output
  identical to baseline at every common cut; `schemas/*.lock` is untouched
  (git diff empty for it and for the identity witnesses in
  `crates/top-core/tests/standalone_ids.rs` and
  `crates/top-systems/tests/standalone_ids/`).
- Enabled-path costs (mutation latency, freeze application per field)
  are reported separately and must not be charged to Play's budget.

### 7.2 B6a — memory mutation, admission, transcript basics

- [ ] Physical byte/word pokes in `WORK_RAM`, `Z80_RAM`, `VRAM`, `SRAM`
  (fitted and absent) land through the write barrier: subsequent peeks,
  state hash/delta surfaces and savestate bytes reflect the change;
  snapshot cursors observe the changed pages (§3.4).
- [ ] Logical pokes via `M68K_SPACE`/`Z80_SPACE` resolve to RAM backing
  only (mirrors `& 0xffff`/`& 0x1fff`), read-before from backing, and a
  following guest read sees the poked value after resume.
- [ ] Refusals are atomic: ROM (physical and logical), TMSS, unmapped,
  open/float, every MMIO/VDP-port/YM/PSG/control alias, device-port
  addresses — machine bytes, epoch, `outside_writes`, transcript and
  resume keys all unchanged (§2, §3.2).
- [ ] Masking & mirrors (§3.3): CRAM byte/word pokes truncate via
  `& 0x0eee` and keep both CRAM storage and the derived `palette[]` mirror
  coherent; VSRAM byte/word pokes truncate via `& 0x03ff`, clearing
  `0xfc00` bits while preserving non-zero stored low 10 bits.
- [ ] No-op rule: identical bytes, masked-identical CRAM/VSRAM words
  (§3.3), and mixed transactions with one real + one no-op component —
  epoch/`outside_writes`/transcript move exactly per §2 (0 or 1), never
  per byte.
- [ ] Integrity gate: every path refused `Refused` with gate closed and
  state untouched; closing the gate mid-session clears locks/pending
  (§6) and detaches as today (`crates/top-session/src/debug.rs:970-978`).
- [ ] Provisional refusal: mutation attempted during/after a provisional
  cut state is refused (`Canonical` check, §2 step 2); no API admits
  from inside a callback (compile-time/session-thread boundary).
- [ ] Resume invalidation: armed step + outstanding resume keys are
  cancelled by a changing poke; a following continue does not replay a
  suppressed occurrence (§2.1).
- [ ] Run-ahead: with prediction published, a poke discards the
  prediction; the next presented field is computed from the mutated cut
  (no stale predicted frame), and the observation journal shows no
  provisional records from the discarded pass.
- [ ] Mid-field poke: dots emitted before the cut are byte-identical to
  an unmutated run; dots after reflect the poke; field digest differs
  only from the cut onward (ADR-0013 §2 prefix rule).
- [ ] Transcript: entries carry `(cut, epoch, seq, origin, before,
  after)`; caps evict oldest with exact lost counters; oversized single
  transaction refused `InvalidTarget`; undo/redo head + same-cut +
  value-match rules (§5.2), including stale-head refusal after a run,
  rewind, load and reset; `last_writer` unaffected by pokes and never
  reports `Instruction` origin for one (§5.3).
- [ ] Savestate purity: transcript/locks absent from saves and
  `schemas/*.lock`; loading a save made before a poke does not resurrect
  undo validity (§2.1, §5.2).

### 7.3 B6b — register pokes and freezes

- [ ] 68000 table (§4.1): poke `D0..D7`, `A0..A6`, `USP`, `SSP`, `A7`,
  `SR` at `Boundary`×`Running`/`Stopped`/`Halted` visible in the next
  register projection exactly (active-SP rule, `SR` masking, supervisor
  swap incl. a combined SR+A7+USP+SSP transaction in pinned order); poking
  `SR.TRACE` triggers a trace exception on the *next* instruction and never
  retroactively for the just-retired instruction.
- [ ] 68000 refusals: every poke at `Pre`/`Start`/`InCycle`/`Finish`,
  all pokes at `Boundary`×`InReset`, PC pokes refused `Unavailable` at
  `Boundary`×`Stopped` and `Boundary`×`Halted`, and direct `IRD`/`IRC`/`AU`
  pokes refused `Refused` at every position.
- [ ] 68000 PC poke & aliased prefetch (§4.1.1–§4.1.2): even in-range PC
  at `Boundary`×`Running` resumes at the new PC with
  `ir`/`irc`/`au`/`instr_pc` coherent (execute one instruction and compare
  against a machine poked only by loading a savestate with those
  registers); odd PC, PC `> 0xffffff`, PC into unmapped/device-port space
  refused atomically (`InvalidTarget`/`Unavailable`); PC = `0xFFFFFE` wrap
  case per §4.1.1 step 2; a memory poke aliasing `pc..pc+4` prevalidates
  all 4 bytes of `pc..pc+4` in §2 step 3 (refusing the entire transaction
  atomically with `Unavailable` if any non-aliased byte is unreadable)
  and re-derives prefetch so the next fetch sees poked bytes, while an
  unrelated memory poke outside `pc..pc+4` succeeds even when PC lies in
  an unreadable/device-port region.
- [ ] Z80 table (§4.2): architectural pokes at plain `Boundary` and
  `HaltSample` (except PC); refusals at `Pos::Boundary` with
  `instruction_active = true`, `Pre`/`Start`/`Open`/`InCycle`/`Finish`/
  `EndBoundary`/`Reset`, with `busack` overlay and with
  `special_reset_pending`; `IM = 3` refused `InvalidTarget`; `R` poke
  writes all 8 bits and subsequent refresh increments preserve bit 7;
  `IFF1` poke takes effect without setting `ei` (interrupt accepted at
  the next boundary iff `iff1 && !ei`); direct `wz`/`q`/`ei`/`p` pokes
  refused; Z80 PC poke fetches from the new PC on resume with
  `wz`/`q`/`ei` behaviour unchanged.
- [ ] Freezes (§6): RAM/VRAM/CRAM/VSRAM/SRAM freeze reasserts guest-
  overwritten bytes at the next boundary application and only then;
  empty-table run is instruction-identical to baseline (§7.1); palette
  lock + pending precedence preserved; a no-change application counts
  nothing (epoch/`outside_writes`/transcript); boundary reassertion
  exceeding 4096 changed bytes splits into ≤4096-byte transcript entries
  sharing the boundary `cut`/`epoch` while bumping `debug_epoch` and
  `outside_writes` once; caps refuse with `QueueFull`; lifecycle: cleared
  on load/power-on/integrity-on, persisted across guest reset and rewind,
  historical transcript on load/rewind.
- [ ] Palette regression: existing `edit_palette` flows keep working,
  with counting now per §6 (no admission-time increment; no epoch bump
  for an identical CRAM word through apply or direct poke).

### 7.4 GDB writes

- [ ] `Probe::write` at `at == cut` between runs applies as one
  `GdbWrite` transaction (§3/§4 rules all apply, origin recorded);
  multi-byte packet all-or-nothing on any refused byte.
- [ ] `at < cut` refused `Refused`; `at > cut` refused `InvalidTarget`
  in v1; write during a run (no intervening pause) cannot be admitted
  from the GDB thread — the session admits only at the canonical cut it
  reports (§5.3).
- [ ] Integrity mode refuses GDB writes without disturbing the GDB
  session's rules or the machine (§2 step 1).
- [ ] Disconnect/reconnect: locks and transcript persist for the
  session; no debug write is ever reported to the observation/journal
  surfaces as a guest bus effect (§5.3).

### 7.5 Erasure & differential obligations

- [ ] Erasure: deleting all mutation commands from a scripted run
  reproduces the unmutated Play reference at every common cut (state
  hash, confirmed output, save bytes) — mutations are the *only*
  divergence source, and each is transcript-accounted.
- [ ] Differential: for each admitted poke class, compare
  resume-after-poke against resume-from-a-hand-built equivalent
  savestate (same
  registers/storage) — canonical state and confirmed suffix identical.
- [ ] No new CI gate is introduced by this contract; these are B6
  implementation acceptance tests recorded here.

### 7.6 TLCS-900/H (§4.3)

Implemented by `crates/top-core/src/ngp/tests/mutation.rs`,
`crates/top-tlcs900/src/debug.rs` (unit tests) and
`crates/top-session/tests/ngp_mutation.rs`.

- [x] Physical and logical pokes land in work and shared RAM, resolve across
  `$6FFF`/`$7000` as one transaction, and report both images; identical bytes count nothing.
- [x] Refusals are atomic: I/O page, K2GE aperture, BIOS and cartridge are `Refused` (one bad
  byte refuses the range), out-of-range and overlapping writes are `InvalidTarget`, an unknown
  space is `Unsupported`; epoch, `outside_writes` and transcript are unchanged.
- [x] Register table (§4.3): bank, index, `SR`, `F'`, `RFP` and `PC` poke at a halt gate and
  at a built boundary with guest masks; refusals mid-instruction leave registers and epoch alone;
  `SR` with `RFP` in one batch is `InvalidTarget`; a no-op poke counts nothing.
- [x] PC poke: the new address runs on resume, the old queue is dropped, and an unchanged PC
  does not flush.
- [x] Queue aliasing: a write over queued bytes is patched in place and runs as written; with a
  fetch in flight an aliasing write is refused `Unavailable` and applies nothing.
- [x] Undo and redo follow the head rule and the value match; running makes entries historical.
- [x] Freezes: logical refused, caps `QueueFull`, reassertion once per changing boundary,
  none when equal.
- [x] Search refines over samples and freezes a result with a stale-revision refusal.
- [x] Last writer names the instruction, never records an edit, and tracking leaves the
  machine's registers and RAM identical to an untracked run.
- [x] The sound Z80 (§4.3.1, `crates/top-session/tests/ngp_z80_mutation.rs`): register pokes
  between instructions as one transcript entry with undo, redo and a stale-head refusal; the
  refusals (inside an instruction, a gated-off CPU, latches, wide values, mixed batches) apply
  nothing; a `PC` poke runs the new address; edits through the Z80's map land in the shared
  RAM, refuse a range that leaves it, and the Z80 runs the edited byte.
- [x] Video (§4.3.2, `crates/top-session/tests/ngp_video_flash_edits.rs` and
  `crates/top-core/src/ngp/tests/edits.rs`): stored bytes through the physical and the logical
  address with the chip's normalisation and alias, refusals that name the chip's class and
  apply nothing, a mono chip without colour apertures, undo and redo of stored images, and an
  edit inside a drawn line that keeps the columns already drawn and changes the rest.
- [x] Flash (§4.3.3, same files and `crates/top-session/tests/ngp_flash_edit_saves.rs`): cell
  edits through the chip space and the chip-select decode, repeat addressing, refusals (no
  chip, range, lock, busy chip), undo and redo with the head rule, the dirty block shown by
  the viewer, the durable images frozen at the first edit, and a reopened store that does not
  hold the edit.
- [ ] Not covered: GDB writes (no NGP GDB stub), a flash edit that patches a queued code byte
  (the rule is shared with the RAM edits), freezes and searches of video and flash.

### 7.7 6507 (§4.4)

Implemented by `crates/top-6502/src/tests.rs` (`registers_poke_only_between_instructions`),
and `crates/top-session/src/a2600/tests.rs` (`mod edits`).

- [x] An edit lands in RIOT RAM, a logical write resolves through the 13-bit decode, and the
  next instruction reads it. Identical bytes count nothing.
- [x] Refusals are atomic: ROM, the write shadow, the RIOT registers, the TIA and the
  cartridge window are `Refused` (one bad byte refuses the range), a range past a view or
  past `$10000` and an absent cartridge RAM are `InvalidTarget`, an unknown space is
  `Unsupported`. Storage, `outside_writes` and the transcript are unchanged.
- [x] Register pokes at an instruction stop redirect the next instruction (`PC` included),
  mask `P`, and refuse a wide value, an unknown name and a stop inside an instruction.
- [x] Undo and redo follow the head rule and the value match, and a run makes entries
  historical.
- [x] Freezes: a logical range is refused, ranges are checked, admission counts nothing,
  reassertion happens at a field start and counts once per changing field, none when equal.
- [x] Search refines over samples, and a result freezes only from the current sample.
- [x] Last writer names the instruction, never an edit, and a tracked run leaves the same
  state hash as an untracked one.
- [x] An edit ends a recording and the cold-boot timeline, and a claim refuses every path.
- [ ] Not covered: cartridge RAM edits on a cartridge that has RAM (no synthetic image),
  GDB writes (no A2600 GDB stub).

