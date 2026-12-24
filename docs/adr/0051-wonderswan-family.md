<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0051 — WonderSwan family

- Status: Accepted, 2026-12-24, by the architecture guardian under the owner's delegation, with five edits; read whole by the guardian at b5b1fdc9e
- Date: 2026-12-24
- Deciders: the architecture guardian, under the owner's delegation
- Inputs: [plan](../research/wswan/plan.md) (decisions D1 to D16), [hardware research](../research/wswan/README.md), the specifications in `crates/top-v30mz/src/lib.rs`, `crates/top-wswan/src/lib.rs` and `crates/top-machine-wswan/src/lib.rs`, [ADR-0002](0002-timebase-and-scheduling.md), [ADR-0019](0019-neo-geo-pocket-family.md), [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md), [ADR-0064](0064-family-declaration.md), [ADR-0065](0065-controls-pointers-and-vibration.md), [ADR-0066](0066-content-identity-and-media-list.md), epic #2951

## Context

The WonderSwan, the WonderSwan Color and the SwanCrystal are one design with
three system chips: ASWAN, SPHINX and SPHINX2. A chip holds a V30MZ processor,
video, sound, timers, the key matrix and a serial port. The only other parts on
the bus are the cartridge and the boot ROM. One 12.288 MHz crystal clocks all of
it.

The processor, the chip's units, the cartridge boards and the assembly are in the
workspace and tested. `Machine::run_frame` runs a cartridge and leaves a picture
and sound samples. Nothing joins it to the kernel: no composition, no saved
state, no output.

The machine needs an identity that cannot change once a state file exists: a
time domain, a machine tag, a lock file and instance paths.

Two properties of this machine need a rule of their own:

- The processor runs whole instructions, and the kernel does not know the end of
  one in advance. A general DMA transfer stops the processor and can last longer
  than a frame.
- The program can change the number of lines of a frame, and switching the panel
  off at the end of the picture whitens the whole picture.

## Decision

### 1. Crates and layers

| Crate | Layer | Owns |
| --- | --- | --- |
| `top-v30mz` | chip | The processor, one instruction, or one element of a repeated string instruction, at a time. It reports each bus access with its clock inside the step. |
| `top-wswan` | family | Kernel-free units: the system chip without the processor, EEPROM, mapper registers, clock, flash, models. |
| `top-machine-wswan` | machine | The assembly: board, step order, picture and sound output, state adapters, construction. It uses the public kernel API and registers itself nowhere. |
| `top-cart` | library | The footer reader and the description of a cartridge board, moved from `top-wswan::cart` when the library first needs them. |

The `top-systems` facade re-exports the assembly as `wswan`.

Plan decision D7 moved all cartridge code to `top-cart`. This section narrows it:
the mapper registers stay in the family, because they answer on the system
chip's port space. The S-3511A clock moves to a crate shared with the Game Boy
Advance in #3992, not here.

### 2. Time

Use `DomainId::Ngp` at 12,288,000 ticks per second (ADR-0019). **One tick is one
period of the crystal.** No domain is added, so number 29 stays free.

| Edge or interval | Ticks |
| --- | ---: |
| Crystal period | 1 |
| Processor clock and dot | 4 |
| Cartridge clock, 384 kHz | 32 |
| Serial bit at 38,400 and 9,600 baud | 320 and 1,280 |
| Sound sample, 24 kHz | 512 |
| Stereo pair of the host, 48 kHz | 256 |
| Horizontal blank event, clock 224 of a line | 896 |
| Line, 256 processor clocks | 1,024 |
| Frame of 159 lines, the value at power-on | 162,816 |
| Second of the cartridge clock chip | 12,288,000 |

The frame rate is 4000/53 Hz, or 75.47 Hz.

Every fixed rate in `top-time`, and the rates of the domains that have several,
was divided by 12,288,000. `Ngp` is the crystal itself. `NgMvs` (125 ticks per
period) and `Gba` (512 ticks) also hold it and are only finer. The nominal rate
of `SnesApu` holds it too, but that domain has a second rate that does not.

`Ngp` is chosen because the rates are equal. The two machines share no chip. A
time tagged `Ngp` belongs to the machine that made it.

The family uses only the domain and the grid operations of `NgpTimebase`. Its
line, field and rate constants are Neo Geo Pocket values. The WonderSwan's are in
`top_wswan::timing`.

