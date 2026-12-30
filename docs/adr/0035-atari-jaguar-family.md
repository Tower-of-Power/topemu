<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0035 — Atari Jaguar family

- Status: Accepted. Amended 2026-12-30 for the open boot ROM on a whole cartridge (#791).
  [ADR-0076](0076-execution-profiles-and-downgrade.md) amends the classification of Play approximations.
- Date: 2026-12-21
- Scope: Atari Jaguar cartridge and Jaguar CD, [M-JAG #523] and [architecture #575]
- Inputs: [board], [bus], [RISC], [Tom], [OP], [blitter], [Jerry], [Butch],
  [Microwire], [ports], [disc model] and [disc probe]

## Amendment (2026-12-30) — Open boot ROM for a whole cartridge (#791)

The Decision says that Automatic selection picks the TopEmu open boot ROM
only for a cartridge image without its boot header. This adds a second case:
a whole cartridge launched from the library when no console boot ROM is
available. No file is chosen, the BIOS folder holds none of the four
catalogued images, and the game's setting is Automatic. The open boot ROM
then starts it, as the open firmware of the XEGS (ADR-0039) and the Atari
5200 does.

This replaces a refusal, never a stock ROM that could have run. A notice at
the start says so, and the launch status and the log name the ROM. There is
no such fallback for a chosen file that is wrong, a named ROM that is
missing, a setting that names no known ROM, a disc, or Hardcore mode: each
is reported. Command lines that name their images stay strict.

The boot ROM is part of the machine identity, so a savestate or movie made
this way is refused after a stock ROM is added. Cartridge saves are not
affected. ADR-0091 leaves the selection of a launcher as it is until that
launcher moves to machine profiles. Review this rule then.

## Context

Jaguar shares one phrase-wide bus between the 68000, GPU, DSP, Object
Processor and blitter. Jaguar CD attaches to the cartridge port and adds
its own ROM, sector transport and serial streams. The CD mechanism's
microcontroller is outside guest address space. Model its pin and protocol
behaviour. Both board profiles execute the supplied firmware from reset
and leave media acceptance, boot handoff and Memory Track NVM routines
to the guest.

Use Atari's manuals for bus rules. Compare against Virtual Jaguar libretro
v3.16.0 at `128e158ea460cdf0ff76b1341b7ff12f1bc6c78e` with fast blitter,
idle skip, clock scaling, HLE and enhancements off. Record any reference
deviation, especially firmware assistance, and use MAME at the spec pins
as a second voice and BigPEmu as a black box. Record the resolved board,
firmware/media hashes, policies and cut with any comparison. Implement from
the merged headers and independently authored fixtures under the [clean-room
policy].

## Decision

### Family and device ownership

Construct one static `System<Jag>` in `top-core::jag` with a `cart` or `cd`
board profile and independently resolved NTSC/PAL region. The desktop has
**Jaguar** and **Jaguar CD** sidebar entries. Use the same composition and
machine tag in both, with the profile in the resolved identity. The CD
profile supports empty-tray power-on and accepts discs and the supported
cartridge-port topology. The session owns input journals, debugger
integration and durable saves.

| Owner | Contract |
| --- | --- |
| `top-core::jag::{mod,board}` | Composition, fitted memory, physical address selects, reset overlay, console ROM, board straps, host-event routing and cross-chip IRQ wiring. |
| `top-core::jag::bus` | Tom's board-facing MEMCON1/2, 24-bit decode and physical beats, DRAM/refresh, phrase arbiter, and timed `top-m68000` adapter. Reuse the unchanged CPU as in [ADR-0016]. |
| `top-jrisc` | One resumable RISC implementation with GPU and DSP variants. Own each core's ISA, pipeline, scoreboard, delay slots, local SRAM, control, and acknowledged bus continuation. |
| `top-tom::{video,op,blitter}` | `video` owns the raster, CLUT, both line buffers and scanout. `op` owns list traversal and draws into the selected buffer. `blitter` owns command/MMIO and resumable slots. Tom owns PIT, INT1 and CPU interrupt request. INT2's write effect clears the boost in the arbiter. Tom hosts the GPU instance. |
| `top-jerry` | Hosts the DSP instance and supplies its wave ROM window, PITs, JINTCTRL/DINT, SSI bit/word state, UART and host I/O decode. |
| `top-core::jag::{ports,cart}`, `top-cart::microwire` | Ports own pad matrix, row latch, tap sockets and motion. Cart owns cart-port selection, cart profile and EEPROM wiring. Microwire owns the chip protocol and emulated busy interval, with separate instances for cart and CD. |
| `top-butch`, `top-core::jag::{cdunit,drive}` | Butch owns MMIO, DSA handshake, FIFO/subcode and serial routing. `cdunit` installs the expansion ROM, CD EEPROM, pass-through and Memory Track wiring. `drive` models mechanism/tray, current media, seek, sector and serial deadlines. Butch has no main-bus DMA master. |
| `top-audio`, `top-bus::av` | Canonical integer-integrating resampler and shared native A/V ABI. `top-core::jag` owns the converter's continuation. |
| `top-content::{firmware::jag,disc}`, `top-session` | Host resolves immutable firmware, paths and media before core launch. Session binds profile, launch settings and topology and provides saves, A/V delivery and replay. No file I/O enters the board. |

### Firmware, region and reset

Resolve exactly one console ROM and one wave ROM on both profiles. Require
one CD expansion ROM on `cd`, even with an empty tray. Console ROM and CD
expansion ROM are separate sockets and selections. Accept native bytes by
length and exact SHA-1 for the catalogue rows. CRC32 is a lookup hint.
Bind the SHA-256 of each installed guest image and the selected role/class
in machine identity. These are identification fingerprints. [Board] note 8,
[Jerry] note 36, [Butch] note 9, [firmware hash sources], [CD and wave hashes].

| Role | Image / class | Bytes | SHA-1 | CRC32 |
| --- | --- | ---: | --- | --- |
| `jag-console-boot` | Series K / retail | 131,072 | `f8991b0c385f4e5002fa2a7e2f5e61e8c5213356` | `fb731aaa` |
| `jag-console-boot` | Model M / retail | 131,072 | `af643900fea84234e08b616a6d27f03f0a61db96` | `ae25bdf5` |
| `jag-console-boot` | Stubulator '93 / developer | 131,072 | `8377ff6c6527721e2e7f8458314d782925ce4590` | `e60277bb` |
| `jag-console-boot` | Stubulator '94 / developer | 131,072 | `4f87982b6e16072e58a5653a3f763c8b4b3bffcc` | `8d15dbc6` |
| `jag-console-boot` | User-supplied open boot ROM (budboot class), optional explicit replacement on `cart` | 131,072 | No stock hash. Bind the exact user file's SHA-256 at explicit selection. | — |
| `jag-console-boot` | TopEmu open boot ROM, built from `firmware/jag-open` and carried by TopEmu | 131,072 | `205662bd61ba631f8d53874a45183d9e5af18ca9` | — |
| `jag-cd-expansion` | Retail CD BIOS | 262,144 | `73883e7a6e9b132452436f7ab1aeaeb0776428e5` | `687068d5` |
| `jag-cd-expansion` | Developer CD BIOS | 262,144 | `d61b7b5912118f114ef00cf44966a5ef62e455a5` | `55a0669c` |
| `jag-jerry-wave` | Jerry's internal read-only wave ROM | 4,096 | `58117e11fd6478c521fbd3fdbe157f39567552f0` | `7a25ee5b` |

The launch default is Series K and, on `cd`, the retail expansion ROM on
the Butch 2 model. Model M is an explicit retail selection. NTSC is the
default if there is no region selection. Either retail console row can
use either region. Stubulators and the open replacement are explicit
development configurations on `cart`. Allow an explicit developer CD
row with Series K, Model M or either Stubulator on the emulated Butch 2
interface, diagnostic only until pairing milestones are recorded. Refuse
a Stubulator with retail CD BIOS at launch. Butch 1 is outside this board
slice. Track actual firmware and hardware pairings under U-2864.

The TopEmu open boot ROM (amended 2026-12-23) needs no file. It is an
explicit choice on `cart` with its own console class and image hash in the
machine identity. Automatic selection never picks it, with the one
exception below. A cartridge that
fails under one ROM is never retried under another, and `cd` refuses it.
It takes no sideloads. Its integrity claims have their own refusal, so
qualifying a stock row later does not admit it. The wave ROM stays required.

The exception (amended 2026-12-25, #4457) is a cartridge image without its
boot header, the first 8 KiB. No stock retail ROM can start it, because the
block they check is missing, and it is the common catalogue format of
retail cartridges. Choose its boot ROM before power-on in this order: the
game's own setting, if that ROM can start the image; a development boot ROM
that is at hand, which takes it as a sideload; otherwise the TopEmu open
boot ROM, which starts it as a cartridge whose header area is erased. This
replaces a refusal, never a stock ROM that could have run. The launch
status and the log name the ROM. Hardcore mode refuses these images under
every ROM. An executable has no such fallback: it needs the ready point of
a development ROM.

Reject missing, mismatched and ambiguous required files before reset.
Include profile, role, requested image, expected length and accepted
hashes, and report any found length/hash or incompatible pairing.
Never substitute one firmware selection for another. Missing or different
wave data blocks power-on. Emitted guest errors after a successful launch
are guest outcomes and use a separate diagnostic.

Run console reset vectors from the ROM0 overlay, with first MEMCON1 write
switching decode at its bus effect. In ROMHI=1 the installed console ROM
is at `$E00000` and CD ROM at `$800000` on the expansion select. Keep GPU
GO while locked, startup at `$FF0008`, and unlock as a distinct board event.
Reset re-enters the firmware and discards invalidated volatile continuations.
Retain mounted media and durable contents through soft reset. Device
selection, reset and EEPROM command retention follow the component specs.

### Time grid

Reserve `DomainId::Jag = 15` for both profiles. This is the next free domain
on main after `Pce = 13` and `Gba = 14` in [ADR-0033] and [ADR-0034].
All observable console and transport events are on this grid. Use
`Composition::REFERENCE_DOMAIN = DomainId::Jag` and `top_time::JagTimebase`.
The drive needs neither its own tag nor the Mega CD-specific
`DriveClock::nominal`. Its crystal rates identify physical components;
the mechanism model schedules protocol, transport and serial deadlines.

Let `F` be nominal PCLK/VCLK, 26,590,906 Hz NTSC or 26,593,900 Hz PAL.
CPU clock is exactly `F/2` (13,295,453 or 13,296,950 Hz). GPU/DSP and the
system bus use `F`; scanout advances its raster at VCLK `F` and emits a
sample every `1 + PWIDTH` VCLK edges. Internal SSI uses
`F / (2 × (SCLK + 1))` bit clocks and `F / (64 × (SCLK + 1))` stereo
frames. Jerry's CLK1–3 stores leave the emulated rates as resolved.
Stock scaling is 1/1. Reserve 5/4 as the sole non-stock ratio for the
options cut. Scale the whole console lattice together, including CPU,
video, internal SSI and system timers. CD transport, external SSI,
canonical audio and independently timed physical save devices keep their
wall-independent emulated seconds. Reject other ratios. The hardware
regions and ratios come from [board] note 3, [Jerry] notes 9 and 14, and
[Butch] notes 4 and 6.

Choose `R = lcm(n, 64 × 88,200, 48,000)` ticks/s where `n/d` is the
reduced effective system Hz. The factor 64 represents both edges of
each of 32 serial bit clocks per stereo pair at the fastest data rate.
Each primitive period is `(R/n) × d` for the system or `R/rate` for
a fixed external edge. Define `S` as one effective system period.

| Period in reference ticks | NTSC | PAL |
| --- | ---: | ---: |
| `R`, ticks per second at either multiplier | 375,250,865,472,000 | 7,505,862,336,000 |
| `S`, stock | 14,112,000 | 282,240 |
| `S`, 5/4 | 11,289,600 | 225,792 |
| One 68000 clock | `2S` | `2S` |
| Tom dot | `(1 + PWIDTH)S` | `(1 + PWIDTH)S` |
| Jerry internal bit half-period / pair | `(1 + SCLK)S` / `64(1 + SCLK)S` | Same formula |
| Sector 75/s / 150/s | 5,003,344,872,960 / 2,501,672,436,480 | 100,078,164,480 / 50,039,082,240 |
| Serial pair 44,100/s / 88,200/s | 8,509,089,920 / 4,254,544,960 | 170,200,960 / 85,100,480 |
| External bit half-period, 1× / 2× data | 132,954,530 / 66,477,265 | 2,659,390 / 1,329,695 |
| Canonical stereo pair, 48,000/s | 7,817,726,364 | 156,372,132 |

The data transport uses 588 pairs per sector. CD-DA uses 75 sectors/s and
44,100 pairs/s at native pitch even if the data speed selection is 2×.
Install data-rate changes at a complete sector boundary, or at stream start
when stopped. Retain the current sector, word, bit, clock-source and next
edge across a cut. With no valid drive clock Jerry in slave mode receives no
edges. This is the initial policy for U-2867.

[ADR-0031]'s `NonZeroU64` period and `u64` phase are required. The largest
listed periodic transport period is 5,003,344,872,960. The full 16-bit by
16-bit timer product is at most `2^32 × S`, bounded by
60,610,578,481,152,000. A maximum Tom line is `2 × 1024 × S`, and
a maximum field is `2048 × 1024 × S`. All fit in `u64`, including full
line cuts, and every clock phase is in `[0, period)`. Use checked wide
intermediates for rescaling and deadline addition. Anchor periodic edges
and 48 kHz interval zero at power-on. Reset restarts local dividers at the
documented effects without reanchoring absolute time or audio. For finite
physical delays expressed in seconds use the first grid edge at or after
the exact due instant. Keep periodic progress on its lattice.

Reserve `u64::MAX` as an exclusive terminal horizon, about 13.66 hours in
NTSC and 682.68 in PAL. Use checked deadlines and a terminal sentinel for
an unreachable successor. Reject public targets outside the live range
before touching the machine. At the terminal cut report time exhaustion,
including if a requested continuation has no live successor. Warm reset
preserves the cut and an older state can resume on its own timeline.
There is no in-session rebase in epoch 1.

Only live Jag tags are valid at Jaguar time, state, pin, observation and
event boundaries. Shared wire decoders append the tag and still reject
unknown values. Each family's local allow-list is independent of decoding.
Audit every existing family's restore/comparison/event paths, including
the Mega CD scalar and pin fields and Drive's separate encoding rules.

### Bus, execution and tie policy revision 1

Use the private phrase-wide arbiter in `top-core::jag::bus`. Each shared
request carries owner, sequence, byte address, kind, width, big-endian
payload with eight lane enables, and progression through physical beats.
The CPU uses the existing `CycleReq`, `Cycle`, `Access` and receipt APIs
with byte or word requests, 68000 strobes and right-justified data. Decode
IACK from cycle kind and FC7 before memory. Grant a sequence once. At the
target's effect apply selected writes or latch read data and termination.
Retain that result through the S4 wait and S6 sample, then retire exactly
once at cycle end. Return bus faults through the CPU bus contract. Keep
the bus occupied until physical release. Preserve ordered longword
halves, the TAS reservation, and pending retry ticks. [Bus] notes 2–8.

Use [ADR-0032]'s `exec::register_masters!` in the identity order
68000 = 0, GPU = 1, DSP = 2, OP = 3, blitter = 4, refresh = 5. Use typed
`DmaChannel` descriptors (`Refresh`, `Dsp`, `Gpu`, `Blitter`, `Op`,
in device service order). One RISC master owns its fetch/data and
normal/elevated channels. Blitter priority changes reuse its master ID.
Fold raw wakeups into `Deadline` and visit all due work against live state.
Use board-owned grant and hold state for the multi-master resource rather
than the two-party `SharedBus` projection. At a free boundary apply
[bus] note 4's dynamic grant order, independent of descriptor order:

1. Fitted external BR/BG/BGACK master (rank reserved, requester absent in this slice)
2. Eligible refresh
3. DSP DMA, then GPU DMA
4. Blitter with BUSHI
5. OP, then normal DSP
6. Boosted 68000
7. Normal GPU, then normal blitter, then normal 68000

Re-read priority controls at each grant. Hold a granted physical transfer
through its programmed beats and release, and retain a CPU TAS reservation
through both halves. Resolve same-master eligible requests in issue order.
OP RELEASE and RISC BUS_HOG yield rules apply between requests. Refresh
wins any free boundary where eligible and closes the affected row(s).
Use the board's documented per-beat row and width costs.

The Exact profile runs the same pipeline and ordering with or without an
observer through an exclusive cut `[from,T)`. Resolve tick t only after
all resource frontiers reach it. Each phase uses effects from earlier phases at t. Local chip phases
use their own legal clocks. Stop/replay, observation and void sinks use the
same guest work; batching can end only before a competing request, visible
effect, input, pin sample, FIFO/serial edge, dot, interrupt or requested cut
that could invalidate it. Record every guest-visible approximation as an
explicit versioned machine policy. Revision 1 is provisional under the
cited unknowns, with no measured-fit, half-line stall debt or fast blit.

| Phase at t | Order and observable |
| --- | --- |
| 1 · Host cut | Close preceding audio coverage through t. Apply due resets, media changes and controller input events in journal order, before any tied guest effect. Fence invalidated CD stream generations and uncommitted reset work. Preserve committed state and retained saves per device. |
| 2 · Sample and advance | Sample CPU/RISC interrupt pins from pre-t history unless reset cancelled the sample. Tom captures due raster and line-buffer samples before tied writes, using the old video registers. At HDB, latch the completed bank for scanout and begin the new OP pass before any same-tick OP buffer write. Evaluate timer expiry from pre-write reload state. Publish a due drive pair/DSA result and Butch FIFO entry before a tied host strobe. Advance due SSI edges using the TX holding word from before tied DSP writes and the received wire state now published. |
| 3 · Effects and release | Commit the granted external beat once and release expired holds. An effect samples its target and latches its own result, including one FIFO pop or read side effect. Apply eligible local retirements and local buffer/RISC writes at their corresponding device phase after due samples. Complete a due blitter slot before a distinct tied register effect where both are legal. Keep ungranted work pending. |
| 4 · Latches and delivery | Retain peripheral deadlines and ownership changes due now. Apply IRQ source events against pre-write enables where the device gates latching. Tied MMIO clear/ack wins over a set of the selected latch, then evaluate new enables, DINT, IPL2 and boost. Acknowledge releases the latched CPU request without clearing INT1 or boost; a still-high DINT alone cannot create a new edge. INT2's effect clears boost even if an assertion also occurs. Pin changes can first be sampled at a later legal edge. |
| 5 · Arbitration | Post due requests, then re-check all eligible contenders after effects, release, IRQ/INT2 and refresh updates. Grant on a legal free bus edge. Retain winner, loser tokens, held address/data and completion times. |

For a same-tick handoff, check the following at `t−1/t/t+1` on the
reference grid by moving a fixture-owned input or ready edge to retain
real CPU/arbiter phase. Use sentinel payloads and compare ordered traces
of request, grant, effect, sample, end and IRQ in uninterrupted, split,
restored, observed, Exact-pass and Play-pass runs of the Exact machine profile.
Include a split at t itself.

| Fixed event and competing edge | t−1 | t | t+1 |
| --- | --- | --- | --- |
| Free bus boundary vs another master's ready edge | Earlier ready request can already hold the bus. | Finish a previous beat, then the live rank wins among eligible pairs; test all master pairs, BUSHI, DMAEN, boost, refresh and TAS. | Later arrival cannot revoke the grant. |
| OP list read vs GPU store | OP reads the new phrase if the GPU write completed. | Both require the same bus. An existing grant wins through release, otherwise OP outranks normal GPU and GPU DMA outranks OP. OP reads committed RAM on its own beat. | Retain the phrase already latched; later writes affect later reads. |
| Blitter slot vs CPU register write | An earlier accepted write follows active/idle register rules before the slot. | Complete a due slot before a distinct legal MMIO effect. A shared physical beat still has one owner. Evaluate the MMIO against the resulting IDLE/collision state. | The earlier slot is immutable; later writes encounter the resulting state. |
| OP stop/GPU IRQ object vs CPU IPL sample or IACK | The CPU can sample an already settled OP-stop IPL assertion. A GPU object targets GPU IRQ3. | A tied CPU sample sees pre-t IPL. IACK releases the CPU request, with source latches and boost separately testable. GPU delivery remains independent. | The later event first affects subsequent eligible sampling. |
| OP line-buffer store vs Tom dot or HDB | A committed write is eligible for the relevant scanout bank. | Latch the raster/bank and sample first. An expired OP pass cannot write into the newly consumed bank. | A later write changes only eligible future samples. |
| DSP TX write vs SSI copy or receive edge | The copy can see the earlier word. | Copy the old TX word and publish the due RX word once. A tied write can change the next copy. | Keep the current frame's shifted word. |
| Butch pair publication vs granted FIFO read | A previously published entry can be popped. | Feed before reading, so an empty FIFO can yield the new word and a full FIFO follows its overflow policy before the pop. Check data and IRQ transitions. | A later feed cannot repair a previous empty read. |
| Reset/eject vs grant effect or drive delivery | The invalidated transfer is cancelled. | Apply reset/eject first and fence stale CD generations. | The earlier committed effect is observable exactly once. |

Apply S-JAG-BUS's initial grant/refresh assumptions under U-2810–U-2813
and U-2817. Use the board's rising-edge Tom DINT latch and CPU IACK
release as the epoch-1 provisional delivery. New qualifying Tom source
events or INT1 enabling a pending source can raise a subsequent request.
CPU and GPU latches remain separate. Use Butch EINT0 for the distinct
FIFO/DSA request (through Jerry DINT to Tom and GPU IRQ1). SSI word-select
requests go to Jerry source 5 and DSP IRQ1 per SMODE. DINT routes all
enabled Jerry sources. Track pin uncertainties through U-2805, U-2850,
U-2853 and U-2862.

### Opt-in Play execution profile

Select **Execution profile** in the advanced Jaguar General settings,
globally or per game. The choice applies when the game is opened, and the
running board detail shows the profile. Exact is the default.
Use `topemu --jaguar … --execution-profile exact|play` for direct desktop
launches or `top-run --jag … --turns` for headless Play runs. Play schedules
instruction budgets and inline device work on 64-system-clock turns
anchored to power-on. Public cuts round up to a turn boundary. The
[Play scheduler](../../crates/top-core/src/jag/play/mod.rs) documents
which timings and arbitration the profile approximates.

The two profiles share the machine and state layouts. Exact keeps
epoch 18 and its existing identity. Its epoch sequence skips 19, which
belongs to the first Play release, and stays below 1000. Play uses
epochs 1000 and above for subsequent releases. Its fingerprint binds
the epoch, schedule version and turn length. File and positional states
require the matching profile. A verified File from the other profile
reports the required profile before applying any state. Play Files
from epoch 19 require the earlier Play build that recorded them. The
desktop keeps Play numbered slots in a profile-specific directory keyed
by media. Exact uses its existing slot paths. The profiles share guest
EEPROM and Memory Track storage.

Timing observation requires Exact. Play refuses breakpoints, access
watches, instruction stepping, execution profiling and timing capture
before changing guest state. Passive register and memory inspection,
disassembly, and a pause at the retained cut remain available.

Rewind, recordings and private peers use the running profile's identity.
A recording carries the machine fingerprint and behaviour epoch of its
profile. Integrity claims require Exact and a qualified firmware and media
combination.

Build `top-run` with `--features jag-play-stats` and add
`--turns --play-fallback-stats` to an unobserved run. The counters cover
the timed work entered from Play.

- Blitter counts commands by first inline refusal. Charged system
  ticks include retired local slots and bus service from grant through
  release. Inline work, arbitration waits and collision pauses are
  excluded.
- OP counts each HDB pass left partly or wholly to the timed engine.
  Causes include an unavailable bus, a device target, a missing HDB
  budget and exhaustion of that budget.
- CPU counts exact-path system edges per master. The 68000 counters
  distinguish bus continuation from the sideload ready-PC path. GPU
  and DSP counters include pipeline drain and guest hardware step.
  One edge can contribute even when no instruction retires. The GPU
  and DSP `edge` rows count Play instruction groups retired alone at a
  system edge, outside a batch: sync points and spans stepped per clock.
- Edges count every device edge of the Play schedule under its first
  cause: the video event, a peripheral deadline, a bus or blitter
  deadline, or a processor that ended its budget early. Every edge runs
  one whole board step.
- Batch stops count each GPU and DSP batch by why it returned to the
  board: its clock limit, code outside quiet memory, the core's own
  control registers, a local device, the shared bus, or an interrupt.

`--blitter-fallback-stats` prints just the blitter counters. The totals
live outside savestates and persist through restore. A restore clears
attribution for an in-flight blit.

### Native video and audio

Use a `u32 PixelCode` under [ADR-0030]. Reserve
`top_bus::av::SourceId::JagTom = 16` as the field source and RGB888 tag.
Reserve `JagTomNative = 17` as a sample-only tag for native 16-bit modes.
Leave tag 15 available for [ADR-0033]'s earlier `PceVce` allocation.
Dispatch on the field source before inspecting any bits. The Jaguar
codec then reads its two allowed sample tags via `source_tag()`. This
supports border/active and mode changes within the same span and field.
Mark `JagTom` as RGB888 for the existing packer. The generic RGB extractor
only handles a valid RGB888 word. Use the Jaguar decoder for the field.
Neither tag belongs to the scheduler's distinct observer namespace.

| Sample under `JagTom` | 31 | 30:24 | 23:18 | 17:16 | 15:0 |
| --- | --- | --- | --- | --- | --- |
| RGB24 or driven RGB border | 0 | 16 | RGB red high six bits | RGB red low two bits | G in 15:8, B in 7:0 |
| CRY16 | 0 | 17 | 0 | 0 | Native C:R:Y word |
| RGB16 | 0 | 17 | 0 | 1 | Native R5:B5:G6 word |
| Mixed (VARMOD) | 0 | 17 | 0 | 2 | Native word including bit 0 (0 CRY, 1 RGB) |
| Raster blank/disabled output | 1 | 16 | 0 | 0 | 0 |

RGB24 maps Tom's G,R,spare,B slot to a payload `0xRRGGBB`. Discard the
spare byte. Mixed RGB has G in 5:1; the presentation baseline uses the
reference's treatment of bit 0 in green pending U-2840. Reserve mode
3 in the 16-bit tag for future format work. VMODE 2 is the external
direct-output mode and is unsupported as display evidence in this slice;
retain its guest register value and mark any field sampling it incomplete.
Reject an invalid tag, nonzero reserved bits or noncanonical blank; a
zero-filled pixel is invalid. Examples include `0x10000000` driven RGB
black, `0x90000000` blank, `0x10040000` driven red with bit 18 set,
and `0x11020001` mixed RGB. Border is the driven RGB case.

Emit the full programmed raster, including driven border and explicit
blanking. Use real horizontal segment starts and PWIDTH periods, the
programmed counters and actual cut/parity. Use `FrameSink`, with empty
select stream and u64 cuts/span timing. A field crossing the width limit
uses VID3 per [ADR-0031]. Otherwise use VID2. Both hash the complete
big-endian words. A short/incomplete arena produces no digest. Audit
presentation, sealed paths and host mappings before adding the new source.
Apply versioned CRY coefficients and RGB expansion after the native tap.
Cropping and host filters affect presentation only. [OP] notes 8–12,
[ADR-0005] §§3, 6.

Jerry emits its exact signed S16 stereo held pair at the frame start and
starts silent. Use the documented right/left wiring in [Jerry] note 17.
External disc receive data stays in the serial path and may be forwarded
by guest code. The canonical conversion integrates the held signal over
each 48 kHz interval anchored at power-on. Divide each signed integral by
the interval length toward zero, then saturate once. With no serial clock,
hold the last pair. Keep the emitted index, held values, open interval,
accumulated area and phase in continuation state. A tied pair change at
the end of an interval affects the next interval. [ADR-0005] §4.

### Session-aware media and machine options

Use the contract in [disc model] and [disc probe] end to end. Add bounded
session/track/index access to `DiscManifest` and `CdMedia`. Use a checked
absolute 75 Hz address with `absolute = signed LBA + 150`. Manifest
sessions/tracks are one-based; DSA session operands are zero-based. Each
session has an exclusive lead-out. The model describes or synthesizes
inter-session gaps and distinguishes stored, virtual and unavailable
extents. Retain INDEX 00 and subcode provenance. The raw view is the
2,352-byte equivalent BIN sector. Undo declared container packing there
and convert from BIN sample pairs to Jaguar order once in the probe or
Butch consumer. Keep PCM independent. No synthetic data substitutes for
recorded bytes as provenance.

CUE `REM SESSION` and CHD `CHSE` specify membership. Require validated
absolute geometry. A catalogue-restored flattened CHD needs a unique
match of the complete ordered track lengths/hashes and verified boundaries.
The catalogue contains layout metadata only. Scan and open share timeline,
canonical fingerprint and the bounded probe on the first track in session
2. Retain every positive candidate in stable order with Jaguar CD after
3DO. Explicit profile selection admits validated audio CDs or an empty
drive and resolves ambiguity. Preserve legacy single-session
`disc-canon-v1`; use a versioned session-aware fingerprint for Jaguar.

| Resolved option | ADR-0005 class and admission |
| --- | --- |
| Guest-selected native CD speeds | Configuration. Guest can select 1×/2× data; CD-DA stays at 44.1 kHz. Stock timing is a claims candidate on a qualified row. |
| Host CD speed override | Machine-altering. Off by default. Options cut may admit a fixed 1× or 2× data-speed override on an explicitly tested row. It changes data delivery only, retaining the guest's DSA mode and the fixed CD-DA rate. Refuse ranked, hardcore and verified claims. |
| Clock scale | Configuration at 1/1; machine-altering at 5/4. Fix at launch and bind resolved clocks. Refuse claims at 5/4. |
| Idle-loop skip | Off by default. Any guest-visible skip is a machine-altering, versioned opt-in with a registered HackId and a conservative wake boundary. Refuse claims. Exact-equivalent batching is part of the execution contract. |
| Dev firmware or dev sideload | Machine-altering. Require explicit development selection and an authored executable classified via [Microwire]. Launch at the developer-ready boundary below. Refuse claims. |
| Pregap and missing regions | Preserve stored data. Normalize only declared virtual gaps. Guest-visible missing physical data remains unavailable as evidence. Refuse boot qualification and claims when required evidence is missing. No optional boot repairs in this ADR. |

Unqualified and dev configurations can use ordinary play, matched private
replay and unranked netplay with the same resolved identity. Claims include
hardcore, ranked and verified evidence under [ADR-0005] §10. Start with an
empty qualification allow-list. Admit exact retail rows only after the
timing, firmware and media gates pass, keeping U-2869 separate from layout
recovery. Report the reason for any refusal. Presentation settings stay
outside machine identity.

The sideload boundary is a 68000 instruction boundary on a firmware row
with a qualified development-ready PC and configured DRAM after the
first MEMCON1 effect. Qualify the PC against the exact console ROM hash.
If the firmware has no ready row, refuse this launch mode. No row is
qualified yet (U-2809), so on a development row the launch must declare the
PC, which is bound with the payload into the identity. Validate the
entire upload plan before execution and recheck the resolved map at the
boundary. Journal the launch, payload identity, load map and entry.
Apply the bytes and BSS atomically at that boundary, then set the 68000
to supervisor mode with SSP `$200000` and PC at the resolved entry.
Preserve the device state produced by firmware. Reset re-arms the event
at the same boundary. This launch mode uses authored development payloads
on an explicitly selected development firmware row. Cartridge and disc
images use the firmware boot paths.

*Amendment (2026-12-23, #2137):* a library launch of an executable, or of a
cartridge image without its boot header, selects a development ROM from the
BIOS folder by hash. Only a ROM with a ready row qualifies, and the sideload
module lists those rows. Without one the launch is refused; it never falls
back to a retail ROM. An image in the cartridge window behind the boot header
is fitted as the cartridge instead of being copied. Its identity has both the
fitted bytes and the upload's own medium, which no real cartridge has.
Claims stay refused.

### Identity, chunks and persistence

Use machine tag `jag`, behaviour epoch 1 and tie revision 1. Bind resolved
profile, region, installed role/class hashes or explicit absence, effective
rates and phases, scheduler/Exact master table fingerprint, policy versions,
seed, normalized cartridge/profile, disc manifest including sessions and
ordered admitted media, port/tap topology and expansion revision, Memory
Track presence/variant/ROM and initial save digests. Session identity binds
the starting configuration. Current input topology, media generation,
position and save bytes are mutable continuations. Reject a mismatched or
unavailable backing before installing any state. Use [ADR-0003] and
[ADR-0013].

Reserve the following chunk tags and numeric paths, zero padded to the
wire width. Version 1 is the initial layout of each chunk. Memory keys
identify separately stamped blocks at the owner path. Add rows as the
corresponding serializers land, with identity goldens in
`crates/top-core/tests/standalone_ids.rs`.

| Chunk / numeric path | Continuation and memory keys |
| --- | --- |
| `JAGB` / `[]` | Board, cut, reset overlay, GPU interlock, event cursors and decode. Memory key 16 for 2 MiB DRAM. |
| `JBUS` / `[1]` | MEMCON, pending requests/tokens, grants and per-beat state, read latches, wait/sample/retire deadlines, TAS/hold, boost, refresh and DRAM rows. |
| `JG68` / `[2]` | 68000 registers, pipeline, interrupt continuation, pending CPU bus sequence and result. |
| `JRIS` / `[3,1]`, `[4,1]` | GPU and DSP instances. Registers/banks, pipeline and delayed branch, scoreboard and unit progress, IRQ/host latches and outstanding transfer. Memory key 1 for local SRAM on each instance. |
| `JTOM` / `[3]` | Raster counters, sampled span/bank and dot phase, PIT, INT1 and IRQ delivery. Memory keys 16–18 for CLUT and the two line buffers. |
| `JOPR` / `[3,2]`, `JBLT` / `[3,3]` | OP cursor, fetch/writeback, captured pass and mid-line scaling. Blitter active command, counters, operands and slot progress. JBLT v2 adds the pending destination Z write. JBLT v3 permits collision stop and resume phases in the same word layout. |
| `JJRY` / `[4]` | Timer and UART state, JINTCTRL/DINT delivery, SSI shift/holding registers, pins, divider, word clock ownership and next edge. Wave backing stays external. |
| `JPRT` / `[5]`, `JCRT` / `[6]` | Port topology, input/row latch, rotary/mouse armed state and queues. Cart/timing selection and Microwire command/write-enable/busy state. Cart EEPROM memory key 16. |
| `JBUT` / `[7]`, `JDRV` / `[7,1]` | CD board selection, Butch command/reply handshake, FIFO and subcode, IRQs, serial route, tray, media generation, staged sector and pending drives/seek deadlines. Drive memory key 16 for staged sector data. |
| `JSKB` / `[6,1]` | Only with a Skunkboard: mode, reset latch, bank, controller address, flash command step, lock and running operation. Version 2 adds the poll of a connected computer, present only when the launch declares one. Version 3 adds deterministic virtual host file store metadata, one open file cursor and the bounded typed-input queue. Memory keys 16 and 17 for its flash, saved as changes against the image, and its controller RAM; key 18 for the virtual host file store when attached. |
| `JGDV` / `[6,2]` | Only with a GameDrive: page banks, write enable, link and handshake lines, packet position, running exchange and the stand-in GDBIOS port. Version 2 adds the secondary GDBIOS argument, virtual card file store metadata, four open file/directory handles and staged path/info/transfer cursors. Memory key 16 for its 16 MiB, saved as changes against the image; key 17 for the virtual card file store when attached. |
| `JNVM` / `[7,2]` | Separate CD EEPROM and optional Memory Track flash command, page/sector staging, busy/poll and pending completion. Memory keys 16 and 17 for CD EEPROM and Memory Track flash. |
| `JAUD` / `[8]` | Resampler, partial interval coverage, held pair, accumulators and next canonical index. |

CD paths exist only for the CD profile. Represent optional fitted storage
explicitly. Files and Positional payloads validate layout, domains, live
cut, invariants, deadline/receipt correspondence and media generation
before swap. Slot captures include all continuations and stamped pages.
No cross-profile loads. Keep emitted A/V prefixes, observer marks and
durable writers in the session. A restore without a matching output prefix
marks the affected field incomplete. Layout and identity changes append
versions/epochs to `schemas/jag.lock` (shared chips to
`schemas/shared.lock`) with the corresponding golden update.

Use distinct durable namespaces. Store cartridge EEPROM per resolved save
profile and normalized cart, CD-unit EEPROM per resolved CD-unit profile,
and Memory Track flash per resolved CD save profile and variant, shared
across its games. Use separately supplied CD EEPROM initialization if
configured. Otherwise use erased cells and retain its seed identity.
Only confirmed execution advances the durable generation. Rewind, run-ahead,
rollback and replay have private working copies. A state restore with
different save bytes or generation detaches to a private copy before
resuming. Reopen or unload cannot overwrite the newer durable image from
a detached writer. [ADR-0016], [Microwire] notes 5–8, [Butch] notes 10–11.

### Cross-spec reconciliation

| Seam | Decision |
| --- | --- |
| Tom system and video clocks | [Board] note 3 supplies the nominal ratio. Tom raster and system work keep independent state on the same Jaguar tick grid. Programmed HP, VP and PWIDTH govern scanout. |
| Jerry DINT, host IPL and CD | The [board] governs IPL and INT2; [Jerry] governs source/pin routing and [Butch] governs its FIFO/DSA source. Separate Butch EINT0 from SSI. |
| CD serial speed and sample ordering | Use the [board]'s 588 pairs per data sector at actual data speed, and [Butch]'s fixed CD-DA rate. [Disc model] owns the equivalent BIN contract; [Butch] and the probe apply Jaguar order. |
| Joystick disable and EEPROM strobes | [Ports] and [Microwire] own guest-visible readback and EEPROM semantics. Jerry supplies chip selects and no audio mute. |
| Native dots, blanking and evidence | This ADR and [ADR-0030]/[ADR-0031] govern the A/V ABI. [OP] governs the raw buffer and its native sampling. |
| Cart aperture and dynamic priority | [Board] owns the full ROM1 select on bare `cart`. [Microwire] owns the stricter unbanked image admission bound. [Bus] owns safe grant boundaries, and [RISC] retains the documented internal silicon errata. |

### Contracts for the implementation cuts

| Issue | Contract |
| --- | --- |
| [#580] Time | Register `Jag = 15`, `JagTimebase` and strict tag admission using the clock table. Recheck the reservation at merge. Test unknown and known-but-foreign pin, cut, observation and event tags for every family. |
| [#584] A/V | Register `JagTom` and `JagTomNative`, implement the above codec, and audit bit-18 consumers. Preserve existing source hashes and cover all native Jaguar modes, tagged black/blank and wide spans. |
| [#587] Core | Install profiles, immutable firmware set, bus/grant phases, timed CPU and GPU reset interlock. Reserve master IDs, use the chunk paths, and exercise reset, latching, races and atomic restore with authored fixtures. |
| [#600] Video | Own raster, CLUT, PIT and double buffers in Tom. Emit full-raster spans with the codec and test programmed timing and mode boundaries by direct line-buffer writes. |
| [#607] OP | Use timed phrase effects and video pass/bank boundaries. Keep a resumable cursor, including IRQ-object suspension, and end a pass at a finite raster deadline. |
| [#619] Blitter | Use the single resumable slot schedule and private phrase arbiter. Record edges for partial-lane effects and mid-command writes, including Exact/Play restore parity. |
| [#635] Jerry | Own DSP integration, resolved wave role, serial and interrupt latches, source/edge routing and canonical resampler continuation. Cover a mid-word split, full-frame restart, channel wiring and audio at tied effects. |
| [#658] Disc | Implement the normalized session timeline, raw/PCM separation, layout proof, bounded marker and shared scan/open fingerprint. Test preserved legacy results and ambiguous candidate resolution. |
| [#662] Butch | Implement mechanism on the Jaguar grid, generation fence, 1×/2× data cadence, native CD-DA, session TOC and Butch/SSI routes. Restore in the middle of commands and serial frames. |

## Consequences

The clock grid supports exact comparisons across every scheduled source
using scalar ticks. The NTSC run horizon is finite and a long capture can
take VID3. The provisional silicon rules remain tracked in the merged
unknown entries. Timing changes that alter guest-visible results require
a policy/identity review. Qualification remains tied to exact firmware
and media paths, including the selected Battle Morph and Myst pressings.
These gates apply when their implementation cuts land.

[M-JAG #523]: https://github.com/Tower-of-Power/topemu/issues/523
[architecture #575]: https://github.com/Tower-of-Power/topemu/issues/575
[board]: ../../crates/top-core/src/jag/mod.rs
[bus]: ../../crates/top-core/src/jag/bus.rs
[RISC]: ../../crates/top-jrisc/src/lib.rs
[Tom]: ../../crates/top-tom/src/lib.rs
[OP]: ../../crates/top-tom/src/op.rs
[blitter]: ../../crates/top-tom/src/blitter.rs
[Jerry]: ../../crates/top-jerry/src/lib.rs
[Butch]: ../../crates/top-butch/src/lib.rs
[Microwire]: ../../crates/top-cart/src/microwire.rs
[ports]: ../../crates/top-core/src/jag/ports.rs
[disc model]: ../../crates/top-content/src/disc/model.rs
[disc probe]: ../../crates/top-content/src/disc/family.rs
[firmware hash sources]: https://github.com/libretro/virtualjaguar-libretro/issues/469
[CD and wave hashes]: https://data.spludlow.co.uk/mame/machine/jaguarcd
[clean-room policy]: ../process/CLEAN-ROOM.md
[ADR-0003]: 0003-state-model.md
[ADR-0005]: 0005-presentation-enhancement-integrity.md
[ADR-0013]: 0013-debugger-stop-and-replay.md
[ADR-0016]: 0016-neo-geo-cd-family.md
[ADR-0030]: 0030-pixelcode-and-source-id.md
[ADR-0031]: 0031-wide-timebase-and-video-spans.md
[ADR-0032]: 0032-multi-master-dma-arbitration.md
[ADR-0033]: 0033-pc-engine-family.md
[ADR-0034]: 0034-gba-family.md
[#580]: https://github.com/Tower-of-Power/topemu/issues/580
[#584]: https://github.com/Tower-of-Power/topemu/issues/584
[#587]: https://github.com/Tower-of-Power/topemu/issues/587
[#600]: https://github.com/Tower-of-Power/topemu/issues/600
[#607]: https://github.com/Tower-of-Power/topemu/issues/607
[#619]: https://github.com/Tower-of-Power/topemu/issues/619
[#635]: https://github.com/Tower-of-Power/topemu/issues/635
[#658]: https://github.com/Tower-of-Power/topemu/issues/658
[#662]: https://github.com/Tower-of-Power/topemu/issues/662
