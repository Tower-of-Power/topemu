<!-- SPDX-License-Identifier: MPL-2.0 -->
# CRT Beam on SDR and the path to HDR

The preset models the light from one progressive raster. It runs on the game
image before the UI. It has no history, rolling black frames or field timing.
The name describes the spatial spot. It does not select RetroTINK's temporal
"CRT Beam" black frame insertion mode.

## Evidence and scope

* **Official, product behaviour.** RetroTINK lists adjustable beams, a
  12-bit RGB pipeline and HDR10 with Rec. 2020 conversion [1]. Its RT4K
  experimental release notes [2] describe energy conservation (1.9.9.5),
  reducing mask loss (1.9.9.6) and compensating intensity modulation at
  fractional scales in linear light (1.9.9.7). The manufacturer's account
  of the RT5X backport [3] explicitly connects variable width, linear light,
  black level and gamma to the 4K. These sources document the controls and
  goals. They do not determine the kernels below.
* **Single-source, qualitative.** A tube focuses a finite spot onto phosphor.
  Focus, video bandwidth and phosphor pitch all limit detail. An aperture
  grille separates vertical stripes of red, green and blue [4]. The spot
  is roughly Gaussian and tends to widen with beam current. Light scattered
  in the faceplate and electrons scattered by the grille can illuminate
  nearby dark areas [5]. The cubic profile and short blur below approximate
  these effects. No spot dimensions or bandwidth were measured on a PVM.
* **Official, transfer functions.** BT.1886 Annex 1 uses exponent 2.4 in a
  reference display model matched to legacy CRTs [6]. TopEmu supplies
  encoded sRGB [10]. We use the sRGB 2.4 power curve with its offset and
  linear toe [7] in both directions. A pure 2.4 power on input and the sRGB
  toe on output would lose several near-black codes even with no effect.

## Reproducible model

These are original design parameters. Distances are in input texels, with
centres at half-integers. All light values are relative to diffuse white.

1. Decode each nearest input texel to linear RGB at source size. Keep it
   in RGBA16F so that values below 1/255 survive and the next pass can
   interpolate light directly. Extend the picture by repeating edge texels.
2. On each row interpolate the two adjacent centres with the cubic weight
   `t²(3 − 2t)` at horizontal phase t. This has zero slope at both centres
   and no negative lobes, so an RGB step stays sharp without overshoot.
3. For each row let Y be linear Rec. 709 luminance and P the largest
   channel. Set radius `r = 0.52 + 0.34 max(√Y, 0.9 P)`. The peak term
   also spreads saturated blue, whose Y alone is small. At distance d
   the profile is `(1 − 3u² + 2u³) / r`, with `u = min(|d|/r, 1)`.
   Its full width at half maximum is r. Its integral is one at every
   brightness. Darkening the gaps redistributes light within the raster.
4. Integrate over the physical output pixel. With
   `F(x) = x − x³ + x⁴/2` for positive x clamped to one, extended by odd
   symmetry, the average is `[F((d+h/2)/r) − F((d−h/2)/r)] / h` for
   footprint h input rows. The nearest row and its two neighbours cover
   the entire support at magnification. This is continuous across row
   boundaries even at 4.5 pixels/line (240 to 1080), 6 (1440), 9 (2160)
   and fractional high-DPI viewports. Fade the beam into ordinary bilinear
   sampling between 4 and 2 pixels/line. Below that the raster is unresolved.
   This preset targets enlargement and does not provide a minification filter.
5. Redistribute 4% of the light into a halo, averaging four bilinear
   samples at diagonal offsets of 0.65 texel. A constant field stays
   constant on average before highlight compression. No pedestal is added.
6. Cycle the favoured primary every physical output column of the filtered
   image. Rotate the result with the game. The three gains are permutations
   of `(1+2m, 1−m, 1−m)`. Each channel averages one over a uniform
   triplet, unlike blanking two channels and keeping only a third of their
   energy. Fade m from 0 to its full value between 2 and 4 columns per
   texel. No assumption about panel subpixel order is required.
7. For SDR, ease m from 0.14 to 0.028 as the unmasked peak rises from
   0.35 to 1. Budget for the strongest stripe in **every** phase using
   `x = peak × (1+2m)`. Leave x through 0.82 unchanged. Above that use
   `0.82 + 0.18 (x−0.82)/(x−0.82+0.18)`. Apply the ratio of mapped to
   original x to all channels together, then apply the grille and sRGB
   encode once. Black takes the identity branch. This avoids clipping
   individual primaries or tinting flat fields in the triplet mean.
   As the effects fade, scale the 0.18 shoulder width by the larger of
   the two visibility factors. With both unresolved, white stays white.
   A bounded SDR display cannot retain full white energy and dark gaps at
   the same time. The shoulder spends some highlight contrast to keep the
   gaps visible. Exact unit area applies before this step.

