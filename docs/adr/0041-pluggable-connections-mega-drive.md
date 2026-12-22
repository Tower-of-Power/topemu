<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0041 — Pluggable physical connections for the Mega Drive family

- Status: Proposed
- Date: 2026-12-22
- Deciders: owner, delegated to the architecture guardian
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0003](0003-state-model.md),
  [ADR-0004](0004-cpu-core-form.md) §8, [ADR-0012](0012-32x-composition-amendments.md),
  [ADR-0017](0017-mega-ld-composition.md), the owner's direction of 2026-12-22
  (physical units, typed connectors, static inside a machine, dynamic at the
  multi-machine bench)
- Number: 0040 is left for the multi-machine bench ADR written in parallel;
  renumber at merge if that one lands elsewhere.

Code references are repository-relative and were read at `67ef0d9d3`.
`core/` abbreviates `crates/top-core/src/`. Nothing here was compiled or run:
every proposed signature and every expected cost is **UNVERIFIED** until its
step lands with the listed checks.

## 0. Decision in brief

1. A Mega Drive machine is a **tower**: one console and the units plugged
   into its connectors. Units are written once and never name each other;
   they meet at a connector type.
2. **Passive units** (no bus master, no clock of their own: cartridges,
   lock-on, XBAND, Power Base Converter, flash carts, pads) sit in **closed
   enums held by value** and are dispatched with `match`. A pass-through unit
   owns its downstream slot by value.
3. **Active units** (they add bus masters or a clock domain: the 32X and the
   Mega CD) are **type parameters of one generic tower assembly**, one
   parameter per console connector, each with exactly two implementors
   ("nothing" and the unit). The four compositions that exist today become the
   four instantiations of that one assembly. No scheduler specialisation is
   added.
4. The units are **chosen at power-on** from a `TowerSpec`. A sealed list of
   legal shapes and one compatibility table decide what may be assembled.
   There is no hot-plug: a different assembly is a different machine.
5. Each unit owns its state chunk and serializes the same way wherever it is
   plugged. Refactoring steps move no identity. One announced step breaks
   savestates, once.
6. The kernel stops knowing the combined CD case: it keeps a generic
   observation bank, and the Mega CD unit owns the second namespace, its
   clock and its translation (the answer to design item F4).

## 1. Context

### 1.1 What exists

The tower already has shared parts. It does not have shared joints.

| Fact | Evidence |
|---|---|
| Three islands hold the CPUs and devices: `MdIsland`, `XIsland`, `CdIsland` | `core/md/mod.rs:284-289`, `core/x32/mod.rs:615-625`, `core/mcd/mod.rs:743-748` |
| Every larger machine owns an `MdMachine` by value | `core/x32/mod.rs:572-575,886-903`, `core/mcd/mod.rs:1096-1107`, `core/x32cd/mod.rs:853-859` |
| The MD scheduler is generic over one extension parameter, `Devices<N>`, about fifty hooks whose defaults mean "absent" | `core/md/scheduler.rs:261-484`, [ADR-0004](0004-cpu-core-form.md) §8 |
| Connector state already exists as records: `XLink`, `CdLink`, and the per-window views `AdapterWindow`, `CdPort` | `core/x32/mod.rs:770-783`, `core/mcd/mod.rs:750-753`, `core/md/adapter.rs:103-117`, `core/mcd/adapter.rs:18-21` |
| The 32X sees its host through a small trait (cartridge read, PWM sink) | `core/x32/cooperative.rs:59-70`, implemented at `core/md/machine.rs:3062` |
| Two slots are already closed enums: the console's cartridge media and the 32X's slot | `core/md/pbc.rs:172-175`, `core/x32/map.rs:232-238` |
| One pass-through cartridge already owns its downstream by value: XBAND and its game | `crates/top-cart/src/lib.rs:551`, `crates/top-cart/src/xband.rs:726-743,764` |

### 1.2 What is hand-written per combination

