<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0041 — Pluggable physical connections for the Mega Drive family

- Status: Accepted
- Date: 2026-12-22
- Deciders: owner, delegated to the architecture guardian, who approved the
  direction and accepted this text after one read-only review
- Inputs: [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0003](0003-state-model.md),
  [ADR-0004](0004-cpu-core-form.md) §8, [ADR-0012](0012-32x-composition-amendments.md),
  [ADR-0017](0017-mega-ld-composition.md), the owner's direction of 2026-12-22
  (physical units, typed connectors, static inside a machine, dynamic at the
  multi-machine bench)
- Number: 0040 is the multi-machine bench ADR (pull request #2046).
- Revision 2 (2026-12-22): the guardian's amendments A1–A7. Run-time
  controller swaps (D5), the const-parameter table and the specialisation
  invariant (§2.3.1), clocked passive units (§2.1), external connectors of a
  unit (D6), the crate name `top-machine-md`, the ordering with the kernel
  programme (§5) and the four decisions (§8).
- Revision 3 (2026-12-22): the seven blocking findings of the read-only
  review (gpt-6.3-astra) and its cheap nits. ROM hooks and `advance_private`
  are merged hooks; `adapter_effect` and the read/write orders join the
  cross-term list; the `CD`, `COMBINED` and `INLINE` parameters are described
  in full; §2.7 separates combined master ids from session ids and adds the
  cross-domain hit filter; Microwire is not a Mega Drive part.

Code references are repository-relative and were read at `67ef0d9d3`.
`core/` abbreviates `crates/top-core/src/`. Nothing here was compiled or run:
every proposed signature and every expected cost is **UNVERIFIED** until its
step lands with the listed checks. Accepted means the direction and the
rules are decided; it does not mean any of this is implemented.

## 0. Decision in brief

1. A Mega Drive machine is a **tower**: one console and the units plugged
   into its connectors. Units are written once and never name each other;
   they meet at a connector type.
2. **Passive units** (they add no bus master to the resource table and no
   clock domain: cartridges, lock-on, XBAND, Power Base Converter, flash
   carts, pads) sit in **closed enums held by value** and are dispatched with
   `match`. A pass-through unit owns its downstream slot by value. A passive
   unit may still have its own oscillator; §2.1 says how it is advanced.
3. **Active units** (they add bus masters or a clock domain: the 32X and the
   Mega CD) are **type parameters of one generic tower assembly**, one
   parameter per console connector, each with exactly two implementors
   ("nothing" and the unit). The four compositions that exist today become the
   four instantiations of that one assembly. No scheduler specialisation is
   added: §2.3.1 lists every const parameter that exists today and where it
   lives, and states the invariant against a recorded number.
4. The units on the cartridge edge and on the expansion edge are **chosen at
   power-on** from a `TowerSpec`. A sealed list of legal shapes and one
   compatibility table decide what may be assembled. Those two edges have no
   hot-plug: a different assembly is a different machine. Controller-port
   accessories stay changeable at run time through the host event that
   exists today.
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
| Controller ports 1, 2 and EXT | Seven data pins and serial mode per port; TH to the VDP `/HL` | Pads, mouse, multitaps, light guns, keyboard; serial devices on EXT | `Socket`, `Attachment`, `PortId`: already a closed enum per port (`crates/top-io/src/lib.rs:19-33,404,425,448`), changed at run time by a host event (D5) |
| 32X A/V cable | One direction: Mega Drive picture, sync and transparency into the 32X mixer; sound through the 32X, which adds PWM | — | `Expansion::Pwm`, `pwm_events`, `md_transparency` (`core/md/chips.rs:398,411-415,466`), `Host::pwm_*` (`core/x32/cooperative.rs:68-69`), scan-out taking `MdOutput` (`core/x32/video/scanout.rs:162,178`) |
| Disc trays | Media | CD set, LaserDisc sides | `DiscSet` (`core/mcd/mod.rs:633-640`) |

## 2. Decision

### 2.1 Two kinds of unit, two mechanisms

A **passive unit** only answers bus cycles and drives lines. It runs inside
its host's scheduling group. An **active unit** adds bus masters to a group or
brings a clock domain, so it changes the resource table, the master count and
the shape of the run loop. The test is mechanical: a unit is active if and
only if it needs a row in `MasterSlot` (`core/exec.rs:297-305`) or its own
`DomainId`. The 32X adds two SH-2s and two DMACs on the Mega
Drive clock tree. The Mega CD adds the sub 68000, CDC DMA and the graphics
master on `DomainId::Cd`, with the drive on `DomainId::Drive`
(`core/md/scheduler.rs:2228-2232`, `core/x32cd/ids.rs:11-14`).

| | Passive connector | Active connector |
|---|---|---|
| Mechanism | Closed enum held by value, `match` | Type parameter of the tower, two implementors |
| Chosen | At power-on, as a value | At power-on, as one of four types behind one enum |
| Cost when absent | One arm of a `match` already paid today | Zero: the empty implementor folds away, as [ADR-0004](0004-cpu-core-form.md) §8 requires |
| New kinds | Add an enum variant | Add an implementor and its shapes, deliberately |

**Clocked passive units.** A cartridge may carry its own processor or
oscillator and still be passive. It is then advanced by catch-up from the
slot: before any sample that can observe it, and at the deadline it reports
through the slot's `next_change`, in Mega Drive reference ticks (the unit
converts its own oscillator). It starts no bus cycle that the kernel
arbitrates. What exists today:

