<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0078 — Auxiliary-screen parts: docked screen, speaker, buttons and undocked handoff

- Status: Accepted, 2026-12-26, by the architecture guardian under the owner's delegation
- Date: 2026-12-26
- Deciders: the owner, with acceptance delegated to the architecture guardian
- Inputs: #3302, epic #3062; Dreamcast plan decision D14 and gap G5
  (`docs/research/dc/plan.md`), `docs/research/dc/README.md`,
  `docs/research/dc/maple.md`, `docs/research/psx/README.md`,
  `docs/research/psx/plan.md`; [ADR-0002](0002-timebase-and-scheduling.md),
  [ADR-0003](0003-state-model.md), [ADR-0005](0005-presentation-enhancement-integrity.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0040](0040-multi-machine-bench.md),
  [ADR-0041](0041-pluggable-connections-mega-drive.md) §2.1,
  [ADR-0042](0042-movie-container.md),
  [ADR-0060](0060-dreamcast-family.md),
  [ADR-0063](0063-video-frame-contract-views-interlace-rasters.md) (§2, §9, §12.4),
  [ADR-0065](0065-controls-pointers-and-vibration.md),
  [ADR-0067](0067-keypads-and-keyboards.md),
  [ADR-0069](0069-session-clock.md),
  [ADR-0070](0070-save-media.md),
  [ADR-0074](0074-screen-overlay.md)
- Amends: [ADR-0006](0006-frontend-core-contract-and-video-backends.md) §1.2
  (optional `CoreSession::aux` host boundary for docked auxiliary-screen parts)
- Number: 0077 is reserved by open PR #4732 (#3379).

Code references are repository-relative and were read at `fd4f35754`. Nothing
here was compiled or run locally on macOS; compilation and tests are verified
on GitHub Actions.

## Context

Some console peripherals carry their own display, speaker and buttons while
plugged into a controller or memory-card socket, and can also run standalone
when undocked:

- **Dreamcast Visual Memory Unit (VMU):** plugs into a controller's expansion
  socket (`DevicePath { port, sockets: [1..=2, 0, 0] }`), owns a 48 × 32
  monochrome LCD with 4 annunciator icons, a mono piezo sounder, 8 buttons, a
  clock, 128 KiB of flash and a Sanyo LC86K87 processor (`consensus`,
  `docs/research/dc/README.md:185`; Maple LCD/timer/buzzer details `consensus`
  for field layout and `single-source` for US v1.05 firmware behaviour,
  `docs/research/dc/maple.md:184-255`). Up to eight expansion sockets can hold
  units on one console.
- **`PlayStation` `PocketStation`:** a second consumer motivating a
  family-neutral contract. The current `PlayStation` plan scopes docked
  `PocketStation` units to memory-card behaviour only
  (`docs/research/psx/README.md:333`) and defers standalone emulation
  (`docs/research/psx/plan.md:16`, D1). The hardware itself pairs a 32 × 32
  monochrome LCD, piezo speaker, 5 buttons, infrared link and 128 KiB flash
  (`secondary`, not yet researched in `docs/research/psx/`).

Today the kernel has no shared contract for such a part:

- `AvSink` (`crates/top-bus/src/av.rs:390`) carries one `FrameSink` and one
  `AudioSink` per machine; `Field` (`crates/top-bus/src/av.rs:650`) has one
  `SourceId` and one raster interval.
- `FrameSet` / `ViewId` (ADR-0063 §2, `crates/top-bus/src/av/views.rs`) models
  multiple eyes of one synchronous console frame sharing one `FieldInfo`, one
  `SourceId` and one refresh rate. ADR-0063 §9 explicitly leaves a part's own
  screen to #3302.
- The multi-machine bench (ADR-0040) runs independent machines side by side as
  seats. A docked part is not a seat.

*Failing scenario.* A Dreamcast game writes an animated status bitmap to a VMU
plugged into controller port 0, socket 1 (`[1, 0, 0]`), drives its piezo buzzer
via Maple `FT3`, and polls its buttons, while a second VMU sits in port 1,
socket 1. Neither `Field` nor `FrameSet` can carry two independent 48 × 32
surfaces alongside the 640 × 480 Holly raster, mixing the VMU's room-radiated
piezo into AICA's `AUD1` stream would corrupt canonical console audio, and
making the docked VMU a bench seat would break single-session savestates and
Maple bus timing.

## Decision

### 1. Identity and addressing

