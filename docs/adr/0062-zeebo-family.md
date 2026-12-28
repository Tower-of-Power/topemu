<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0062 — Zeebo family

- Status: Accepted, except the parts marked **Open: Q-A**. [ADR-0094](0094-zeebo-and-ngage-identity-allocation.md) amends §§3–4.
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation. The parts marked **Open: Q-A** wait for the owner
- Inputs: [plan](../research/zeebo/plan.md) (decisions D1 to D16), [research note](../research/zeebo/README.md), the specifications in `crates/top-zeebo`, `crates/top-brew`, `crates/top-gles1` and `crates/top-arm/src/v6`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0053](0053-playstation-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), [ADR-0066](0066-content-identity-and-media-list.md), the ruling on second clocks in #3063, #3112, #3230, #3417, epic #2817

## Context

The Zeebo is a phone chipset in a console box: an ARM11 processor at a nominal
528 MHz, a graphics core, two DSPs, flash memory, USB gamepads and composite
video. It runs a closed operating environment, BREW. A game is native ARM code
that reaches every service, OpenGL ES included, through tables of function
pointers.

Nothing below those tables is publicly documented, and no open emulator exists.
Plan decision D1 therefore puts the boundary at the tables. The machine runs the
game's ARM code and re-implements what is behind them.

No other family on `main` works like this. The usual family record has one kind
of behaviour, that of the hardware. Here most of it is a model that this project
writes and will correct, and its state is on the host side.

*Failing scenario.* A game asks for a file, and the call takes 3 ms. The player
saves a state after 1 ms. If the call is a host function with its progress in
host variables, the state cannot hold it. If a later release changes how timers
are ordered, the same state silently continues differently.

**Q-A** is an open question to the owner: what the licence interface answers and
what the project does with signature files (D16, [U-5412](../unknowns/U-5412-zeebo-signature-and-licence.md)).
It decides whether a title of a user can be imported and started. The first
machine (§8) does not wait for it: it runs an applet written for this project and
touches neither. The answer changes only the parts marked **Open: Q-A**.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-arm` | chip | The processor. The architecture levels ARMv5TE and ARMv6 are in its module `v6` (#3408, ADR-0072). |
| `top-gles1` | chip | OpenGL ES 1.x and EGL: state, software renderer, surfaces. It knows no operating environment. |
| `top-ima-adpcm`, `top-mpeg1-audio`, `top-smf` | library | Audio formats. |
| `top-zeebo` | family | The hardware as a profile: inventory, clocks, field grid, display, gamepad. |
| `top-brew` | os | The operating environment: loader, objects, gates, event loop, timers, heap, files, media. |
| `top-machine-zeebo` | machine | The assembly. Not started. |

1. `top-zeebo` never names the operating environment, and `top-brew` never names
   the console.
2. `top-machine-zeebo` is the only crate that names both. It checks the limits of
   one against the other, such as the heap against the main RAM, and maps pad
   controls to key events.
3. `top-brew` names foundation and library crates only. What it needs from the
   machine (guest memory, graphics, display, sound, storage, pad) is a set of
   traits that it defines and the machine implements.
4. `top-brew` declares the layer `os`, which the lint knows since #3112. Only a
   machine can name an `os` crate.

### 2. What is hardware and what is re-implemented

| Part | Kind | Truth |
| --- | --- | --- |
| ARM instructions | emulated | ARM's architecture manual |
| Instruction time | model | cost table (§3) |
| OpenGL ES and EGL | emulated to a specification | Khronos specifications. What they leave open is a numbered rule ([U-5431](../unknowns/U-5431-zeebo-adreno-rasterisation-rules.md)) |
| Display and field grid | model | [U-5430](../unknowns/U-5430-zeebo-frame-post-and-pacing.md) |
| Gamepad | emulated part | the developer guide; its report format is not known |
| Interfaces, event loop, timers, heap, files | re-implemented | public BREW documentation, and numbered models |
| Specified audio formats | emulated to a specification | each format's document |
| Mixer, synthesiser, sample rate conversion | re-implemented | [U-5440](../unknowns/U-5440-zeebo-audio-synthesis-and-mixing.md) |
| Fonts and instrument sounds | substituted | free replacements, listed by hash |
| Home screen, store, network | absent | calls to the network report no service |
| Licence interface, signature files | **Open: Q-A** | |

No firmware image is used or asked for. That is the normal state of this machine,
not a fallback, so there is no setting to choose the original. How the
interface labels a re-implemented system and its substitutions is #3417.

### 3. Time

**Amendment, 2026-12-28 (ADR-0094).** Use `DomainId::Zeebo = 30`.
Arcade shipped with 28. The rate below and the display assignment of §4
are unchanged.

Append `DomainId::Zeebo = 28`. Its rate is **528,000,000 ticks per second**, for
both regions.

One tick is one unit of the cost model, at the nominal processor clock. It is not
a measured bus clock: no timing of the ARM11's caches or bus is emulated.

| Edge or interval | Rate | Ticks |
| --- | ---: | ---: |
| Cost unit | 528 MHz | 1 |
| Millisecond of the clocks a game reads | 1,000 Hz | 528,000 |
| Field | 60000/1001 Hz | 8,808,800 |
| Output sample | 48 kHz | 11,000 |

**No existing domain fits.** None of the rates in `top-time` is a multiple of
528,000,000.

**Costs.** Each instruction class and each interface call has a cost of at least
one tick, from a table in `top-brew` for calls and in the machine for
instructions. The table has a version. It starts from ARM's documented cycle
counts and changes only with measurements on a console (plan D5).

**44.1 kHz sound.** One sample would last 11,972.79 ticks, so it is not on the
grid. It needs no edge there. In this machine 44,100 Hz is a property of a file,
not an oscillator, and nothing a game sees happens at one of its samples. The
re-implemented mixer in `top-brew` converts every source to 48 kHz, outside the
time domain. Each player saves its place as a whole number of 1/48,000ths of a
source sample and adds the source rate at each output sample. The sum is exact,
so nothing drifts, and any other source rate works the same way. A callback at
the end of a sound falls on an output sample. The conversion filter is a model
under U-5440.

**Horizon.** The kernel's `Time::edge` is a `u64`, so the count is unsigned and
ends after about 1,107 years. The rule for the last edge is that of ADR-0053 §2.

### 4. Identity

1. The machine tag is `ZEBO`.
2. The lock file is `schemas/zeebo.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags start with `ZB`. That includes the chunks of `top-brew`. Two chunks
   are standalone, with their rows in `schemas/shared.lock`: the processor's, and
   `GLS1` for `top-gles1`, which other systems can use.