## Checking the model

`cargo test -p top-shader` validates and cross-compiles both passes for
GLSL 330 and 410, integrates the ideal spot and checks the headroom bound.
The Linux shader corpus measures the actual encoded output. To reproduce
the test with no display, run the following from the workspace root.

```sh
env -u DISPLAY -u WAYLAND_DISPLAY -u TOP_GL_RENDER_NODE \
  LIBGL_ALWAYS_SOFTWARE=1 MESA_GL_VERSION_OVERRIDE=3.3 \
  cargo test --locked -p top-gfx-gl shader_corpus -- --ignored --nocapture
```

On Mesa 26.3.1 llvmpipe the 240-row gray field (code 128) retained
99.95–100.33% of its linear light over output heights 1080, 1440, 1793
and 2160. The white end of the ramp retained 86.56% at 9× vertical scale.
At 48× a single line on black widened from 28 pixels at code 48 to 48
pixels at code 255, measured at half of each line's peak after the shoulder.
These are framebuffer measurements on synthetic inputs. They say nothing
about a panel's peak brightness or the frame time of a physical GPU.

## Surface audit

**Verified in source** at TopEmu `50c2b63b3` [10–12] and the pinned
SDL 3.4.22 [13–16]. These are code paths and API limits. No physical HDR
display was qualified.

| Path | Actual destination and constraint |
| --- | --- |
| Shared | Physical pixels, 8-bit premultiplied sRGB, blending on encoded values and RGBA8 readback. Surface configuration carries size only. ADR-0006 §3.6 reserves a separate decision for HDR. |
| Desktop GL (Linux and macOS) | librashader targets GLSL 330 or 410. The shader receives the destination size before rotation, unless a scaler requests a fixed multiple. Both the chain output texture and composition renderbuffer are RGBA8. Hardware sRGB conversion is disabled. The window receives a blit, readback uses unsigned bytes and `hdr` is false. A floating intermediate cannot change this limit. |
| SDL | `SDL_Renderer` on a window or software surface. The composition target and readback use RGBA32 (four bytes). A chain is rejected. Both `shaders` and `hdr` are false. Getting a Metal encoder measures acquisition time only. This backend does not claim an SDL GPU swapchain. |

The Linux window asks SDL for a 3.3 core GL context. The macOS path asks
CGL for a double-buffered 4.1 core format with 24 colour bits and hides
SDL's Metal view while the OpenGL drawable owns the window [17]. Enabling
EDR on the SDL view alone would miss the game with a preset active.

SDL's 2D renderer also has a distinct creation-time colour space property
[18]. TopEmu uses the default sRGB. Requesting linear sRGB can enable
an extended linear float layer on Metal. SDL's Vulkan renderer looks for
the corresponding surface pair but can fall back to the first advertised
format. Neither 2D renderer accepts a direct HDR10 request in this release.
Changing that property would still leave the 8-bit intermediate, encoded
mesh blending and absence of a Slang runtime on this path.

**Official API** [8, 9, 13]. SDL GPU starts in SDR. Claim the window first,
query `SDL_WindowSupportsGPUSwapchainComposition` and the present mode,
then check `SDL_SetGPUSwapchainParameters` and the resulting format.
`SDR_LINEAR` still stores 8-bit sRGB. The two HDR choices have different
contracts.

| SDL GPU composition | macOS Metal [14] | Linux Vulkan [15] |
| --- | --- | --- |
| `SDL_GPU_SWAPCHAINCOMPOSITION_HDR_EXTENDED_LINEAR` | RGBA16Float, extended linear sRGB and EDR on the Metal layer | R16G16B16A16_SFLOAT with EXTENDED_SRGB_LINEAR_EXT |
| `SDL_GPU_SWAPCHAINCOMPOSITION_HDR10_ST2084` | RGB10A2 and ITU-R 2100 PQ, accepted on macOS 11 or later | A2B10G10R10_UNORM_PACK32 with HDR10_ST2084_EXT |

Metal's support check tests API availability. On Vulkan, SDL enables
`VK_EXT_swapchain_colorspace` when available and checks the surface's actual
format and colour space together. Neither HDR entry has a fallback format in
that table. A Linux desktop, driver and compositor must expose the pair.
Do not infer output capability from the OS, a Metal renderer name or the
panel's marketing specifications.

## Headroom budget for a future presenter

