<!-- SPDX-License-Identifier: MPL-2.0 -->
# Mobile J2ME games on TopEmu

**Research proposal, 2026-12-27.** For Java 2 Platform, Micro Edition (J2ME),
start with one offline MIDlet suite, a CLDC 1.1 interpreter and a 240×320
keypad phone. The first playable test is a project-authored 2D game
that can pause, save a score, rewind across the
write and resume with the same picture and input history. The [ticket
plan](plan.md) ends with two distinct 3D interfaces.

The thing to preserve is the behaviour a program can observe through Java
bytecode, the installed classes and the handset. A game can measure time
between two calls, poll a key that has already gone up, read back a pixel
or ask how much storage remains. None requires choosing one ARM processor
for the whole library. A real phone running its firmware would also expose
that phone's bugs, fonts, sound bank, scheduling and resource limits. A
portable profile can promise only its **declared** choices for those.

**Evidence convention.** [Clean-room policy](../../process/CLEAN-ROOM.md)
applies throughout, including the plan. `official` refers to a named
specification or vendor API, with class and method as locators for HTML.
`single-source` labels an individual report, implementation or unverified
mirror attribution. `unknown` identifies an unsettled observation. No
hardware measurement or emulator consensus is claimed. TopEmu rules cite
the decision and section. All new choices, arithmetic examples, ticket
targets and priorities are **proposals, UNVERIFIED**. No VM, handset,
emulator or game was run. See [sources](#8-sources-and-reference-policy).

## 1. Which programs and APIs

The Connected Limited Device Configuration (CLDC) supplies the VM and
base libraries. The Mobile Information Device Profile (MIDP) adds the
application environment [Suite] (`official`).

| Boundary | Contract and evidence |
| --- | --- |
| CLDC 1.0, JSR-30 | The original limited-device configuration. Gate out floating-point operations and classes. The JCP marks this version superseded for certification. Preserve it as a compatibility target. `official` [30], [139] §2.1 and [Float] since tag. |
| CLDC 1.1, JSR-139 | Adds floating point. Implement Java `float` and `double` with IEEE-754 binary32 and binary64 semantics. Include weak references and the 1.1 interrupt surface. Keep configuration and profile versions separate. `official` [139], [Float], [Double], [WeakReference], [Thread] `interrupt`. |
| MIDP 1.0, JSR-37 | MIDlet management, LCDUI including low-level Canvas, connections and persistent record stores. This is the compatibility floor for earlier games. `official` [37], [MIDlet], [Canvas], [RMS] since tags. Nokia Sound is a separate vendor extension [N]. |
| MIDP 2.0, JSR-118 | Adds the game package, full-screen Canvas, an audio subset, security domains and explicit RMS sharing. RMS and the lifecycle already exist in 1.0. `official` [118], [Suite], [Game], [Canvas] `setFullScreenMode`, [Media], [RMS]. |
| MIDP 2.1 | Maintenance release of 118. Give it its own conformance cases. For example, validate reinsertion into a layer manager before removing the old layer. With two layers, moving an existing one to index 2 must fail without disturbing either. `official` [MR] changes 2–3, [Layers] `insert`. |

### What to cover first

Public compatibility reports give useful failures to reproduce. They sample
ports unevenly. For example, in [JL-Mod issue 68][List] (body updated
2022-07-23), I counted the 214 data lines beginning with a pipe in the
Games section, excluding the header, divider and Utilities. The resolution
column contains `240x320` on 183 lines and `176x220` on 162, including 132
that mention both. These are overlapping mentions in a 3D-focused list,
not unique builds, market shares or pass counts. **Confidence is
`single-source`** for this sample and for every linked game report below.

| Priority | Observed demand | Scope decision |
| --- | --- | --- |
| M2 | [Galaxy Hero][Si] reports clipping and flashing at 101×64. [Virtual Me][VM] exercises pixel readback at 128×128. | Get clipping, fonts, key edges, timing and persistence right first. Keep panel dimensions data-driven even outside the first seven profiles. |
| M3 | [Virtual Me][VM] uses Nokia's reported pixel format. [Rock Band][RB] can pause on a failed MIDI channel change. [A report covering 13 games][Mix] describes music loops competing with effects. | Prioritize Nokia UI, MMAPI controls, MIDI, tones and concurrent PCM. Test the return value as well as what is visible or audible. |
| M3 follow-up | [Samsung sound report][Sam], [Siemens comparison][Si] and the Motorola API inventory [V]. | Scope Samsung clips, light and vibration, Siemens game graphics and melodies, Motorola game screen, sprites and effects separately. The Motorola demand ranking is `unknown`. A manufacturer's name alone does not establish a dependency. |
| M4 | [Sonic Unleashed][M3] reports corruption where M3G enters a 2D scene. [Speed Racer 3D][MC] reports a Sony Ericsson K800i variant losing a textured track while the UI survives. | Test M3G and HI Corporation Mascot Capsule v3 independently. Include mixed rendering, offscreen surfaces and subsequent LCDUI drawing. |
| Later | [Multiplayer report][BT], [i-appli request][DJ] and optional packages [75], [82]. | FileConnection needs a bounded virtual store. Bluetooth needs a deterministic peer and link. DoJa needs a separate profile study. Neither file access nor a radio is implied by MIDP support. |

Replace the priorities with a hash-only survey as evidence arrives. Count
distinct JAR hashes and distinct suite-name/vendor pairs separately. Split by
configuration, profile, panel and touch. Report denominator, unknown metadata,
static method references, actual calls, and the first missing capability at
boot, menu, play and save. An optional class name in a string does not prove a
game needs that package. Keep errors and unsuccessful ports in the sample.

**Vendor boundary.** Nokia UI 1.1 `com.nokia.mid.ui.FullCanvas` receives
softbutton presses directly and disallows commands. `DirectGraphics` exposes
pixel formats, masks, rotation and reflection. Rotate first, then reflect
vertically, then horizontally. `Sound` is in **`com.nokia.mid.sound`**.
Tones are required there and digitized audio depends on the device.
`official` [N]. Use the same image storage, event queue and mixer as MIDP.
Test a native-format query followed by a matching short-array read, stride,
alpha and a non-square rotation with both reflections.

**Japanese profiles.** Vodafone VSCL has its own `com.vodafone.v10.graphics.j3d`
surface. DoCoMo DoJa 5.1 exposes `com.nttdocomo.ui.IApplication` and its own
3D package [J] (`official`). The overlap with Mascot concepts invites
comparison. Binary and call compatibility with Sony Ericsson Micro3D are
`unknown`. Keep i-appli descriptor, launcher, scratchpad and carrier semantics
outside the MIDlet installer until separately specified. Test the same VM
contract underneath a future profile before proposing any shared component.

## 2. From files to a handset

### Install one suite

[Suite] sections *MIDlet Attributes*, *JAR Manifest*, *Application
Descriptor* and its parsing grammar, plus [JAR] *Manifest Specification*,
are `official` for MIDP 2.0 below. Apply the version's own installation
rules when extending support.

1. Recognize a MIDlet JAR by its contents. Read `META-INF/MANIFEST.MF`
   main attributes, including folded lines. Parse a companion `.jad` with
   its own line grammar and encoding (UTF-8 default). A desktop Java archive
   or a file extension alone is insufficient.
2. Require `MIDlet-Name`, `MIDlet-Vendor` and `MIDlet-Version` in the
   manifest. A supplied JAD must repeat the same values and specify
   `MIDlet-Jar-URL` and `MIDlet-Jar-Size`. Verify size against the original
   JAR bytes. A relative URL uses the descriptor location as its base.
3. For an untrusted suite, descriptor values take precedence for other
   duplicated attributes. Trusted suites require equality where both give
   a value. Preserve application properties for `MIDlet.getAppProperty`.
   Require `MicroEdition-Configuration`, `MicroEdition-Profile` and entries
   from the permitted sources. `MIDlet-1` gives display name, optional icon
   and case-sensitive implementation class. Enumerate consecutive ordinals
   starting at one and stop at the first gap. Check the public no-argument
   constructor. Let the player select an entry. All entries share one suite.
4. `MIDlet-Data-Size` describes a **minimum** persistent capacity. Refuse an
   unmet minimum before launching. Never treat it as the heap limit or
   preallocate the requested number of bytes from unchecked text.

**Offline admission proposal.** Match only local, user-supplied content.
Resolve a network URL only as metadata for a paired local JAR. Never fetch
it or give a MIDlet a path on the host. Require an unambiguous pair. Bound
file count, decompressed bytes, ratios, names, properties, images and class
sizes before allocation. Reject duplicate or escaping archive names, malformed
attributes, conflicting entries and protected-package definitions. Give a
diagnostic for unsupported trust requirements or required permissions. Start
with unsigned, untrusted fixtures. No silent downgrade, invented signature
result, network, messaging, host file system or device identity.

### Identity and selection

Apply [ADR-0066](../../adr/0066-content-identity-and-media-list.md) §§2.3–2.10
and [ADR-0077](../../adr/0077-content-facts.md) decisions 1–3 and 6.
The following projection needs approval. The existing facts module [T1]
has no J2ME resolver.

- **Media.** Put `program` (the JAR) first and, if supplied, `descriptor`
  (the JAD) second. Both use scheme 1, SHA-256 and length of the original
  bytes. A JAD can supply arbitrary strings to `getAppProperty`, beyond the
  wiring description of I5. Index both media by digest. A bare JAR uses K2
  and a pair uses the ordered set key K3. Even a formatting-only JAD edit
  changes that set key. Moving unchanged bytes together preserves it.
  Settings follow the entry, state and movie bind the full ordered list,
  and private RMS follows only `program` (ADR-0070 N2).
- **Boot.** Bind the selected ordinal and class, configuration, profile,
  permissions and a digest of every effective application-visible property
  including vendor and JAD-only values. Specify a versioned domain prefix,
  count and length-prefixed UTF-8 name/value pairs sorted by name bytes.
  Preserve decoded case and values, including a URL if observable. Do not
  add a resolved host path. For replay or peer startup, find each required
  row independently by digest, reapply installation rules, then compare
  the boot values before mutation. Reject a missing JAD even if the JAR
  alone launches. Report the missing role, size and digest under B6–B7
  and M4. Never substitute a nearby file. Media stay external.
- **Facts.** Add a typed JAR-hash section to `top-content`, reviewed and
  user tables separate. Resolve each field in order from explicit launch,
  user row, validated package evidence, verified family inventory, reviewed
  row, then family default. Keep the winning source and confidence per field.
  Neither provenance nor catalogue bytes bind. A fact for a JAR must apply
  across its descriptors. Do not put permissions, timing patches, code or
  game-specific answers in facts.
- **Fit.** Resolve one ordered width/height pair, key-map family, touch,
  colour format, locale, heap, RMS budget, supported APIs, mixer and cost
  profile. Treat width and height as one fact. Validate that the resulting
  combination exists and meets mandatory requirements before opening saves.
  Display unresolved conflicts and offer explicit selection. Freeze the
  fitted values in machine identity and movie boot data. The core receives
  only the resolved configuration and immutable media.

| Proposed panel group | Baseline controls | Evidence to test |
| --- | --- | --- |
| 128×128, 128×160 | keypad, directional pad and fire | Early square and small portrait layouts, Nokia readback [VM] |
| 176×208, 176×220 | keypad with selectable vendor codes | Distinguish S60 design space [Size] from the taller ports in [List] |
| 240×320, 320×240 | keypad, portrait or landscape | Default to the former without evidence. Do not transpose coordinates to guess landscape. [Mix], [P] |
| 360×640 | single contact plus mapped keys | Touch UI, drag and release, letterbox and focus loss [P] |

**Example.** An S60-era `Nokia-MIDlet-Original-Display-Size` of `176,208`
indicates the design area of a full-screen Canvas [Size] (`single-source`).
Use it as a logical-size hint. It cannot establish the panel, target scaling,
key map or touch on its own. With no stronger evidence choose a compatible
176×208 preset. On an explicitly selected larger panel keep the logical
area separate and require a specified scaling policy. An unsupported hint
stays visible. A player override of the key map leaves unrelated facts intact.
No filename guessing, title switch or runtime resizing based on host DPI.

## 3. Machine and execution model

Use the split in [Zeebo §§4–5](../zeebo/README.md) and
[N-Gage §5](../ngage/README.md), with the execution boundary moved to
Java bytecode and the Java library calls. [ADR-0062 §§1–6](../../adr/0062-zeebo-family.md)
sets a precedent for versioned reimplementation and unfinished calls.
There is no firmware dependency in this design. Identify the runtime as
reimplemented and fonts and instrument banks as substitutions. Exact means
reproducible against this declared machine. Fidelity to one phone's CPU,
radio, OS, KVM implementation or real-time performance remains unproven.

| Proposed owner | What it owns and what it can name |
| --- | --- |
| `top-j2me`, family | Panel, key matrix and mappings, profile limits, clocks and wiring. No JVM or OS dependency. |
| `top-cldc`, os | Rust bytecode engine, verifier, heap, threads, monitors and CLDC classes. No host JVM, JNI, native process or host thread per Java thread. |
| `top-midp`, os | Suite manager, MIDP classes, vendor adapters and resumable calls. Declare the one-way OS containment of `top-cldc`. Define ports for display, storage and media. Neither OS names a chip, family or machine. |
| `top-machine-j2me`, machine | Only assembler of handset and runtime. Implements the ports, advances time, owns attachments, state cuts, rendering components and audio output. Uses the kernel's public API. |
| Above the machine | Consumers use `top-systems`. Host import, settings and file I/O stay above it. Use [ADR-0006 §1](../../adr/0006-frontend-core-contract-and-video-backends.md) and [ADR-0064 §7](../../adr/0064-family-declaration.md) for session and launch. |

These are proposed crate names under [CONTRIBUTING](../../../CONTRIBUTING.md)
*Registering family, chip, library and os crates* and *Machine assemblies and
consumer imports*. Pure parsers and arithmetic can be libraries. A clocked
renderer or synthesizer must be composed by the machine. Keep one serial
interpreter as the reference. Under [ADR-0076 §§1–3](../../adr/0076-execution-profiles-and-downgrade.md)
offer Exact alone initially. The platform API is the modelled boundary.
Any later shortcut over that model, including native replacements for guest
work, must be derived, guarded, compared and switchable under
[FAST-PATHS](../../process/FAST-PATHS.md). No title-specific dispatch.

### Bytecode and memory

1. **Admit, verify, then execute.** Parse the class file with checked offsets,
   lengths and typed constant pool indices. Define version-specific limits on
   class versions, attributes and opcodes from the selected CLDC edition.
   Verify branch and handler boundaries, stack heights and types, uninitialized
   objects, constructor paths, local slots, assignability and access. Check
   supplied CLDC `StackMap` frames against control flow. They differ from
   desktop `StackMapTable` [Pre] (`single-source`, tooling evidence).
   Never trust a preverified flag. Reject malformed or unsupported evidence
   before executing that class. Freeze the exact legacy acceptance matrix in
   M1. A reference to an optional class alone must not enable an API.
2. **Interpret.** Use explicit frames with class, method, bytecode offset,
   locals, operand slots and a return or exception continuation. Model
   resolution, dispatch, initialization ownership and failure, arrays, bounds,
   category-two values, integer overflow and exception unwinding. Check guest
   faults at the specified operation. Deliver the configured Java exception
   where defined. Distinguish unsupported behaviour from a guest exception.
   [JV] §§2.5–2.11, [Init] §§5.4–5.5 and [Ops] §6 are `official` for common JVM semantics.
   CLDC restrictions take precedence. No desktop library or opcode is inferred.
3. **Numbers.** Use integer-backed [T2] with Java rounding, subnormals, signed
   zeros, infinities, conversion saturation and canonical NaNs for the bit
   conversion methods [Float], [Double]. Test unordered compare directions
   and truncating `frem`/`drem` as distinct from IEEE nearest-quotient
   remainder [Ops] §6. No host math library, implicit fusion or contraction.
   Save the 48-bit state per `Random`. Its no-argument seed uses the guest
   clock [Random] (`official`). No host entropy.
4. **Allocate.** Apply ADR-0071 §2.1 and ADR-0062 §10 to each allocator
   arena. Bind capacity in machine identity. Start at zero in every power-on
   profile. Keep the allocation table in scalars or a separate small block.
   Derive free ranges from that table alone. Write no header into free space.
   Choose the lowest address that fits. Assign generation-checked handles
   and a monotonic allocation serial for stable default identity hashes.
   Java overrides still dispatch normally. Account separately for live
   headers, arrays, stacks and native backing stores and expose consistent
   `Runtime.freeMemory` and `totalMemory`.
   [Object] `hashCode` and [Runtime] define the public contract (`official`).
5. **Collect.** At an allocation failure or explicit collection request,
   suspend mutators at an instruction boundary. Mark in stable root and field
   order from statics, class initialization, interned roots, live frame slots,
   native continuations, held monitors, blocked threads, queued callbacks
   and retained UI/media objects. Handle weak referents separately [WeakReference].
   Clear weak-only links before sweeping in slot order. Zero each dead range
   with bounded, tick-charged block fills before releasing its allocation
   record or returning from free. Preserve the clearing cursor and reserved
   range if cut partway. Retry a failed allocation once, then raise the
   guest memory failure with reserved exception space. Charge each scan and
   save the worklist, phase and pending allocation. Clock, input and audio
   edges still occur. Never consult host memory pressure or hash iteration order.

### Time, concurrency and cuts

**Proposed timebase v1.** Reuse the `Ngp` domain's 12,288,000 ticks/s
[T3], as [ADR-0051 §2](../../adr/0051-wonderswan-family.md) does. Reuse
the grid alone. A millisecond is 12,288 ticks, an output pair at 48 kHz is
256, and a 60 Hz frame step is 204,800 ticks or 800 pairs. These are exact
integer divisions. The frame rate is a sampling policy. It says nothing
about how often a MIDlet paints or how many bytecodes a handset executes.

- **Clock.** [System] `currentTimeMillis` counts from the UTC epoch
  (`official`). Follow [ADR-0069 §2 Q2–Q3](../../adr/0069-session-clock.md).
  Take the recorded civil second as UTC with zone zero at tick zero. Add
  whole elapsed milliseconds by integer division, retaining the subsecond
  phase. Save clock and phase. A recorded clock edit changes calendar time,
  never a relative sleep. A host pause advances nothing. Check wide products,
  due dates and the next edge before narrowing. Stop with a diagnostic at
  the representable horizon, never wrap a deadline into the past.
- **Cost.** Version integer costs for each opcode and bounded part of an
  API call, including copied bytes, painted pixels, parsing and GC. Each
  executable step consumes at least one tick. For bring-up use one tick per
  simple operation and a positive base plus per-unit charges for bulk work.
  These are synthetic test values. Pin workload traces before calibration.
  Never derive guest speed from host elapsed time.
- **Cut rule.** Following [ADR-0002 §§0, 8](../../adr/0002-timebase-and-scheduling.md)
  and ADR-0062 §5, execute starts strictly before the requested cut. Each
  part commits its defined effects once at its start and records the next
  free tick. Save any remaining work as data before calling guest code.
  An atomic operation can stage work privately, then publish in one step.
  A cut during the charge sees the committed step and its busy-until tick.
  A blocked VM jumps only to the earliest pending edge or cut. A spin loop
  still spends ticks.
- **Output at a cut.** For a frame step [A, B), return the field from the
  last completed post strictly before B. This is a pure read of state at
  the closing cut. The call ending at B delivers it once. Audio pairs have
  timestamps divisible by 256 in [A, B). The pair at B belongs to the next
  interval. A debugger cut inside a step does not close the field.
- **Same tick, tie revision 1.** Sample due audio from pre-edge state.
  Apply accepted host changes first, in acceptance order (ADR-0002 §3.6
  rule 5, ADR-0003 §10), including input, lifecycle and recorded clock
  edits (ADR-0069 §4 A5–A7, tag 45). Reevaluate outstanding absolute dates
  against the edited calendar. Keep relative deadlines unchanged. Queue
  audio completions in player-ID order, then expired deadlines by due tick
  and registration serial. Only then dispatch the next VM step. This
  distinguishes pre-edge audio sampling from the callback queue mutation.
  A wait expiring on the tick of `notify` has left the wait set already.
- **Green threads.** One virtual CPU. Yield or block cooperatively and
  preempt at the first step boundary after a charged quantum (initial test
  value 1 ms). Pick the highest runnable priority, FIFO within it. A newly
  ready higher priority preempts at the next boundary. On yield or quantum
  expiry, requeue behind peers awakened that tick. Save remaining budget
  on higher-priority preemption and on every cut. Include UI and Timer
  workers. Log starvation and deadlocks. Host load never affects priority.
- **Monitors.** Store owner, recursion depth, entry queue and wait set per
  monitor. `synchronized` methods lock the receiver or class and unwind on
  normal or exceptional return. `wait` checks ownership, releases that
  monitor fully, and restores depth after reacquisition. Only zero total
  duration waits indefinitely. For valid `wait(millis, nanos)` round a
  positive fractional millisecond up in this profile. Use FIFO for entry
  and reacquisition, with no barging. Choose the oldest waiter for
  `notify`. Move all in order for `notifyAll`. Neither transfers ownership.
  Timeout and interrupt also require reacquisition before return or
  throwing. Serialize removal once by wait generation. Preserve interrupt
  and pending exception state.
- **Sleep and tasks.** `Thread.sleep` retains locks. Schedule a positive
  delay from the current tick, reject negative delays and model zero as a
  yield. `join` waits for termination. CLDC 1.1 owns clock and queue
  primitives. For this configuration `top-midp` supplies `java.util.Timer`
  and `TimerTask` [Timer]. A timer has one sequential worker.
  Fixed-delay repetition uses actual start, fixed-rate uses the previous
  scheduled deadline and can catch up. Serialize cancellation, task being
  executed and pending invocations. Use calendar time for absolute dates
  and elapsed ticks for relative delays.

The APIs above are `official` in [Thread] `sleep`, `join`, `yield`, [Object]
`wait`, `notify`, `notifyAll`, [Timer] `schedule` and `scheduleAtFixedRate`,
and [JV] §2.11.10 and [Ops] §6. FIFO, quantum, zero-sleep choice, cost, clock-edit
policy for outstanding dates and tie order are model decisions. Handset
values remain `unknown`.

**Worked cut.** A step starting at tick 204,798 costs six ticks and publishes
a picture. The first `run_frame` closes [0, 204,800) at 204,800. It delivers
that picture and 800 pairs at ticks 0, 256, …, 204,544. The checkpoint
holds 204,804 as the next possible VM start. Resuming at 204,800 takes
the next interval's first audio sample and applies that tick's events.
It never emits the previous field again. In a separate run with the VM
free, a post starting at 204,800 first appears at 409,600. Compare both
with single steps and cuts immediately before, at and after the boundary.

## 4. What a running game observes

### Lifecycle, keys and paint

**Lifecycle.** Construction leaves a MIDlet paused. A successful `startApp`
makes it active. A transient start failure can leave it paused for retry.
`pauseApp` asks it to release shared resources. Track self-notification,
requests to resume and manager callbacks separately. A conditional destroy
can be refused. An unconditional destroy is terminal even if cleanup fails.
Do not invoke cleanup again after `notifyDestroyed`. [MIDlet] state
descriptions and the six lifecycle methods are `official`. Model the
manager as a serialized state machine. Record guest suspend/resume
separately from freezing emulation. Save foreground display and in-flight
callbacks. Never let a host window callback re-enter the VM.

**Input.** Following [ADR-0067 §§2, 10](../../adr/0067-keypads-and-keyboards.md),
declare 0–9, star, pound and left/right softkeys as one keypad on the console.
Use `Keys` (tag 44) for the held set, derive changes in declared order,
releases first, repeat from guest time. Use [ADR-0065 §§2–4, 9](../../adr/0065-controls-pointers-and-vibration.md)
for D-pad, fire and a single `Contact` pointer (tag 5) on port 0. The host
pointer route skips the console path [T7]. Present both orientations
upright. Resolve scaling and letterboxing once in the runtime [T8]. A
rotated presentation needs the shared inverse transform in ADR-0065 P1.
In the machine map panel coordinates to the current content rectangle and clip.
Queue press, drag and release, synthesize no clicks from a lifted pointer.
Record accepted samples, held state, repeat deadlines and focus transitions.
Sub-cut taps can be lost before sampling. Test the host latch independently
of game-key latching.

For supported [Display] `vibrate` and `flashBacklight` calls, keep the
level and its guest-time expiry in state. Apply the latest retained level
to the host and reassert it after load under ADR-0006 §1.7 and ADR-0065 §8.
Host hardware availability cannot change a guest return value.

**Key semantics.** [Canvas] *Key Codes* and *Game Actions*, and [GC]
constructor and `getKeyStates` are `official`. Standard digit, star and pound
codes are the character values. Keep other codes, game actions, reverse
mapping and softkey command dispatch in the selected profile. Multiple
physical keys may map to one action. Combine held and since-last-poll
press bits. Reading clears only the latter. While hidden report zero.
On show, a held key needs release and a fresh press. Suppression affects
game-key callbacks while shown. Other keys still deliver events.

**Paint rules** (`official` [Canvas] event delivery, `repaint` and
`serviceRepaints`, [Display] `callSerially`, [GC] `flushGraphics`).

| Request | Proposed machine action |
| --- | --- |
| `repaint` | Ignore invisible or empty regions. Clip, union pending damage and enqueue a paint. Give each batch a generation. Snapshot the damage at dispatch, keeping damage raised by the callback for another turn. |
| `serviceRepaints` | Return if hidden or clean. Otherwise wait for the pending generation's paint to return. Permit the specified nested paint during an event callback via a saved continuation. Park a non-UI caller, retaining its locks. Diagnose a real lock cycle. Never wait for host display sync. |
| `callSerially` | Run callbacks once, FIFO, after paints pending when enqueued. Preserve that generation barrier even as new damage arrives. Serialize ordinary LCDUI callbacks. |
| `GameCanvas` | Give each instance its own initially white buffer at maximum dimensions. A successful flush copies only the visible intersection before returning. Preserve the source. Hidden, empty or unserviceable requests copy nothing. A flush and a paint both publish through the same guest display. |

**2D work.** Implement clip, translation, anchors, image mutability, alpha,
PNG decode and text measurement in guest coordinates [Graphics], [Image],
[Font] (`official`). Use versioned, reproducible glyph metrics. Preserve a
sprite's reference pixel across transforms and distinguish frame sequence,
bounding-box and opaque-pixel collision tests [Sprite]. Tile index zero is
empty, positive indices select static tiles and negative ones select
animated indirections [Tiles]. Layer zero is nearest the viewer [Layers].
Test overlapping layers under a scrolled view. These game-package rules
are `official`.

**Presentation.** Under [ADR-0063 §§5–6, 12](../../adr/0063-video-frame-contract-views-interlace-rasters.md),
freeze progressive panel geometry at launch. Request a display `SourceId`
with `PixelLayout::Rgb888` for the canonical output. For narrower RGB
channels repeat each channel's high bits to fill eight, as in ADR-0062
§7.3. Keep the original precision for guest reads. A title bar, command strip,
full-screen change or `sizeChanged` affects the drawable rectangle inside
it. Preserve the last completed post. Each grid edge emits the last picture
strictly before it, starting from a defined blank. Even with zero posts,
emit a complete aligned field and its canonical digest. Only the session
can report `Duplicate` by construction since its last software delivery.
On restore deliver a whole picture. Never let a repaint, audio callback or
host refresh increment rewind's frame count.

### RMS and managed state

**RMS contract.** [RMS] class description, `openRecordStore`, `addRecord`,
`getVersion`, `getLastModified` and [Enumeration] (`official`). A store is
named by vendor, suite name and case-sensitive store name. Suite entries
share it. Access by other suites requires explicit sharing in MIDP 2.0.
Individual operations are synchronous and atomic. IDs begin at one,
increment on each add and survive holes. A mutation advances the version
and uses the guest millisecond clock. Persist the next ID, version,
timestamp, mode, record lengths and bytes. Preserve open counts, listeners,
filters, comparators and enumeration cursors in VM state.

**Mapping proposal.** Declare one content-owned `rms` medium on `program`,
family format, generated empty image, bounded size and no separate clock
part. This follows the private package precedent in
[ADR-0070 §§2.2–2.5, 2.10–2.11, 3.1](../../adr/0070-save-media.md).
Keep a canonical versioned directory sorted by store name and ID in
`Durable` memory. Bound every length and quota debit. Stage a mutation,
publish once and dispatch listeners in registration order outside the
commit. Allocation or quota failure leaves IDs, version and data intact.
Only the session writes confirmed images. A speculative branch never
writes disk. Bind non-initial images in movie `durable` rows.

This first single-installation model deliberately isolates JAR hashes.
An upgrade with different bytes starts a separate save even for the same
vendor/name. Cross-suite sharing, removal and migration require an explicit
installation and ownership design before advertising them. Never merge by
display name. Loading a file with different save data detaches the working
image, preserving the confirmed save until explicit keep with backup.
In-session rewind follows retained lineage without detachment.

**Checkpoint inventory** under [ADR-0003 §§2–7, 10](../../adr/0003-state-model.md),
[ADR-0042 §2.4](../../adr/0042-movie-container.md) and
[ADR-0071 §§2–8](../../adr/0071-large-states.md).

| Category | Required representation |
| --- | --- |
| Binding before load | Media and effective boot values from §2, fitted limits, execution profile, personality, behaviour epoch, cost, clock-grid and tie revisions, fonts and instrument bank digests. Session clock start is input. Mutable RMS bytes are state. |
| VM | Fixed-size paged arenas and typed scalars. Save object and array contents, handles and generations, allocation table, hash serials, GC, intern pool, class statics, initialization and resolution state, exceptions, stacks, monitors, scheduler and native continuations. |
| Peripherals | Lifecycle, timers, event serials and queues, input latches, damage, current and pending paint, image and framebuffer bytes, last post, RMS working image and transaction, decoder, synthesizer and 3D state from §5. |
| Derived only | Rebuild immutable class decode caches and resource indexes from the matched package. Retain all costs and guest-observable resolution failures. No host pointers, thread handles, wall time, file handles or graphics objects in a checkpoint. |

Validate lengths, IDs, allocation bounds and overlaps, generations, queue
membership, reference types and continuations **before** mutation.
Use in-memory `Slot` for internal cuts, including the shared rewind mirror
with page stamps and undo records. Use `File` for user saves and movie
anchors. Preserve continuations at any canonical cut. Follow ADR-0003's v1
user policy of waiting for a frame boundary. Its §10 separately describes
partial output at an internal mid-frame cut. Under ADR-0071 §8 the runtime
seals disk slots longer than 1 MiB in `TOPZ`. Other disk slots stay `TOPS`.
Movie anchors remain plain. Append changed layouts in `schemas/j2me.lock`
or `schemas/shared.lock`, bump chunk version or behaviour epoch as applicable
and pin standalone identity tests.

**Qualification.** Two 360×640 32-bit images alone require 1,843,200 bytes
before heap or depth buffers. Use total block capacity, including empty
arenas. At up to 4 MiB default rewind to ten seconds. Above it default to
off until the ADR-0071 §5.5 row passes, then ten seconds. Users can opt in
under the runtime guards. Publish measurements in the family header for
at least 1,200 fields in play on both x86-64 and ARM64. Require p99 capture
at most 5% of a field and at least five seconds in 512 MiB. Separately
apply ADR-0003 §11 and ADR-0071 §7 to speculation. Above 4 MiB offer at
most one frame of run-ahead after qualification. Greater depth needs a
second slot and its own measurement. Require eight replayed frames in one
display interval for rollback. Include save, load, advances and presentation
at p99 on both hosts.

## 5. Media and software 3D

### Audio

MIDP 2.0 provides a compatible audio subset. WAV support is conditional
on sampled audio. The Mobile Media API (MMAPI) adds capability-dependent
controls. Query content types and protocols and model failures for
unsupported combinations.
Do not infer a decoder list from a JSR number. [Media] scenarios 2–3,
[Manager], [Player], [Listener], [Tone], [135] and [MM] are `official`.

1. **Control.** Implement the Player states unrealized, realized, prefetched,
   started and closed. Model implicit transitions, stop, resource release,
   seek, loop counts and asynchronous callbacks. Keep media time in
   microseconds with a saved fractional remainder. Test end-of-media,
   listener reentry and close at the same tick.
2. **Sequences.** Reuse [T4] for Standard MIDI File formats 0 and 1.
   Keep track positions, tempo and fractional time. Merge due events in
   stable order. Implement channel program, bank, volume, sustain and
   pitch state. Handle SP-MIDI's limited polyphony policy separately [SP].
   Validate ToneControl version, tempo, resolution, blocks and repeats
   before scheduling. Reject invalid or excessive expansion. Nokia sound
   and ToneControl need separate parsers.
3. **Synthesis.** Build an original integer voice engine, initially with
   synthetic waveforms. Define a finite voice budget, deterministic
   stealing by release status, age and voice ID, fixed-point envelopes,
   interpolation and clipping. Optional SoundFont 2 support would parse
   sample loops, presets, zones, generators and modulators [SF]. Require
   independently cleared bank data, hash it into identity and fail a
   mismatch. No bundled SoundFont, platform MIDI synthesizer, downloaded
   music, GPL dependency or silent fallback to a host player.
4. **Samples.** Start with bounded RIFF/WAVE PCM parsing [Wave]. Qualify
   MP3 via [T5]. Treat AMR framing [AMR] and its speech decoder as separate
   work. Advertise only tested variants. Store decoder history, source
   cursor, resampling remainder, channel state, envelopes, loop and event
   queues. At 48 kHz advance a source by its rate divided by 48,000 with
   the integer remainder carried. Accumulate in a wide signed mixer, then
   round and saturate once. A muted host still advances the mixer.

### Two renderers at the API boundary

**M3G 1.1** ([184], [G3], `official`). Scene graphs and immediate draws
share a single `Graphics3D` context. Bind a Graphics or Image2D target and
release it before resuming 2D use. Test both direct and retained rendering,
camera, lights, animation, skinning, morphing and texture state. The API
specifies OpenGL 1.3 rasterization defaults and accuracy limits. It leaves
room for different internal representations. Validate M3G sections,
compression, checksums and object references. Resolve external references
only inside the admitted package with cycle, recursion and byte bounds.

**Mascot Capsule v3** ([Micro], `official` API mirror, [H] `single-source`
vendor attribution). Keep Figure, ActionTable, pose, texture, layout,
lighting and transform state separately. The affine rotation unit is
1/4096 turn. Distinguish immediate `drawFigure` from work queued by
`renderFigure` for `flush`. Verify MBAC and MTRA resource revisions and
arithmetic on synthetic fixtures before enabling loaders. The Java API
alone does not settle those file layouts or pixel rules.

**Proposal.** Start with serial software rendering under
[ADR-0068 §§2–4, 6](../../adr/0068-rendering-numbers-threads-and-gpu.md).
Use [T2] for floating-point vertices and integer arithmetic for fixed
transforms. Specify clipping, winding, pixel coverage, depth ties, texture
sampling, alpha and blending per API. Preserve specified order, use a
stable submission serial for unspecified ties and publish to the bound
guest image. Save bindings, command cursor, mutable vertices, texture,
colour and depth memory and in-progress draws. Reuse [T6] through the
machine only where parity tests demonstrate matching rules. If a reused
component uses `top-hostfloat`, require ADR-0068 §2.3's `FloatMode` checks
at session start, run entry and exit, and each worker batch. Suppress
invalid results and stop on failure. Check GLES 1.x coverage separately
for each API. GPU presentation must never
determine readback, collision, canonical pixels or completion time.

## 6. Decisions needed before integration

The [ADR index](../../adr/README.md) records ADR-0001 as unpublished and
reserves 0073 for the OS layer. Neither is an available specification in
this checkout. [ADR-0056 §§1–3](../../adr/0056-saturn-family.md) is a useful
family assembly precedent. [ADR-0011](../../adr/0011-sh2-performance-baseline.md)
pins an SH-2 workload. Borrow its measurement discipline without importing
its performance targets. The issue numbers below identify shared work.
An accepted rule does not establish that the implementation is complete.

| Shared decision | J2ME action or remaining gap |
| --- | --- |
| [#3417](https://github.com/Tower-of-Power/topemu/issues/3417), ADR-0062 §§1–4 | Request a family ADR and extend the OS component discussion to a managed VM. Agree on versioned costs, substitutions, no firmware by design, refusal on mismatch and integrity reporting. Layer declarations already exist. Do not invent a private integrity category. |
| ADR-0066, ADR-0077 | Approve the ordered program and optional descriptor media, property digest, fact fields and effective boot encoding. Exercise identical JARs with different descriptors and library lookup by digest. Allocate permanent tags only with the guardian. |
| [#3341](https://github.com/Tower-of-Power/topemu/issues/3341), [#3321](https://github.com/Tower-of-Power/topemu/issues/3321) | Exercise the shared keypad, fixed controls and contact pointer together. Validate orientation and simultaneous transitions through the movie wire. A demonstrated need for sub-cut edges would require a shared change. |
| [#3230](https://github.com/Tower-of-Power/topemu/issues/3230), ADR-0063 §§5, 12 | Use the accepted post rule. Prove 640 portrait rows, per-launch AV bounds, partial flush, repeat after skipped video and restore. Dynamic orientation within a run needs a separate mapping decision. |
| [#3388](https://github.com/Tower-of-Power/topemu/issues/3388), ADR-0071 | This is general large-state work. Add managed-heap workloads, dirty-page and latency measurements. No VM-specific wire format assumed. |
| ADR-0070, [ADR-0041 §§1–2](../../adr/0041-pluggable-connections-mega-drive.md), [ADR-0040](../../adr/0040-multi-machine-bench.md) | Private RMS first. Shared installations and a Bluetooth peer need separate ownership and connection designs. A future link models discovery, delay, failure and ordered packets in guest time with both endpoints saved. No live host radio. |

## 7. Risk register

Every observation below has confidence `unknown`. The identifiers are local
research labels. No J2ME range was present in [RANGES](../../unknowns/RANGES.md).
Reserve one in M0, then follow the [ledger rules](../../unknowns/README.md)
for unresolved behaviour only. Keep product choices in the ADR. No workaround
without [registration](../../process/HACKS.md).

| ID and impact | Unsettled behaviour | Discriminating probe and interim limit |
| --- | --- | --- |
| R1 high | Legacy class versions, preverification and optional linkage differ across targets [30], [139], [Pre]. | Mutate one class feature at a time. Compare rejection stage and caught failure. Admit only the sourced matrix. |
| R2 high | Throughput, timer granularity, priority starvation and monitor ties [Thread], [Timer]. | Record a spin loop, two contenders and simultaneous deadlines per model. Keep the synthetic schedule versioned. |
| R3 high | Effective heap, allocation overhead, GC cadence, weak references and reported free bytes [Runtime]. | Sweep array sizes around failure. Save mid-sweep and compare allocation IDs on replay. Publish synthetic limits only. |
| R4 high | Direct pixel formats, font metrics, softkey routing, flush blocking and repaint reentry [VM], [Size], [Canvas]. | Exercise strides, clipped fonts, held keys on show and lock inversion. Record panel, UI mode and callback order. |
| R5 high | RMS overhead, update preservation, sharing and enumeration order [RMS]. | Fill to quota, delete, reopen, change suite bytes, compare permissions and IDs. Keep upgrades isolated pending evidence. |
| R6 medium | Polyphony loss, simultaneous effects, mixer gain and end-event ordering [Mix], [RB]. | Compare synthetic overlapping voices, a muted channel and a loop boundary. Report substitutions and disabled formats. |
| R7 high | M3G precision and buffer preservation, Mascot resource variants and queued-state capture [G3], [Micro], [MC]. | Mutate pose after queuing, share an edge between triangles, restore before flush and read back pixels. Limit claims per API and version. |
| R8 medium | Binary formats and observable call differences among Vodafone, DoJa and Micro3D [J], [Micro]. | Test equivalent synthetic scenes with each API. Keep catalog frequency in the survey and scope decisions in the ADR. |

## 8. Sources and reference policy

### Official texts and API locators

- Configuration and profile releases are [JSR-30][30], [JSR-37][37],
  [JSR-139][139] and [JSR-118][118]. The [2.1 change log][MR] is the JCP
  maintenance review of 7 April 2006, p. 1. Treat CLDC 1.1.1 separately
  from the [1.1 API][C]. Check each applicable distribution, compatibility
  and trademark licence before shipping. A public specification page
  supplies evidence only. No RI, TCK, SDK library or certification claim.
- The [CLDC 1.1 API][C] supplies the named classes and methods in §3.
  [JVM structure][JV], [initialization][Init] §5.5 and [instructions][Ops]
  §6 are the Java SE 8 VM specification, used only for shared semantics.
  [Pre] is Guardsquare's manual, *Preverification Options*, `-microedition`.
- The [MIDP 2.0 API][M] supplies [suite installation][Suite], [lifecycle][MIDlet],
  [Canvas][Canvas], [Display][Display], [GameCanvas][GC], [RMS][RMS],
  [Timer][Timer] and the [media subset][Media]. [JAR] is Oracle's JAR
  File Specification, *Name-Value pairs and Sections*.
- [JSR-135][135], [JSR-184][184], [JSR-75][75] and [JSR-82][82] identify
  the optional packages. [SP] is the MIDI Association's scalable polyphony
  overview. [Wave] covers RIFF chunks. [AMR] is RFC 4867 §5. [SF] is the
  preliminary SoundFont 2.01 technical specification, §§3–4, 6–8, printed
  pp. 14–19 and 25–51. These are format references only.

**Archived Javadoc.** [Archive] pins the mirror at
`fbfdfed7009369b6bf7a5cce39b8a13f178c2c69`. Paths below start at `docs/`.
Line ranges refer to the raw HTML. `official` covers the documented API,
not conformance by a particular handset. The mirror has no independent
vote. Read the notices for each collection.

| Key | Exact location |
| --- | --- |
| [N] | Nokia UI API 1.1, `com/nokia/mid/ui/FullCanvas.html:92–105`, `DirectGraphics.html:123–159,388–437` and `com/nokia/mid/sound/Sound.html:94–106`. |
| [V] | [Siemens][V] `com/siemens/mp/game/package-summary.html:95–140`, [Samsung][VS] `com/samsung/util/package-summary.html:79–98`, [Motorola][VMo] `com/motorola/game/package-summary.html:48–84`. |
| [J] | Vodafone VSCL 1.0/1.1 `com/vodafone/v10/graphics/j3d/package-summary.html:50–118`, [DoJa 5.1][DoJa] `overview-summary.html:159–164` and `com/nttdocomo/ui/IApplication.html:86–111`. |
| [MM] | MMAPI 1.2, `javax/microedition/media/Manager.html:193–207,503–508`, `control/MIDIControl.html:104–130`. [FileConnection][FC] lines 76–110, [DiscoveryAgent][Discovery] lines 99–129. |
| [G3] | M3G 1.1, `javax/microedition/m3g/package-summary.html:95–232,244–257,322–403`, `Graphics3D.html:97–106,144–175`, `Loader.html:96–125`, `file-format.html` §§4–8, 10.2. |
| [Micro] | Mascot Capsule `com/mascotcapsule/micro3d/v3/`, `Graphics3D.html:95–101,1710–1770`, `Figure.html:95–101,301–310`, `ActionTable.html:95–98`, `AffineTrans.html:995–1004`. |

### Proposed rows for the clean-room reference table

**Pending approval.** Use the relevant edition of the spec first. In
unspecified areas compare the same project-authored probe with fixed
profile, build, input and options. Record trace differences with exact
locations and confidence. Agreement needs independent accuracy evidence.
Once a row is approved, use its primary on disagreement and tag that test
`single-source`. Avoid host scheduling, rendering and bank defaults as
timing or fidelity oracles.

| Scope | Proposed reference | Then compare with |
| --- | --- | --- |
| CLDC bytecode, verification, exceptions | JSR-30/139, then [SquirrelJME][SQ] for overlapping VM behaviour only | [FreeJ2ME][F] and [J2ME Loader][L] for application outcomes. Neither establishes a KVM cycle count. |
| MIDP LCDUI, RMS, Nokia UI and media | JSR-37/118/135 and Nokia docs, then [J2ME Loader][L] | [FreeJ2ME][F] for common calls and named handset probes for disputed limits |
| M3G and Mascot v3 | [G3] and [Micro], then [J2ME Loader][L] | [JL-Mod][JL] shares Loader's lineage. Agreement counts as one voice. Seek an independent handset capture. |

**Pins and licence findings** (`single-source`, each project's declarations).
Only documentation, notices, metadata and public reports were used. No
implementation code, constants tables, tests or media are proposed for
import. The terms of an emulator do not license a title or a sound bank.

| Project and revision | Evidence and limits |
| --- | --- |
| [FreeJ2ME][F] `eb4ac87e9a0b212ba701691eb67ee4892b2b1173` | `LICENSE:1–12,43–48` GPL-3.0-or-later with a separate ASM notice. `README.md:5,78` describes Java-based frontends. Compare outcomes only. |
| [J2ME Loader][L] `4c6da8438d9226973820b3de902f35efc225d952` | `README.md:6–8,22–25,37–40` and `LICENSE:1–4` Apache-2.0. Android environment. Credits JL-Mod for Mascot and sound bank work. |
| [JL-Mod][JL] `f723a190c0bdb44b31c3bc0ead6f8665c7ea517d` | `LICENSE:1–4` Apache-2.0. `README.md:6,23–27,38–41` identifies the fork, bank limits and mixed-rendering issue. One lineage with Loader. |
| [SquirrelJME][SQ] `14c99901f6ead98c590b4c8fe381100dd0dedb9d` | `readme.mkd:67–71,239–253` MPL-2.0 source, separate font and third-party notices. Targets Java ME 8 and describes incomplete coverage. [H] identifies HI Corporation. |
| [KEmulator nnmod][K] `dac2737f5ec520f74ae222df5caf0f453d82f3e7` | `README.md:1–2,87–95` describes decompilation and mixed upstream sources. No project-wide licence found in the root. Exclude from primary and independence counts. Public feature claims only. |

[Size] is a secondary reproduction of the Nokia attribute description,
entry `Nokia-MIDlet-Original-Display-Size`. [P] is a comparison of proposed
sizes against FastEmu's documented profiles, `docs/settings.md:51–63` at
`4a09680dc2165cf0d64c168f3058758a3de9b773`. Both are `single-source`.

**TopEmu code references** at `34fae6dddc09aebd9e27c32ef57a6676b628dbb6`.
These are readings of existing interfaces, with no J2ME integration tested.

| Key | File and lines |
| --- | --- |
| [T1] | `crates/top-content/src/facts.rs:1–27`, typed family projections and evidence |
| [T2] | `crates/top-softfloat/src/lib.rs:2–39`, binary formats, rounding and conversion |
| [T3] | `crates/top-time/src/lib.rs:60–70,788–805`, domain, rate and sample period |
| [T4] | `crates/top-smf/src/lib.rs:2–18`, sequence timing only |
| [T5] | `crates/top-mpeg1-audio/src/layer3.rs:2–12`, MP3 state between calls |
| [T6] | `crates/top-gles1/src/lib.rs:2–36`, pipeline, memory, raster and readback |
| [T7] | `crates/top-runtime/src/input/declared.rs:2000–2017`, pointer routing |
| [T8] | `crates/top-gfx/src/viewport.rs:77–108`, mapping to active coordinates |

[30]: https://jcp.org/en/jsr/detail?id=30
[37]: https://jcp.org/en/jsr/detail?id=37
[75]: https://jcp.org/en/jsr/detail?id=75
[82]: https://jcp.org/en/jsr/detail?id=82
[118]: https://jcp.org/aboutJava/communityprocess/mrel/jsr118/index.html
[135]: https://jcp.org/en/jsr/detail?id=135
[139]: https://jcp.org/en/jsr/detail?id=139
[184]: https://jcp.org/en/jsr/detail?id=184
[MR]: https://jcp.org/aboutJava/communityprocess/maintenance/jsr118/JSR_118_MR2_Changelog.pdf
[C]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/overview-summary.html
[M]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/overview-summary.html
[JV]: https://docs.oracle.com/javase/specs/jvms/se8/html/jvms-2.html
[Init]: https://docs.oracle.com/javase/specs/jvms/se8/html/jvms-5.html
[Ops]: https://docs.oracle.com/javase/specs/jvms/se8/html/jvms-6.html
[Pre]: https://www.guardsquare.com/manual/configuration/usage
[JAR]: https://docs.oracle.com/javase/8/docs/technotes/guides/jar/jar.html
[Float]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/Float.html
[Double]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/Double.html
[WeakReference]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/ref/WeakReference.html
[Thread]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/Thread.html
[Object]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/Object.html
[Runtime]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/Runtime.html
[System]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/lang/System.html
[Random]: https://docs.oracle.com/javame/config/cldc/ref-impl/cldc1.1/jsr139/java/util/Random.html
[Suite]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/midlet/package-summary.html
[MIDlet]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/midlet/MIDlet.html
[Canvas]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Canvas.html
[Display]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Display.html
[Graphics]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Graphics.html
[Image]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Image.html
[Font]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/Font.html
[Game]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/game/package-summary.html
[GC]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/game/GameCanvas.html
[Layers]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/game/LayerManager.html
[Sprite]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/game/Sprite.html
[Tiles]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/lcdui/game/TiledLayer.html
[RMS]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/rms/RecordStore.html
[Enumeration]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/rms/RecordEnumeration.html
[Media]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/media/package-summary.html
[Manager]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/media/Manager.html
[Player]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/media/Player.html
[Listener]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/media/PlayerListener.html
[Tone]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/javax/microedition/media/control/ToneControl.html
[Timer]: https://docs.oracle.com/javame/config/cldc/ref-impl/midp2.0/jsr118/java/util/Timer.html
[Archive]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs
[N]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Nokia_UI_API_1_1
[V]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Siemens_API
[VS]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Samsung_API_1_0
[VMo]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Motorola_Gaming_API
[J]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Vodafone_API_1_0
[DoJa]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/DoJa_5_1
[MM]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/jsr135
[G3]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/jsr184
[Micro]: https://github.com/nikita36078/J2ME_Docs/tree/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/Mascot_Capsule_API
[FC]: https://github.com/nikita36078/J2ME_Docs/blob/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/jsr75/javax/microedition/io/file/FileConnection.html#L76-L110
[Discovery]: https://github.com/nikita36078/J2ME_Docs/blob/fbfdfed7009369b6bf7a5cce39b8a13f178c2c69/docs/jsr82_1.1.1_javadoc/javax/bluetooth/DiscoveryAgent.html#L99-L129
[H]: https://github.com/SquirrelJME/SquirrelJME/blob/14c99901f6ead98c590b4c8fe381100dd0dedb9d/modules/vendor-api-mascot-capsule-3d/build.gradle#L11-L15
[SP]: https://midi.org/scalable-polyphony-midi-sp-midi
[Wave]: https://learn.microsoft.com/en-us/windows/win32/xaudio2/resource-interchange-file-format--riff-
[AMR]: https://www.rfc-editor.org/rfc/rfc4867.html#section-5
[SF]: https://www.synthfont.com/SFSPEC21.PDF
[Size]: https://wupp.cc/2011/02/20/nokia-jad-and-jar-manifest-attributes/
[P]: https://github.com/fzn0x/FastEmu/blob/4a09680dc2165cf0d64c168f3058758a3de9b773/docs/settings.md#L51-L63
[List]: https://github.com/woesss/JL-Mod/issues/68
[VM]: https://github.com/nikita36078/J2ME-Loader/issues/802
[Si]: https://github.com/nikita36078/J2ME-Loader/issues/779
[RB]: https://github.com/nikita36078/J2ME-Loader/issues/490
[Mix]: https://github.com/nikita36078/J2ME-Loader/issues/491
[Sam]: https://github.com/nikita36078/J2ME-Loader/issues/1033
[M3]: https://github.com/nikita36078/J2ME-Loader/issues/1018
[MC]: https://github.com/woesss/JL-Mod/issues/151
[BT]: https://github.com/nikita36078/J2ME-Loader/issues/709
[DJ]: https://github.com/nikita36078/J2ME-Loader/issues/937
[F]: https://github.com/hex007/freej2me/tree/eb4ac87e9a0b212ba701691eb67ee4892b2b1173
[L]: https://github.com/nikita36078/J2ME-Loader/tree/4c6da8438d9226973820b3de902f35efc225d952
[JL]: https://github.com/woesss/JL-Mod/tree/f723a190c0bdb44b31c3bc0ead6f8665c7ea517d
[SQ]: https://github.com/SquirrelJME/SquirrelJME/tree/14c99901f6ead98c590b4c8fe381100dd0dedb9d
[K]: https://github.com/shinovon/KEmulator/tree/dac2737f5ec520f74ae222df5caf0f453d82f3e7
[T1]: ../../../crates/top-content/src/facts.rs#L1-L27
[T2]: ../../../crates/top-softfloat/src/lib.rs#L2-L39
[T3]: ../../../crates/top-time/src/lib.rs#L788-L805
[T4]: ../../../crates/top-smf/src/lib.rs#L2-L18
[T5]: ../../../crates/top-mpeg1-audio/src/layer3.rs#L2-L12
[T6]: ../../../crates/top-gles1/src/lib.rs#L2-L36
[T7]: ../../../crates/top-runtime/src/input/declared.rs#L2000-L2017
[T8]: ../../../crates/top-gfx/src/viewport.rs#L77-L108