| Item | Evidence |
|---|---|
| Four merge wrappers over the same hooks: `Chips`, `Devices32x<DIRECT, PRO>`, `DevicesCd<PLAY, PAC>`, `Devices32xCd<PLAY, PRO>`. The fourth repeats the second and third and adds cross terms by hand | `core/md/chips.rs:2007`, `core/md/adapter.rs:697-828,884-1112`, `core/mcd/adapter.rs:183-191` |
| The Mega Drive module names its add-ons: it imports `x32` and `mcd`, compiles `mcd/adapter.rs` as its own child, and its chip block stores other units' parts (`pro`, `pcb_ram_cart`, `cdda`, `pcm`, `expansion`, `ld_zero`, `MdOutput::ld`) | `core/md/adapter.rs:11-15`, `core/md/mod.rs:5-8`, `core/md/chips.rs:397,411-415,444-445,467-474` |
| Four machine structs, four scalar layouts, four `Composition` implementations and three drivers | `core/md/mod.rs:205-257`, `core/x32/mod.rs:471-570,937-960`, `core/mcd/mod.rs:1139-1144,1201-1242`, `core/x32cd/mod.rs:891-905,1055-1144`, `core/x32cd/driver.rs:8-117` |
| The 32X island is serialized in two shapes: flat inside `S32xScalars`, and as `XScalars` + `XLink` inside the combined machine | `core/x32/mod.rs:937-960` against `core/x32/mod.rs:770-797` and `core/x32cd/mod.rs:891-905` |
| The kernel knows the combined CD case: it imports `x32cd::ids`, keeps a second observation bank and projects `DomainId::Cd` onto Mega Drive cuts | `core/exec.rs:14,397,1787-1806,2612-2661,2768,2838` |
| Each composition has its own host glue | `crates/top-session/src/system.rs:318,475,597,776`, `crates/top-runtime/src/mdcd.rs:683`, `crates/top-runtime/src/x32cd.rs:356` |
| The host picks the composition from the content class. A Mega Drive image always starts `System<Md>`, although the 32X constructor accepts any Mega Drive image | `core/x32/mod.rs:1809-1826,1973` |

Size of the fourth combination alone, although it reuses all three islands:
5,903 lines under `core/x32cd/`, 1,939 in `crates/top-session/src/x32cd.rs`
and 483 in `crates/top-runtime/src/x32cd.rs` (`wc -l`).

### 1.3 Connector inventory of the real hardware

"In our headers" means the signal is specified in a module header of this
repository. Signals taken only from public pinouts are marked UNVERIFIED and
must be specified in the owning header before code depends on them.