1. A docked auxiliary-screen part is addressed by its existing
   [`DevicePath`](../../crates/top-bus/src/path.rs) (ADR-0065 §1), never by a
   `ViewId` (ADR-0063 §2) and never by a bench `SeatIndex` (ADR-0040).
   - Example paths: a Dreamcast VMU in controller port `p` (0–3), expansion
     socket `s` (1–2) is `DevicePath { port: p, sockets: [s, 0, 0] }`; a
     `PlayStation` `PocketStation` in memory-card slot `slot` uses that slot's
     `DevicePath` (e.g. `DevicePath::port(slot)` or its family's memory-card
     socket path under #3296).
2. A console may have several auxiliary-screen parts attached at once. Every
   list or drain exposed by a session orders them canonically by `DevicePath`
   (ascending `(port, sockets)`).
3. Hot-plug uses the existing host events: `HostEventKind::Attach` (wire tag
   43, ADR-0065 §7) for parts without save data, and `HostEventKind::Insert`
   (wire tag 46, ADR-0070 §2.4) for parts with durable media such as VMU flash.
   This ADR adds **no new `HostEventKind` tags**.

### 2. Clocked passive unit while docked, standalone machine when undocked

1. **Docked (`top_bus::av::AuxPart`).** A docked auxiliary-screen part is a
   **clocked passive unit** in the sense of ADR-0041 §2.1:
   - It sits by value in the host's peripheral slot/tree (#3296), dispatched via
     closed enums (`match`), adding no row to `MasterSlot` and no `DomainId`.
   - Even when running an internal processor (such as the VMU's `top-lc86k`),
     it never initiates an arbitrated bus cycle on the host system bus; all
     console interaction crosses its serial peripheral connector (e.g. Maple).
   - Its host connector catches it up via `AuxPart::advance_to(path, at, sink)`
     (a) before any bus transaction or host event (`Device`, `Clock`,
     `Attach`/`Insert`) that can observe or mutate it, (b) at any host tick
     reported by `AuxPart::next_change()` (`u64::MAX` when idle), and (c) at
     every host frame cut so its screen state and auxiliary PCM are complete to
     the cut.
   - Internal oscillators (e.g. 32.768 kHz watch crystal or docked ceramic
     clock) convert against host reference ticks in exact integer arithmetic,
     storing any sub-tick phase remainder in the part's own saved state chunk.
   - Both a protocol-level part (Dreamcast plan D14 step 1) and a full MCU part
     (D14 step 2) implement the same `AuxPart` contract.
2. **Undocked.** When undocked to run alone (or linked head-to-head with
   another handheld), the part is a standalone `System<C>` of its own family
   and composition:
   - Its LCD is that machine's main `VideoOut` (`Field`), its speaker is its
     main `AudioSink` (`AUD1`), and its buttons are its own `DeviceControls` at
     `DevicePath::CONSOLE` / `DevicePath::port(0)`.
   - On the multi-machine bench (ADR-0040), an undocked unit is an ordinary
     seat.
3. **Shared durable storage.** Docked and undocked runs share the same
   `SaveOwner::Unit` medium (ADR-0070, e.g. the 128 KiB VMU flash image) and
   optional clock stamp (ADR-0069). A unit image is never writable by two live
   sessions at once: handoff between docked and undocked sessions flushes and
   closes the medium on one side before opening it on the other.

### 3. Auxiliary screen contract (canonical vs presentation)

1. **Canonical types (`top_bus::av::aux_screen`, re-exported from `top_bus::av`).**
   - `AuxPixelFormat`: `Mono = 0` (1 byte per dot, strictly `0` unlit or `1`
     lit; values above 1 are invalid), `Gray8 = 1` (1 byte per dot, linear
     shade `0..=255`), `Rgb888 = 2` (3 bytes per pixel `[R, G, B]`).
   - `AuxRotation`: `R0`, `R90`, `R180`, `R270` clockwise mounting rotation for
     docked presentation (for example, Dreamcast VMU raw KOS orientation mounts
     upside-down in the controller and needs `R180` at the display boundary,
     `consensus`, `docs/research/dc/maple.md:237-238`).
   - `AuxAspect`: exact non-zero integer pixel aspect ratio (`NonZeroU16` width
     and height; `AuxAspect::SQUARE` is `1:1`).
   - `AuxScreenDesc`: static `width`, `height`, `format`, `aspect`, `mounting`
     and `icon_count` (`0..=32`, e.g. 4 for VMU annunciator icons, 0 for
     `PocketStation`).
   - `AuxScreenRef<'a>`: borrowed canonical screen snapshot at a cut carrying
     `path`, `desc`, `powered: bool`, `icons: u32`, and row-major `pixels` in
     hardware panel order.
2. **Independent update rate.** A docked part updates its panel asynchronously
   at its own bus or internal-clock rate (for example, only on Maple `FT2` LCD
   writes or on its own LCD refresh cycle), independent of the console's raster
   rate. At each host console frame cut, the session exposes the part's latest
   held panel state; cuts on which the part made no display update carry
   `AuxView::unchanged == true` by construction once presented.
3. **Canonical digest (`AUX1`).** `AuxScreenRef::digest()` computes a
   deterministic `Xxh64` hash over valid snapshots and returns `None` if any
   invariant fails (invalid path, zero dimensions, wrong byte length, `Mono`
   dot > 1, icon bit outside `icon_count`):

   ```text
   AUX1 := "AUX1" ‖ path.port:u32 ‖ path.sockets:[u8; 3]
           ‖ width:u16 ‖ height:u16 ‖ format:u8 ‖ icon_count:u8
           ‖ powered:u8 ‖ icons:u32 ‖ pixel_len:u32 ‖ pixels:[u8]
   ```

   All multi-byte integers are big-endian (`top_state::Pod`). `mounting` and
   `aspect` are presentation metadata and are intentionally excluded from
   `AUX1`.
4. **Zero cost when absent.** A machine with no auxiliary-screen part never
   calls `AuxSink`, allocates no auxiliary buffers, and returns `None` from
   `CoreSession::aux`. `Span`, `SourceSpan`, `SourceLine`, `FieldInfo`,
   `FieldPrefix`, `VID2`, `VID3`, `VMV1`, `AUD1` and all `schemas/*.lock` files
   are unchanged.

### 4. Auxiliary speaker contract

1. A docked part's speaker radiates directly from the accessory and is not
   wired into the console's A/V output. It **never** mixes into the console's
   canonical `AUD1` stream.
2. A clocked or protocol-level part synthesizes deterministic mono PCM on the
   host machine's power-on anchored audio grid (normally 48,000 Hz) and emits
   `AuxAudioBatch<'a> { path, first, rate, samples }` via `AuxSink::aux_audio`.
3. `AuxAudioBuffer` provides `mark()` / `resume()` rollback across debugger
   stops, rejects overlapping or backwards sample indices per path, drops
   buffered audio for detached or replaced paths, and coalesces contiguous
   batches for the same `(path, rate)` on ordered drain (`(path, first)`),
   preserving ADR-0002 split invariance. If any batch in the interval was
   invalid or non-monotonic, `drain_ordered` emits nothing and returns `false`
   so no consumer ever observes a truncated `AXA1` stream.
4. Canonical digest (`AXA1`):

   ```text
   AXA1 := "AXA1" ‖ path.port:u32 ‖ path.sockets:[u8; 3]
           ‖ first:u64 ‖ rate:u32 ‖ sample_count:u32 ‖ samples:[i16]
   ```

5. Mixing auxiliary audio into the player's output device (per-part or global
   mute and gain) is **final presentation** (ADR-0005 §8) in the host/runtime.
   Headless hosts and cores that do not opt into `CoreSession::aux` never
   observe it, and `AUD1` remains bit-identical.

### 5. Buttons of the part

1. A part's buttons use the existing ADR-0065 contract (`DeviceControls`,
   `DeviceInput`, `HostEventKind::Device` tag 42) at the part's `DevicePath`
   (and ADR-0067 `DeviceKeys` / `Keys` tag 44 if a part has a keypad).
