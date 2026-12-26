# Auto HDR for SDR games

This note specifies an opt-in display transform for the game picture. A white
star can use the panel's spare brightness while its dark sky stays unchanged.
The same pixel always produces the same result at the same display settings.
There is no history, neighbourhood filter, per-title rule or feedback into
emulation, light probes, saves or movies.

Microsoft's [Auto HDR overview][ms-auto] illustrates the goal with luminance
maps. It does not publish an operator. [BT.2446-1 §2.1][itm] discusses
amplification of SDR artefacts and temporal instability. Those are particular
risks for flat palettes, scrolling tiles and single-frame flashes. The curve
below is a TopEmu design. It cannot recover clipped detail or distinguish a
white game subtitle from a white explosion. Shell text can be kept separate.

## Input and calibration

Use full-range RGB, with Rec.709 primaries and D65 white. Unpack the source
first. For each 8-bit channel let `v = code / 255`. Decode exactly once.

| Input | Relative linear light |
| --- | --- |
| sRGB (default) | `v / 12.92` through 0.04045, otherwise `((v + 0.055) / 1.055)^2.4` |
| CRT power law with ideal black | `v^2.4` |
| Already linear SDR | Use the sample directly |

These are the [sRGB transfer function][srgb] and the zero-black, unit-white
case of [BT.1886 Annex 1][crt]. Choose the CRT interpretation only for a
source that calls for it. Keep alpha out of the transfer function. Apply this
to opaque game colour before compositing the shell.

Paper white `W` is the luminance of unexpanded SDR white. The default for an
absolute output is 203 cd/m², following [BT.2408-7 §2.1][white]. Use the
display's peak `P` in the same units. Limit P to 10,000 cd/m² and set
`H = max(1, P / W)`. Accept finite W from 1 through 10,000. Invalid W,
missing or non-finite P, and P at or below W give no boost. A default
calibration assumes no headroom. Resolve the settings once per display update.

## Inverse tone mapping

Let `C = (R, G, B)` be linear light in [0, 1], `Y = dot(C, (0.2126, 0.7152,
0.0722))` and `M = max(R, G, B)`. The luminance coefficients follow
[BT.2087-0 Annex 1][matrix]. The pivot `p = 0.45` is in linear light.
Return C unchanged when off, when H is one or when Y ≤ p. This also handles
black before either division.

For brighter pixels the preset selects a fraction `a` of the available
additional light. With 200 nit paper white and a 1,000 nit panel the white
endpoints are as follows.

| Mode | a | White in nits |
| --- | ---: | ---: |
| Off (default) | 0 | 200 |
| Subtle | 0.25 | 400 |
| Balanced | 0.5 | 600 |
| Vivid | 1 | 1,000 |

Compute the extra light and distribute it along the original RGB direction.

```text
t     = clamp((Y - p) / (1 - p), 0, 1)
extra = a (H - 1) t² (3 - 2t)
Yout  = Y + extra (Y / M)
Cout  = C + (C / M) extra
```

The cubic has derivative `6t(1-t)`. Added light starts and ends with zero
slope, so the neutral ramp joins the identity with slope one and increases
strictly all the way to white. The factor Y/M smoothly reduces the luminance
increment for saturated colours. It is one on greys. The RGB expression is
equivalent to scaling every channel by Yout/Y. The largest channel becomes
`M + extra ≤ H` without independent channel clipping. Pure red, blue and
magenta fall below the pivot even at full code. Green, yellow and cyan can
expand. A low-luminance blue laser stays blue at its original brightness.

These thresholds and strengths are tunable presentation choices. No display
measurement establishes an ideal value for all games.

## Composition and output

1. Decode and expand the game sample once, before the CRT Beam mask and
   scanline modulation. If the preset already decodes the signal, insert
   expansion at that point. Derive beam width from the original SDR drive
   so increasing H does not change raster geometry.
2. Keep the beam, phosphor weights and any light accumulation in floating
   point linear Rec.709. A dark scanline must not move an input below the
   expansion threshold. Keep the shell at SDR white. Preserve the existing
   encoded premultiplied blending rules for its SDR layers (ADR-0006 §3.4).