4. The behaviour epoch starts at 1. The identity also carries timebase revision 1
   (§3) and tie revision 1 (§5).
5. The identity carries four values that a hardware family does not have:
   - the **personality version**, which counts every change in what `top-brew`
     does that a game can observe
   - the version of the cost table
   - the hash of each substituted asset
   - the hash of the title's package manifest

   In the terms of [ADR-0066](0066-content-identity-and-media-list.md)
   a title is an ordered list of media, each with a role, a digest scheme, a digest and a size. The package is one medium of
   that list. Its digest is the manifest hash, a family fingerprint (scheme 2) with
   a domain string of its own. The substituted assets are not media: they belong to
   the identity of the machine, not to that of the content.
6. A state or a movie whose values differ is refused, with the name of the value.
   Nothing is converted.
7. Append one video source, `SourceId::ZeeboDisplay = 31`, with layout `Rgb888`.
   Sound needs no source id. This row and the one of §3 are assignments. Both land
   by turn, in a pull request that asks the guardian for it.
8. Instance paths use the numbered form of ADR-0045.

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: guest memory, region, clock |
| `[1, 0, 0, 0]` | Processor |
| `[2, 0, 0, 0]` | Graphics: OpenGL ES context and EGL surfaces |
| `[3, 0, 0, 0]` | Display path: the image posted last |
| `[4, 0, 0, 0]` | Audio path |
| `[5, 0, 0, 0]` | Flash: the title's package and its save data |
| `[6, p, 0, 0]` | Device on USB port p (1 to 3) |
| `[7, 0, 0, 0]` | Operating environment |
| `[8, 0, 0, 0]` | SD card slot |
| `[9, 0, 0, 0]` | Modem |

### 5. Order

**5.1 A step** is one instruction or one part of an interface call.

1. All effects of a step happen on the tick where it starts. The processor is
   then busy for the cost of the step.
2. A cut can fall on any tick. Every step that starts before the cut has run. The
   state holds the tick until which the processor is busy, and nothing else is in
   progress. No effect carries a tick at or after the cut.
