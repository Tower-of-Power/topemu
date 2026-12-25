<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0033 — PC Engine family

- Status — Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below.
- Date — 2026-12-21.
- Scope — M-PCE (#854), native `System<Pce>` architecture and implementation gates.
- Basis — The five in-tree device/board specs listed below. No reference emulator source was consulted for this decision.

## 1. Composition and ownership

Resolve a closed `PceProfile` from independent base, physical region strap,
CPU/PSG revision, rear or internal expansion, slot occupant, boot firmware and
input topology. Construct one `System<Pce>` from that resolved descriptor.
Use the by-part rows in the board spec as the loader's admission table.
Reject incompatible parts or unresolved mandatory firmware before building
the machine. Treat the boot ROM hash and board selection as independent inputs.
Strip the recognized copier header before normalizing wire byte order.
Apply the selected patch, hash the final CPU-order image, and construct
aliases from the actual size and resolved mapper.

| Base part | Strap | Work RAM | Video | Expansion |
| --- | --- | ---: | --- | --- |
| PC Engine, CoreGrafx, CoreGrafx II | JP | 8 KiB | One VDC and VCE | Original interface or external Super CD |
| TurboGrafx-16 | US | 8 KiB | One VDC and VCE | TurboGrafx-CD dock |
| Shuttle, GT, TurboExpress | JP / US as fitted | 8 KiB | One VDC and VCE | No CD |
| LT | JP | 8 KiB | One VDC and VCE | Original interface directly or Super CD via PI-AD18 |
| SuperGrafx | JP | 32 KiB | Two VDCs, VPC, one VCE | Original interface via RAU-30 or external Super CD |
| Duo, Duo-R, Duo-RX, TurboDuo | JP / US as fitted | 8 KiB | One VDC and VCE | Internal Super CD-class unit |

All rows have one controller socket. Use documented chip fits as defaults
and preserve explicit fitted revisions in identity (U-1650). Ordinary
work RAM mirrors through F8–FB. SuperGrafx uses four consecutive 8 KiB
pages. Each VDC owns its own 64 KiB VRAM and 512-byte SATB. The VCE owns
512 palette words. The VPC owns the windows, priority and ST target. Wire
the two VDC IRQ levels with OR to IRQ1. A status read clears the addressed
VDC's sources only. CD drives IRQ2. The CPU owns the timer request.

An installed CD interface provides its own 64 KiB work RAM at pages 80–87,
2 KiB backup RAM at F7 and 64 KiB ADPCM RAM. A backup-only expansion
provides the F7 device and gate. CD or backup presence survives a locked
gate, empty tray or game HuCard boot. One resolved provider supplies the
192 KiB aperture at 68–7F where fitted. System Cards 1.x/2.x on original
interfaces supply firmware. Super System Cards and Arcade Card Pro supply
firmware and the 192 KiB on original units. The Pro card takes the aperture
on a Super CD-class unit as well. External Super CD and Duo supply firmware
and the 192 KiB when the slot is empty or contains Arcade Card Duo.
Pro and Duo Arcade Cards each supply their own 2 MiB DRAM through indirect
ports. Games Express uses its own slot firmware and the installed unit's
storage. A ROM-bearing game or backup card takes the boot ROM aperture.
Use the board/CD specs for remaining decode and firmware roles. Each RAM
above has its own storage and identity even where one physical chip backs
two apertures. LD-ROM² uses a PAC profile and a separate transport cut.
Audio/video transport and any additional clocks from that cut require a
profile and grid proof before admission.

Games Express blue and green boot from the linear HuCard slot on a Japanese
PC Engine with IFU-30, a Super CD-ROM² add-on or a Japanese Duo. The card
mirrors its ROM through bank 67. The unit owns CD work RAM and backup RAM.
Super CD and Duo also retain the onboard 192 KiB aperture and its enable
gate. TurboGrafx-CD, US base or strap, a non-linear mapper, an empty expansion
bay and competing slot occupants are outside this profile. Synthetic
witnesses cover both cards on each of the three units. Commercial boot
compatibility remains U-1673.

For desktop CD wiring (#570), use the PC Engine CD branch of
`apps/top-app/src/launch.rs::stage_selected_disc` after family selection.
Read `DiscEvidence::pce_cd` from `top_content::identify_disc` or
`probe_disc_file` and pass it with the fitted `PceProfile` and `CdUnit`
and the user's firmware bytes to `top_content::pce::resolve_games_express`. The
resolver checks board support and selects the role by normalized length and
SHA-1. It reports conflicting licensed and Games Express evidence. Pass the
resulting board and ROM to `top_core::pce::cd::CdBoot` with the admitted disc
manifest and optional BRAM, then construct the system with
`System::new_pce_cd`.

Units without kernel or disc types live outside the core: cards in
`crates/top-cart/src/pce/card/`, the other units in `crates/top-pce/src/`. The
owners below keep their contracts there.

| Owner under `crates/top-core/src/pce/`, or the named crate | Contract and cut |
| --- | --- |
| `mod.rs`, `board.rs`, `top-pce` `profile.rs` | #514 composition exports, resolved parts, reset and fixed resource table. Keep the hardware spec in the `board.rs` header. Later profile additions use per-part constructors. |
| `decode.rs`, `cpu_bus.rs`, `run.rs`, `top-pce` `decode.rs` and `port.rs` | #514 physical routing, CPU adapter, phase dispatch, timestamping, output and observer hooks. Decode selects a slot/device or open bus. Each target owns the register semantics. |
| `state.rs`, `debug.rs` | #514 traversal and validation, cut/identity, common probe/space registration. Each sibling device supplies its own scalar, block and inspection methods. |
| `top-cart` `pce/card/mod.rs` | #514 closed slot enum and linear mapper, #519 extended normalization, SF2 and Populous in sibling mapper files. Slot owns cartridge register latches, RAM, banking and physical-to-storage attribution. Normalize in `top-cart` with `top-content` identification. |
| `top-pce` `video/mod.rs` | #514 device adapter, `video/single.rs` #530 VDC/VCE wiring, `video/supergrafx.rs` #547 extends topology. `top-huc6270` owns chip sequencing, display/DMA slot rules and machine-independent register/state interfaces for reuse by PC-FX. VCE clocks both VDCs. VPC chooses a palette index before the VCE converts it. |
| `top-pce` `sound.rs` | #514 routing and timed sink, #536 adds `top-hucpsg` plus `top-audio::pce`. PSG shares the CPU package in hardware and owns independent state in the core. |
| `top-pce` `input/mod.rs` | #514 single digital pad and port latch, #568 implements tap, Avenue and mouse in sibling files. A serial memory accessory intercepts SEL/CLR and composes with the downstream device here. |
| `top-pce` `expansion.rs`, `cd.rs`, `cd/board.rs`, `cd/audio.rs`, `ld.rs` and `tennokoe2.rs` | #514 expansion interface and absent implementation. #555 adds transport, CD-DA and BRAM, with subsequent ADPCM and Arcade cuts in `cd/adpcm.rs` and `top-cart` `pce/card/arcade.rs`. Keep merged CD spec headers. The expansion owns its IRQ and page/port claims. |
| Outside the core | #539 owns `top-session/src/pce.rs` and `pce/{state,video}.rs`, prepared content and driver routing in `top-runtime`, and `top-run`. Reuse existing rewind, run-ahead, movie and I/O services. |

### What #514 lands

Land a complete, synthetic-ROM-bootable first profile with linear decoding,
8 KiB mirrored WRAM, CPU reset and mapped vectors, on-chip I/O/IRQ wiring,
single digital pad, absent expansions, deterministic field clock and timed
silence. Until #530/#536 the video adapter implements timing, a full blank
raster and the fixed video wait with permanent slot readiness. The
sound adapter accepts PSG writes with no output change. Admit these defaults
to synthetic CORE1 fixtures only. The video/audio device cuts qualify
guest compatibility.

Give each device the internal operations it needs from `read`, `write`,
`peek`, `reset`, `next_edge`, ordered `service`, `irq_level`, scalar
save/validate/restore and stamped block visitation. Use concrete enum arms
and split borrows. Typed results carry
driven/open-bus values, any selected physical storage key and byte lane,
and named events. Land routing for the slot pages, F7 and FF I/O even when
the selected expansion supplies no decode. Land one video topology dispatch
for MMIO, ST target, contention, region/field timing, IRQ1 and spans. Land
one sound dispatch for PSG writes, source transitions and PCM, and one input
dispatch for pin writes and reads. Put the empty implementations behind
these calls so subsequent cuts change their device dispatch arms and local
state descriptors. Keep state/observer traversal and tick ordering in #514,
outside mapper, video, audio and input implementations. Include stage
counters for board service, CPU, video, sound, input and expansion, with host
instrumentation through the existing performance facets.

## 2. Clock grid and limits

Allocate `DomainId::Pce = 13` on the ADR base. Recheck the next free
append-only discriminant when this ADR merges, then implement the allocation
in #514. Use the same `PceTimebase` for both region straps and through
CD installation. The board nominal master is exactly
`M = 236,250,000/11 Hz`. Since 236,250,000 and 11 are coprime, a
whole-number ticks/s grid must contain 236,250,000 as a factor for
master periods to be integral. The exact audio and sector rates add
44,100, 48,000, 32,000 and 75 Hz. Their LCM is
`2^8 × 3^3 × 5^7 × 7^2 = 26,460,000,000 Hz`.
One master period is `Q = 1,232` reference ticks.

| Clock or phase | Period or placement in reference ticks |
| --- | --- |
| Master, subcarrier | `Q`, `6Q` |
| CPU fast, slow, video contention retry | `3Q = 3,696`, `12Q = 14,784`, `3Q`. CPU speed changes at the CPU-defined phase. The timer/CD service base is independent of CPU speed. |
| Timer prescaler | `3 × 1024 × Q = 3,784,704`. Start/reload the prescaler as specified on an enable transition. |
| VCE dot, DCC 0/1/2/3 | `4Q / 3Q / 2Q / 2Q` respectively, meaning four alternative periods. Latch events and DMA credit use the VDC interval's effective divider. |
| Line and stock fields | `1365Q = 1,681,680` per line, `440,600,160` for 262 lines and `442,281,840` for 263 lines. Master-count offsets, including the RCR minus-one and /HSYNC at 1128, are integral. |
| PSG | `6Q = 7,392`, phase from power-on. Wave periods, noise, and the LFO multiply that period by integer counters as defined in the PSG spec. |
| ADPCM | `826,875 × d`, with `d = 16 - ($180E & 15)` for all 16 divisors. Use the reference initial effective `d = 1` before the first write, even with zero readback. |
| CD-DA and sectors | 44,100 Hz is `600,000` per frame, and 588 frames are `352,800,000` (75 Hz). Keep the specified data-sector countdown of `286,363Q` and its service rounding. This countdown is one nominal sector floored to whole master clocks. |
| CD/ADPCM service and slots | `3Q` service, ADPCM RAM `72Q` cycle with phase offsets `0,18Q,36Q,54Q`. ACK, seek, REQ, latch, fader and DMA integers in master clocks multiply by `Q`. A millisecond is 26,460,000 grid ticks before any specified master-clock truncation. |
| Canonical stereo output | 48,000 Hz, `551,250` ticks. Boundaries `B(i) = i × 551,250` from power-on. |

Start phase origins at the specified power, reset, request or register
effect edge. Every divider multiplies an exact period above. Every
integer offset adds or subtracts a multiple of the corresponding period.
Derive a service-published edge at the first qualifying `3Q` service
using the device's phase/credit and comparison rule. Keep exact residual
phase. In particular use `600,000` as the CD-DA accumulator threshold
instead of the reference's integer 487-master-clock approximation and
publish on the first service that reaches it. Preserve service
quantization, seek-before-playback, pause and 588-sample sector/subcode
sequencing. This implements the required exact nominal 44.1 kHz cadence
with bounded publication latency below `3Q`, and deliberately changes
long-run phase versus the rounded oracle (U-1675). Keep its explicit
mechanical delays and other service-count policies. On each eligible
ADPCM service add `3Q`, compare against the effective period and subtract
one period on a nibble. A divider write keeps the residual and affects
the next service. After a large shortening the saved residual can exceed
the new period. Service at most one nibble per edge. There is no second
clock domain, float resampler phase, or fractional oscillator state.

`u64::MAX / 26,460,000,000 = 697,155,860` whole seconds (over 22 Julian
years). Reserve `u64::MAX` as the sentinel and use the exclusive live
horizon `H = u64::MAX - 26,460,000,000` (one second of headroom for
in-flight local arithmetic, over 22 years from cold power). No rebase or
wrap. Check addition, multiplication, alignment, conversions and source
deadlines, including events with offsets greater than the headroom.
Construct or validate products in `u128` before narrowing, reject a
run/input/load that would schedule an unrepresentable live deadline,
and return a deterministic horizon error before committing the issuing
operation. Use quotient/remainder or checked alignment for `next_edge`.
Split host requests at admitted deadlines, never by unchecked cast to a
CPU budget. Compute and verify the LCM/period divisibility, phase bounds
and field/stem area bounds in construction or compile-time assertions.

| Shared boundary | #514 contract |
| --- | --- |
| `top-time/src/lib.rs` and `pce.rs` | Append `DomainId::Pce`, `Time::pce`, and checked `PceTimebase` helpers using wide clocks per ADR-0031. Reject foreign domains at API/decoder ingress. Comparing foreign times internally is a programming error (ADR-0016). |
| `top-state/src/codec.rs`, `snapshot.rs` | Accept the discriminant in the scalar codec and in snapshot `get_cut`. Keep the scalar and snapshot wire grammars. Check domain and live edge against the composition before loading. |
| `top-bus/src/observe.rs` | Decode the same tag in `domain_from_u8`. Carry it on events, pins, grants, stops and probes. Reject invalid and foreign-domain entries before admission. Preserve existing domain tags, including the distinct decoder rules for Drive. |
| Host/session | A missing input timestamp means the present cut. Reject past/foreign/out-of-range input and preserve acceptance ordinal on ties. Propagate the domain through movies and stop reports. |

## 3. Scheduling and bus effects

Use a single conservative deadline scan for Play and Exact. In the first
implementation schedule the master lattice, plus host edges, PCM and other
off-lattice deadlines. Use `Deadline` and typed `DmaChannel` descriptors
from ADR-0032. The minimum wakes the scheduler. Service the ordered list
against live device state. Assign masters with
`register_masters!(PceMaster { Cpu, Video, Cd })` from #514. Both VDCs,
display fetch, SATB and VRAM DMA use Video for accounting, identified
individually by device/channel keys and instance paths. CD-to-ADPCM uses Cd.
Only fitted channels can wake. Use one fixed Global Exact table. Bind the
table fingerprint and profile-specific decode separately in machine identity.

Each VDC has an independent word bus. On its bus, display fetch owns its
defined slots and SATB beats take priority over VRAM DMA during eligible
quanta. A VRAM port access retries its owning VDC's slot in 3-master-clock
steps after any fixed CPU read wait. Keep a pending port access, its minimum
delay, phase credit and DMA latch in device/CPU continuation. CD wire and
ADPCM RAM are separate from CPU memory and either VDC's VRAM. CD DMA waits
for REQ, byte delay and the ADPCM write latch. It reserves that latch and
uses the local RAM slot, with ACK and write completion separately dated.
CPU memory cycles continue independently. Use ADR-0032's `SharedBus` projection only
for a resource that actually arbitrates one CPU and one held DMA grant.
A single projection across all PCE resources would incorrectly serialize
parallel VRAM and ADPCM activity or wait for the wrong CPU cycle. Keep slots,
retry and outstanding effects in their respective owners.

### CPU adapter for #505

The in-flight `top_huc6280::Bus` has `advance(u32)` in master clocks,
`lines()`, `read(Access) -> Read`, `write(Access)`, `fixed_wait`,
`contend`, `decode_io` and `observe(Transfer)`. Keep `decode_io = true`.
Consume CPU-provided `Target::Mapped { logical, physical }` or
`VdcPort(0|2|3)`, keeping access kinds, including block reads/writes and
dummy reads. The CPU owns MPRs, the I/O latch, timer and IRQ mask.
The baseline routes block-source reads through the ordinary mapped
register path, including the on-chip groups and their mirrors. Preserve
the BlockRead qualifier for U-1605 and check its sentinel-buffer witness
at the internal I/O, video and CD boundaries. Board port reads supply
the external controller value including strap and presence bits. Forward external PSG
and controller writes once. Use `Access::video_wait(speed)` once per
video access, before reads and after writes. Supply VDC readiness through
`contend` without doing the effect there. `observe` is the single
transfer callback, including CPU-internal accesses. Nominal IRQ sampling
and the extra post-write sample belong to the CPU, along with timer
priority/recheck and block transfer retirement.

Use the CPU's budgeted `step`, `pending_access` and exposed phases.
Initially issue at most one master clock of timed budget per scheduled
CPU endpoint, and drain legal zero-budget phases there. Keep the board
cursor and the CPU's last processed master edge separately, including
the pre-effect state at a cut exactly on a master edge. Leave the CPU step ending
at an exclusive cut pending. When that endpoint is
admitted, finish device service and publish the pins first. `advance(1)`
consumes the staged master interval once, and `lines()` sees the current
pins when it returns. A non-master cut can leave less than a full master
clock of board progress ahead of the CPU. Preserve the cut at its exact tick.
The cold reset bootstrap vector reads are CPU-owned and take place once
when reset is admitted. No timed CPU work advances on a zero-budget call.

### Tie order revision 1

All timestamps below are on the PCE grid. A stage only runs when due.
Use stable instance order VDC0 then VDC1 for otherwise independent events.

| Order at tick t | Effect |
| --- | --- |
| 0. Cut and admission | Stop/recover before the entire tick when required. Otherwise admit stamped host changes in acceptance order. Reset invalidates superseded deadlines and takes precedence over old grants, pending writes and starts. |
| 1. Close old output | Integrate held audio over the elapsed half-open interval. Publish a due 48 kHz pair from the old area at t. Complete preceding video work before transitions. |
| 2. VDC slots and DMA | Finish due pre-transition fetch/slot work. Service the existing eligible SATB or VRAM DMA beat in that order. Resolve a pending CPU-VRAM slot against the pre-transition quantum, including any DMA that just used it. Keep the result for the later strobe. The last occupied beat still owns its quantum. Uncontended registers need no slot. |
| 3. Raster and video starts | Advance horizontal/line phase, perform timed RCR compare or VBlank delivery, open/close DMA windows and arm SATB as specified. A SATB armed here first accrues credit on a following eligible service quantum. Latch the new dot, run the VPC if present, resolve VCE colour and publish any due span sample. |
| 4. CD/ADPCM | Expire ACK, process scheduled phase/REQ transition, then sector availability and settle the wire. Advance ADPCM playback nibble, then pending RAM read, pending RAM write and new DMA requests. Advance CD-DA and subcode last. IRQ2 reflects their new levels before the CPU samples. |
| 5. PSG and IRQ pins | Advance due PSG ticks with old controls, gather VDC IRQ1 and CD IRQ2 and expose them to the CPU. The CPU advances its own timer at the timed step and takes its specified sample. |
| 6. CPU effect | Apply the ready mapped/direct strobe once. BR/BW use ordinary ordered register effects while retaining their access kinds. A port write can change future slots, palette, VPC, fader or rate immediately from this effect, after any device work already done at t. Report IRQ changes caused by the effect at t without resampling the nominal cycle. A video write's later post-wait sample follows the CPU spec. |
| 7. Finish | Advance CPU phase/retirement and arm future deadlines. Emit effects/probes in phase order. ST0/ST1/ST2, block byte progress and IRQ acknowledgement retain distinct observable roles. |

In step 2 keep the already-earned slot result if a coincident raster event
changes the window in step 3. A read of VDC status can see an IRQ flag
set in step 3, independent of VRAM slot ownership. The chip spec's
pre-transition quantum and HDS delivery rules take precedence over a
generic CPU-first or VBlank-first DMA priority. CD's internal order is
likewise a wire/device rule.

Qualify each witness with the competing action on the previous, same
and next eligible edge, and with exclusive cuts at grid ticks t−1, t
and t+1. CPU strobes cannot be injected at impossible sub-master phases.

| Competing events | Before / tied / after expectation |
| --- | --- |
| CPU RCR write vs comparator | Before can match new compare. A tied or later write leaves that comparison using the old value. A subsequent status read sees the latched result. |
| VDC status read vs VBlank delivery | Before clears old flags only. Tied and after can read and clear the new flag. When the nominal IRQ sample ties, the newly delivered level was sampled before the clear. |
| VRAM CPU access vs last DMA beat or display reservation | Before/tied retry while owned. The first later free quantum may apply once. A BR/BW remains pending at the same microphase, with one observed transfer and no lost byte. |
| DVSSR high vs VBlank | Before arms this delivery. Tied and later writes arm the next delivery absent a separate repeat request. Check first and 256th word, DMA completion IRQ and pending source after restore. |
| PSG register write vs PSG tick | Before advances with new control. Tied and later writes advance with old control. The tied write changes held level for the following output interval. |
| ADPCM divider write vs due nibble | Before tests the new period against saved credit. Tied and later writes emit the due nibble at the old period. Recheck residual after shortening and same-edge ADPCM RAM read/write order. |
| CPU read/auto-ACK vs data sector | An early read sees the prior bus state. A tied or later read can observe the new REQ and byte if delivery proceeds. Check ACK, D6, IRQ2 sample and delayed ADPCM latch ownership. |
| Palette or DCC write vs due dot/line boundary | Before can affect the pending sample/next period per the VCE latch rule. A tied dot uses old colour and the tied rollover uses old N. A D2 write before final rollover may add or remove a line. A line already in progress completes. |

### Stops, replay and batching

Apply ADR-0013 exclusive cuts. A stop-before uses the candidate start
edge. Stop-after records the actual effect and returns the canonical
exclusive successor cut, with all earlier and tied effects retained
in order. Restore the anchor for provisional execution. Retain only
observer, native span, PCM and host-effect prefixes strictly before the
winning cut. Treat field completion metadata at a tied boundary once,
as in ADR-0013. Reissue pending effects at the resume edge, consuming
each matching resume key once. A later identical site can stop again.
A debug mutation invalidates affected keys. Stop sites report the role,
source, actual tick, tied reasons and canonical cut.

Use one Inspect multiplexer in the session for probes, history and stops.
Plain Play avoids debug journals and recovery anchors used purely for
armed debugging. Initially Play, Exact and armed runs drive the same
device phases through the same scheduler. Permit batching only once
straight, split, restored and armed streams agree at common cuts,
including observations, A/V, independent fixture values and state roots.
Plain Play now batches: the CPU runs alone up to the next edge at which a
device can move its pins, and the VDCs and VCE catch up at that edge, at a
video port access and at the cut. Observed runs keep the master lattice.
Never confirm durable writes from a provisional pass or a mid-field stop.

## 4. Native video and presentation

Tap the digital VCE output. Add the next available AV `SourceId::PceVce`
and classify it as a legacy `PixelCode` layout in ADR-0030's
`uses_rgb888`. Preserve the 9-bit GRB word in bits 0–8 (B 2–0, R 5–3,
G 8–6), active-path monochrome in bit 9 and active picture in bit 10.
Bit 18 marks electrical blank with zero data/attributes, and bits
24–30 carry the VCE tag. Border is driven colour with bit 10 clear.
Use zero for other bits. After VPC selection the canonical stream still
has one VCE source and an empty select track. Both VDCs' layer data,
palette indices and VPC winning source are optional debugger attribution,
outside the canonical word.

Emit full progressive raster spans with actual dot start and period as
u64 per ADR-0031, using the external line origin. Flush pending output
before VCE writes and retain each scheduled interval's timing when DCC
changes. Start a new span when the next interval has a different period or
a discontinuity. A palette write changes the following lookup, including
the intermediate word between low and high lane writes. The sink may
coalesce adjacent fragments of equal period, preserving code order, so
split/restore paths produce identical canonical bytes. Keep true blank,
border and active codes. At constant DCC the line emits floor(1365/d)
complete dots, with any trailing master interval outside the span.
For a split line clip at the external line limit. The current stock
line-relative starts and periods fit u32, so use shared `Field::digest`
and ordinary VID2. For future wider profiles let it select VID3 under
ADR-0031. An incomplete/overflowed field has no digest. No PCE-specific
hash grammar is needed because span edges, complete line count and VCE
codes cover the digital contract.

Anchor a field at real VCE line-zero rollover. Predict using current N,
and reconsider after each D2 effect or line boundary. Stop at the actual
rollover with the next line's effects due there. A prediction can extend
as far as `263 × 1365Q` from the last rollover. The same cut drives audio,
input replay and pacing. Qualify 262→263 and 263→262 before, on and after
the last rollover, including a write while line 262 is already in flight.
Line 256 is a viewport milestone only. Use actual elapsed ticks for host
pacing and the exact fixed-mode ratios when steady (1,125,000/18,733 Hz for 262
lines and 2,250,000/37,609 Hz for 263).
Expose post-validation field timing changes at the session boundary.
Both stock modes are progressive with the same horizontal geometry.

`top-session` resolves the canonical surface to 1365 columns at one
column per master clock and the actual number of lines. Fill each
half-open dot interval by holding its sample, clip at raster end and
fill uncovered intervals with blank. Resolve native 3-bit components as
`floor(255 × c / 7)`, then active-path monochrome as
`floor((299R + 587G + 114B) / 1000)`. Map blank to black. Use pixel aspect
`5:16` for one master-clock column at one scanline high. This is the
digital presentation convention of a 256×240 slow-dot picture fitted to
4:3 (1024 master columns for that picture). A d-clock dot has aspect
`5d:16` without changing the surface. It defines repeatable host geometry,
independent of analog display calibration or a mid-line clock-mode write.

Crop revision 1 uses half-open master columns `[120, 1336)` and
lines `[14, 256)`. This fixed rectangle is the union of the spec's
three reference lateral overscan apertures converted to master columns.
It preserves each mode's visible content on mixed-divider lines without
position-dependent stretching. A full-raster view and alternate display
crops are presentation choices. Hash the native stream, independent of
the crop, rescaling, analog enhancements or host frame drops. Pin a
mixed-rate line, tied palette mutations, SGX selection and both field
lengths before exposing the profile's host geometry.

## 5. Canonical sound

Implement `top-audio::pce` mixer revision 1, with separate left/right PSG
and CD-DA and one ADPCM stem wired equally to both channels. The profile
key is (fitted PSG revision, output path, mixer revision). The output
path follows the fitted interface across System Card changes. In mix order
normalize signed samples with truncation toward zero:

| Source / profile | Normalization and gain |
| --- | --- |
| HuC6280 PSG | DAC offset 0 in the chip, normalize each raw side with `raw × 32767 / 47430`. |
| HuC6280A PSG | DAC offset 16 in the chip, normalize each side with `raw × 32768 / 24480`. |
| HuCard / backup-only output | PSG coefficient 100000 in units of 1/100000, CD paths silent. |
| IFU-30 rear stereo, TG-CD dock, external Super CD, Duo variants | PSG 67800, CD-DA 50000, ADPCM 42735 in the same units. Distinct routing profile IDs retain the fitted output identity. Use the digital fallback pending U-1674. |
| CD-DA | Use the signed 16-bit pair directly, upstream of fader and host gains. Meter/latch still reads the upstream sample. |
| ADPCM | Use `(predictor - 2048) × 10` while playing, following the primary digital scale with all 12 predictor bits. A first nibble of 7 produces 300 before gain. Use zero when inactive. |

Use the CD specification's linear fader on its selected stem. For
mixer revision 1 evaluate it at source updates, fader writes and the
start of each canonical PCM interval. For origin `o`, duration
`D = 100 × (536931Q or 1288636Q)`, multiply the selected signed level
by `max(0, D - (t-o))/D` with integer truncation toward zero. A disabled
fader has unit gain. Keep the arithmetic synchronous with emulated time.
This pins a deterministic sampled gain for the mixer. The CD controller
retains its own live origin and mode. Never apply analog IFU voltage-node
coefficients directly to normalized PCM.

Integrate each held weighted stereo sum over `[B(i), B(i+1))` using i64
area. The pre-filter bound per side is
`(32768 × (67800 + 50000) + 20480 × 42735) × 551250 < 2^53`.
Divide the area once by `100000 × 551250`, truncating toward zero.
Apply the shared first-order DC-block form per side with
`y = x - x_prev + trunc(64768 × y_prev / 65536)`, all i64 until the
final signed i16 saturation. This pins the same coefficient as ADR-0029
for repeatable DC removal across both DAC revisions. Start the filter
history at zero on cold power. Preserve the 48 kHz origin and filter
history across a guest reset. Update held stems when devices reset.
Store area, held weighted sum (or the equivalent held stems),
last integration edge, next sample index/deadline and filter history.
Reject invalid area/filter ranges and phase combinations before restore.
Emit stereo under ADR-0005 AUD1, with period 551,250. Per-channel mute,
scopes, volume and analog processing affect presentation only. #536
qualifies DDA, balance/attenuation, wave writes, noise, LFO and both
DAC revisions before using commercial audio as evidence.

## 6. State, identity and persistence

Use ADR-0003 `Synced`, `Stateful`, `Slot`, `Positional` and `File`.
The File root chunk tag is `PCEB` inside TOPS. Put the family positional
tag `PCEP` in the positional layout description inside the shared TOPP
contract. Keep both envelope magics. Start behaviour epoch 1 per admitted
profile. The fingerprint includes the part tuple, region strap, CPU/PSG
revision, board decode/mapper choices, controller and accessory topology,
firmware role and normalized hash, content/normalized disc manifest hashes
and ordered patch digests, timing/tie/video-tap/mixer revisions, active
enhancements, power-on fill policy and recorded boot seed. Start with the
spec's deterministic cold fills. Bind media by immutable digest. Manifest entries are independent of tray position. Save the mounted identity and tray state as live state. A later renderer
crop choice is presentation metadata.

All table paths are four ASCII bytes, keys are local unsigned bytes and
start at 1. Visit in (path, key) order. Use explicit scalar codecs and
stamped blocks per the shared wire contract. Append lock rows when codecs
land. Immutable ROM, firmware and discs are
supplied externally by digest. No pointers or derived mapping tables are
saved.

| Chunk / initial version | Instance path | Owner and continuation / block keys |
| --- | --- | --- |
| `PCEB` v1 | `PCE0` | #514 board. Canonical cut via shared envelope, CPU/master service cursor and phase, host queue and ordinal, pending reset, pin/grant stamps where board-owned. Key 1 WRAM (8 or 32 KiB). |
| `6280` v1 | `CPU0` | #505 existing CPU codec. MPRs and I/O latch, sampled IRQ, timer and prescaler, speed, remaining phase/waits, outstanding access and block transfer byte/addresses/count. |
| `PCCA` v1 | `CARD` | #514 slot type and linear board, #519 appends versions for mapper layouts with bank latches and card gates. Key 1 Populous RAM, key 2 Tennokoe Bank SRAM, when populated. |
| `PCIO` v1 | `INPT` | #514 port/SEL/CLR and pad levels. #568 appends versioned topology continuations (tap index, Avenue phase/turbo, mouse packet/deltas/timeout). |
| `PCMB` v1 | `MBAS` | Memory Base path, detector/payload/serial progress and prior pins. Key 1 128 KiB accessory RAM. |
| `PCVT` v1 | `VIDT` | #514 board raster lattice and output cursor: line/field number, starts, phase, due wrap and advancement deadlines. #530 keeps the board timing instance, with chip registers in chip chunks. |
| `6270` v1 | `VDC0`, `VDC1` | #530/#547 chip registers, SATB/VRAM DMA phase/credit, slot/prefetch/CPU-VRAM latches, timing thresholds, partially fetched BG/OBJ and IRQ. Key 1 VRAM, key 2 SATB. Reuse the same chip layout twice. |
| `6260` v1 | `VCE0` | #530 control, palette index, divider/phase, pending native dot and output progress. Key 1 palette (512 words). |
| `6202` v1 | `VPC0` | #547 windows, region/priority state and ST target. |
| `PCPS` v1 | `PSG0` | #536 fitted PSG revision, registers, cursors, counters/noise/LFO and held chip data. Key 1 waveform RAM (6 × 32 five-bit entries stored as bytes). |
| `PCMX` v1 | `MIX0` | #514 mixer timeline and silent accumulator defaults, #536 real source/mixer/filter continuation using this layout if exact. Append a version for layout changes. |
| `PCBR` v1 | `BRAM` | #555 / backup expansion: BRAM gate. Key 1 dense 2 KiB working bytes. Writer generation and detach are outside machine state. |
| `PCCD` v1 | `CD00` | #555 drive phase/wire/IRQ/ACK/deadlines, FIFO, position/disc IDs, seek, CD-DA and subcode phase/pipelines, fader and meter. Key 1 CD work RAM, key 2 fixed staged sector data if stored as a block. |
| `PCAD` v1 | `ADPC` | ADPCM control/rate/addresses/counters, slot deadlines, nibble/decoder state, buffer and DMA/ACK transfer progress. Key 1 sample RAM. |
| `PCSR` v1 | `SUPR` | Resolved Super RAM provider state. Key 1 192 KiB aperture storage. |
| `PCAE` v1 | `ARCD` | Arcade indirect-port register/ALU state. Key 1 2 MiB DRAM. |
| `PCLD` v1 | `LD00` | NEC PAC input and output latches, shared pickup and seek, picture/field continuation and analog audio controls. Ordered LD side identities bind all three streams. CD bus and RAM retain the existing paths. |

`Slot` keeps same-lineage scalars and page stamps at an exclusive cut.
`Positional` is fixed-size for the resolved topology and requires an
exact machine/schema match. `File` checks the compatibility identity
first and validates lengths, checksums, versioned chunks and stable
instance paths. Required instances and blocks are a manifest derived
from that saved profile. Stage the whole load and validate domain,
horizon, guest indices, phase/residual bounds, pending effects, queue
and media references before touching live RAM, scalar state, output,
observer cursors or persistence. Correlate in-flight CPU phases with the board cursor. Validate DMA address/range, slot and byte/nibble latch, VCE divider/phase and line, and PSG and mix deadlines. File at a
mid-field cut without a matching host prefix starts with an incomplete
field. Slot restore and rewind share retained prefixes when available.
Movies record timed host input/reset/tray events by acceptance ordinal.

Append family rows in `schemas/pce.lock`, and shared chip rows in
`schemas/shared.lock` for `6280`, `6270`, `6260`, `6202` and `PCPS`.
Pin layouts and behaviour identities in `standalone_ids.rs`. Add device
instances for new profiles without inserting them into an existing
profile's manifest. A base state stays loadable on its original profile
after SuperGrafx, CD or Arcade support lands. Loading one into a
different topology fails atomically. Adding new mapper, input or
expansion variants must preserve older profiles' encoded tag, layout
and identity where their semantics match. If an existing layout changes,
append its next chunk version and retain a File decoder that lifts the
old fields losslessly when possible. A genuine timing/semantic change
for that profile requires a new epoch. The provisional blank/silent
CORE1 profiles have their own synthetic identities, distinct from real video/audio profiles. Review the epoch, Exact table fingerprint,
lock rows and identity goldens together for changes to master registration
or resource tables. Keep other families' goldens byte-identical.

### Shared save ownership

Use one 2 KiB shared BRAM per resolved physical console/backup provider
and region strap. A firmware or game change on the same hardware, a
locked aperture or an empty drive keeps the same key. At cold power use
a valid dense image if present. For absent storage initialize the
board-spec header and zero remainder. Report unreadable or wrong-sized
images before replacement. The guest controls the BRAM gate and format.
Tennokoe Bank and Memory Base have their own physical-accessory storage
keys and lengths. Populous, CD work, ADPCM, Super RAM and Arcade DRAM
are volatile.

Apply ADR-0016 and the `ngcd_card.rs` generation contract to shared
persisted working images. The host offers immutable newly confirmed
generations to an atomic writer under a per-key lock. Acknowledge only
the generation actually published. Retry from confirmed bytes and
retain newer pending offers. Rollback, speculation, reverse step and
mid-field stops hold no writer authority. A user restore whose bytes
differ from the current shared image loads a session-private working
copy for the remainder of that session. A conflicting external save
generation also detaches before replacing the file. Keep the detach
flag outside File, Positional and Slot. While detached, export the
primary mirror for libretro SAVE_RAM and never import that mirror
over the private working bytes. Notify the user on detach. Reopen to
resume the shared primary. Test game A → game B confirmed write →
load A's old state → play/unload and verify B's durable bytes and
generation.

## 7. Debugger and integrity

Expose stable debug IDs with the scope, permissions and native units
below. Register each space only when fitted. Map alias reads and
last-writer queries to the underlying (instance, key, offset, lane).

| Space | Address and interpretation |
| --- | --- |
| CPU logical / physical | 16-bit logical bytes via current MPRs and 21-bit physical bytes via actual decode, with region and read/write role. Expose MPRs, I/O latch, timer and raw/masked IRQ state in typed CPU views. |
| Board RAM and boot/slot | Linear offsets in WRAM and normalized ROM, independent CD work/Super RAM and BRAM spaces. Show gate state alongside BRAM. |
| Mapper | Per-mapper bank/register view, resolved ROM offsets, raw Populous/Tennokoe RAM and Arcade DRAM. Map Arcade's data port without auto-increment in peeks. |
| Video | Each VDC's registers, VRAM and SATB in 16-bit word indices with byte lanes, plus VCE registers and palette in native indices and VPC priorities, windows and ST target. Full raster lines 0–262 need at least nine bits in host stop data. |
| Sound / input | PSG register/state and six waveform banks, due/held native stems, plus controller pins, tap index, pad/mouse/serial transaction state. |
| CD | Register and FIFO views, read-only disc sector/subcode position, wire phase/REQ/ACK, ADPCM address space and decoder. Peeks never consume FIFO data, acknowledge or close BRAM. |

Expose instruction start/retire, IRQ sample/accept and handler entry,
bus request/grant/strobe/retry or open bus, logical/physical access and
MMU changes, block-byte phase, raster/field boundaries, palette and
divider effects, RCR/VBlank, sprite hit/overflow, SATB and VRAM DMA
beats/completions, PSG changes, controller pin edges, CD commands and
phase/sector/IRQ events, ADPCM slots and nibbles, and CD-DA sample
position. Use separate request and effect sites and distinguish pre-
from post-effect cuts. Debug inspection never clears video status,
increments a palette or Arcade port, shifts input, or mutates a latch.
Approved mutation enters as a timestamped host effect. Observer/history
receives only the retained pass.

Apply the common ADR-0005 integrity gate on every mode/attachment
transition and command, including debugger probe arming, mutation,
freezes, cheats and extensions. Sprite-limit removal, CD acceleration
and VDC-wait bypass are explicit off-by-default enhancements refused
under claims. Canonical evidence uses baseline timing, unmuted stems and
uncropped native video. No time, randomness, host I/O or thread timing
is consulted in `top-core`.

## 8. Acceptance and references

- #514 qualifies each domain codec, invalid-domain and horizon ingress,
  cold reset/vector mapping, pad/IRQ decode, and the synthetic TOOL0
  breakpoint with straight/split/restored/armed state and event equality.
  Cover persistence of an unissued and issued CPU effect across the
  strict successor cut, including inside BR/BW and video waits.
- #519 qualifies normalization order, linear mirrors, explicit region,
  SF2 and Populous with independent bus values. #530 and #547 qualify
  the tie witnesses, per-VDC and VPC routing, field spans and switching.
  #536 qualifies audio boundaries and split/restored PCM.
- #539 qualifies atomic state rejection, rewind, run-ahead, timestamped
  movie input/reset and retained A/V prefixes. #568 qualifies pad, tap
  and mouse mid-transaction replay. #555 and later CD cuts qualify
  wire/sector, fader and nibble timing, profile mismatch and confirmed
  BRAM saves. Use deterministic synthetic media for these tests.
- Primary evidence comes from the merged board and device specifications
  and their stated confidence levels, with the in-flight public CPU bus
  seam from #505. Existing uncertainty in CPU/video tie phases is tracked
  in U-1602, U-1605, U-1606, U-1609, U-1625, U-1628, U-1629 and U-1632.
  CD timing and calibration use U-1660, U-1664, U-1666, U-1668, U-1669,
  U-1674 and [U-1675](../unknowns/U-1675-pce-cdda-service-cadence.md).

### Specifications and precedents

- [HuC6280 CPU/MMU/timer/IRQ](../../crates/top-huc6280/src/lib.rs) (#472),
  including §§7–12 and the #505 `top_huc6280::Bus` contract.
- [HuC6270](../../crates/top-huc6270/src/lib.rs),
  [HuC6260](../../crates/top-huc6270/src/vce.rs) and
  [HuC6202](../../crates/top-huc6270/src/vpc.rs) (#481).
- [HuC6280 PSG](../../crates/top-hucpsg/src/lib.rs) (#477).
- [Board, HuCard and controller](../../crates/top-core/src/pce/board.rs)
  (#486), [CD-ROM²](../../crates/top-pce/src/cd.rs) and
  [CD audio and ADPCM](../../crates/top-pce/src/cd/audio.rs) (#493).
- [ADR-0003 state](0003-state-model.md),
  [ADR-0005 integrity](0005-presentation-enhancement-integrity.md),
  [ADR-0013 exclusive stops](0013-debugger-stop-and-replay.md),
  [ADR-0016 NGCD](0016-neo-geo-cd-family.md).
- [ADR-0025 Game Boy](0025-game-boy-family.md),
  [ADR-0026 3DO](0026-3do-family.md),
  [ADR-0027 Lynx](0027-atari-lynx-family.md),
  [ADR-0028 SNES](0028-snes-family.md), [ADR-0029 NES](0029-nes-family.md).
- [ADR-0030 pixel codes](0030-pixelcode-and-source-id.md),
  [ADR-0031 wide periods and spans](0031-wide-timebase-and-video-spans.md),
  [ADR-0032 DMA](0032-multi-master-dma-arbitration.md).

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #500, the epic #854 and all 10
implementation issues are closed. The numbers and names this record
reserves were compared with `main` at `c7d4a85c1`. The design was not read
again line by line. The notes say where the text and the code differ
today; in each of them the code and the lock file are the later word, and
none changes the decision.

1. The numbers are final: `DomainId::Pce = 13` and `SourceId::PceVce = 15`.
2. Machines with a CD unit use behaviour epoch 2. `PCCA` and `PCMX` have
   reached version 3, `PCIO` and `PCVT` version 2. `schemas/pce.lock` is the
   authority.
3. LD-ROM² support, which the text holds back until a profile and a grid
   proof exist, is in the code (`PCLD`).
4. Still open, without effect on the design: U-1673, U-1674 and U-1675.