2. A docked sub-unit declaration keeps the same stable control `key`s and
   action `bit`s as its undocked machine, but sets `Hint::None` for docked
   controls so it never collides with the host controller's default bindings in
   the parent port unless the player binds them explicitly.

### 6. Host presentation boundary (`top-host-api` and `top-session`)

1. `CoreSession` (ADR-0006 §1.2) gains one optional method with a default body:
   `fn aux(&mut self) -> Option<&mut dyn AuxTap> { None }`. No existing
   session or `FrameOutputs` call site changes.
2. `AuxTap` exposes:
   - `surfaces(&self) -> &[AuxSurfaceInfo]` (sorted by `DevicePath`),
   - `view(&self, path: DevicePath) -> Option<AuxView<'_>>` (strictly read-only
     so captures, debuggers and presenters can inspect a view without stealing
     pixels from each other),
   - `mark_presented(&mut self, path: DevicePath)` (called only by the host
     presenter after uploading/displaying the view),
   - `drain_audio(&mut self, sink: &mut dyn AuxAudioSink) -> bool` (returns
     whether the drained interval was complete; an incomplete interval is
     discarded and returns `false`).
3. `AuxPicture<'a>` has two variants: `Off` and `Software(FrameRef<'a>)`. When
   powered, `AuxView::picture` always carries the retained `FrameRef<'a>` so
   captures and debuggers always have pixels. `AuxView::unchanged` is a
   by-construction skip-upload hint obeying ADR-0063 §12.4 (never pixel
   comparison): it is `true` only when `picture` is `Software` and matches the
   revision last acknowledged by `mark_presented(path)` on the present
   timeline. Any display commit (pixels, power or icons), power-on, reset,
   state load, rewind, presentation option change, speculative run-ahead
   mutation, or hot-plug attach/replace of that path clears its handout tracker
   so `unchanged` becomes `false`.