3. With nothing to run, the machine goes to the next edge of §5.3. It does not
   count idle units.

**5.2 An interface call.** A slot of an interface table holds an address in a
reserved range. A branch into it leaves the interpreter with the registers of the
procedure call standard (plan D6).

1. The handler runs whole at the start of the step and sets the result. Its cost
   may depend on what it did.
2. **No host stack ever waits for guest code.** Some calls have to run guest code
   and then go on, such as one that sends an event to the applet. Such a call is a
   series of parts. Before the guest code runs, the handler writes a record of
   what is left to a table in `top-brew`. The guest function returns to a gate
   address, and that gate runs the next part.
3. A cooperative thread is a saved set of registers with its stack in guest memory.
4. A slot whose method order is not sourced ([U-5420](../unknowns/U-5420-zeebo-interface-method-order.md))
   stops the machine and names the interface and the slot. It never returns a
   made-up value.

**5.3 Ties.** Events on the same tick are applied in this order:

1. Field edge. It takes the image posted last before this tick.
2. Output sample. A sound that ends here queues its callback.
3. Host input: pad report, a device plugged in or out, power button. Each queues
   its events.
4. Timers that are due, by due time and then by the order in which they were set.
5. The next step. If the applet is idle, the event loop takes the oldest entry of
   its queue.

This order is a `choice`, because no document read gives it ([U-5462](../unknowns/U-5462-zeebo-event-loop-order.md)).
It is tie revision 1 and lives in one function of `top-machine-zeebo`. A post on
the tick of a field edge is shown one field later. `top_zeebo::timing::field_edge_after`
gives that edge.

### 6. What a saved state holds

A handler has no state of its own between two steps. Everything that lasts is in
one of three places:

| Place | Content |
| --- | --- |
| Guest memory | The module, its heap and stacks, and the interface objects with their tables |
| Tables in `top-brew` | Object kinds and reference counts, timers, event queue, records of open calls, thread registers, heap bookkeeping, open files, players |
| Parts | Processor, OpenGL ES context with its buffers, textures and framebuffer, last posted image, pads, save data written so far |

1. No table holds a host pointer, a host handle or a host time. An entry names a
   guest address, an index or a path inside the package.
2. An object in guest memory holds the index of its table entry. A game can
   overwrite it, so each call checks that the entry exists, has the right kind
   and belongs to that address. A failed check stops the machine with a
   diagnostic.
3. The title's own files are not in the state. The manifest hash in the identity
   names them. Files that the game wrote are in the state.