| Connector | What crosses | Units that plug in | In the code today |
|---|---|---|---|
| Console cartridge slot | Bus A23–A1, D15–D0. Selects `/CE0`, `/ASEL`, `/TIME`. Strobes `/AS`, `/OE`, `/LWR`, `/UWR`. `/DTACK` wait. `/CART` presence. `/VRES` reset. In our headers: `crates/top-cart/src/lib.rs:22-26`. Clocks, cartridge audio inputs and the mode strap used by the Power Base Converter: UNVERIFIED | Cartridge and flash carts; lock-on base with a top cartridge; XBAND with a game; 32X with a cartridge; Power Base Converter with a Master System cartridge or card | `Media` (`core/md/pbc.rs:172-175`); cartridge hooks of `Devices` (`core/md/scheduler.rs:416,430-437,461-466`); lock-on as a mapper over one pre-combined image (`crates/top-cart/src/board.rs:777-780`, `crates/top-cart/src/lib.rs:574-575`) |
| 32X cartridge slot | The same connector, gated by ADEN and RV, also read by both SH-2s | Cartridge, RAM cartridge, flash cart, empty | `CartridgeSlot` is a tag (`core/x32/map.rs:232-252`); the child cartridge itself is stored in the console's chip block (`core/md/chips.rs:443-445`) and reached through `Host::cart` (`core/x32/cooperative.rs:61`) |
| Power Base Converter slots | Master System cartridge edge, card slot, pause button | Master System cartridge or card | `Pbc` (`core/md/pbc.rs:193-198`); helpers imported from `crate::sms` (`core/md/pbc.rs:126`) |
| Console expansion port | 68000 bus; the `$A12000` register window; a 4 MiB ROM/RAM window whose base swaps with `/CART`; `DISK` presence; CD audio into the console mix. In code: `core/mcd/mod.rs:496-531`, `crates/top-io/src/lib.rs:39`, `core/md/chips.rs:467-468`. Interrupt and reset lines: UNVERIFIED (not read for this ADR) | Mega CD; the Sega PAC of the LaserActive, whose far side is the player | `CdPort` (`core/mcd/adapter.rs:18-21`); PAC as a board variant (`core/mcd/mod.rs:1139-1144`, [ADR-0017](0017-mega-ld-composition.md)) |
| Controller ports 1, 2 and EXT | Seven data pins and serial mode per port; TH to the VDP `/HL` | Pads, mouse, multitaps, light guns, keyboard; serial devices on EXT | `Socket`, `Attachment`, `PortId`: already a closed enum per port (`crates/top-io/src/lib.rs:19-33,404,425,448`) |
| 32X A/V cable | One direction: Mega Drive picture, sync and transparency into the 32X mixer; sound through the 32X, which adds PWM | — | `Expansion::Pwm`, `pwm_events`, `md_transparency` (`core/md/chips.rs:398,411-415,466`), `Host::pwm_*` (`core/x32/cooperative.rs:66-67`), scan-out taking `MdOutput` (`core/x32/video/scanout.rs:162,178`) |
| Disc trays | Media | CD set, LaserDisc sides | `DiscSet` (`core/mcd/mod.rs:633-640`) |

## 2. Decision

### 2.1 Two kinds of unit, two mechanisms

A **passive unit** only answers bus cycles and drives lines. It runs inside
its host's scheduling group. An **active unit** adds bus masters to a group or
brings a clock domain, so it changes the resource table, the master count and
the shape of the run loop. The 32X adds two SH-2s and two DMACs on the Mega
Drive clock tree. The Mega CD adds the sub 68000, CDC DMA and the graphics
master on `DomainId::Cd`, with the drive on `DomainId::Drive`
(`core/md/scheduler.rs:2228-2232`, `core/x32cd/ids.rs:11-14`).

| | Passive connector | Active connector |
|---|---|---|
| Mechanism | Closed enum held by value, `match` | Type parameter of the tower, two implementors |
| Chosen | At power-on, as a value | At power-on, as one of four types behind one enum |
| Cost when absent | One arm of a `match` already paid today | Zero: the empty implementor folds away, as [ADR-0004](0004-cpu-core-form.md) §8 requires |
| New kinds | Add an enum variant | Add an implementor and its shapes, deliberately |

### 2.2 Data model

```rust
// top-cart (kernel-free). One cartridge edge, wherever it is: console, 32X,
// lock-on base, XBAND.
pub enum CartSlot {
    Empty,
    Cart(Box<Cartridge>),
}

pub struct Cartridge {
    // ... today's fields ...
    /// The unit's own edge connector. `Empty` unless the board passes through.
    through: CartSlot,          // generalises `xband_game`
}

impl CartSlot {
    /// One bus cycle on the edge; the answer carries its driven-bit mask.
    pub fn cycle(&mut self, pins: &SlotPins, req: &CycleReq, at: u64) -> Response;
    /// Certified once per window for the Play fast path, never per access.
    pub fn linear_rom(&self, addr: u32) -> Option<LinearRom<'_>>;
    pub fn next_change(&self) -> u64;
    pub fn lines(&self) -> SlotLines;                 // /CART, wait, audio in
    /// Units from the console outwards, with their position.
    pub fn units(&self) -> impl Iterator<Item = (SlotPath, &Cartridge)>;
}

/// Depth from the owning slot: 0, 1, 2. Bounded; no recursion at run time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SlotPath(u8);
```