**Proposed and testable, inactive on current surfaces.** For linear output
let H be current display peak divided by SDR white. Since `P ≤ 1` and
`r ≥ 0.52 + 0.306 P`, the maximum per-channel beam height is bounded by
`1/0.826`. For any distance, the cubic falloff is at most that for radius
one. Two adjacent radius-one falloffs sum to one. Integration, bilinear
filtering and the halo are convex averages, so the bound still holds for
mixed colours. At H of 2.5 through 4 choose
`m = min(1, (0.826 H − 1)/2)` before the spatial fade. The strongest
stripe then fits H without a shoulder. Full isolation needs about 3.63×.
Peak light can exceed paper white while the flat-field mean stays unchanged.
For less headroom the conservative option is the SDR mapping.

* On EDR, write extended linear sRGB with 1 at SDR white. On scRGB, scale
  relative values by the platform's SDR white level. Track window HDR state,
  white level and headroom on changes [16]. Cocoa can report **potential**
  headroom when current headroom is one. Check the current NSScreen limit
  after enabling EDR [9, 16]. On Wayland, SDL can derive headroom from
  compositor colour information. Fall back to SDR on missing or stale data.
* For HDR10, convert linear primaries to BT.2020, scale by calibrated
  paper-white cd/m² and apply the inverse PQ EOTF of BT.2100 Table 4
  per component (absolute scale to 10,000 cd/m²) [8]. Sending relative
  linear values or sRGB codes to that surface gives the wrong luminance.
* A dedicated ADR must settle device/window ownership, a shader-capable
  presenter, colour and headroom negotiation, UI white and blending,
  screenshot mapping, display changes and SDR recovery. Verify those
  contracts on hardware and retain the existing SDR conformance suite.
  A swapchain flag alone cannot deliver HDR through either current path.

## References

1. [RetroTINK-4K Pro specifications](https://www.retrotink.com/product-page/retrotink-4k).
2. [RetroTINK-4K experimental firmware history](https://retrotink-llc.github.io/firmware/4k-experimental.html), December 2025.
3. [RetroTINK, CRT Sim Edition, Technical Details](https://www.retrotink.com/blog/surprise-release-rt5x-firmware-4-0-crt-sim-edition).
4. [Sam Goldwasser, CRT FAQ](https://www.repairfaq.org/sam/crtfaq.htm), pitch, spot size and aperture grilles.
5. [AAPM Task Group 18, Assessment of Display Performance for Medical Imaging Systems](https://www.aapm.org/pubs/reports/OR_03.pdf), §§2.3.1 and 4.7.1.
6. [ITU-R BT.1886](https://www.itu.int/rec/R-REC-BT.1886-0-201103-I/en), Annex 1 and Appendix 1.
7. [W3C CSS Color 4, sRGB](https://www.w3.org/TR/css-color-4/#predefined-sRGB).
8. [ITU-R BT.2100-3](https://www.itu.int/rec/R-REC-BT.2100-3-202502-I/en), Tables 2 and 4.
9. [Apple, Explore HDR rendering with EDR](https://developer.apple.com/videos/play/wwdc2021/10161/), CAMetalLayer and NSScreen.
10. [ADR-0006](../adr/0006-frontend-core-contract-and-video-backends.md) lines 1134–1136 and `crates/top-gfx/src/lib.rs:4–14,80–99`.
11. `crates/top-gfx-gl/src/shader.rs:70–111,132–170` and `renderer.rs:269–297,395,463,578–640,1136–1154,1467–1500` in the same directory.
12. `crates/top-gfx-sdl/src/lib.rs:355–396,493–507` and `device.rs:24–27,72–79,108–153` in the same directory.
13. [SDL GPU compositions](https://wiki.libsdl.org/SDL3/SDL_GPUSwapchainComposition) and [swapchain parameters](https://wiki.libsdl.org/SDL3/SDL_SetGPUSwapchainParameters).
14. [SDL 3.4.22 Metal](https://github.com/libsdl-org/SDL/blob/release-3.4.22/src/gpu/metal/SDL_gpu_metal.m) lines 369–372, 3640–3656, 4016–4045 and 4615–4619.
15. [SDL 3.4.22 Vulkan](https://github.com/libsdl-org/SDL/blob/release-3.4.22/src/gpu/vulkan/SDL_gpu_vulkan.c) lines 225–263, 9817–9855 and 12024.
16. [SDL window properties](https://wiki.libsdl.org/SDL3/SDL_GetWindowProperties), SDL 3.4.22 `src/video/cocoa/SDL_cocoamodes.m:309–324` and `src/video/wayland/SDL_waylandcolor.c:155–175`.
17. `crates/top-platform-sdl/src/lib.rs:706–724,873–882` and `cocoa_gl.rs:78–103,248–270` in the same directory.
18. [SDL renderer creation](https://wiki.libsdl.org/SDL3/SDL_CreateRendererWithProperties), SDL 3.4.22 `src/render/SDL_render.c:180`, `src/render/metal/SDL_render_metal.m:2216–2229,2286–2298` and `src/render/vulkan/SDL_render_vulkan.c:2195–2222,4576–4580`.