| Unit | In the code | How it is advanced | Master in the table |
|---|---|---|---|
| SVP DSP (Virtua Racing) | `top-svp`, held in the console's chip block (`core/md/chips.rs:446`) | `clock_svp` runs it to its own `next_edge` (`core/md/chips.rs:1188-1229`). Three hooks reach it: `next_change`, which leaves its edge out when deferred and not strict (`core/md/chips.rs:2052-2067`); `advance_private`, which clocks it directly when not strict (`core/md/chips.rs:2110-2115`); and `semantic_deadline` and `change` (`core/md/chips.rs:2117-2123,2160-2164`) | None. Its contention with the 68000 over the cartridge ROM and DRAM is two private arbiters in the board state (`svp_buses`, `core/md/board.rs:1652`; `svp_available`, `core/md/scheduler.rs:757-765`). It also switches the Play ROM slice off (`core/md/scheduler.rs:3585-3587`) |
| XBAND modem | `crates/top-cart/src/xband.rs` | Not advanced: no modem processor, data pump or telephone line is modelled. The modem status is register state (header quirk 12, lines 345-361; U-0601) | None |
| MegaSD controller and PCM | `crates/top-cart/src/megasd.rs:838,911` | Two paths. The PCM cursor is caught up at samples and cuts by `Cartridge::advance_megasd_pcm` (`crates/top-cart/src/lib.rs:754-759`, `core/md/chips.rs:765,1060`). Command completion runs in `Cartridge::advance_to` (`crates/top-cart/src/lib.rs:1759-1774`). Deadline through `next_output_change` (`core/md/chips.rs:1157,2172`) | None |
| Mega EverDrive PRO (32X and 32X CD, emulator-only profile) | `core/x32/pro.rs`, held in the console's chip block (`core/md/chips.rs:444`) | Time enters as the `at` of each access and of `vblank` (`core/x32/pro.rs:772,818,898,922`); no free-running processor | None. Its accelerator boards refuse every table but Fast (`core/x32/pro.rs:683`, `core/x32/mod.rs:545-551`) |
| Serial I²C EEPROM | `crates/top-cart/src/eeprom.rs:295` | `Cartridge::advance_to`, which also advances the XBAND's child cartridge (`crates/top-cart/src/lib.rs:1759-1774`) | None |

In the model these stay passive. The SVP and its two arbiters move from the
console's chip block and board state into the cartridge unit and the slot's
connector state; the arbiters are serialized today as field 26 of the island
scalars (`core/md/board.rs:1690`), so that move belongs to step 9. If a
cartridge unit ever needs cycles the 68000 must arbitrate against through
the kernel table, it is not passive: it becomes a `SlotSide` implementor with
its own shapes, deliberately.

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
// top-machine-md. The console's own slot also takes the converter.
pub enum MdSlot {
    Chain(CartSlot),
    PowerBase(Box<Pbc>),        // owns its Master System slot by value
}

/// What sits in the 32X's own slot. The two emulator-only boards are kinds
/// of slot content, not `Cartridge` variants (§2.3.1).
pub enum S32xSlot {
    Chain(CartSlot),
    PagedRam(Box<PcbRamCart>),
    Flash(Box<pro::Cart>),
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
    /// Lent to one MD window. `PLAY` is the execution split of that window;
    /// `V` is the unit's own variant, chosen once per driver entry.
    type Window<'a, const PLAY: bool, const V: bool>: SlotHooks where Self: 'a;
    fn chain(&mut self) -> &mut CartSlot;         // the passive chain behind it
    fn signals(&self) -> SlotSignals;             // /CART, ADEN, RV, bootable
}
impl SlotSide for MdSlot { /* no extra master; ignores PLAY and V */ }
impl<const SCI: bool, const GRID: bool, const PEER: bool> SlotSide
    for S32xUnit<SCI, GRID, PEER> { /* XIsland + XLink + S32xSlot; V = flash cart */ }

/// A unit on the expansion edge that may bring a clock domain.
pub trait ExpansionSide: Stateful {
    type Port<'a, const PLAY: bool, const V: bool>: ExpansionHooks where Self: 'a;
    fn signals(&self) -> ExpansionSignals;        // DISK, boot window base
}
impl ExpansionSide for NoExpansion {}
impl ExpansionSide for MegaCdUnit { /* CdIsland + CdLink + CdConfig; V = Sega PAC */ }

pub struct TowerOf<S, E>(core::marker::PhantomData<(S, E)>);
pub type Md     = TowerOf<MdSlot, NoExpansion>;
pub type S32x   = TowerOf<S32xUnit, NoExpansion>;
pub type MdCd   = TowerOf<MdSlot, MegaCdUnit>;
pub type S32xCd = TowerOf<S32xUnit, MegaCdUnit>;

