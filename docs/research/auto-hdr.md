# Auto HDR for SDR games

This note specifies an opt-in display transform for the game picture. A white
star can use the panel's spare brightness while its dark sky stays dark.
The same pixel always produces the same result at the same display settings.
There is no history, neighbourhood filter, per-title rule or feedback into
emulation, light probes, saves or movies.

Microsoft's [Auto HDR overview][ms-auto] illustrates the goal with luminance
maps. It does not publish an operator. [BT.2446-1 §2.1][itm] discusses
amplification of SDR artefacts and temporal instability. Those are particular
risks for flat palettes, scrolling tiles and single-frame flashes. The curve
below is a TopEmu design. It cannot recover clipped detail or distinguish a
white game subtitle from a white explosion. The shell marks its own pixels explicitly.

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
only to game colour that survives shell composition untouched.

Paper white `W` is the luminance of unexpanded SDR white. The default for an
absolute output is 203 cd/m², following [BT.2408-7 §2.1][white]. Use the
display's peak `P` in the same units. Limit P to 10,000 cd/m² and set
`H = max(1, P / W)`. Accept finite W from 1 through 10,000. Invalid W,
missing or non-finite P, and P at or below W give no boost. A default
calibration assumes no headroom. Resolve the settings once per display update.

## Inverse tone mapping

This is a display preference, independent of the emulated system. The
coefficients below are design choices. The luminance weights and the
primary conversions follow [BT.2087-0 Annex 1][matrix] and the D65 primary
definitions in [CSS Color 4][p3]. Off and zero headroom bypass the whole
operator, including the shadow adjustment.

For each preset, let `A` be the asymptotic increase in peak light and `B`
the maximum fractional increase in chroma. Resolve the three gains once
when display calibration changes. Use `expm1` for small amounts of spare light.

```text
E = min(H - 1, A (1 - exp(-(H - 1) / A)))
a = 0.05 min(E, 1)
b = B min(2 E, 1)
```

| Mode | A | B | White at H = 6 | White at H = 8 | Limiting white |
| --- | ---: | ---: | ---: | ---: | ---: |
| Off (default) | 0 | 0 | 1× | 1× | 1× |
| Subtle | 0.5 | 0.025 | 1.50× | 1.50× | 1.50× |
| Balanced | 1.2 | 0.05 | 2.18× | 2.20× | 2.20× |
| Vivid | 2.2 | 0.08 | 2.97× | 3.11× | 3.20× |

Let `C` be linear Rec.709 in [0, 1]. Keep the sRGB decoder accurate. Apply
a small contrast adjustment to the game in linear light so black stays
zero and the gain below the knee is between 0.95 and 1.0. Use the same
gain on all three channels. A pure blue emitter at full code has luminance
0.0722 but drive 0.90722. It crosses the knee, as do saturated red and
magenta. Neutral 80% sRGB has drive about 0.604 and receives less than
0.004 extra light even at the Vivid limit.

```text
M = max(C)
Y = dot(C, (0.2126, 0.7152, 0.0722))
D = M - 0.1 (M - Y)
g = 1 - a (1 - M)²
t = clamp((D - 0.55) / 0.45, 0, 1)
T = M g + E t³
```

For `D ≤ 0.55` return `C g`, including exact black. The cubic adds light
with zero first and second derivatives at the join. The neutral ramp is
strictly increasing. Its base has positive derivative everywhere and the
added term is nondecreasing. In every colour `T ≤ 1 + E ≤ H`.

For highlights, expand chroma at fixed peak. With unit peak RGB `U`, the
following stretches every channel difference by the same positive factor,
preserving the linear RGB hue direction. Neutrals get zero stretch.

```text
U = C / M
s = 1 - min(U)
k = min(b s t³, dot(U, (0.016, 0.072, 0)))
Cout = T (U + k (U - 1))
```

The second bound on `k` permits signed extended sRGB without clipping in
either target gamut. Each row of the Rec.2020 matrix below and of the
linear Rec.709 to Display P3 matrix has coefficients at least
`(0.016, 0.072, 0)` component by component. The P3 rows, rounded, are
`(0.822462, 0.177538, 0)`, `(0.033194, 0.966806, 0)` and
`(0.017083, 0.072397, 0.910520)`. Thus every converted channel `q` of
`U` satisfies `k ≤ q ≤ 1`. Both transforms preserve neutral light, so the
stretched channel is `q + k (q - 1)`, between zero and one. Blue already
lies on the P3 boundary and gains light alone. Preserve signed components
until the primary conversion or extended-linear write.