### 3. Identity

1. The machine tag is `WSWN`.
2. The lock file is `schemas/wswan.lock`. The first saved layout creates it, and
   its rows are append-only.
3. Chunk tags start with `WS`. The processor is the exception: it is a chip crate,
   so it has the standalone chunk `V30M` and its row goes in
   `schemas/shared.lock`, as for the SM85CPU and the V810.
4. The behaviour epoch starts at 1.
5. Append one video source, `SourceId::WswanLcd = 38`, with the layout
   **`Native`**: the 12-bit colour `0x0RGB` in bits 0 to 11, as in the source
   itself. Sound needs no source id. *Note of 2026-12-24: this record first said
   35, which the Dreamcast took on main before the WonderSwan's picture did.
   Nothing was recorded with the old number.*
6. The state names the model, the boot ROM, or its absence, the cartridge ROM and
   the cartridge board. A load on another one is refused. ROM bytes are launch
   media: a state holds their hash and not their contents.
7. Instance paths:

| Path | Unit |
| --- | --- |
| `[0, 0, 0, 0]` | Board: internal RAM, system control, ports without a unit, position in the line and in the frame, general DMA registers with the running bit, clocks owed |
| `[1, 0, 0, 0]` | V30MZ |
| `[2, 0, 0, 0]` | Display: latched registers, composed line, sprite table copy and the picture so far |
| `[3, 0, 0, 0]` | Sound unit with its DMA |
| `[4, 0, 0, 0]` | Interrupt controller and both timers |
| `[5, 0, 0, 0]` | Key matrix |
| `[6, 0, 0, 0]` | Serial port |
| `[7, 0, 0, 0]` | Internal EEPROM |
| `[8, 0, 0, 0]` | Cartridge: mapper registers |
| `[8, 1, 0, 0]` | Save RAM or cartridge EEPROM |
| `[8, 2, 0, 0]` | Clock chip and its serial interface |
| `[8, 3, 0, 0]` | Flash, with its contents |
| `[9, 0, 0, 0]` | Reserved for the path to the host. The output of §6 needs no state there: the picture is in the display and the sound is not filtered |

**Why `Native`.** The colour chips put out 12 bits, and the layout keeps them
without a change. `Rgb888` would put a rule for widening 4 bits to 8 into the
evidence. `Light` has one channel. The mono chip's 16 shades travel as grey words
with three equal digits, so one code has one meaning on all models. The tint and
slow response of a panel are presentation (plan D10).

### 4. Order of events

The machine advances one step at a time. A step is a **processor step**, which is
one instruction, one element of a repeated string instruction or one interrupt
entry, or a **transfer step** of the general DMA. One function of
`top-machine-wswan` holds this order.

1. The interrupt line is sampled at the start of the step.
2. The processor runs one step. Before an access takes effect, the picture, the
   sprite table copy and the sound unit run up to the clock of that access, if it
   changes something they read or reads something they change.
3. The clocks of the step pass for the serial port, the cartridge and the sound
   unit.
4. The line events that the step reached or passed follow in time order: clock
   224, then the start of the next line, and again if the step was longer than a
   line.

**General DMA.** The instruction whose write starts a transfer ends as an ordinary
step. The processor is then held, and points 1 and 2 give way to transfer steps:
one for the set-up time of 5 clocks, then one of 2 clocks for each word, until
the length is zero or the source stops the transfer. The source, destination and
length ports count as it runs, so the position needs only a running bit beside
them. Interrupts wait until the processor runs again.

An event of 3 or 4 is seen by the processor at the next step, even when its tick
is inside the step. `single-source (Mesen2)` for the place of the line events
(U-4363).

Two things change from today's code. `Machine::run_line` applies the start of a
line outside `Machine::step`; it moves into the step, so that no event is pending
at a cut. And a transfer is copied whole at the write that starts it; it becomes
steps, so that the lines that pass during it see the memory as it is then.

**Host input** admitted at a cut is in place before the next step. The program
reads it at any time, and the key interrupt compares it once per frame, at line
144.

**Reset.** The console has no reset button. A reset from the host is power off
and on: the internal EEPROM and the cartridge's battery memory and clock keep
their contents, and everything else starts again.