3. If subsequent effects exceed H, reduce the entire RGB vector by
   `H / max(R, G, B)`. Encode only at the output boundary. Leave the existing
   SDR path and 8-bit read-backs alone when disabled or unavailable.

**Extended linear.** Use linear Rec.709 with 1.0 at paper white and H at
peak. Multiply by the swapchain's white scale once on output. On Apple
EDR that scale is 1.0. Use the live relative headroom directly, without
claiming a fixed brightness in nits for EDR 1.0. On Windows [scRGB][scrgb]
one unit is 80 cd/m². If SDL reports white scale S and headroom h, the
panel peak is `80 S h` nits. At native white use `W = 80 S` and multiply
by S. For a user override recompute H with the same physical peak and
multiply by `W / 80`. Never treat S as a nit count.

**HDR10.** Convert linear Rec.709 to linear Rec.2020 before applying PQ.
The rows below come from the D65 primary matrices in [BT.2087][matrix] and
[BT.2100-3 Table 2][pq], using `inverse(XYZ_from_2020) × XYZ_from_709`.
Each row sums to one to preserve neutral light.

```text
0.6274039  0.3292830  0.0433131
0.0690973  0.9195404  0.0113623
0.0163914  0.0880133  0.8955953
```

Multiply each resulting channel by W. The signal written to the 10-bit
UNORM target is the inverse display EOTF of [BT.2100-3 Table 4][pq]
(SMPTE ST 2084). The input here is absolute display light, so no additional
scene-to-display transform applies.

```text
m1 = 2610/16384    m2 = 2523/32
c1 = 3424/4096     c2 = 2413/128    c3 = 2392/128
u  = clamp(nits / 10000, 0, 1)^m1
N  = ((c1 + c2 u) / (1 + c3 u))^m2
v  = N^(1/m2)
nits = 10000 (max(v - c1, 0) / (c2 - c3 v))^(1/m1)
```

Encode exact black as zero. The formula's positive floor of about
0.00000073 also quantizes to code zero. Values for 100 and 1,000 cd/m² are
about 0.508078 and 0.751827. White at 10,000 cd/m² encodes as one.

## SDL audit and integration boundary

At TopEmu `50c2b63b3`, `Cargo.lock:2619-2647` pins `sdl3` 0.23.0,
`sdl3-sys` 0.7.4+SDL-3.4.22 and `sdl3-src` 3.4.22.
`crates/top-gfx-sdl/Cargo.toml:11-15` selects the static source build.
All six symbols below exist. Locations are relative to the generated
`sdl3-sys/src/generated/` and high-level `sdl3/src/sdl3/` trees.

| SDL symbol | Raw binding | High-level route |
| --- | --- | --- |
| `SDL_WindowSupportsGPUSwapchainComposition` | `gpu.rs:7899` | Use the raw query with a claimed window |
| `SDL_SetGPUSwapchainParameters` | `gpu.rs:8011` | `gpu/device.rs:319` |
| `SDL_GPU_SWAPCHAINCOMPOSITION_HDR_EXTENDED_LINEAR` | `gpu.rs:4370` | `SwapchainComposition::HdrExtendedLinear`, `gpu/enums.rs:471` |
| `SDL_GPU_SWAPCHAINCOMPOSITION_HDR10_ST2084` | `gpu.rs:4372` | `SwapchainComposition::Hdr10St2084`, `gpu/enums.rs:472` |
| `SDL_PROP_WINDOW_HDR_HEADROOM_FLOAT` | `video.rs:3664` | `Window::properties`, `video.rs:2101`, float getter in `properties.rs:446` |
| `SDL_PROP_WINDOW_SDR_WHITE_LEVEL_FLOAT` | `video.rs:3661` | Same float getter |