/// Sealed. Carries what cannot be derived from the two sides: the tuned
/// resource tables, admitted execution profiles, session master ids, the
/// epoch, and the shape's driver entry.
pub trait Shape {
    type Tower;                 // Tower<S, E> for the pair that implements it
    fn table(kind: TableKind) -> &'static ResourceTable;
    const SESSION_IDS: &'static [u8];
    /// A value, as today: it depends on the configuration, not only on the
    /// shape.
    fn behaviour_epoch(config: &TowerConfig) -> u32;
    /// The once-per-run dispatch. It names the const arguments (`PLAY`, the
    /// two variants, the scheduler's `PBC`) this shape admits. A combination
    /// not named here is never instantiated.
    fn enter<X: Exec>(
        tower: &mut Self::Tower, exec: &mut Execution<'_, X>, from: u64, target: Time,
    ) -> Result<(), (Time, RunFault)>;
}
impl<S: SlotSide, E: ExpansionSide> Composition for TowerOf<S, E>
where (S, E): Shape { type Machine = Tower<S, E>; /* delegates to the shape */ }
```

The epoch is a value because that is how it is carried today: the plain
console uses 12, or 11/12 under the converter (`core/md/machine.rs:2300,2365`,
`core/md/pbc.rs:136`); the 32X picks 37 to 41 from its configuration and
profile parameters (`core/x32/mod.rs:2047-2057`); the Mega CD and the
combined machine use one constant each (`core/mcd/mod.rs:3432`,
`core/x32cd/mod.rs:1756`). Until step 9 each shape returns exactly these
values.

The 32X unit owns what is plugged into it, where today the child cartridge,
the flash cart and the RAM cartridge all live in the console's chip block
(`core/md/chips.rs:443-445`). `SlotSide::chain` hands the scheduler the
same `CartSlot` in both places, so the certified linear-ROM path of a Mega
Drive read with ADEN clear does not gain a hop.

The Mega CD board variant stays an enum inside the unit (`CdBoard`), with the
Sega PAC as one variant. The LaserActive player is its own hardware crate,
`top-laseractive`, shared with the NEC PAC. Master System hardware inside the
Mega Drive (the converter path) is declared with the `contains` manifest key
of the family crate.

### 2.2.1 Lock-on media

Amendment, guardian decision of 2026-12-23.

1. **A combined dump is split by hash, never by size.** The first 2 MiB must
   have the SHA-1 of the known base chip. If the last 256 KiB have the SHA-1
   of the known patch chip, they are that chip. What lies between is the
   cartridge on top, identified exactly as if it were loaded by itself, with
   its own header, mapper and save. Any other image is not a combined dump
   and stays as it is; a modified base is a plain cartridge. Both hashes are
   rows of `docs/specs/md/board-profiles.csv`, not constants in code.
2. **A missing patch chip is mounted, not refused.** The chip is an optional
   part of the unit's media. Without it the patch window drives nothing
   (U-0761), and the host's diagnostics name the missing chip by SHA-1. The
   common dump is the 2 MiB base alone, and that game never reads the chip:
   to refuse it would refuse the game most people try first. It is incomplete
   media, not a non-physical assembly, so decision 4 of §8 does not apply.
   Whether the chip is present is part of the unit's identity. Accepted forms:
   the base alone, the base with the patch appended, the base and the patch as
   two images.
3. **Nothing splits by itself yet.** The unit, the split function and the
   constructor of the pair exist; a combined dump still boots as one
   cartridge. The host asks for the split at step 8.
4. **The fused board stays until step 9.** `Mapper::LockOn` keeps its
   encoding and a test pins its bytes. No new code builds it.

### 2.3 The one merge

The four hand-written wrappers are replaced by one generic implementation.
`Devices<3>` keeps its name and its place in the scheduler.

```rust
trait BoardHooks { /* the console */ }
trait SlotHooks  { /* the cartridge edge */ }
trait ExpansionHooks { /* the expansion edge */ }