### 5. Cuts

A cut falls between two steps. The machine runs steps while its clock is
below the host's target, so the cut is the first step boundary at or after the
target. The clock of the machine, not the target, goes into the state. The
Game.com works the same way (ADR-0052 §4).

A step that crosses the target runs to its end. The longest one is a single
instruction. A transfer of the general DMA, up to 65,539 processor clocks or 1.6
frames, can be cut at every word.

No processor step becomes resumable. A step's accesses take effect in program
order at known clocks, but the length of the step is known only when it has run.

### 6. Picture and sound

1. A field is one view of 144 rows of 224 dots. Row N is shown during the line
   after line N. Its span starts at the start of that line and has a period of 4
   ticks.
2. **The field is delivered when the picture ends**: at the end of line 144, or at
   the end of a frame with fewer lines. The machine keeps the picture until then
   and saves it, because the panel state at the end can whiten
   rows that were already shown (`top_wswan::video::beam`, note 6).
3. A field always has 144 rows. Rows that a short frame did not reach are white.
   A panel that is off gives a white field, so the number of fields does not
   depend on it.
4. The field boundary is the tick of rule 2. Consecutive fields are as far apart
   as the program makes them: one frame of 159 lines by default. A last-line
   register of 0 gives a field per line, 12,000 a second. What the hardware shows
   then is unknown (U-4364). The machine delivers them all. How the
   session joins short fields into one frame step, and which picture that step
   shows, is [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md)
   §12: guest time decides, never the display.