4. The time of day at the start is an input of the session, saved with it. It is
   never read from the host while the machine runs (#3393).
5. Results that a game or a picture can see use integers or `top-softfloat`, never
   the host's floating point.
   *2026-12-24:* [ADR-0068](0068-rendering-numbers-threads-and-gpu.md) §2 amends
   this for the vertex stage of `top-gles1`, which may use the host's binary64
   through the closed types of `top-hostfloat`. They give the same bits as
   `top-softfloat`. The fragment stage has integers only.
6. A restore checks every index and range before it changes the machine.

### 7. Picture

1. The canonical picture is one progressive field of 480 lines and 640 dots per
   field edge. Its rows are a snapshot: as in ADR-0063 §3, the period of a span is
   an index step and gives no beam position.
2. A field without a new post repeats the image. It is a complete field. How it is
   marked as a repeat is #3230. If there were several posts, the last one counts.
3. A game draws 5:6:5 codes. One function, `top_zeebo::video::rgb888`, turns them
   into the samples of the field by repeating the top bits. It is new with the
   first machine, and nothing else widens a code:

   ```text
   R = r << 3 | r >> 2        G = g << 2 | g >> 4        B = b << 3 | b >> 2
   ```

   The top 5, 6 and 5 bits of the result are the code again, so no information is
   lost or added.
4. A game can post a part of its surface scaled to a part of the display. The
   field contract has no place for the two rectangles. Until #3230 decides it, a
   scaled post stops the machine with a diagnostic.
   *2026-12-24:* decided by ADR-0063 §12.6. The function is `PostedFrame::compose` of
   `top-zeebo`, with the choices [U-5434](../unknowns/U-5434-zeebo-scaled-post-filter.md)
   and [U-5435](../unknowns/U-5435-zeebo-scaled-post-origin.md). The machine stops only
   for a rectangle that is empty or outside.
5. The region selects the video standard, `PalM` in Brazil and `Ntsc` in Mexico. It
   changes no clock and nothing that a game sees.
6. The software renderer is the Exact model. A renderer on the host's graphics
   hardware comes later and must give the same pixels.

7. *2026-12-24:* a title can also get a pointer to pixels: to the device bitmap,
   and by a deprecated extension to the colour buffer of OpenGL ES. The first
   machine has the first of the two, in guest memory of its own. A request for the
   second stops it with a diagnostic
   ([U-5432](../unknowns/U-5432-zeebo-pointer-to-surface-pixels.md)).

### 8. What the first machine composes

It ends when a test applet written for this project draws with OpenGL ES, posts
frames, reads a pad, sets timers and writes a save file, and a state taken at any
tick continues exactly.

- one region, one pad on port 1, and no SD card or modem
- the processor at the ARMv6 level, with the instruction cost table
- `top-gles1` with its draw command, through the two interfaces that wrap it
- the base interfaces, shell, files, pad input and timers, as far as the applet
  needs them and their method order is sourced
- 48 kHz output with PCM and IMA ADPCM sources
- one Exact profile
- power on, reset, run, stop, save and restore

The applet is placed in guest memory by the test. The module file format
([U-5410](../unknowns/U-5410-zeebo-module-binary-layout.md)) is not needed for it.

This composition goes ahead without the owner's answer.

**Open: Q-A.** The answer decides three things, none of which this machine needs:

- whether a title of a user can be imported and started
- what the licence interface answers. Until then a call to it stops the machine,
  like any slot that is not implemented. The current choice noted in U-5412 is a
  proposal and binds nothing
- what the importer does with a signature file beyond recording its hash

Needed before it, from elsewhere: the processor levels and the exit on a reserved
range (#3408), and the versions of §4 in states and movies (#3417).

### 9. Out of scope

- running the console's own system software on an emulated chipset (D1)
- a Play profile with a block engine
- sequenced music, speech and 3D sound
- the motion controller and the keyboard
- a network of any kind
- the desktop entry
- rendering on more than one host thread. The first machine renders on one. Worker
  threads inside a core crate are a question for every 3D system. *2026-12-24:*
  [ADR-0068](0068-rendering-numbers-threads-and-gpu.md) §3 answers it: the core
  creates none, the caller of a run hands in an executor, and no byte depends on
  the number of threads. It also says what a renderer on the host's graphics
  hardware must match (§4 and §6 there), next to
  [ADR-0044](0044-draw-list-enhancement-contract.md)

### 10. One arena for the driver's memory

*Added 2026-12-24. Accepted by the architecture guardian under the owner's
delegation.*

Textures, buffer objects and the surface have sizes that the game chooses while it
runs. The blocks of a saved state have fixed sizes. So `top-gles1` has **one arena
of fixed capacity** for all three. It follows the rules of
[ADR-0071](0071-large-states.md) §2.1.

1. The arena has two blocks: the memory, and a small one with an index table of
   16,384 records. Both start at zero. The length of the memory is a configuration
   value of the machine and part of its identity. For
   this console it is 8 MB, the memory that the developer guide says the console's
   software sets aside for 3D graphics (2 MB inside the chip's package and 6 MB of
   main memory). This answers L5 of ADR-0071.
2. The allocator is first fit over the table. It keeps nothing outside the table, so
   the same calls give the same places in every run and after every load. The free
   memory is what no record has: there is no separate list that could disagree.
3. A request that does not fit fails as the interface says, with
   `GL_OUT_OF_MEMORY` or `EGL_BAD_ALLOC`, and changes nothing. A game can see this.
   Where the console's own driver failed is
   [U-5433](../unknowns/U-5433-zeebo-graphics-memory-use.md).
4. Released memory is set to zero before the call returns.
5. A load checks the table before it changes the machine. It refuses a record that
   points outside the memory, an overlap, and an object that no call can make. The
   memory needs no check, because all its bytes mean something.
6. Decoded texels, and names in order, exist a second time outside the blocks, for
   drawing. They are derived: a load makes them again.

`top-brew` gets no arena. Its tables have a fixed number of entries, as its timers
have today. The guest's own heap is guest memory. Each table that the runtime adds
states its size and its source, or an unknown when there is none.

**Rejected: a kernel form for blocks whose length is part of the state.** The state
library rests on a fixed set of blocks with a stamp for each page of 4,096 bytes.
Delta snapshots, the hash tree, rewind and the positional format all need the same
blocks for the life of the machine. A block that changes its length would need a new
form in each of them, for one family. The arena is also closer to the console, where
a driver divides a fixed amount of memory.

## Consequences

- One value is appended to `DomainId` and one to `SourceId`, with the decoders
  that list them. Existing values keep their meaning, and no existing family's
  identity changes.
- Every correction of a model raises the personality or cost table version, and
  states and movies made before it stop loading. That will happen often while the
  models are young. Save files are not affected.
- Determinism holds: the same inputs give the same run. Timing equal to a console
  is not claimed.
- A call that runs guest code costs more to write, because it is cut into parts.
- A state holds up to 32 MiB of heap, and the textures and buffers besides. The
  size and the cost for rewind are **UNVERIFIED** (#3388).
- Speed: an interpreter for a 528 MHz processor is not expected to run in real
  time. The cost is **UNVERIFIED**.

## Alternatives considered

- **`top-zeebo` contains `top-brew`.** Refused by the guardian (#3387). The hardware would
  name a system that runs on it, and the environment could not be tested alone.
- **A tick of one millisecond**, the finest time a game can read. Fields and
  samples would not fall on it, and two events inside one millisecond would have
  no order.
- **77,616,000,000 ticks per second**, which also holds 44,100 Hz. The horizon
  falls to 7.5 years, for edges that nothing would use.
- **A second domain or a saved remainder for 44.1 kHz.** Both are for an
  oscillator with effects of its own. Here there is none (#3063, point 3).
- **Effects at the end of a call.** The state would have to hold its arguments, and
  the game could not see the difference: it does not run in between.
- **A host thread or stack for each guest call that runs guest code.** It is the
  short way to write a handler, but a state cannot hold it.
- **Loading states across personality versions.** The tables may match and the
  behaviour not, which is the failing scenario above.
- **A `Native` pixel layout.** A 16-bit code does not fit beside its flags
  (ADR-0063 §6).

## Acceptance tests

- The constants of `top-zeebo::timing` give the table in §3.
- All 65,536 codes survive `rgb888` and the way back.
- One second of play gives 48,000 samples. A 44.1 kHz source of ten hours is at
  the exact sample at its end.
- An applet runs with a cut at every tick of a short window: inside an instruction's
  cost, inside a file read, between the parts of a call that runs guest code,
  during a nested one, and with an idle event loop. Save, restore and run gives
  the same state as an uninterrupted run each time.
- Two runs with the same input give the same states.
- Each tie of §5.3 has a test with both events on one tick.
- A state with another personality version, cost table version, asset hash or
  manifest hash is refused, and the machine is unchanged.
- A state with an index out of range in any table is refused before anything
  changes.
- An applet that overwrites an interface object stops the machine with a
  diagnostic, not the program.
- The lint refuses `top-brew` in `top-zeebo` and the reverse.
- The rows of `schemas/zeebo.lock` match the layouts in the code.

## Unverified and open questions

- The machine is not written, so nothing in §§3 to 8 has been built or run. No
  part of it has been compared with a console.
- **Q-A** (owner): §2 last row, end of §8.
- **Q-C** (owner): access to a console. Every measurement below depends on it.
- Hardware and system questions: [U-5400](../unknowns/U-5400-zeebo-applet-execution-environment.md),
  [U-5410](../unknowns/U-5410-zeebo-module-binary-layout.md),
  [U-5412](../unknowns/U-5412-zeebo-signature-and-licence.md),
  [U-5420](../unknowns/U-5420-zeebo-interface-method-order.md),
  [U-5430](../unknowns/U-5430-zeebo-frame-post-and-pacing.md),
  [U-5431](../unknowns/U-5431-zeebo-adreno-rasterisation-rules.md),
  [U-5432](../unknowns/U-5432-zeebo-pointer-to-surface-pixels.md),
  [U-5433](../unknowns/U-5433-zeebo-graphics-memory-use.md),
  [U-5440](../unknowns/U-5440-zeebo-audio-synthesis-and-mixing.md),
  [U-5460](../unknowns/U-5460-zeebo-millisecond-clock-source.md) and
  [U-5462](../unknowns/U-5462-zeebo-event-loop-order.md).
