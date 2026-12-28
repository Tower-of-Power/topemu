<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0089 — Machine status for the interface: screen orientation and panel icons

- Status: Proposed
- Date: 2026-12-28
- Deciders: the owner or the architecture guardian under the owner's delegation
- Inputs: #3258, epic #3062, [WonderSwan gaps 3 and 5](../research/wswan/plan.md),
  [ADR-0051 §§6, 8](0051-wonderswan-family.md),
  [ADR-0063 §§2, 9, 12](0063-video-frame-contract-views-interlace-rasters.md),
  [ADR-0065](0065-controls-pointers-and-vibration.md),
  [ADR-0078 §§3, 6, 7](0078-auxiliary-screen-parts.md) and
  [ADR-0042](0042-movie-container.md)
- Amends: [ADR-0006 §1.2](0006-frontend-core-contract-and-video-backends.md)
  with an optional read-only session query

## Context

A WonderSwan program lights the vertical segment. The player forces a
horizontal grip, then loads a state from before the turn. A frontend that
equates the lit segment with the grip ignores the override. One that
remembers only changes can leave the light on after the load.

Since #3258 was filed, WonderSwan has gained a family-specific solution.
`crates/top-session/src/wswan/panel.rs` resolves the grip and reads the
lights. `devices.rs` selects control hints. The runtime reads the panel and
rotation separately in `crates/top-runtime/src/driver.rs` and
`crates/top-runtime/src/family/wswan.rs`. A second family should be able
to report a turn or a drive lamp without adding another family method to
every frontend. The following references describe the code at `ec563a414`.
This decision adds no hardware model.

## Decision

### 1. One snapshot per machine at a cut

`top-host-api` owns `CoreSession::machine_status(&self) -> Option<MachineStatus>`
and the value types in `crates/top-host-api/src/status.rs`. The default is
`None`. A session in `top-session` projects its current state and presentation
options into a complete, copyable value. No bus transaction, clock advance,
clear-on-read, acknowledgement, allocation or debugger access is allowed.
A bench queries each seat separately. The turn covers the composed main
picture, including both eyes of a stereo view.

1. Read at launch and at the end of each retained frame step, including
   `VideoOut::Duplicate`. For joined short fields use the closing cut of the
   last field (ADR-0063 §12). An early debugger stop does not publish a
   finished frame.
2. Finish copying the borrowed frame first, release its borrow, then read
   status before advancing the session. A runtime adopting this API carries
   the copy with that picture through the mailbox. Dropping a frame drops its
   status with it. A predicted picture may use its own snapshot for display
   only. Discarding prediction restores the retained cut's input mapping.
3. Replace the whole snapshot after reset, successful load, rewind, rollback
   or a live option change, even while paused. Recompute from the restored
   state and current preferences as for `CoreSession::levels`. Never replay
   a queue of lamp edges. Clear stale values when a producer goes away.

### 2. Turn the picture and choose controls together

`MachineStatus::orientation` gives the **effective** turn still to apply to
the delivered picture. `None` preserves the existing presentation path.
`Some(Fixed(R0))` explicitly requests an unturned picture. Use a single
authority for the turn, including during migration from `video_rotation`.

| ScreenRotation | Counter-clockwise turn | Display width and height |
| --- | ---: | --- |
| R0 | 0° | unchanged |
| R90 | 90° | exchanged |
| R180 | 180° | unchanged |
| R270 | 270° | exchanged |

This follows `crates/top-gfx/src/viewport.rs:11-21`. Invert the display
aspect for the two quarter turns. Keep `AvInfo`, the native scan, field
parity and `FrameRef` intact. Apply the turn once after composition. Invert
the same display transform when mapping a pointer back into the picture.

- `Fixed` covers cabinet mounting (including arcade TATE), launch metadata
  and a forced grip. `Dynamic` allows a different value at the next field
  cut. The desktop offers Automatic and the family's supported fixed
  choices in its live orientation setting. Changing it redraws the held
  picture. It cannot change which lamps the game lights.
- Read `PortSet::binding_hints(path)` at that same cut for the next live
  input sample. A change replaces the default hints only. Explicit bindings,
  printed control keys, slots and action bits keep their meaning. Never
  rotate an already mapped sample or synthesize input from a status read.
- WonderSwan implements the query alongside `wswan_panel`. Automatic takes
  a lone horizontal or vertical request as R0 or R90. Both or neither use
  the launch grip. A forced `wswan.orientation` wins. The same resolver
  selects the hints in `crates/top-session/src/wswan/devices.rs:121-124`.
