<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0050 — Intellivision family

- Status: Accepted, 2026-12-24. See the scope notes of [2026-12-30](#scope-note-2026-12-30) and [2026-12-27](#scope-note-2026-12-27).
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/intv/plan.md) (decisions D1 to D14), [hardware research](../research/intv/hardware.md), the specifications in `crates/top-cp1610/src/lib.rs`, `crates/top-stic/src/lib.rs` and `crates/top-intv/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0041](0041-pluggable-connections-mega-drive.md), [ADR-0045](0045-colecovision-family.md), [ADR-0048](0048-odyssey2-family.md), epic #2861

## Scope note, 2026-12-30

Ticket I4 adds this project's own boot stub and graphics ROM, in
[`top-intv::open_firmware`](../../crates/top-intv/src/open_firmware.rs). They
start homebrew that does not call the Executive. §6 is amended as follows:

- The stock Executive and graphics ROM are still the firmware of every launch
  that finds both, unless the player selects the open ones (below). If one is
  missing, the open images stand in, but only for a cartridge that has boot ROM
  or code after its title and no direct jump or call into the stock ROMs:
  `$1000-$1FFF` other than the reset at `$1000` and the interrupt return at
  `$1014`, `$3000-$37FF`, and on an Intellivision II `$0400-$04FF`. The
  check reads the cartridge and knows no titles. Any other cartridge is refused
  with the names of the missing images, as before.
- A stock graphics ROM stays in use next to the open boot stub. A stock
  Executive is not used without its graphics ROM, because that ROM also holds
  Executive code.
- With `intv_firmware` at `auto`, a file that the player chose for a slot and
  that is not its image is still an error, and the open images do not stand in
  if the BIOS folder is there but cannot be read.
- The option `intv_firmware` with the value `open` selects the open images for
  any cartridge, also when the stock ones are present. The console's slots are
  then not read, so a wrong file in one is not an error.
- With either value the Intellivoice needs its speech ROM, and the ECS the stock
  set.

[ADR-0005](0005-presentation-enhancement-integrity.md) §8.2 applies. A session
with an open image reports `intv_firmware` = `open` as machine-altering, so
Hardcore, Ranked and Verify refuse it. The board status, the diagnostic log and
the headless output say so. The images are in the ordinary sockets, and the launch
identity already holds the hash of each socket (§3), so no chunk, schema or
existing identity changes. A state loads only on the images it was saved on.

This is not the high-level Executive that §7 leaves out. The stub is a CP1610
program that the processor fetches like any other, and it has none of the
routines that games of the original era call.

## Scope note, 2026-12-27

Ticket I3 (PAL profile, §2) now runs. Following §2's rule to reuse an existing
domain whose rate is a whole multiple of 4 MHz, PAL consoles use the existing
16 MHz `DomainId::Lynx` grid (`IntvTimebase::PAL`, `4 × 4,000,000` Hz): 4 ticks
per 4 MHz crystal period (one STIC pixel), 8 per 2 MHz AY-3-8914 clock, 16 per
1 MHz CP1610 machine cycle, 1,024 per 64-cycle scan line, and 319,488 per
312-line frame (50.0801 Hz). Intellivoice 10 kHz samples fall every 1,600 ticks
(100 machine cycles). The existing `VideoStandard` bit in the saved state
geometry plus the per-standard cycle period and domain tag separate NTSC and PAL
identities cleanly; no NTSC domain, chunk schema, or existing launch identity
changed. [U-4305](../unknowns/U-4305-intv-pal-secam-timing-and-palette.md) and
[U-4318](../unknowns/U-4318-intv-pal-stic-windows-busrq-and-audio.md) stay open.

## Context

The Intellivision has a CP1610 processor, a STIC video chip (AY-3-8900), an
AY-3-8914 sound chip, two small RAMs, 512 bytes of graphics RAM and two
required firmware images. One crystal clocks all of it. The chips and the board
are in the workspace, and `top-machine-intv` joins them without the kernel: no
composition, no saved state, no output.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths.

It also needs a rule for the order of processor and video chip. The STIC stops
the processor 13 or 14 times a frame to copy the background table. It gets the
bus only after an instruction that allows it, and a late grant changes the
picture. The processor can write video registers only in a window of the frame.

The processor core runs whole instructions today. The kernel must know the tick
of a cut before it runs the machine, and the end of an instruction is not known
in advance.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-cp1610` | chip | The processor, advanced one machine cycle at a time, with its bus phases, request sampling and bus release. |
| `top-stic` | chip | Video registers, access windows, frame sequence, row buffer, picture and collisions. |
| `top-ay` | chip | The AY-3-8914 variant of the shared sound chip. |
| `top-cart` | chip-side library | Cartridge map description and file readers. |
| `top-intv` | family | Kernel-free board units: address decode, RAMs, controllers, models, firmware identities. |
| `top-machine-intv` | machine | The assembly: chip instances, wiring, scheduling, state adapters, launch. It uses the public kernel API. |

