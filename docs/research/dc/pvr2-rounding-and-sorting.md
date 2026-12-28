<!-- SPDX-License-Identifier: MPL-2.0 -->
# PowerVR2 (Holly / CLX2): rounding, precision, and sorting rules (R-03)

R-03 · Epic #2829 · Dreamcast only

This research note consolidates the Sega Dreamcast's PowerVR2 (Holly / CLX2)
Tile Accelerator (TA), Image Synthesis Processor (ISP), Texture and Shading
Processor (TSP), scaler, and frame-buffer rounding, precision, and sorting
rules in one cross-crate engineering reference. Normative per-module device
specifications live in the crate `//!` headers of
[`top-holly`](../../../crates/top-holly/src/lib.rs),
[`top-pvr2-format`](../../../crates/top-pvr2-format/src/lib.rs), and
[`top-pvr2`](../../../crates/top-pvr2/src/lib.rs); this document brings those
rules together alongside the reference divergences and the unknowns ledger.

It complements the earlier source-comparison note ([`pvr2.md`](pvr2.md), filed
under closed issue #2857) by adding the TA binning and quantization rules,
register and instruction-word summaries, ISP/TSP pass ordering, rounding
semantics, and the consolidated known-unknowns table. Under
[Plan D1, D7, and D8](plan.md#decisions) and
[ADR-0060](../../adr/0060-dreamcast-family.md#correction-2026-12-24--reference-for-the-picture),
Sega's *System Architecture* takes precedence over `refsw-offline` where they
conflict, and TopEmu's software renderer bytes in texture memory are the
bit-exact contract that any future GPU renderer must match.

## 1. Evidence and confidence model

No code or text from any external emulator is copied here; all rules are
re-expressed from hardware documentation, external test expectations, and
source readings recorded at pinned revisions.

### 1.1 Sources

| Key | Source | Role |
| --- | --- | --- |
| **S** | Sega Enterprises, *Dreamcast / Dev.Box System Architecture*, preliminary, 2 September 1999 ([R3](README.md#references)). Section citations follow the verified readings in `crates/top-holly`, `crates/top-pvr2-format`, `crates/top-pvr2`, and [`pvr2.md`](pvr2.md). | Primary hardware specification; wins over software references on conflict. |
| **R** | [`skmp/refsw-offline`](https://github.com/skmp/refsw-offline/tree/cd4551565257e3f567e9d87f3d518be6b45d05b2) (`cd4551565257e3f567e9d87f3d518be6b45d05b2`), paths under `src/`. | Picture comparison reference (ADR-0060 correction). |
| **F** | [`flyinghead/flycast`](https://github.com/flyinghead/flycast/tree/6c97987589022eb883dcdc02c02ed69f1c44d247) (`6c97987589022eb883dcdc02c02ed69f1c44d247`; scaler note also cites `b515623c6a88a10b76417891119cbe5c02faee23`), paths under `core/`. | Timing reference and GL write-path / dither / scaler comparison. |
| **L** | Nathan Keynes, [`lxdream`](https://github.com/lxdream/lxdream/tree/b3575f0af9f8251ab37d08c4206d97187c8a0fcd/test) (`b3575f0af9f8251ab37d08c4206d97187c8a0fcd`), TA test cases (`test/testta.c`, `test/testta*.data`, `test/testta2.data`, `test/testta4.data`, `test/testta5.data`, `test/testta-fail.data`; see [R-08](test-programs.md#lxdream-console-tests-l)). | External TA suite expectations (`single-source: lxdream` until backed by an archived console run log). |
| **K** | [`KallistiOS`](https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d) (`bc311e9a9c470a6c61df24e86e1465867d629c6d`), `kernel/arch/dreamcast/hardware/pvr/` (`pvr_buffers.c`, `pvr_misc.c`) and `include/dc/pvr/` (`pvr_header.h`, `pvr_regs.h`, `pvr.h`). | Corroboration of register offsets, VRAM view paths, and real-world software usage. |
| **T** | TopEmu: [`top-holly`](../../../crates/top-holly/src/lib.rs), [`top-pvr2-format`](../../../crates/top-pvr2-format/src/lib.rs), [`top-pvr2`](../../../crates/top-pvr2/src/lib.rs), [`top-machine-dc`](../../../crates/top-machine-dc/src/console.rs) (baseline [`4abcb504`](https://github.com/Tower-of-Power/topemu/tree/4abcb504e3c5947b8471f7bdd821aad1915a5374) and current tree). | Authoritative software contract for TopEmu pixel comparisons. |

### 1.2 Confidence levels

This document assigns one of four engineering confidence labels to each rule,
aligned with [CLEAN-ROOM.md](../../process/CLEAN-ROOM.md#confidence-levels) and
[R-08](test-programs.md#1-choosing-a-test):

| Label | `CLEAN-ROOM.md` mapping | Meaning |
| --- | --- | --- |
| `confirmed` | `hw-measured` | Backed by a published or archived run log on named console hardware. No PowerVR2 pixel or TA rule currently has an archived hardware run log in this repository. |
| `documented` | `official` | Explicitly stated in Sega's *System Architecture* (**S**) with no internal contradiction. |
| `provisional` | `consensus` / `single-source` | Adopted as TopEmu's working contract from **R**, **F**, **L** (author-reported test expectations without an archived console log), **K**, or a disambiguation of **S**, pending console confirmation. |
| `unknown` | `unknown` | Hardware behaviour is undocumented or contradictory across sources; every `unknown` item is tracked by a `U-NNNN` ledger file in `docs/unknowns/`. |

### 1.3 Notation and controlling CORE / TA registers

Bit extraction `bits(word, lo, width)` denotes `(word >> lo) & ((1 << width) - 1)`
on an unsigned 32-bit word.

All CORE scalar registers live at `0x005F_8000 + offset` (32-bit aligned; **S**
§8.4.2, §8.4.3, **T** [`core_regs.rs`](../../../crates/top-holly/src/core_regs.rs),
`documented` for offsets and printed reset values; unprinted reset values are
tracked in [U-5220](../../unknowns/U-5220-dc-holly-core-reset-and-reserved-bits.md)).

| Offset | Register | Reset | Relevant fields for rounding, precision, and sorting |
| --- | --- | --- | --- |
| `0x020` | `PARAM_BASE` | `0` | Upper bits (`[23:20]`, masked `0x00F0_0000`) forming the base of 21-bit word offsets into parameter RAM (32-bit VRAM view). |
| `0x02C` | `REGION_BASE` | `0` | 32-bit-view byte address (`& 0x00FF_FFFC`) of the first region array entry. |
| `0x030` | `SPAN_SORT_CFG` | `0` | Span sort control; exact bit-level effect on sorting is not yet modelled in **T** (`unknown`, [U-5245](../../unknowns/U-5245-dc-span-sort-cfg.md)). |
| `0x044` | `FB_R_CTRL` | `0` | `[3:2]` display depth (`0555`/`565`/`888`/`0888`), `[6:4]` `fb_concat`, `[15:8]` `fb_chroma_threshold`. |
| `0x048` | `FB_W_CTRL` | `0` | `[2:0]` pack mode (`0..6`, `7` reserved), `[3]` dither enable, `[15:8]` `K` constant, `[23:16]` `fb_alpha_threshold`. |
| `0x04C` | `FB_W_LINESTRIDE` | `0` | `[8:0]` scanline stride in 64-bit (8-byte) units. |
| `0x060`/`0x064` | `FB_W_SOF1` / `FB_W_SOF2` | `0` | Masked `0x01FF_FFFC`; bit 24 selects 64-bit texture path vs 32-bit display path; `SOF2` used for Type B interlace field 2. |
| `0x068`/`0x06C` | `FB_X_CLIP` / `FB_Y_CLIP` | `0` | Inclusive destination-coordinate clip bounds: X `[10:0]`..`[26:16]`, Y `[9:0]`..`[25:16]`. |
| `0x074` | `FPU_SHAD_SCALE` | `0` | `[8]` intensity shadow mode (1 = cheap shadow scale, 0 = two-volume parameter selection); `[7:0]` intensity scale in 256ths. |
| `0x078` | `FPU_CULL_VAL` | `0` | IEEE-754 float32 minimum determinant magnitude for small-polygon culling. |
| `0x07C` | `FPU_PARAM_CFG` | `0x0007_DF77` | `[21]` region header type (`0` = type 1 / 5 words, `1` = type 2 / 6 words). |
| `0x080` | `HALF_OFFSET` | `0x0000_0007` | `[0]` ISP depth/edge `+0.5` pixel centre, `[1]` TSP attribute `+0.5` pixel centre, `[2]` texel centre offset (`-127/256`). |
| `0x084` | `FPU_PERP_VAL` | `0` | Perpendicular-polygon comparison value (`unknown`, [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md)). |
| `0x088` | `ISP_BACKGND_D` | `0` | Background plane `1/W` depth; low 4 bits (`[3:0]`) forced to zero. |
| `0x08C` | `ISP_BACKGND_T` | `0` | Background tag: `[2:0]` vertex offset, `[23:3]` parameter word address, `[26:24]` skip, `[27]` shadow, `[28]` cache bypass. |
| `0x098` | `ISP_FEED_CFG` | `0x0040_2000` | `[0]` pre-sort enable for type 1 region headers (`1` = submission order, `0` = per-pixel auto-sort). |
| `0x0B0`/`0x0B4` | `FOG_COL_RAM` / `FOG_COL_VERT` | `0` | `00RRGGBB` fog colours for table fog and vertex fog. |
| `0x0B8` | `FOG_DENSITY` | `0` | `[15:8]` unsigned mantissa (`m / 128`), `[7:0]` signed 8-bit binary exponent `e`. |
| `0x0BC`/`0x0C0` | `FOG_CLAMP_MAX` / `FOG_CLAMP_MIN` | `0` | `AARRGGBB` per-channel colour-clamp upper and lower bounds applied before fog. |
| `0x0F4` | `SCALER_CTL` | `0x0000_0400` | `[15:0]` unsigned 6.10 vertical step, `[16]` horizontal half-scale, `[17]` Type B interlace, `[18]` field 2 select. |
| `0x118` | `Y_COEFF` | `0` | `[7:0]` outer-line vertical filter weight (`w_outer / 256`), `[15:8]` centre-line weight (`w_mid / 256`). |
| `0x11C` | `PT_ALPHA_REF` | `0x0000_00FF` | `[7:0]` punch-through alpha comparison threshold (`alpha >= ref` passes). |
| `0x124`..`0x130` | `TA_OL_BASE`, `TA_ISP_BASE`, `TA_OL_LIMIT`, `TA_ISP_LIMIT` | `0` | TA object-list and parameter-area base addresses and overflow limits. |
| `0x134` | `TA_NEXT_OPB` | unprinted ([U-5220](../../unknowns/U-5220-dc-holly-core-reset-and-reserved-bits.md)) | Read-only current next-OPB pointer in 32-bit words (initialized from `TA_NEXT_OPB_INIT` on `TA_LIST_INIT`). |
| `0x138`..`0x140` | `TA_ITP_CURRENT`, `TA_GLOB_TILE_CLIP`, `TA_ALLOC_CTRL` | `0` | Current parameter write pointer (RO), global tile grid (`[5:0]` cols-1, `[19:16]` rows-1), OPB sizes and growth direction. |

---

## 2. Depth representation (`1/W`), Z-compare, tie breaking, and coplanar handling

### 2.1 `1/W` representation and numeric precision

1. **Reciprocal depth convention** (**S** §3.7.9.1, `documented`): Every vertex
   carries a 32-bit IEEE-754 single-precision floating-point reciprocal depth
   `z = 1/W` (also denoted `1/Z` in **S**). Larger values are **nearer** to the
   viewer; smaller positive values are farther, with `+0.0` at infinity.
2. **Plane-equation evaluation** (**S** §3.3, **R** `refsw_tile.h:34–60`,
   `refsw_tile.cpp:111–129,248–250`, **T**
   [`setup.rs`](../../../crates/top-pvr2/src/setup.rs#L65-L85), `documented`
   for plane method, `provisional` for exact rounding):
   Holly has no span edge-walker. For each non-degenerate primitive, it fits a
   linear plane across the 32×32 tile from the first three vertices `(A, B, C)`
   expressed in tile-local coordinates `(x - tile_x*32, y - tile_y*32)`:
   ```text
   dx = ((z1 - z0)*(y2 - y0) - (z2 - z0)*(y1 - y0)) / det
   dy = ((z2 - z0)*(x1 - x0) - (z1 - z0)*(x2 - x0)) / det
   origin = z0 - dx*x0 - dy*y0
   z(x, y) = dx*x + dy*y + origin
   ```
   where `det = (x1 - x0)*(y2 - y0) - (x2 - x0)*(y1 - y0)`.
   For a quad (sprite), the fourth corner `D` carries only `(X, Y)`; its depth
   and attributes are evaluated from the plane defined by `(A, B, C)` (**S**
   §3.7.9, `documented`).
3. **Host-independent binary32 arithmetic** (**T**
   [`number.rs`](../../../crates/top-pvr2/src/number.rs), ADR-0068,
   `provisional`): **T** evaluates every plane operation in IEEE-754 binary32
   round-to-nearest-even via `top-hostfloat`, without fused multiply-add, so
   pictures are bit-identical across hosts. Any NaN is canonicalized to quiet
   NaN `0x7FC0_0000` on read (ADR-0068 rule N4) and compares false against all
   values (including itself) except `NotEqual` (`!=`).
4. **Hardware mantissa truncation** (`unknown`,
   [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)): Neither
   **S** nor **R** specifies whether CLX2 silicon truncates `1/W` mantissa bits
   or uses a narrower internal floating-point format inside the ISP Z-buffer or
   plane evaluator. **R** stores and compares full binary32 floats with no
   mantissa reduction or epsilon (`refsw_pixel.cpp:440–486`).
5. **Background depth initialization** (**S** §§3.4.1, 8.4.2, **T**
   [`isp.rs`](../../../crates/top-pvr2/src/isp.rs#L86-L102), `documented` for
   mask/tag, `provisional` for full-tile coverage): When a region entry has
   `keep_z = 0`, all 1,024 pixels of the tile are initialized to:
   - `depth = f32::from_bits(ISP_BACKGND_D & 0xFFFF_FFF0)` (low 4 bits masked
     to zero),
   - `tag = Some(ISP_BACKGND_T)`,
   - `inside = false`, `punched = false`.
   The background plane covers every pixel in the tile regardless of the
   coordinates of the three vertices referenced by `ISP_BACKGND_T` (**R**, **T**).
   When `keep_z = 1`, stored pixel depths and `punched` flags from the previous
   region entry are preserved, while `tag` is cleared to `None` and `inside` is
   cleared to `false`, so untouched pixels are not re-shaded (**R**, **T**,
   `provisional`).
6. **ISP vs TSP depth sample mismatch** (**S** §8.4.2, **R**
   `refsw_pixel.cpp:440–486`, **T**
   [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L195-L215), `provisional`):
   `HALF_OFFSET[0]` controls the ISP depth/edge sample offset (`+0.0` or `+0.5`)
   and `HALF_OFFSET[1]` independently controls the TSP shading sample offset.
   When the two bits differ, **R** reuses the ISP's stored pixel depth for
   perspective division during shading, whereas **T** re-evaluates the
   primitive's depth plane at the TSP sample point.

### 2.2 ISP Z-compare modes and Z-write disable

In the stored ISP/TSP instruction word, bits `31:29` encode the depth comparison
mode and bit `26` encodes `z_write_disable` (**S** §3.7.9.1, **T**
[`param.rs`](../../../crates/top-pvr2-format/src/param.rs#L354-L370),
[`isp.rs`](../../../crates/top-pvr2/src/isp.rs#L177-L188), `documented`).
Comparisons evaluate `new OP old`, where `new` is the incoming fragment's `1/W`
and `old` is the depth stored in the tile buffer (the final column is
non-normative explanatory guidance):

| Code (`[31:29]`) | Mode | Passing condition (`new` vs `old`) | Typical use under `1/W` (non-normative) |
| --- | --- | --- | --- |
| `0` (`000`) | `Never` | `false` | Suppress drawing without removing entry |
| `1` (`001`) | `Less` | `new < old` | Strictly farther than stored depth |
| `2` (`010`) | `Equal` | `new == old` | Exact coplanar match |
| `3` (`011`) | `LessOrEqual` | `new <= old` | Farther or equal |
| `4` (`100`) | `Greater` | `new > old` | Strictly nearer than stored depth |
| `5` (`101`) | `NotEqual` | `new != old` | Different depth |
| `6` (`110`) | `GreaterOrEqual` | `new >= old` | Standard nearer-or-equal HSR |
| `7` (`111`) | `Always` | `true` | Unconditional overwrite (HUD / 2D overlays) |

- **Z-write disable (`[26] = 1`)** (**S** §3.7.9.1, `documented`): When the
  comparison passes in the opaque pass or in a pre-sorted translucent pass, the
  pixel's tag is replaced (opaque) or its colour is blended (pre-sorted
  translucent), while the tile's stored depth remains `old`.
  - **Reference divergence:** **R** always writes `new` into the opaque depth
    buffer whenever the compare passes, ignoring `z_write_disable`
    (`refsw_pixel.cpp:440–486`). **T** follows **S** and preserves `old`.
- **Lists that ignore polygon Z-compare and Z-write disable** (**S**
  §§3.4.2.1, 3.4.3, `documented`): Punch-through and auto-sorted translucent
  passes ignore the polygon's Z-compare mode and `z_write_disable` bit, applying
  fixed per-list ordering rules (§3.3–§3.4).

### 2.3 Equal-depth tie breaking

**S** §§3.4.2.1 and 3.4.3 specify that at equal `1/W`, the earlier primitive in
list order is logically behind the later one (`documented`). To encode list
order deterministically across strips, arrays, and non-contiguous parameter
blocks, **T** assigns each primitive a monotonically increasing traversal index
`order` (`0, 1, 2, ...`) in object-list traversal order, independent of
parameter-memory addresses (**T**
[`passes.rs`](../../../crates/top-pvr2/src/passes.rs#L65-L85), `provisional`
for this specific counter representation of **S**'s list order).

For two fragments `A` and `B` at the same pixel in punch-through or auto-sorted
translucent sorting, **`A` is in front of `B`** if and only if (**S** §§3.4.2.1,
3.4.3, `documented`):

```text
in_front_of(A, B) := (A.depth > B.depth) || (A.depth == B.depth && A.order > B.order)
```

| Pass | Equal-depth rule in **T** (per **S**) | Behaviour in **R** | Confidence |
| --- | --- | --- | --- |
| Opaque | Governed by polygon Z-compare: `GreaterOrEqual`, `Equal`, `LessOrEqual`, `Always` replace the earlier tag; `Greater`, `Less`, `NotEqual`, `Never` keep the earlier tag. | Same compare, except Z-write-disable is ignored. | `documented` (**S** §3.7.9.1) |
| Punch-through | Peeled front-to-back (`in_front_of`). On equal `1/W`, **later** `order` is tested first. Against opaque depth, `depth >= opaque_depth` is admitted. | Treated as opaque (`depth >= old` unconditionally replaces tag/depth, bypassing alpha test). | `documented` (**S** §3.4.3) |
| Auto-sorted translucent | Peeled back-to-front (reverse of `in_front_of`). On equal `1/W`, **earlier** `order` blends first, then **later** `order`. Against opaque depth, `depth >= opaque_depth` is admitted; against a surviving punch-through pixel, strictly `depth > pt_depth` is required (**S** §3.4.3.2). | Each pass finds the minimum depth strictly greater than the previous layer (`depth > prev`), keeping only the first candidate at a winning depth. Equal-depth fragments after the first are silently dropped, and `depth == opaque_depth` is excluded (`refsw_lists.cpp:391–445`, `refsw_pixel.cpp:440–535`). | `documented` (**S** §3.4.2.1; PT tie rule `provisional` / **S** §3.4.3.2) |
| Pre-sorted translucent | Submission order (`order = 0, 1, ...`); each fragment tests its own Z-compare mode against current tile depth. | Runs the auto-sort loop regardless of pre-sort flag. | `documented` (**S** §3.4.2.2) |

**Worked tie-breaking example** (from [`pvr2.md`](pvr2.md#which-fragments-contribute)):
Suppose an opaque pixel (not punch-through) has `depth = 1.0`, and the
translucent list submits fragments in order `A(depth=2.0)`, `B(depth=2.0)`,
`C(depth=1.0)`, `D(depth=3.0)`.
- **T (per S):** `C` is admitted (`1.0 >= 1.0`) and blends first; `A` and `B`
  share `depth = 2.0` so earlier `A` blends before later `B`; finally `D`
  blends on top. Final blend order: **`C`, `A`, `B`, `D`**.
- **R:** Rejects `C` (`1.0` is not `> 1.0`), picks `A` at `2.0`, skips `B`
  because its next pass requires strictly `> 2.0`, and blends `D`. Final blend
  order: **`A`, `D`**.
Under ADR-0060, **T** follows **S** and blends all four fragments.

### 2.4 Coplanar polygons, depth bias, and culling

1. **Absence of a hardware depth-bias register:** No slope-scale or constant
   polygon-offset register appears in **S** §8.4.2 (see [`core_regs.rs`](../../../crates/top-holly/src/core_regs.rs)).
   As a consequence of the documented pipeline mechanisms (non-normative),
   coplanar layering on PowerVR2 relies on submission-order tie breaking
   (`GreaterOrEqual` in opaque/pre-sort, or later-on-top in auto-sort and
   punch-through), explicit software `1/W` nudging in vertex Z, or multi-pass
   region array entries (`no_flush` / `keep_z`).
2. **Coplanar precision sensitivity** (`unknown`,
   [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)): Two
   polygons lying in the same geometric plane with different vertex coordinates
   generate different `(dx, dy, origin)` plane coefficients; binary32 rounding
   differences of 1 ULP can flip equal-depth comparisons when software relies on
   exact equality rather than explicit `1/W` bias.
3. **Area culling and `FPU_CULL_VAL`** (**S** §3.7.9.1, **R** `refsw_tile.cpp`,
   **T** [`setup.rs`](../../../crates/top-pvr2/src/setup.rs#L106-L130),
   `documented` for modes/threshold, `provisional` for sign convention):
   Let `det = (x1 - x0)*(y2 - y0) - (x2 - x0)*(y1 - y0)` (positive for clockwise
   screen winding when `+X` is right, `+Y` is down). For odd-indexed triangles
   in a strip (`index & 1 != 0`), flip orientation: `turned = -det` (else
   `turned = det`). For quads, `det` is computed from corners `(A, B, C)`.

   | `ISP/TSP[28:27]` | `CullMode` | Culled when |
   | --- | --- | --- |
   | `0` (`00`) | `None` | Never culled by mode (still dropped if `\|det\| == 0` or NaN) |
   | `1` (`01`) | `Small` | `\|det\| < FPU_CULL_VAL` |
   | `2` (`10`) | `Negative` | `\|det\| < FPU_CULL_VAL` or `turned < 0` |
   | `3` (`11`) | `Positive` | `\|det\| < FPU_CULL_VAL` or `turned > 0` |

   Any primitive with `!(|det| > 0.0)` (zero area or NaN) is unconditionally
   dropped.
4. **Perpendicular polygon threshold (`FPU_PERP_VAL`)** (`unknown`,
   [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md)): **S** §8.4.2 names
   `FPU_PERP_VAL` (`0x084`) as the comparison value for perpendicular polygons
   without publishing the comparison formula. Neither **R** nor **T** applies
   `FPU_PERP_VAL`.

---

## 3. Tile Accelerator submission order and ISP/TSP list sorting passes

### 3.1 Tile Accelerator (TA) binning, strip cutting, and submission order

The SH-4 feeds 32-byte (8-word) parameter units to `0x1000_0000` (store queues
or channel-2 DMA). The TA writes parameter blocks sequentially from
`TA_ISP_BASE` (`TA_ITP_CURRENT`) and bins object-list entries into 32×32-pixel
tiles across up to `40 × 15` tiles (`TA_GLOB_TILE_CLIP`, 600 tile pointers
maximum; **S** §§3.4, 3.7, **T**
[`ta.rs`](../../../crates/top-holly/src/ta.rs),
[`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs)).

1. **Five display lists** (**S** §3.4.2, `documented`, medium confidence on
   open/close edge cases per `ta.rs` quirk 1 and
   [U-5232](../../unknowns/U-5232-dc-ta-list-open-and-close.md)): PCW bits
   `26:24` select `0` Opaque, `1` Opaque Modifier Volume, `2` Translucent, `3`
   Translucent Modifier Volume, or `4` Punch-Through (`5..7` illegal). The first
   global parameter after `TA_LIST_INIT` / `TA_LIST_CONT` or an `EndOfList`
   opens its list and writes the end marker `0xF000_0000` to every tile's
   initial Object Pointer Block (OPB); subsequent global parameters ignore the
   list field until `EndOfList` closes the list and raises its `SB_ISTNRM`
   completion interrupt (OPB initialization details: `provisional`,
   `single-source: lxdream` **L** `test/testta*.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L28-L32)).
2. **Strip cutting and winding preservation** (**L** `test/testta*.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L33-L37), `provisional`
   (`single-source: lxdream`)):
   - A polygon strip is cut into pieces of at most `group_vertices = strip_len + 2`
     vertices (`1, 2, 4, or 6` triangles per piece, from PCW bits `19:18` when
     PCW bit 23 `group_enable` is set; resets to 1 triangle / 3 vertices on
     `TA_LIST_INIT`).
   - When a strip is cut at `1` triangle (`3` vertices), the TA preserves
     alternating strip winding by handing over vertex 2 to replace vertex 0 on
     even cuts and vertex 1 on odd cuts, toggling `odd`.
   - When a strip is cut at `2`, `4`, or `6` triangles (an even number of
     triangles), the last two vertices shift to slots `0..2` with unchanged
     parity.
   - Within a stored multi-triangle strip entry (`bits 31:29 = 0xx`), bit
     `30 - n` (`T0..T5`) is set for each triangle `n` whose tile bounding box
     covers that tile.
3. **Triangle and quad array coalescing** (**L** `test/testta*.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L38-L41), `provisional`
   (`single-source: lxdream`)):
   A single-triangle piece emits a `TriangleArray` (`bits 31:29 = 100`) and a
   sprite emits a `QuadArray` (`bits 31:29 = 101`). If the immediately preceding
   piece was also an array touching the same tile and shares identical kind,
   `shadow`, and `skip` fields (`mask 0xE1E0_0000`), and its count is below 16,
   the TA increments the previous entry's 4-bit count (`bits 28:25`) in place
   rather than writing a new word.
4. **One-tile optimization flag** (**L**, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L42-L43), `provisional`
   (`single-source: lxdream`)):
   If a piece's grid-clipped bounding box spans exactly one tile, the TA sets
   bit 21 (`cache_bypass`) in the stored ISP/TSP word.
5. **Global and user tile clipping** (**L**, **K** `dc/pvr/pvr_header.h` as
   noted in `param.rs` quirk 7, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L51-L55), `provisional`
   (`single-source: lxdream`); mixed clip modes in
   [U-5234](../../unknowns/U-5234-dc-ta-mixed-clip-modes.md)):
   `UserTileClip` (`Disabled`, `Inside`, `Outside`, with `Reserved` acting as
   `Inside`) applies from every global parameter regardless of `group_enable`.
   A piece whose clipped tile set is empty stores no parameter block and no
   object-list entries.
6. **OPB allocation, growth, and overflow** (**L** `test/testta4.data`,
   `test/testta5.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L56-L69), `provisional`
   (`single-source: lxdream` for 8-word blocks); mixed block sizes in
   [U-5233](../../unknowns/U-5233-dc-ta-block-sizes.md), error recovery in
   [U-5224](../../unknowns/U-5224-dc-ta-illegal-parameter-and-overflow.md)):
   Each list selects OPB size `0, 8, 16, or 32` words in `TA_ALLOC_CTRL` and
   grows upward (`bit 20 = 0`) or downward (`bit 20 = 1`). When a tile's block
   fills its last word (`block_words - 1`), the TA writes a link (`0xE000_0000 |
   next_addr`) and allocates a fresh OPB from `TA_NEXT_OPB`. Parameter writes
   stop at `TA_ISP_LIMIT` (raising `TA_PARAMETER_OVERFLOW`) and never wrap past
   8 MiB VRAM. `TA_LIST_CONT` starts a continuation pass keeping `TA_NEXT_OPB`
   and `TA_ITP_CURRENT` (**S** §§3.7.3.4, 8.4.2, `documented`).
7. **Undocumented object-list code `110` and unterminated lists** (`unknown`,
   [U-5225](../../unknowns/U-5225-dc-object-list-entry-code-110.md),
   [U-5237](../../unknowns/U-5237-dc-pvr2-lists-without-end.md)): Both **R**
   (`refsw_lists.cpp:322–354`) and **T** skip object-list words whose top 3 bits
   are `110` without drawing; **T** bounds region and object-list walks to VRAM
   word capacity (`2,097,152` words) to prevent infinite loops on malformed
   hand-built lists.

### 3.2 Region array traversal and multi-pass tiles

CORE walks consecutive region entries from `REGION_BASE` until an entry with
`control[31] == 1` (`last`), which is also rendered (**S** §3.7.7, `documented`).
`FPU_PARAM_CFG[21]` selects the entry layout:

- **Type 1 (5 words, `FPU_PARAM_CFG[21] = 0`):** control word + 4 list pointers
  (opaque, opaque modifier volume, translucent, translucent modifier volume).
  Punch-through is absent; translucent sort mode comes from `ISP_FEED_CFG[0]`.
- **Type 2 (6 words, `FPU_PARAM_CFG[21] = 1`):** adds word 5 (punch-through
  list pointer); translucent sort mode comes from `control[29]` (`pre_sort`).

A list pointer with bit 31 set (`0x8000_0000`) is empty. Multi-pass tiles are
expressed by consecutive region entries using `control[28]` (`no_flush`,
suppressing frame-buffer write-out) and `control[30]` (`keep_z`, preserving the
tile depth buffer; **S** §§3.7.1.3, 3.7.7, `documented` for single-tile passes).
In **T** ([`series.rs`](../../../crates/top-pvr2/src/series.rs#L17-L25,L125-L138),
`provisional`, derived from **S** §§3.7.1.3, 3.7.7):

- A subsequent region entry **continues** the current tile's buffers whenever
  the next entry has `keep_z = 1` **or** the preceding entry had `no_flush = 1`:
  - A `keep_z = 1` entry following a flushed entry (`no_flush = 0`) still
    continues the tile's depth and accumulation buffers (even if it names a
    different tile coordinate).
  - A `keep_z = 0` entry following an unflushed entry (`no_flush = 1`) still
    continues the tile's accumulation buffers while re-initializing depth to
    the background plane.
- A **new tile** starts only at an entry with `keep_z = 0` that follows a
  flushed entry (`no_flush = 0`). At the start of a new tile, **T** clears depth
  and both accumulation buffers to `0` (`provisional`,
  [U-5243](../../unknowns/U-5243-dc-accumulation-buffers-at-tile-start.md)).

### 3.3 Per-tile rendering pass order

Within each region array entry, CORE executes six deterministic stages in order
(**S** §§3.4.1–3.4.5, **T**
[`series.rs`](../../../crates/top-pvr2/src/series.rs#L208-L229), `documented`):

1. **Tile setup / Background plane:** If `keep_z = 0`, fill all 1,024 pixels
   with `depth = ISP_BACKGND_D & !0xF`, `tag = ISP_BACKGND_T`, `inside = false`,
   `punched = false`. If `keep_z = 1`, preserve `depth` and `punched`, clear
   `tag = None` and `inside = false`.
2. **Opaque list:** Traverse opaque object list in order. For every covered
   pixel where `passes(compare, new_depth, pixel.depth)` holds, set
   `pixel.tag = Some(tag)` and, if `!z_write_disable`, set
   `pixel.depth = new_depth`.
3. **Punch-Through list (type 2 only):** See §3.4. Evaluates against the opaque
   depth buffer, peeling front-to-back with `PT_ALPHA_REF` alpha test.
4. **Opaque Modifier Volume list:** See §3.5. Evaluates against the post-opaque,
   post-punch-through tile depth buffer (opaque modifier volumes apply to both
   opaque and surviving punch-through pixels; **S** §3.4.5.3, `documented`).
5. **Opaque + Punch-Through shading and accumulation:** For every pixel with
   `pixel.tag = Some(tag)`, run the TSP shader using `pixel.inside` (area 1 vs
   area 0). If `pixel.punched` is true, override the shaded pixel's alpha to
   `255` (**S** §3.4.3, `documented`) before calling the blend unit. Clear
   `pixel.tag = None`.
6. **Translucent list (with Translucent Modifier Volumes in auto-sort mode):**
   Either per-pixel auto-sort (§3.4) or submission-order pre-sort (§3.4),
   blending directly into the tile's accumulation buffers.

After stage 6, if `no_flush = 0`, the tile's primary accumulation buffer is
passed to the horizontal/vertical scaler and frame-buffer packer (§4.5–§4.6).

### 3.4 Punch-through and translucent sorting passes

#### Punch-through pass (`PT_ALPHA_REF`)

Per **S** §§3.4.3, 3.4.5.3, 8.4.2 and **T**
[`passes.rs`](../../../crates/top-pvr2/src/passes.rs#L144-L181) (`documented`
for peeling and threshold; area-0 evaluation `documented` medium confidence):

1. Ignore the polygon's Z-compare mode and `z_write_disable` bit.
2. Track per pixel `done[p]` (initially `false`) and `tried[p]` (last failed
   candidate, initially `None`).
3. Repeat until no pixel has an eligible candidate:
   - Scan the punch-through object list in traversal order. A fragment `f` at
     pixel `p` is eligible when `!done[p]`, `f.depth >= tile.depth[p]` (at least
     as near as opaque/background), and (if `tried[p]` is `Some(last)`)
     `in_front_of(last, f)` (strictly behind the previously rejected fragment,
     breaking ties by smaller `order`).
   - Among eligible fragments at pixel `p`, select the **nearest** one
     maximizing `in_front_of` (largest `1/W`, then largest `order`).
   - For each pixel with a selected fragment `f`, record `tried[p] = Some(f)`
     and compute its TSP colour using **area 0** (unshadowed) parameters.
   - If `colour.alpha >= (PT_ALPHA_REF & 0xFF)`: mark `done[p] = true`, commit
     `tile.depth[p] = f.depth`, `tile.tag[p] = Some(f.tag)`, and
     `tile.punched[p] = true`. Otherwise discard `f` and continue peeling deeper
     candidates on subsequent passes.
4. Surviving punch-through pixels participate in opaque modifier volumes and
   are shaded once in stage 5 with final alpha forced to `255` prior to
   blending.

**Reference divergence:** **R** processes punch-through tags with a single
unconditional `depth >= old` pass and shades them as opaque, bypassing the
`PT_ALPHA_REF` peel loop entirely (`refsw_lists.cpp:391–445`,
`refsw_pixel.cpp:289–302`).

#### Translucent pass: auto-sort vs pre-sort

- **Auto-sort mode (`pre_sort = 0`)** (**S** §§3.4.2.1, 3.4.3.2, 3.4.5.3, **T**
  [`passes.rs`](../../../crates/top-pvr2/src/passes.rs#L196-L234)):
  1. Ignore polygon Z-compare and `z_write_disable`.
  2. Maintain `drawn[p]` (most recently blended fragment, initially `None`).
  3. Repeat until no pixel has a remaining candidate:
     - A fragment `f` is visible at pixel `p` if:
       - `drawn[p] == Some(prev)` and `in_front_of(f, prev)` (`f` is in front of
         the last blended layer, breaking ties by larger `order`), or
       - `drawn[p] == None` and `tile.punched[p]` is false and
         `f.depth >= tile.depth[p]`, or
       - `drawn[p] == None` and `tile.punched[p]` is true and
         `f.depth > tile.depth[p]` (**S** §3.4.3.2 excludes translucent
         fragments coplanar with a surviving punch-through pixel, `provisional`).
     - Among visible fragments at pixel `p`, choose the **farthest** one
       (minimizing `in_front_of`: smallest `1/W`, then smallest `order` on ties).
     - Evaluate the **translucent modifier volume** list at the chosen layer's
       per-pixel depth `next[p].depth` (**S** §3.4.5.3, `documented`).
     - Shade each chosen fragment with its per-layer `inside[p]` flag, blend it
       into its selected accumulation buffer, and set `drawn[p] = Some(f)`.
  4. **Post-pass depth buffer state** (`unknown`,
     [U-5240](../../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md)):
     **T** leaves `tile.depth` at the opaque/punch-through value. **R** resets
     its working depth to the largest finite binary32 on every pass (including
     the empty terminating pass), leaving a sentinel value if a subsequent
     `keep_z` region entry reads it (`refsw_tile.cpp:68–79`,
     `refsw_pixel.cpp:55–57`).
- **Pre-sort mode (`pre_sort = 1`)** (**S** §3.4.2.2, **T**
  [`passes.rs`](../../../crates/top-pvr2/src/passes.rs#L240-L262), `documented`):
  Traverse the translucent object list once in submission order (`order = 0, 1,
  ...`). For each covered pixel, test `passes(compare, depth, tile.depth[p])`.
  If passing, update `tile.depth[p] = depth` unless `z_write_disable` is set,
  shade with `inside = false` (translucent modifier volumes are skipped), and
  blend immediately.

### 3.5 Modifier volumes and two-volume / intensity shading

1. **Parity and volume combination** (**S** §3.4.5.1, **R**
   `refsw_lists.cpp:106–121,410–444`, **T**
   [`passes.rs`](../../../crates/top-pvr2/src/passes.rs#L106-L142)):
   - Initialize per-pixel `area[p] = false` and `odd[p] = false` at the start of
     a modifier-volume evaluation (once at winning opaque/PT depth, and once per
     auto-sorted translucent layer at that layer's depth).
   - For each triangle in the volume list, toggle `odd[p] = !odd[p]` at every
     covered pixel whose volume triangle depth satisfies `tri_depth >= pixel_depth`
     (note: inclusive edge coverage means a pixel lying strictly on a shared
     edge between two volume triangles toggles twice and cancels out,
     [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md)).
   - Inspect `ISP/TSP[31:29]` (`VolumeInstruction`):
     - `0` (`Normal`) or `3..7` (`Reserved`, `provisional`): continue volume.
     - `1` (`InsideLast` — inclusion volume): `area[p] |= odd[p]`, then clear
       `odd[p] = false` for every pixel (`documented`).
     - `2` (`OutsideLast` — exclusion volume): `area[p] &= odd[p]`, then clear
       `odd[p] = false` (**S** §3.4.5.1 formula vs prose contradiction tracked in
       [U-5240](../../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md),
       `unknown`; **T** and **R** follow the formula).
   - **Reference divergence:** **R** does not clear `odd[p]` after an inclusion
     volume, allowing parity to leak into subsequent volumes
     (`refsw_pixel.cpp:450–472,488–494`).
2. **Area 1 shading behaviour (`FPU_SHAD_SCALE`)** (**S** §§3.4.5.2–3, 8.4.2,
   **T** [`scene.rs`](../../../crates/top-pvr2/src/scene.rs#L104-L108),
   [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L190-L224,L315-L324)):
   - Applies only when a polygon has its `shadow` bit set (`PCW[7]` / object
     entry bit `24`) and `area[p] == true`.
   - **Two-volume parameter selection (`FPU_SHAD_SCALE[8] = 0`):** Polygon uses
     its second TSP word, second texture control word, and second set of
     per-vertex UV/base/offset attributes (`documented`).
   - **Intensity / cheap-shadow mode (`FPU_SHAD_SCALE[8] = 1`):** Polygon uses
     its single parameter set, multiplying base RGBA and offset RGB by
     `scale = FPU_SHAD_SCALE[7:0]` in 256ths (`(channel * scale) >> 8`,
     truncated, `provisional`). Offset alpha (used for vertex fog) is **not**
     scaled. If `TSP.use_alpha == 0`, base alpha is forced to `255` **after**
     intensity scaling (**S** §3.7.9.2, **T**
     [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L216-L220),
     `provisional`).
   - **Reference divergence:** **R** scales before float-to-byte conversion,
     applies intensity scaling even in two-volume mode and even when the
     polygon's `shadow` bit is clear, and ignores the second material's TSP word
     (`refsw_tile.cpp:195–243`, `refsw_pixel.cpp:209–252,414–430`).

### 3.6 Depth buffer read/write summary

| Stage / list | Reads tile depth? | Writes tile depth? | Honors polygon compare? | Honors `z_write_disable`? |
| --- | --- | --- | --- | --- |
| Region begin (`keep_z = 0`) | No | Yes (`ISP_BACKGND_D & !0xF`) | No | No |
| Region begin (`keep_z = 1`) | Preserves | No | No | No |
| Opaque | Yes | Yes (if pass & `!z_write_disable`) | Yes | Yes (**R** ignores) |
| Punch-Through | Yes (`>= opaque`) | Yes (on alpha pass) | No | No |
| Opaque Modifier Volume | Yes (`>= tile`) | No | No | No |
| Translucent (auto-sort) | Yes (`>= opaque`, `> PT`) | No in **T** ([U-5240](../../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md)) | No | No |
| Translucent Modifier Volume | Yes (`>= layer`) | No | No | No |
| Translucent (pre-sort) | Yes | Yes (if pass & `!z_write_disable`) | Yes | Yes |

---

## 4. Coordinates, fill rules, interpolation, shading, fog, blending, and packing

### 4.1 Vertex coordinates, tile binning, and subpixel offsets

1. **TA tile binning coordinate conversion** (**L** `test/testta*.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L44-L46,L353-L378),
   `provisional` (`single-source: lxdream`)):
   The TA does **not** snap stored vertex `(X, Y)` coordinates to an integer or
   fixed-point grid; raw IEEE-754 float32 bit patterns are stored verbatim in
   parameter memory. To compute a primitive's tile bounding box, each float32
   coordinate is mapped to a signed tile index:
   - Negative sign bit (`bits[31] == 1`): `-0.0` maps to tile `0`; every other
     negative value (including `-Inf` and negative NaN) maps to `-1` (left of
     or above the tile grid).
   - Non-negative (`bits[31] == 0`): exponent `>= 127 + 5 + 16` (`>= 2^21`,
     including `+Inf` and positive NaN) clamps to a far-right sentinel (`65536`);
     smaller non-negative values compute `floor(coord / 32.0)` exactly from the
     mantissa and exponent.
2. **ISP vertex coordinate precision and NaN handling** (**R** `refsw_tile.cpp`,
   **T** [`setup.rs`](../../../crates/top-pvr2/src/setup.rs#L204-L214),
   `provisional` / `unknown` [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)):
   During tile setup, any NaN in vertex `X` or `Y` is replaced with `0.0` before
   subtracting the tile origin (`tile_col * 32`, `tile_row * 32`). Neither **R**
   nor **T** applies subpixel snapping to vertex coordinates; whether Holly
   silicon quantizes vertex coordinates to a subpixel grid prior to plane setup
   is unverified (`U-5223`).
3. **Subpixel sample positions (`HALF_OFFSET`, `0x080`, reset `0x7`)** (**S**
   §8.4.2, **R** `pvr_regs.h:365–374`, `refsw_pixel.cpp:72–147`, **T**
   [`setup.rs`](../../../crates/top-pvr2/src/setup.rs#L194-L202),
   [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L200-L205),
   [`texture.rs`](../../../crates/top-pvr2/src/texture.rs#L261-L272)):
   - **Bit 0 (ISP depth/edge half-pixel offset):** `1` evaluates ISP edge and
     depth equations at `(col + 0.5, row + 0.5)`; `0` evaluates at `(col, row)`
     (`documented`).
   - **Bit 1 (TSP shading/attribute half-pixel offset):** `1` evaluates TSP
     colour, UV, and (in **T**) shading-point depth planes at
     `(col + 0.5, row + 0.5)`; `0` evaluates at `(col, row)` (`documented`).
   - **Bit 2 (TSP texel centre offset):** `1` shifts texture coordinates by
     `-127/256` texel before truncation (`trunc_to_zero(coord * 256 - 127)`);
     `0` uses `trunc_to_zero(coord * 256)` (`documented` for enable bit,
     `provisional` (`single-source: refsw-offline`) for `-127/256` arithmetic;
     [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)).

### 4.2 Edge equations and fill rules (half-open vs inclusive)

1. **Edge plane construction** (**R** `refsw_tile.cpp`, **T**
   [`setup.rs`](../../../crates/top-pvr2/src/setup.rs#L132-L161),
   `provisional`):
   For each directed edge `from → to` (`(A,B), (B,C), (C,A)` for triangles;
   `(A,B), (B,C), (C,D), (D,A)` for quads), let `sign = +1` if `det > 0` else
   `-1`, and `[dx_e, dy_e] = [to.x - from.x, to.y - from.y]`:
   ```text
   edge.dx     = -sign * dy_e
   edge.dy     =  sign * dx_e
   edge.origin =  sign * (dy_e * from.x - dx_e * from.y)
   edge(x, y)  =  edge.dx * x + edge.dy * y + edge.origin
   ```
2. **Inclusive vs half-open coverage rule** (`provisional` / `unknown`,
   [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md)):
   Both **R** and **T** use an **inclusive** test: a pixel sample `(x, y)` is
   covered when `edge(x, y) >= 0.0` for all 3 (or 4) edges. There is **no**
   top-left half-open tie-breaker in **R** or **T**.
   - **Consequences:** Adjacent primitives sharing an edge that passes directly
     through a pixel's sample point cover that pixel in **both** primitives.
     This causes double blending on shared translucent edges and double parity
     cancellation on shared modifier-volume edges.
   - **Hardware note:** **S** §9 (CORE/TA bug 25) records a silicon erratum
     where a gap adjacent to an edge just before the pixel centre is written
     twice on some revisions, indicating hardware edge classification differs
     from a pure `>= 0` test in edge cases. Exact silicon edge ownership
     remains open in [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md).

### 4.3 Attribute, UV, Gouraud, and offset-colour quantization and clamping

1. **TA colour packing (floating and intensity vertices)** (**L**
   `test/testta*.data`, **T**
   [`ta_bin.rs`](../../../crates/top-holly/src/ta_bin.rs#L47-L50,L380-L410),
   `provisional` (`single-source: lxdream`)):
   The TA converts every vertex colour to packed 32-bit `AARRGGBB` before
   writing parameter memory:
   - **Packed (`ColType::Packed`):** Stored verbatim.
   - **Floating (`ColType::Floating`):** Each float32 channel `c` is clamped to
     `[0.0, 1.0]`, multiplied by `256` and floored (`u = floor(256 * c)` in
     `0..=256`, with `c >= 1.0 → 256`, `c <= 0.0 → 0`), and stored as
     `u.saturating_sub(1)` (thus `0.0 → 0`, `1/256 → 0`, `0.5 → 127`,
     `1.0 → 255`).
   - **Intensity (`ColType::Intensity1` / `Intensity2`):** Vertex intensity `i`
     computes `s = floor(256 * clamp(i, 0.0, 1.0))` in `0..=256`. Each face RGB
     byte becomes `(face_ch * s) >> 8` (truncated down); face alpha is copied
     unscaled. Face colours persist across `TA_LIST_INIT`. Floating colour with
     two volumes behaves like `Intensity2` (**L** `test/testta2.data` 2.9.3,
     [U-5221](../../unknowns/U-5221-dc-ta-floating-colour-two-volumes.md),
     `provisional` (`single-source: lxdream`)).
2. **16-bit UV expansion** (**S** §3.4.4, §3.7.9, `documented`): When `uv16` is
   set (always true for sprites), a single 32-bit word stores the upper 16 bits
   of binary32 `U` in bits `31:16` and `V` in bits `15:0`. The TSP zero-extends
   the lower 16 bits of each to reconstruct binary32 values.
3. **Flat vs Gouraud perspective-correct interpolation** (**S** §§3.1.1.2,
   3.7.9.1, **R** `refsw_tile.h:73–110`, `refsw_pixel.cpp:209–252`, **T**
   [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L117-L137,L165-L214)):
   - **Flat shading (`gouraud = 0`):** Uses vertex 2 (the third vertex of the
     triangle, or corner `C` of a sprite) directly for base and offset colours
     (`documented`).
   - **Gouraud shading (`gouraud = 1`):** Each 8-bit ARGB component `c_k` of
     base and (when `texture && offset`) offset colour is weighted by vertex
     `1/W_k`, fitted to a linear plane `P(x, y)`, and divided by pixel `1/W`
     at the TSP sample point (`provisional`).
   - **Rounding divergence (`U-5223`):** **R** truncates the divided float to
     `u8` toward zero (`12.5 → 12`). **T** adds `0.5`, truncates non-negative
     results (`floor(v + 0.5)`), and clamps negatives to `0` and overflows to
     `255` (`12.5 → 13`), preventing constant-colour Gouraud polygons from
     darkening by 1 LSB due to floating-point division imprecision
     (`provisional`, [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)).
4. **Texture coordinate interpolation, addressing, and filtering** (**S**
   §§3.4.7, 3.6, 3.7.9.2–3, **R** `refsw_pixel.cpp:72–147`, `TexConv.h`, **T**
   [`texture.rs`](../../../crates/top-pvr2/src/texture.rs)):
   - **Perspective-correct UV:** Planes fit `u_k * tex_width * (1/W_k)` and
     `v_k * tex_height * (1/W_k)` and divide by pixel `1/W` (`documented`).
   - **Fixed-point quantization:** Scaled to 256ths of a texel, shifted by
     `-127` when `HALF_OFFSET[2] = 1`, truncated toward zero to signed `i32`
     `q`. Integer texel index is `q >> 8` (floor division); fractional weight is
     `q.rem_euclid(256)` in `0..=255` (`provisional`, `U-5223`).
   - **Addressing order (`documented`):** Per neighbour along each axis:
     `clamp` takes priority over `flip`; if neither is set, wrap modulo
     power-of-two dimension (`position & (size - 1)`). When flipping, odd
     tiles (`position & size != 0`) mirror via `!position & (size - 1)`.
   - **Texel bit expansion** (**S** §3.6.3, **T**
     [`texture.rs`](../../../crates/top-pvr2/src/texture.rs#L339-L371)):
     1-bit alpha expands to `0` or `255` in all layouts (`documented`). For
     4/5/6-bit channels, **T** replicates MSBs into low bits for twiddled
     textures and zero-fills for raster textures (`documented` per **S**
     §3.6.3), whereas **R** zero-fills in both. Format code `7` decodes as
     `ARGB1555`; the 1×1 mip level of `YUV422` stores `RGB565`
     ([U-5222](../../unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md),
     `documented`).
   - **YUV422 conversion** (**S** §3.6.1.2, **T**
     [`texture.rs`](../../../crates/top-pvr2/src/texture.rs#L372-L382),
     `documented` for coefficients, `provisional` for truncation): With
     `U' = U - 128`, `V' = V - 128`:
     ```text
     R = clamp_u8(Y + trunc(11 * V' / 8))
     G = clamp_u8(Y - trunc((11 * U' + 22 * V') / 32))
     B = clamp_u8(Y + trunc(55 * U' / 32))
     ```
     Note: **R** writes red into the low byte of its YUV output, swapping red
     and blue on little-endian hosts (`TexConv.h:235–304`).
   - **Bilinear filtering divergence (`U-5223`):**
     - **T (`provisional`):** Uses complementary weights `(256 - fx)` and
       `(256 - fy)`, sums all four weighted texels, then shifts right by 16
       (`>> 16`). Weights sum to `65536`, so four `255` texels produce `255`,
       satisfying punch-through's `PT_ALPHA_REF = 255` requirement (**S**
       §3.4.7.2.2).
     - **R:** Uses `(255 - fx)` and `(255 - fy)` and shifts each of the four
       terms `>> 16` **before** summing (`refsw_pixel.cpp:121–135`), turning
       four `255` texels at `fx = fy = 128` into `63 + 63 + 63 + 62 = 251`.
   - **Mip-map layout vs level selection:** Mip-map storage offsets are
     `documented` ([U-5222](../../unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md),
     resolved): 3 padding texel slots before the 1×1 level, then side `s >= 2`
     starts at slot `(s^2 + 8) / 3` (1 index byte per 4 texel slots after the
     2,048-byte codebook for 16-bit VQ). Hardware D-calculation equations,
     trilinear pass A/B blending weights, and bump-map brightness equations
     remain `unknown` ([U-5239](../../unknowns/U-5239-dc-pvr2-mip-level-and-bump-equations.md));
     both **R** and **T** currently sample the largest mip level, with **T**
     treating trilinear without mip maps as point sampling (`documented`, **S**
     §3.7.9.2).
   - **Ignore texture alpha (`TSP[19] = 1`):** Forces sampled texel alpha to
     `255` after filtering (`documented`).
5. **Shading combine, offset add, and colour clamp** (**S** §§3.7.9.2, 8.4.2,
   **T** [`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L225-L246,L274-L290)):
   When untextured (`ISP[25] = 0`), the shading instruction and offset colour do
   not apply and the colour is `base` (`documented`). When textured:

   | `TSP[7:6]` | `ShadeMode` | RGB before offset | Alpha |
   | --- | --- | --- | --- |
   | `0` | `Decal` | `tex.rgb` | `tex.a` |
   | `1` | `Modulate` | `product(tex.rgb, base.rgb)` | `tex.a` |
   | `2` | `DecalAlpha` | `mix(tex.rgb, base.rgb, tex.a)` | `base.a` |
   | `3` | `ModulateAlpha` | `product(tex.rgb, base.rgb)` | `product(tex.a, base.a)` |

   Offset RGB (when `ISP[24] = 1`) is added per channel with 8-bit saturation
   (`min(255)`). Then, if `TSP[21]` (`colour_clamp`) is set, all four ARGB
   channels are clamped to `[FOG_CLAMP_MIN, FOG_CLAMP_MAX]` before fog; if
   `min > max` on a channel, `min` wins (`min(c, high).max(low)`, `provisional`).

### 4.4 Factor scaling, fog rounding, and accumulation blending

#### Byte-factor scaling rule (`U-5223`)

Throughout shading combine (`product`/`mix`), table and vertex fog, and the
blend unit, 8-bit factors `f ∈ 0..=255` represent `[0.0, 1.0]`:

- **T (`provisional`, [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)):**
  Maps `f` to `w(f) = f + (f >> 7)` parts of `256` (`0..127 → f/256`,
  `128..255 → (f + 1)/256`).
  - `product(v, f) = min(255, (v * w(f)) >> 8)`.
  - `mix(a, b, f) = min(255, (a * w(f) + b * w(255 - f)) >> 8)`.
  Because exactly one of `f` and `255 - f` is `>= 128`, `w(f) + w(255 - f) == 256`
  for every `f ∈ 0..=255`, preserving both endpoints (`f = 0` and `f = 255`)
  exactly.
- **R (`refsw_pixel.cpp:164–195,259–292`):** Uses `w(f) = f` parts of `256`
  and complement `255 - f`, so `255 * 255 >> 8 = 254` (even a source-only blend
  with factor `One` loses 1 LSB on `255`).

#### Fog lookup and rounding

Per **S** §§3.4.8.1–2, **R** `refsw_pixel.cpp:305–430`, **T**
[`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L248-L271,L326-L343):

1. **Table coefficient (`FOG_DENSITY` + `FOG_TABLE[0..127]`):**
   - `density = mant * 2^-7 * 2^exp`, where `mant = FOG_DENSITY[15:8]`
     (unsigned) and `exp = i8(FOG_DENSITY[7:0])` (signed) (`documented`).
   - Clamp `x = depth * density` to `[1.0, 0x437F_FFFF]` (the binary32
     predecessor of `256.0`; `documented` range, `provisional` upper endpoint).
   - Extract IEEE-754 bits of `x` (with `bits(word, lo, width)` as defined in
     §1.3):
     - `index = (((bits(x, 23, 3) + 1) & 7) << 4) | bits(x, 19, 4)` selects one
       of 128 entries (8 power-of-two octaves × 16 entries per octave,
       `documented`).
     - `frac = bits(x, 11, 8)` (the next 8 mantissa bits) linearly interpolates
       from `this = FOG_TABLE[index][15:8]` (at `frac = 0`) toward
       `next = FOG_TABLE[index][7:0]` (at `frac = 255`):
       `coef = mix(next, this, frac)` (`provisional`,
       [U-5227](../../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md)).
     - Example: `x = 2.0625` (`index = 16`, `frac = 128`) with `this = 0`,
       `next = 255` yields `128` in **T** (`w(128) = 129`, `(255 * 129) >> 8 = 128`)
       and `127` in **R** (`(255 * 128) >> 8 = 127`).
2. **Fog modes (`TSP[23:22]`):**
   - `0` (`LookUpTable`, referred to as "table mode 1" in [`pvr2.md`](pvr2.md#fog)):
     Mixes RGB toward `FOG_COL_RAM` by `coef`; preserves alpha (`documented`).
   - `1` (`PerVertex`): Mixes RGB toward `FOG_COL_VERT` by `offset.alpha`;
     preserves alpha (`documented`). When a polygon has no offset colour
     (untextured or `ISP[24] = 0`), **T** skips vertex fog, whereas **R** mixes
     with `0` (scaling RGB by `255/256` and truncating; `refsw_pixel.cpp:340–400`).
   - `2` (`NoFog`): Colour unchanged (`documented`).
   - `3` (`LookUpTable2`, referred to as "mode 2" in [`pvr2.md`](pvr2.md#fog)):
     Replaces RGB with `FOG_COL_RAM` and sets alpha to `coef` (**S** §3.4.8.1,
     `documented`). **R** diverges by copying alpha from `FOG_COL_RAM` instead
     of `coef`.

#### Accumulation buffers and blend unit

Each tile pixel holds two 8-bit ARGB accumulation buffers: primary (`0`) and
secondary (`1`) (**S** §3.7.9.2, **T**
[`shade.rs`](../../../crates/top-pvr2/src/shade.rs#L292-L313), `documented`):

- Source colour `src = secondary` if `TSP[25] = 1` (ignoring the polygon's
  shaded colour completely), else the shaded pixel.
- Destination buffer `dst_buf = secondary` if `TSP[24] = 1`, else `primary`.
- Source factor `TSP[31:29]` and destination factor `TSP[28:26]` each select
  one of eight modes (applied channel-by-channel to A, R, G, B):

| Code | Factor | Value for source (`other = dst`) | Value for destination (`other = src`) |
| --- | --- | --- | --- |
| `0` | `Zero` | `0` | `0` |
| `1` | `One` | `255` | `255` |
| `2` | `OtherColour` | `dst[c]` | `src[c]` |
| `3` | `InverseOtherColour` | `255 - dst[c]` | `255 - src[c]` |
| `4` | `SrcAlpha` | `src.a` | `src.a` |
| `5` | `InverseSrcAlpha` | `255 - src.a` | `255 - src.a` |
| `6` | `DstAlpha` | `dst.a` | `dst.a` |
| `7` | `InverseDstAlpha` | `255 - dst.a` | `255 - dst.a` |

For each channel `c ∈ {A, R, G, B}`:

```text
dst_buf[c] = min(255, (src[c] * w(src_fac[c]) + dst[c] * w(dst_fac[c])) >> 8)
```

Both weighted products are added **before** discarding the 8 fractional bits,
and the sum saturates at `255` (`documented` for saturation, `provisional` for
`w(f)` in [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md)).

### 4.5 Scaler, clipping, and ordered dithering

When a region entry flushes (`no_flush = 0`), the primary accumulation buffer
passes through horizontal scaling, vertical filtering/scaling, clipping,
optional dithering, and packing (**S** §§3.4.9–3.4.12, 8.4.2, **T**
[`scale.rs`](../../../crates/top-pvr2/src/scale.rs),
[`frame.rs`](../../../crates/top-pvr2/src/frame.rs)):

1. **Horizontal half-scaler (`SCALER_CTL[16] = 1`):** Averages adjacent pixel
   pairs per channel `(p0[c] + p1[c]) >> 1` (truncating; reduces tile width
   from 32 to 16 pixels) **before** vertical filtering (**S** §3.4.11.1,
   `documented` for averaging order; truncation `provisional`, `U-5223`).
2. **Vertical filter and 6.10 resampler (`SCALER_CTL[15:0]`, `Y_COEFF`):**
   - `step = SCALER_CTL[15:0]` in unsigned 6.10 fixed-point (`0x0400 = 1.0`).
     At `step == 0x0400` rows pass through unfiltered (`documented`); treating
     `step == 0x0000` as unity is `provisional` (`single-source: Flycast`,
     `scale.rs` quirk 5).
   - **Magnification (`0 < step < 0x0400`):** Bypasses the 3-tap Y filter
     (`scale.rs:141–143`) and linearly interpolates adjacent unfiltered source
     lines using the 10-bit fractional position (`documented` that Y filtering
     applies only to reduction; interpolation rounding `provisional`, `U-5227`).
   - **Reduction (`step > 0x0400`):** Each source line is vertically filtered
     against its immediate vertical neighbours (repeating the top and bottom
     lines at column boundaries):
     ```text
     filt[c] = min(255, ((above[c] + below[c]) * w_outer + centre[c] * w_mid) >> 8)
     ```
     where `w_outer = Y_COEFF[7:0]` and `w_mid = Y_COEFF[15:8]` (for example
     `Y_COEFF = 0x8040` gives `1/4, 1/2, 1/4`; **S** §§3.4.11–12, 8.4.2,
     `documented`; truncation `provisional`, `U-5227`).
   - Destination line `y` samples source position `pos = y * step + phase`
     (with `phase = 0x0400` in Type B interlace field 2 when `SCALER_CTL[18:17]
     = 0b11`, else `0`), linearly interpolating adjacent lines with 10-bit
     fraction `frac = pos & 0x3FF`:
     `out[c] = (line0[c] * (1024 - frac) + line1[c] * frac) >> 10` (`provisional`,
     [U-5227](../../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md)).
   - **Type A (`step = 0x0401`) vs Type B (`step = 0x0800`):** At `0x0401`,
     **S** fig. 3-34 yields 479 complete lines from 480 drawn while the prose
     rounds to 480 (**T** follows fig. 3-34; **F** treats `0x0401` as unity;
     `provisional`). At `0x0800` with `SCALER_CTL[17] = 1` (Type B), field
     select (`SCALER_CTL[18]`) chooses even or odd source lines and `FB_W_SOF1`
     vs `FB_W_SOF2` (`documented`). **S** §9 CORE bug 24 (last-tile scaler
     artefact) is not reproduced (`unknown`, `U-5227`).
3. **Destination clipping (`FB_X_CLIP`, `FB_Y_CLIP`):** Inclusive bounds in
   post-scaler destination pixel coordinates (`min <= coord <= max`; **S**
   §3.4.9.2, `documented` for inclusive bounds; destination-coordinate timing
   `provisional` (`single-source: Flycast`), `scale.rs` quirk 5).
4. **Ordered 4×4 dithering (`FB_W_CTRL[3] = 1`):** Applies only to the four
   16-bit pack modes (`0..3`); 24-bit and 32-bit modes are never dithered (**S**
   §8.4.2, `documented`).
   - **T (`provisional`, `single-source: Flycast`,
     [U-5227](../../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md)):**
     Indexes the 4×4 ordered rank pattern provisionally adopted from **F**
     (`rend/gles/gles.cpp:353–372,1155–1179`; stored in
     [`frame.rs`](../../../crates/top-pvr2/src/frame.rs#L63-L64)) in
     **destination** coordinates `(x % 4, y % 4)`. For an RGB channel quantized
     to `width ∈ {4, 5, 6}` bits, **T** adds `rank >> (width - 4)` (values
     `0..15` for 4-bit, `0..7` for 5-bit, `0..3` for 6-bit), clamps to `255`,
     then truncates the low `8 - width` bits. Alpha is **not** dithered.
   - **Reference divergences:** **F**'s GL path applies the pattern in
     pre-scaler fragment coordinates and adds a constant `+1` byte unit to
     alpha. **R** implements neither dithering nor vertical scaling
     (`refsw_lists.cpp:447–486`).

### 4.6 Framebuffer write packing and display read-out

#### Write packing (`FB_W_CTRL[2:0]`)

Scaled, clipped, and (for modes `0..3`) optionally dithered ARGB8888 pixels are
packed by truncating discarded low bits (**S** §8.4.2, **T**
[`frame.rs`](../../../crates/top-pvr2/src/frame.rs#L163-L195), `documented` for
layouts and truncation; reserved mode `7` `provisional`):

| Mode (`[2:0]`) | Name | Bytes | Bit / byte layout (little-endian; blue lowest) | Dither | Top-bit / alpha rule |
| --- | --- | ---: | --- | --- | --- |
| `0` | `KRGB0555` (`RGB555`) | 2 | `[15] K[7]`, `[14:10] R[7:3]`, `[9:5] G[7:3]`, `[4:0] B[7:3]` | RGB | Top bit taken from `FB_W_CTRL[15]` (`K[7]`) |
| `1` | `RGB565` | 2 | `[15:11] R[7:3]`, `[10:5] G[7:2]`, `[4:0] B[7:3]` | RGB | No alpha stored |
| `2` | `ARGB4444` | 2 | `[15:12] A[7:4]`, `[11:8] R[7:4]`, `[7:4] G[7:4]`, `[3:0] B[7:4]` | RGB | Truncated `A >> 4` (undithered in **T**) |
| `3` | `ARGB1555` | 2 | `[15] A1`, `[14:10] R[7:3]`, `[9:5] G[7:3]`, `[4:0] B[7:3]` | RGB | `A1 = 1` iff `A >= FB_W_CTRL[23:16]` (`fb_alpha_threshold`) |
| `4` | `RGB888` | 3 | Byte 0 `B`, byte 1 `G`, byte 2 `R` | None | 24-bit packed; written byte-by-byte across VRAM view |
| `5` | `KRGB0888` | 4 | Byte 0 `B`, byte 1 `G`, byte 2 `R`, byte 3 `K` | None | Top byte from `FB_W_CTRL[15:8]` (`K`) |
| `6` | `ARGB8888` | 4 | Byte 0 `B`, byte 1 `G`, byte 2 `R`, byte 3 `A` | None | Full 8-bit alpha preserved |
| `7` | `Reserved` | — | No write in **T** (`provisional`) | — | Undocumented |

Pixel byte address is `(write_start + y * (FB_W_LINESTRIDE[8:0] * 8) + x * bytes)`.
When `write_start[24] = 1`, bytes write to the 64-bit texture memory view
(render-to-texture); when `0`, they translate through the 32-bit display view
(**S** §3.4.10, `documented`).

#### Display read-out (`FB_R_CTRL[3:2]`)

Display read-out always reads the 32-bit VRAM view without filtering (**S**
§§3.4.11, 3.4.13, 8.4.2, **T**
[`readout.rs`](../../../crates/top-pvr2/src/readout.rs), `documented` except as
noted):

| `FB_R_CTRL[3:2]` | Format | Bytes | Channel widening to 8-bit RGB | `CHROMA` pin |
| --- | --- | ---: | --- | --- |
| `0` | `RGB0555` | 2 | `R5 << 3 \| concat`, `G5 << 3 \| concat`, `B5 << 3 \| concat` | `1` (`provisional`, `U-5242`) |
| `1` | `RGB565` | 2 | `R5 << 3 \| concat`, `G6 << 2 \| (concat & 3)`, `B5 << 3 \| concat` | `1` (`provisional`, `U-5242`) |
| `2` | `RGB888` | 3 | `[R, G, B]` directly | `1` (`provisional`, `U-5242`) |
| `3` | `RGB0888` | 4 | `[R, G, B]` directly | `A >= fb_chroma_threshold` (`documented`) |

Here `concat = FB_R_CTRL[6:4]`. For `RGB565` green, **S** §8.4.2 names
`fb_concat[1:0]` (followed by **T**), whereas **R** uses `fb_concat[2:1]`
([U-5242](../../unknowns/U-5242-dc-frame-buffer-concat-bits-for-green.md),
`unknown`).

---

## 5. Known unknowns

The table below lists all open (and resolved) silicon questions in the Dreamcast
Holly / PowerVR2 sub-range (`U-5220..U-5245`) that affect TA binning, ISP/TSP
rounding, sorting, render-to-texture, or frame-buffer output. Adjacent Holly
DMA and YUV-converter questions live separately in
[U-5226](../../unknowns/U-5226-dc-ta-dma-timing.md),
[U-5235](../../unknowns/U-5235-dc-sort-dma-malformed-blocks.md), and
[U-5236](../../unknowns/U-5236-dc-yuv-converter-details.md).

| Unknown | Status | Component | Open question | Current contract in **T** | How to settle |
| --- | --- | --- | --- | --- | --- |
| [U-5220](../../unknowns/U-5220-dc-holly-core-reset-and-reserved-bits.md) | open | CORE registers | Read-back of reserved bits, trigger registers, unprinted reset values (including `TA_NEXT_OPB`), and other silicon revisions. | Documented reset values; `0` for unprinted/unmapped; writes stored verbatim. | Console register write/read-back probe (`0xFFFF_FFFF` / `0x0000_0000`). |
| [U-5221](../../unknowns/U-5221-dc-ta-floating-colour-two-volumes.md) | resolved | TA colours | Floating-colour layout combined with two modifier volumes. | Behaves as `Intensity2` (`provisional`, `single-source: lxdream` `test/testta2.data` 2.9.3). | Console run log confirming **L** case 2.9.3. |
| [U-5222](../../unknowns/U-5222-dc-texture-mipmap-offsets-and-reserved-format.md) | resolved | Textures | Mip-map byte offsets per format and texel format code `7`. | Slot `3` for 1×1, `(s^2 + 8) / 3` for `s >= 2`; code `7` = `ARGB1555`; 1×1 YUV = `RGB565`. | Settled by **S** §§3.6.2.4, 3.7.9.3. |
| [U-5223](../../unknowns/U-5223-dc-isp-tsp-internal-precision.md) | open | ISP / TSP precision | Internal `1/W` mantissa bits, vertex snapping, fixed-point widths for colours/UV, bilinear/blend/fog factor scaling, YUV and X-scaler truncation. | Binary32 via `top-hostfloat`; halves-up Gouraud; `w(f) = f + (f >> 7)`; sum-then-shift bilinear; truncating YUV and X-scaler. | Render-to-texture read-back of gradients, near-coplanar pairs, and `PT_ALPHA_REF = 255` tests. |
| [U-5224](../../unknowns/U-5224-dc-ta-illegal-parameter-and-overflow.md) | open | TA errors / overflow | Post-error unit recovery for reserved list/parameter types and multi-error mid-strip globals; overflow pointer behaviour. | Input drops illegal 32-byte unit; output follows **L** for limits and first mid-strip global, then ignores list. | Console TA test with tight limits and illegal sequences reading back VRAM and status pointers. |
| [U-5225](../../unknowns/U-5225-dc-object-list-entry-code-110.md) | open | Object list | CORE behaviour on undocumented entry code `110`. | Skipped without drawing (matches **R**). | Hand-built object list test on console. |
| [U-5227](../../unknowns/U-5227-dc-pvr2-sort-fog-dither-scaler.md) | open | Fog, dither, scaler | Fog fractional rounding, 4×4 dither pattern/phase/alpha, vertical scaler truncation, and **S** §9 CORE bug 24 last-tile artefact. | 8-bit fog mix preserving endpoints; 4×4 RGB-only dither in destination coords (`single-source: Flycast`); truncating Y-filter/10-bit lerp; bug 24 omitted. | Render-to-texture read-back of fog ramps, 4×4 colour blocks, and bright tile-crossing lines. |
| [U-5228](../../unknowns/U-5228-dc-pvr2-render-duration.md) | open | Render timing | Latency from `STARTRENDER` to ISP, TSP, and video end interrupts, and re-triggering before TSP end. | 1,024 bus clocks per region entry (min 1); ignores overlapping `STARTRENDER`. | Timestamp all three interrupts on console varying tiles and TA bytes independently. |
| [U-5232](../../unknowns/U-5232-dc-ta-list-open-and-close.md) | open | TA list state | Exact rules for opening/closing empty lists and `UserTileClip` persistence across `TA_LIST_INIT`. | `EndOfList` without open list is a no-op; `UserTileClip` persists across `TA_LIST_INIT`. | Console test sending bare `EndOfList` and checking `SB_ISTNRM` and clip persistence. |
| [U-5233](../../unknowns/U-5233-dc-ta-block-sizes.md) | open | TA OPB sizing | Downward OPB allocation stride when lists use differing block sizes in `TA_ALLOC_CTRL`. | Initial offset uses opaque block size; subsequent blocks step by open list's block size. | Console TA test with mixed 8/16/32-word OPB sizes and downward growth. |
| [U-5234](../../unknowns/U-5234-dc-ta-mixed-clip-modes.md) | open | TA user clip | Missing tile entries observed on hardware when a single list mixes user tile clip modes. | Applies each global's clip mode independently without omitting entries. | Console TA dump mixing `Disabled`, `Inside`, and `Outside` within one list. |
| [U-5237](../../unknowns/U-5237-dc-pvr2-lists-without-end.md) | open | Region / object lists | Hardware behaviour when region array or object list lacks a terminator. | Walk stops after `2,097,152` words (8 MiB VRAM size). | Hardware watchdog / hang probe (diagnostic only). |
| [U-5238](../../unknowns/U-5238-dc-pvr2-edge-coverage.md) | open | ISP edge / `FPU_PERP_VAL` | Shared-edge ownership (inclusive vs half-open fill rule, **S** §9 bug 25) and `FPU_PERP_VAL` rejection test. | Inclusive `>= 0` edge test; `FPU_PERP_VAL` ignored; drops only zero-area/NaN. | Console test blending two triangles sharing an edge through pixel centres, and varying `FPU_PERP_VAL`. |
| [U-5239](../../unknowns/U-5239-dc-pvr2-mip-level-and-bump-equations.md) | open | Mip D / bump maps | Hardware equations for mip level `D` (`Dcalc Ctrl`), trilinear weights, and bump-map brightness (`K1..K3`, `Q`, `S`, `R`). | Samples largest mip level; trilinear A = bilinear, B = 0; bump alpha = `255`. | Read equations from illustrated **S** copy and verify rounding via render-to-texture gradients. |
| [U-5240](../../unknowns/U-5240-dc-pvr2-exclusion-volumes-and-translucent-depth.md) | open | Exclusion / post-sort Z | Exclusion volume formula (`AND inside`) vs prose (`AND outside`), and tile depth retained after auto-sorted translucent pass. | Exclusion uses `area &= odd` (formula); auto-sort preserves opaque/PT depth. | Console test with overlapping inclusion/exclusion volumes and two-entry `keep_z` tile. |
| [U-5241](../../unknowns/U-5241-dc-texture-memory-written-during-a-render.md) | open | Render-to-texture / live VRAM | Visibility of CPU/DMA/TA writes or finished tiles written to VRAM during an in-progress render. | Snapshot input and separate output memory; strip buffers not modelled. | Console probe sampling a tile written earlier in the same render (depends on U-5228). |
| [U-5242](../../unknowns/U-5242-dc-frame-buffer-concat-bits-for-green.md) | open | Display read-out | Whether `RGB565` green uses `fb_concat[1:0]` or `[2:1]`, and `CHROMA` pin level in non-32-bit modes. | Uses `fb_concat[1:0]` (per **S** table); `CHROMA = 1` without alpha. | Digital video capture of `RGB565` output with `fb_concat = 1` and `4`. |
| [U-5243](../../unknowns/U-5243-dc-accumulation-buffers-at-tile-start.md) | open | Tile buffers | Initial contents of primary/secondary accumulation buffers and depth on a new tile or initial `keep_z = 1`. | New tile starts only at a `keep_z = 0` entry after a flushed (`no_flush = 0`) entry, clearing depth and both buffers to `0`. | Two-tile console probe reading secondary accumulation buffer in tile 2 without writing it. |
| [U-5245](../../unknowns/U-5245-dc-span-sort-cfg.md) | open | Span sort (`0x030`) | Bit fields of `SPAN_SORT_CFG` and whether non-zero values alter ISP/TSP sorting or pixel output. | Stored in `CoreRegs` (reset `0`); not consulted by `top-pvr2`. | Extract fields from **S** §8.4.2 and test overlapping scenes on console with non-zero bits. |

---

## 6. References

1. Sega Enterprises, *Dreamcast / Dev.Box System Architecture*, preliminary,
   2 September 1999: §§3.1, 3.3, 3.4, 3.6, 3.7, 8.4, 9.
2. `skmp/refsw-offline`, commit `cd4551565257e3f567e9d87f3d518be6b45d05b2`:
   `src/pvr_regs.h`, `src/refsw_tile.h`, `src/refsw_tile.cpp`,
   `src/refsw_lists.cpp`, `src/refsw_lists_regs.h`, `src/refsw_pixel.cpp`,
   `src/TexCacheEntry.cpp`, `src/TexConv.h`.
   <https://github.com/skmp/refsw-offline/tree/cd4551565257e3f567e9d87f3d518be6b45d05b2>
3. `flyinghead/flycast`, commits `6c97987589022eb883dcdc02c02ed69f1c44d247` and
   `b515623c6a88a10b76417891119cbe5c02faee23`:
   `core/rend/gles/gles.cpp`, `core/rend/gles/gldraw.cpp`,
   `core/rend/transform_matrix.cpp`, `core/hw/pvr/Renderer_if.cpp`.
   <https://github.com/flyinghead/flycast/tree/6c97987589022eb883dcdc02c02ed69f1c44d247>
4. Nathan Keynes, `lxdream`, commit `b3575f0af9f8251ab37d08c4206d97187c8a0fcd`,
   TA tests `test/testta.c`, `test/testta*.data`.
   <https://github.com/lxdream/lxdream/tree/b3575f0af9f8251ab37d08c4206d97187c8a0fcd/test>
5. `KallistiOS`, commit `bc311e9a9c470a6c61df24e86e1465867d629c6d`:
   `kernel/arch/dreamcast/hardware/pvr/pvr_buffers.c`, `pvr_misc.c`,
   `include/dc/pvr/pvr_header.h`, `pvr_regs.h`, `pvr.h`.
   <https://github.com/KallistiOS/KallistiOS/tree/bc311e9a9c470a6c61df24e86e1465867d629c6d>
6. TopEmu companion documents and crates:
   [`docs/research/dc/pvr2.md`](pvr2.md),
   [`docs/research/dc/plan.md`](plan.md),
   [`docs/research/dc/test-programs.md`](test-programs.md),
   [`docs/adr/0060-dreamcast-family.md`](../../adr/0060-dreamcast-family.md),
   [`crates/top-holly/src/`](../../../crates/top-holly/src/lib.rs),
   [`crates/top-pvr2-format/src/`](../../../crates/top-pvr2-format/src/lib.rs),
   [`crates/top-pvr2/src/`](../../../crates/top-pvr2/src/lib.rs).