struct Attached<'a, SW, EW> { chips: &'a mut BoardChips, slot: SW, expansion: EW }
impl<SW: SlotHooks, EW: ExpansionHooks> Devices<3> for Attached<'_, SW, EW> { /* once */ }
```

Not every hook has one owner. Reading the trait (`core/md/scheduler.rs:
261-484`) against what each wrapper overrides (`core/md/chips.rs:2007-2761`,
`core/md/adapter.rs:20-100,648-828,884-1112`, `core/mcd/adapter.rs:191-330`)
gives three classes:

| Class | Hooks and constants | Rule in `Attached` |
|---|---|---|
| Console only | `now`, `skip`, `run`, `take_dma`, `put_dma`, `interrupts`, `irq_sources`, `sound_reset`, `stopped`, `observation`, `observe_open_main`, `observe_sound_denial`, `cache_device_deadline`, `fifo_wait`, `extra_route`, `extra_response`, `play_dma_request`; `RECEIVERS`, `OWN_MASTER`, `HAS_CHANGES`, `HOST_RESET_EXTRAS`, `RESET_SOURCE_IS_BOARD_ONLY`, `FOREIGN_STORAGE` | Forwarded to `BoardHooks` |
| One connector only | Slot: `selects_cartridge_save`, `snoop_main_write`, `adapter_effect`, `md_wait`, `advance_tail`, `pbc_peek`, `pbc_strobe`, `pbc_media`, `pbc_pause`; `SNOOPS_MAIN_WRITES`, `DEFER_TAIL`. Expansion: `play_word_ram_ready`, `play_word_ram_access`; `HAS_CD_WORD_RAM` | Forwarded to that group. `adapter_effect` takes the slot's own content tag, which the plain 32X wrapper fixes to `Inserted` and the combined one passes as is (item 11 below) |
| Merged | `linear_rom`, `play_rom`, `inline_cart`, `local_decode`, `advance_private`, `route`, `sample`, `apply`, `response`, `crossing_route`, `crossing_posted`, `post_adapter`, `post_adapter_at`, `window_end`, `next_change` (and its bench twin), `semantic_deadline`, `change`, `advance`, `before_samples`, `host_reset`, `system_reset_level`, `host_input`, `play_closed_cycle`; `LIVE_CROSSINGS`, `PLAY_CENSUS` | Every group has its half; `Attached` combines them by one stated rule: decode in physical order (slot, then expansion, then console); the answering group samples and applies; deadlines take the minimum; settlement hooks run in D1 order; a crossing belongs to the first edge that selects it. The four ROM hooks are merged because the expansion edge can supply the linear ROM of a Play window: the CD port hands out the BIOS as shared bytes with a mask and as a borrowed view (`core/mcd/adapter.rs:46-54,212-250`), and the wrappers choose between that and the cartridge (`core/md/adapter.rs:938-963`). A signal alone cannot carry that, so each edge offers its candidate and `Attached` selects by the boot signal and the slot content. `advance_private` is merged because the chip block's implementation clocks the SVP, which becomes part of the cartridge unit (§2.1) |

`storage_backdoor` is test-only. `MdExt` adds `post_crossing` and `reset_pin`
(`core/md/mod.rs:272-279`), which stay with the console. One behaviour must
be kept exactly: the forwarding macro of the add-on wrappers does not forward
`irq_sources`, `observe_open_main` and `observe_sound_denial`
(`core/md/adapter.rs:20-89`), so with a unit attached these three use the
trait defaults today; and `sound_reset` consults the converter
(`core/md/chips.rs:2715-2721`). This classification is from reading, not
from a compiled split; step 4 commits it as a table next to the trait, and a
hook that fits no class is a finding against this ADR.

Units never read each other. What one unit must know about another crosses
as a **signal on the connector**: cartridge presence selects the CD boot
window (`core/mcd/mod.rs:496-503`); RV and ADEN gate the cartridge windows;
two drivers on one bus resolve by the driven masks
(`core/md/adapter.rs:855-866`).

The acceptance list for the connector contract (signals, plus the ROM
candidates above) is every place where today's combined wrapper differs from "32X wrapper plus CD wrapper" (`core/md/adapter.rs:
832-1112`):

1. `selects_cd`, `pro_floats` (840-853): a mounted flash cart that is not
   bootable floats the CD window.
2. `pro_contention` (855-866): a bootable flash cart with ADEN and RV set
   drives the bus together with the CD answer.
3. `pcb_offset`, `pcb_catch_up`, `system_reset_level` (868-880, 901-906):
   the RAM cartridge answers in the CD boot window, and the SH-2 side is
   caught up before a write or a reset becomes visible.
4. `HAS_CD_WORD_RAM = PLAY && !PRO` (887, comment 914-915): the flash cart
   switches the Word RAM shortcut off, because the shortcut skips the write
   strobe the cartridge must see.
5. `play_closed_cycle`, `local_decode`, `play_rom`, `linear_rom`,
   `inline_cart` (921-963): which unit supplies the linear ROM of a Play
   window (the cartridge when one is inserted, otherwise the disc BIOS).
6. `route` (972-1010): flash-cart route first; the boot base seen by the
   flash cart; one `expansion_select` fed by both edges; a CD select floats
   when a cartridge is inserted.
7. `crossing_route`, `post_adapter_at`, `crossing_posted` (1011-1023):
   first edge that selects the cycle.
8. `sample`, `apply` (1024-1106): two different orders. A **read** checks
   the floating flash-cart window first, then the CD crossing, then the disc
   BIOS (both with flash-cart contention), and only then the flash cart's
   own sample, the RAM cartridge and the 32X window. A **write** offers the
   flash cart first (`pro_apply`), then the CD crossing, the BIOS, the RAM
   cartridge and the 32X window. RAM-cartridge writes and writes to
   `$A15100`/`$A15106` catch the SH-2 side up first.
9. `advance` (1107-1111): PWM is staged late in the combined machine, until
   the 32X tail arrives.
10. What the combined wrapper leaves out: it takes `response`, `next_change`,
    `semantic_deadline` and `change` from the 32X side only
    (`forward_adapter!`, 648-695) where the CD wrapper has its own
    (`core/mcd/adapter.rs:304-321`); it never sets `DEFER_TAIL`, which the
    32X wrapper sets to `!DIRECT` (747); and it never wraps the profile hooks
    for LaserDisc line zero, which the CD wrapper does under `PAC`
    (`core/mcd/adapter.rs:196-202,315-329`).

11. `adapter_effect` (964-970 against 723-731): the plain 32X wrapper
    reports with the slot fixed to `Inserted`; the combined wrapper passes
    the real slot content, which decides whether an RV hole can be reported
    (205-230).
12. Smaller differences of the same kind: `md_wait` is unconditional in the
    combined wrapper and guarded by `DIRECT` in the 32X one (740-744, 907-909);
    `play_dma_request` gains the `PLAY` guard of the CD side (910-912);
    `play_word_ram_ready` drops that guard and relies on item 4 (913-917);
    the combined wrapper overrides `post_adapter_at` and inherits the
    default `post_adapter` and `advance_tail`; its `system_reset_level`
    covers both the flash cart and the RAM cartridge through `ram_board()`
    (901-906, `core/x32/map.rs:240-243`).

A term that cannot be written with signals is recorded as a gap, never
solved by naming the other unit. The list is a floor: step 4d commits a
hook-by-hook comparison before the combined wrapper is deleted.

The drivers nest in a fixed, physical order, which is the order the combined
driver already uses (`core/x32cd/driver.rs:36-112`): the expansion side slices
time across its clock domain, the slot side runs its equality group inside a
slice, and the console window runs inside that with the merged hooks. The
nest is generic; the entry that chooses the execution split and the unit
variants is `Shape::enter`, one small function per shape.

### 2.3.1 Const parameters, execution splits and the specialisation invariant

Every const parameter and execution-profile split in the four wrappers, the
four compositions and the three drivers, read at `67ef0d9d3`:

| Today | Selects | Chosen today | In the model |
|---|---|---|---|
| `Devices<N>`, `MdIsland<N>`, `Runtime<_, _, N, _>` (`core/md/scheduler.rs:261,2179`) | Masters of the MD group: 68000, Z80 and, with `N = 3`, the VDP DMA | Type; every tower machine uses 3 (`core/md/machine.rs:225-229`) | Unchanged |
| `Runtime<_, _, _, PBC>` (`core/md/scheduler.rs:2179`) | The converter's response set; also switches the Play slice off (`3577-3587`) | Value `board.pbc`, once per run (`core/md/mod.rs:242-252`) | Scheduler parameter, named by the `Md` shape's entry from `MdSlot::PowerBase`. No other shape names `true` |
| `run_window<LOOKAHEAD>` (`core/md/scheduler.rs:3577`) | Whether the Play slice may be tried | Call sites: `true` for the plain console (`3547-3549`), `false` for the 32X fixture board (`core/md/machine.rs:1722-1725`), equal to `DIRECT`/`PLAY` in the three add-on wrappers (`core/md/machine.rs:1684`, `core/mcd/adapter.rs:345`, `core/md/adapter.rs:1139`) | Equal to `PLAY`; named by the shape's entry |
| `AdapterWindow<DIRECT>`, `Devices32x<DIRECT, _>` (`core/md/adapter.rs:103,119`) | Cooperative Play window, which owns the SH-2 catch-up, against the serial window | Read from `cooperative.active` on every entry (`core/x32/driver.rs:573-599`). That flag is established once, at cold power, from the configuration and `!exec.table.global` (`core/x32/driver.rs:567-571`); eligibility also depends on the profile parameters, the firmware boot and strictness (`core/x32/mod.rs:2007-2010`) | `PLAY` of `S32xUnit::Window` |
| `CdPort<PLAY>`, `DevicesCd<PLAY, _>`, `Devices32xCd<PLAY, _>` (`core/mcd/adapter.rs:18,183`, `core/md/adapter.rs:832`) | Play census, Word RAM shortcut and linear ROM against the serial window | Standalone: the execution type and `config.strict` (`core/mcd/mod.rs:1679-1699`). Combined: `config.profile` (`core/x32cd/driver.rs:37`) | `PLAY` of `MegaCdUnit::Port`. One MD window has one `PLAY` for both edges, as the combined wrapper already requires |
| `Devices32x<_, PRO>`, `Devices32xCd<_, PRO>`, `run_cooperative<_, PRO>`, `old_reset_tail<PRO>`, `cooperative_tail<PRO>` | Flash cart in the 32X slot: snoops main writes, no linear ROM, no closed-cycle slice | `match` on the slot tag, once per run (`core/x32/driver.rs:571-599`, `core/x32cd/driver.rs:15-20`) | `V` of `S32xUnit::Window`: `S32xSlot::Flash` |
| `Devices32xCd.slot: CartridgeSlot` (`core/md/adapter.rs:836`) | Inserted, RAM cartridge or flash cart, for route, sample and apply | Value, tested per access today | Value inside the 32X window, as today |
| `Host::CARTRIDGE_SLOT`, `DiscSlot<_, SLOT>` (`core/x32/cooperative.rs:60,72-78`) | What the SH-2 side sees in its slot: an inserted cartridge (the default), empty, RAM cartridge, flash cart | `match`, once per catch-up (`core/x32/cooperative.rs:402-408`) | Unchanged, inside `S32xUnit` |
| `DevicesCd<_, PAC>` and the `PAC` parameter of the CD driver functions | Sega PAC board: LaserDisc line-zero hooks around board samples, PAC sub-CPU addressing, PAC drive clock | `match config.board`, once per run (`core/mcd/mod.rs:1667-1677`) | `V` of `MegaCdUnit::Port` and of the unit's own driver functions |
| `S32xProfile<SCI_LINK, GRID, PEER>` (`core/x32/mod.rs:443`) | SCI cross-connection, receiver contract or legacy identity, serial peer contract: tables, `SINGLE_STEP`, epoch (`471-507`, `2047-2057`) | Type of the composition, chosen by the host | Parameters of `S32xUnit`; they reach the tables through `Shape` |
| `Serial<GRID, PEER, SPLIT, PRO>` (`core/x32/driver.rs:1265-1283`) | `SPLIT`: split cartridge read for a RAM cartridge or flash cart (`1872-1883`); `PRO` as above | Same `match` as `PRO` | Unchanged; parameters of the slot side's driver, not of the scheduler |
| `run_adapter<CD>`, `deliver_inputs<CD>`, `deliver_board::<CD>` (`core/x32/driver.rs:1366-1377,2693`, `core/x32/input.rs:601-613`) | "The serial 32X driver runs under a CD slice." It lends the CD port to the MD window (`3174-3183`) and also gates serial initialization (`2705`), input delivery with the receiver reset and DREQ handling, eligibility for private owner windows and empty prefixes (`2756-2770`), the SH interrupt reset (`3379`) and the reconciliation of open grants (`3404`) | Call sites (`core/x32/driver.rs:579-599`, `core/x32cd/driver.rs:110`) | Not a free flag any more: an associated constant of the expansion side (`E::SLICES_TIME`). Every behaviour listed is kept under that constant; none is dropped with the parameter |
| `advance_slices<PAC, COMBINED>` (`core/mcd/play.rs:781`) | `COMBINED`: after forced sub-CPU execution the slice bounds are recomputed, without promoting inline grants or discarding receipts (`815-828`). The slot driver itself arrives as the closure | Call site (`core/x32cd/driver.rs:38`) | An associated constant of the slot side (`S::ADDS_MASTERS`); the recomputation is kept under it |
| `CdPlayView::grant<INLINE>` (`core/mcd/mod.rs:1320`) | Whether a grant must account for an occupied graphics engine: `true` on the inline path, `false` on the posted path. Both exist in Play, so it is independent of `PLAY` | Call sites inside the CD driver (`core/mcd/play.rs:184-206,846-847`) | Unchanged, inside `MegaCdUnit`. It adds no scheduler combination |
| `SubPlayBus<PAC, LOOKAHEAD, _>` (`core/mcd/play.rs:1722`) | The sub-CPU's Play bus; `LOOKAHEAD` is speculative execution of private program-RAM reads, selected only with `PAC = false` | Inside the CD driver | Unchanged, inside `MegaCdUnit` |
| Repeated sites of the parameters above: `OwnerTargets<GRID, PRO>`, `rephase_serial<GRID>`, `advance_slot<SPLIT, PRO>`, `SubPeripherals<PAC>`; `PRO` also specialises PCM mixing and vertical-blank delivery in the chip block (`core/md/chips.rs:709-725,1476-1482`); the combined serial driver fixes `GRID = true`, `PEER = false` (`core/x32cd/driver.rs:97`) | No new axis | — | Unchanged |
| Execution type `X` and its constants `OBSERVED`, `STEPPED`, `COUNTED`, `MEASURE`, `STRUCTURAL` (`core/exec.rs:487`); `exec.exact()`, `exec.audit()` | Play or serial driver; observation paths. Exact execution also refuses the SVP clock-multiplier hack and the fast cartridge ROM hack (`core/md/mod.rs:230-240`, `core/x32/mod.rs:557-568`) | `Composition::admits` and the driver entries (`core/x32/mod.rs:545-551`, `core/mcd/mod.rs:1679-1699`, `core/x32cd/mod.rs:1092-1105`, `core/md/scheduler.rs:3577-3587`) | Unchanged; `Shape::enter` and the shape's `admits` |
| Wrapper constants derived from the above: `PLAY_CENSUS`, `HAS_CD_WORD_RAM`, `SNOOPS_MAIN_WRITES`, `DEFER_TAIL`, `LIVE_CROSSINGS` | Scheduler fast paths | Per wrapper | Computed in the one `Attached` implementation from the two groups' constants. Two are cross terms (items 4 and 10 of §2.3) |

**Flash cart and RAM cartridge without a per-access branch.** Neither is a
`CartSlot` variant. The 32X slot's content is its own closed enum,
`S32xSlot`, and its kind enters the scheduler as it does today: the flash
cart as the type-level `V`, selected by one `match` per driver entry; the RAM
cartridge as the slot tag the combined wrapper already tests per access. No
branch is added to a path that has none today. The MegaSD on the console's
own slot is an ordinary `top-cart` board and stays inside `Cartridge`.

**Sega PAC with a 32X.** The combined machine fixes `PAC = false` today
(`core/x32cd/driver.rs:38,90`). The `S32xCd` shape's entry names only that
value, and the compatibility table refuses the pair. Whether a 32X fits a
LaserActive PAC is UNVERIFIED. Admitting it later is four more scheduler
copies and a deliberate decision.

**Invariant I-1.** By reading, the tower's non-test code names fifteen
combinations of `Devices` implementor, `LOOKAHEAD` and `PBC`:

| Wrapper today | Combinations | In the model |
|---|---|---|
| `Chips` | 3: `(LOOKAHEAD, PBC)` = `(true, false)`, `(true, true)`, `(false, false)` | `Attached<MdSlot::Window, NoExpansion::Port>` with the same three |
| `Devices32x<DIRECT, PRO>` | 4, `LOOKAHEAD = DIRECT` | `Attached<S32xUnit::Window<PLAY, V>, NoExpansion::Port>`, 4 |
| `DevicesCd<PLAY, PAC>` | 4, `LOOKAHEAD = PLAY` | `Attached<MdSlot::Window, MegaCdUnit::Port<PLAY, V>>`, 4 |
| `Devices32xCd<PLAY, PRO>` | 4, `LOOKAHEAD = PLAY` | `Attached<S32xUnit::Window<PLAY, V>, MegaCdUnit::Port<PLAY, false>>`, 4 |

The third `Chips` combination is named by non-test code but reached only
with `fixture_endpoints`, which only tests enable at this commit
(`core/x32/driver.rs:566`, `core/x32/mod.rs:2019`). The benchmark
compositions of `md-bench` use two more implementors, `DormantMaster` and
`()` (`core/md/benchmark.rs:60-81,109-143`); they are outside the fifteen
and stay inside the binary baseline.

Each is compiled once per execution type that reaches it, and that product is
what the build budget counts (`CONTRIBUTING.md:18-32`). The fifteen were
verified in the release `topemu` binary at `3984fb9b9`: its scheduler-loop
symbols name exactly these combinations (`invariant_i1` in
`tools/md-tower-baseline.json`). Step 1 records the measured number, N0: the
count of distinct scheduler-loop symbols in the release binaries (`top-app
--bin topemu`, `md-bench`, `x32-bench`), with the exact `nm` pattern stored
next to the number in a baseline file beside `tools/md-bench-baseline.json`.
The invariant, checked on every step that touches the scheduler, a wrapper or
a driver: **for each recorded binary the count stays at or below N0, and the
set of wrapper combinations stays the fifteen above.** A step that needs a
sixteenth stops and comes back to this ADR.

The pattern is the one `tools/md-tower-specialisations.sh` applies. It reads
the text symbols of `nm -C BINARY` whose name starts with
`<top_core::md::scheduler::Runtime<` and takes the argument list of that type
(wrapper, execution type, master count, and `PBC` when it is `true`):

```sh
nm -C BINARY | sed -n 's/^[0-9a-f]* *[tTwW] \(<top_core::md::scheduler::Runtime<.*\)$/\1/p'
```

N is the number of distinct argument lists, over every method of the type and
not only `run_window`, because the optimizer can inline the loop into its
caller. `LOOKAHEAD` belongs to `run_window` and not to the type, so N does not
separate it; the script prints the surviving `run_window` symbols on their own
line. N0 is recorded in `tools/md-tower-baseline.json`.

### 2.4 Assembly at power-on

```rust
pub struct TowerSpec {
    pub console: ConsoleSpec,            // board, region, TMSS, options
    pub cartridge: CartridgeSpec,
    pub expansion: ExpansionSpec,
    pub ports: [PortSpec; 3],            // 1, 2, EXT: the state at power-on only
}
pub enum CartridgeSpec {
    Empty,
    Chain(ChainSpec),                    // one cartridge, or a pass-through and its child
    S32x { firmware: S32xFirmware, slot: S32xSlotSpec },   // chain, RAM cartridge, flash cart or empty
    PowerBase(PbcMedia),
}
pub enum ExpansionSpec { Empty, MegaCd(MegaCdSpec), SegaPac(SegaPacSpec) }

