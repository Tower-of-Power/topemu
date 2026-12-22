<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0015 — Master System and Game Gear as one native family

- Status: accepted (2026-12-07, orchestrator under the owner's delegation; review by grok-4.7)
- Date: 2026-12-07
- Decider: orchestrator under the owner’s delegation
- Inputs: M-SMS plan, D1–D5, milestone reference 373, roadmap, `system` (`crates/top-core/src/sms/mod.rs`), `VDP` (`crates/top-vdp/src/sms/mod.rs`), `YM2413` (`crates/top-ym2413/src/lib.rs`)

## Context

The first demonstration must reach stage one of an SMS game and a native GG game on both desktop and libretro, accept Pause or Start, play sound, and resume the same position. A single Z80 composition can serve both boards. The existing MD composition also has a Z80, a Sega PSG and some Mode 4 logic, but its Z80 is a sound-bus master, its VDP has word ports, and its session presents a YM7101 picture. Choosing the wrong boundary would change CPU-visible reads even if the opening screen looked right.

This record decides software boundaries and reproducible demo policy. The linked spec sections own hardware evidence and its board-specific confidence. A successful game smoke is evidence of integration. Timing, bus and mixer contracts have independent synthetic fixtures.

## Decision

### Family and boot

Use **`System<Sms>`**. `Sms` is the static `Composition` marker in `top-core::sms`. Its `SmsMachine` contains one `top-z80` bus master, WRAM, the selected cartridge, board I/O, passive video and sound devices, the mixer and the accepted-event queue. Resolve an immutable board profile at load. It selects the CPU wiring, clock ratios, VDP revision, pins, PSG variant and routing, FM presence and boot preset. The system that a host reports is **Master System** or **Game Gear**. They share the implementation, with distinct identities.

The [`top-sms`](../../crates/top-sms/src/lib.rs) family crate (`#![no_std]`, `#![forbid(unsafe_code)]`) owns the connected Game Gear EXT cable, crossed-pin wiring, 8N1 UART TX/RX framing, `/NMI` latches, and link option types ([`link.rs`](../../crates/top-sms/src/link.rs)), with independent local tests (`cargo test -p top-sms --lib`). It sources `TICK_RATE` from `top_time::md_ticks_per_second(false)` and must remain independent of `top-core`, `top-session`, `top-runtime`, `top-content`, and sibling family crates. `top-core::sms` keeps `System<Sms>`, `System<GgPair>`, pair scheduling, two-machine state, SIO routing, and debugger integration, and re-exports the public link items and `TICK_RATE`.

| D1 demo profile | Parts and boot | Observable result |
|---|---|---|
| SMS2 export NTSC | 315-5237 I/O and 315-5246 VDP, linear or Sega cart, direct boot | First fetch at cartridge $0000. Two-button ports, console Pause, mono PSG, FM absent. |
| Native GG export NTSC | Twin ASICs, **315-5378 system control and 315-5377 video**, linear or Sega cart, direct boot | First fetch at cartridge $0000. Local pad, polled Start, disconnected EXT, stereo headphones and the LCD aperture. |

Apply the complete ordered direct-boot preset in system §3.2 before the first fetch. Initialize mapper latches internally, fill WRAM with $F0 and set its $C000 shadow ($E000 mirror) to $AB on both boards. The bytes at $DFFC–$DFFF remain $F0. Set $3E to $AB on SMS2 and $A8 on GG. Set AF to $FFFF and SP to $DFF0. Zero the remaining register pairs, alternate pairs, PC, I, R and WZ. Clear both IFFs, IM, HALT, EI delay, Q, P and pending interrupts. Apply the profile’s VDP preset, clear its phases, seed controls, PSG and GG I/O per §3.2, then release the Z80 at $0000. Desktop warm reset and `retro_reset` reapply this preset for the loaded profile and preserve payload bytes and battery SRAM. SMS2 has no SMS1 console Reset button ($DD bit 4, U-0448). `System §§0, 3.2, 4, including cold/reset unknowns U-0447/0448` (`crates/top-core/src/sms/mod.rs`)

Later, I-SMS-PROFILES adds profile rows for SMS1/315-5124, Mark III, Japanese SMS, other GG revisions and PAL SMS. The profile admits an explicit BIOS mode with verified user firmware, a model-specific overlay and handoff, or returns a missing/incorrect firmware diagnostic. Direct boot has its own identity. I-SMS-TMS adds a legacy renderer behind the same 8-bit ports. Mark III with Sega Card follows the first full sweep. X-SMS-PBC belongs to a separately selected **MD/PBC assembly** with an MD revision, 68000 boot/hold state, bus mux, pins, IRQ and Pause wiring. An MD Mode 4 register write cannot select that assembly. `System §§1, 3` (`crates/top-core/src/sms/mod.rs`), `VDP, Mega Drive Mode 4` (`crates/top-vdp/src/ports/pbc.rs`)

D3 assigns the SMS VDP (`crates/top-vdp/src/sms/mod.rs`) and U-0400–0439 to S-SMS-VDP, the SMS system (`crates/top-core/src/sms/mod.rs`) and U-0440–0479 to S-SMS-SYS, and the YM2413 (`crates/top-ym2413/src/lib.rs`) and U-0480–0499 to S-SMS-FM. The only additional specs are the PBC in `crates/top-core/src/md/pbc.rs` and the enhanced PSG in `crates/top-core/src/sms/enhanced_psg.rs`, with new unknowns from U-0500. D4 keeps hardware knowledge here until the desk supports the platforms. The current repository instructions list `sms` and `gamegear`, satisfying that condition for future reusable hardware findings. This ADR records project decisions. D5 excludes SG-1000 and SC-3000 from every loader and sweep, including explicit rejection of `.sg`. [Clean-room policy](../process/CLEAN-ROOM.md)

### Clocks, bus effects and cuts

D2 uses the existing **`DomainId::Md`** clock grid. In NTSC one nominal MD master clock is three ticks. A line is 3,420 such clocks = **10,260 ticks** = 342 dots at 30 ticks = 228 Z80 T-states at `Z80_TICKS = 45`. An ordinary 262-line field occupies 2,688,120 ticks. An exact field rate follows from that duration and the profile clock. Both demos use the same grid. `Md`, `Cd` and `Drive` retain their existing meanings. `System §4, nominal SMS timing single-source and GG timing official` (`crates/top-core/src/sms/mod.rs`), [top-time](../../crates/top-time/src/lib.rs)

Implement the SMS driver under `Composition::run` using the default `md_bounds` for two ordered Md endpoints. `System::run_until` supplies the exclusive interval and recovery slot. At cut T every phase at T is still due. Use composition-local source/resource IDs and a one-master table (Z80 at local slot zero). SMS owns its driver. The private MD scheduler clocks slot zero at the 68000 period. Return the same one-master table for `table(Fast)` and `table(Exact)` until an optimized table matches at every cut. BUS1 and SESSION1 use exclusive `run_until` targets. BUS1 leaves `device_can_stop` false. Enable it only in a cut that calls `stop_device`. Split advances at device deadlines, strobes, accepted input and the target. Record grant receipts through `Execution` for later stoppable replay. Preserve receipts and in-flight effects across cuts, including HALT fetches and interrupt acknowledge. Set `private_ram_halt = false` on SMS/GG, where a fetch below $4000 can reach the cartridge. [Executor](../../crates/top-core/src/exec.rs), [Z80 engine](../../crates/top-z80/src/engine.rs), [ADR-0004](0004-cpu-core-form.md), [ADR-0013](0013-debugger-stop-and-replay.md)

For a coincident edge t apply the following board policy. Trace phases separately so their order can be tested.

1. Consume due host changes in accepted order. On a released-to-pressed SMS Pause, the composition latch advances its own `edge_id`. At an instruction boundary at t, supply the new ID directly in the `Received` value for `Z80Inputs.nmi`. The Z80 accepts the pending edge when its ID differs from the last accepted ID. This same-tick presentation is a demo-policy exception to ADR-0002 §3.6 rule 6 for Pause alone. Record it in the behaviour epoch and save the latch and its ID. Release re-arms the button and preserves a pending request. A held press cannot retrigger. Native GG Start changes $00 bit 7, active low. It generates no NMI.
2. Compute the due dot from pre-edge state and the profile timeline, including the advanced H counter and any flag assertion. Within that computation a previously pending palette transfer supplies the colour before evaluating the pixel. Defer the state commit until after the port sample. A CPU request strobed on that slot can first use a later eligible slot. Advance the PSG through its due clock with the previous register/routing values, then apply a simultaneous CPU write for subsequent sound. Account for the old mix up to the transition.
3. At the Z80 bus effect, the VDP port presents the value defined for that dot. A status read returns flags including a coincident assertion, then clears the acknowledged pending flags and command phase. A coincident $3F rising TH transition captures the advanced H. Implement the device's tie as one target transition: compute the sampled byte from pre-edge state and the known due dot, then commit changes once. A status *peek* and a Z80 interrupt acknowledge perform no such clear.
4. Settle the resulting IRQ level and new starts. Sample the IRQ pin for `Z80Inputs.int` with `Line::sample` under ADR-0002 §3.6 rule 6. The status assertion and clear commit together after the sample. Any resulting pin change at t is invisible to the interrupt decision at t. A later eligible sample sees the settled IRQ. Grant/start sees all committed changes at t.

These are demo tie choices, including the unresolved sub-dot phases. Compare straight and split traces at t−1, t and t+1 for assertion, read/clear, grant, acknowledge and queued input. F-SMS-TOOLS adds stop/resume at each site, restoring machine, sinks and observer journals and publishing only the retained prefix under ADR-0013. A host frame boundary contributes no extra chip event. The D2 amendment below resolves the deferred PAL timing question. `VDP, raster and service timeline, U-0400/0401` (`crates/top-vdp/src/sms/raster.rs`), `system §§1.3, 4` (`crates/top-core/src/sms/mod.rs`), [ADR-0002 §§3.2, 6, 8](0002-timebase-and-scheduling.md), [ADR-0007](0007-amendments-from-first-implementation.md)

### D2 amendment — PAL Master System timing (PROFILES2)

**Status: accepted (2026-12-07, orchestrator under the owner's delegation).** Select the master frequency at board resolution. One
`Md` tick is one third of the selected master clock. PAL Mega Drive already
uses 3 × 53,203,424 ticks/s and reports its ordinary 313-line field at
53,203,424 / (3,420 × 313) Hz. The SMS composition can use that same unit
and its existing exclusive `md_bounds` and Z80 driver. All chip deadlines
are integer edges on one oscillator. A separate PAL domain or a fractional
conversion onto a fixed NTSC grid would add phase state to represent a clock
relationship the machine never observes. [ADR-0002 §2](0002-timebase-and-scheduling.md),
[tick definitions](../../crates/top-time/src/lib.rs),
[executor](../../crates/top-core/src/exec.rs),
[MD chip clocks](../../crates/top-core/src/md/chips.rs),
[MD field timing](../../crates/top-session/src/md.rs)

Use **53,203,424 Hz** as the nominal PAL SMS master. The 53,203,425 Hz
alternative in system §4 is a reported rounding adjustment. Dividers require
integer *periods in ticks*, even when the frequency in Hz is fractional.
At three ticks per master clock, the VDP input (/5) takes 15 ticks, a dot
(/10) takes 30, and each Z80 T-state and PSG input (/15) takes 45. A PSG
generator visit takes 16 inputs, or 720 ticks. For a profile with FM clocked
at master/15, a YM2413 sample takes 72 inputs, or 3,240 ticks. Both proposed
export boards select FM absent and retain their board-specific probe reads.
`System §§4, 6 (single-source for nominal SMS clocks and export probes)` (`crates/top-core/src/sms/mod.rs`),
`YM2413 clock and operators (official)` (`crates/top-ym2413/src/lib.rs`)

**Implementation and acceptance for PROFILES2**

1. Add explicit SMS1 export PAL (315-5124) and SMS2 export PAL (315-5246)
   choices to the shared resolver and both hosts. An export header alone
   cannot distinguish PAL from NTSC. Exercise the same synthetic cartridge
   under both overrides and the existing NTSC default. Keep native GG on
   its existing 262-line profile. PAL-M and PAL-N have separately documented
   clocks and are outside these two profiles. `System §§2, 4` (`crates/top-core/src/sms/mod.rs`)
2. Drive the SMS raster, interrupts, rendering and session field cuts from
   the profile. Each PAL line spans 342 dots or 228 T-states (10,260 ticks).
   For N ordinary fields assert precisely N × 3,211,380 ticks. Sample the V
   port on every physical line and verify the wrap to line zero. For 192 lines
   expect $00–$F2, $BA–$FF on both boards, including SMS1 extended-height
   fallback. On SMS2 expect $00–$FF, $00–$02, $CA–$FF for 224 and
   $00–$FF, $00–$0A, $D2–$FF for 240. Check the frame IRQ against each
   active height. `VDP raster tables (hw-measured on the cited SMS boards)` (`crates/top-vdp/src/sms/raster.rs`)
3. Use the profile tick rate in the PCM mixer, field metadata and host
   pacing. Report PAL and the exact ratio 53,203,424 / 1,070,460
   (about 49.701459 Hz). The NTSC-specific integer reduction by 45 in
   `SmsSession::av_info` truncates the PAL numerator. Test the rational by
   cross multiplication, then check desktop pacing, libretro
   `retro_get_region` and `retro_get_system_av_info`, active geometry, and
   48 kHz PCM on load and after switching back to NTSC. Count PCM samples
   against the cumulative output grid over many fields to catch per-field
   rounding. [SMS session](../../crates/top-session/src/sms.rs),
   [SMS audio](../../crates/top-core/src/sms/audio.rs),
   [libretro](../../crates/top-libretro/src/ffi.rs)
4. Bind the board revision and resolved timing to state, replay and netplay
   identity. Keep existing NTSC identities readable. Reject a PAL state on
   NTSC or the other PAL board before changing the machine. On a matching
   board restore mid-line with a pending PSG transition and partial PCM
   sample. Compare uninterrupted, split and restored runs across a coincident
   CPU/VDP/PSG edge and a field wrap. Require identical bus and IRQ traces,
   field pixels, PCM and final state hash under the existing D2 tie order.
   [State contract below](#state-compatibility-and-integrity)

### Memory, I/O and cartridge selection

Put the byte-wide Z80 memory and low-eight-bit I/O decoders in `top-core::sms`. Preserve the original address, memory/I/O space, direction and tick for probes. BUS1 boots a fixed linear test cartridge at $0000–$BFFF and 8 KiB WRAM at $C000–$DFFF mirrored through $FFFF. Its temporary fixed-map fixture can latch $3E. CART1 completes the specified cart and WRAM enables and upper-RAM arbitration. The demo has no BIOS, card or expansion overlay in either stage. Pad I/O gating and the absent-FM probe are required in BUS1.

Drive the board-specific read/write aliases in system §1.4. For example, $40–$7F reads V/H and writes PSG, and $80–$BF selects VDP data or status/control by parity. Apply SMS $3F direction and resolved pin levels in the board. Reuse the active-low two-button pin mapping behind `top_io::Accessory::SmsPad`; the current implementation is a peripheral *on an MD port*. SMS Pause is a console input outside the pad. Native GG has distinct $00–$06 and pad/EXT decode, including its disconnected input and writable latches. `System §§1, 4–6, confidence by decode row` (`crates/top-core/src/sms/mod.rs`), [peripheral pins](../../crates/top-io/src/peripheral.rs)

Create `top_cart::sms::{Header, Board, Mapper, Cartridge}` with an 8-bit address/data contract. Keep the MD header at $100, MD word lanes, MD board limits and MD mapper registers in their existing types. Reuse content digest and stamped memory/save primitives. Parse a complete 16-byte `TMR SEGA` header at $7FF0, $3FF0, then $1FF0. Region nibbles 3–4 select SMS2 export NTSC and 5–7 select native GG export NTSC (idle port $00 reads $C0). Japanese and PAL profiles belong to I-SMS-PROFILES. Diagnose explicit requests for unavailable profiles.

After family selection, resolve the board by explicit user override, manifest board, optional full-payload SHA-256 exception, then the spec default. Require a board and wiring reference per exception and return the selection provenance. The default uses header metadata where present and actual payload size: **Linear through 48 KiB inclusive, Sega above**. Headerless images work. Hash all payload bytes, with a checked 64-bit length, after verified container extraction. Only an explicitly described or verified copier prefix may be removed. Keep odd tails, oversized images and partial pages. A 5 MiB default Sega image loads and hashes in full while the eight-bit page register can reach only 4 MiB. Return $FF for holes according to the spec. Record a known unsupported board as a profile requirement. No ROM catalogue, title match, checksum test or bank-write opcode scan is a prerequisite for loading. `System §§2.1–2.3, demo policy` (`crates/top-core/src/sms/mod.rs`), [existing MD board](../../crates/top-cart/src/board.rs)

The Sega mapper owns the fixed first KiB, page and shift latches, SRAM capability, apertures and mirroring. The bus selects storage responders using the **pre-write** state, stores each byte once, then strobes a selected mapper at the four exact addresses $FFFC–$FFFF. The WRAM aliases $DFFC–$DFFF cannot page the ROM. Persist physical SRAM (including its declared geometry) through the session's confirmed-save path. CART2 can add Codemasters and Korean boards as distinct protocols, with per-board synthetic fixtures. `System §2.3, consensus for WRAM mirror/strobe addresses, provisional contention policy` (`crates/top-core/src/sms/mod.rs`)

### CART2 board selection

Resolve the family first, then the cartridge board. A per-game desktop choice
or libretro cartridge board option is an explicit override. The existing
selector gives it precedence over a manifest, a documented SHA-256 exception
and the automatic fallback. CART2 adds explicit Codemasters ROM-only and
8 KiB SRAM, Korean A, MSX/Zemina (including Nemesis 2), Nemesis, 4-Pak and
Hi-Com choices. Explicit Sega uses the generic payload-size wiring even
below the automatic Linear threshold.

System §2 specifies the Sega header and the Codemasters register protocol.
It leaves the Codemasters identification record and checksum unspecified
and gives no decisive structural write-pattern rule. Automatic board
selection therefore retains the CART1 fallback and preserves every
payload byte. For SMS/GG the exception table accepts only a full-payload match with
evidence for the specific board wiring. The reference 469 pilot
identifies two unsupported board controls by SHA-256 and leaves their wiring
unresolved. Compat Sweep uses those matches for a diagnostic after a
pictureless run on inferred Sega wiring. They do not select a mapper.

For the new paged profiles, incomplete or irregular-size ROMs expose
unmapped bytes as $FF. Codemasters, Korean A, MSX/Zemina, Nemesis and 4-Pak
mirror complete power-of-two page counts as a software mapping convention.
Hi-Com uses its 32 KiB bank-count rule from System §2. New board identities
define the meanings of the existing five latch bytes and the physical
save geometry. The scalar wire layout is unchanged. The SMS behaviour
epoch moves to 8, and a File from an existing board retains its board
identity and schema. `System §2` (`crates/top-core/src/sms/mod.rs`),
[ADR-0003](0003-state-model.md), [ADR-0005](0005-presentation-enhancement-integrity.md)

### Video and sound

Create the native VDP as **`top_vdp::sms`**, a sibling module with its own ports, state, raster, render and byte storage. This uses the existing chip crate and dependency direction. Extract one pure Mode 4 operation: four already-fetched plane bytes to eight 4-bit colour indices, with plane 0 supplying the low bit and bit 7 the leftmost pixel. Test that helper with one-hot inputs and use it after each VDP's own fetch. MD `Ports::mode4_fetch` reads a driven and discarded word on the MD VRAM path. The current `mode4.rs` describes incomplete relative MD slots (U-0002). Neither supplies the SMS sequencer. [MD ports](../../crates/top-vdp/src/ports.rs), [MD Mode 4 slots](../../crates/top-vdp/src/mode4.rs)

The native device owns its byte port command phase and read buffer, 16 KiB VRAM, pending transfers, CRAM, sprite evaluation, scroll latches, status/clear, counters and IRQs. Apply the spec's SMS2 and GG timelines. In particular the GG even CRAM byte latches, and the odd byte commits a 12-bit colour to the odd address's entry. Emit canonical RGB222 or RGB444 codes and blanking at source-dot times. In ordinary 256×192 native GG, the LCD shows X=48…207 and Y=24…167 inclusive. Fetches and sprite selection continue outside the LCD. An off-screen sprite can consume a slot. The native aperture is applied at presentation. `VDP, byte transfers, service slots and LCD` (`crates/top-vdp/src/sms/mod.rs`), including the official aperture and provisional GG mixed-access policy U-0409.

Use `top_psg::Psg` with `Variant::SegaVdp` for both D1 profiles as the system spec's Sega reference policy. Choose the variant by board. In particular the discrete TI zero-period and noise behaviour and the 315-5313A reset latch do not apply. After construction, apply a separate SMS profile initializer. Encode the §3.2 zero counters as 1, the legal scalar for a zero Sega period, and set `startup_clocks = 0` to skip MD startup sequencing. Verify the $8000 LFSR seed against `shift_noise` and the specified observable sequence before storing it. Preserve `Psg::power_on`, state version 2 and MD goldens. Feed elapsed Md ticks once to `advance_master_ticks`, which already divides by 45 and carries phase. Use `channel_levels_milli` before summing. SMS mono feeds both sides. GG's board latch at $06 (initially $FF) enables channels 0–3 with high-nibble left and low-nibble right. The separate speaker mix bypasses the mask. The demo delivers the headphone pair. Use the compatible integer integration/resampling path in `top-audio` for canonical 48 kHz signed stereo. [PSG implementation](../../crates/top-psg/src/lib.rs), `system §§3.2, 5.1, 6.1, routing official and startup policy provisional` (`crates/top-core/src/sms/mod.rs`)

The board decoder and mixer own the **FM attachment**. Both demos select absent: $F0–$F2 writes have no FM effect, export SMS2 $F2 reads the even pad mirror or $FF with controller I/O disabled, GG reads $FF. I-SMS-FM1 first adds the independently clocked YM2413 device, then connects address/data, the board-specific $F2 detection/routing latch, synchronization and mixer on the Japanese profiles. Keep chip phases and board control separate in state. Repeat the export probe after adding FM. `System §6.2, provisional absent-unit readback U-0449` (`crates/top-core/src/sms/audio.rs`), `YM2413 bus, reset and golden traces` (`crates/top-ym2413/src/lib.rs`)

### State, compatibility and integrity

Start the SMS-family File schema at version 1 with a distinct SMS-family machine tag, behaviour epoch, stable chip instance paths and block keys. A layout change versions the affected chunks and Positional schema. A change to observable tie, boot or chip behaviour also changes the behaviour epoch. Compare resolved identity on load, movie replay and netplay: system/profile and silicon revisions, clocks and tie policy, boot preset/BIOS SHA-256, full payload SHA-256 (and patch chain if used), mapper wiring and SRAM geometry, PSG and board-audio model, FM, peripherals and machine-altering settings. Keep the resolver's provenance for diagnosis. Identical resolved machines can share compatible states regardless of filename. Use the battery-save key in resolution Q2 below. Keep MD's existing save namespaces and File readers. [ADR-0003 §§2–7](0003-state-model.md), [ADR-0005 §§6, 8](0005-presentation-enhancement-integrity.md)

| Form | Contract at a canonical cut |
|---|---|
| Slot | Typed in-process scalar/continuation copy and stamped memory pages for rollback. Include Z80 execution, interrupt history, grants/receipts, accepted events and cursor, pin and mapper latches, WRAM/SRAM, VDP memories, pending accesses and partial sprite evaluation, PSG/divider and board mask, mixer history and next PCM index. |
| Positional | Same state, fixed size for the loaded configuration, with exact schema, behaviour epoch and identity checks. Rewind or libretro restore must reproduce the subsequent state, field codes and PCM in a fresh matching session. |
| File | Version chunks/fields and in-flight continuations. Validate identity, versions, lengths and invariants into staging before replacing the machine. Migrate a supported older encoding explicitly. An unsupported version or wrong family/media/board fails atomically, including live SRAM. |

Keep observer data, host pixels, delivered PCM and effect journals outside machine state. For stops inside a field retain the exact A/V prefix in session staging and replay only the suffix. After an external mid-field load without a prefix, signal incomplete output for that field. Invalidate derived caches and restamp imported pages. Only confirmed effects may reach battery storage. [ADR-0003 §10](0003-state-model.md), [ADR-0013 §§1–3](0013-debugger-stop-and-replay.md)

X-SMS-DEGA is **machine-altering** under ADR-0005. Retrigger and DAC bypass change synthesis. A versioned, opt-in mode would carry its procedural fixed-point synthesis and echo history in state, its parameters and identity in movies/netplay, and be refused in integrity mode. Off must reproduce baseline PCM and state. A visual DAC table, crop or scaler is final presentation and can vary without invalidating a compatible state. [ADR-0005 §§8, 10](0005-presentation-enhancement-integrity.md)

### Session and host contract

Implement `SessionSystem for System<Sms>` with its field interval, timing prediction, audio position, levels, staging and exclusive `play`. Implement `CoreSession` for `NativeSession<Sms>`. Give the family `SmsSettings` for board/profile/boot, ports, routing and presentation with stable option IDs and capability/class metadata. Put settings on the session's composition contract as an associated type. Today `NativeSession<C>` embeds `MdSettings` and MD deferred-video storage. Move the latter into composition-specific staging or presentation storage. Keep common frame capture, digests and state services where the contracts agree. [NativeSession](../../crates/top-session/src/lib.rs), [SessionSystem](../../crates/top-session/src/system.rs), [MD session](../../crates/top-session/src/md.rs)

Construct `Surface::new` with the SMS line extent, physical raster order, dot period and profile aspect, then select the active SMS area or native GG LCD rectangle. Use 4:3 for the SMS TV presentation and 10:9 for the 160×144 GG square-pixel presentation as demo defaults. Use versioned 6-bit/12-bit colour expansion tables for XRGB8888. `Surface::md()` selects MD H32/H40 geometry, and the MD DAC table models YM7101. Neither applies here. Report actual frame dimensions, maximum geometry, rational fps/aspect and 48 kHz PCM. Use the existing software-frame path for SMS/GG in `RuntimeSession`; its optional presenter fast path returns an MD-specific sealed field. No desktop graphics handle crosses into the core. [Surface](../../crates/top-session/src/video.rs), [runtime session](../../crates/top-runtime/src/session.rs), [ADR-0006](0006-frontend-core-contract-and-video-backends.md), [ADR-0014](0014-frontend-toolkit.md)

Preserve `Probe::vdp()` for current MD callers. After D-SMS, F-SMS-TOOLS adds an optional, default-unsupported `Probe::sms_vdp()` returning a borrowed `SmsVdpDebug` at a cut. Expose revision, VRAM and CRAM bytes with explicit packing, registers, raster, status and selected sprite entries. The viewer can decode patterns, name table and SAT without a data-port read, H-latch transition or IRQ clear. Export the single Z80, 16-bit logical memory and a distinct port space, with memory and I/O read/write breakpoints. Return unsupported when a capability is absent. Keep edits as gated, timestamped events. An MD `VdpDebug` requires VSRAM, 24 registers and an 80-entry SAT cache, so dummy slices would misdescribe the device. [Host Probe contract](../../crates/top-host-api/src/debug.rs), [ADR-0013](0013-debugger-stop-and-replay.md)

### Identification, libretro, desktop and sweep

Share a pure byte-prefix/length classifier across all hosts. Keep archive enumeration and filesystem I/O in `top-content`, whose `identify.rs` currently recognizes 8-bit headers as foreign and whose archive extension list omits these systems. Move the pure cartridge classification into a dependency usable by libretro (the `top-cart` image modules). Return a tagged system candidate, header metadata and evidence or a typed ambiguity/foreign reason. Scan and open use the same decision. Resolve the mapper only after opening and hashing the complete payload. [Current identifier](../../crates/top-content/src/identify.rs), [archive path](../../crates/top-content/src/archive.rs)

| Input to the family resolver | Result |
|---|---|
| Known unsupported system/format, .sg, or explicit SG-1000/SC-3000 identity | Reject with its reason before any fallback or override. Unmarked raw bytes alone cannot identify every SG program. |
| Explicit supported system/profile from host or per-content setting | Use it after validating the container and payload. Report conflicts with hints. An unavailable requested profile gets a diagnostic. |
| Identifying cartridge headers | MD header/verified MD container or 8-bit header with recognized region nibble selects MD, SMS or GG. A matching family-specific extension and identifying header select that family without a prompt. Otherwise, a conflicting family-specific extension or two strong signatures yield typed ambiguity. Use MD normalization only to evaluate the MD candidate: SMS hashing and mapping always use the selected 8-bit payload. |
| Family-specific extension | For .md, .gen and .smd, a Mega Drive header selects Mega Drive without prompting and any complete `TMR SEGA` header is logged as a hint. The orchestrator decided this under the owner's delegation on 2026-12-07 (“never refuse what already loads”). Without an identifying header, .sms and .gg select their demo profiles and .md/.gen/.smd use the existing MD loader and its format validation. A valid headerless homebrew needs no exception. With only MD vectors and a complete but unclassified `TMR SEGA` header, even a .md or .gen filename needs an explicit choice. |
| Bytes only, .bin, or another neutral name | A single strong header selects its family. Two strong headers yield typed ambiguity. Retain the existing plausible 68000 vector check as a headerless MD hint only without competing 8-bit evidence. An unclassified binary or an 8-bit header without an identifying region needs a system override. Return the candidates and a way to retry. Size selects a mapper only **after** system selection. |

**Libretro.** Ship one `top-libretro` core with `md|gen|bin|smd|sms|gg` and `need_fullpath=false`. At `retro_load_game` use the supplied bytes and optional path extension as a hint. Never require re-opening a file or dereference a missing path. Register Auto / MD / Master System / Game Gear in `retro_set_environment` on a host-level option schema that survives unload. Read the choice in `retro_load_game` before constructing either session. LR1 adds the `top-cart` classifier dependency to `top-libretro`. Both families use the existing generic PCM delivery in `ffi/audio.rs`. For an ambiguous buffer, issue the frontend diagnostic and return false without installing a partial session. Replace the concrete `Loaded.session: NativeSession<Md>` with a closed host-side enum over the MD and Sms native sessions. Dispatch the few family-specific operations at the adapter boundary. Negotiate A/V, two-button descriptors and console Pause/GG Start from the selected profile, plus reset, Positional size/load, SAVE_RAM and SYSTEM_RAM mirrors. Maintain stable mirror pointers and state size for the load lifetime. Release storage, options scoped to the loaded game and descriptors on unload so MD→GG→MD works in one process. [Current FFI loader](../../crates/top-libretro/src/ffi.rs)

**Desktop.** Library scanning, archive member selection, Open and headless launch consume the same candidates. Store per-content overrides under full payload identity and show the resolved system/board and provenance. Build and validate the replacement session before swapping out the running game. Family-specific controls expose Pause separately from buttons and GG Start as a held input. Translate the port-one host Start binding into timestamped console Pause press/release events on SMS and into the Start pin level on GG. Preserve accepted transitions between frames when the input source supplies them. The existing SDL3/egui shell consumes native `CoreSession` geometry, settings, save and debugger capabilities. [Launch](../../apps/top-app/src/launch.rs), [library](../../apps/top-app/src/library.rs), [game switch](../../apps/top-app/src/desktop/game_switch.rs)

**Compatibility sweep.** Extend the headless driver with an SMS-family runner using Z80 progress, WRAM/I/O activity, field output, PCM and a profile-appropriate scripted input response. Separate a legitimate static scene, stalled machine, ambiguous profile, unavailable BIOS and host timeout. Keep the emulated budget deterministic. Key SMS/GG reports and resume by **SHA-256 of payload, build, profile/BIOS, mapper, input script and emulated budget**. Read existing MD SHA-1 history in its original namespace. For the later owner sweep materialize one ROM at a time, discard it on every exit and keep private reports outside the repository. Exclude SG/SC and, on the first full pass, Mark III + Sega Card. [Sweep driver](../../tools/compat-sweep/src/run.rs), [current manifest/resume](../../tools/compat-sweep/src/main.rs)

### Review resolutions

The orchestrator adopted Q1–Q4 under the owner’s delegation on 2026-12-07 following the cross-family review.

- **Q1 · Family identification.** In Auto, .md, .gen and .smd with an MD header select Mega Drive without prompting. Log any complete `TMR SEGA` header as a hint. A .sms or .gg with a matching region in its `TMR SEGA` header selects Master System or Game Gear, including when MD evidence is present. For a neutral name, a single strong header selects its family and two strong headers yield typed ambiguity. Return typed ambiguity for a .sms with a GG region or a .gg with an SMS region. Install no session on ambiguity. The strong signatures are the MD `SEGA` header at $100 (including leading spaces in the system field) and a complete `TMR SEGA` header at the ordered offsets above with region 3–7. Plausible 68000 vectors are a hint. With vectors alone, .bin selects MD and .sms/.gg follows the extension. With vectors and an identifying 8-bit header, follow the region subject to the extension conflict rule. Reject .sg and explicit SG-1000/SC-3000 identity before override. Otherwise an explicit supported pre-load choice wins and reports the conflict. Test the same bytes via scan, open and libretro, including a pathless retry.
- **Q2 · Battery saves.** Key each file by system, full payload SHA-256 and SRAM geometry (mapper aperture and size). SMS and GG always use separate files. Reopen the same file across display settings, filenames and clocks when those three key fields match. Verify isolation across systems and changed geometries. **PBC addendum (2026-12-07): SMS and PBC share by design; GG never.** The converter mounts the same physical SMS cartridge. Its battery key and write rules are specified in the amendment below.
- **Q3 · Coincident audio write.** Clock and integrate through the PSG input edge with the old chip registers and old board mask, then apply the $06 or PSG-register write. PSG1 tests pin both adjacent PCM samples and the integrator remainder. This ordering is demo policy pending board evidence.
- **Q4 · Demo session.** SESSION1 ships the portable software frame and geometry, indexed 48 kHz PCM, input, host reset and Slot/Positional/File states. After D-SMS, F-SMS-TOOLS adds `Probe::sms_vdp`, Z80 memory and port watchpoints and viewers. A memory watchpoint matches the exact 16-bit address, and a port watchpoint matches the low eight bits. Register individual watchpoints for mirrored addresses. Exercise an MD host implementing only today’s optional `Probe` methods.

## PR cuts and acceptance

One implementation/build at a time following delegated acceptance of A-SMS. Each row gives the owning files (relative to the repository root) and the evidence expected before moving on. New paths name proposed modules. Separate PRs within one item follow the order shown. Keep fixtures synthetic.

| Order / plan item | Files and boundary | Focused acceptance |
|---|---|---|
| 1 · I-SMS-BUS1 | `crates/top-core/src/{lib.rs,sms/mod.rs,sms/bus.rs,sms/io.rs}`, `crates/top-z80/src/{state,engine}.rs` for direct-boot configuration as needed, `crates/top-io/src/peripheral.rs` for the shared pin mapping. Integrate with the existing `exec.rs` contract. | First fetch and complete §3.2 power-on row per board, end-of-window reads, RAM mirrors, $3E latch/no overlay, alias probes, one NMI per press (a press at the eligible boundary is taken there, a press one tick later waits for the next eligible boundary), Start polling, FM absent. Split grant, IRQ, acknowledge and in-flight access. |
| 2 · I-SMS-CART1 | `crates/top-cart/src/{lib.rs,sms/mod.rs,sms/header.rs,sms/mapper.rs}`, `crates/top-content/src/{identify,archive,lib}.rs`, `crates/top-core/src/sms/bus.rs`. Add pure family resolution and full-payload identity. | Reject .sg and explicit SG-1000/SC-3000 identity before override. Keep .sg out of `ROM_EXTENSIONS`. Test override/exception/default precedence, conflicting hints, raw tails, >4 MiB and partial pages, fixed KiB, strobes versus aliases, $3E gates, upper-RAM writes, latch replay and reopened SRAM. |
| 3 · I-SMS-VDP1 | First `crates/top-vdp/src/{lib.rs,sms/mod.rs,sms/ports.rs,sms/raster.rs}` and `crates/top-core/src/sms/bus.rs` for ports and service. Then implement background/sprites, IRQ and slot timing within `top_vdp::sms` (render and raster). Extract the pure plane unpack from `ports.rs` for both sequencers. Keep `mode4.rs` as the MD slot vocabulary. | Pin the single SMS2 slot timeline, buffered reads and clear-on-status; assert pixels and IRQs across scroll latch, collision, ninth sprite, adjacent cut and resume. MD Mode 4 fetch and Mode 5 regressions. |
| 4 · I-GG-VDP1 | `crates/top-vdp/src/sms/{ports,raster,render}.rs`, `crates/top-core/src/sms/{mod,io}.rs`. Add GG revision, native colour pipeline, disconnected EXT ports and aperture metadata. | A split CRAM pair across restore, all four edges of the LCD window, off-window sprite selection, GG-specific interrupt window, pressed/released Start. |
| 5 · I-SMS-PSG1 | `crates/top-psg/src/lib.rs`, `crates/top-audio/src/{lib,psg}.rs`, `crates/top-core/src/sms/{audio,io,mod}.rs`. Wire the board seed, elapsed tick advance and per-channel mix. | Isolate each of four channels, flip each side at known edges, compare indexed PCM across restore and verify identical SMS L/R. Keep MD PSG startup and PCM goldens. |
| 6 · F-SMS-SESSION1 | First `crates/top-session/src/{lib,system,sms,settings,video,sealed}.rs`, `crates/top-host-api/src/{lib,av}.rs` for any missing portable input/geometry capability. Then `crates/top-core/src/sms/file.rs`, `crates/top-session/src/{state,persistence,memory}.rs`, `crates/top-runtime/src/session.rs` for state, SRAM and native runtime services. | Software fields and indexed 48 kHz PCM, input/reset, split/replay and fresh load in Slot/Positional/File. Bad identity/version is atomic. Reopen battery save and load an existing MD File. |
| 7 · F-SMS-DESK1 | `apps/top-app/src/{launch,headless,library,load_error}.rs`, `apps/top-app/src/desktop/{game_switch,controls,settings_ui,slots,presentation}.rs`, `crates/top-runtime/src/{content,config/games}.rs`. | Scan/open the same archive member, persist override, bind both controls, scale/crop, reopen save, reject .sg, retain old session on failed switch. Headless smoke and authorized interactive review. |
| 8 · F-SMS-LR1 | `crates/top-libretro/src/ffi.rs`, `crates/top-libretro/src/ffi/{options,input,memory,state,video,ext}.rs`, `crates/top-libretro-host/tests/loopback.rs` and `tools/libretro-loopback.sh`. | One binary: MD/SMS/GG by extension, header-only buffer and pre-load override, refusal/retry for ambiguous .bin, A/V, inputs, reset, memory lifetime, serialize, unload and MD reload. |
| Demo · D-SMS | Exercise the two hosts with owner-provided SMS/GG games identified by SHA-256 and profile. | Reach stage one, operate Pause/Start, hear audio and resume at the same point in each host. The PSG fixture establishes channel separation. |
| 9 · C-SMS-TOOL | `tools/compat-sweep/src/{main,run,instructions}.rs`, `tools/compat-sweep/tests/cli.rs` and `tools/compat-sweep-library.sh`. Can follow SESSION1 once the build slot is free. | Distinguish static/live, stuck, host failure and ambiguity. Resume exact matching SMS/GG runs and preserve legacy MD SHA-1 history. Pilot and full owner sweeps are later items. |
| 10 · F-SMS-TOOLS | After D-SMS: `crates/top-core/src/sms/debugger.rs`, `crates/top-session/src/debug.rs`, `crates/top-host-api/src/debug.rs`, `crates/top-probe/src/{lib,listing/z80}.rs`, `crates/top-ui/src/{debugger,vdp}.rs` and `apps/top-app/src/desktop/vdp.rs`. Expose later BIOS/mapper/FM controls as each core slice lands. | Z80 memory and port watchpoints, exact cut/replay, repeated pane refresh with identical machine hash and uncleared flags, native tiles/sprites/colour packing on both boards. |

## Consequences and known risks

The same decoded image, board, event log and budget now describe a run on all three entry points. Sharing one video crate leaves two sequencers to maintain, but a change to an MD fetch slot cannot silently change the SMS2 raster. Replay fixtures must include device phases and outputs; comparing a final screenshot alone would miss status/clear and routing errors. The linked hardware unknowns keep their existing evidence and owners.

## Alternatives considered

| Alternative | Reason for the decision |
|---|---|
| Run an MD in compatibility mode, or build independent SMS and GG compositions | The former carries MD bus, VDP and CPU boot semantics. The latter duplicates Z80 scheduling, mapper and port machinery that both 8-bit profiles need. An explicit MD/PBC assembly remains possible. |
| Add an SMS clock domain or tick the whole system once per scanline | NTSC deadlines are integral on the existing grid. Line stepping loses port strobes, IRQ clears and palette changes within a line. |
| Put SMS silicon in a new chip crate, or extend MD Ports with board flags | A sibling module provides a distinct state and API inside the existing chip boundary. A separate crate would add a dependency for the same four-plane operation. Extending MD Ports would couple native byte transfers to the MD command, memory and slot model. |
| Extend MD cartridge enums or require a title database | MD page widths, headers and save apertures would leak into SMS decode. A mandatory catalogue would exclude unknown homebrew. Full payload identity and explicit exceptions cover actual wiring differences. |
| Ship separate libretro cores, or default every anonymous .bin to MD | Separate binaries repeat packaging and host setup. A hard-coded fallback can silently boot the wrong machine. One adapter with a pre-load override can also play headerless content from memory. |
| Synthesize a GG picture or stereo pair in the frontend from SMS output | A crop of already mis-evaluated sprites cannot recover slot/flag behaviour. A summed mono sample cannot recover four independent channels. Both belong at the point where the underlying state is available. |

## Supersession

None. This ADR adds the native SMS/GG assembly under the existing execution, state and host contracts.

## Amendment — Power Base Converter composition (X-SMS-PBC)

**Status: accepted (2026-12-07, orchestrator under the owner's delegation; review by claude-sonnet-5.5)** for reference 373.** This amendment concerns the original cartridge-and-card converter electrically connected to an MD1 or MD2. Its enclosure obstructs a stock MD2. Resolve a host model and region at cold load. Default to an export MD1 NTSC with a passive two-button pad. Allow MD2, PAL and a three-button MD pad as explicit host choices. Reject Genesis 3, Nomad, combination systems, CD/32X attachments and passive converter variants for this profile. The evidence and confidence for the eligibility and wiring are in the `PBC spec` (`crates/top-core/src/md/pbc.rs`) and [MD board profiles](../../crates/top-core/src/md/board.rs).

### Machine, clocks and reset

Make the converter an immutable bus configuration of **`System<Md>`**. Give `MdMachine` a PBC construction path and a discriminated media slot (native MD cartridge or PBC media). Construct the existing MD island and its MD VDP, integrated PSG, audio mixer and I/O chip once. Select the decode and master-enable policy at construction. An SMS-family profile would substitute different port latches, pin wiring, sprite rules and DAC output. A third composition would duplicate the MD clock, chip state and session recovery paths. Selecting Mode 4 through native 68000 registers remains a picture change within the native bus configuration. MD Mode 4 (`crates/top-vdp/src/mode4.rs`), [static composition](0004-cpu-core-form.md#8-static-composition)

At power-on latch /M3 asserted. Hold the existing MAIN master in reset and dormant before it can request a vector. Start SOUND (the existing Z80 master ID) as the sole executing CPU. Gate MAIN at scheduler admission, including interrupt, reset-release and wake paths. Leave native bank-window, BUSREQ arbitration and external DMA masters idle in the supported picture profile. No dummy 68000 steps or artificial grants. Keep both scheduler CPU slots. Select a separate PBC Z80 map at construction. Give its routes only `Resource::Sound`, including the $8000–$BFFF window, so they bypass the three-tick MAIN bridge. Keep the existing MD resource-table identities (`Composition::table` is static). Route PBC target effects through the MD scheduler, conservatively synchronizing devices at each PBC strobe in Fast as in Exact until equivalence is demonstrated. Device deadlines and accepted host events must advance even while both CPUs are held. [MD arbitration](../../crates/top-core/src/md/board.rs), [exclusive cuts and transactions](0002-timebase-and-scheduling.md)

Use the regional MD domain. One master clock is three ticks, a Z80 T-state is 45 ticks, an H32 dot is 30 ticks and a 342-dot line is 10,260 ticks. The nominal NTSC field is 262 lines (2,688,120 ticks at 3 × 53,693,175 ticks/s), PAL is 313 (3,211,380 ticks at 3 × 53,203,424 ticks/s). Use the same region for field prediction, V counter, audio sample integration and host pacing. Retain the normal Z80 cycle lengths including I/O, with zero added cartridge, RAM or VDP wait states. This is the U-0503 policy. `PBC timing and confidence` (`crates/top-vdp/src/ports/pbc.rs`)

Model the power-up PLA by applying the handoff once, before the first fetch. Initialize the selected mapper and enabled WRAM, seed HL=$E001, SP=$DFFF, R=$04, PC=$0000, WRAM[$0000]=$00 and WRAM[$1FFF]=$06. Use the Z80 power-on baseline and a deterministic zero fill for unspecified WRAM as project seeds. Mark the overlay released and fetch the selected medium. Bypass the MD TMSS boot and native SMS BIOS/direct-boot presets. Host Reset after handoff holds the Z80 until release, then applies Z80 reset and fetches the **currently mapped** $0000. Retain media latches, WRAM, VDP, sound and I/O, including the Pause switch level. A host reset command with no duration uses the existing scheduled MD reset pulse, directed only to the PBC CPU reset input. Cold power is the only way back through PLA handoff. [Entry RAM and registers](../unknowns/U-0442-sms-md-pbc-slot-and-port-decoding.md), [warm reset](../unknowns/U-0501-pbc-warm-reset.md)

### Memory and byte strobes

Keep the SMS payload classifier, SHA-256, board selection precedence, `top_cart::sms::Cartridge`, mapper strobes and SRAM geometry. Mount one program medium. A cartridge uses its resolved SMS board. An explicitly selected Sega Card uses the linear, read-only board with no battery. Default a single SMS image to the cartridge slot, including a headerless image selected explicitly. Reject simultaneous program media and unsupported card/accessory configurations at load. Card gating beyond the single mounted medium is provisional (Q-1).

The three 16 KiB media windows run from $0000 to $BFFF. Reuse the MD island's 8 KiB sound RAM as compatibility WRAM, indexed by address & $1FFF in both upper windows. Apply the SMS mapper's pre-write responder selection, store into enabled RAM and strobe the mapper once at the original address. Thus $FFFC–$FFFF also reach Sega mapper latches, while $DFFC–$DFFF only update enabled WRAM on that board. With WRAM disabled, allow the selected cartridge's upper aperture and return $FF for an undriven byte. Do not select the native MD cartridge interface or the 68000 map. `SMS memory and mappers` (`crates/top-core/src/sms/mod.rs`), `PBC bus` (`crates/top-core/src/md/pbc.rs`)

Decode the low eight I/O address bits in the **host arbiter/system ASIC**. Send one byte at the transaction effect edge. Retries, debugger peeks and grant/end bookkeeping must never replay a device effect. The host chooses the target, and each chip owns its latches. This avoids both the MD word-handler's lane duplication and the native SMS board decoder's broader pad mirrors. `PBC decode table and confidence` (`crates/top-core/src/md/pbc.rs`)

| Ports | Read | Write |
|---|---|---|
| $00–$3F | $FF | Even sets memory control ($3E), with bit 4 high disabling WRAM. Odd sets pin control ($3F). |
| $40–$7F | Even live V, odd latched H | All mirrors write the existing MD PSG once. |
| $80–$BF | Even buffered data, odd status with acknowledgement | Even data, odd control. $BE/$BF are canonical. |
| $C0–$FF | Only $C0/$DC and $C1/$DD sample pad groups A and B respectively. All other reads return $FF. | Ignore, including $F0–$F2. |

Implement $3F as direction/output updates to the existing MD I/O sockets. Pack the resolved pins into the two SMS pad groups, including $DD.D5 low and the absent SMS reset switch. Use the export output-readback policy pending U-0454. Capture H on a resolved rising TH edge as the initial project policy. With TH high an MD pad exposes B/C, with TH low it exposes A/Start and low horizontal pins. A passive pad grounds its own button pins independently. Feed the MD PSG into the host mixer at its regional clock. The SMS PSG write/clock integration is a reference for strobe ordering only. Neither YM2612 nor YM2413 has a software window here. `PBC pads and audio` (`crates/top-core/src/md/pbc.rs`), [MD I/O](../../crates/top-io/src/lib.rs)

Give converter Pause its own accepted press/release input. Reuse the edge transition from `sms/io.rs::set_pause` as a small shared helper. Convert a VA23 high-to-low transition to the logical pressed level and a new `Received.edge_id` for `Z80Inputs.nmi`. Preserve D2's accepted-input-before-boundary ordering. A held press cannot retrigger, release rearms, and the next eligible boundary services NMI at $0066. Pad Start remains independently observable through TH. Deliver the enabled VDP line/frame IRQ as a level to Z80 INT. CPU interrupt acknowledge leaves the flags pending. A status read samples the flags, including coincident assertions, then clears both pending sources and the control phase once. Preserve the D2 tie order for dot, port, PSG and IRQ sampling on the MD clock grid. `PBC Pause` (`crates/top-core/src/md/pbc.rs`), [D2 ordering](#clocks-bus-effects-and-cuts)

### MD video path and its accuracy label

Implement PBC byte entry points as methods on MD VDP `Ports`. Keep the control pair (low then high), 14-bit address/code, read buffer and ordered deferred byte transfers in VDP state. A lone low byte leaves the old address effective. A data operation resets the pair phase and advances the address exactly once modulo $4000. A buffered read returns the old buffer at the strobe and schedules its refill. A data write preserves the buffer. Codes 10 and 11 write CRAM, including the provisional retained code 10 after a register command. Apply control-register changes and status effects at the strobe. The native MD word interface continues to use its own command protocol. `PBC port differences` (`crates/top-vdp/src/ports/pbc.rs`)

Build a Mode 4 sequencer on MD `Ports`. Today's `mode4.rs` names relative runs with holes, and `mode4_fetch` returns the driven word and the extra word 512 bytes later. Neither produces a field. Both hosts call the Mode 4 evaluator in `crates/top-vdp/src/sms/render.rs`. It owns name attributes, scroll locks, flips, four-plane unpacking, backdrop and pixel priority, next-line SAT evaluation (64 entries, eight visible), sprite priority, collision and overflow detection. Parameterise only the fetch source, CRAM format and slot timing. For SMS, `sms/raster.rs` drives the evaluator with native timing and `sms/render.rs` uses SMS VRAM and palette data. For MD, `ports.rs` supplies the MD VRAM word map and `mode4_fetch`, plus CRAM values in MD 9-bit format. `mode4.rs` owns the MD slot schedule and `Ports` latches the evaluator's flags and advances the MD raster. The session palette resolves the MD DAC taps. Use 8×8/8×16 sprites, ignore zoom and omit SMS1 name-row folding. Schedule MD line/frame flags and H/V samples in the same raster as pixels. Emit 256×192 H32 spans using MD Mode 4 colour codes. Resolve xxBBGGRR through the measured MD taps 0, 99, 162, 255 per channel. A legacy selection emits black while the CPU continues. R1.D2 selects the existing MD Mode 5 picture path without releasing MAIN or remapping ports. Disputed extended-height requests use 192 rows. MD Mode 4 (`crates/top-vdp/src/mode4.rs`), `PBC distinctions and DAC evidence` (`crates/top-vdp/src/ports/pbc.rs`)

Use the Genesis capture's relative active-line blocks and its 19 CPU service opportunities. Commit one queued transfer per eligible two-dot slot **strictly after** its strobe, oldest first. Latch target, address and data at issue. Use the specified provisional rotation (slot 14 at d=295) and pre-active reuse. Allow each two-dot slot on other lines and with display disabled. A due palette commit precedes its pixel, and a VRAM write affects subsequent fetches. Keep the measured block positions separate from hypotheses about phase and transitions. Never fill gaps by repeating a Mode 5 schedule. Present this as **“MD Mode 4 — provisional raster timing (U-0002/U-0503)”** in profile diagnostics and sweep reports. Register the gap-filling raster hypothesis under the next free HackId with ledger, issue and runtime reporting when implementing it. Strict execution stops before the first affected dot. A visible picture qualifies the functional renderer only. `Service table and phase` (`crates/top-vdp/src/sms/raster.rs`), [U-0002](../unknowns/U-0002-md-vdp-slot-schedule-all-modes.md), [hack policy](../process/HACKS.md)

### Selection, state and persistence

Add **Power Base Converter** (stable value `pbc`) to desktop and libretro **Cartridge system** at pre-load. Keep two pieces of the resolved launch request: SMS payload family for extraction/mapper selection and MD/PBC host for construction. Auto never yields PBC, even for an image previously identified as SMS. Retain an explicit per-content override by payload identity. Use the same resolver for library Open, archive member, headless and pathless libretro bytes. Present host model/region and cartridge/card slot as load-time settings. Reject identified foreign content and unsupported combinations before installing a session. Report the resolved host as Mega Drive with Power Base Converter. Supply actual region, field ratio, 4:3 TV picture and host PSG PCM from the MD session. Expose a distinct converter Pause binding (libretro joypad Select by default) alongside pad Start and host Reset. [Session and classification contracts](#identification-libretro-desktop-and-sweep), [presentation contract](0005-presentation-enhancement-integrity.md)

Use MD Slot/Positional/File machinery with a distinct MD/PBC profile discriminator, versioned PBC chunks and behaviour epoch. Include host revision/region, clocks, original converter, entry preset, media slot, whole payload SHA-256 and length, patches, board wiring/geometry, peripherals and machine-affecting policies in resolved identity for state, movies and netplay. Preserve native MD File decoding by treating the older native layout as native only. Store PBC-only VDP, PSG, I/O and converter state in separate versioned PBC chunks. Keep both `PortScalars` and its enclosing `MdScalars` layout fixed. Append PBC transaction `Target` values after the existing values, preserve every native discriminant and admit the new targets only for the PBC profile. Validate identity, lengths, invariants and continuation versions in staging before mutation. Reject native MD, SMS, GG, other media and mismatched PBC profiles, even for identical ROM bytes. [State contract](0003-state-model.md)

Save CPU reset/continuation, scheduler receipts and pending effects, overlay and reset level, mapper latches, mirrored WRAM once, battery RAM, host events, Pause edge and last accepted NMI, resolved pin/H latch and IRQ state. Include byte-command phase, address, buffer, queued transfers, raster and partial sprite evaluation, palette memory, PSG and mixer phase. Restore mid-field with the existing prefix/recovery rules. Only confirmed effects publish battery bytes. Route PBC through the existing SMS battery stem builder in `top-session/src/persistence.rs`. Use exactly `SaveKey{MasterSystem, payload SHA-256, SRAM geometry}` and the existing SMS stem, with no new system value. Validate exact length on import. Two live sessions using one file follow last-confirmed-write. A card or board without SRAM exposes no battery. Frontends use their existing save transport, including libretro SAVE_RAM with stable storage for the loaded game. A savestate restores live SRAM as part of the machine. Loading a savestate, rolling back or rejecting a load never flushes SRAM to disk. [SMS cartridge](../../crates/top-cart/src/sms/mod.rs), [ADR-0003 effects](0003-state-model.md#10-effects-persistence-output-in-progress-and-host-events)

### Serial implementation cuts

Each row depends on the preceding row. Keep PBC private to core fixtures until the session and resolver can validate the whole load. Acceptance uses synthetic media and deterministic cuts. PR 1 and PR 2 must each compare existing native MD golden state bytes, schema description and sweep hashes against the pre-PBC baseline. All three must be byte-identical.

| PR | Files and responsibility | Acceptance before advancing |
|---|---|---|
| 1 · Host and media | `top-core/src/md/{mod,machine,board,scheduler,decode}.rs`, new `md/pbc.rs`, `top-cart/src/sms/{mod,mapper}.rs`. Construct, admit masters, route memory and implement cold/warm reset. | MD1/MD2 first fetch at $0000 with entry registers/stack bytes. Zero MAIN cycles across power, reset release and a Mode 4 VDP IPL rise while MAIN is dormant. Trace Sound-only routes across all windows, including $8000+, with zero added bridge cycles or wait states. Check windows, RAM disable, both upper-address strobes, bank retention on reset, lone linear card and rejected dual media. Existing MD vector boot still runs. |
| 2 · Strobes and pins | `md/{pbc,chips,scheduler}.rs`, `top-io/src/{port,pad}.rs`, `top-core/src/sms/io.rs`, `top-vdp/src/ports.rs`. Connect byte ports, PSG and pins. In `md/chips.rs` source the enabled PBC line/frame IRQ as a level. In the `md/scheduler.rs` receivers deliver that level to Z80 INT and converter Pause edges to Z80 NMI. Preserve the native MD VINT pulse path. | Sweep all 256 low ports with upper-byte aliases. Held Up clears $DC.D0 while $DE/$F2 read $FF. Compare TH on both pad types, a single PSG write, held/released Pause across fields, byte order, address increment and IRQ held across IACK. Repeated debugger status peeks preserve flags and control phase. A CPU status read returns the pending flags and clears them and the phase once. Verify the native MD INT pulse trace. Trace zero added T-states. |
| 3a · Functional renderer only | `top-vdp/src/sms/render.rs` shared Mode 4 evaluator, MD `ports.rs`, `ports/render.rs` and `field.rs`, MD chip deadlines, `top-session/src/{video,palette}.rs`. Drive the evaluator at line granularity. | Check distinct tile rows, front/behind sprites, ninth-sprite overflow, collision, undoubled zoom, black legacy display, coincident status/IRQ and four MD DAC steps. Verify field durations and cumulative PCM in both regions. Label output “functional only” and “provisional raster timing (U-0002/U-0503)”. |
| 3b · Slot timing | `top-vdp/src/{mode4,ports}.rs`, MD chip deadlines and hack registry/ledger. Schedule the 19 active slots and ordered deferred service. Register the HackId with issue and runtime reporting. | Trace all 19 service opportunities, same-slot deferral, blank/pre-active service and palette commit before the coincident pixel. Strict stops before the first affected dot and reports the ID. Compare straight and split execution in Fast and Exact for identical traces, pixels, PCM and hashes. Retain “provisional raster timing (U-0002/U-0503)”. |
| 4 · Identity and saves | `md/machine/file.rs`, MD scalar/block enumeration, `top-session/src/{md,system,state,persistence,memory}.rs`. | Fresh matching session resumes at the second control byte, queued refill, held Pause and mid-line palette commit. Compare traces, pixels, PCM and final hash. Reject cross-profile loads atomically including SRAM. Decode golden native MD File states with unchanged results. Round-trip a battery between SMS and PBC through the shared stem builder in both directions. Reject wrong lengths, verify last-confirmed-write with two sessions, and check that cards, state loads and speculative effects produce no battery writes. |
| 5 · Explicit launch | `top-runtime/src/{content,session}.rs`, `apps/top-app/src/{library,launch,desktop/settings_ui}.rs`, `top-libretro/src/ffi.rs` and `ffi/{options,input,memory,state,video}.rs`. | Same bytes run as SMS in Auto and MD/PBC only on request, from desktop, archive and pathless libretro. Auto never yields PBC. An MD-cartridge launch of an SMS-extension image with Auto still fails. Default `MdOptions` and `MachineConfig` construct native MD. Verify load/unload, PAL/NTSC reporting, pad Start versus Pause, warm reset, save/state round trip, and diagnostics for ineligible hosts. Surface `video_accuracy_label()` in session and libretro diagnostics before enabling PBC launch. Run the `PBC diagnostic matrix` (`crates/top-core/src/md/pbc.rs`) with board, region and test revision recorded when available. |

### Policy resolutions and evidence that would change them

The orchestrator adopted Q-1 through Q-7 under the owner's delegation on 2026-12-07. The hardware unknowns stay open pending the measurements below.

| Question | Bounded implementation and settlement |
|---|---|
| Q-1 · What releases the PLA and selects media? (U-0442) | Use the single-medium handoff preset. The loader rejects any second program image. Keep U-0442 open. Trace PLA I2, both selects and $C000/$DFFF on named hardware before adding two program media or card gating. |
| Q-2 · Which devices follow warm Reset? (U-0501) | Select Z80-only restart with one policy constant in `md/pbc.rs`. Bump the behaviour epoch if U-0501 changes that policy. Write distinguishable mapper, RAM, VDP, PSG and I/O state, then compare hold, release and new power-on. |
| Q-3 · Where is byte steering implemented? (U-0502) | Keep the strobe boundary at the host decoder and control latch behind byte methods on `Ports`. Preserve the 68000 command path. Capture enables and data lanes on MD1 and MD2 before splitting either interface. |
| Q-4 · What constrains service and frame timing? (U-0503, U-0002) | Zero added waits and ordered service with provisional phase/blank slots. Require cut 3b trace evidence before claiming strict-mode behaviour. Capture /WAIT, strobes, VRAM and sync through active, blank and mid-line changes on both hosts, including PAL field length. |
| Q-5 · Which heights and post-register codes work? (U-0500, U-0411) | Use the 192-row fallback and retained code 10. Log both decisions with their respective unknown IDs in diagnostics. Probe 224/240 on each revision and distinguish CRAM from VRAM after a register command. |
| Q-6 · Does external FM affect readback? (U-0504) | Return $FF at $F0–$F2 and leave external FM outside this profile. Compare bus drive on named adapters before modelling external hardware. |
| Q-7 · Does Pause bounce, and what do driven pad pins read? (U-0505, U-0454) | Deliver one logical edge per Pause press. Put export TR readback in one named function so evidence for U-0454 can replace it. Record VA23 and NMI together, then sample direction/output combinations with passive and MD pads on named regional hosts. |

## X-SMS-LINK amendment — two Game Gears on a Gear-to-Gear cable

**Status: accepted (2026-12-08, orchestrator under the owner's delegation; review by claude-sonnet-5.5).** This amendment adds an explicit
desktop launch for two native NTSC GGs, powered on together with a cable
attached. The ordinary GG launch continues to use the disconnected board.

### Composition and time

Choose `System<GgPair>` in one native session. Its machine owns two
`SmsMachine` instances (ordered seats A and B), the cable, and a queue for pair-level events such as reset.
Each seat retains its 64-entry host input queue and reports capacity through
seat-scoped `sms_input_slots_remaining`. A pad event consumes a slot only on
its target seat. Accept pair reset only at the common cut and apply it once
to both seats before accepting subsequent pad changes at that cut. Reuse the board driver by factoring out its next
deadline, work at a tick, and exclusive-cut finalization. Each board keeps
its own CPU, bus grants, RAM, cartridge, raster and audio phase. Prefix
device, master, resource, memory-block and receipt IDs with the seat.
Use a two-master resource table and pass seat-specific master and resource
IDs into each bus. Give the VDP, cartridge and WRAM block enumerators a
seat-specific path in the pair, identical for immutable and mutable views.
Keep standalone paths and keys byte-for-byte, including `SVDP` and the
zero path. Use the same seat hierarchy for `describe_instances` and
`scalar_instances` so scalar and block ownership agree.

The pair driver alone advances time. It takes the minimum deadline across
both boards, input, UARTs and cable deliveries on the existing NTSC Md
grid. At a common tick T, a seat with nothing due skips board work and IRQ
settlement. Both boards reach the same exclusive cut T with all work at T
still due. The frame cut is one native GG field from their common field
origin. Within each phase, observers see seat A before B at a shared tick.
Both seats read the same delivered cable snapshot, and the driver resolves
their final outputs in one batch. Fast and Exact initially share the same
schedule.
[ADR-0002](0002-timebase-and-scheduling.md)

Two sessions exchanging host messages would make pad, pin and interrupt
sampling depend on delivery order. Even a reliably ordered byte stream
loses parallel transitions, mismatched baud rates and mid-byte state.
Running two complete frames and joining their outputs loses causality
within the field. A future rollback driver can instead run this whole pair
at each peer, exchange seat-tagged inputs, restore one checkpoint and
replay both boards. Transport and prediction stay outside the composition.

At the base of this proposal (`ae4d2d28`), `SmsSession` wraps one
`NativeSession<Sms>`, the runtime driver owns one boxed runtime session,
and libretro selects one session and returns false from
`retro_load_game_special`. Inspection found state contexts for netplay
and local recovery, but no linked-machine scheduler or peer transport in
these three crates. [Session](../../crates/top-session/src/sms.rs),
[runtime](../../crates/top-runtime/src/driver.rs),
[libretro entry points](../../crates/top-libretro/src/ffi.rs),
[libretro state contexts](../../crates/top-libretro/src/ffi/state.rs)

### Cable, registers and simultaneous effects

Implement the connected cable from `system §5.3` (`crates/top-sms/src/link.rs`).
The pair owns UARTs, request latches, resolved and delivered levels and
pending transitions in its scalars, outside serialized `Io`. Route linked
$01–$05 accesses and $DC/$DD pin aliases through the pair bus. Feed each
settled local /NMI into that seat's CPU sample via the existing `Received`
edge-ID contract. The provisional connected timing, levels and ordering use
[HACK-0015](../hacks/HACK-0015-gg-link-model.md). The consuming RX error clear
is a specified rule. It replaced HACK-0014 on 2026-12-22.

The disconnected path retains its own port methods, startup and identity.
Today $01 starts at $7F, $04 reads $FF, $03 retains its written value
and $05 reflects writable controls with the low three bits clear. A
standalone TX write schedules no cable event or NMI. Preserve alias
readback and existing File states. Hot-plugging and
independent reset are outside this amendment. Pair reset reapplies both
board presets together, clears link work and retains each seat's SRAM.
[Existing GG port model](../../crates/top-core/src/sms/io.rs)

### Identity, replay and presentation

Give the pair its own composition tag, behaviour epoch and state schema.
Encode in fixed A,B order both complete resolved board identities (including
boot/firmware, mapper and settings), both payload lengths and full SHA-256
hashes, and the cable model revision. Equal hashes are valid and occupy two
slots. The session's 32-byte content hash is SHA-256 of this canonical ordered
manifest. A `GgPair` counterpart of `SmsSessionIdentity` carries the manifest
and epoch into the handshake. Represent the pair as one `Stateful` chunk.
During load, validate identity, both scalar payloads and every block wire
before committing either seat. Advertise `preserves_state_on_load_failure = true`.
Failure preserves the whole pair, including SRAM, queues and cable state.

Seat A opens its cartridge's normal save slot. Seat B opens a derived
`link-b` slot for its own cartridge. On first use, seed B once from that
cartridge's normal slot (A's save for identical carts), or use the normal
fresh SRAM preset if absent. Existing B saves take precedence. Publish
battery writes only on confirmation.

One File or recovery state covers the common cut, both board states,
accepted inputs and effects, driven/resolved/delivered levels, pending
deliveries, TX/RX buffers and shifters, baud phase and deadlines, flags,
parallel arm/delay, both request latches, /NMI history and CPU edge IDs.
Use this same atomic unit in `StateContext::Netplay` and budget two machines
per rollback snapshot. Hash canonical fields in seat order. PR 3b defines
a replay codec in pair-session test support only. No production movie codec exists. Its fixture header declares the pair manifest,
initial durable hashes per seat and boot/checkpoint provenance. Record one
ordered stream of (emulated timestamp, seat, control, value) plus pair
reset events. Recompute cable traffic during replay. At confirmed cuts
compare the pair state and ordered per-seat video/PCM digests. Rewind,
prediction and correction discard provisional effects for both seats as a
unit. Apply the existing integrity gate across both seats; a pair requires
its own admission before any achievement or ranked claim. [ADR-0005 §§5–6, 10](0005-presentation-enhancement-integrity.md)

Desktop **Link two Game Gears** takes the selected native GG cartridge as A,
then offers **Use same cartridge** or a picker for B. Resolve both before
replacing the running session. Reject an ineligible board with the seat
and reason; cancellation preserves the current game. Start two independent
pads including Start on ports 0 (A) and 1 (B). For every field the session
digests each native 160×144 aperture and each stereo PCM stream separately,
then emits one 320×144 frame (A left, B right) with matching `AvInfo`.
A-only and B-only views crop that frame in the presenter. Audio focus is a
selector mix: copy the selected seat's L/R samples at unity gain, with zero
contribution from the other seat. Default to A. Both seats generate and
digest every PCM sample regardless of focus. View, focus and scaling stay
outside machine identity and state.

The v1 pair advertises debug, probe, layers and memory-map access as
unsupported in its caps. Strict-stop diagnostics still report the seat and
active hack IDs. Libretro retains single-content launch. Its existing video
sink can carry the composite, but a pair launch would also need a two-content
subsystem, pair persistence and input mapping.

### Serial implementation cuts

Paths below are relative to the repository. Each row is independently
reviewable and builds on the preceding row. Use generated fixtures.

| PR | Files and change | Acceptance |
|---|---|---|
| 1 · Composition | Factor board stepping and seat-specific WRAM paths in `crates/top-core/src/sms/{mod,bus,pair}.rs`. Parameterize VDP block paths in `crates/top-vdp/src/sms/mod.rs` and cartridge block paths in `crates/top-cart/src/sms/mod.rs`. | Verify unique pair block IDs, original standalone IDs and `schema_digest`, and flat standalone hot-path instruction counts. Run each seat against a standalone board with the same program and pad events and no EXT traffic. Compare board state hashes under standalone IDs, pictures and PCM at common cuts. Split cuts arbitrarily and check that a seat with nothing due at T performs no work. |
| 2 · Cable and UART | Add `sms/link.rs` and connected dispatch in `sms/{bus,pair}.rs` against system §5.3. Keep standalone `sms/io.rs` serialization intact. Gate provisional rules per the [hack policy](../process/HACKS.md). The separate HACK-0014 switch was part of this cut until the rule replaced it on 2026-12-22. | Walk seven wires both ways including contention, exchange distinct bytes simultaneously at all four rates and inject a bad stop. Probe read/complete, PC6/receive and re-arm ties at t−1, t, t+1. Reverse traversal and compare edge traces. Check strict stops, the error clear and the retained comparison policy. Verify standalone reads, schema digest, state hash goldens and File round trips against pre-link fixtures. |
| 3a · Core pair state | Implement pair identity, hashing, one chunk and pre-commit validation in `crates/top-core/src/sms/{pair,file}.rs` with `top-state` File and recovery coverage. | Restore fresh mid-bit, during the delivery delay and with held /NMI. Reject swapped distinct media, a changed second hash or epoch, truncated B and single↔pair loads. Verify every failure preserves live state and SRAM. Exercise equal hashes and the Netplay context. |
| 3b · Pair session | Add the pair session and fixture codec tests in `crates/top-session`. Wire ports, caps, composite frame, audio focus, state and battery through `src/{system,video,state,persistence,rewind,run_ahead}.rs` and the single-frame/single-sink contract in `crates/top-host-api/src/av.rs`. | Check 320×144 geometry and both halves, both pads and per-seat capacity. Change focus and check exact sink samples and both pre-mix digests. Compare straight, restored and corrected-input replay for both outputs, pair hash and confirmed writes. Verify standalone save continuity, first-use B seeding, independent writes and discarded speculative saves. |
| 4 · Desktop | Wire the pair session through `crates/top-runtime/src/{content,session,driver,input,video}.rs` and `apps/top-app/src/{library,launch,desktop,presenter}.rs`. | Launch same/different carts. Cancel or reject B before replacing A. Check both Start buttons, side-by-side and each presenter crop, audio focus, pair reset and resume. Single desktop and libretro launches retain their geometry and inputs. |

### Hardware question resolutions

The orchestrator accepted these implementation defaults on 2026-12-08.
[U-0444](../unknowns/U-0444-gg-link-port-serial-timing-and-nmi.md) tracks
the hardware measurements. Changes to observable policy bump the pair
behaviour epoch.

| Question | Resolution and evidence that would replace it |
|---|---|
| Q-8 · Divider and phase | Accept §5.3's rational deadlines and per-frame rate latch. Keep dividers and sample phases in one table. Capture both endpoints at all rates, back-to-back and during a mid-byte selector change. |
| Q-9 · Buffer and flag transitions | Accept §5.3's overwrite, disable and read/completion ordering. The consuming $04 read clears error (`consensus`, formerly [HACK-0014](../hacks/HACK-0014-gg-rx-error-clear.md)). Sweep strobes across start and stop bits, observing returned bytes, pins and flags. |
| Q-10 · Interrupt ties | Accept the instruction-delayed PC6 arm, disable winning a simultaneous fall, and a held source masking another edge, including a same-tick handoff. Sweep PC6 across instruction completion and align receive with NINT and $04 while tracing /NMI. |
| Q-11 · Cable delay and levels | Accept high idle and low-dominant resolution. Define `GG_LINK_DELAY_MD_TICKS = 1` in cable-model revision 1 for traversal-independent delivery. Measure propagation, floating pins, current-limited contention and startup on identified boards before revising the constant and cable revision. |

## A-SG amendment — SG-1000, SG-1000 II and SC-3000

**Status: accepted (2026-12-08, orchestrator under the owner's delegation; review by claude-sonnet-5.5).** This is the Phase 7 design for reference 373. I-SG3 supersedes the SG/SC exclusions in D5 and Q1 when both hosts can construct these profiles. C-SG adds a separate sweep. The Phase 7 plan and the evidence grades in `S-SG-SYS` (`crates/top-core/src/sms/mod.rs`) and `S-SG-VDP` (`crates/top-vdp/src/ti.rs`) govern the cuts below.

### Machine and clock selection

Add immutable board profiles to `System<Sms>`. Report SG-1000 (original or early discrete II) and SC-3000 as distinct systems. Auto selects original NTSC SG or NTSC SC. Expose early II explicitly. PAL SC becomes selectable only after I-SG1c passes. A sibling composition would duplicate the single-Z80 driver, accepted inputs, cut/restore and native session. An SMS compatibility switch would retain the wrong memory enables, I/O strobes and chip identity. Select wiring once, before the first fetch. SG-1000 II denotes the discrete 171-5141 here. Later 9118 and integrated 315-5066 revisions and Grandstand PAL SG need identified-board evidence before acquiring profiles. Surface the available discrete choice when a requested revision lacks a model. `Board survey and clock evidence` (`crates/top-core/src/sms/mod.rs`)

* In `top-core/src/sms/{mod,bus,io}.rs`, the board owns reset at cartridge $0000, IM 0 acknowledge ($FF by policy), 1 KiB SG or 2 KiB SC mirrored WRAM, cart RAM takeover, pad lines and edge-triggered Pause (SC RESET). Host machine reset reapplies the cold policy. Pressing the physical contact delivers one NMI and preserves RAM and devices. Start without BIOS, SMS memory control, FM or GG stereo. Give SG its low-byte decode and SC a set of independent PSG/VDP/PPI selects. Commit *all* selected strobes, including side effects of both reads, in one bus effect. A single winning target loses observable effects. `Board and bus evidence` (`crates/top-core/src/sms/bus.rs`)
* In `top-core/src/sms/audio.rs` instantiate the existing `top_psg::Variant::Sn76489A` for the SN76489AN, with mono routed to both PCM lanes. Use its discrete zero-period reload (1024) and 15-stage noise generator. Use a named SG cold preset for reproducible undefined state, with zero-filled WRAM/VRAM, chip reset flags and muted PSG at deterministic phase. Keep the preset in identity. Verify the discrete sequence and write/clock tie through the board mixer. `Discrete sound and startup evidence` (`crates/top-core/src/sms/audio.rs`)
* NTSC SG, discrete II and SC use D2's profile-selected Md domain. At nominal TI input 10,738,635 Hz, one input takes 15 ticks, one dot takes 30 and one Z80 T-state or PSG input takes exactly 45 (3,579,545 Hz). Each 342-dot line has 228 T-states. The 9918A field has 262 lines, with 192 active rows. `TI raster` (`crates/top-vdp/src/ti.rs`), `board clock sources and confidence` (`crates/top-core/src/sms/mod.rs`)
* PAL SC alone uses a board-local Md epoch of 7,688,862,660,000 ticks/s, the least common multiple of the nominal 10,738,635 Hz video input and separate 3,580,000 Hz CPU/PSG oscillator (GCD 5 Hz). The respective periods are 716,000 and 2,147,727 ticks, both valid `ClockDef.period: NonZeroU32` values. Frequency error against each nominal is zero. Actual oscillator tolerance remains U-0520. A dot takes 1,432,000 ticks and the field rate is 10,738,635 / (684 × 313) Hz. Store absolute field and device deadlines in `u64` (about 27.77 days per origin). Use checked deadline arithmetic and wide rational intermediates for A/V conversion. `SC clock sources` (`crates/top-core/src/sms/mod.rs`)
* I-SG1c defines the profile timebase in `top-time`, supplies its CPU period to `top-z80` and the IRQ receiver, and feeds counted PSG input edges from `top-core/src/sms/audio.rs`. Advance directly between deadlines. The epoch starts at the cold preset's common origin. Save the epoch, clock phases/next edges and mixer remainder. D2's exclusive cut leaves events at the cut pending, and its tie order integrates the old mix and clocks the PSG before a coincident CPU write. The session derives rational A/V time from this profile's tick rate.

### Discrete TI video inside top-vdp

Construct a separate `TiVdp` in `top-vdp` for the discrete 9918A/9929A board selection. Sega retains its existing exhaustive `Revision` and `Config`. Give TI a distinct versioned state chunk for its eight registers, 4 KiB DRAM address permutation, command/prefetch and service latches, raster phase, last examined sprite, first excluded sprite and frame IRQ. The serialized Sega `legacy::Picture` and `SpriteLine` keep their exact layout. `Discrete/Sega comparison and evidence` (`crates/top-vdp/src/ti.rs`)

| Boundary | Ownership and behaviour |
|---|---|
| Shared picture operations | Extract stateless cell fetch/decode, glyph bits and sprite-row operations from `sms/legacy.rs`. Sega owns Mode 4 selection, SAT mask, global shift, text margin, scan lead and evaluation. TI decodes its three mode bits and supplies Graphics II masks, text origin +6, per-sprite early clock and its own evaluation order. Exclude the fifth sprite from pixels and coincidence. Count transparent pattern overlap of selected sprites even outside the picture. |
| Ports and status | TI applies R1.D7 addressing to each VRAM access and owns the control pair, 14-bit wrapping pointer, prefetch/write echo and pending transfer. Bit 7 of command byte two selects a register even for code 11. Reading status samples then clears D7:5 and aborts the pair. Frame pending AND frame enable drives /INT. CPU acknowledge preserves pending. Leave H/V counter reads undecoded. Sega keeps `idle_status`, `FRAME/OVERFLOW/COLLISION`, `FrameIrq` and `irq_asserted` in `sms/mod.rs`. |
| Timing | TI schedules transfer slots, last-active-line frame assertion, fifth index and coincidence. Sega retains `sms/raster.rs::STATUS_DOT` and the SMS/GG branches in `legacy.rs::step_legacy` with `Revision::line_event_dot`. |
| Palette and signal consumers | Sega keeps `PALETTE` and `legacy_palette` in `sms/legacy.rs` (fixed SMS codes or GG CRAM). Extend `sms/render.rs::VideoSignal` with explicitly tagged TI active/border indices after backdrop composition. Preserve the existing Sega signal encodings and capture hashes. `top-session` presents TI indices with a versioned nominal RGB table for the output part. Route `top-libretro/src/ffi/video.rs` and `top-app` through that conversion. Palette selection affects only presentation. |

#### I-SG1a signal consumers

- `top-vdp` produces `VideoSignal::ActiveTi` and `BorderTi` with the output
  part and the composed index. Sample X spans the 284-dot active-row window
  including horizontal borders. Graphics X starts at 13 and Text X at 19.
  The standalone picture exposes active rows and horizontal borders. The
  remaining raster still advances for frame and port timing.
- The `top-core::sms::pixel_code` adapter preserves the output part and border
  flag in the native `PixelCode`. The board will use source `DiscreteTiVdp`
  for field spans.
  The Sega light-phaser comparator and capture frame remain Sega consumers.
  Existing Sega encodings and capture digests use their original values.
- `top-session::Surface` resolves those tags to XRGB8888 via the versioned
  `TI_COMPOSITE` and `TI_COMPONENT` profiles. The 9928A and 9929A share the
  nominal component table. The desktop software-frame presenter and
  `top-libretro/src/ffi/video.rs::Presenter` receive this same resolved frame.
  Libretro applies host pixel packing after resolution. The profile IDs
  belong to presentation and do not enter emulated identity.
- The standalone device reports a timestamped first activation for logging
  and retains enabled and fired hack bits for composition. The shared session
  title lookup resolves HACK-0016 for UI/MCP. The I-SG1b board composition
  publishes the device's report and includes the configured hypothesis in
  the session's movie and netplay identity.

I-SG0 takes the Sega baseline from an identified `main` commit **before** extraction. Feed identical synthetic dot and port sequences to SMS1, SMS2 and GG for each of the four legacy modes and both directions across Mode 4. Keep expected emitted signal bytes, port reads, status/IRQ traces, capture hashes and serialized VDP chunk bytes. Replay against the extracted code and again after TI integration, including loading the original chunks. `Sega legacy contract` (`crates/top-vdp/src/sms/legacy.rs`)

### System resolution, board resolution and persistence

1. Use one resolver for loose files, archive members, scan/open and pathless libretro. In `top-content/src/identify.rs`, lift `excluded_path` for sg/sg1000 and sc/sc3000, update archive extension selection and replace the `!ROM_EXTENSIONS.contains(&"sg")` regression and declared-exclusion tests with positive routing cases. In `top-cart/src/identify.rs`, add SG and SC to `Family`, `DeclaredSystem::Supported(Family)` and `FamilyCandidates`. Retire the SG/SC declaration variants and their `FamilyError::Excluded` construction/display arms in `identify_family`. Replace the early `identify_md` SG foreign rejection with typed non-MD evidence while retaining strong MD header evidence for conflict resolution. Validate the container. A supported explicit pre-load system wins and reports conflicting evidence. In Auto a headerless .sg selects SG and .sc selects SC. Recognize an explicit SG/SC declaration without a filename. A conflicting strong header and SG/SC extension return Q1 typed ambiguity with candidates and retry before installing a session. Preserve Q1's successful MD/SMS/GG resolutions, including dual-header extension precedence. Neutral/pathless bytes follow Q1, with SG and SC available on override. Size and Z80 opcodes cannot distinguish them. Keep PBC an explicit SMS attachment.
2. After verified extraction, identify by SHA-256 of every payload byte and checked u64 length. Preserve repetitions, tails and bytes beyond the aperture. Resolve cartridge wiring separately in `top-cart/src/sms/{mod,mapper}.rs` by **explicit board → manifest wiring → board-evidence exception → provisional compatibility exception → default**. Persist an explicit typed choice in library/config by full payload SHA-256. Reapply it on reopen, rename or archive launch until changed or cleared. Clearing it resumes manifest/hash/default resolution. Report the source and addressable extent. Default both systems to linear through 48 KiB inclusive, holes reading $FF and ignoring writes, then Sega paged above 48 KiB. Preserve internal WRAM on both defaults. Keep the partial fourth page at 48 KiB + 1 and accept/hash the entire 5 MiB fixture with the 4 MiB paging aperture. An unknown board or odd length retains the loadable fallback and overrides.

   On 2026-12-08 the orchestrator, under the owner's delegation, approved two grounds for a family-scoped full-payload SHA-256 match. A board-evidence exception ties the payload to confirmed cartridge wiring. A **compatibility exception** is provisional loader policy. Use it only when no structural rule can select the wiring, board evidence for that payload is unavailable, and a repeatable comparison shows failure on the default board and recovery on the selected wiring. Keep the payload and input schedule fixed. For example, Dahjee A places RAM where the linear profile exposes ROM, so payload length alone cannot choose between them. `Program media and RAM decoding` (`crates/top-cart/src/sms/mod.rs`)

   Keep SG/SC entries in [one table file](../../crates/top-cart/src/sms/sg_exceptions.rs). For each compatibility exception record the full payload SHA-256, issue, build, field counts and observed class on each wiring. Link U-0530 or a dedicated unknown for the physical wiring. Show the user “board chosen by compatibility exception” and allow an explicit override. A missing entry always falls through to the loadable default. Promote the entry to a board-evidence exception when the physical wiring for the payload is confirmed, replace it when a structural rule can decide, and remove it if the observation stops reproducing.

3. A bare 32 KiB .sc gets ROM at $0000–7FFF, a hole through $BFFF and mirrored SC WRAM above (BASIC II A layout). Never infer expansion RAM from length. Offer typed II A, II B (+2 KiB at $8000), III A (+16 KiB there) and III B (32 KiB through $FFFF, disables internal RAM). Keep other evidenced boards selectable by wiring, including split ROM, Othello/The Castle, Dahjee and Loretta paging. Record unresolved/special peripherals in the sweep; do not identify a BASIC pack, tablet or Multivision machine by a filename. `Headerless media policy and board evidence` (`crates/top-cart/src/sms/mod.rs`)
4. Extend `SmsSessionIdentity` and the family File/Positional/Slot contracts with stable SG/II/SC board IDs, silicon, clock ratios and phase policy, cold preset, payload hash/length, cart wiring/RAM geometry, peripherals and behaviour epoch. Validate before mutating live state. Serialize volatile cart RAM, PPI modes/latches, pressed contacts and queued edges, NMI history, TI command/prefetch/transfer and sprite latches, all clock phases and mixer remainder. Use this identity in replay and netplay. A state saved before an exception existed may fail the identity check if Auto now selects different wiring. This is acceptable before the first public release. Filename, bindings and resolver provenance are diagnostic. Preserve old family tags/decoders and existing File fixtures.
5. Most SG/SC cartridges have no battery. Volatile expansion/BASIC RAM belongs to states only. Expose zero SAVE_RAM bytes and create no save file for those boards. All four BASIC overrides are volatile. Only manifest wiring that explicitly declares a battery, aperture and capacity participates in Q2: system (SG including II, or SC), full payload SHA-256, mapper aperture and capacity. Region and filename can share within a system. Isolate SG from SC and both from SMS/GG; the SMS/PBC exception stays local to that pair. Flush confirmed writes only. In `ffi/memory.rs`, expose visible WRAM (1 KiB SG, 2 KiB SC) followed by visible volatile cart RAM through the single `RETRO_MEMORY_SYSTEM_RAM` buffer. Map each physical slice at its decoded addresses with the correct mirrors. Omit disabled WRAM on III B. Test host reads and writes to each region and null pointer/zero length for `RETRO_MEMORY_SAVE_RAM` on volatile boards.

### SC keyboard and cassette boundary

Model the SC 8255A register interface in the board I/O module. Mode set, direction, output-latch clearing and port-C bit set/reset determine which pins drive the selector. Rows 0–6 read active-low matrix contacts, row 7 reads both pads. Keep modifiers as independent contacts and RESET on the NMI input. Expose physical contact IDs through the family session. `PPI wiring and matrix` (`crates/top-core/src/sms/io.rs`)

* Desktop enters and leaves keyboard capture from the SC input menu. Esc exits to the menu. Reserve Esc, function keys, host Ctrl/Alt/GUI shortcut chords and OS shortcuts. Suspend ordinary letter hotkeys and keyboard pad bindings (`Control::Key`, including arrows, A/S/D, Q/W/E and Enter) while capturing. Use configurable USB HID usages as binding identities, including alternate keys for SC contacts whose usual key is reserved. Gamepad buttons continue to drive row 7. Release old bindings on mode changes and clear held contacts on focus loss or unload.
* Libretro advertises the SC keyboard port/device through controller info and honours `retro_set_controller_port_device`. After each `input_poll`, sample mapped `RETROK_*` levels with `input_state(…, RETRO_DEVICE_KEYBOARD, …)`. Document RetroArch's Game Focus toggle for forwarding keys. Clear levels on device change/unload.
* On both hosts sample the held contact set at the frame boundary, diff against the previous set and queue changes with that emulated timestamp in stable contact-ID order. A press and release wholly between samples contributes no edge. Replay and netplay consume those same edges. Held modifiers survive a letter release or row change. RESET remains an independent input.

Defer cassette media, transport, recording and encoding. Retain the C4 output latch including bit-set/reset writes and expose the observed unplugged B7:B5 = 100 preset. Software can scan and use BASIC with those pins idle. A future tape attachment needs a timed input/output waveform, media identity and restorable position. Treat it as a new peripheral identity.

### Implementation cuts and acceptance

| Cut | Files and independently observable exit condition |
|---|---|
| I-SG0 · Sega baseline and extraction | Capture the pre-extraction `main` fixtures described above. Extract only shared picture operations. Require byte equality on all three Sega revisions, including VDP chunks and Mode 4 transitions. |
| I-SG1a · standalone TI VDP | Implement `TiVdp`, its chunk and its signal consumers. Test all four standard modes by index, wrapped prefetch, DRAM permutation, fifth index 4, transparent collision, IRQ enable and consecutive status reads. On a frame-assert/status-read tie the read sees the flag, then clears it. Verify the same result after a split and restore. Rerun I-SG0 fixtures. |
| I-SG1b · NTSC board, bus and sound | In `top-core/src/sms/{mod,bus,io,audio,file}.rs`, `top-cart/src/sms/` and `top-psg`, construct the three NTSC boards directly. Probe WRAM mirrors, takeover and all BASIC apertures, overlapping strobes and their effects, NMI hold, row 6 Shift, row 7 P2 left and unplugged B7:B5. Verify discrete noise, zero reload, write/clock tie and 228 T-states per line over 262 lines. Add SG/SC arms to exhaustive `Family` matches in session, runtime, libretro and app as the type expands. Keep public content routing gated until I-SG3. |
| I-SG1c · PAL SC clocks | Independent PAL profile cut in `top-time`, `top-z80`, `top-core/src/sms/{mod,audio,file}.rs` and the session A/V contract. Compare straight with split/restored runs across several 313-line fields, including coincident CPU, PSG and video deadlines. Compare bus, index, PCM and phase. With zero-origin clocks, count completed Z80 T-states, PSG inputs and video inputs over (0, t] against floor(f × t) at their respective frequencies at fractional checkpoints and over multiple seconds. Verify the terminal deadline is consumed exactly once across an exclusive cut. Gate PAL selection on this cut alone. |
| I-SG2 · host keyboard | Exercise a directly constructed SC session through desktop events, HID bindings, `top-runtime/src/input.rs`, `top-session/src/sms.rs` and libretro FFI input/device selection. Across successive boundaries hold Shift+letter, release the letter, change row and release Shift. Compare PPI bytes and replayed edges across hosts. Check reserved keys, capture exit, focus/unload releases, independent RESET and absence of duplicate pad input. |
| I-SG3 · identify and launch | After I-SG1b and I-SG2, enable SG/SC in cart/content identification and archives, session board choice/persistence, runtime content/session, app library/launch and libretro options, memory, state and video. Advertise NTSC even if I-SG1c is deferred. Exercise the same 32 KiB as .sg, .sc, archive and anonymous retry, four overrides including reopen, conflicting headers, odd/oversize payloads and existing Q1 cases. Compare MD header resolution for .bin/.md/.gen/.smd against main (valid copier framing where applicable). Check rational fps, save isolation, RAM exposure and MD→SC→GG reload. For the same payload save on II A, select II B and refuse restore before mutation. Compare the target state bytes before and after rejection. |
| C-SG · compatibility | `tools/compat-sweep/src/{main,run,run/sms}.rs`. Sweep No-Intro SG and SC serially, one extracted file at a time, cleaning up on every exit. Key resume by full payload hash, build, resolved profile/board, input script and emulated budget. Report boot/progress, video/PCM, pad or matrix response, required override, unsupported peripheral and timeout separately. Keep media out of reports and the repository. |

### Resolutions Q-12 through Q-18

| Question | Phase 7 decision and evidence that would change it |
|---|---|
| Q-12 · Which revisions and clocks? (U-0520) | Ship the three discrete NTSC boards first. PAL SC stays provisional until I-SG1c passes. Measure oscillators and compare chip-marked II/Grandstand traces before extending those identities. |
| Q-13 · What drives the bus? (U-0521, U-0528) | Deliver all selected effects. For a reproducible provisional SC read use $FF on float and bitwise AND on contention, under a dedicated registered bus-read hack in I-SG1b. Exercise both cases in a regression naming its HackId. Use $FF on interrupt acknowledge and 111 on bare SG pad D7:5. Replace the provisional values with named-board bus captures. |
| Q-14 · Which contacts close? (U-0522) | Deliver directly held matrix contacts, including chords, and defer phantom contacts until rectangle measurements identify ghost paths. Test unplugged B7:B5 = 100 while changing rows and toggling the C4 output latch. |
| Q-15 · Which cart owns RAM? (U-0523, U-0529, U-0530) | Remember overrides by full payload SHA-256 and apply the wiring precedence and linear-hole default above. Record reproducible default/selected-board results for a provisional compatibility exception. Trace enables on a pack identified with the payload before promoting it to a board-evidence exception. Equal BASIC ROM bytes can still require different overrides. |
| Q-16 · What survives power-up? (U-0524) | Use the versioned cold preset and retain state across NMI. Bump `BEHAVIOUR_EPOCH` whenever the preset changes. Revise on cold/discharge captures of RAM, VDP and PSG on identified boards. |
| Q-17 · When does TI service an access? (U-0525) | Use the documented mode-specific transfer budgets for conforming spacing. For provisional scheduling, complete at the end of the published mode budget, with the old buffer visible until completion; on a tie publish completion before CPU sampling and sample frame assertion before status clear. Label overspeed and exact-phase traces provisional pending strobe/VRAM/INT captures. Gate the provisional service phase and tie rules under a distinct registered timing hack in I-SG1a. Its named-ID test covers a simultaneous status clear and frame assertion. |
| Q-18 · Which address masks and colours? (U-0526, U-0527) | Use the spec's 99xx mask model, blank unsupported mixed modes, and test standard modes by index only in core. Version RGB tables in presentation. Exclude that palette ID from emulated state and replay identity. Revise masks from identified-chip page probes and nominal display conversion from documented signal-chain measurements. |

Each implementing cut registers its hypothesis before enabling it. Allocate a distinct HackId, registry entry, ledger and paired `tech-debt:hack` issue. Record the default, expose activation in logs/UI/MCP and movie/netplay metadata, and test disabling the hack and stopping in strict mode. [Hack registration policy](../process/HACKS.md)
