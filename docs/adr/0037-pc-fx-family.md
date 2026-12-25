<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0037 — PC-FX family

- Status — Accepted as implemented, 2026-12-24, by the architecture guardian under the owner's delegation. See "Review at acceptance" below.
- Date — 2026-12-21.
- Scope — M-PCFX (#856), native `System<Pcfx>` architecture and implementation gates.
- Basis — The in-tree specifications listed at the end and the
  [PC-FXGA feasibility report](../research/pcfx-fxga-feasibility.md).
  No emulator source was consulted for this decision.

Hardware facts and their confidence live in the specifications. This record
decides how they compose. "Clock" means one V810 clock (the board master).
"Tick" means one unit of the reference grid in §3.

## 1. Composition and ownership

`System<Pcfx>` is built from a resolved `PcfxProfile`. The profile is closed
and every field is part of machine identity.

| Part | Values | Rule |
| --- | --- | --- |
| Board | `Console`, `Fxga` | The card adds Aurora and the debugger parallel latch. |
| BIOS revision | `V100`, `V101`, `Fxga` | Exactly 1 MiB with the SHA-1 for the selected board. Console v1.00 is admitted and v1.01 remains pending. The card requires its own debugger/IPL ROM. |
| FX-BMP | `Absent`, `Fitted { bytes, aperture }` | Stock is `bytes = 0x20000` in the E8000000 window of the board spec. No other capacity is admitted until U-1717 is settled. Absent leaves the window unmapped: reads all ones, writes ignored. The gate register still stores bit 1. |
| Ports | two | No multitap. The device on a port (pad, mouse, none) is live machine state, changed by a timed host event without a restart. |

The content catalogue selects `Fxga` for *Same Game FX* and *N-nyuu* disc 1,
by SHA-256 of the concatenated two 2,048-byte boot sectors at the start of
the data track. All other disc boots select `Console`. A direct HuEXE
upload selects `Fxga` with an empty tray.

| Owner | Contract |
| --- | --- |
| `top-v810` | CPU, internal clocks, cache, exceptions, CPU continuation (#676). |
| `top-huc6272` | KING: KRAM, BG line generation, SCSI host and CD target, Rainbow and ADPCM transport (#687, #691, #703, #712). |
| `top-huc6271` | Rainbow decoder (#696). |
| `top-huc6270` | VDC, shared with PC Engine (#530, then #682). |
| `top-hucpsg` | PSG core, shared with PC Engine (#536). |
| `top-core/src/pcfx/` | Board, decode, waits, interrupts, timer, K-port, backup, HuC6261, SoundBox, its 48 kHz integrator and DC block (`soundbox::mixer`), and all wiring (#680, #682, #700). |
| `top-cart` / `top-content` | BIOS and disc admission through the shared resolver (#703, #708). |
| `top-session`, `top-runtime` | Session, prefix, saves, pacing, movies (#716, #721). |

CORE1 (#680) lands a machine that boots the synthetic mailbox ROM of
`testroms/pcfx`: CPU, DRAM, ROM, I/O, interrupts, timer, pads and mouse, the
video timing generator, blank video and timed silence. Unattached read/write chips drive no data, and the CPU reads open bus.
The write-only ports read zero. Accesses retain the board wait even while
the chip is absent. The video timing generator exposes its status and control
register and emits blank spans until composition lands. Such builds are
admitted for synthetic fixtures only and carry their own behaviour identity.

## 2. Where specifications disagree

| Subject | Conflict | Decision |
| --- | --- | --- |
| Master clock | The KING header quotes 21,477,273 Hz. The board header gives 945/44 MHz. | The board's exact fraction is the clock. The KING sector formula gives 143,181 clocks with either value, so no behaviour differs. |
| CD-DA period | The board table says "about 487.0 clocks". KING and the drive say 44,100 pairs/s with a pitch term. | Exact rational cadence (§3). 487 is a description, never a period. |
| PSG tick | The `top-hucpsg` header counts in master/6 and `F` ticks per entry. The SoundBox header asks for master/3 and `2F`. | On PC-FX the SoundBox header wins: the board clocks the PSG profile at master/3 with doubled periods. The PC Engine profile, its state layout and its goldens do not change. |
| ADPCM divider | R10 and KING R50 both name one. | KING R50 bits 3:2, as the SoundBox header selects (U-1746). |
| `DCC` sampling | The reference samples bit 0 at every raster. The HuC6261 header samples at raster 0. | The HuC6261 header. A field's length is therefore fixed when it starts. |
| Reset of K-port | Reset and power-on are one event, except for K-port state. | The board header note 21 as written, including the exception. |
| ADPCM half-clock | The reference rounds the deadline up to a whole clock. | The grid holds the half clock exactly. CPU effects only occur on whole clocks, so the guest sees the same order. |
| Device-edge detail | Chip headers describe behaviour per line or per request. §4 orders coincident events. | A chip header decides what an event does. This record decides the order of events at one tick. |

## 3. Time

### 3.1 Domain and grid

Add the append-only `DomainId::Pcfx`. It is **16** on the ledger of this
date (13 PC Engine, 14 GBA, 15 Jaguar). The number is re-checked when #680
merges and #680 takes the next free value. PC-FX has its own tag although its
grid equals the PC Engine grid: a PC Engine time is foreign here.

```text
R = 26,460,000,000 ticks per second = 2^8 × 3^3 × 5^7 × 7^2
M = 236,250,000/11 Hz (master = V810 clock)
Q = R / M = 1,232 ticks per clock (exact)
```

| Event | Exact period in ticks | Phase |
| --- | ---: | --- |
| Clock (CPU phase, bus wait) | 1,232 | tick 0 |
| Half clock | 616 | used by ADPCM only |
| Scan line (1365 clocks) | 1,681,680 | HuC6261, §3.2 |
| Field, 263 lines / 262 lines | 442,281,840 / 440,600,160 | raster wrap |
| VDC dot, 5 MHz / 7 MHz | 4,928 / 3,696 | free running from the reset edge, remainder kept across lines and clock changes |
| KING and Rainbow pixel | 4,928 | line clock 0 |
| PSG tick (master/3) | 3,696 | clocks `3n` from power-on. Reset does not move the grid. |
| ADPCM base tick (1365 half clocks) | 840,840 | first at reset edge + 1 clock |
| ADPCM nibble | base × 1, 2, 4 or 8 | countdown of the SoundBox header |
| Timer count | 1,232 | counts clocks. Underflow is `E × 1,232` after the enabling write, `E` as in board note 11 (largest 1,211,105,280) |
| K-port transfer (1536 clocks) | 1,892,352 | from the trigger effect |
| CD data sector (143,181 clocks) | 176,398,992 | from the READ command, then from each sector |
| SCSI pseudo-DMA pump (10 clocks) | 12,320 | clocks `10n` after the KING reset edge |
| CD-DA pair, pitch `p` in −32..=32 | 60,000,000 / (100 + `p`) | rational, below |
| Subcode symbol | every 6 CD-DA pairs | |
| 48 kHz output pair | 551,250 | `B(i) = i × 551,250` from power-on |

CD-DA uses an integer accumulator owned by the drive. On every clock while
the sample clock runs, `acc += 1,232 × (100 + p)`. When `acc >= 60,000,000`
a pair is consumed and `acc -= 60,000,000`. A pitch change keeps the residual.
A fresh play starts at `acc = 0`. Every CD-DA event is therefore on a whole
clock, and `top-huc6272` needs no grid arithmetic. At `p = 0` the long-run
rate is exactly 44,100 Hz.

The data sector uses the reference's floored count and not the 2× exact
period of 176,400,000 ticks, because transfer timing follows the reference
contract.

`u64::MAX` is the sentinel. The exclusive live horizon is
`H = u64::MAX - 26,460,000,000`, over 22 years from cold power. There is no
rebase or wrap. Every addition, multiplication, alignment and deadline is
checked; an operation that would schedule a live deadline at or past `H`
returns a deterministic horizon error before it commits. CORE1 reserves one maximum board countdown of lookahead at execution and
event ingress, so an admitted tick cannot partially commit a horizon-crossing
deadline. Every period and countdown in the table fits `u32`; absolute times are `u64`; products are
built in `u128` before narrowing. A CPU or chip budget is never an unchecked
cast of a tick difference.

### 3.2 Power-on and reset phases

At tick 0 the HuC6261 is at line position 1071, raster 0, with a 263-line
field. The raster steps to 1 at clock 1, the first line clock 0 is clock 294,
and the first raster wrap to 0 is clock 357,631. The V810 takes its first
phase at tick 0. A reset is admitted at the first whole clock at or after its
host stamp through `Cpu::request_reset`; a granted beat finishes first. The
board resets the devices at the tick on which the CPU reports the reset
exception, and they return to the phases above relative to that edge. The
PSG grid and the 48 kHz sample grid stay anchored at power-on.

### 3.3 Plumbing

This record is documentation only. **#680 lands the code**, with tests, and
keeps every other family's goldens byte-identical:

| Site | Change |
| --- | --- |
| `top-time` | `DomainId::Pcfx`, `Time::pcfx`, `PcfxTimebase` with checked conversions. Foreign operands are rejected at every boundary; comparing them inside `Timebase` is a programming error in both argument orders (ADR-0016). Every other timebase rejects `Pcfx`. |
| `top-state/src/codec.rs` | Accept the tag in the scalar codec. |
| `top-state/src/snapshot.rs` | Accept it in `get_cut`; check domain and live edge before loading. |
| `top-bus/src/observe.rs` | `domain_from_u8` and the tag tests. Events, pins, stops and probes carry it. |
| `top-host-api` | Exhaustive domain, guest CPU and source matches. Foreign or past input is refused before any queue changes. |
| `top-bus` | `GuestCpu::V810` and `av::SourceId::PcfxMixer` at wire tags 15 and 21. Atari 5200 landed first with guest CPU tag 14 and AV source tag 20. |

## 4. Scheduling and bus

### 4.1 Masters and the CPU bus

`register_masters!(PcfxMaster { Cpu, Video, King })`, in that order. `Video`
accounts for the HuC6261 and both VDCs, `King` for every KRAM, SCSI, drive
and SoundBox transfer. Only the V810 masters the main bus, so no `SharedBus`
projection or ADR-0032 grant arbitration applies to it. Video RAM and KRAM
each have their own owner. Their port handshakes can keep the CPU in WAIT
after the fixed board wait.
Each device supplies `next_edge` and ordered `service`; the scheduler scans
the deadlines against live state and uses the minimum.

The board implements `top_v810::Bus`. `word_bus` is decided from the fitted
part claims first, then from address bits 31:24:

| Access | `WordBus` |
| --- | --- |
| Memory `00` | `Native32` |
| Memory `A0`–`AF` | read `Split16`, write `Native32` |
| Memory `B0`–`BF` | read `Native32`, write `Split16` |
| All other memory, all I/O | `Split16` |
| A window claimed by a board part (§11) | what the part declares |

`cache_enabled` is true. A posted beat is granted on the tick it is posted.
The board computes the wait once, at the grant, from the board header
(DRAM page tracker updated at the grant), and applies the single device
effect at `effect = grant + wait × 1,232`, then calls `complete_bus`. A zero
wait applies on the same tick. The V810 never charges an external wait, and
no device charges one twice.

**Receipt.** The board persists, beside the CPU snapshot: the whole `Beat`,
the token (a strictly increasing grant ordinal), grant tick, wait, effect
tick and the result once applied. A load checks that the receipt equals
`Snapshot::bus_state` (through `Cpu::restore`), that the token is below the
next ordinal, that `effect = grant + wait × Q`, that the wait is one the
decode can produce for that beat, and that an unapplied effect is not before
the cursor. Split words are two beats with consecutive sequences. A CAXI lock
is held in the receipt until its release beat or a reset.

### 4.2 Tie order

A stage runs only when due. VDC-A precedes VDC-B wherever both are due.

| Order at tick t | Stage |
| --- | --- |
| 0. Cut and admission | Stop before the whole tick if required. Admit host events in acceptance order; reset supersedes old grants and deadlines as §3.2 says. |
| 1. Close audio | Integrate the held levels up to t. Publish the 48 kHz pair due at t. |
| 2. VDC dots | Finish fetch, SATB, VRAM DMA and pending CPU VRAM access slots due at t, in the quantum that precedes any raster transition. |
| 3. Video timing | The HuC6261 line event at t. Clock 0: latch registers; run the Rainbow raster steps, including a due block fetch; evaluate the KING BG microprogram for the line; give both lines to the mixer. Clock 1024: compose the VDC line, mix, emit the span, assert `HSYNC`. Clock 1072: step the raster, run the KING raster compare; on wrap assert `VSYNC`, sample `DCC`, set `O/E`, end the field; release `VSYNC` at raster 3. Release `HSYNC` at clock 1227 (7 MHz) or 1237 (5 MHz). |
| 4. SoundBox | ADPCM base tick, channel 0 then 1, including the KING word request, KRAM read, cursor and flags. |
| 5. Drive and KING transfers | Sector timer and target buffer, SCSI phase and REQ/ACK settle, CD-DA pair and subcode symbol, then pseudo-DMA pump or real DMA byte, including its KRAM word write. |
| 6. Board devices | PSG tick, timer underflow, K-port completion. |
| 7. Interrupt lines | OR each chip's causes, update ISR, compute the level, call `set_interrupts`. |
| 8. CPU | Apply the beat whose effect is due, then advance the CPU until it yields `Clock` or `Waiting`. If an effect changes a line, repeat stage 7 before the next CPU phase. |
| 9. Finish | Arm deadlines; emit probes in stage order. |

Revision 2, introduced by the KING/CD board composition, keeps the stage
order above. Timed debugger writes apply at stage 8 ahead of CPU effects.
IRQ lines are resampled after those writes. Disc changes take effect at
admission and cancel pending target reads. A media-provider fault stops at the exclusive edge
before it can publish audio, video or bus effects.

The board evaluates both video readers and the SoundBox word before the
SCSI and CPU KRAM writers on the same tick. Readers precede writers, and the CPU write
is last. The writers follow the official arbitration ranks. The HBlank rank
puts SoundBox above Rainbow; both only read, so their order here is not
observable while accesses are untimed. Video and audio readers use synchronous KRAM reads in this composition.
The line microprogram is evaluated at clock 0. Posted CPU writes and real SCSI
DMA words use the KING slot on the four-clock grid from line clock 0.
A same-bank real DMA write wins over a queued CPU request. A CPU access that
meets KING or VDC WAIT retains its board receipt and retries on a later V810
clock without paying the external wait again. A native B-window word write
retains its high half if the low half posted a write that still owns the port. The full hardware
slot timing and contention remain U-1726 and U-1727.

### 4.3 Witnesses

`t` is the tick of the device event, and the CPU effect is placed one clock
before, at, and one clock after it. In the IRQ row `t` is the instruction
boundary and the line rise is the event that moves. Each row also needs
exclusive cuts at grid ticks `t−1`, `t` and `t+1`, with the same result after
split and restore.

| Race | At t−1 clock | At t | At t+1 clock |
| --- | --- | --- | --- |
| CPU wait: beat effect vs any device event at `t` inside its wait | Effect applies first; the device sees it. | The device event runs first; the read returns the new device state and a write follows it. | Same as at `t`. |
| KRAM write vs BG line evaluation (clock 0) | Line shows the new word. | Line shows the old word. | Old word. |
| R14/R15 microprogram write vs line evaluation | This line uses it. | Next line. | Next line. |
| HuC6261 register write vs latch; palette write vs lookup | This line uses it. | Next lookup. | Next lookup. |
| KRAM write vs Rainbow block fetch; R40–R43 write vs raster step 0 | This block or raster uses it. | Old value. | Old value. |
| CPU VRAM write vs a VDC slot | The slot at `t` takes it. | Waits for the next slot. | Next slot. |
| KRAM write vs SoundBox word fetch of the same word | New word decoded. | Old word decoded. | Old word. |
| R50 divider or R10 write vs ADPCM tick | This reload uses it. | This reload keeps the old divider. | Old divider. |
| CPU KRAM write vs real DMA word at the same address | DMA value remains. | CPU value remains. | CPU value. |
| SCSI status read vs sector becoming available | Reads the prior bus state. | Sees the new state. | New state. |
| Timer acknowledge (TCR write) vs underflow | Underflow sets the request again. | Underflow then write: acknowledged. | Acknowledged. |
| K-port data-low read vs completion | Old word; END set afterwards. | New word; END cleared. | New word; END cleared. |
| KING status read vs raster compare | Pending set after the read. | Read returns and clears it. | Read returns and clears it. |
| IRQ raised vs instruction boundary at `t` | Line raised one clock early is accepted at `t`. | Accepted at `t`. | Not at `t`; accepted at the next eligible point. |
| `DCC` write vs raster wrap | New field uses it. | Following field. | Following field. |

ADPCM witnesses use even-numbered base ticks, which fall on whole clocks.
Tests place CPU effects only where a CPU can produce one.

### 4.4 Field cut

A field ends at the raster wrap to 0. Its length is known at its start, so
the next target is `previous wrap + N × 1365` clocks with `N` 262 or 263,
and no emitted span is in progress there. A reset moves the next wrap. If the new
wrap falls after the predicted target, the run still stops at the target,
that interval is incomplete and has no digest, and the next target comes
from the new state. An interval never exceeds 263 × 1365 clocks.

## 5. Stops, replay and continuations (ADR-0013)

Stops are exclusive cuts and never split a tick. Plain Play allocates no
recovery anchor.

- **Retirement boundary** is the tick of `Event::Retired`. Step stops after
  it, at the successor cut. A bit string is one step; `StringProgress` is a
  probe site, not a step boundary.
- **Exception boundary** is the tick of `Event::Exception`. `HandlerEntry`
  reports the handler PC before its first fetch.
- **Bus stops** report issue (`Request`, grant) and application (effect)
  separately.
- **Resume** consumes each resume key (site, master, PC, beat sequence, tick)
  once. CPU and device reasons tied on one tick are all reported, and
  resuming does not repeat any effect already applied.

Every unfinished operation is plain data: the V810 snapshot (bit strings,
DIV, FPU, split beats, cache maintenance, CAXI), the board receipt, KING DMA
and pseudo-DMA latches, pointers and counts, SCSI phase and handshake, drive
timers and CD-DA accumulator, ADPCM word, nibble and countdown, VDC pending
access and DMA, and the Rainbow schedule. Under revision 1 a Rainbow block
decodes atomically at window start, so its continuation is the KRAM address,
block count, window counter and both decoded strips. A paced decoder must
save its bit reader and predictors and takes a new epoch.

**The session owns the emitted A/V prefix**: spans and PCM strictly before
the winning cut. **The machine owns mixer continuity**: sample index, area
accumulator, held levels, gain and DC filter history. Restoring therefore
continues the exact PCM stream. A File load with no matching prefix starts
with an incomplete field.

## 6. Video

Video is NTSC. The source is `SourceId::PcfxMixer`, the HuC6261's digital
output before colour conversion.

| Bits | Contents |
| --- | --- |
| 31 | blank |
| 30–24 | source tag |
| 23–16 / 15–8 / 7–0 | Y / U / V |

A blank word has zero data. This layout is neither of the two that ADR-0030
classifies today: #680 adds an `av::pcfx` codec, makes `is_blank` test bit 31
for this source and makes `rgb_components` reject it.

Each raster 22..=261 emits one line, origin at its clock 0: 256 samples of
period 4,928 at 5 MHz, or 1024 samples of period 1,232 at 7 MHz. The line is
emitted at clock 1024. Blanking is not emitted. The field carries the
`O/E` parity only in interlace. The session resolves the **canonical surface
of 1024 × 240** by holding each sample over its clocks, converts with the
integer matrix of the HuC6261 header, and weaves interlaced fields to
1024 × 480 with row `2 × (r − 22) + O/E`. Pixel aspect is `5:16` (`5:8`
woven), which fits the 240-line picture to 4:3. Rates are
`2,250,000/37,609` Hz for 263 lines and `1,125,000/18,733` Hz for 262.

The digest is the shared `Field::digest` (VID2; every span period fits
`u32`), over YUV words. The YUV-to-RGB matrix is presentation, so settling
U-1744 changes no digest. Layer attribution and palette indices are
debugger-only.

## 7. Audio

Mixer revision 1 takes its chip arithmetic from the SoundBox header: PSG and
ADPCM levels in signed-16 units, ADPCM gain smoothing at base ticks, CD-DA
line gain producing Q8 units, and no clipping or crossfeed between sources.
The mix is a Q8 sum per side. CD-DA holds each pair until the next.

`top-core::pcfx::soundbox::mixer` integrates the held sum over `[B(i), B(i+1))`, divides once
by `256 × 551,250` truncating toward zero, then applies
`y = x − x_prev + trunc(64768 × y_prev / 65536)` in `i64` and saturates only
the output to `i16`. History is zero at cold power and survives guest reset.
Every intermediate fits `i64` by more than 16 bits; the bound is asserted.
Output is 48,000 Hz stereo under ADR-0005 AUD1. Volume, mute, scopes and host
resampling are presentation. A change to gain tables, smoothing, ratios,
integration or DC block is a new mixer revision and part of machine identity.

## 8. State and identity

ADR-0003 `Slot`, `Positional` and `File` apply. The File root chunk is
`PCFB` inside TOPS. The Positional layout description carries `PCFP` inside
TOPP. Paths are four ASCII bytes, block keys start at 1, traversal is in
(path, key) order.

| Chunk, version | Path | Contents and block keys |
| --- | --- | --- |
| `PCFB` v2 | `PCF0` | Board cursor, host queue and ordinals, DRAM page tracker, interrupt controller, timer, expansion reset, AR holds, backup gate, bus receipt, pending reset and mounted disc index. Key 1 DRAM (2 MiB). |
| `V810` | `CPU0` | `top_v810::Snapshot`, carrying its own behaviour revision. |
| `KING` v2 | `KING` | Registers, BG, Rainbow and ADPCM transport, SCSI host, DMA. Key 1 KRAM (1 MiB). |
| `CD00` v1 | `CD00` | Drive target: phase, buffer, timers, position, CD-DA and subcode. Key 1 staged sector buffer. Kept apart from `KING` so the target can be shared later. |
| `6270` | `VDC0`, `VDC1` | Shared VDC layout. Key 1 VRAM, key 2 SATB. |
| `FXVT` | `VCE0` | CORE1 timing-only encoder state and timing controls. |
| `6261` v1 | `VCE0` | HuC6261 registers, latches, line position, raster, field, dot remainder. Key 1 palette, key 2 line inputs. |
| `FXVC` v1 | `VID0` | Encoder deadline origin, VDC dot deadlines, reset phase and field cuts. |
| `RBOW` v1 | `RBOW` | Registers, quantisers, schedule. Key 1 timed strips, key 2 decoded frame capture. |
| `6230` v1 | `SND0` | ADPCM channels, gain filters and the held CD-DA pair. |
| `PCPS` | `PSG0` | Shared PSG layout. |
| `FXMX` v2 | `MIX0` | Sample index, area, held sum, DC history. |
| `FXIN` | `INPT` | Device per port, pad words, mouse accumulators, K-port control, END, latches, deadline. |
| `FXBI` | `BKUP` | Internal write generation. Key 1 32 KiB cells. |
| `FXBM` | `BMP0` | FX-BMP write generation. Key 1 card cells. Present only when fitted. |
| `AURA` v1 | `AURA` | Card only. Aurora front end, pixel and sprite engines. Keys 1–4 hold textures, the two frame buffers and depth. |
| `FXGA` v1 | `FXGA` | Card only. Debugger parallel latch. |

A chip crate supplies `Pod` scalars and stamped blocks; the board owns
traversal, chunk IDs and paths. A chunk appears when its cut lands, and the CORE1 profile without it
has a separate behaviour identity. CORE1's `FXVT` chunk holds timing and
its controls. The full #682 encoder replaces it with `6261` and `FXVC`;
the fixture `FXMX` v1 chunk carried the anchored silence sample ordinal. A device that is
added must not be inserted silently into an older identity's manifest.

Lock rows are append-only: `schemas/pcfx.lock` (new) for PC-FX chunks,
`schemas/shared.lock` for `V810`, `6270`, `RBOW`, `PCPS` and `AURA`. #680 adds the PC-FX
witness to `crates/top-core/tests/standalone_ids.rs`.

**Identity.** CORE1 uses behaviour epoch 1 and tie revision 1. The KING/CD
composition uses epoch 2 and tie revision 2. VIDEO1 uses epoch 3 and video
revision 2, keeping tie revision 2. Mounting the PSG uses epoch 4 and tie
revision 3. Epoch 5 retains those revisions and adopts the target's SEL-only
selection rule from the KING header. Epoch 6 and video revision 3 adopt the
line phase, sync width and pseudo-DMA send settled by the media pass. The
fingerprint covers
board, BIOS SHA-1, FX-BMP fit, capacity and aperture, port count, disc-set
manifest digests in order, patch digests, timing, tie, video-tap and mixer
revisions, PSG profile, enhancements and cold-fill policy. The V810
continuation digest goes in `MachineIdentity::continuations`. Cold fills are
deterministic: DRAM zero, KRAM `FFFF` words, other RAM as the headers say.
Mounted disc and tray position are live state; ROM and disc bytes are never
in a state.

**Load** validates, in this order and before touching anything: board, BIOS,
disc set, peripheral geometry, audio model and behaviour epoch; schema and
chunk versions; then domain, live edges, the CPU receipt, phases, indices,
accumulator and FIFO bounds. The whole load is staged and fails atomically.
Movies record timed input, device swap, reset and tray events by acceptance
ordinal.

## 9. Saves

Two independent stores, shared by every game and BIOS revision.

| Store | ID | Name | Bytes (one per cell) | File |
| --- | ---: | --- | ---: | --- |
| `PcfxSaveStore::Internal` | 0 | `internal` | 32,768 | `pcfx-internal.bkp` |
| `PcfxSaveStore::FxBmp` | 1 | `fxbmp` | 131,072 | `pcfx-fxbmp.bkp` |

A missing file starts from the formatted image of board note 20 and is not
created until a confirmed guest write. A wrong-sized or unreadable file is
reported and never overwritten. With FX-BMP absent that store does not exist.

Each store has its own write generation in machine state, raised when an
accepted write changes a byte, and its own persisted generation in the
session. The host is offered immutable confirmed generations only, writes
atomically under a per-store lock (the `ngcd_card.rs` contract), and
acknowledges each store separately with the generation actually published.
One store failing neither rolls back nor blocks the other; it retries from
confirmed bytes and keeps newer offers pending. Run-ahead, rollback, reverse
step and mid-field stops have no writer authority.

A user restore whose bytes differ from the primary copy of a store gives that
store a session-private working copy and detaches its writer for the rest of
the session; so does an external generation conflict. The detach flag lives
outside machine state, so a second load cannot clear it. The user is told.
Witnesses: game A, game B confirmed write, load A's old state, play, unload:
B's bytes are unchanged; two concurrent sessions; a failed flush of one
store; a predicted write discarded by run-ahead.

## 10. Integrity and debugger

The common ADR-0005 gate applies on every mode change, attachment, load and
command.

| Under Hardcore, Ranked or Verify | Decision |
| --- | --- |
| Debugger mutation, armed probes, extensions | Refused. |
| Cheats and value freezes | Refused. |
| Accelerated CD: any read or seek rate above the drive contract | Refused. Off by default. |
| Unqualified timing: overclock, wait removal, instant Rainbow or DMA options, sprite-limit removal | Refused. Each is off by default. |
| A profile not yet accepted by §12 (including every CORE1 fixture profile) | No claim is offered. |
| Unknown BIOS | Refused at boot. |
| `Fxga` board | No integrity claim until qualification. |
| Informed presentation | Refused in v1, as ADR-0005 decides. |

Debug spaces are separate for V810 memory and I/O, plus main RAM, ROM, both
backups, KRAM (16-bit words by bank and page), both VRAMs and SATBs, palette
and drive buffer. Peeks never consume a FIFO, advance an auto-increment,
acknowledge an interrupt or clear END. Writes are timed host events through
the gate. Events distinguish issue from application.

An observed run visits every master clock on which any chip can act, one
event at a time. That conservative schedule is the reference. An unobserved
run of the console board may **coast**: the CPU runs ahead through whole
instructions that touch only main RAM and the BIOS, up to the next clock on
which a chip can act or the CPU reaches a chip, and the chips then catch up in
one span. The card (`Fxga`) does not coast.

Coasting was admitted (#1897) after both schedules gave equal state, picture
and sound on every compared field of the BIOS menu, the BIOS audio player, a
synthetic disc and two commercial discs. The `coasting_equals_visiting_every_clock`
tests keep that rule. Any wider shortcut
needs the same comparison. Plain Play contains no observer call. A later
optimization reports the host cost per field of unarmed Play and of an armed
run with no matching probe.

## 11. Board seams and PC-FXGA

CORE1 keeps the eight seams of the feasibility report open and implements no
FXGA behaviour:

1. The HuC6261's lower-VDC input accepts another per-pixel palette-index
   source chosen by the board.
2. I/O `0x500000`–`0x5FFFFF` and its memory alias are unmapped on the console
   and claimable by a board part.
3. A part claiming them can receive a 32-bit access as one access
   (`Native32`).
4. Interrupt source 0 keeps its line, mask and level.
5. The BIOS mirror is a board decode decision a part can override inside.
6. BIOS digest, main RAM, KRAM size and mode are board parameters; a part has
   its own chunks, and console identity does not change.
7. The scheduler takes one more deadline source.
8. A program can be loaded at a session boundary.

Phase G uses these seams in the card profile. Aurora shares the V810
master-clock deadline with KING and feeds the lower encoder input even
when that input resolves to transparency. The card file and positional
state include the shared `AURA` chunk and a card parallel-latch chunk.
HuEXE startup applies segments in table and file order at cold cut zero.
The final file supplies the aligned entry, and the loader sets V810 r3 to
`0xE00`. The loader policy, ordered images and entry are part of the card's
state and replay identity. The console retains its existing layouts and epoch.
Card epoch 2 and video revision 2 follow the media pass.
Eligibility for integrity claims remains pending on both boards.

## 12. Rules CORE1 (#680) applies at the wiring

1. `top-v810`, `top-huc6272`, `top-huc6271`, `top-huc6270` and `top-hucpsg`
   depend only on the foundation crates, never on each other, `top-core` or
   the host.
2. Chips take time as their own units (V810 phases, master clocks, dots,
   rasters, PSG ticks). The board converts to ticks. A chip that accepts a
   `Time` uses only `DomainId::Pcfx` values from the board and converts no
   rate.
3. No chip holds another. KING owns KRAM and every transfer cursor. The board
   passes Rainbow its bytes, moves SoundBox words, and feeds the HuC6261 the
   KING, Rainbow and VDC lines by split borrows.
4. Chips expose interrupt levels. Only the board aggregates them.
5. External waits are charged once, at the board (§4.1).
6. The board calls every device reset at the reset tick (board note 21).
7. PC-FX additions to shared chips are configuration or separate state. PC
   Engine layouts, behaviour and goldens stay identical.

A public chip API that needs a different shape is adapted in `top-core::pcfx`
where possible. A change that moves an event or a tie amends this record.

## 13. Acceptance by cut

- **#680**: codec round trips and foreign-domain rejection; horizon ingress;
  power-on phases; wait table; interrupt and timer witnesses; the fixture
  stops, splits, restores during a CPU wait and reaches the same digest;
  standalone identity.
- **#682, #687, #691, #696**: their rows of §4.3; field and line spans at
  both dot clocks and interlace; restore inside a DMA beat.
- **#700**: PSG rate, ADPCM half-clock phase, split and restored PCM.
- **#703, #708, #712**: admission diagnostics, sector and CD-DA cadence
  including pitch changes.
- **#716, #721**: §9 witnesses, rewind, run-ahead, movies, retained prefixes.
  A profile is offered for integrity claims only after these pass.

The reference contract is Mednafen `pcfx` in accurate CPU mode, pinned as in
[the oracle notes](../tools/PCFX-ORACLE.md). Open hardware questions that can
move a decision here are U-1712 (waits), U-1726 and U-1727 (K-bus pacing),
U-1735 (CD-DA), U-1741 and U-1743 (video phases), U-1746–U-1748 (SoundBox)
and U-1751 (PSG profile). Evidence that moves a tie or a period takes a new
revision and epoch.

### Specifications and precedents

- [V810](../../crates/top-v810/src/lib.rs),
  [board](../../crates/top-core/src/pcfx/board.rs),
  [Aurora](../../crates/top-huc6273/src/lib.rs),
  [KING](../../crates/top-huc6272/src/lib.rs),
  [HuC6261](../../crates/top-core/src/pcfx/huc6261.rs),
  [Rainbow](../../crates/top-huc6271/src/lib.rs),
  [SoundBox](../../crates/top-core/src/pcfx/soundbox.rs),
  [PSG](../../crates/top-hucpsg/src/lib.rs),
  [VDC](../../crates/top-huc6270/src/lib.rs).
- [ADR-0003](0003-state-model.md), [ADR-0005](0005-presentation-enhancement-integrity.md),
  [ADR-0013](0013-debugger-stop-and-replay.md), [ADR-0016](0016-neo-geo-cd-family.md),
  [ADR-0030](0030-pixelcode-and-source-id.md),
  [ADR-0031](0031-wide-timebase-and-video-spans.md),
  [ADR-0032](0032-multi-master-dma-arbitration.md),
  [ADR-0033](0033-pc-engine-family.md).

## Review at acceptance (2026-12-24)

Accepted as implemented. The gate issue #671 and all 13 implementation
issues are closed; the epic #856 stays open. The numbers and names this
record reserves were compared with `main` at `c7d4a85c1`. The design was
not read again line by line. The notes say where the text and the code
differ today; in each of them the code and the lock file are the later
word, and none changes the decision.

1. The numbers are final: `DomainId::Pcfx = 16`, `SourceId::PcfxMixer = 21`,
   `GuestCpu::V810 = 15`. The Virtual Boy reuses this domain (ADR-0046).
2. `top-huc6273` exists and is missing from the owner table of §1.
3. ADR-0063 §4 leaves the PC-FX picture path as §6 describes it.
4. Still open: the qualification of BIOS v1.01, FX-BMP capacities other than
   the admitted one (U-1717), and eligibility for integrity claims on both
   boards.