`top-sp0256` joins with the Intellivoice in a later milestone. The
`top-systems` facade re-exports the assembly as `intv` when the machine runs.

### 2. Time

Use `DomainId::Md` at 161,079,525 ticks per second, which is 45 × 3,579,545.
No domain is added.

The nominal crystal is 39,375,000 / 11 Hz, or 3,579,545.45 Hz. The family runs it
at the grid value of 3,579,545 Hz, as the Mega Drive, the SG-1000 and the
ColecoVision (ADR-0045) do. The grid value is 0.127 parts per million low, far
inside the tolerance of a crystal. This is the adjusted nominal rate that the
ruling on #3063 allows up to 2 parts per million. The frame rate is
3,579,545 / 59,736 = 59.9227 Hz.

| Interval | Ticks |
| --- | ---: |
| Crystal period, one STIC pixel | 45 |
| Sound chip input clock | 90 |
| Machine cycle | 180 |
| Line (57 machine cycles) | 10,260 |
| Frame (262 lines, 14,934 machine cycles) | 2,688,120 |

**PAL and SECAM are a later step** (plan ticket I3). `BoardProfile` refuses
them until then. Their 4 MHz crystal is not on this grid, and it is not rounded
to it. The proposed model is one new domain at 180,000,000 ticks per second.
The crystal period is then 45 ticks again, and every constant in ticks keeps
its value. A console has one crystal for all its chips, so no second oscillator
has to be compared with it. Ticket I3 first looks for an existing domain whose
rate is a whole multiple of 4 MHz and uses it if there is one. Otherwise the
architecture guardian assigns the number when I3 opens.
The frame structure of these consoles is U-4305.

The Intellivoice has its own 3.12 MHz crystal. Its edges go on the console's
grid with a saved rational remainder, as The Voice does in ADR-0048.

### 3. Identity

1. The machine tag is `INTV`.
2. The lock file is `schemas/intv.lock`. The first saved layout creates it, and
   its rows are append-only. It holds the rows of the CP1610 and the STIC,
   which no other family uses. The AY variant and the SP0256 are shared parts:
   their rows go in `schemas/shared.lock`.
3. Chunk tags in `schemas/intv.lock` start with `IV`.
4. The behaviour epoch starts at 1.
5. Append one video source to `SourceId` in `crates/top-bus/src/av.rs`, for the
   STIC. Its value is the next free one when that pull request merges.
6. Instance paths:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: scratch and system RAM, graphics RAM, address latch |
| `[1, 0, 0, 0]` | CP1610 |
| `[2, 0, 0, 0]` | STIC |
| `[3, 0, 0, 0]` | AY-3-8914 |
| `[4, 0, 0, 0]` | Cartridge |
| `[5, 0, 0, 0]` | ECS; its sound chip is `[5, 1, 0, 0]` |
| `[6, 0, 0, 0]` | Intellivoice; its speech processor is `[6, 1, 0, 0]` |
| `[7, 0, 0, 0]` | Hand controllers; the units are `[7, 1, 0, 0]` and `[7, 2, 0, 0]` |
| `[8, 0, 0, 0]` | Audio path |

The ECS, the Intellivoice and the cartridge form a chain in one slot. Each kind
can be there once, so the path names the kind and not the position. A
cartridge keeps its path when an Intellivoice is added.

The order of the ECS and the Intellivoice in the chain changes no behaviour, so
it is not saved. They answer different addresses: the Intellivoice only `$0080`
and `$0081`, the ECS its sound chip at `$00F0` to `$00FF`, its RAM at `$4000` to
`$47FF` and its three ROM pages. The Intellivoice passes every other address on.
Only the ECS and the cartridge can answer the same address. The page latch of
the ECS decides which one does, and the cartridge is always the last in the
chain. This is what the MAME slot devices and the SDK-1600 notes describe
(`consensus`). Tickets H2 and H3 check it again before they compose the units.