```rust
// top-machine-sega. The console's own slot also takes the converter.
pub enum MdSlot {
    Chain(CartSlot),
    PowerBase(Box<Pbc>),        // owns its Master System slot by value
}

pub struct Tower<S: SlotSide, E: ExpansionSide> {
    console: MdConsole,         // island, board chips, controller ports
    slot: S,                    // what sits on the cartridge edge
    expansion: E,               // what sits on the expansion edge
    av: AvPath,                 // staged stems up to the last mixer; not state
    config: TowerConfig,
}

/// A unit on the cartridge edge that may add masters to the MD clock tree.
pub trait SlotSide: Stateful {
    type Window<'a>: SlotHooks where Self: 'a;   // lent to one MD window
    fn chain(&mut self) -> &mut CartSlot;         // the passive chain behind it
    fn signals(&self) -> SlotSignals;             // /CART, ADEN, RV, bootable
}
impl SlotSide for MdSlot { /* no extra master */ }
impl<const SCI: bool, const GRID: bool, const PEER: bool> SlotSide
    for S32xUnit<SCI, GRID, PEER> { /* XIsland + XLink + its own CartSlot */ }

/// A unit on the expansion edge that may bring a clock domain.
pub trait ExpansionSide: Stateful {
    type Port<'a>: ExpansionHooks where Self: 'a;
    fn signals(&self) -> ExpansionSignals;        // DISK, boot window base
}
impl ExpansionSide for NoExpansion {}
impl ExpansionSide for MegaCdUnit { /* CdIsland + CdLink + CdConfig */ }

pub struct TowerOf<S, E>(core::marker::PhantomData<(S, E)>);
pub type Md     = TowerOf<MdSlot, NoExpansion>;
pub type S32x   = TowerOf<S32xUnit, NoExpansion>;
pub type MdCd   = TowerOf<MdSlot, MegaCdUnit>;
pub type S32xCd = TowerOf<S32xUnit, MegaCdUnit>;

/// Sealed. Carries what cannot be derived from the two sides: the tuned
/// resource tables, admitted execution profiles, session master ids, epoch.
pub trait Shape {
    fn table(kind: TableKind) -> &'static ResourceTable;
    const SESSION_IDS: &'static [u8];
    const BEHAVIOUR_EPOCH: u32;
}
impl<S: SlotSide, E: ExpansionSide> Composition for TowerOf<S, E>
where (S, E): Shape { type Machine = Tower<S, E>; /* ... */ }
```

The 32X unit owns the cartridge plugged into it, where today that cartridge
lives in the console's chip block. `SlotSide::chain` hands the scheduler the
same `CartSlot` in both places, so the certified linear-ROM path of a Mega
Drive read with ADEN clear does not gain a hop.

The Mega CD board variant stays an enum inside the unit (`CdBoard`), with the
Sega PAC as one variant. The LaserActive player is its own hardware crate,
`top-laseractive`, shared with the NEC PAC. Master System hardware inside the
Mega Drive (the converter path) is declared with the `contains` manifest key
of the family crate.

### 2.3 The one merge

The four hand-written wrappers are replaced by one generic implementation.
`Devices<3>` keeps its name and its place in the scheduler; its hooks are
grouped by the connector they belong to.

```rust
trait BoardHooks { /* VDP, I/O, FM, PSG, DMA slot, interrupts: the console */ }
trait SlotHooks  { /* cartridge edge: route, sample, apply, crossings, ROM certification */ }
trait ExpansionHooks { /* expansion edge: route, sample, apply, crossings, Word RAM fast path */ }

struct Attached<'a, SW, EW> { chips: &'a mut BoardChips, slot: SW, expansion: EW }
impl<SW: SlotHooks, EW: ExpansionHooks> Devices<3> for Attached<'_, SW, EW> { /* once */ }
```

