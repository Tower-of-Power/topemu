<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0034 — Game Boy Advance family

- Status: Accepted for [#478](https://github.com/Tower-of-Power/topemu/issues/478)
- Date: 2026-12-21
- Basis: [M-GBA #458](https://github.com/Tower-of-Power/topemu/issues/458) decisions D1–D10 and D14, the [approved plan] (D1–D14), and the [board], [DMA],
  [timers], [IRQ], [PPU], [sound], [PSG], [cart], [e-Reader], [Video Pak],
  [SIO], [ARM] and [firmware] specs.

## Composition and clocks

`System<Gba>` lives in `top_core::gba`. The board owns the scheduler, CPU bus,
WAITCNT, Game Pak prefetch, DMA, timers, IRQ, keypad, firmware mapping and
power state. It statically composes ARMv4T, AGB video and native AGB sound.
GB and GBC media use the AGB host profile of [ADR-0025], including its own
clock tag and PSG behavior. The native slot never switches CPU architecture.
Apply the module headers for hardware behavior, with NanoBoyAdvance as
D1's reference and pinned Mesen2 as the runnable differential oracle.
Adjudicate oracle differences against the spec and its recorded confidence.

Append `DomainId::Gba` in #484. The next free tag at this ADR's merge is
**14**. M-GB owns `Gb = 7` and [ADR-0033] reserves `Pce = 13` for #514.
Recheck both the enum and merged ADR reservations at #484's merge. Update
`top_time::Time::gba`, the family-local `GbaTimebase`, `top_bus::observe`
receipt decoding, `top_state::snapshot` cut encoding and the state
`Pod<DomainId>` codec together. Leave existing wire tags intact.
`GbaTimebase` admits only GBA times, including in compositions.

`Time::edge` is an absolute **6,291,456,000 Hz** edge index. A
16,777,216 Hz board cycle is 375 edges, a native PSG clock is 3,000
edges, and a 48 kHz period is 131,072 edges. The origin is cold power-on,
including direct entry. In the signatures below, `MasterCycle(u64)`
counts oscillator cycles since power-on, excluding STOP. The board projects
them to reference edges with a saved oscillator origin/phase. CPU bus
`Time`, `Timing`, `Limit`, receipts, host input times and session cuts
use reference edges. Device-local integer offsets use `MasterCycle`.
Use checked multiplication/addition and wide intermediates. Reserve
`u64::MAX` as a terminal exclusive horizon with no phase at that edge.

```rust
struct GbaCut(/* private u64 reference edge */);
impl TryFrom<Time> for GbaCut { type Error = CutError; /* checked tag */ }
impl From<GbaCut> for Time { /* Gba tag */ }

fn new_gba(config: GbaConfig) -> Result<System<Gba>, GbaConfigError>;
fn queue_input(&mut self, event: GbaInputEvent) -> Result<(), InputError>;
fn run_to(&mut self, target: GbaCut, out: &mut dyn FrameSink)
    -> Result<GbaCut, RunError>;
fn run_stoppable(&mut self, target: GbaCut, workspace: &mut GbaRunWorkspace,
    probes: &mut dyn GbaProbeSink) -> Result<GbaStop, RunError>;
```

These are family entry points on `System<Gba>`. `GbaRunWorkspace` holds
the private recovery slot and rewindable sink prefix. `GbaStop` returns
the accepted cut and tied reasons. Run and restore use half-open
`[from,T)`. A phase at T remains pending. Arbitrary reference edges are
legal cuts, including between oscillator edges. Validate the target,
ordering, composition and every external time tag before any mutation
or sink publication. A bad GBA or foreign receipt must leave the pending record
intact. Check master, sequence, grant/effect/end and owner against the
saved record. A cut at the current frontier is empty. Follow [ADR-0002],
[ADR-0004], [ADR-0013] and [ADR-0032]. See [ADR-0015] for link,
[ADR-0027] for durable seats and [ADR-0028] for common raster execution.

## Board seams

The signatures specify Rust types and ownership. #484 owns the adapters
and registration points. A device without its implementation cut uses only
its declared board baseline, with the corresponding feature capability off.
Use static concrete fields and bounded return values. Each device owns
its continuation and next deadline. #484 defines `MasterCycle` in
`top_time::gba` and the video seam types in `top_agb_ppu::ports`, which
the counter shell and real PPU both use. Publish `Mmio` and `MmioReply`
there and reuse them for sound and SIO in `top-core`. The PPU returns
signals without borrowing the board.

### ARM and DMA

Implement `Master::run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs,
limit: Limit) -> Stop` on #482's ARMv4T continuation. The board implements
`Bus::cycle(&mut self, req: &CycleReq) -> Access`,
`finish(&mut self, master: MasterId, seq: u32) -> Finish` and
`charge(&mut self, nominal: u16) -> u32`. Use `arm_cycle_req`, little-endian
lane helpers and `ArmInternalWork` from [ARM bus]. N/S, privilege, fetch/data,
raw byte address and right-justified payload come from ARM. ARM handles load
rotation and extension. The board picks effective N/S, aligned beats,
costs and result lanes. `charge(1)` consumes one oscillator clock on the
CPU timeline and may overlap DMA. SWP holds the CPU bus lock across the
read/write pair. Retry an existing `(master,seq)` before arbitrating new work.
The board keeps it posted until ownership can be granted. A grant at g for
an ordinary c-clock beat applies at `g + c * 375`. ARM bus effect and end
share the final beat edge. An intermediate physical beat can already have
applied at a cut while the logical transaction remains pending.

`Cpu::gba_bus_context(&self) -> ArmBusContext` in `top-arm` exposes visible
R15, ARM/Thumb state, execute address and the two pipeline entries
as a copyable snapshot. #482 exports the plain `ArmBusContext` in
`top_bus::arm` and uses a default-no-op `Bus::arm_context(&mut self,
at: u64, context: ArmBusContext)` before first issue and after context-changing
CPU progress. The callback hands the board the context during `Master::run`
without borrowing the CPU. Copy it into the request record on first issue
and use the live value for DMA timing. Pass the board's timestamped
IRQ level through the ARM sampled input, with FIQ inactive. ARM supplies pipeline words and
samples IRQ at its specified instruction phase. The board owns byte-lane
selection, last bus owner, DMA residue and the distinct protected BIOS
word. DMA owns each channel's data latch. Use the [board] and [DMA] rules
even when an access returns open bus. Prefetch belongs to the board and
uses the cartridge ROM beat path, with its own address/queue/countdown
and turnaround state. Keep prefetched data through save/load. Prefetch
effects cannot precede their deadlines or acquire CPU watch attribution.

Register stable board master IDs with `register_masters!`: ARM 0 and
DMA0–3 as 1–4. Prefetch uses a device source, with no independent CPU-bus
grant. Use [ADR-0032] with GBA's lowest-number priority, startup/drain
clocks, unit-boundary preemption and CPU lock. A newly ready DMA cannot
cancel a CPU beat already held. Publish all split beats individually and
one logical CPU access, even if a split spans a cut.

```rust
enum DmaRequest { VBlank, HBlank, CaptureLine, FifoA, FifoB }
enum CaptureControl { SampleArm, EndField }
fn request(&mut self, at: MasterCycle, line: DmaRequest); // Dma
fn capture_control(&mut self, at: MasterCycle, cmd: CaptureControl); // Dma
fn next_deadline(&self) -> Option<MasterCycle>; // Dma
```

PPU and sound deliver request edges, without reading or borrowing DMA
state. The controller checks channel eligibility at request time, retains
activation through `at + 2` and arbitrates when due. Enable-driven immediate
requests originate inside DMA. Capture control samples DMA3's own enable
and mode at the PPU-specified times. `EndField` is the line-162 disable
event and `SampleArm` is the outgoing line-162 boundary. Burst count,
coalescing, completion IRQ and working addresses remain DMA state. No
external DRQ is connected in this revision.

### PPU

```rust
fn next_deadline(&self) -> Option<MasterCycle>; // AgbPpu
fn next_field_edge(&self) -> MasterCycle; // pure line-160 entry prediction
fn advance_edge(&mut self, at: MasterCycle, out: &mut impl AgbPixelSink)
    -> PpuSignals;
fn try_port(&self, at: MasterCycle, beat: VideoBeat) -> PortGrant; // Ready or Retry
fn apply_port(&mut self, at: MasterCycle, beat: VideoBeat, op: PortOp) -> u32;
fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply;
```

`AgbPpu` owns palette, VRAM and OAM, raster/MMIO state and the ordered fetch
pipeline in `top-agb-ppu`. `VideoBeat` carries a byte address, port space, lane mask and size. `PortOp` is read or a low-width write.
The PPU resolves live writes and debugger peeks with the current display
mode. For a CPU or DMA read, retain the mapping from `begin_read` in the
held transaction. Use it for every `try_read_port` attempt and the final
`finish_read` data sample, including both grants of a split word.
`PpuSignals` carries IRQ bits, H/VBlank, capture request and capture control
strobes. `AgbPixelSink` receives ordered `(at, x: u16, y: u16, bgr555: u16)`
with emission at a master-cycle edge. When `capture_control` reports
`SampleArm`, the board calls `latch_capture` with DMA3's pre-bus enable and
special timing state. On `EndField`, clear DMA3 enable if still enabled.
When `capture_line` is set, post the ordinary DMA3 capture request. The
board converts output to reference
time and canonical spans. #484 implements a board-local counter shell on
this seam, including line edges. #489 replaces it with the real device.

Advance to the candidate grant edge and settle all PPU fetches effective
there before `try_port`. Denied beats retry one cycle later. A successful
video beat applies there, after the scheduled PPU sample. The next half
of a word starts from that grant. BG sample f blocks at f. Other ports'
f-labelled accesses settle at f+1 per [PPU] §2. An intervening bus write
can therefore affect the latter sample. The same renderer runs in Play
and Exact, including when pixels are discarded. A computed wait may skip
denied attempts only within a proven interval with no intervening
input, effect, stop or observable boundary. Prove against the one-cycle
retry reference by induction on attempted beats: identical PPU samples,
live bank, first free tick and data, no mutation on a denial, identical
suffix after the effect. Compare receipt/effect streams and cuts inside the
skipped interval as well as output. Fall back to the sequential path when
the proof's preconditions fail.

### Sound, cartridge and serial

```rust
enum Mmio { Read { offset: u16, size: Size },
            Write { offset: u16, size: Size, value: u32 } }
struct MmioReply { value: u32, decoded_lanes: u8 }

fn next_deadline(&self) -> Option<MasterCycle>; // Sound
fn clock_psg(&mut self, at: MasterCycle);
fn timer_overflow(&mut self, at: MasterCycle, timer: TimerId) -> FifoRequests;
fn latch_pwm(&mut self, at: MasterCycle) -> [i16; 2];
fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply;

fn next_deadline(&self) -> Option<GbaCut>; // Cartridge
fn advance(&mut self, at: GbaCut) -> CartSignals;
fn rom_beat(&mut self, at: GbaCut, beat: PakBeat, op: RomOp) -> CartAccess<u16>;
fn backup_byte(&mut self, at: GbaCut, raw_addr: u32, op: ByteOp) -> CartAccess<u8>;
fn apply_input(&mut self, at: GbaCut, input: &CartInput) -> CartSignals;

fn next_deadline(&self) -> Option<MasterCycle>; // Sio
fn drive(&self) -> SioDrive;
fn clock_edge(&mut self, at: MasterCycle) -> SioDrive;
fn receive(&mut self, at: GbaCut, pins: SioPins, shift: bool) -> SioSignals;
fn mmio(&mut self, at: MasterCycle, op: Mmio) -> MmioReply;
```

MMIO offsets are byte offsets from `04000000`. Data is right-justified and
lane bit 0 refers to the first addressed byte. The board supplies open bus
on undecoded lanes. Ordinary lanes commit in increasing address order at
one edge. Pass timer reload/control, KEYCNT and FIFO writes with their
original native width at that edge. In particular no FIFO word write may
be emulated as four byte writes.

`Sound` owns FIFO, PWM and mix routing and uses native `top_gb_apu` stems.
The board calls `timer_overflow` after reload and IRQ request, A then B,
before cascading. The returned `FifoRequests` is a two-bit set of logical
refill requests. Request DMA1/DMA2 at that edge with no synchronous FIFO
write. The selected DMA then sends four ordinary word writes to its fixed
working destination at their bus effect times. Apply the specified
pre-pop watermark and coalescing. Clock PSG and process timer pops before
latching PWM and applying bus writes. Sound owns the output area, sample
index and pending completed sample. The reference-grid sample event n
(one-based) is at `n * 131_072`. Preserve [sound] §7's integration on
`B(n) = floor(n * 131_072 / 375)` in master-cycle units. Complete the
integer area at `375 * B(n)` and queue it for emission at the exact
reference edge. This refines §7's emission timestamp without changing its
rounded integration windows or PCM values. The first area closes at
130,875 and emits at 131,072. In STOP the host sample grid continues with
silence for stopped intervals. PWM and PSG state and remaining deadlines
freeze. Integration windows stay anchored to the reference origin,
including across STOP. #484 runs the sample boundary with silence
until #495 supplies the mixer.

`PakBeat` carries raw byte address/window, latched halfword address,
effective N/S and initiator (`Arm`, `Dma(channel)`, `Prefetch`). Also carry
logical access address, original width and right-justified payload for
writes, plus beat index/count and DMA burst count with first/last-unit
flags. `RomOp` is read or a u16 write. `ByteOp` is read or a u8 write. The board
supplies beat timing, alignment and address-latch progression. The cart
owns decoded ROM, mirrors, overlays, GPIO and backup. A linear ROM-only
endpoint uses the same seam from #484. Time in the cartridge includes
STOP for battery RTC and already-running backup operations. The board
only clocks cartridge bus pins at committed beats. `CartAccess<T>` pairs
data with `CartSignals` (Game Pak IRQ requests and timestamped rumble
transitions). Drain signals after cartridge deadlines and bus effects.
Cartridge-internal edges precede a coincident bus beat. DMA framing
cannot change save geometry during play. The Video Pak decodes aligned
native halfword and word commands once at their last beat and ignores
byte writes to the mapper (U-2664). This preserves the width-sensitive
aliases across bus splitting. Apply ROM overlays after mirroring and
before prefetch. A live overlay change invalidates affected buffered
opcodes and the in-flight fill before its next read. Already issued CPU
pipeline words retain their data.

`SioDrive` gives driven pin mask and levels. `SioPins` is the resolved
SC/SD/SI/SO view for that seat. `SioSignals` carries serial IRQ and a distinct
GPIO SI wake request. `clock_edge` stages drive changes. `receive` samples
the common resolved levels, shifts only when `shift` is true, and commits
status before requesting IRQ. Local shift deadlines use `MasterCycle`.
The board delivers resolved wire edges on `GbaCut`, so a stopped seat can
wake without advancing its shifter. Standalone pins use disconnected
pull levels. Baseline #484 uses the board header's partial serial behavior.
#518 replaces it with Normal, Multiplayer and GPIO. UART and JOY Bus
remain out of scope. Use the cable barriers below for clock and MMIO edges.

## Same-edge policy (revision 1)

The first six rows settle an edge already in flight. New work starts only
in the last row. Rows with no event at that edge do no work. Device-local
latencies are added once to the generating edge using oscillator clocks.

| Order | Work at reference edge t |
| --- | --- |
| 1 | Close elapsed audio area, publish any due indexed sample, apply ordered session inputs and reset, then evaluate asynchronous wake. The returned prefix still excludes t at cut t. |
| 2 | Advance PPU samples, flags and request strobes. Settle cartridge deadlines and scheduled SIO wire edges. Capture arm and DMA request acceptance use the DMA controls before bus writes at this edge. |
| 3 | Clock PSG, process timer overflows in channel/cascade order (reload, request IRQ, pop FIFO, post DMA, cascade), apply due timer reload/control in that order, then latch PWM. Advance eligible prefetch through the elapsed clock before the bus effect can inspect its queue. |
| 4 | Publish already scheduled IE/IF/IME, wake and IRQ pin transitions at their individual due edges. Fold new IRQ requests over pending register state in dispatch order. Already scheduled publications are immutable. |
| 5 | Retry or apply the held CPU/DMA beat after device samples. Fold writes in lane order, then process bus-generated DMA, keypad and IRQ changes. Resolve SIO pin changes caused by those writes. Evaluate any asynchronous wake as soon as its generating input, cartridge or wire phase settles. A W1C at the same t follows a device request and wins for that bit in the publication scheduled for t+375 (U-2622). |
| 6 | Feed ARM's due samples and retirements using the published pin and committed data. Finalize the DMA unit and release ownership where due. A post-effect probe can see these commits. |
| 7 | Recompute ready channels and new grants. Held ownership and CPU lock take precedence. After DMA priority, start eligible CPU work. |

IRQ delay is that of [IRQ] (publish t+1, wake t+2, pin t+3 in cycles),
including deassertions. Snapshot ordered publications and pulse history.
Keep fetch recognition and previously latched CPSR.I in ARM. The choice of
device-before-MMIO preserves the PPU fetch and sound PWM contracts. Late
dispatch priority for acknowledge resolves the same-clock collision
deterministically pending U-2622. HALT and locked I/O wait do not stop the
device scheduler.

Require t-1/t/t+1 exclusive-cut witnesses, in reference ticks, around a
joint video fetch/CPU write, blanking DMA request vs. enable, timer
overflow/FIFO reset or timer reload, and IF request/W1C vs. IRQ sample.
Cuts t-1 and t omit the event at t. The cut at t+1 includes it without
advancing a further board cycle. Also compare accesses one **board cycle** before and after the
conflict, including DMA eligibility at t+750 and the old/new fetched
data. Check a cut before, on and after the first exact audio edge and
the earlier integration edge. For each, split and restore in both
execution modes and compare to an independently specified trace.

## Frame and STOP

For GBA, amend [ADR-0005] §2.1 rules 1–3 to use a bounded detector.
A physical publication edge is entry to PPU line 160, c=0. The next
visible picture begins at line 0. The normal host interval runs
between successive line-160 boundaries. Use
`frame_cut_rev = 1` for GBA. The first interval starts at power-on and,
with the specified reset phase and an uninterrupted oscillator, ends at
cycle 199,810 (74,928,750 reference edges). It is a startup interval.
Subsequent fields are 280,896 cycles (105,336,000 edges). Advertise the
exact ratio `16_777_216 / 280_896` Hz to the host (about 59.7275).
The line-160 DMA and flag transition are pending at the accepted edge.
Publish the already captured pixels only. Canonical picture is 240×160
with red in bits 0–4, green 5–9 and blue 10–14 (BGR555), streamed through
common canonical spans with an append-only GBA LCD source ID. Panel
transfer, blending, shaders and scaling are live presentation under
[ADR-0005] and [ADR-0006].

The pure `next_frame_cut(&self) -> Time` query returns the earlier of the
predicted live edge and the saved ceiling (one nominal field after
the host interval's start). The frame runner re-evaluates this bound
when the oscillator state changes. STOP can invalidate a predicted
edge. A ceiling without a real edge emits only the available prefix,
marked incomplete/unaligned, without producing guest raster/IRQ events.
Resume retains the physical picture frontier and accepts the next real
edge. Emit a complete field digest only for a complete captured picture
with a matching prefix. A File load without that prefix marks the
affected picture incomplete. Output at the exclusive edge belongs to
the next interval. Stoppable replay restores the machine and the
matching sink marks, partial line, PCM index and effect journals before
advancing once to the accepted cut.

#498 implements STOP with zero additional oscillator cycles at entry
after the qualifying bus effect and no extra wake delay in revision 1
(U-2671). Freeze oscillator phase and oscillator-driven deadlines,
suspend CPU grants and preserve queued IRQ state. Reference-timed
input, cartridge deadlines and cable delivery continue. On the first
resumed edge, settle any due cartridge work before bus grants.
Check keypad qualification, Game Pak IRQ and GPIO SI wake against the
published IE mask, independently of IME and CPSR.I. On a qualified
asynchronous edge, latch its wake source for IRQ delivery, restore the
oscillator mapping and resume on the first 375-edge boundary on
the pre-STOP phase grid strictly after the wake timestamp. That boundary
advances one oscillator cycle past the entry boundary. An event frozen one cycle
ahead is due there.
Route the wake's IRQ request on that edge through normal delayed IF/pin
publication. Non-waking edges update the corresponding input/pin state
without advancing frozen devices. Cable clocks do not shift a stopped
seat. Frame confirmation and further wake events can proceed while the
CPU remains asleep. This uses recorded times even without a host clock.

## Identity, inputs and claims

```rust
enum GbaConsole { Agb001, Ags001, Ags101, Oxy001, GameBoyPlayer }
enum BiosImage { Stock(Sha256), Open(Sha256) }
enum GbaBoot { StockIntro(Sha256), OpenIntro(Sha256),
               DirectCart { vectors: BiosImage, preset_rev: u16 },
               DirectMultiboot { vectors: BiosImage, preset_rev: u16 } }
enum SaveHardware { None, Sram32K, Flash64K(FlashId), Flash128K(FlashId),
                    Eeprom512B, Eeprom8K, EepromUnresolved }
enum GbaContent { NoPak, Cartridge(MediaId), Multiboot(MediaId) }
enum GbaInput { Keys(KeyMask), Cartridge(CartInput), ExternalSio(SioPins), Reset }
enum CartInput { Sensors(SensorSample), CardScan(CardId) }
struct SensorSample { solar: u8, gyro_z: U12, tilt_x: U12, tilt_y: U12 }
struct GbaInputEvent { at: GbaCut, seat: SeatId, seq: u64, input: GbaInput }
```

`GbaConfig` carries a validated `GbaIdentity`, immutable media handles
and cold inputs. `GbaIdentity` binds the fields below. `MediaId` is
effective byte length plus SHA-256. `FlashId` holds manufacturer and
device bytes. `KeyMask` is the active-high ten-switch mask and `U12` is a
checked 12-bit code. `SeatId` is zero-based (0 for
standalone). State/config identity includes console electrical row, boot
image digest and entry preset, effective media, resolved board wiring
(including mirroring, sensor and mapper choices), resolved save hardware,
active hacks/developer devices, clock/tie/frame/audio revisions, behavior
epoch and schema identity. Screen profile is a separate live setting
with the same model names. GBP uses the native GBA electrical baseline
until its separate host behavior is specified (U-2672). Direct entry
requires a real exception image and uses [firmware]'s handoff. Auto uses
approved stock with intro if available, otherwise the project open BIOS.
Explicit stock refuses absent, wrong-size or unapproved firmware before
construction. Firmware executes as guest code, including SWIs.

Resolve D6 once: explicit choice > effective-payload hash catalog > SDK
marker heuristic > no save. This overrides [backup]'s reference SRAM
fallback and provisional geometry inference. Only catalog or explicit
configuration resolves EEPROM size. File geometry and DMA frame length
can report corroboration/conflict. EEPROM-unresolved has no writable
backing. Persist using a separate durable key of media, resolved chip
and geometry plus seat namespace. No BIOS hash in the save path. Validate
declared import layout and geometry before opening backing for writes.
Back up the user's file before conversion. Canonical payload and RTC
persistence are separate. Flush only confirmed durable changes.

A cold reset starts a new session origin. An in-run reset is a timed
input with the existing reference frontier and cannot reset sample
indices. Session cold inputs contain per-seat initial save bytes and checked RTC
calendar/control seed with subsecond phase. Capture any host time/offset
conversion before instantiation and record the seed in movies and peer
handshake. Runtime events are ordered by (edge, seat, seq) with stable
per-seat sequence, rejecting late/foreign inputs before queue mutation
(out-of-order netplay uses rollback and replay). Sample sensors at the
accepted session slice start, then latch them in guest hardware at its
specified edge. Quantize at the host boundary. Defaults are dark, gyro
0x6C0 and tilt 0x392/0x3A0. Quantized values, key changes and card scans
are data in the input log. A card scan identifies one validated canonical swipe raster by its
hash and length in an immutable attachment set, with
width, format revision and [e-Reader] quirk 4 packing validated at load.
Apply at an oscillator edge before same-edge scan-start writes, using
the recorded FIFO order, and admit only at the scanner's defined scan
boundary. The state stores queued and active attachment identities and
mutable progress. Resolve and verify attachments before restore commit. RTC, sensors and
scans never consult the host during core execution. Rumble and developer
log messages go to confirmed effect sinks, with rollback suppression.

| Mode | Admission and failure |
| --- | --- |
| Open play / Inspect | All implemented identities, including open/direct and linked machines. Inspect marks tool use under ADR-0005. |
| Hardcore | Qualified standalone stock + intro only. Look up the effective submitted image. Refuse admission with developer ports, linked topology, live cheats/mutation or unqualified firmware/peripheral/content. |
| Ranked | Qualified standalone stock + intro and agreed cold evidence only, with the same exclusions. Terminate the claim before any desync resync. |
| Verify | Replay a sealed standalone stock + intro run from cold evidence and recorded input, with the same exclusions. Reject a mismatch. |

Claims use ADR-0005's single gate. Offer ordinary play when admission
fails. A disqualifying change during a claim first needs an explicit
transition out of it. Imported patches define a new effective image and
need their own eligibility. Live cheat definitions/enables use a timestamped
mutation path. User states and debugger writes are subject to the gate.
Private speculative slots follow the existing authorized drivers.
Emulator log ports are explicit developer devices outside the retail
memory map and admission. No claim becomes public merely because the
synthetic admission tests pass.

## Link and multiboot

`System<GbaLink>` in `gba::link` holds 2–4 ordered `Gba` seats and one
cable. Advance all to the least due reference edge, including a queued
wire delivery, before processing ties. On scheduled edges, collect
drive intents from all seats, resolve one pin vector from topology/levels,
then deliver to every seat from that immutable vector. At the end of
the MMIO phase repeat collect/resolve/deliver for changed GPIO levels,
without an extra shifter clock. Line responses that drive a later clock
edge enter the pending wire queue, with deadlines strictly later than
the delivery generating them. Never use seat visitation order to sample
another seat midway through a phase. Serialize wire phase, pending edges,
staged/sample state and within-seat serial continuation. Pause only the
stopped seat's internal serial clock. Timestamp and resolve external
edges through the same cable input path. No speculative advance across
another seat's potential wire effect absent [ADR-0008] proof.

One cut, frame slice, recovery slot and committed output prefix cover all
seats. Seat 0 anchors the slice, including its STOP ceiling. Carry the
other seat outputs with their own timestamps. A non-anchor picture
closing at the slice edge belongs to the next slice. Publish only
confirmed slices with per-seat video/audio and durable keys. Seat
selection, audio focus and window arrangement are host choices. Netplay
replicates the whole composition on each peer,
with recorded seat inputs and agreed topology, seat order, boot/media,
RTC and save evidence. Rollback and install a resync snapshot atomically.
A single remote GBA connected to a local simulated SIO endpoint is
outside the replication contract.

#524 resolves `.mb` only with the multiboot feature. Its cable path
constructs a guest sender and cartridge-less BIOS receiver using the
same scheduler, SIO and firmware boundary. The receiver launches using
guest firmware after transfer. The direct EWRAM preset is identified
separately and carries the payload digest and entry metadata. It never
asserts wire progress. Attach machine/topology identity before any seat
runs, so cable and direct movies/states are distinct.

## State, debugger and cut ownership

Use machine tags `GBA1` (standalone) and `GBLK` (link) and start
`behaviour_epoch = 1` at #484. `gba::state` owns Slot, Positional and
File composition using [ADR-0003]. Slot has a preallocated private
recovery image and can restore pending starts, grants, half-beats and
outputs with matching sink marks. File/Positional use keyed payloads
and explicit scalar layouts, with compatible firmware and read-only
media provided separately. Serialize event queues, oscillator/cut
frontiers, phases, mutable RAM and dirty lineage, pending device effects
and all in-flight continuations. Stage and validate all identities,
versions, lengths, phase/range constraints and ordered seat subtrees
before commit. Failure preserves machine, sinks and durable storage.
Media paths, transient renderer caches and debugger session history
are outside the machine image.

Paths without a crate prefix are under `crates/top-core/src/gba/`, except that
the console units are now in `crates/top-gba/src/` and `cart/` is in
`crates/top-cart/src/gba/`. Layouts
start at v1 unless specified. Each cut owns the tests for its part of the seam. #484 owns
the shared registration/storage glue. Later cuts add their own payload
and narrow wiring at the existing adapter. Workers can exercise device
contracts with synthetic fixtures before integration.

| Cut | Modules/files and deliverable | State allocation |
| --- | --- | --- |
| #482 CPU | `crates/top-arm/src/{cpu,bus,armv4t}.rs` and decoder/continuation work from [ARM] | Shared ARMv4T CPU layout owned by #482 in `schemas/shared.lock`. Embed by its published key/version |
| #484 Board | `{mod,board,dma,timers,irq,state,debug,ports}.rs`, `ppu_shell.rs` and baseline `sio.rs`. Owns typed frontiers, board adapter, ARM registration, shared domain codecs and PPU port types | `GBAB` bus/RAM/prefetch/IRQ/keypad/input frontier/field, `GBAD` DMA and `GBAT` timers. Baseline video counters and partial serial belong in `GBAB` v1 |
| #489 PPU1 | `crates/top-agb-ppu/src/{lib,timing,memory,text,obj,state}.rs`. Real PPU and immutable tile/sprite/palette views | `GBAV` raster, memory and Mode 0 pipeline. `GBAB` v2 removes counter shell |
| #492 PPU2 | `crates/top-agb-ppu/src/{affine,bitmap,compose}.rs`. Extend PPU pipeline/state, board capture hook and `frame.rs` canonical spans | `GBAV` v2 adds affine/mosaic/capture and partial span state |
| #495 Sound | `sound.rs`, native profile in `crates/top-gb-apu`. Connect timer seam and special DMA1/2 | `GBAS` board audio, FIFO/PWM and PCM integrator. Native shared PSG layout in `schemas/shared.lock` |
| #501 Cart | `cart/{mod,backup,flash,eeprom,gpio,rtc}.rs`. Typed resolver in `crates/top-cart/src/gba.rs`, confirmed import/export in `top-session/src/gba/saves.rs` under `crates/` | `GBAC` backup/RTC/GPIO parser, backing and deadlines. Align the backup header defaults with D6 in this cut |
| #498 Firmware | `firmware.rs`, `power.rs` and integration of `firmware/gba-openbios/` image from the firmware cut | `GBAF` boot latches and STOP/resume clock mapping. Move the protected BIOS word and POSTFLG from `GBAB` in its next version |
| #503 Session | `crates/top-session/src/gba/{mod,state,movie,netplay,debug}.rs`, resolver registration in `top-content`, aligned byte/half/word raw cheats in `top-cheats` and board overlay/mutation adapters | Host movie/peer manifest v1. Core File/Slot contract from #484 |
| #506 Claims | `crates/top-session/src/gba/integrity.rs`. Wire rules through existing gate | Cold evidence and eligibility revision in claim manifest |
| #509 Desktop | `apps/top-app/src/launch/gba.rs`, `desktop/gba.rs` there and `crates/top-ui` library, firmware, debugger and settings registration | Host settings only |
| #515 Sensors | `cart/sensors.rs`, `top-session/src/gba/peripherals.rs` under `crates/` and desktop input/haptics wiring | `GBAN` sensor latches, GPIO progress and motor level |
| #518 Local link | `sio.rs`, `link.rs` and `crates/top-session/src/gba/link.rs`, desktop seat views | `GBAI` serial state replaces the partial serial subrecord in next `GBAB`. `GBLK` wire/topology plus ordered nested seat images |
| #521 Linked netplay | `crates/top-session/src/gba/link/netplay.rs`. Reuse standalone rollback transport | Linked peer/movie manifest revision. Same atomic core slot |
| #524 Multiboot | `multiboot.rs`, extend firmware packaging and add .mb in shared resolver/desktop | `GBAM` launch mode, payload reference and immutable entry config. Guest transfer state in CPU, RAM and SIO |
| #527 e-Reader | `cart/ereader.rs`, `crates/top-session/src/gba/cards.rs`. Storage and card attachment loader | `GBAE` reader state, scan progress and mutable storage |
| #532 Video Pak | `cart/video_pak.rs`, cart catalog/resolver row and library badge | `GBAX` mapper registers and remap state |

Append layout digests to `schemas/gba.lock` at each core introduction or
layout change, and update `crates/top-core/tests/standalone_ids.rs`.
Use the next version of a shared GBA chunk in actual merge order, such as
the `GBAB` migrations above. Append layout versions for structural changes
and bump the behavior epoch for changes to existing execution, topology
semantics, master fingerprint or output policy, including replacement of
the board baselines. Adding an optional device behind a new identity
alone leaves existing behavior epochs valid. Reject states of incompatible
epochs or required chunk versions before commit. No implicit migration
from a counter-only or partial-serial board to a materially different one.

Expose `debug_view(&self, region: GbaRegion) -> GbaDebugView<'_>` and
`debug_peek(&self, at: GbaCut, addr: u32, width: Size) -> Result<u32, PeekError>`
at the current cut. These use frozen memory/latch views, with raw
region reads explicitly distinguished from CPU-effective mapped reads.
They do not consume FIFO/serial bits, modify BIOS/open bus, advance a
device or trigger a watch. `debug_write(&mut self, at: GbaCut, write:
GbaDebugWrite) -> Result<(), MutationError>` uses an admitted Exact
mutation at a stopped cut, queued as a host effect at that edge with
the same lane/write barriers and an explicit debugger writer ID. It
becomes visible only after the effect edge belongs to the accepted prefix. Keep ARM instruction and bus context for
disassembly, GDB, PC/step and register views. CPU watches see logical
fetch/read/write and completion. Physical beat records carry master,
sequence, seat, requested/effective N/S, address/lanes, grant/effect and
wait cause. DMA, PPU, prefetch and device writes are attributed to their
source in the device event and last-writer streams. Each exposure cut
ships its read/write contract, including side-effect-free I/O and memory
inspection. Share one non-generic debugger multiplexer in
`top-session::gba::debug`; Play uses the same scheduler without probe
allocation, and only opted-in views collect stems, fetch details or logs.

Per [ADR-0013], pre-phase stops request T and committed effects request
the strict reference successor T+1. The event stays stamped T. Apply
the same-master commit rule to retirements and new fetches. Keep all
equal-cut reasons in stable seat, master/source and semantic order.
Deliver the master receipt at grant and retain it across cuts. An observer
attaching during the transaction may read that saved grant as context
without publishing a second grant. Replay from the private entry slot
and sink marks whenever discovery crossed the accepted cut. Suppress discovery effects. User
loads begin a new observation history. Gates cover a stop during split
video/ROM accesses, prefetch, FIFO burst, STOP, and a pending SIO wire edge.
Record expected traces, cut edges and finite budgets in synthetic fixtures.
Use differential Play/Exact and Mesen2 runs as additional evidence.

[approved plan]: https://plans.paulo.dev/p/m-gba-game-boy-advance-no-topemu-5a31281e
[ADR-0002]: 0002-timebase-and-scheduling.md
[ADR-0003]: 0003-state-model.md
[ADR-0004]: 0004-cpu-core-form.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0006]: 0006-frontend-core-contract-and-video-backends.md
[ADR-0008]: 0008-effect-lookahead.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0015]: 0015-sms-gg-family.md
[ADR-0025]: 0025-game-boy-family.md
[ADR-0027]: 0027-atari-lynx-family.md
[ADR-0028]: 0028-snes-family.md
[ADR-0032]: 0032-multi-master-dma-arbitration.md
[ADR-0033]: 0033-pc-engine-family.md
[board]: ../../crates/top-core/src/gba/board.rs
[DMA]: ../../crates/top-gba/src/dma.rs
[timers]: ../../crates/top-gba/src/timers.rs
[IRQ]: ../../crates/top-gba/src/irq.rs
[PPU]: ../../crates/top-agb-ppu/src/lib.rs
[sound]: ../../crates/top-gba/src/sound.rs
[PSG]: ../../crates/top-gb-apu/src/lib.rs
[cart]: ../../crates/top-cart/src/gba/cart/mod.rs
[backup]: ../../crates/top-cart/src/gba/cart/backup.rs
[e-Reader]: ../../crates/top-cart/src/gba/cart/ereader.rs
[Video Pak]: ../../crates/top-cart/src/gba/cart/video_pak.rs
[SIO]: ../../crates/top-gba/src/sio.rs
[ARM]: ../../crates/top-arm/src/armv4t.rs
[ARM bus]: ../../crates/top-bus/src/arm.rs
[firmware]: ../../crates/top-gba/src/firmware.rs