pub enum MdTower {
    Md(System<Md>), S32x(System<S32x>), MdCd(System<MdCd>), S32xCd(System<S32xCd>),
}
impl MdTower {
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
- D5. Nothing is plugged into or pulled from the cartridge edge or the
  expansion edge after power-on, at any depth of the chain. Two things stay
  changeable at run time, through admitted host events at an event time:
  media inside a unit (a disc tray), and **controller-port accessories**
  (ports 1, 2 and EXT). The second is the standing owner rule that a
  controller swap never needs a restart, and it is what the code does:
  `System<Md>::submit_input` takes `Event::Attach(Attachment)` for a port at
  a Mega Drive time (`core/md/machine.rs:2419-2438`,
  `crates/top-io/src/lib.rs:467-472`); `queue_input` admits it as a host
  change, refusing an accessory the port does not support and any attach
  under the converter (`core/md/machine.rs:1457-1485`); the scheduler
  delivers it through `host_input` to the I/O chip
  (`core/md/chips.rs:2723-2734,588`). Power-on itself uses the same event
  (`core/md/chips.rs:559-564`). `TowerSpec.ports` is therefore the state at
  power-on only, and a savestate carries the current attachments in the I/O
  chip's state, not in the spec.
- D6. A cable of the multi-machine bench ends on an **external connector of
  a unit** and exchanges values at cuts. It never reaches inside a tower.
  External connectors are the console's ports 1, 2 and EXT and any connector
  a plugged unit exposes to the outside, such as the telephone jack on the
  XBAND cartridge (not modelled today: §2.1). A connector is named by the
  unit's position and a connector id:

