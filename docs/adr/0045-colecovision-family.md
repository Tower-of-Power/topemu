<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0045 — ColecoVision family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan and research note](../research/coleco/plan.md), the board specification in `crates/top-coleco/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0039](0039-atari-8-bit-family.md), [ADR-0041](0041-pluggable-connections-mega-drive.md), epic #2814

## Context

The ColecoVision has a Z80A, a TMS9928A (60 Hz) or TMS9929A (50 Hz), an
SN76489AN, 1 KiB of RAM and a required 8 KiB firmware ROM. TopEmu already has
all of these chips. Two crates hold the board: `top-coleco` (units and decode)
and the bus half of `top-machine-coleco`, which answers memory and port cycles
but has no processor loop, no kernel composition and no saved state.

The kernel side needs an identity that cannot change once a state file exists:
a machine tag, a lock file, a time domain and instance paths. It also needs a
rule for the two board waits. Without that rule, a sample player that writes
the sound chip in a loop runs too fast, because each write should hold the
processor for about 32 clocks (U-4001).

The SG-1000 in `top-sms` has the same three chips. The boards differ in
address map, interrupt wiring (video to NMI here, to INT there), controllers,
waits and firmware.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-coleco` | family | Kernel-free board units: decode, RAM and firmware socket, controller mode latch, port devices, cartridge boards, Super Game Module, clock constants, board profile. |
| `top-machine-coleco` | machine | The assembly: chip instances, wiring, wait states, scheduling, resource table, state adapters, launch. It uses the public kernel API. |
| `top-z80`, `top-vdp`, `top-psg`, `top-ay` | chip | Used unchanged. |

There is no new chip crate. The family is not a profile of the Sega 8-bit
family: it shares chips with it, not a board. The `top-systems` facade
re-exports the assembly as `coleco` when the machine runs.

### 2. Time

Use `DomainId::Md` at 161,079,525 ticks per second, as the SG-1000 and the
XEGS do. No new domain is added.

| Interval | Ticks |
| --- | ---: |
| Video input clock | 15 |
| Dot | 30 |
| Z80A clock, SN76489AN input clock | 45 |
| AY-3-8910 input clock (Super Game Module, U-4002) | 90 |
| Line (342 dots, 228 processor clocks) | 10,260 |
| Field, 60 Hz (262 lines) | 2,688,120 |
| Field, 50 Hz (313 lines) | 3,211,380 |

The 50 Hz console uses the same grid. Its processor clock source is U-4000.
A time tagged `Md` belongs to the machine that made it. Moving it to another
machine needs the normal time conversion.

### 3. Identity

1. The machine tag is `CLCO`.
2. The lock file is `schemas/coleco.lock`. The first saved layout creates it,
   and its rows are append-only.
3. Chunk tags start with `CL`.
4. The behaviour epoch starts at 1.
5. Instance paths use the numbered form of the Atari 7800 and XEGS. The board
   is the root, `[0, 0, 0, 0]`. Each unit has a first number, and a unit
   plugged into another extends its host's path.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: RAM, mode latch, interrupt one-shots, bus transaction |
| `[1, 0, 0, 0]` | Z80A |
| `[2, 0, 0, 0]` | Video chip and its RAM |
| `[3, 0, 0, 0]` | SN76489AN |
| `[4, 0, 0, 0]` | Cartridge slot; the cartridge's own chips are `[4, n, 0, 0]` |
| `[5, 0, 0, 0]` | Expansion connector; the Super Game Module is `[5, 1, 0, 0]` and its AY is `[5, 1, 1, 0]` |
| `[6, 0, 0, 0]` | Controller connectors; the units are `[6, 1, 0, 0]` and `[6, 2, 0, 0]` |
| `[7, 0, 0, 0]` | Audio path |

The skeleton's provisional paths in `machine.rs` move to this table before the
first state is saved.

### 4. Wait states