Decode order is physical: the cartridge edge sees the address first, the
expansion edge decodes its own windows, the console answers the rest. Units
never read each other. What one unit must know about another crosses as a
**signal on the connector**: cartridge presence selects the CD boot window
(`core/mcd/mod.rs:496-503`); RV and ADEN gate the cartridge windows; two
drivers on one bus resolve by the driven masks (`core/md/adapter.rs:855-866`).
The cross terms of today's combined wrapper (`core/md/adapter.rs:840-866,
938-962,1000-1008,1033-1069,1085-1104`) are the acceptance list for the signal
set: a term that cannot be written with signals is recorded as a gap, never
solved by naming the other unit.

The drivers nest in a fixed, physical order, which is the order the combined
driver already uses (`core/x32cd/driver.rs:36-112`): the expansion side slices
time across its clock domain, the slot side runs its equality group inside a
slice, and the console window runs inside that with the merged hooks.

### 2.4 Assembly at power-on

```rust
pub struct TowerSpec {
    pub console: ConsoleSpec,            // board, region, TMSS, options
    pub cartridge: CartridgeSpec,
    pub expansion: ExpansionSpec,
    pub ports: [PortSpec; 3],            // 1, 2, EXT
}
pub enum CartridgeSpec {
    Empty,
    Chain(ChainSpec),                    // one cartridge, or a pass-through and its child
    S32x { firmware: S32xFirmware, slot: Option<ChainSpec> },
    PowerBase(PbcMedia),
}
pub enum ExpansionSpec { Empty, MegaCd(MegaCdSpec), SegaPac(SegaPacSpec) }