- Lynx already applies cartridge rotation and optional follow-flip in
  `crates/top-session/src/lynx/present.rs:34-63,153-197`. Arcade already
  accounts for cabinet orientation in `crates/top-session/src/arcade/mod.rs:161-182`.
  Both keep the default query. A future adapter that transfers the turn to
  the host must remove the corresponding pixel transform in the same change.
  A followed Lynx flip adds a half turn modulo four quarter turns. Preserve
  the existing left-hand input rule. Arcade `FlipY` is a reflection and
  cannot be represented by a rotation (`crates/top-arcade/src/video.rs:5-14`).

### 3. Panel lights are independent levels

`PanelIcons` names low battery, mute, sleep, horizontal, vertical, headphones,
speaker, cartridge, drive ready and drive access. Each is absent or unreported
(`None`), dark or lit. The two `IconRow` values describe volume segments and
user symbols. Each has a stable mask of up to 32 positions and an independent
lit mask. Ignore undeclared bits. A family documents the bit order.
`MachineStatus::volume` reports the native volume step separately.

- WonderSwan user positions 0 through 2 are the small, medium and large
  circles. Volume positions 0 and 1 retain the panel encoding. A setting
  of 2 can light just position 0. See `crates/top-wswan/src/video/regs.rs:64-96`
  and `crates/top-wswan/src/sound/unit.rs:230-233,303-311`. A dark headphone
  lamp says nothing about jack attachment. Never infer mute or battery
  status from host settings or interrupt enables.
- A Mega CD adapter can expose the two modeled latch levels independently
  (`crates/top-mcd/src/gate.rs:125,207-212,1084-1086`, official register map,
  single-source latch behaviour). A game.com cartridge icon is launcher
  artwork (`crates/top-gamecom/src/cartridge.rs:158-166`), outside this API.
- Draw lights in the desktop status bar beside the media indicators, with
  localized descriptions as in `crates/top-ui/src/shell/status/wswan.rs`.
  Unreported lights get no placeholder. Keep physical host outputs on
  `Level` and docked accessory pixels and annunciators on `AuxView`
  (ADR-0078). Its clockwise mounting convention is independent.

### 4. Captures, movies and integrity

Native screenshots use the retained picture's effective turn, without
panel chrome, at the resulting dimensions. A capture before a turn keeps
its old orientation even if encoding finishes later. See
`apps/top-app/src/presenter.rs:635-664` and
`apps/top-app/src/desktop/wswan_tests.rs:19-43`. Canonical evidence uses
the original raster. Status never enters a shader input texture.

Presentation choices are `FinalPresentation`. Reading, hiding or overriding
status changes no emulated state, save bytes, time, audio, field digest or
movie anchor. Only subsequent live player input can differ under new hints.
Record the mapped `Device` actions once and replay them directly. Recompute
status during replay. No new event, option wire tag or movie field is needed.
Legacy Lynx movies carry pre-mapping `Pad` samples and still require matching
rotation and follow-flip for replay (`crates/top-runtime/src/driver/movie_tests/lynx.rs:5-10`).
Changing that input contract is separate work.

## Consequences

The default needs no session storage. An opted-in query copies a bounded
value with no per-pixel work. Savestate identity, epochs and canonical
streams are unchanged. Existing frontends keep their current paths.
WonderSwan temporarily exposes both APIs so clients can migrate independently.

## Alternatives considered

- Baking lights or rotation into the raster would change evidence, dimensions
  and screenshot content when a player changed a preference.
- A stream of changes requires a second state machine on load and loses
  information when a receiver drops a frame.
- Numbered `Level::Led` outputs lack panel semantics and a control mapping.
  A debugger probe would make ordinary play depend on debug facilities.
- A new `FrameOutputs` field would affect every caller and would still need
  a separate way to query paused or restored sessions.

## Acceptance tests

1. A session with no implementation returns `None`. Fixed and dynamic turns
   agree on all four angles. A sparse row distinguishes absent, dark and lit
   positions, including bit 31 and out-of-range indices.
2. The WonderSwan session tests read a vertical request twice, force horizontal
   hints while retaining the lights, compare pixels, state hash and save bytes,
   then restore cuts on both sides of the turn. Speaker tests distinguish
   volume from its two segments and restore the lights.
3. Frontend adoption must pair captures across a turn with their own cuts,
   including a dropped frame and a repeat, and replay mapped controls under
   both overrides with identical canonical anchors.

## Unverified and open questions

**UNVERIFIED** locally: compilation and test execution are CI-only.
**UNVERIFIED** through the shared query: generic desktop and movie integration,
Lynx, arcade and Mega CD adapters. Those remain separate adoption work.