The board charges its waits through the bus grant. A board already returns the
grant, sample, effect and end edges of every Z80 machine cycle, so `top-z80`
and the kernel do not change and other boards pay nothing.

1. Every opcode fetch (`CycleKind::Fetch`) takes five clocks instead of four.
   The extra clock comes before the data and interrupt samples. A prefix byte
   is an opcode fetch and also pays. The displacement and last byte of a
   `DD CB` or `FD CB` instruction are ordinary reads and do not
   (`consensus` for the wait).
2. A sound chip write takes 32 more clocks (two references charge it and a
   third charges 48, U-4001). The byte reaches the chip at the normal effect edge and
   the hold follows it. The position of the effect inside the hold is a
   project choice, recorded in U-4001.
3. An interrupt acknowledge keeps its normal length until U-4001 says whether
   the wait logic acts on it.
4. `Z80Config::private_ram_halt` stays `false`. HALT then runs as real opcode
   fetches and pays the wait. The closed form behind that option assumes
   four-clock fetches and would be wrong here.

### 5. What the first machine (M1) composes

- the Z80A, the video chip with its interrupt on NMI, the SN76489AN, RAM and
  the firmware socket
- a standard, MegaCart or Activision cartridge without its EEPROM
- the port devices of `top-coleco`, with the encoder pulses on INT
- one Exact profile, stepped by processor machine cycle; the video chip runs to
  each access and interrupt sample, the sound chip to each write
- power on, run, stop, save and restore

The firmware is supplied by the user and identified by hash. A launch without
it is refused. Until an image is available, M1 is checked with a synthetic
program written for this project and placed in the firmware socket by the
test.

### 6. Out of scope

- a high-level replacement for firmware calls
- a Play profile, unless the speed census asks for one
- the ADAM computer and the clone consoles
- Expansion Module #1, the Roller Controller, the Activision EEPROM and the
  Super Game Module's mixed sound. Each is a later ticket of the plan and needs
  its own decision where it touches shared crates.

## Consequences

- The machine reuses four chip crates without a change to any of them.
- Savestate identity: a new tag, a new lock file and new chunk tags. No
  existing family's identity changes.
- Determinism: none. The board has no source outside the tick grid.
- Speed: the waits are constants added to a cycle length. The cost of the
  machine is **UNVERIFIED**.
- A `Time` tagged `Md` does not say which family made it. ADR-0039 accepted the
  same cost.

## Alternatives considered

- **A ColecoVision profile inside `top-sms`.** It would put two makers' boards
  behind one enum to save a small assembly.
- **A new time domain.** The rate is the same as the existing one, and a new
  domain changes a kernel enum for no gain.
- **A wait field in `Z80Config`.** The core would need a second source of cycle
  length beside the bus grant, and seven families share it.
- **Ignoring the waits.** Software would run more instructions per field than on
  hardware, and sample playback would run fast.

## Acceptance tests

- An opcode fetch takes five clocks, a prefixed instruction pays per prefix,
  and HALT pays on each dummy fetch.
- A sound chip write holds the next fetch for 32 extra clocks.
- A synthetic program receives the video NMI once per field, and a status read
  releases it.
- Save, restore and run gives the same state as an uninterrupted run, with the
  cut inside a held sound write, inside an opcode fetch, and between the two
  prefix fetches of a `DD CB` instruction.
- The rows of `schemas/coleco.lock` match the layouts in the code.

## Unverified and open questions

- The kernel side is not written, so nothing in §§3–5 has been built or run.
- No firmware image has been run on this board.
- Hardware questions: [U-4000](../unknowns/U-4000-coleco-pal-cpu-clock.md), [U-4001](../unknowns/U-4001-coleco-wait-states.md), [U-4002](../unknowns/U-4002-coleco-sgm-ay-clock-and-mix.md), [U-4008](../unknowns/U-4008-coleco-undriven-ports-and-mode-latch.md) and [U-4009](../unknowns/U-4009-coleco-encoder-interrupt.md).