pub enum SegaTower {
    Md(System<Md>), S32x(System<S32x>), MdCd(System<MdCd>), S32xCd(System<S32xCd>),
}
impl SegaTower {
    /// # Errors
    /// A typed refusal naming the connector and the unit that does not fit.
    pub fn assemble(spec: TowerSpec, instance: NonZeroU64) -> Result<Self, AssembleError>;
}
```

Content classification stops choosing the machine. It proposes a default
spec; the user's attachment choice may override it. One table states which
unit a connector accepts and why not (for example the SVP cartridge on the
32X, refused today as a side effect of an empty IROM argument:
`core/x32/mod.rs:1742,1973`, `core/md/machine.rs:930-941`).

### 2.5 Determinism rules

- D1. Units are visited in structural order: console, slot chain from the
  console outwards, expansion, ports 1, 2, EXT. Never registration order,
  addresses or hash order.
- D2. A tower is one `System<C>` with one cut. A unit in another clock domain
  is scheduled by the tower's driver with exact domain comparison
  ([ADR-0002](0002-timebase-and-scheduling.md) §2.3), as today.
- D3. Each connector type fixes one same-instant order and states it in its
  module header.
- D4. No `dyn`, interior mutability or allocation on a connector's per-cycle
  path.
- D5. Nothing is plugged or unplugged after power-on. Media inside a unit
  (a disc tray) changes through that unit's host events.
- D6. A cable of the multi-machine bench ends on a port connector and
  exchanges values at cuts. It never reaches inside a tower.

### 2.6 Savestate rules

- S1. A unit owns one chunk and serializes identically wherever it is plugged.
- S2. Connector state (crossings in flight, link latches) belongs to the
  attached unit: it exists only when the unit is present.
- S3. Instance paths come from position. `CART` (depth 0) and `CGAM`
  (depth 1) keep their values (`core/md/chips.rs:65`,
  `crates/top-cart/src/xband.rs:677`).
- S4. Machine identity folds, in D1 order, each unit's kind, configuration
  fingerprint and media digest. The same units arranged differently are a
  different machine.
- S5. Refactoring steps keep per-shape legacy layouts and move no digest. One
  announced step applies S1–S4 to every shape at once: bump chunk versions
  and epochs, append to `schemas/md.lock` and its siblings, re-pin the
  witnesses with an old-to-new table. Older files are refused with a typed
  error. The owner accepted this break on 2026-12-22.

### 2.7 Family knowledge leaves the kernel (design item F4)

The second bank exists because a tower with a Mega CD has two scheduling
namespaces, MX with seven local slots and MC with six, and ten session ids
(`core/x32cd/ids.rs:11-13`), while touch and influence masks are eight bits
wide. In this model that is a property of **an active unit in another clock
domain on a connector**.

- The kernel keeps mechanism only: a generic `ObservationBank<N>` and
  `Receipts<N>` for one local namespace, and probe delivery that takes the
  id translation and the time projection as arguments.
- The Mega CD unit owns everything else: all of `x32cd::ids`, the session-id
  assignment (through `Shape::SESSION_IDS`), `DomainId::Cd` and its projection
  onto Mega Drive cuts, reverse rank and Word RAM byte order.
- The bank and its accepted receipts live in a sidecar of the unit, outside
  `Stateful` traversal. The tower lends it to `Execution` at the start of each
  run, the call shape that exists at `core/x32cd/driver.rs:30-32`, and reseeds
  it on recovery passes through the generic pass-begin hook of the kernel
  design (`RunContext`).
- `Composition::cd_observation_clock`, `ensure_cd`, `CdEvents` and the
  `x32cd::ids` import leave `core/exec.rs`. With `NoExpansion` the sidecar is
  `()`.

This agrees with the three-way split proposed in the kernel API design and
chooses its sidecar variant. After S5, the standalone Mega CD may use the same
path, which removes the "combined or not" branches (`core/exec.rs:2669-2703`).
That changes formatted trace witnesses and is optional.

## 3. Alternatives considered

| | A. Type parameter for every slot | B. Closed enum for every slot | C. Registry of hand-written compositions (today) | **Chosen: two levels** |
|---|---|---|---|---|
| Hot path | Best | A branch per connector crossing; the per-composition constants that certify Play windows (`core/md/scheduler.rs:263-275,400`) become run-time tests paid by the plain Mega Drive. Size of the loss unknown | As today | As today, by construction |
| Scheduler copies | One per cartridge kind and shape: against the build budget (`CONTRIBUTING.md:18-32`) | One | Four families | The same four |
| Kernel change | None | `Composition::table` takes no machine (`core/exec.rs:341`); it would have to | None | None beyond F4 |
| Savestate identity | One per type | One chunk family with optional units | One hand-made layout per combination | One chunk per unit (S1–S4) |
| Reuse | High | Highest | Islands only; joints rewritten per combination | High; joints written once |
| Host glue | One per type | One | One per combination | One per shape, behind one enum |

B stays available for the shape axis if a measurement shows its cost on the
plain Mega Drive and on the 32X is below the review threshold. It is not
needed for anything in this ADR.

## 4. Worked examples

**A Mega Drive game with the 32X attached.** The machine can already be
built: `System::<S32x>::load_cartridge` takes any image and selects its board
like the bare console (`core/x32/mod.rs:1809-1826,1973`); the slot is
`Inserted` (`core/x32/mod.rs:1976-1979`); with ADEN clear only the pre-enable
registers cross to the adapter (`core/x32/map.rs:328-330`). What is missing
is above the core: the choice "32X attached" independent of the content
class, the firmware requirement surfaced as an assembly error, and a
cartridge chain in the 32X slot (the constructor passes no pass-through
child). The model supplies these with `CartridgeSpec::S32x { slot }`. The
picture path with the adapter disabled was not traced: UNVERIFIED.

**XBAND with a game cartridge.** It works today as a special case named in
four layers: the `xband_game` field (`crates/top-cart/src/lib.rs:551`), field
9 of `MdScalars` (`core/md/machine.rs:741-748`), `MediaConfig::Native`
(`core/md/machine.rs:655-660`) and methods on `System<Md>`
(`core/md/machine.rs:2462-2477`). The read path already switches on a mapper
latch (`crates/top-cart/src/xband.rs:764-768`), cheats already follow the
unit that owns the ROM (`crates/top-cart/src/lib.rs:693-699`). The model
keeps the mechanism and removes the name: `through` replaces `xband_game`,
saves, cheats and debugger views address a unit by `SlotPath`, and lock-on
with two real cartridges becomes the second user of the same slot.

## 5. Migration

Each step is a small pull request. The first unit to become a part is the
cartridge: it is kernel-free, and one pass-through already exists. Steps 2 to
6 are done in place and move no identity; the relocation into
`top-machine-sega` is the kernel programme's last Sega step.

| Step | Change | Must not move |
|---|---|---|
| 1 | Witnesses first: add combined-machine and PAC rows to the identity suite (none exists for `x32cd` today), frame-hash witnesses for the two examples, and record performance baselines | — |
| 2 | Cartridge chain in `top-cart` (`through`, `SlotPath`); then lock-on as two units | Every existing row |
| 3 | Split `Chips` into board chips, slot contents and A/V staging | Every row; instruction counts |
| 4 | Group `Devices` hooks by connector; port the wrappers one at a time to `Attached`; delete the combined wrapper last | Every row; scheduler symbol count |
| 5 | `S32xUnit`, `MegaCdUnit` own island and link; the machine structs become `Tower` | Every row |
| 6 | One generic driver; four `Composition` impls become one | Every row; instruction counts |
| 7 | F4, with the kernel programme | Every row |
| 8 | `TowerSpec`, `SegaTower::assemble`, the compatibility table; host selection by spec | Existing rows; new rows for new assemblies |
| 9 | Identity unification (S5) | Announced break |

Performance is proved without a sampling profiler, in this order: equal
verification digests; user-mode instruction counts against the recorded
baselines (`tools/md-bench-gate.py`, `tools/sh2-pair-bench.py`, the
`x32-bench` binary of `tools/top-bench`, `tools/x32-play-price.py`); and a
symbol diff of the release binary (`nm -S --size-sort --demangle`) for the
number of scheduler specialisations and for connector accessors that failed
to inline. Review threshold: a repeatable rise above 1% in instructions per
field, or any added scheduler specialisation.

## 6. Consequences and risks

- Adding a passive unit is one enum variant and its module. Adding a legal
  combination of active units is a `Shape` implementation.
- If the generic driver of step 6 cannot express the three loops, the four
  compositions remain as thin hand-listed assemblies over the shared units
  and merge. Steps 2 to 5 keep their value.
- The combined wrapper's cross terms may need signals not yet specified.
  Each is specified in the connector's header before the wrapper is deleted.
- Steps 3 to 6 touch the files the kernel programme relocates last. They are
  serialized with the guardian.
- Other vendors reuse the vocabulary, not this code: a by-value slot with
  `through` (Sufami Turbo, Game Genie-style devices), an active unit behind a
  passive connector (Super Game Boy), a second media connector (PC Engine CD
  and its card), and port connectors for bench cables (Neo Geo Pocket, Game
  Boy and Lynx links). None is designed here.

## 7. Unverified

Compilation of every sketch; the performance of every step; the picture path
of a Mega Drive game under an idle 32X; cartridge-slot signals not present in
our headers; expansion-port interrupt and reset lines; whether the Power Base
Converter and the SVP cartridge fit the 32X on real hardware.

## 8. Open questions for the owner

1. Attachments as a per-game hardware choice, defaulted from the content?
   Recommended: yes; attaching to a Mega Drive game is opt-in.
2. One savestate break at step 9, before the first public release?
   Recommended: yes.
3. Lock-on from two ROM files as well as from combined dumps? Recommended:
   both.
4. Refuse assemblies that do not fit or work on real hardware, with the
   reason? Recommended: yes; no "what if" mode now.