5. The panel icons are never drawn into the picture. They are status for the
   interface (#3258).
6. Sound leaves the machine as signed stereo pairs at 48 kHz. Each native
   sample fills two pairs, so nothing is resampled. The headphone output is the
   default, and the speaker is an option of the machine that the state records
   (plan D11).

### 7. What the first machine composes

- the three models
- every cartridge board that `top_wswan::cart` names, except KARNAK, which is a
  later ticket
- the boot ROM when it is given; without it, the state the boot ROM leaves (plan
  D6), with what that leaves open in U-4383
- one Exact profile (plan D12)
- the serial port with nothing connected
- power on, run, reset, stop, save and restore

It comes in two steps, as for the Virtual Boy: first the composition, the saved
state, the lock file, the facade and the identity test in
`crates/top-systems/tests/standalone_ids/wswan.rs`; then the picture and the
sound with path `[9, 0, 0, 0]`. The picture so far, on path `[2, 0, 0, 0]`,
belongs to the first step.

### 8. Desktop, controls and content

These are later pull requests. They follow the rules below and add nothing on the
older path.

- **Persistence.** The internal EEPROM is storage of the console, one for each
  model, and shared by all games (plan D14, #3287). Save RAM, cartridge EEPROM,
  clock and flash are storage of the cartridge. The clock takes its first date
  from the session and then runs on emulated time. The family builds no store and
  no clock seed of its own: ADR-0070 (#3287) decides the save media and ADR-0069
  (#3393) the session clock. The persistence pull request waits for both. The
  kernel work of §7 does not.
- **Declaration** (ADR-0064). The family's key is `wswan`, and there is one system,
  `bandai.wonderswan`. The model comes from the colour flag of the footer, and
  the player can choose another. A program for the colour chips is not refused on
  the mono chip: it runs, as it would there.
- **Controls** (ADR-0065). The session declares two devices and takes only
  `Device` events for them. The family adds no host event.

  | Device and path | Control | Action bit |
  | --- | --- | ---: |
  | `wswan-keys`, `DevicePath::port(0)` | X1, X3, X4, X2 (up, down, left, right when held horizontally) | 4, 5, 6, 7 |
  | | Y1, Y3, Y4, Y2 (the same) | 16, 17, 18, 19 |
  | | A, B, Start | 8, 0, 3 |
  | `wswan-console`, `DevicePath::CONSOLE` | Sound | 0 |

  The bits of the keys follow ADR-0065 D2: the joypad ids below 16, and a second
  direction pad at 16 to 19. The Sound button is a control of the console and not
  a key: a program cannot read it, and it only changes the volume of the chip and
  shows the volume icons (`top_wswan::keys`, `single-source (WSdev)`).
- **Orientation** is a presentation option that applies live: automatic,
  horizontal or vertical. It turns the picture and chooses which physical
  direction reaches which key. It never changes a control's bit, a state or a
  movie. Automatic starts from the footer and follows the orientation icons in
  port `0x15`. The machine reports that port through a read at a cut, until #3258
  gives such values a common form.
- **Content** (ADR-0066). A cartridge is one medium with the role `cartridge` and
  the bare key. The extensions are `ws` and `wsc`. A profile row comes with a row
  in `Profile::ALL` and a key vector.
- **Firmware** (ADR-0064 §2.3). One optional slot for each model. A slot accepts
  images by hash only, and no citable hash is known (U-4370), so the slots are
  added when one is. Until then the desktop starts cartridges without a boot ROM.

### 9. Out of scope

- a Play profile (plan D12)
- the KARNAK board and the Pocket Challenge V2, after the desktop entry
- the other end of the serial cable (plan ticket LINK1)
- a start with no cartridge, which needs a boot ROM
- the infrared, network, sonar and robot accessories

## Consequences

- The kernel gains one `SourceId` value and nothing else. No existing family's
  identity changes.
- A debugger log line shows the unit of its domain. `Ngp` has no text of its own
  there and reads "MD ticks" (`crates/top-ui/src/debugger/console.rs`), which is
  already wrong for the Neo Geo Pocket. The desktop entry gives the domain a
  neutral text.
- A state holds the picture, 64,512 bytes, beside at most 64 KiB of internal RAM
  and the cartridge's memory.
- Determinism: none. The machine has no source outside the tick grid. The clock
  chip has a crystal of its own on the real board, and its second is exact here
  (U-4381).
- Speed: 3,072,000 processor clocks a second and a picture of 224 x 144. The cost
  of the machine is **UNVERIFIED**.

## Alternatives considered

- **A new domain, 29.** An existing domain has this very rate, and a new one
  changes a kernel enum and several crates.
- **`DomainId::Gba` or `NgMvs`.** Exact as well, but 512 and 125 times finer than
  anything on this board, with a shorter horizon.
- **A cut at any processor clock**, as for the Channel F. The accesses of a step
  are placed after the step's start. A state inside a step would need a resumable
  processor for which no document gives the internal sequence (plan D3).
- **Delivering each row when it is shown.** The picture's end can still whiten it.
- **Rotating the picture in the core.** It would put a choice of presentation into
  states and digests (plan D9).
- **Two sets of keys, one device for each way to hold the console.** The console
  has one set of keys. A turn during play would become a change of device.

## Acceptance tests

- A frame at power-on is 162,816 ticks and 159 lines, and one field.
- A program run through the kernel gives the same registers, memory, picture and
  samples as through `Machine::run_frame`.
- A run stopped at every step boundary over several lines gives the same state,
  fields and sound as an uninterrupted run. The boundaries include one inside a
  repeated string instruction, one in HALT, one inside a DMA transfer that is
  longer than a line, one inside line 144 and one inside a sound sample.
- Save, restore and run gives the same state as an uninterrupted run on every
  cartridge board, with a clock transfer and a flash command in progress.
- A state is refused on another model, cartridge, cartridge board or boot ROM.
- A panel that is off, and a last line below 144, both give a field of 144 rows
  with the white rows of §6.
- The rows of `schemas/wswan.lock` match the layouts in the code.

## Unverified and open questions

- The first step of §7 is built: composition, saved state, facade and identity.
  So is the output of §6. Nothing of §8 is written.
- No boot ROM and no released cartridge has been run on this board. The
  programs `WSCpuTest` and `WSTimingTest` run on it
  (`crates/top-machine-wswan/tests/cpu_programs.rs`).
- Hardware questions that can change the order or the picture: [U-4363](../unknowns/U-4363-wswan-sprite-register-sampling.md), [U-4364](../unknowns/U-4364-wswan-line-counter-and-frame-length.md), [U-4373](../unknowns/U-4373-wswan-key-matrix-polarity.md), [U-4374](../unknowns/U-4374-v30mz-prefix-and-repeat-cost.md), [U-4376](../unknowns/U-4376-wswan-open-bus-values.md), [U-4381](../unknowns/U-4381-wswan-clock-divider-and-interrupt.md) and [U-4383](../unknowns/U-4383-wswan-state-after-the-boot-rom.md).
