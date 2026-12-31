<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0096 — GPU 3D draw-path contract, Metal backend bridge, and deterministic frame comparison

- Status: Proposed. The [note of 2026-12-31](#note-of-2026-12-31-the-metal-executor-uses-compute-kernels)
  changes how §1.2 and §2.2 to §2.3 are met
- Date: 2026-12-29
- Deciders: Architecture Guardian under the owner's delegation
- Inputs: [ADR-0005](0005-presentation-enhancement-integrity.md),
  [ADR-0006](0006-frontend-core-contract-and-video-backends.md),
  [ADR-0060](0060-dreamcast-family.md) (§5 and correction),
  [ADR-0076](0076-execution-profiles-and-downgrade.md),
  [Fast paths](../process/FAST-PATHS.md),
  [Hack policy](../process/HACKS.md),
  [Dreamcast plan](../research/dc/plan.md) (decisions D6–D8, kernel gap G3, tickets K-07 and GPU-01..08),
  [PowerVR2 rounding and sorting specification](../research/dc/pvr2-rounding-and-sorting.md) (R-03),
  epic #2829

## Note of 2026-12-31: the Metal executor uses compute kernels

`crates/top-gfx-metal` (#5197) is the executor of §2.1. It differs from the
design below in two points. The rest of the decision stands.

1. **It takes the snapshot, not a `DrawList` (§1.2).** `MetalRenderer::render`
   has the arguments of `top_pvr2::frame::render` and writes the same bytes of
   guest memory. A `DrawList` cannot carry what those bytes depend on: the region
   array, plane equations relative to each tile, two accumulation buffers and the
   scaler. `DrawList` remains the contract for renderers that draw triangles.
2. **It uses compute kernels, not raster stages (§2.2, §2.3).** The model tests
   edges that are inclusive on every side and rounds plane equations at every
   step. The raster stage of a device has its own coverage rule, vertex precision
   and interpolation, so its pixels cannot be equal to the model's. One kernel
   sets up each primitive for its tile, and one runs per pixel with the
   operations of the model in their order. There are no colour, depth or stencil
   targets. The stage names of `MetalPipelineSpec` describe features to negotiate
   and are not functions of the shader.

Metal may treat numbers under 2^-126 as zero, and the Apple M4 does. The kernels
notice such a number and the model draws that tile again. The module header of the
crate describes all guards.

Measured on an Apple M4: the 12 scenes of the parity corpus and 60 generated
scenes give the bytes of the model with no tile in software. The timing scenes of
`tests/speed.rs` (640 by 480) take 3 to 5 ms, against 27 to 75 ms for
`top_pvr2::frame::render` on one thread. **UNVERIFIED:** other Apple GPUs, frames
of real programs, and the time per frame at scales above 1×.

3. **The machine borrows it, and the session owns it.**
   `top_pvr2::renderer::FrameRenderer` is the contract between a machine and a
   renderer of the host. The machine and the session know only this trait, and
   `top-gfx-metal` implements it. `top-app` gives a function that opens the
   renderer on the core thread. `DcSession` owns the result and lends it to each
   block run, beside the render workers. The machine does not keep it, and it is
   in no saved state.
   - **Play only.** Accurate, and every run that is observed, stepped, counted or
     keeps a traffic journal, draws in software.
   - **It blocks at `STARTRENDER`.** The board schedules the end of the render
     first, from the number of tiles. The renderer then gets the frozen copy of
     the texture memory, and the run waits until the frame is stored in the order
     of the region array. When the program continues, memory holds what the
     software would have stored.
   - **It can decline.** A declined frame has stored nothing. The software draws
     it, and the next frame goes to the renderer again. After a device error the
     session drops the renderer until the next launch and tells the player.
   - **2× to 4× are for the screen only.** Note 4 says how. A saved choice above
     4× draws at 4×, with a note.

   The cost of the wait is **UNVERIFIED** for real programs, and so is the gain
   over the software on the worker pool. The times above are for the project's
   own scenes and for one software thread.

4. **A scale shows the parts of each pixel (§3.3).** At `n`× the device draws the
   frame `n * n` more times. Each time it samples another part of every pixel, as
   a chip with smaller pixels would do. The model has the same option
   (`top_pvr2::scene::SubPixel`), so the parts have a reference too: they are
   equal to it byte for byte. The mip-map level comes from the change of the
   texture coordinates over a whole pixel, calculated at the place of the part.
   The dither pattern is that of the whole pixel.
   - **The machine never sees them.** Its memory gets the native frame, drawn as
     at 1×. The parts are in buffers of the session, which are in no saved state,
     film or digest. Accurate has no scale.
   - **They are compared before they are shown,** like the finer dots of ADR-0044.
     The display tells the session which addresses it read. A pixel shows its
     parts only while its native colour is the one that the renderer drew.
     Otherwise the native pixel is shown larger, as for pictures that the program
     draws by itself.
   - **They are an informed presentation (ADR-0005).** The session reports
     `dc.internal_resolution`, so achievements in Hardcore refuse it.
   - **Limits.** Renders to textures stay native. A frame that the scaler of the
     chip makes smaller is shown in its native size. The vertical filter for
     interlaced screens is off in the parts. A program that draws only 240 lines
     for each interlaced field gets the parts of its high pixels in squares of
     half that height. After a state load the picture is native until the next
     frame. With run-ahead it stays native, and the parts are not drawn.

   The cost grows with the number of parts: 4× draws 17 pictures for each frame
   and keeps as many copies of the texture memory (136 MiB). Whether a device
   does that in the time of a field is **UNVERIFIED**.

## Context

`top-gfx` (`crates/top-gfx/src/lib.rs`) currently defines a 2D presentation
contract (`GfxBackend`) that shows a finished software frame or hardware lease
and draws clipped 2D textured meshes for the shell UI (ADR-0006 §3). It has no
3D draw-path contract and no deterministic pixel-equality verification harness.

3D console families—starting with Sega Dreamcast (`top-pvr2`, PowerVR2 / Holly /
CLX2) and extending later to NAOMI, NAOMI 2, Atomiswave, Nintendo 64,
PlayStation, and Saturn—begin with an exact software reference renderer whose
pixels are part of deterministic machine state because guest programs read back
render-to-texture (RTT) outputs and frame-buffer memory.

*Concrete failing scenario.* A Dreamcast title renders opaque, punch-through,
modifier-volume, and per-pixel depth-sorted translucent geometry into a 64-bit
VRAM texture target (RTT), then reads those bytes back on the SH-4 or binds
them as a texture on the next pass. Without a backend-neutral 3D draw-path
contract and a deterministic pixel-comparison gate:

1. Putting host GPU handles or driver state inside `top-core` or `top-pvr2`
   would break `#![no_std]` / `#![forbid(unsafe_code)]`, couple savestates
   (`top-state`) to host drivers, and break cross-machine determinism.
2. Implementing a GPU renderer directly against a presentation backend without
   pixel-for-pixel verification against `top-pvr2` would silently introduce
   depth-sorting, modifier-volume, rounding, or format-packing divergences,
   violating Plan D8 and ADR-0060 §5.
3. Linking macOS Metal frameworks directly inside `top-gfx` would break Linux
   and Windows builds and CI tests.

## Decision

### 1. Backend-neutral 3D draw-path contract (`crates/top-gfx/src/draw3d.rs`)

1. **Isolation from `top-core` and `top-state`.** `top-core`, chip crates
   (`top-pvr2`, `top-holly`), and `top-state` never depend on `top-gfx` or any
   host GPU handle. Host GPU objects, shader pipelines, offscreen render
   targets, and readback staging buffers live strictly outside `top-core` and
   are **never** serialized into savestates or hashed into savestate identity.
2. **Immutable per-frame submission.** A console renderer adapter (starting
   with Dreamcast `GPU-01..08`, reusable by N64, PlayStation, Saturn, NAOMI,
   and Atomiswave) translates an immutable per-frame hardware snapshot (such as
   `top_pvr2::scene::Snapshot`) into a validated, immutable `DrawList` and
   submits it to `GpuDraw3dBackend::submit_and_readback`.
3. **Explicit target and pass vocabulary.**
   - `InternalScale` encodes a validated integer scale factor in `1..=8` with
     `InternalScale::NATIVE` (`1×`) and `is_exact_compatible()`.
   - `TargetDesc` specifies native `width`, `height`, `scale: InternalScale`,
     and `pixel_format: TargetPixelFormat` (`Rgba8888`, `Xrgb8888`, `Rgb565`,
     `Argb1555`).
   - `DrawCommand` captures explicit per-command state: `DrawPassKind`
     (`Opaque`, `PunchThrough`, `Translucent`, `ModifierVolume`), `BlendState`,
     `DepthCompare` (all 8 hardware compare functions), `depth_write`,
     `CullMode`, index slice (`first_index`, `index_count`), optional
     `texture_id`, optional pixel `clip: Option<Rect>`, and `alpha_ref`.
   - `Vertex3d` carries screen-space position (`[f32; 3]`, where Z stores `1/W`
     for PowerVR2 or normalized depth for other consoles), UV coordinates
     (`[f32; 2]`), `base_color: [u8; 4]`, and `offset_color: [u8; 4]`.
   - `DrawList::new` / `DrawListBuilder::build` validates non-zero target
     dimensions, overflow-free scaled target dimensions, finite clear depth and
     vertex coordinates, non-zero triangle-multiple index counts, in-bounds
     index ranges, in-bounds vertex indices, and in-bounds clip rectangles
     before submission.
4. **Synchronous deterministic readback.**
   `GpuDraw3dBackend::submit_and_readback(&mut self, list: &DrawList) -> Result<ReadbackFrame, Draw3dError>`
   produces a tightly packed, top-row-first RGBA8 `ReadbackFrame` whose pixels
   are deterministic for a given `DrawList` and backend contract.
5. **Capability reporting.** `BackendCaps` declares `BackendKind`
   (`SoftwareReference`, `Metal`, `Vulkan`, `OpenGl`), `max_scale`,
   `max_target_dim`, and explicit support flags (`supports_modifier_volumes`,
   `supports_per_pixel_sort`, `supports_rtt_readback`, `exact_pvr2_parity`).

### 2. Metal backend design (macOS / Apple Silicon) and cross-platform bridge

1. **Contract vs. device crate split.** Metal is the first GPU backend
   (Plan D8, G3). `top-gfx` remains `#![forbid(unsafe_code)]` with zero
   platform framework links so Linux, Windows, and macOS builds and unit tests
   all compile and pass identically. `crates/top-gfx/src/draw3d.rs` owns the
   pure-data Metal pipeline descriptors, capability negotiation
   (`MetalDeviceCapabilities`, `MetalProbe`, `NullMetalProbe`,
   `MetalPipelineSpec`, `MetalBackendPlan`), and software-fallback bridge. The
   concrete macOS Objective-C / Metal FFI executor belongs in a dedicated host
   device crate (`top-gfx-metal`, analogous to `top-gfx-gl` and `top-gfx-sdl`).
2. **Offscreen render-target lifecycle.** A Metal executor allocates offscreen
   color, `f32` depth (`1/W`), stencil/modifier-volume, and optional tile
   imageblock / per-pixel translucent OIT storage targets sized to
   `target.scaled_dimensions()`. Targets are keyed by `(width, height, scale,
   pixel_format)`, reused across frames without reallocation, and retired on
   resize or `Draw3dError::DeviceLost`.
3. **Exact PowerVR2 shader pipeline (`GPU-01..06`).** `MetalPipelineSpec`
   defines deterministic MSL shader stages aligned with R-03
   (`docs/research/dc/pvr2-rounding-and-sorting.md`):
   - **Opaque (`pvr2_opaque_vs` / `pvr2_opaque_fs`):** `1/W` plane-equation
     depth evaluation, `FPU_CULL_VAL` determinant culling, `HALF_OFFSET`
     pixel-centre bias, texture/palette/fog/colour-clamp shading.
   - **Modifier volume (`pvr2_modifier_vs` / `pvr2_modifier_fs`):** stencil /
     bitmask inclusion and exclusion volume accumulation supporting both
     cheap-shadow (`FPU_SHAD_SCALE`) and two-volume parameter selection.
   - **Punch-through (`pvr2_punch_through_vs` / `pvr2_punch_through_fs`):**
     `PT_ALPHA_REF` (`alpha >= ref`) test with conditional depth update.
   - **Translucent (`pvr2_translucent_presort_*` or `pvr2_translucent_oit_*`):**
     submission-order blending when pre-sort is active, or per-pixel depth
     sorting (Apple Silicon tile imageblock / layer peeling) when auto-sort is
     active, plus fog and `FOG_CLAMP_MIN`/`FOG_CLAMP_MAX`.
   - **RTT & readback (`pvr2_rtt_pack_vs` / `pvr2_rtt_pack_fs`):** exact
     pack/truncation and 4×4 Bayer dithering into `1555`/`565`/`888`/`0888`
     formats, followed by deterministic blit to a shared readback buffer for
     `ReadbackFrame` or guest VRAM writeback.
4. **Graceful software fallback.** `MetalBackendPlan::negotiate` inspects
   probed device capabilities against the requested `MetalPipelineSpec` and
   execution profile. When running under `Exact`, on non-macOS hosts
   (`NullMetalProbe`), or when required hardware capabilities (such as
   `float32_depth_stencil`, Apple Silicon tile memory for per-pixel sort, or
   dimension/scale limits) are absent, negotiation deterministically selects
   `BackendKind::SoftwareReference` with an explicit `MetalFallbackReason`.
   The bridge never guesses or silently drops fidelity.

### 3. Internal resolution and Play-only execution profile rule

1. **`Exact` profile.** `ExecutionProfile::Exact` always uses the software
   reference renderer (`top-pvr2`) at `InternalScale::NATIVE` (`1×`). GPU
   rendering and any scale `> 1×` are forbidden in `Exact` (ADR-0060 §5,
   ADR-0076 §2).
2. **`Play` profile at `1×` (Proved fast path).** A GPU renderer at
   `InternalScale::NATIVE` (`1×`) is admissible in `ExecutionProfile::Play`
   only after proving pixel-for-pixel equality with `top-pvr2` across the
   PVR-24 fixture corpus (Plan D8). Any intentional deviation requires an entry
   in [HACKS.md](../process/HACKS.md) and disqualifies the path from `Play`
   under ADR-0076 §2. Because a proved `1×` GPU renderer produces identical
   pixels and guest VRAM bytes, it shares the `exact` machine identity tag
   (ADR-0076 §3) and changes no savestate bytes.
3. **`Play` profile at `2×..4×` (up to `8×` contract ceiling).** Internal
   resolution scaling above `1×` (`GPU-07`) is an opt-in visual enhancement
   strictly confined to `ExecutionProfile::Play`, never `Exact`, and refused
   under `Hardcore`, `Ranked`, and `Verify` integrity claims (ADR-0005 §10,
   ADR-0076 §4). When guest software performs an RTT or frame-buffer readback,
   the backend resolves back to native resolution before bytes enter guest
   texture memory.
4. **Never persisted in savestate identity.** Neither `InternalScale` nor the
   active 3D backend selection enters `top-state` chunks or `schemas/*.lock`.
   Switching between the software renderer and a proved `1×` GPU backend across
   a cut preserves full savestate and movie compatibility.

### 4. Deterministic frame comparison contract (`crates/top-gfx/src/compare.rs`)

1. **Exact pixel equality by default.** `compare_rgba8` and `compare_rgb565`
   compare expected (software reference) and actual (GPU) frames in
   deterministic row-major `(y, x)` scan order. `FrameDiff::exact_equal()`
   requires zero differing pixels (`max_channel_diff == 0`).
2. **Opt-in tolerance for diagnosis only.** `FrameDiff::within_tolerance(max_delta)`
   supports diagnostic classification (such as isolating 1-LSB rounding
   differences while resolving U-5223), but never relaxes the Plan D8
   acceptance bar, which requires `exact_equal()`.
3. **Structured mismatch diagnostics.** `FrameDiff` reports `width`, `height`,
   `pixels_compared`, `differing_pixels`, `max_channel_diff`, and
   `first_mismatch: Option<PixelMismatch>` containing exact `(x, y)`
   coordinates, `expected: [u8; 4]`, `actual: [u8; 4]`, and
   `max_channel_diff: u8`.
4. **Region masks.** `CompareMask` supports `Full`, `Include(Rect)`, and
   `Exclude(Rect)` with bounds validation against `(width, height)`. Masked
   comparisons assist pass bring-up (e.g., excluding overscan or border strips),
   while full-frame equality remains the shipping gate.
5. **Amplified diff heatmap.** `render_diff_heatmap` produces a deterministic
   RGBA8 diagnostic image where matching pixels are opaque black and mismatching
   pixels display amplified per-channel absolute deltas (clamped to `255`, with
   alpha-only mismatches highlighted in magenta) for visual inspection.
6. **Per-feature corpus report (`GPU-08`).** `ParityReport` collects
   per-feature `ParityEntry` verdicts over the PVR-24 fixture corpus and
   renders a deterministic summary naming every feature, its `PASS`/`FAIL`
   verdict, differing pixel count, maximum channel delta, and first mismatch
   coordinate.

## Consequences

- **Savestate identity:** none. No chunk version, epoch, or `schemas/*.lock`
  file changes.
- **Determinism:** preserved. Host GPU resources remain outside `top-core`,
  draw-list validation and frame comparison are purely deterministic, and
  software fallback is explicit and reproducible.
- **Cross-platform CI:** `top-gfx` remains `#![forbid(unsafe_code)]` with zero
  new external crate dependencies and compiles/tests cleanly on Linux, Windows,
  and macOS.
- **Reuse:** the draw-path contract (`draw3d`) and comparison tool (`compare`)
  are console-neutral and ready for N64, PlayStation, Saturn, NAOMI, NAOMI 2,
  and Atomiswave as well as Dreamcast.
- **Performance:** **UNVERIFIED** until `top-gfx-metal` and `GPU-01..08` are
  implemented and measured on Apple Silicon hardware.

## Alternatives considered

- **Place Metal FFI directly inside `top-gfx`.** Rejected: violates
  `#![forbid(unsafe_code)]`, breaks Linux and Windows builds, and mixes a
  shared contract crate with platform-specific bindings.
- **Adopt `wgpu` for the 3D draw path.** Rejected: ADR-0006 §0.10 removed
  `wgpu` from the dependency tree, and exact PowerVR2 per-pixel translucent
  sorting benefits from direct access to Metal tile memory / imageblocks in
  `top-gfx-metal`.
- **Allow an approximate GPU renderer with a fixed ±1–2 LSB tolerance in
  `Play`.** Rejected: contradicts Plan D8 and ADR-0060 §5; two incompatible
  pictures with no rule to arbitrate them break guest readback determinism and
  mask subtle shader bugs.
- **Store `InternalScale` or backend kind in savestate identity.** Rejected:
  presentation scale and proved GPU acceleration are host choices and must not
  strand savestates across hosts or between `Exact` and proved `Play`.

## Acceptance tests

- Unit tests in `crates/top-gfx/src/draw3d.rs` verify `InternalScale`
  validation (`1..=8`, `is_exact_compatible`), `TargetDesc` overflow and
  dimension checks, `DrawList` validation (non-finite vertices, non-triangle
  counts, out-of-bounds indices, invalid clip rects), `MetalPipelineSpec` stage
  generation, `MetalBackendPlan` negotiation across `NullMetalProbe`,
  `Exact`-profile override, partial capability fallback, and full Apple Silicon
  capability acceptance, plus deterministic `SoftwareFallbackBackend`
  execution.
- Unit tests in `crates/top-gfx/src/compare.rs` verify exact equality, 1-LSB
  mismatch detection, first-mismatch `(x, y)` ordering, `CompareMask::Include`
  and `CompareMask::Exclude`, out-of-bounds mask and buffer-length errors,
  `compare_rgb565` unpacking parity, amplified `render_diff_heatmap` output
  (including alpha-only diffs), and `ParityReport` aggregation and formatting.
- Static and lint gates: `cargo fmt --all -- --check`,
  `python3 tools/arch_lint.py`, `python3 tools/unknowns_index.py --check`, and
  cross-platform CI `clippy` + `cargo test` on Linux and macOS.
- Future integration gate (`GPU-08`): running the PVR-24 fixture corpus through
  `top-pvr2` and `top-gfx-metal` at `InternalScale::NATIVE` yields
  `ParityReport::all_exact() == true`.

## Unverified and open questions

- The concrete macOS Metal executor (`top-gfx-metal`) and Dreamcast translator
  (`GPU-01..08`) are not yet built or benchmarked (**UNVERIFIED**).
  Note of 2026-12-31: built and measured on one device, see the note above.
- Hardware rounding and sorting rules that constrain both `top-pvr2` and the
  GPU shaders remain tracked in the unknowns ledger:
  [U-5223](../unknowns/U-5223-dc-isp-tsp-internal-precision.md),
  [U-5227](../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md),
  [U-5238](../unknowns/U-5238-dc-pvr2-edge-coverage.md),
  [U-5239](../unknowns/U-5239-dc-pvr2-mip-level-and-bump-equations.md),
  [U-5240](../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md),
  [U-5242](../unknowns/U-5242-dc-frame-buffer-concat-bits-for-green.md),
  [U-5243](../unknowns/U-5243-dc-accumulation-buffers-at-tile-start.md), and
  [U-5245](../unknowns/U-5245-dc-span-sort-cfg.md).