4. `top-session::aux` provides reusable, integer-only (`no_std`, no float)
   presentation helpers: `AuxMonoPalette`, `AuxSurfacePresenter` (applying
   `AuxRotation` and mapping `Mono`/`Gray8`/`Rgb888` to `PixelFormat::Xrgb8888`),
   and `AuxBank` (implementing `AuxTap` over any number of attached parts).

### 7. Placement, captures and movies

1. **Placement (`AuxPlacement`).** `Hidden` (default), `Inset(AuxCorner)`
   (`TopLeft`, `TopRight`, `BottomLeft`, `BottomRight`), or `Side(AuxSide)`
   (`Left`, `Right`). Placement preference storage lives in host/desktop
   settings (step 3), not on `AuxTap`. Placement, LCD tint, icon chrome and
   auxiliary speaker gain are `FinalPresentation` (ADR-0005 §8): never in
   savestates, never in digests, never binding in movies or claims.
2. **Captures / screenshots.** Native screenshots, evidence captures, save-slot
   thumbnails, compare frames and light-gun sampling read **only the main
   console picture** (as ADR-0074 §3). Per-part auxiliary captures read
   `AuxView::canonical` or `AuxView::picture` separately at that part's own
   dimensions.
3. **Movies (ADR-0042).** No container version bump and no new anchor field:
   - All part inputs (`Attach`, `Insert`, `Device`, `Clock` on `DevicePath`)
     already travel in the movie event log; initial durable flash travels in
     the manifest under `SaveId::role` (e.g. `vmu@0.1`).
   - Movie anchors remain the main console's `VID2`/`VID3`/`VMV1` and `AUD1`.
   - Deterministic replay reproduces every part's `AUX1` and `AXA1` streams
     bit-for-bit.
4. **Pause and rewind.** `AuxBank` retains each part's latest canonical screen
   in memory at the current cut so pausing, rewinding, or changing placement /
   palette updates the displayed auxiliary view immediately without advancing
   the machine.

### 8. Crate ownership and rollout order