  ```rust
  pub enum UnitPath { Console, Slot(SlotPath), Expansion }
  pub struct ConnectorPath { pub unit: UnitPath, pub connector: ConnectorId }
  ```

  `ConnectorId` is a small number whose meaning the unit kind defines (for
  the console it is `PortId`). The path is stable for the life of the
  machine because of D5.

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
  `Receipts<N>` for one local namespace, and delivery that takes two things
  from the unit as arguments: the id translation and the domain comparison.
- There are **two** id mappings and they stay separate. A local slot maps to
  a combined master id (`MX_IDS`, `MC_IDS`, `core/x32cd/ids.rs:11-12,39-46`);
  events, reservations, applications, probes and the PC-register filter all
  use combined ids. A combined id maps to a session source by a different
  table (`SESSION_IDS`, `core/x32cd/ids.rs:13`): CD-local slot 3 is combined
  id 7, whose session source is 8. Passing session ids where combined ids
  are used today would change observable behaviour, so the unit hands the
  kernel the first mapping and keeps the second.
- The Mega CD unit owns everything else: all of `x32cd::ids`, both mappings
  (the session one through `Shape::SESSION_IDS`), `DomainId::Cd` and its
  comparison against Mega Drive cuts, reverse rank and Word RAM byte order.
- The bank and its accepted receipts live in a sidecar of the unit, outside
  `Stateful` traversal. The tower lends it to `Execution` at the start of each
  run, the call shape that exists at `core/x32cd/driver.rs:30-32`, and reseeds
  it on recovery passes through the generic pass-begin hook of the kernel
  design (`RunContext`).
- `Composition::cd_observation_clock`, `ensure_cd`, `CdEvents` and the
  `x32cd::ids` import leave `core/exec.rs`. With `NoExpansion` the sidecar is
  `()`.

For the kernel thread, the functions of `core/exec.rs` this touches, as
read at `67ef0d9d3` (it is being edited by #2030 and #2039, so line numbers
will move):

| Function | Takes from the family today | Becomes |
|---|---|---|
| `Execution::install_cd`, `ensure_cd` (1779-1791), `CdObservations::new` (2641-2656) | `ids::tables(kind).1`, the CD timebase, reverse rank | The unit constructs the generic bank with its own table and lends it |
| `Execution::seed_cd`, `seed_cd_for::<C>` (1793-1806) | `C::cd_observation_clock` | The pass-begin hook; the unit reseeds its sidecar |
| `combined_boundary_horizon`, `cd_wants_pc_registers`, `cd_boundary_horizon` (1812-1840) | "A CD bank is present" | Methods of the generic bank |
| `Execution::cd_events` (1808), `CdEvents::{observed, event, grant, count, device_beat, combined}` (2661-2705) | `LocalMaster`, `CD_SLOTS` (three: the CD-local slots beyond the shared Mega Drive ones), `ids::cd_reservation` | Generic receipts; the unit passes the slot-to-combined-id translation |
| `CdEvents::{word_write, apply}` (2707-2746) | `ids::cd_application` and the Word RAM byte order | The unit translates before it reports |
| `CdEvents::{committed, interrupt_at, probe}` (from 2755) | `LocalMaster::Mc(slot).cd_index()`, `ids::cd_probe` with a combined id | Probe delivery takes the slot-to-combined-id translation from the unit. `pc_registers` (2747-2753) takes nothing from `ids` |
| `Execution::collect_hit` (2508-2516) | The cross-domain hit filter: a hit is compared with the domain-qualified entry cut through `cd.timebase.cmp`, and the debugger seeds that cut (`core/x32cd/debugger.rs:512-518`) | The generic bank carries the entry cut and a comparison the unit supplies |
| The arming guard in `collect_hit` (2528) | "No CD bank is present" | A separate use: a query on the generic bank |
| `BoundaryHistory::{new, retain_exact}`, receipt invalidation, the initial and recovery `seed_cd_for` calls (2875-2928, 2987-2991, 3066, 3133, 3162, 3213-3217) | `cd.history`; `retain_exact` filters both banks by domain comparison and keeps equal-cut handler boundaries | Fields and methods of the generic bank, with the same comparison |

The rows from 2875 on were reported by the review and spot-checked, not read
in full for this ADR. The tests that pin this behaviour start at
`core/exec.rs:3698` and `3775`.

This agrees with the three-way split proposed in the kernel API design and
chooses its sidecar variant. After S5, the standalone Mega CD may use the same
path, which removes the "combined or not" branches (`core/exec.rs:2669-2703`).
That changes formatted trace witnesses and is optional.

**Note, 2026-12-24 (#3541).** The receipts part of this section exists as a
public door of the kernel; the rest does not.

- A composition declares `Composition::SECOND_DOMAIN` and
  `Composition::joint_order`. `JointReceipts` carries the announcements and the
  interrupt acceptances of both domains from one stoppable run to the next. The
  loops of the Mega CD and the 32X CD use it.
- The live probes of the second domain stay private until step 7:
  `cd_observation_clock`, `install_cd`, `CdEvents`, the translation of slots to
  combined ids and the cross-domain hit filter.
- A composition has at most one second reference domain. A family with more
  independent oscillators puts them on one common grid (ruling on #3063).

## 3. Alternatives considered

| | A. Type parameter for every slot | B. Closed enum for every slot | C. Registry of hand-written compositions (today) | **Chosen: two levels** |
|---|---|---|---|---|
| Hot path | Best | A branch per connector crossing; the per-composition constants that certify Play windows (`core/md/scheduler.rs:263-275,400`) become run-time tests paid by the plain Mega Drive. Size of the loss unknown | As today | As today, by construction |
| Scheduler copies | One per cartridge kind and shape: against the build budget (`CONTRIBUTING.md:18-32`) | One | Fifteen wrapper combinations in four families (§2.3.1) | The same fifteen (invariant I-1) |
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
6 are done in place and move no identity.

| Step | Change | Must not move |
|---|---|---|
| 1 | Witnesses first: add combined-machine and PAC rows to the identity suite (none exists for `x32cd` today), frame-hash witnesses for the two examples, record performance baselines, and record N0 of invariant I-1 as a number | — |
| 2 | Cartridge chain in `top-cart` (`through`, `SlotPath`); then lock-on as two units | Every existing row |
| 3 | Split `Chips` into board chips, slot contents and A/V staging | Every row; instruction counts |
| 4 | Group `Devices` hooks by class (§2.3); port the wrappers one at a time to `Attached`; delete the combined wrapper last | Every row; I-1 |
| 5 | `S32xUnit`, `MegaCdUnit` own island and link; the machine structs become `Tower` | Every row |
| 6 | One generic driver nest and four `Shape` entries; four `Composition` impls become one | Every row; instruction counts; I-1 |
| 6b | The host-facing inherent `impl System<...>` blocks become extension traits | Every row |
| 7 | F4, with the kernel thread | Every row |
| R | Relocation into `top-machine-md` | Every row |
| 8 | `TowerSpec`, `MdTower::assemble`, the compatibility table; host selection by spec | Existing rows; new rows for new assemblies |
| 9 | Identity unification (S5) | Announced break |

Ordering with the kernel programme (the guardian's call):

- **Step 1** starts once this ADR is merged, in a separate implementation
  thread the guardian launches.
- **Step 2** starts after the Mega Drive phase 1 pull request (#2041) is on
  main.
- **Steps 3 to 6** start only when all of these hold: the Sega phase 1 pull
  requests are on main (#2041, #2036, #2031, #2028, the `top-laseractive`
  pull request and `top-disc` #2035); the end-of-wave general check is green
  on main; and no other thread has an open pull request in
  `core/{md,x32,mcd,x32cd}`. They run in **one thread, one pull request at a
  time**, and that thread owns those four directories while it runs.
- **Ownership conversion is folded in.** The tower's conversion to the
  public kernel interface (kernel design section C, pull request 7 of the
  kernel programme) does not run before these steps. Steps 3 to 5 keep
  today's kernel access. The generic driver of step 6 is written directly on
  the public interface (`MachineOwner` with an unnameable key,
  `MachineAccess`, and the pass primitives or `run_stoppable` of
  `crates/top-core/src/run.rs`, as the kernel programme lands them), so the
  driver is converted once and not four times.
- **As built (2026-12-24)**: step 6 kept the four `Shape::enter` functions.
  They are thin assemblies over the shared units and merge, the outcome §6
  allows for; one generic nest was not forced on the three loops. The
  ownership conversion came after step 6, in its own pull request. The
  stoppable runs of the Mega CD and the 32X CD, and their probe of the
  secondary 68000, use the joint receipts of #3541 and otherwise keep kernel
  access. The live probe of the second domain comes with step 7 (#3690).
- **After step 6**: 6b, then step 7 with the kernel thread, then the
  relocation into `top-machine-md`, then steps 8 and 9.
- **Bench first.** Where step 8 and the split-screen bench (ADR-0040) touch
  the same `top-session` or `top-runtime` code, the bench merges first: the
  owner's order is bench before pluggable connections.

Performance is proved without a sampling profiler, in this order: equal
verification digests; user-mode instruction counts against the recorded
baselines (`tools/md-bench-gate.py`, `tools/sh2-pair-bench.py`, the
`x32-bench` binary of `tools/top-bench`, `tools/x32-play-price.py`); and a
symbol diff of the release binary (`nm -S --size-sort --demangle`) for the
number of scheduler specialisations (invariant I-1) and for connector
accessors that failed to inline. Review threshold: a repeatable rise above 1%
in instructions per field, or a count above N0.

## 6. Consequences and risks

- Adding a passive unit is one enum variant and its module. Adding a legal
  combination of active units is a `Shape` implementation.
- If the generic driver nest of step 6 cannot express the three loops, the
  four shape entries grow into thin hand-listed assemblies over the shared
  units and merge. Steps 2 to 5 keep their value.
- The combined wrapper's cross terms may need signals not yet specified.
  Each is specified in the connector's header before the wrapper is deleted.
- Steps 3 to 6 touch the files the kernel programme relocates last. §5
  fixes the order and gives one thread ownership of those directories.
- Other vendors reuse the vocabulary, not this code: a by-value slot with
  `through` (Sufami Turbo, Game Genie-style devices), an active unit behind a
  passive connector (Super Game Boy), a second media connector (PC Engine CD
  and its card), and port connectors for bench cables (Neo Geo Pocket, Game
  Boy and Lynx links). None is designed here.

## 7. Unverified

Compilation of every sketch; the performance of every step; the picture path
of a Mega Drive game under an idle 32X; cartridge-slot signals not present in
our headers; expansion-port interrupt and reset lines; whether the Power Base
Converter and the SVP cartridge fit the 32X on real hardware; whether a 32X
fits a LaserActive PAC; the completeness of the kernel inventory of §2.7
beyond what one review read; the three-class split of the hooks against a
compiled split; the kernel interface names of §5, which were not on main at
`67ef0d9d3`.

## 8. Decisions taken (the owner may override)

Taken on 2026-12-22 by the architecture guardian under the owner's standing
delegation.

1. Attachments are a per-game hardware choice, defaulted from the content.
   Attaching a 32X or a Mega CD to a Mega Drive game is opt-in.
2. One savestate break, at step 9. The owner said on 2026-12-22 that
   savestate breaks are not a problem.
3. Lock-on works from two ROM files and from a combined dump.
4. An assembly that does not fit or does not work on real hardware is
   refused, with the reason. There is no "what if" mode.