Firmware and cartridge ROM are launch media. A state names them by hash and
does not contain them.

### 4. Order inside a machine cycle

The processor drives the board, one machine cycle per step. A machine cycle
starts at tick T and ends at T + 180. Everything that happens in it takes
effect at T, in the order below. One function of `top-machine-intv` runs a
machine cycle and holds this order, so a later measurement changes that function
and the behaviour epoch.

1. **STIC event.** The frame position moves to T, and the event of that
   position happens: frame start and interrupt request, end of a window, start
   or end of a bus request, copy of a table row.
2. **Request sample.** Only at an instruction boundary. The processor sees the
   levels that step 1 left.
3. **Bus phase.** The processor issues one phase, and the board answers with
   the window of step 1. A read returns its value. A write changes memory or a
   register.

The sound chip runs to T before a write of step 3 reaches it. Host input
admitted at a cut T is in place before step 1.

The processor samples its request inputs in the first quarter of a cycle, before
any data moves (`official`, CP-1600 manual §2.2 C.5 and C.6). That puts step 2
before step 3. No source gives the positions of the STIC in units smaller than
a cycle, so the place of step 1 is a choice (U-4300).

**Requests.** At a boundary the processor honours the bus request first, then the
non-maskable interrupt, then the maskable one (`official`, §2.1 and §2.2 C.6).
It honours them only if the last instruction allows it (`top-cp1610` note 3).
The board does not use the non-maskable input.

**Bus request.** Let the STIC raise its request at R and drop it at E.

- The processor grants at the first boundary G, R ≤ G < E, that allows it. From
  G it issues no phase. The board sees `NACT`, and only the STIC moves.
- If G is at most 68 machine cycles after R, the grant counts and the row
  position advances. A later grant stops the processor but the row repeats. If
  no boundary allows a grant before E, the processor is not stopped.
- At E the processor sees the request gone. It issues two idle cycles, which
  the manual draws between the end of a request and the next address cycle
  (`official`, §2.3). The next request sample is at E + 360 ticks, and an
  interrupt can be taken there.

The count is one named constant of the bus-release sequence in `top-cp1610`. A
change of it raises the behaviour epoch.

**Why the two cycles are added.** The question is whether the published lengths
already contain them:

| Source | Reading |
| --- | --- |
| CP-1600 manual, §2.3 | Two idle cycles between the end of the request and the next address cycle. |
| SDK-1600 technical notes | Give the cycles at which `BUSRQ` is asserted and de-asserted, 110 cycles apart for a table row. The length is that of the request signal. |
| jzIntv (reference, plan D2), releases 1.0 beta 3 and 2020-07-12 | The constant is defined as how long the STIC holds `BUSRQ`: 108, later 110. The processor goes on in the cycle the request ends. No idle cycle is added. |
| MAME | Takes 110 cycles a row off the processor's budget at the start of the frame. It has no grant and adds nothing. |

The published lengths are lengths of the request signal, so the manual governs
what the processor does after it. Neither emulator adds the cycles. One doubt
stays: the SDK-1600 author measured with a program, and a program sees the
processor stop and not the signal. The measured loss is about 1,362 cycles a frame
with a vertical delay and 1,416 without. That is a total, and it depends on how
long each grant waited, so it does not settle the question. The test that would
is in U-4300.

**Interrupt.** The request rises at frame start. The STIC drops it in the
`INTAK` cycle, which tells the devices that the processor has accepted the
interrupt (`official`, §2.2 C.6). The registers are reachable from the next
cycle. The board now does this in the `IAB` cycle, five cycles later. A program
can see the difference only if its stack pointer aims at the video chip. The
board supplies the interrupt address in `IAB`.

The manual is General Instrument, *CP-1600 Microprocessor Users Manual*, May
1975, the first reference of `top-cp1610`. It describes the CP-1600. That the
CP1610 has the same sequences is an assumption (U-4310).

**Power-on and reset.** The reset sequence of five cycles is run by the machine
like any other, starting at tick zero on power-on. Reset changes neither
memory nor the frame position.