## Composition and output

The desktop supplies up to two physical video rectangles per presentation,
one per compare pane. Library frames supply none even with a session in
the background. A debugger preview never supplies the main rectangle.
The SDL backend consumes the rectangles once. Test half-open bounds using
the same unfiltered source texel as the colour lookup, including while the
drawable is being resized. Bars and gaps between panes remain SDR.

The previous RGBA8 target cleared to opaque black, the game wrote zero
alpha and normal premultiplied meshes accumulated alpha. Standard panel
fills are opaque. A fading menu or glyph over the game left fractional
coverage and additive colour could leave zero. Scaling the whole result
by game white also changed opaque UI, even with no game. At the default
macOS white that scale was already one. The code alone cannot establish
the panel's response to switching the whole window to EDR.

On the HDR renderer the clear now writes alpha zero, an unblended opaque
RGB source writes one and every mesh uses zero for both alpha blend
factors. The RGB factors stay exactly as in ADR-0006 §3.4 and ADR-0074.
This is conservative. A rasterized mesh fragment disables HDR even for
transparent texels in a glyph quad or a screen overlay. The game marker
and a matching viewport are both required. Read-backs still return opaque
SDR. See SDL 3.4.22 `SDL/src/render/SDL_render.c:89-107` and
`SDL/src/render/gpu/SDL_pipeline_gpu.c:66-74` for the blend equations.

**CRT Beam.** Slang presets use the separate OpenGL presenter and take
precedence over Auto HDR. The desktop releases the HDR claim before
starting that presenter. Beam width, scanline contrast, warmth and history
are unchanged. A future shared floating-point beam path should expand
decoded game light before beam and mask modulation, deriving beam width
from the original SDR drive. Limit any resulting over-range RGB vector
by one gain `H / max(R, G, B)`. Applying the knee after scanlines would
change their relative strength.

**Extended linear.** UI white is 1.0 relative to native desktop SDR white,
independent of game calibration. On Apple EDR this is exactly 1.0 in the
swapchain. Only game pixels receive the calibrated white scale. The nominal
unit is 203 cd/m², so the default game scale is one and the relative
headroom follows the display. The OS controls the actual luminance.
On Windows [scRGB][scrgb] one unit is 80 cd/m². For SDL white scale S
and headroom h the panel peak is `80 S h` nits. Use `W / 80` for game
white and `S` for desktop white on Windows and Wayland. For instance a
200-nit desktop has white at 2.5 in the swapchain. Recompute H against
the same panel peak when the user changes W.

**HDR10.** Convert linear Rec.709 to linear Rec.2020 before applying PQ.
The rows below come from the D65 primary matrices in [BT.2087][matrix] and
[BT.2100-3 Table 2][pq], using `inverse(XYZ_from_2020) × XYZ_from_709`.
Each row sums to one to preserve neutral light.

```text
0.6274039  0.3292830  0.0433131
0.0690973  0.9195404  0.0113623
0.0163914  0.0880133  0.8955953
```

Multiply each resulting channel by W. UI white therefore equals W and
receives no expansion. The signal written to the 10-bit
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

At the audited revision the window path starts with `create_canvas` in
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

The CPU tests cover grey ramps, saturated sprites, gamut bounds, black,
preset ceilings and near-SDR displays. The offscreen Vulkan test draws
XRGB8888, RGB565, XRGB1555 and SDL mesh overlays into RGBA8. It compares
512 samples in 36 combinations of output, preset, calibration and viewports
against the CPU reference on an RGBA32F target. Allow absolute error below
0.0001 for shader arithmetic, including GPU powers versus double-precision
reference PQ. Linear UI white must equal 1.0 on EDR and S on scRGB exactly.
Verify that turning the feature off or moving to an SDR display restores
SDR and leaves the reference scenes unchanged. An SDR CI runner can check the math and
fallback but cannot qualify the brightness of an HDR panel.

[ms-auto]: https://devblogs.microsoft.com/directx/auto-hdr-preview-for-pc-available-today/
[itm]: https://www.itu.int/dms_pub/itu-r/opb/rep/R-REP-BT.2446-1-2021-PDF-E.pdf
[srgb]: https://www.w3.org/TR/css-color-4/#predefined-sRGB
[p3]: https://www.w3.org/TR/css-color-4/#predefined-display-p3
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
