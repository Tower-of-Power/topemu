<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0026 — 3DO as a native family

- Status: Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below. The Play profile keeps its own status in its section.
  [ADR-0076](0076-execution-profiles-and-downgrade.md) amends the Play classification, default and claims.
- Date: 2026-12-20
- Decider: project owner or delegated orchestrator, after review
- Amended in place on 2026-12-23 — "Open firmware": the project ROM loads media
  without a signature check, as part of the machine identity (#905).
- Inputs: [A-3DO #451], [M-3DO plan] D1–D13, [board], [ARM60],
  [MADAM], [CLIO], [DSPP], [drive], [OperaFS], [PBUS] and [firmware].

## Context

A 3DO must boot its own BIOS with an empty drive, play a Red Book disc through
its digital audio path and let authenticated game media hand off to Portfolio.
The retail boards combine a big-endian ARM60 with separately timed bus, raster
and audio hardware. The guest can observe progress while those devices work.
A playable picture or an intact audio block alone cannot establish equivalence
at an intervening CPU access or debugger cut.

Use the merged Phase 1 headers as the implementation evidence. D1 pins Opera
libretro at `ad9d717a44076282f059830ddf52f716bbd844d2` and uses MAME, FreeDO/4DO
and black-box Phoenix as comparisons. For CEL and DSPP timing, prefer period
documentation and hardware measurements where Opera simplifies. Record the
revision, board, normalized firmware and media digests, seed and effective
options in reference traces. Use stock settings and disable historical per-game
switches on revisions that have them. The headers retain evidence and confidence
by claim. The tie order below is a project rule for repeatable simulation.
[Clean-room policy], [M-3DO plan].

## Decision

### Family and device ownership

Construct `System<Tdo>` with a static `Composition` in `top-machine-tdo`. Run
the selected native big-endian firmware from the reset vectors. The board owns
reset overlays, physical storage, configuration and pin wiring. Chip crates
depend only on `FOUNDATION` as defined in [architecture lint]. Each chip
interface accepts bounded memory, request/receipt and pin views supplied by the
composition. This keeps hardware advancement and cut validation in the native
scheduler. [ADR-0002], [ADR-0004].

| Owner | Interface and responsibility |
| --- | --- |
| `top-arm::armv3` | Resumable ARMv3 with the big-endian ARM60 variant. Share appropriate ARM logic and bus contracts with ARMv4T and ST018 in `top-arm`. Keep variant-specific decode, modes, exception and alignment rules. Give MADAM requests and retain grant/effect/end and pin-sample receipts. [ARM60] |
| `top-madam` | Memory cycle timing and page state, CCB fetch, CEL traversal, PIXC, matrix arithmetic, DMA including PBUS channel 8, arbitration, and SPORT/SAM transfer. Own the video and CLUT DMA stacks and MADAM's local H-counter. Supply committed RAM effects and timed data to the board. [MADAM] |
| `top-clio` | VDLP, CLUTs and bypass, overlay, H/V interpolation, encoder-input digital scanout, counters and sync, timers, interrupt pending/enables and XBUS host transactions. Signal requests and `PCSC` to MADAM and coordinate audio control with DSPP via the board. [CLIO] |
| `top-dspp` | Embedded DSP execution and pipeline, EI/EO FIFOs, `AUDLOCK` restart and DAC sample path. Publish FIFO requests and interrupt events through explicit interfaces. [DSPP] |
| `top-machine-tdo` | Board decode, ARM60 strapping and reset, bounded views of DRAM/VRAM, 32 KiB NVRAM and Kanji ROM2. Own the XBUS fabric, drive mechanism/device protocol, PBUS chain and wiring, input queue and the live configuration. Wire CLIO host transactions to the XBUS device and MADAM grants to the corresponding endpoints. [board], [drive], [PBUS] |
| `top-audio` | Deterministic integer DAC-to-48 kHz resampling with the stock input/output ratio `147/160`. The composition retains the converter's continuation. [DSPP], [ADR-0005] |
| `top-content::firmware::tdo` | Model and role catalogue, accepted raw digests/lengths and normalization to guest byte order. Resolve before allocating the machine. [firmware] |
| `top-content::disc::operafs` | Bounded Opera volume/root validation and filesystem evidence for the shared disc resolver and read-only tools. The guest mounts the disc and runs the boot software. [OperaFS] |

### Firmware, region and reset

Resolve the complete console configuration before boot. Admission defaults
to `TdoSelectionPolicy::StockOnly`: auto-selection and default launches admit
only matching stock ROM1/ROM2 images. An explicit supported board/market row
takes precedence and requires matching firmware admitted under the active
selection policy. In `Auto`, a supplied stock ROM1 may identify a unique
qualified catalogue row, subject to all required roles. With no board or ROM1
specified choose FZ-1 USA and look up its stock ROM1. Report an unresolved or
contradictory request before allocating a live machine. Country/ASIC selection
comes from the resolved row. Disc-family detection supplies only the family.

`TdoSelectionPolicy::AllowPatchedNoRsa` is the explicit user opt-in that
admits the catalogued `-norsa` System images (`TdoFirmwareClass::PatchedNoRsa`)
for their paired console rows. Those images are never auto-selected, never
accepted for Kanji ROM2, never presented as stock, and bind their own firmware
class in machine, state and movie identity. `TdoSelectionPolicy::AllowOpenFirmware`
remains refused until [#905] ships qualified `OpenFirmware` entries. No
`HACKS.md` entry is required because `-norsa` is catalogue provenance rather
than an emulator-side bypass: the emulator still executes the guest
authentication path faithfully, and D11's claim table refuses Hardcore, Ranked
and Verify for any `PatchedNoRsa` run.

| Console row | Video / chipset | ROM1 / ROM2 catalogue and qualification |
| --- | --- | --- |
| Panasonic FZ-1 USA | N / discrete | `panafz1.bin`. ROM2 absent. Default. |
| Panasonic FZ-1J Japan | N / discrete Green | `panafz1j.bin` + K1. |
| Panasonic FZ-1E Europe | P / discrete | ROM1 absent from the pool and unqualified. Board note 10 records catalogue-only evidence. |
| Panasonic FZ-10 USA, early | N / discrete | `panafz10.bin`. ROM2 absent. |
| Panasonic FZ-10E Europe | A-P / Anvil | `panafz10e-anvil.bin`. ROM2 absent. |
| Panasonic FZ-10JA Japan | A-N / Anvil | ROM1 missing and board pairing unresolved. K2 is catalogued. Require both roles before boot. |
| GoldStar GDO-101M USA | N / discrete | `goldstar.bin`. ROM2 absent. GDO-101P Europe and later GoldStar/Creative variants remain unqualified. Keep the M/P provenance ambiguity in U-1013. |
| Sanyo TRY IMP-21J Japan | N / discrete | `sanyotry.bin` and the catalogue's K1 pairing. Dedicated TRY ROM2 is absent from the pool. Treat K1 as provisional for TRY pending U-1075. |

Anvil FZ-10 USA and the possible early discrete Japanese FZ-10 have no verified
stock pairing. Distinguish the board header's catalogue-only leads from pool
entries. The 524,288-byte arcade `3do_arcade_saot.bin` is excluded from consumer
admission. [board] note 10, [firmware] inventory.

K1 is the 1 MiB `panafz1j-kanji.bin` or its recognized 933,636-byte
`panafz1-kanji.bin` alias. `PadFfTo1MiB` makes both yield the same normalized
SHA-256. K2 is the 1 MiB `panafz10ja-anvil-kanji.bin`. On Green, CLIO's
`ADBIO` bit 2 selects the ROM2 bank in the ROM1 aperture with direction bit
6 set. On fitted Anvil, follow the documented ROM2 aperture at `0x0380_0000`
gated by MADAM `AnvilFeature` bit 5. Retain the FZ-10E high ROM alias evidence
at `0x0600_0000` separately. The relationship between these apertures and
absent-bank readback remain U-1004/U-1075. [board] notes 5 and 10,
[PBUS] §10, [firmware].

Use the catalogue's exact input lengths and hashes. Match System before Kanji,
with Kanji required on Japanese rows. Diagnostics give the failing role,
resolved model/market/chipset, accepted filenames, hashes and lengths, and the
observed length/hash on mismatch. Distinguish a missing user file from a row
with no qualified inventory. Preserve the observed raw digest and transform for
diagnosis. Use normalized SHA-256 for identity. Boot starts from the board's
ROM overlay, following the board-specific cold, warm and DIPIR reset rules.
Empty media exposes the real device's empty status as the BIOS runs.
[firmware], [board] notes 1, 8 and 11, [drive] §§9–11.

### Time grids and shared wire reservations

Reserve `DomainId::Tdo = 8` and `top_bus::av::SourceId::TdoClio = 9` on this
base. [ADR-0025] landed `DomainId::Gb = 7`, A/V `GbPpu = 7`, `GbApu = 8` and
`GuestCpu::Sm83` on `main` via [PR #1324] (`#774`). Recheck the allocations
when this ADR lands and at [I-3DO-TIME0 #454] merge, before emitting any wire
ID. The separate scheduler `top_bus::SourceId` keeps its existing namespace.
Reserve `top_bus::guest::GuestCpu::Arm60` in `GuestCpu`, whose current
variants are `M68000`, `Z80`, `VdpDma`, `M6507` and `Sm83`.
[top-time], [bus], [A/V], [guest].

After Lynx (`9`, `5`), SNES (`10..=11`, `6..=7`), and NES (`12..=13`, `8..=9`)
landed on `main`, the actual merged 3DO IDs are `SourceId::TdoClio = 14` and
`GuestCpu::Arm60 = 10` (`DomainId::Tdo` remains `8`).

Use one `TdoTimebase` per powered machine, parameterized by its resolved
video standard. For reduced clock rate `a/b` Hz the period is
`(ticks_per_second / a) * b`. Take the LCM of the reduced numerators for
the primitive clocks including the oscillators. Use integer ticks and nominal
rates from [board] notes 6–7. The physical phase relationship remains U-1005.

| Clock or edge | NTSC N / A-N ticks | PAL P / A-P ticks |
| --- | ---: | ---: |
| Reference ticks per second | 264,600,000,000 | 15,611,400,000,000 |
| S, 50 MHz | 5,292 | 312,228 |
| B / DSPP issue, 25 MHz stock | 10,584 | 624,456 |
| ARM60, 12.5 MHz stock before stretches | 21,168 | 1,248,912 |
| Video root, discrete / Anvil | 10,780 / 5,390 | 264,600 / 264,600 |
| Video bus, `270,000,000/11` or `29,500,000` Hz | 10,780 | 529,200 |
| Encoder-input pixel, `135,000,000/11` or `14,750,000` Hz | 21,560 | 1,058,400 |
| Full line, 780 or 944 dots | 16,816,800 | 999,129,600 |
| Half line, 390 or 472 dots | 8,408,400 | 499,564,800 |
| XACLK, 16,934,400 Hz | 15,625 | 921,875 |
| Stock DAC and CD-DA stereo pair, 44.1 kHz | 6,000,000 | 354,000,000 |
| Canonical stereo pair, 48 kHz | 5,512,500 | 325,237,500 |
| Field, 525/2 or 625/2 lines | 4,414,410,000 | 312,228,000,000 |
| Data or audio sector at 75/s | 3,528,000,000 | 208,152,000,000 |
| Data sector at 150/s | 1,764,000,000 | 104,076,000,000 |

The PAL grid is 59 times the NTSC grid and is also their stock LCM. Keep
the two profile rates to give NTSC the smaller counter unit, more horizon
and narrower per-line offsets. The larger common grid in board note 7,
`343,450,800,000,000 = 22 × 15,611,400,000,000` ticks/s, includes the broader
pre-ADR multiplier model. Its 44.1 and 48 kHz periods are `7,788,000,000` and
`7,155,225,000`, both above `u32::MAX = 4,294,967,295`.
The nominal horizons from zero to `u64::MAX` are exactly
`(2^64 − 1) / ticks_per_second` seconds, about 19,365.440575 hours in NTSC
and 328.227806 hours in PAL (1,181,620.102854936 seconds). Reserve
`u64::MAX` as the terminal exclusive horizon. Schedule by checked deadlines
and use wide arithmetic before narrowing. Derived field, sector,
serializer-divider and long CLIO timer lap periods use `u64` deadlines or
accumulators. [board], [top-time].

Admit only the exact rationals below. Keep S, DSPP issue, raster, CD and
audio clocks at their respective stock rates. Scale the effective ARM and
MADAM/CLIO system-bus timing together, including CEL and system timer visits.
This is a non-stock scheduler policy. At `8/5`, keeping S fixed is material:
`S × 8/5` as an extra root would double both grids. Represent stretched cycles
as bus charges and retained deadlines. The listed ARM clock is its unstretched
baseline. [board] note 7, [ARM60] note 12, [ADR-0002] §9.

| Multiplier | NTSC ARM / B ticks | PAL ARM / B ticks |
| --- | ---: | ---: |
| 1 (stock default) | 21,168 / 10,584 | 1,248,912 / 624,456 |
| 6/5 | 17,640 / 8,820 | 1,040,760 / 520,380 |
| 3/2 | 14,112 / 7,056 | 832,608 / 416,304 |
| 8/5 | 13,230 / 6,615 | 780,570 / 390,285 |
| 9/5 | 11,760 / 5,880 | 693,840 / 346,920 |
| 2 | 10,584 / 5,292 | 624,456 / 312,228 |
| 3 | 7,056 / 3,528 | 416,304 / 208,152 |
| 4 | 5,292 / 2,646 | 312,228 / 156,114 |

Each scaled period is the corresponding stock period times the reciprocal
rational, with an integer result in both grids. Exclude underclocks 0.5×–0.9×
from revision 1 by policy. The examined tenths fit arithmetically, with
largest ARM period 2,497,824 at 1/2 in PAL. Exclude `11/10`: the
13.75 MHz ARM would multiply the PAL grid by 11, giving a
`10,990,425,600`-tick line. Binary32-derived frequencies such as
`15,000,001 Hz` require a grid multiplier of 15,000,001 and overflow both
audio periods; in PAL, `15,611,400,000,000 × 15,000,001` (`~2.34 × 10^20`)
overflows `u64` itself. The literal MAME NTSC 49,090,000 Hz root would require
`1,298,921,400,000,000` ticks/s even at stock, giving `29,454,000,000`
ticks per 44.1 kHz pair and `27,060,862,500` per 48 kHz pair.

These are profile limits under ADR-0031. The largest primitive period is PAL's 354,000,000 ticks. All
`ClockDef.period` values are positive and strictly below `u32::MAX`.
Represent a valid `ClockDef.phase` as `0 <= phase < period` relative to the
reference epoch. A/V uses absolute `u64` line origins and line-local offsets.
The largest `FieldCut.line_ticks` is 999,129,600 and
`0 <= FieldCut.offset <= line_ticks`. `Span.period` and
`SourceSpan.period` use the output dot period, at most 1,058,400 ticks.
`SourceSpan.start` is line-local, including any retained prefix. Check
`start + count × period <= line_ticks` using checked arithmetic. A span has at most 944 dots, within `u16`. `SourceSpan.first`
is an index into the field's code buffer. Bound the total by 313 × 944 =
295,472 codes (the maximum even when each dot gets its own span), also
within `u32`. Emit a new line origin on wrap and use half-line geometry
where appropriate. Every narrow timing value thus fits strictly below
`u32::MAX` for every profile and every admitted multiplier. [A/V], [top-time].

| Shared boundary | PLUMB contract for #454 |
| --- | --- |
| `Composition::REFERENCE_DOMAIN` and `reference_bounds` | Use `Tdo` and return local bounds only for valid, ordered endpoints. Check the same contract in ordinary and stoppable execution, input queue admission, replay and stop-target reduction. Carry the domain through grants, effects, pin samples and observations. Supply the already-validated family tag for any local scalar edge. [composition], [ADR-0013] |
| `TdoTimebase` and other grids | Check both tags and live bounds before any equality or same-tag fast path, conversion or alignment. `to_ref_floor` returns the checked edge. Alignment checks the clock tag and phase, with strict successor for `align_after` and saturation at the terminal horizon. A foreign or mixed comparison is a checked programming error in either order. External boundaries report errors before dispatch or mutation. Other families independently reject Tdo. [top-time] |
| `top_bus::observe::domain_from_u8` | Append 8 to the checked decoder and retain existing packet shape. `domain_tag` emits the discriminant. Validate family admission for packets and their records separately from tag decode. [observe] |
| `top-state::snapshot::get_cut` | Decode 8 using the one-byte tag plus BE `u64` edge. Preserve legacy tags including Drive=2 in cuts and reject unknown tags. Validate the composition and cut before committing. [snapshot] |
| `top-state::codec::Pod for DomainId` | Round-trip 8 through the existing byte encoding. Keep `PinDomain::describe`, its wire shape and `Time` field IDs. Scalar Drive=2 stays invalid. Check the family of decoded pins and receipts during load. [codec] |
| `top-host-api` | Its `DomainId` re-export inherits the tag. Audit exhaustive time, diagnostic and A/V source mappings and reject unknown or wrong-family external input before queues, output or state change. [host API] |
| Mega CD / Sega PAC | Replace the named standalone exclusion (`Ngcd|Ngp|NgMvs|NgAes|Gb`) in `mcd/mod.rs` with allowed-domain validation for the local pin/cycle fields. Admit only field-appropriate live Sega domains (Md/Cd and Drive where explicitly supported). Keep the existing Sega bound conversions and the distinction between snapshot and pin tags. Audit related exhaustive matches. [Mega CD] |

Retain 0–7 and any intervening merged tag reservations. #454 covers
round-trips for every defined tag at each applicable boundary, unknown tag
rejection (including 255), wrong-family tags that decode successfully,
identical foreign operands, both mixed argument orders and unchanged
existing-family wire descriptors and identity goldens.

### Shared ARM bus contract

Coordinate M-GBA [#480] and M-3DO [#573] on one `top-bus` seam. #480 is
open and blocked by #478 at drafting. The first implementation owns the shared
definition. Keep the existing 16-bit `strobes()` and add four-lane
`lanes_be` and `lanes_le`. The BE byte masks for address offsets 0–3 are
8, 4, 2, 1, and LE masks are 1, 2, 4, 8. The 16-bit masks are 12/3
in BE and 3/12 in LE for the two halfwords. A 32-bit transfer enables
all four lanes. ARM60 emits Byte and Long requests. Preserve the unmasked
`CycleReq::addr` for lane decode, fault checks and logical watches. The board
aligns physical word backing and the CPU handles permitted unaligned
rotation. `CycleReq::data` and returned data are right-justified. Carry
`SEQ`, `nMREQ` and `nTRANS` for sequence, memory/internal charge and
privilege. Preserve posted retries and resumable internal work, and return
`CycleStatus::BusError` on a fault so ARM60 takes the appropriate abort.
Preserve existing grant/sample/effect/end contracts. [ARM60] notes 11–13,
[bus], [ADR-0002], [ADR-0004].

### What happens at one tick — tie policy revision 1

Use the half-open interval `[from,T)`. A run to T retains everything due at
T. Resolve only after all resource frontiers reach the tick. Record CPU
pin samples from the pre-t transition history, and settle the effects and
future grants in the following order. Save any delayed latch, stretched
cycle, serial operation or pending interrupt transition. The relative order
inside this tick is an integration decision with silicon questions tracked
separately. [ADR-0002] §§3, 4, 6–8, [ADR-0013].

1. Close preceding held audio coverage through t. Accept due host changes in
   journal order. Apply reset and tray/media changes before autonomous device
   work. Cancel reset-invalidated continuations and remove old media
   readiness, queued bytes and pending publication on a media replacement.
   Track the media generation on XBUS transfer receipts. Preserve completed
   beats and refuse stale outstanding data on generation change.
2. Advance due CLIO scanout and system timer slots. Sample VDL/SAM input for
   this edge before tied RAM stores, including SPORT effects. Deliver
   `PCSC` to MADAM at the modeled horizontal start and resync its local
   H-counter to 1. Run comparators from the updated counters. Retain
   `VCNT.F0` independently. Use the both-fields VINT baseline of CLIO §3
   while parity gating is unresolved. For timers use the pre-write count,
   complete each predecessor slot before consuming its carry in the
   successor and clear carry across disabled slots. Stage resulting pending
   bits. A watchdog expiry applies its reset before a tied software kick.
3. Publish due drive sectors/status for the surviving transport generation.
   Advance DSPP audio/frame edges and due eligible instructions, including
   FIFO head promotion scheduled from the prior issue tick. Apply frame
   restart before a tied new issue, retaining the already earned DAC pair
   and honoring the documented reset/overrun rules. Issue a due FIFO pop or
   push against the pre-MADAM-transfer FIFO state. Derive watermark requests
   and record pending flags. Serialize/output on the fixed DAC grid at stock.
4. Commit granted MADAM work at its recorded effect edge, including CEL RAM
   writes, SPORT and DMA beats. DMA refills or drains the FIFO after the
   DSPP action in step 3. EI head promotion follows its own one-issue-tick
   rule. Present XBUS DMA only with ready bytes of the admitted generation,
   and latch completion only after the final committed beat. PBUS completion
   and final wire progress are separate events. Publish completion flags.
5. Apply an already granted ARM strobe once. This includes any CLIO register
   acknowledgments and the final byte of a drive command. A tied W1C
   clears its selected newly or previously pending bits, while an enabled
   live level may reassert at its next modeled evaluation. A read sees
   preceding device effects and performs its own side effects once. Respect
   the existing RAM grant and the locked `SWP` pair: a CPU and another
   requester cannot both use the same physical bus slot. A command may
   invalidate future publication and uncommitted transport work. It consumes
   the drive state already published at t.
6. Recompute CLIO's active-low `nFIQ` from pending/enables and secondary
   summary, committing the pin transition on a legal `MCLK`-low edge.
   A sample at t uses pre-t pin history even if assertion or
   acknowledgement is also due. Take a later sample at the next legal CPU
   sample edge. Resolve new requests from settled state. Keep a granted
   transaction or `SWP` lock until its legal release. Use MADAM's priority
   order for competing requests: granted CEL writer until yield, mid-line
   video where present, SlipStream/CLUT/start-video, refresh, control port,
   CLIO requests, CEL fetcher, new CEL writer, then CPU, with documented
   interrupt yield. Within unresolved CLIO request ties, use ascending
   requester channel among eligible requests and enforce the inter-burst gap.
   Hold a losing ARM request by stretching `MCLK` low. PBUS channel 8
   competes in the dedicated control-port slot. [MADAM] notes 12–14,
   [CLIO] §§1–3, [ARM60] note 12.

For each collision move the specified edge relative to the reference edge t
at `t−1/t/t+1` ticks. Keep real CPU strobes on legal edges by moving the
fixture-owned device phase or using split targets. Inspect the observable
in the table, and compare uninterrupted, split and restored traces using
the same final cut. Require exactly one recorded effect per committed beat
and one delivery per due sample or dot.

| Collision and moving event | t−1 | t | t+1 |
| --- | --- | --- | --- |
| MADAM request versus ARM strobe or grant boundary | Eligible DMA can take a free slot before ARM and stretch `MCLK`. An established `SWP` lock holds it. | Finish a granted strobe once. On a free slot, eligible DMA including PBUS 8 beats a fresh ARM request in arbiter order. The `SWP` read/write pair excludes intervening DMA. | A DMA arrival cannot revoke the ARM grant. Observe the first legal DMA slot and one release of the stretch or lock. |
| CEL RAM commit versus CPU VRAM access (U-1034) | A later CPU read sees the committed CEL value. | On distinct legal paths, CEL commit precedes CPU read or write. On a single RAM port the first grant holds and the loser retries. | CPU read before the CEL commit sees old RAM. A CPU store commits only at its granted effect. |
| SPORT effect versus VDL/SAM capture | Capture sees the completed SPORT destination write if it addresses transferred data. | Capture already due reads the old committed data. Any tied SPORT commit changes RAM for later captures. Retain SAM and per-line latch. | The latched scanout is unaffected. Next legal capture can see the new RAM. |
| EI/EO DMA beat versus DSPP FIFO action or restart | A prior beat is visible subject to EI head promotion. Check depth and pending flags. | Run the restart/issue and DSPP FIFO effect before the MADAM beat. Check repeat-last and underflow at empty EI, overflow at full EO, plus next-tick EI promotion. Use both locked AUDWS and `DSPPRLD+3` restarts. | The later beat cannot repair the prior pop/push or change the prior DAC pair. Count the burst completion once. |
| CLIO assertion or ack versus ARM60 `nFIQ` sample | Sample sees a legally settled prior transition. Test both VINT compares in each parity and chained timer carry. | Assertion or ack changes pending in steps 2–5. Ack wins for the selected edge-latch, while the tied sample sees pre-t `nFIQ`. Check summary and live-source reassertion separately. | Current sample retains its value. A later legal sample sees the new line with `MCLK` gating. |
| Drive command strobe or tray change versus sector publication/XBUS DMA | The changed transport gates publication. A removed generation cannot supply a beat. | Tray change wins before publication. With a stable tray, publish and apply an eligible granted DMA beat before the command strobe. The command can cancel subsequent work. | The already published sector and committed beat remain observable. Uncommitted work follows the new media or command state. |

### Execution and presentation

Under the Exact profile, observed and unobserved runs share one resumable
CEL and DSPP schedule. The same unit of work, grants, commit edges, latches
and continuation apply to `Slot`, `Positional` and `File`. The opt-in
[Play profile](#opt-in-play-execution-profile) is a separate machine policy
with a coarser schedule. For Exact, preserve the in-flight CEL fetch/writer, pending
DMA, DSPP PC/pipeline/FIFO and VDL line. Batch only across intervals shown
equivalent at **every intermediate cut**. In MADAM, the bound includes
register observation, CCB/PLUT/source reads, VRAM visibility at RAM commit,
SAM captures, pause/stop, IRQs and any intervening resource grant. DSPP
requires all seven synchronization classes from [DSPP] §5:

1. Frame sync from AUDWS or counter underflow.
2. CPU access to DSPP host control/status registers.
3. CPU writes to N-mem or EI.
4. CPU reads of EO or CLIO FIFO status.
5. CLIO/MADAM audio DMA and serial control writes.
6. Observable DSPP FIFO actions and DMA events.
7. DSPP interrupt-word writes.

Keep observers passive with a shared session multiplexer and the normal
unarmed Play path. Stop and replay according to ADR-0013, retaining only
the accepted output and trace prefix. A fast-CEL option that changes
guest-visible costs is a distinct machine policy. [MADAM] note 10,
[DSPP] §5, [ADR-0013].

**Video.** Use the modeled CLIO field-start edge in vertical blanking as
the exclusive delivery cut, with tick zero at the first nominal field origin.
The nominal programmed interlace grid is 60,000/1,001 NTSC or 50 PAL fields/s.
Track parity, half-line and sync phase in state. Under the nominal timing
model both VINT comparisons may fire on both parities. The next cut is pure
and follows the modeled raster, with the exact silicon phase tracked in
U-1006/U-1046. Canonical `VID2` hashes each native encoder-input dot after
VDL, CLUT/bypass, overlay and H/V interpolation as a big-endian
tagged RGB888 code (CLIO's digital encoder-input bus is the chip's native DAC
input code rather than an analog RGB approximation, per ADR-0005 §3.1),
together with the existing framing metadata.
Amended 2026-12-20 by ADR-0030. Driven dots use `0x0eRRGGBB` and
blank uses `0x8e000000`. This replaces the proposed zero high byte.
CLIO owns these codes. The renderer uses a versioned host RGB presentation
table. Host filters apply after the canonical stream and stay outside machine
identity. Preserve completed spans and their cursors in session output.
At a cut inside a line the machine continuation supplies subsequent dots.
[ADR-0005] §§2–3, 5–6, [ADR-0006], [CLIO], [board].

**Audio.** CD-DA flows digitally through XBUS → DRAM → MADAM DMA → DSPP →
AK4316 DAC via CLIO's serial output. Exclude the phantom analog CD-DA mixer
in MAME. Use the timestamped signed DAC pair, including held values and
digital output enable, as resampler input. Preserve the exact stock
44,100 Hz input and 48,000 Hz output grids at power-on and track
the `147/160` input/output ratio in an integer phase accumulator.
Use versioned deterministic fixed-point FIR coefficients, unity DC gain,
one round-to-nearest-even and final `i16` saturation. Save tap history,
held sample, phase and output index. Derived serial rates follow the
programmed XACLK divider and retain the same 48 kHz index grid. An index at
the exclusive end goes to the next interval. Host board LPF, gain, analog
mute and DAC coloring use a separate versioned presentation profile
(U-1057). Keep guest-visible control latch semantics and digital silence
separate from that analog transfer. [DSPP] §4, [CLIO] §5, [ADR-0005] §§4, 6.

### Opt-in Play execution profile

Status: accepted 2026-12-23. P3 is implemented as schedule version 1. P1 and
P2 are not implemented: CEL and the DSPP still advance beat by beat and
instruction by instruction, at the services of P3.

The profile takes its synchronisation granularity from the [reference
emulator]. Select it at power-on. Exact remains the default and does not
change: its schedule, epoch, goldens and states stay as they are. In this
section a **tick** is one 25 MHz bus tick, so one ARM60 clock is two ticks,
a DSPP frame at 44.1 kHz is about 567 ticks and an NTSC line is about 1,586.

#### What changes for the guest

**P1. A CEL list is drawn when it starts.**

- *Exact:* the engine takes the bus one beat or short burst at a time. The
  guest can read a half-drawn frame buffer, change a CCB that has not been
  fetched, or pause the list between beats. Granted beats stretch ARM60
  cycles.
- *Reference:* the whole list is fetched and drawn before the next CPU
  instruction. The engine then reports busy until a computed deadline, based
  on the larger of the pixel and texel counts plus 22 cycles per CCB. An
  FIQ does not suspend it, and it takes no bus time from the CPU. [R1]
- *Play:* when a start is accepted, fetch and draw the whole list from RAM as
  it is at that tick. Keep the engine busy until
  `start + the setup, fetch, read and write charges Exact would apply to the
  same work without contention`. This uses our own documented charges and
  not the reference's formula.
- *Guest-visible difference:* pixels appear early, by up to the busy time.
  Later CPU writes to a source, PLUT or CCB of that list no longer affect it.
  Pause and stop change the reported status and the deadline, but cannot
  undraw pixels. *Superseded 2026-12-23:* ARM60 cycles are no longer stretched
  by CEL beats, so CPU work that overlaps a list finishes sooner than under
  Exact.
- *Amended 2026-12-23:* the busy time also includes the waits for ARM60 of the
  [bus-stealing](#bus-stealing) rule, and the list's bus time is charged to
  ARM60. Without them a guest that waits for its list draws more frames than
  under Exact.
- *Bound:* a list can be circular. Stop fetching once the accumulated charge
  reaches one field, and continue from that CCB at the deadline.
- *Faults:* record a fetch or write fault while drawing and make it visible
  at the deadline.

**P2. The DSPP program runs whole, once per sample.**

- *Exact:* instructions issue on their own ticks across the frame. FIFO pops
  and pushes, audio DMA beats and CPU accesses interleave with them.
- *Reference:* each sample runs the program from start to sleep in no
  emulated time. Each input FIFO read by the program fetches its halfword
  from RAM on the spot. [R2] [R4]
- *Play:* at each frame restart, run the program to its sleep. Service FIFO
  requests inside the run from RAM as it is at that tick, with the same
  addresses, counts, reload and end-of-buffer interrupts as Exact. Raise
  DSPP and DMA interrupts at the restart tick. Keep the DAC grid, so the
  sample rate and the number of samples do not change.
- *Guest-visible difference:* an EI or N-mem write during a frame takes effect
  on the next frame. EO, semaphore and FIFO status values settle at the
  start of the frame, up to 567 ticks early. Audio DMA no longer
  stretches ARM60 cycles.
- *Bound:* a program that does not sleep stops when it has used the issue
  ticks of one frame. The next restart then follows Exact's overrun rule.
- *Without restarts:* with `AUDLOCK = 0` and `DSPPRLD = 0` there is no frame.
  At each service (P3), issue the instructions Exact would have issued up
  to that tick.

**P3. Devices are serviced on a fixed grid.**

- *Exact:* every device deadline is resolved at its own tick, in the
  six-step tie order above.
- *Reference:* the CPU runs one instruction at a time and devices are
  serviced once 32 ARM clocks have accumulated. One service runs at most one
  audio sample and one scanline. [R3]
- *Play:* divide time into turns of 64 ticks anchored to power-on. That is 32
  ARM clocks at stock speed. The turn stays 64 ticks with an admitted ARM
  multiplier, and ARM60 fits more clocks into it. A field edge also ends a
  turn, at its own tick, and the grid continues unchanged after it. ARM60 runs alone inside a turn. At the boundary, service what
  fell due during the turn, in the six-step order. Every due sample, dot,
  timer slot, sector and DMA beat is still counted, and each keeps its own
  timestamp.
- *Register accesses are tighter than the reference:* an ARM60 access outside
  RAM and ROM is a service at its own tick. It brings every device up to and
  including that tick, in the same six-step order, before the access takes
  effect. DMA that the access makes possible can start at that same tick. The
  64-tick grid continues unchanged after it. A read of `HCNT`, `VCNT` or a
  timer therefore has the same resolution as under Exact, and a
  device-caused `nFIQ` that this service finds reaches ARM60 right after the
  access.
- *Bus:* the DMA channels still exclude each other. ARM60 and DMA no longer
  meet on the bus, so each is charged for the other by the
  [bus-stealing](#bus-stealing) rule. CEL no longer leaves a bus slot free
  while `nFIQ` is pending. Amended 2026-12-23. The original text said that
  neither side waits for the other.
- *Resets:* a soft reset takes effect at its own tick. A watchdog reset found
  by a service reaches ARM60 at the tick of that service.
- *Guest-visible difference:* `nFIQ` changes caused by a device reach ARM60 up
  to 64 ticks late. Device reads and writes of RAM, DMA beats included, are
  done at the service, so they can see an ARM60 write made up to 64 ticks
  after them, and ARM60 can miss theirs for as long. In particular, a
  frame-buffer write may land on the other side of a line capture when both
  fall in the same turn. An interrupt acknowledge by ARM60 takes effect at
  its own tick.
- *Host changes:* input, a tray move, a memory edit or NVRAM applied at a cut
  inside a turn changes the state at that tick and services nothing. The
  devices then catch up from their last service and see the new value up to
  64 ticks early.

ARM60 instruction and bus-cycle charges are those of Exact, with DMA
contention charged by the bus-stealing rule. Timer rates, the drive's rate, the
raster and the DAC grid do not change.

#### Identity and states

- Play numbers its behaviour epochs in its own range, starting at 1000. Exact
  continues its present sequence. A bump of one profile can therefore never
  take a number the other needs.
- Its fingerprint adds the epoch, a schedule version and the turn length.
  Changing any rule above needs a new schedule version.
- Both profiles use the same machine and the same state layouts. A CEL list
  that is drawn but still busy must fit the existing engine continuation
  fields. If it does not, append a layout through `schemas/tdo.lock` in the
  same pull request.
- `Slot`, `Positional` and `File` states, movies and netplay sessions are
  refused across the two profiles, in both directions and without changing
  the running machine. **Every 3DO state saved before this profile exists is
  an Exact state, so Play refuses it.** NVRAM files hold guest data and stay
  shared.
- A run ends at exactly the tick it was asked for, as under Exact. A cut
  services nothing, and neither does saving. A state may be taken at any cut
  and records how far each device has been serviced, so
  `run(a); save; load; run(b)` equals `run(a + b)` bit for bit. The existing
  layouts already hold that position for every device: the timer, dot and
  DSPP ticks, the next DAC and 48 kHz sample, the CEL, matrix, PBUS and audio
  DMA deadlines, the next XBUS beat and the drive's deadlines.
- After a cut inside a turn, audio is out up to the last service, and video
  up to the last line end or register access. The rest comes with the next
  run and keeps its own timestamps. A field edge ends a turn, so a complete
  field is always delivered at its edge.
- Hardcore, Ranked and Verify claims are refused on Play, with a message that
  names the profile, until its four checks below pass.
- Tracing, exclusive stops and replay ([ADR-0013]) require Exact at first. When
  one of them is requested on a Play machine, the session refuses it with a
  message that names the Play profile, and does not touch the running machine.

#### Pinned gameplay fields

Exact keeps every pinned field digest, and those tests keep running on Exact.
Play never uses an Exact pin as its expected value. It gets its own
pins for the same discs, input scripts and checkpoints, added only after
these checks pass:

1. Two cold boots, and one run split and restored at uneven cuts, give the
   same video, audio and state digests.
2. The input scripts reach the same scene as under Exact, checked by looking
   at the checkpoint pictures.
3. In the race scene, the number of frame-buffer swaps per 600 fields is
   within 2% of Exact's. The bus-stealing rule below is there for this.
4. The PCM has the same length as under Exact and no new gaps.

#### Bus stealing

*Original text, superseded 2026-12-23:* P1 and P2 first charge ARM60 nothing
for CEL and audio DMA beats, as in the reference. If check 3 then differs from
Exact by more than 2%, Play charges the stolen bus time to ARM60: one lump per
CEL list and per audio DMA burst, from the total number of beats known at its
start, spread over the busy window.

Amended 2026-12-23, from the measurements of P3.

ARM60 and DMA share one bus. P3 runs them one after the other, so each has to
be charged for the other. Without a charge the CEL engine finishes too soon,
and Play drew 47% more frames than Exact at the start line of the race scene.
Charging only ARM60, the first form of this rule, did not change that.

- *ARM60 waits for DMA:* the bus time granted to CEL, audio and PBUS beats in
  one service holds back the next ARM60 bus request by the same time. The
  charge is per service and not one lump per list, because P3 does not know
  the total of a list when it starts.
- *CEL waits for ARM60:* after a full burst of four beats the engine leaves the
  bus for one ARM60 cycle, as under Exact. In a pause between pixels ARM60
  takes the bus, so the engine continues at the first end of an ARM60 cycle at
  which it is ready. The cycle is 3 ticks, and in one pause out of five ARM60
  is off the bus and the engine does not wait. Which pause it is, is a pure
  function of the tick, with no state behind it. A restore, a rewind and a
  movie replay therefore make the same choice.

Both numbers are averages of our Exact schedule, not of hardware, and they do
not change per title. A test with a synthetic CEL list compares both profiles
and fails if Exact's arbitration moves away from them (U-1023). Exact gives the
same averages in the race and in the fighting scene, which are different games.
Play must not show a higher frame rate than the hardware, and
Exact is the closest reference we have for it. Later steps that draw a list at
its start (P1) have to keep the same total time.

#### Becoming the default

*Original text, superseded 2026-12-25:* Play becomes the desktop default only
after the four checks pass and the race scene's p99 on the target machine is
measured under 12.5 ms per field, through the real runtime with rewind on.
Exact stays selectable for good.

Amended 2026-12-25, under the decisions the owner delegated. Play is the
desktop default. Exact was the only profile the desktop could start, and it
costs about 1.6 to 1.75 times Play on the two measured scenes ([#4458]).

- *Checks 1 and 3* passed before the switch ([#4265], [#2685]).
- *Checks 2 and 4*, the checkpoint pictures and the PCM length and gaps, have
  no documented result yet. They run after the switch.
- *The p99 on the target machine* is replaced by the owner's own play. The
  12.5 ms goal stays open as speed work.

The default is one constant in the desktop launch code. It goes back to Exact
if check 2 or 4 fails. Exact stays selectable for good, globally and per game,
and the state slots of the two profiles are separate files. Hardcore, Ranked
and Verify stay refused on Play.

[#4265]: https://github.com/Tower-of-Power/topemu/pull/4265
[#2685]: https://github.com/Tower-of-Power/topemu/pull/2685
[#4458]: https://github.com/Tower-of-Power/topemu/issues/4458

#### Order of implementation

P3, then P2, then P1, each in its own pull request behind the same option.
Each step bumps the schedule version and reports host instructions per
field for both profiles from the same build, the digests of check 1 and the
swap count of check 3. P3 also reports how many register accesses per field
bring the devices up to date.

#### Open questions

- **Bus stealing.** The two averages come from Exact and have not been compared
  with hardware (U-1023).
- **List start.** A guest that starts a list and then edits a later CCB
  works under Exact and breaks under P1. The reference has the same limit. We
  have not found a title that does this, and have not searched for one. The
  pull request that implements P1 records it as an unknown.

[R1]: https://github.com/libretro/opera-libretro/blob/ad9d717a44076282f059830ddf52f716bbd844d2/libopera/opera_madam.c#L488-L556
[R2]: https://github.com/libretro/opera-libretro/blob/ad9d717a44076282f059830ddf52f716bbd844d2/libopera/opera_dsp.c#L1049-L1068
[R3]: https://github.com/libretro/opera-libretro/blob/ad9d717a44076282f059830ddf52f716bbd844d2/libopera/opera_3do.c#L177-L241
[R4]: https://github.com/libretro/opera-libretro/blob/ad9d717a44076282f059830ddf52f716bbd844d2/libopera/opera_clio.c#L1122-L1145
[reference emulator]: https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2

### Drive options and claims

Use stock guest RSA boot authentication (D11) and let the guest decide the
boot disposition. Keep physical/media readability, filesystem identification
and authentication as separate results. Recognize firmware provenance at
catalogue admission. Refuse non-stock authentication policy for stock claims.

For data, default to the native 2× ceiling and honor a guest 1× request.
An explicit Fast CD policy accelerates data production only and follows
[ADR-0016]'s flow-controlled delivery amendment. Apply a per-board/BIOS
ceiling validated with sustained data, inter-burst service and backpressure
fixtures. Keep bounded buffers and natural ready/ack and DMA handoffs.
Retain pending production and delivery state on cuts. Report overrun and
unsupported rates explicitly. Keep MSF/TOC in 75-frame units and CD-DA
at the normal cadence. [drive] §§4–7, [ADR-0005] §§8, 10.

| Resolved option | ADR-0005 class | Hardcore | Ranked | Verify |
| --- | --- | --- | --- | --- |
| Stock board/BIOS, native CD (2× ceiling and guest 1×), 1× ARM, exact CEL, stock RSA | Configuration | Eligible | Eligible | Eligible |
| Flow-controlled Fast CD | Machine-altering | Refuse | Refuse | Refuse |
| Admitted ARM overclock (6/5 through 4, per table) | Machine-altering | Refuse | Refuse | Refuse |
| Fast CEL with guest-visible timing changes | Machine-altering | Refuse | Refuse | Refuse |
| Firmware classified as `PatchedNoRsa` by the catalogue | Machine-altering for claim admission | Refuse | Refuse | Refuse |
| `OpenFirmware` (D12, #905) | Separate non-stock machine identity | Refuse stock claim | Refuse stock claim | Refuse stock claim |

Eligibility requires the usual common gate as well. Check the **resolved**
policy at entry and when loading state or media. Each opted-in machine-altering
policy carries its own reason, including fast CEL with zero affected draws
so far. Existing final-image presentation handling follows ADR-0005.

### Open firmware

*Amendment of 2026-12-23, for [#905].* The first wording asked the open firmware
for a "handoff with authenticated media". It has no retail key and must not have
one, so it cannot authenticate. The decision is:

- **No signature check.** The project ROM validates the structure of the boot
  components and loads them. It never reports a signature as valid to the user.
  The authentication policy bound in the identity gets the value
  "not authenticated".
- **One internal answer differs.** The disc's own kernel asks the resident
  service table whether its program files are signed, and refuses them otherwise.
  The project ROM answers yes. This is part of the same policy value and is not
  a claim about the disc. [3DO boot specification] §6.
- **Its own label.** The project ROM has a firmware class of its own, bound to its
  SHA-256 in the catalogue. `TdoFirmwareClass::OpenFirmware` keeps meaning a test
  fixture or a user file, and never stands for the project ROM.
- **Selection.** Explicit only, and never automatic. Neither stock nor open firmware is
  a fallback for the other.
- **Claims.** Hardcore, Ranked and Verify are refused, as in the table above.
  States, movies and netplay do not cross to another firmware class.
- **Scope.** FZ-1 USA first. Discs that carry a complete system start on that system.
  Discs that need files, a font or a kernel from a console ROM are not covered,
  and no size is estimated for them. [3DO boot specification] §11.

The [3DO disc survey] found a complete system on every readable disc that has a
label. That settles the design question of #905 in favour of building the loader.
It does not show that these discs run: no title was started. #905 closes only
when a disc from the private set reaches its application on the project ROM.

### Identity, state and NVRAM

Use the machine tag `tdo`, behaviour epoch 1, tie revision 1 and initial
chunk version 1. State, movie and netplay identity bind the resolved
board/market/chipset/video standard/tick rate, normalized ROM1 SHA-256,
explicit ROM2 absence or normalized ROM2 SHA-256, firmware class and
authentication policy, disc manifest digest (including the ordered admitted
disc set, TOC and relevant evidence), topology, power-on seed, initial
durable content digest for playback/handshake and every machine-affecting
policy. Include ARM/B, CEL, CD speed, tie and any versioned machine-level
timing/calculation policy. Insertion and transport position are mutable
state. Keep ROM and disc backing external. Bind state compatibility before
replacing the active machine. [ADR-0003] §§2–6, [ADR-0005] §10.

Reserve these chunk tags and instance paths. Pad paths with zero bytes to
the four-byte wire width. Memory keys are local to the owning path and
distinct from child keys at that path.

| Chunk / numeric path | Continuation and memory keys |
| --- | --- |
| `TDOB` / `[]` | Board decode, cut/clock phases, grant and input journals' machine cursors, reset and ROM bank, NVRAM and shared physical RAM. Board memory keys 16 DRAM, 17 VRAM, 18 durable SRAM. |
| `ARM6` / `[1]` | ARM60 registers, pipeline, exception/sample and bus/internal continuation. |
| `MADA` / `[2]` | Arbitration, CEL and PIXC, matrix, DMA, SPORT/SAM and H-counter. Key 1 for separately stored SAM. |
| `CLIO` / `[3]` | IRQs, timers, XBUS host controls, VDLP in-flight line and sync/CLUT/overlay state. |
| `DSPP` / `[4]` | PC, pipeline, FIFOs and frame/DAC state. Keys 1–4 for N-mem, I-mem, EI backing and EO backing where separately stored. |
| `TXBS` / `[5]`, `TDRV` / `[5,1]` | Fabric selection, handshakes and queued DMA grants in TXBS. Mechanism, command, status/data queues, TOC position, media generation and deadlines in TDRV. Drive key 1 for staged sector storage under `[5,1]`. |
| `TPBS` / `[6]` | Channel 8 link continuation, chain configuration and per-device latches, shift progress, latched input and outgoing bits. |
| `TAUD` / `[7]` | Integer resampler phase and history, held DAC values and index frontier. |

Use typed `Slot` state with stamped memory, exact-identity bounded
`Positional` state and versioned `File` at the established user delivery
cut. All three preserve operations already in flight, including a partial
line and the audio converter. Keep emitted A/V prefixes, observer marks,
confirmation journals and durable writer handles in the session.
Preflight the cut, identity, schema, paths, chunk versions, scalar and
queue ranges, in-flight timing and backing content across the machine before
a load commits. A failed load changes no machine or host writer state. An
exact file lacking a matching session output prefix starts with an incomplete
field where required by ADR-0013. On implementation, append the schema rows
and update `standalone_ids.rs` without reusing IDs. #454 introduces shared
tags before CORE1 defines the first 3DO machine-state golden.

**D6.** The 32 KiB NVRAM is one `LinkedMemDisk` image per resolved console
profile, shared across games. Guest writes go through the SlowBus view and
the stamped memory block. Inspect the filesystem through bounded read-only
views. Only confirmed execution can update the durable generation and its
atomic writer. On savestate restore, stage a detached working copy before
resuming, so an older image can never replace the profile disk on later
writes, retry, or unload. Keep the confirmed writer external to private
rewind, replay and run-ahead, and discard speculative durable effects.
Require an explicit export if the user wants a detached copy. Test save
conflict, old-state load followed by play/unload and reopening a newer disk
under another game. [PBUS] §9, [ADR-0003] §10, [ADR-0006] §1.7.

### Disc family resolution

Under [I-3DO-DISC #674], run equivalent bounded probes for resident, CUE and
CHD data in `top-content::disc`. Collect typed candidates from Mega CD
(`SEGADISCSYSTEM`), Neo Geo CD (`IPL.TXT`) and OperaFS. Require coherent
Opera volume geometry and bounded root extents relative to the candidate
data track's INDEX 01. Report primary/backup label provenance and conflicting
credible results. A unique candidate selects the family. Multiple candidates
return typed ambiguity for explicit choice or retry. Audio-only discs and
empty drive are neutral. Allow explicit 3DO boot with either. Keep Redump
catalogue results, normalized media identity and guest boot authentication
distinct. Library scan, direct open and headless launch share the resolver.
Deferred libretro uses the same contract. [OperaFS], [drive], [ADR-0006].

### Cross-spec reconciliations

Use the paired entries for a single capture plan where the questions overlap.
Retain each ID and its hardware owner. The implementation cuts below carry
the stated provisional rules until evidence warrants an epoch or tie revision.

| Evidence seam | Integration rule or follow-up |
| --- | --- |
| U-1051 ↔ U-1038 | Separate the CLIO requester order and 14-B-tick audio inter-burst gap from MADAM's outer grant priorities and PBUS completion versus serial progress. Log request, grant, effect, completion and last PBUS bit distinctly. [CLIO], [DSPP], [MADAM], [PBUS] |
| U-1045 ↔ U-1012 | Use one timer-slot/cascade model with the CLIO clear-on-zero/disabled baseline and provisional 10-bit SLACK. Exercise timer 0, disabled gaps, write phases and FLABLODE in one matrix. [CLIO] §2, [board] note 9 |
| U-1046 ↔ U-1006 | Retain separate field parity, counter and comparator state. Test both-fields baseline against field-gated hypotheses, half-lines, the sync restart windows and the exact H trigger. [CLIO] §3, [board] note 6 |
| U-1050 ↔ U-1009 | Test watchdog and SOFTRES/DIPIR retention together across in-flight DMA, audio and media changes. Distinguish board reset routing from CLIO GPIO/pad/Anvil extension readback. [CLIO] §5, [board] note 8 |
| PBUS §9 vs board note 2 and its SlowBus follow-on | Both references accept byte offset +3. Opera's separate byte path has wider aliasing per the board header. Keep the other-lane return claim as emulator trivia pending a source cross-check and a silicon trace. Specify the wired D7:0 word lane, legal +3 access and stride, with uncertain byte/abort edges under U-1002/U-1074. [PBUS], [board] |
| `PCSC` | Add MADAM's receiving side of the H-counter resync to the implementation contract. Assert its counter becomes 1 on each CLIO burst. Test an adjacent SPORT operation and VDL fetch. [CLIO lines 366–369] |
| `AUDIN` / `AUDOUT` | Check the register map's read-clear annotations against the primary register description and trace. Cover CPU readback and subsequent enable/divider state. Passive peeks are side-effect-free. [CLIO register map] |
| WO 94/16383 Appendix I | Verify case and spelling of the identifiers cited for the FLAG_MASK special cases and signed branch decode, including `Really_Dcare`, `Md12_Success` and `Super_Duper0/1`. Retain the DSPP header's Appendix I equations and use behavior vectors for the affected encodings. [DSPP Appendix I notes] |

### Ordered implementation cuts and acceptance

Each implementation cut names the applicable header sections, modules,
fixture inputs, maximum **emulated** duration, expected trace or digest
and stop point before implementation. Authored synthetic fixtures assert
an expected result independent of Play versus Exact, using the spec or a
reference with stated confidence. Add the observation and mutation contract
with each new device, including side-effect-free peeks, separate CPU
logical and DMA physical watches, and writer attribution. Exercise the
applicable tie witnesses and all three state forms for new in-flight
behaviour. Media smoke tests follow synthetic qualification and use hashes
to identify the inputs.

| Phase / cut | Owners and acceptance gate |
| --- | --- |
| 3 · #454 TIME0 | Shared time, observation, codec, host and Mega CD validation in the PLUMB table. Preserve legacy descriptors and test both mixed-domain argument orders. Stop before any live 3DO device. |
| 3 · #573 BUS0 | Shared ARM bus seam with #480. Assert BE/LE lanes across widths and alignments, retained unmasked addresses and N/S/I receipts, plus a resumed internal cycle and bus fault. Gate existing bus users. |
| 3 · #582 ARM60 | `top-arm::armv3` vectors and a committed behaviour digest. Step and restore native byte/word accesses, pipeline, condition/exception/mode transitions, stretched samples and SWP. Stop at standalone CPU conformance. |
| 3 · #590 CORE1 | Board composition, firmware, reset/decode, CLIO timers/IRQ and state identity. Synthetic BE firmware exercises map, aborts, IRQs, timer slots and mid-run restore. FZ-1 USA stock ROM reaches first video setup within a recorded emulated budget. |
| 3 · #599 VIDEO1 | CLIO VDLP/CLUT, H/V interpolation, encoder codes and MADAM SPORT. Authored VDL and framebuffer goldens include line-boundary changes, parity, a partial-line cut and a SPORT capture tie. |
| 3 · #614 CEL1 (A) | MADAM timed unpacked uncoded CELs. Synthetic CCB pixel and commit goldens plus CPU VRAM reads mid-draw. FZ-1 USA shows its empty-drive BIOS boot screen by digest. |
| 3 · #627 CEL2 | MADAM coded/packed CEL, PLUT and supported bpp formats. One synthetic golden and cycle-cost gate per format, including mutation at a read edge. |
| 3 · #640 CEL3 | PIXC source selection, blending, shadow, rounding and saturation. Check each pixel mode with synthetic edge values and retain timed read/modify/write state. |
| 3 · #654 CEL4 | MADAM matrix and perspective/clipping. Check fixed-point precision, shared edges and degenerate regions, and compare long-scene cuts in Play and Exact. |
| 3 · #665 DSPP1 (B) | DSPP execution, CLIO controls, MADAM DMA and integer resampling. Use authored programs with known PCM, FIFO overflow/underflow and split restart/DMA. Record stock BIOS boot sound by indexed PCM digest. |
| 3 · #674 DISC | Shared family resolver, three-way ambiguity and invalid Opera geometry. Require scan/open parity and gate existing Mega CD and NGCD disc behaviour. |
| 3 · #686 CD1 (C) | Drive, XBUS, TOC and digital CD-DA. Synthetic transport covers command/status, sector cadence, backpressure, tray and rate transitions. Stock BIOS recognizes a hash-pinned audio disc and plays it if the BIOS has a player. |
| 3 · #695 PBUS | Channel 8, standard pad chain and SRAM. Check synthetic framing, completion versus wire progress and low-byte addressing. An NVRAM write survives the next emulated power cycle. |
| 3 · #706 CD2 | Data reads, OperaFS and stock BIOS handoff to Portfolio. Check bounded malformed media and the digest from the hash-pinned homebrew candidate after stock boot qualification. Restore during data transfer and compare the retained boot trace. |
| 3 · #715 GAME1 (D) | Road Rash cold boot to controllable gameplay on stock FZ-1, with bounded input replay and a fixed-point field digest. Round-trip a save if the title writes one. |
| 3 · #726 PBUS2 | Mouse, light gun, flightstick and arcade stick. Check per-device and mixed-chain packets and the gun's recorded optical/beam latch at t−1/t/t+1. |
| 3 · #737 GAME2 | Need for Speed, Super Street Fighter II Turbo and Mad Dog McCree reach controllable gameplay with corresponding inputs and field digests. Reopen saves for titles that write them. Register any workaround under the [hacks policy]. |
| 3 · #752 OPT | Check Native and qualified Fast CD, admitted and rejected ARM ratios, and exact versus fast CEL. Verify option identity, classification and each affected claim refusal. |
| 3 · #767 PERF | Report before/after one-thread measurements on named hardware and scenarios, including real-time throughput. Preserve ordered lockstep and real-disc digests with observers off and measure the armed path separately. |
| 4 · #783 SESSION | Native session, saves, rewind, run-ahead, movies and NVRAM. Gate movie digest equality, restored output prefixes, writer conflicts, detach on old-state load, confirmed persistence and unload. |
| 4 · #796 DESK | Desktop library, firmware setup, per-game settings, input and NVRAM manager. Gate scan/open convergence, actionable retry and UI goldens. Check existing hosts and systems. |
| 4 · #810 CONTENT | Game metadata and disc identity, Music CD-DA tracks, hash-scoped cheat lookup and README. Use shared resolver and maintain integrity-gated mutations. |
| 5 · #847 DBG1 | ARM60/DSPP debugging and ARM GDB target. Gate ADR-0013 exclusive stops, replay, one-use resume, retained traces and integrity refusal. |
| 5 · #890 DBG-SYM | Symbol/source import with synthetic sidecars and a homebrew source breakpoint. |
| 5 · #891 DBG2a | CEL cost/CCB, framebuffer/VRAM, SPORT and VDL viewers. Show retained line, CLUT and interpolation data without changing registers or timing. |
| 5 · #894 DBG2b | DSPP/FIFO view and audio meters. Solo and mute operate on the view. |
| 5 · #895 DBG2c | IRQ/DMA/CEL/SPORT timeline, XBUS/CD log with OperaFS lookup, PBUS chain and NVRAM filesystem viewers. Verify passive access and preserved stopped state. |
| 5 · #898 DBG3 | Passive Portfolio process/task and OS structure inspection using documented layouts. Bound reads and recover from invalid guest structures. |
| 5 · #899 DBG4 | Guest-fault detectors with one synthetic positive and negative per detector. Events come from actual device/arbitration outcomes. |
| Demo · #902 | Maintainer hands-on desktop check with pinned media, controllers, reopened NVRAM and savestate round trip. Check real time on a modest machine and exercise ARM, CEL and GDB on homebrew. Cut the Mac build after user-visible changes. |
| Post-demo · #903 FMV | Dedicated Woody/Uncle and MPEG-1 cartridge spec from the PBUS survey, followed by device/transport and timing acceptance. |
| Post-demo · #905 OPENBIOS | Clean-room open firmware spec, distinct catalogue class and machine identity, and Portfolio handoff with ordinary retail media, without a signature check and recorded as such (see "Open firmware"). |
| Post-demo · #907 ENH | Qualify presentation enhancements under ADR-0005 with the default off and applicable claim refusal. Guest-visible CEL resolution/timing changes require a machine-altering policy. |
| Deferred · #909 LR | Libretro adapter using the same resolver, identity, A/V and host state contracts with separate frontend conformance. |

The #902 commercial set is the four original Redump-pinned pressings in
[#430 media evidence]. Use its raw data-track SHA-1 (2,352-byte sectors)
and full normalized user-data SHA-256 for the exact rows below. The
canonical disc manifest also records geometry. The CHD/container digest,
when used, is separate from normalized media identity.

| Demo disc | Raw data-track SHA-1 | Normalized user-data SHA-256 |
| --- | --- | --- |
| Road Rash (USA) | `42aa44eb256a10433219b75bed59d5c97ea50e88` | `17dc1b9e05d6fc454b5581c318901a1b7f0ce898b680d59f5c782f9645468df7` |
| Road & Track Presents - The Need for Speed (USA, Europe) | `d0e83eabd8347fa9ad693017167e4639bbf624ad` | `f852481f203c60c4b648d510d6adcd2f1e7a4551ac1da1d5df31f55e7f8660ee` |
| Super Street Fighter II Turbo (USA) | `4ed5d08eada0daed27c631fb75227eaf1918444d` | `be7fa7077f08f9763a2446673505bbeb629d597b62835e71cd5f3603201b3ecb` |
| Mad Dog McCree (USA) | `80775a618808a1b6f1a8239ef5f7964507a85ee9` | `118f9bf87a06a0f617c518411dcb54292697aea0d12fc65fd7f68e7a96792289` |

The MIT-licensed [Joypad Tester] `3do-v1.0.1` is the candidate for the
stock BIOS handoff and demo input/debugger checks. The recorded ISO length
is 2,588,672 bytes, SHA-1 `e5949af6692bcbd31f47b880a71ce748f111a0ac`,
SHA-256 `bf9a39d99d83b6a56f3a8aa206299b1827505d462696c5ce97973f514a84b785`.
#430 verified the hash. Actual stock boot remains the #706 gate.
[#430 media evidence].

## Consequences and known risks

The same machine and output semantics cover stock BIOS, games and debugger
runs. The separate integer grids keep narrow transport fields usable.
VID2/AUD1 and a state digest can distinguish scheduler or digital output
changes from presentation changes. The cost is fine-grained arbitration,
resume storage and wider absolute deadlines for slow events. Performance
depends on proven equivalent batches.

The [unknowns index] reserves U-1000..U-1079 for M-3DO and tracks filed issues
through U-1077. The main risks are board/reset and clock qualification,
ARM60 stretch/fault boundaries, CEL/VRAM timing, CLIO request and interrupt
phase, DSPP FIFO/DAC calibration, drive tolerances and peripheral lane and
optical timing. Under D13 real hardware probes stay blocked in the
[hardware lab queue]. Synthetic and reference gates proceed with stated
confidence. A later silicon correction that changes execution, output time
or continuation must revise the corresponding identity and goldens.

## Alternatives considered

- A common grid covering every explored rate exceeds narrow audio and video
  fields. A common stock-only grid would fit, at the PAL unit cost for
  every NTSC run. Separate standard grids retain integer comparisons and
  profile-specific horizons.
- A whole-CEL or whole-audio-block path exposes different RAM/FIFO state at
  intervening reads, so Exact rejects it: the resumable schedule supports
  optimization under the same visible boundaries. The opt-in Play profile
  accepts that difference under its own identity.
- Host-side CD-DA mixing would skip the guest DSPP path. The digital path
  also has direct period documentation and determines canonical PCM.
- Fixed disc-probe precedence would silently choose one candidate on a
  composite disc. Typed ambiguity exposes evidence and supports explicit
  retry.
- A shared durable handle across arbitrary state loads would let an old
  NVRAM timeline overwrite a later save. Detached restores preserve both
  timelines.

## Supersession

This ADR specializes the foundation contracts for 3DO and takes ADR-0016
and ADR-0025 as precedents. It supersedes the exploratory clock and
integration choices in the M-3DO plan and board note 7 for the admitted
profile/option set. The merged headers remain the hardware evidence, and
the foundation ADRs continue to govern their shared boundaries.

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #451 and 30 of the 34 issues of
the cuts table are closed; #902, #903, #905 and #907 stay open. The
numbers and names this record reserves were compared with `main` at
`c7d4a85c1`. The design was not read again line by line. The notes say
where the text and the code differ today; in each of them the code and the
lock file are the later word, and none changes the decision.

1. The numbers are final: `DomainId::Tdo = 8`, `SourceId::TdoClio = 14`,
   `GuestCpu::Arm60 = 10`. The earlier `TdoClio = 9` in the text is void.
2. The Exact behaviour epoch is 18 and the tie revision is 11, where the text
   says 1. The Play values are as written: epoch 1000, schedule 1, turn 64.
   `schemas/tdo.lock` and the machine crate are the authority.
3. The 48 kHz resampler is in `top-tdo`, a crate the record does not name,
   and not in `top-audio`.
4. The presentation of interlaced output follows ADR-0063 §4 (the shared
   `interlace` option). That is not built yet.
5. Acceptance does not mean everything is built. Steps P1 and P2 of the Play
   profile are not implemented, and the hands-on demo (#902), the FMV
   cartridge (#903), the project's own firmware (#905) and the presentation
   enhancements (#907) are open.
6. Three line anchors into `mcd/mod.rs` and `top-clio/src/lib.rs` point at
   lines that have moved. The files exist.

[A-3DO #451]: https://github.com/Tower-of-Power/topemu/issues/451
[M-3DO plan]: https://plans.paulo.dev/p/m-3do-3do-interactive-multiplayer-cf4ba76b
[I-3DO-TIME0 #454]: https://github.com/Tower-of-Power/topemu/issues/454
[I-3DO-DISC #674]: https://github.com/Tower-of-Power/topemu/issues/674
[#480]: https://github.com/Tower-of-Power/topemu/issues/480
[#573]: https://github.com/Tower-of-Power/topemu/issues/573
[3DO boot specification]: ../specs/3do-open-firmware-boot.md
[3DO disc survey]: ../research/tdo-boot-survey.md
[#905]: https://github.com/Tower-of-Power/topemu/issues/905
[PR #1324]: https://github.com/Tower-of-Power/topemu/pull/1324
[#430 media evidence]: https://github.com/Tower-of-Power/topemu/issues/430#issuecomment-7887866343
[Joypad Tester]: https://github.com/joypad-ai/joypad-tester/releases/tag/3do-v1.0.1
[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0006]: 0006-frontend-core-contract-and-video-backends.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0016]: 0016-neo-geo-cd-family.md
[ADR-0025]: 0025-game-boy-family.md
[board]: ../../crates/top-machine-tdo/src/board.rs
[ARM60]: ../../crates/top-arm/src/armv3/mod.rs
[MADAM]: ../../crates/top-madam/src/lib.rs
[CLIO]: ../../crates/top-clio/src/lib.rs
[DSPP]: ../../crates/top-dspp/src/lib.rs
[CLIO lines 366–369]: ../../crates/top-clio/src/lib.rs#L366-L369
[CLIO register map]: ../../crates/top-clio/src/lib.rs#L94-L97
[DSPP Appendix I notes]: ../../crates/top-dspp/src/lib.rs#L248-L258
[drive]: ../../crates/top-machine-tdo/src/drive.rs
[OperaFS]: ../../crates/top-content/src/disc/operafs.rs
[PBUS]: ../../crates/top-machine-tdo/src/pbus.rs
[firmware]: ../../crates/top-content/src/firmware/tdo.rs
[top-time]: ../../crates/top-time/src/lib.rs
[bus]: ../../crates/top-bus/src/lib.rs
[A/V]: ../../crates/top-bus/src/av.rs
[guest]: ../../crates/top-bus/src/guest.rs
[observe]: ../../crates/top-bus/src/observe.rs
[snapshot]: ../../crates/top-state/src/snapshot.rs
[codec]: ../../crates/top-state/src/codec.rs
[Mega CD]: ../../crates/top-core/src/mcd/mod.rs#L2535-L2542
[composition]: ../../crates/top-core/src/exec.rs
[host API]: ../../crates/top-host-api/src/lib.rs
[architecture lint]: ../../tools/arch_lint.py
[Clean-room policy]: ../process/CLEAN-ROOM.md
[hacks policy]: ../process/HACKS.md
[unknowns index]: ../unknowns/INDEX.md
[hardware lab queue]: ../unknowns/HARDWARE-LAB-QUEUE.md