### 5. Cuts

A cut is the start of a machine cycle, before step 1. The machine rounds a host
target up to the next multiple of 180 ticks.

`top-cp1610` therefore becomes resumable. Its state gains the decoded
instruction, the step inside it and the operand taken so far, and also covers
the bus release, the two idle cycles, interrupt entry and reset. One call runs
one machine cycle. The order of phases does not change, so the existing phase
and vector tests stay valid.

### 6. What the first machine (M1) composes

- the NTSC models of `top-intv::profile`: Master Component, Sears and
  Intellivision II
- CP1610, STIC, AY-3-8914, the RAMs and both hand controllers
- every cartridge form that `top-cart::intv` reads, except the ones it refuses
- one Exact profile
- power on, run, reset, stop, save and restore

The user supplies the firmware, identified by hash: the 4096-word Executive and
the 2 KiB graphics ROM. A launch without either is refused. The published
hashes were not checked against an image (U-4304). Until images are
available, M1 is checked with programs and graphics data written for this
project.

Picture and sound output is the next step of the same milestone. The STIC emits
one source at its native size with its border. The machine draws a row when its
words are copied (plan D5).

### 7. Out of scope

- PAL and SECAM (§2)
- the Intellivoice, the ECS and its keyboards, and the JLP board. Each is a
  later ticket of the plan.
- a high-level replacement for the Executive
- a Play profile, unless the speed census asks for one

## Consequences

- No existing family's identity changes. The kernel gains one `SourceId` value
  and nothing else.
- `Cpu::step` and `Board::grant_bus` are replaced by a per-cycle call. Only
  `top-machine-intv` uses them.
- Each granted bus request costs the processor two more cycles than today and
  than in either emulator. That is 26 or 28 of the 14,934 cycles of a frame, or
  0.19 %.
- Determinism: none. The board has no source outside the tick grid.
- Speed: 0.9 million processor cycles a second and one row drawing per 912
  cycles. The cost of the machine is **UNVERIFIED**.

## Alternatives considered

- **A cut at an instruction boundary.** The kernel needs the tick before the
  run, and the machine cannot give it.
- **Letting an instruction run past the cut.** The state would hold a board up
  to 11 cycles ahead of its own time stamp. Host input at the cut would then
  arrive after accesses that carry a later tick.
- **A new time domain for NTSC.** The rate is the same as the existing one, and
  a new domain changes a kernel enum for no gain.
- **One grid for the NTSC and PAL crystals.** A console has one of the two, so
  nothing ever compares them.
- **Leaving out the two idle cycles until they are measured.** The manual is the
  only official source on the processor's side of the request, and the published
  lengths describe the other side.

## Acceptance tests

- Every phase sequence of the CP1610 is the same as before, and an instruction
  cut after any of its cycles continues as if it had not been cut.
- A bus request at a boundary that allows it is granted at that tick. One raised
  during a run of instructions that do not allow it is granted after the run.
- A grant at 68 cycles advances the table row, and a grant at 69 repeats it.
- After a request ends, the next address cycle comes after the idle cycles of the
  constant in `top-cp1610`, now two.
- A synthetic program gets one interrupt per frame, 2,688,120 ticks apart. It
  reaches the video registers after the acknowledge and not after the window
  closes.
- After a frame with a picture, the first register read of the handler returns
  the register. With the bus phases driven by the test, a read in the cycle right
  after `INTAK` returns the register, and a read one cycle before `INTAK` does
  not.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut inside a direct read, between `SDBD` and its instruction, inside a bus
  release, in the two idle cycles, inside an interrupt entry and inside the
  reset sequence.
- The rows of `schemas/intv.lock` match the layouts in the code.

## Unverified and open questions

- The kernel side is not written, so nothing in §§3–6 has been built or run.
- No firmware image and no cartridge has been run on this board.
- Hardware questions: [U-4300](../unknowns/U-4300-intv-stic-frame-sequence-cycle-counts.md), [U-4304](../unknowns/U-4304-intv-firmware-image-identities.md), [U-4305](../unknowns/U-4305-intv-pal-secam-timing-and-palette.md), [U-4309](../unknowns/U-4309-intv-power-on-memory-state.md) and [U-4310](../unknowns/U-4310-intv-cp1610-interrupt-request-and-entry.md).