The current window path starts with `create_canvas` in
`crates/top-platform-sdl/src/lib.rs:873`. The two devices in
`crates/top-gfx-sdl/src/device.rs:25-28` own SDL renderers. In that crate's
`src/lib.rs:354-391,493-505,670-709` the window uses an RGBA8 composition
texture, rejects shader chains and copies to the renderer backbuffer.
`apps/top-app/src/shading.rs:2-12` routes Slang presets through a separate
GL presenter. Neither a canvas nor a GL context is an SDL GPU swapchain.
The combined beam path needs a common linear pass on the HDR presenter.
Keep an incompatible preset on its working SDR presenter and report that
fallback until the common pass is available.

The SDL GPU renderer itself rejects HDR10 at creation and caches the
backbuffer format and composition (`SDL/src/render/gpu/SDL_render_gpu.c:1687-1691,
1795-1825`). Changing its device's swapchain behind its back can leave an
8-bit intermediate or have a vsync change restore SDR. Give the HDR presenter
ownership of the claimed window and its output pipeline.

* Poll [window properties][props] on the main thread and refresh on HDR state
  changes and display moves. Missing properties, invalid headroom or h ≤ 1
  mean SDR. Treat support for a format and usable headroom as separate checks.
* After claiming, [query composition support][support] and check the present
  mode. Prefer [extended linear FP16][composition] on Metal and scRGB hosts,
  then try HDR10 PQ. Check [the setter][set] and the resulting format before
  selecting a matching pipeline. On failure restore a working SDR presenter.
  Update uniforms as headroom changes without recreating a swapchain for
  each brightness change.
* SDL 3.4.22 uses extended linear sRGB and enables EDR on the Metal layer
  (`SDL/src/gpu/metal/SDL_gpu_metal.m:3685-3694,4034-4045,4615-4621`).
  Its Cocoa backend can report **potential** headroom when current headroom
  is one (`SDL/src/video/cocoa/SDL_cocoamodes.m:309-324`). [Apple][edr]
  distinguishes the two. Recheck after activation. The Windows conversion
  above follows `SDL/src/video/windows/SDL_windowsmodes.c:516-550`.

## Confidence and checks

The transfer functions, units and API contracts have high confidence from
the standards and platform documentation. Binding and renderer findings
are direct observations of the pinned sources. Actual headroom, OS tone
mapping and brightness under sustained full-screen white need display
measurements. The presets are hypotheses about visual preference.

Use synthetic black, white, grey ramps, colour bars and near-primary
highlights in `top_gfx::hdr`. Pass the same packed constants to the shader.
Compare its linear output with the CPU values before quantization, allowing
FP16 rounding, and its PQ output to within one 10-bit code. Verify that
turning the feature off or moving to an SDR display restores SDR and leaves
the reference scenes unchanged. An SDR CI runner can check the math and
fallback but cannot qualify the brightness of an HDR panel.

[ms-auto]: https://devblogs.microsoft.com/directx/auto-hdr-preview-for-pc-available-today/
[itm]: https://www.itu.int/dms_pub/itu-r/opb/rep/R-REP-BT.2446-1-2021-PDF-E.pdf
[srgb]: https://www.w3.org/TR/css-color-4/#predefined-sRGB
[crt]: https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1886-0-201103-I!!PDF-E.pdf
[white]: https://www.itu.int/dms_pub/itu-r/opb/rep/R-REP-BT.2408-7-2023-PDF-E.pdf
[matrix]: https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.2087-0-201510-I!!PDF-E.pdf
[pq]: https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.2100-3-202502-I!!PDF-E.pdf
[edr]: https://developer.apple.com/videos/play/wwdc2022/10113/?time=818
[scrgb]: https://learn.microsoft.com/en-us/windows/win32/direct3darticles/high-dynamic-range
[props]: https://wiki.libsdl.org/SDL3/SDL_GetWindowProperties
[composition]: https://wiki.libsdl.org/SDL3/SDL_GPUSwapchainComposition
[support]: https://wiki.libsdl.org/SDL3/SDL_WindowSupportsGPUSwapchainComposition
[set]: https://wiki.libsdl.org/SDL3/SDL_SetGPUSwapchainParameters