| Step | Scope | Crates |
| --- | --- | --- |
| 1 (this PR) | Canonical kernel types, `AuxPart`, `AuxSink`, `AUX1`/`AXA1`, `AuxAudioBuffer`, `CoreSession::aux`, `AuxTap`, `AuxPlacement`, integer `AuxBank` presenter and contract tests | `top-bus`, `top-host-api`, `top-session` |
| 2 | Dreamcast protocol-level VMU (Maple storage, LCD, clock, buzzer) wired into `DcSession::aux` (plan tickets MPL-06, MPL-07) | `top-maple`, `top-dc`, `top-machine-dc`, `top-session` |
| 3 | Desktop inset/side renderer, host auxiliary audio mixing and settings controls (after Settings sidebar #4708 lands) | `top-runtime`, `top-ui`, `apps/top-app` |
| 4 | Standalone `top-lc86k` VMU (clocked passive when docked, standalone machine/bench seat when undocked) | `top-lc86k`, `top-dc`, `top-machine-dc`, standalone VMU family ADR |

## Consequences

- **Existing families and sessions:** zero code changes, zero per-frame cost,
  zero changes to `Field`, `FrameOutputs`, `VID2`/`VID3`/`VMV1`, `AUD1` or
  `HostEventKind` wire tags.
- **Savestate identity:** none. No existing `schemas/*.lock` file or chunk
  version changes. A family adopting `AuxPart` adds its part's hardware state
  inside its own slot chunk under its own lock file.
- **Determinism:** preserved end to end. All screen rendering, rotation,
  resampling and digest hashing are integer-only `no_std` code; `AuxAudioBuffer`
  rollback preserves split invariance across debugger stops.
- **Speed:** zero cost when no auxiliary-screen part is attached. When attached,
  unchanged cuts report `AuxView::unchanged == true` so the presenter can skip
  texture uploads while captures still borrow the retained frame.

## Alternatives considered

- **Extending `FrameSet` / `ViewId` (ADR-0063 §2).** Rejected: views share one
  `FieldInfo`, one `SourceId` and one refresh rate; a docked VMU updates
  asynchronously on Maple commands or its own clock and has a different size,
  format and icon strip.
- **Making a docked part a bench seat (ADR-0040).** Rejected: a docked part
  shares the host's peripheral bus inside one machine's timeline and savestate;
  the bench is for independent machines linked by external cables. Only an
  undocked part is a seat.
- **Mixing auxiliary piezo sound into console `AUD1`.** Rejected: physically
  inaccurate (the piezo is not on the console A/V cable), would break console
  audio digests when a player mutes the buzzer, and would couple part audio to
  the console mixer.
- **Adding fields to `FrameOutputs`.** Rejected: touches every `run_frame`
  caller and forces allocations/plumbing on systems without auxiliary screens.
  `CoreSession::aux()` keeps zero cost and zero churn.
- **Adding new `HostEventKind` wire tags for part buttons or hot-plug.**
  Rejected: ADR-0065 (`Device`, `Attach`), ADR-0069 (`Clock`) and ADR-0070
  (`Insert`) already address nested controller sockets by `DevicePath`.
- **Consumable `AuxTap::view(&mut self)` returning a pixel-less `Unchanged`.**
  Rejected: a capture or debugger reading `view()` would steal the only
  `Software` frame from the presenter. Keeping `view(&self)` read-only with an
  explicit `mark_presented(&mut self, path)` avoids hidden read side effects.

## Acceptance tests

1. Existing `top-bus` video types (`Span`, `SourceSpan`, `SourceLine`,
   `FieldInfo`, `FieldPrefix`) retain their exact sizes and existing `VID2`,
   `VID3`, `VMV1` and `AUD1` tests pass unchanged.
2. `AuxScreenDesc` and `AuxScreenRef` reject zero dimensions, byte overflow,
   invalid `DevicePath` gaps, `icon_count > 32`, out-of-range icon bits, wrong
   pixel length and non-binary `Mono` dots.
3. Golden `AUX1` and `AXA1` digest vectors pin the big-endian byte streams;
   mounting rotation and aspect do not affect `AUX1`.
4. A synthetic clocked passive `AuxPart` (48 × 32 mono LCD, 4 icons, integer
   buzzer) run uninterrupted vs split with mid-frame debugger-stop rollbacks
   through `AuxAudioBuffer::mark`/`resume` produces identical `AUX1` and `AXA1`
   digests; interleaved multi-part audio drains in canonical `(path, first)`
   order with contiguous chunks coalesced; overlapping, backwards or invalid
   batches make `drain_ordered` return `false` and emit nothing; `discard_path`
   drops only the targeted path.
5. `AuxSurfaceInfo::validate()` enforces path, key, non-blank label and screen
   rules; `AuxPlacement` keys round-trip cleanly; default `CoreSession::aux()`
   returns `None`.
6. `AuxSurfacePresenter` and `AuxBank` verify all four clockwise mounting
   rotations (`R0`, `R90`, `R180`, `R270`), aspect swap on 90°/270°, integer
   `Mono`/`Gray8`/`Rgb888` to `Xrgb8888` conversion, read-only `view(&self)`
   preserving pixels across multiple readers until `mark_presented`,
   invalidation on commit/load/reset/rewind/speculative mutation/palette change
   without altering `AUX1`, canonical `DevicePath` ordering across hot-plug
   attach/detach, and audio discard on detach/replace.

## Unverified and open questions

- **UNVERIFIED locally:** compilation and unit test execution are verified by
  GitHub Actions (macOS worktree runs lint/format checks only).
- **Hardware questions for Dreamcast VMU (tracked separately):** whether a
  protocol-level docked VMU is observable from the real LC86K87 firmware
  ([U-5270](../unknowns/U-5270-dc-maple-memory-unit-docked-replies.md)),
  flash-write interrupt masking timing
  ([U-5275](../unknowns/U-5275-dc-maple-flash-busy.md)), and auxiliary Maple
  function details
  ([U-5276](../unknowns/U-5276-dc-maple-auxiliary-functions.md)).
- **Deferred to steps 2–4:** Dreamcast VMU protocol integration, desktop
  inset/side presenter and settings keys (after #4708), and standalone
  `top-lc86k` / `PocketStation` hardware specifications.
