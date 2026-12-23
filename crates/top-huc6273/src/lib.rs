//! # Hudson `HuC6273` Aurora
//!
//! The PC-FXGA adds Aurora to a PC-FX-derived board. The V810 writes commands to
//! a FIFO or starts a texture-memory command macro. The transformation engine
//! (TE) feeds the rasterizer and pixel engine (PE). A separate engine draws
//! sprites from texture memory into the same back buffer. Video Out sends the
//! front buffer to the lower `HuC6270` input of the `HuC6261`.
//!
//! The Japanese GMAKER manual [1] controls where sources disagree. Confidence
//! labels distinguish documented behavior, reference-only evidence, and
//! unresolved hardware details. G1 covers the board, host registers and
//! texture access, G2 the TE, G3 the PE, G4 video, G5 sprites and G6 timing.
//!
//! ## Register map (G1)
//!
//! **1. Host bus and reset values (official [1, 2, 5]).** Offsets below are byte
//! offsets from memory `0x80500000` or I/O `0x00500000`. The decode window is
//! 1 MiB. Functional registers have a 16-bit bus. An aligned V810 word write at
//! the FIFO base uses both aliases through dynamic bus sizing. The V810 bus
//! sends the low halfword first. Packed texture access explicitly uses aligned
//! 16-bit transfers. Unpacked mode uses one 16-bit lane per texel. See U-1753
//! for board confirmation and U-1759 for unsupported lanes. A reset of
//! “undefined” permits no guest dependency on a fixed value. Fields labeled
//! zero read as zero and software writes zero. Test-only exceptions are listed.
//!
//! | Offset | Access | Fields (MSB first) | Power-on / hard reset |
//! | --- | --- | --- | --- |
//! | `0x00, 0x02` | R/W | Read available FIFO words in bits 7:0. Write one raw command halfword to either alias | 32 free |
//! | `0x04` | R/W | 11:4 almost-empty free-word threshold (11:10 ignored and read zero), 3:0 almost-full threshold | `0x0205` |
//! | `0x06` | R/W | 4:0 command macro and direct-access bank | undefined |
//! | `0x08` | R/W | 15:1 macro start byte address, bit 0 zero | undefined |
//! | `0x0A` | R/W | 15:1 macro byte count, bit 0 zero. Write starts or queues | undefined |
//! | `0x0C` | R/W | IRQ enable mask (causes below) | `0x0000` |
//! | `0x0E` | W | IRQ clear, one clears a cause | — |
//! | `0x10` | R/W | Latched IRQ causes. Test writes replace the cause bits | AEMP set, remaining initial status unspecified |
//! | `0x12` | R/W | 16-bit command readback. CPU test write also sets RBDONE | undefined |
//! | `0x14` | R/W | 15:7 horizontal blank start, 6:0 horizontal blank end | `0x94A9` |
//! | `0x16` | R/W | 15:7 vertical blank start, 6:0 vertical blank end | `0x8193` |
//! | `0x18` | R/W | 10:8 SCT count high, 7:3 SCT bank, 2:0 SCT index high | undefined |
//! | `0x1A` | R/W | 15:8 SCT index low, 7:0 SCT count low. Write starts sprites | undefined |
//! | `0x1C, 0x1E` | R/W | Four result nibbles per register, group 0 or 4 in low nibble | undefined |
//! | `0x20, 0x22, 0x24, 0x26` | R/W | Sprite clip left (9 bits), top (8), right (9), bottom (8). Immediate | `0, 255, 0, 255` (clips all) |
//! | `0x28` | R/W | 15 SEL, 14 GSTD, 13 FGST, 12 CMBSY, 11 BCBSY, 10 VBL, 9 VSY, 8 CMPND, 7 RZBSY, 6 MBSY, 5 SBSY, 4 TBSY, 3 PBSY, 2:1 zero, 0 NTRM. Only 15:13 and 0 writable | Writable bits zero |
//! | `0x2A` | R | 15:12 unused and undefined, 11:8 sprite, 7:4 PE, 3:0 TE diagnostics | `0x00XX` per reset table |
//! | `0x2C` | R/W | 15:13 SVD11, 12 VOD, 11 DTT, 10:9 BCM, 8 ASWP, 7 HCE, 6 zero, 5:0 FSC. Values latch for use at swap | `0x1200` |
//! | `0x2E` | W | Bit 1 hard reset, bit 0 software restart | — |
//! | `0x2E` | R | Bit 10 texture width (0 = 9, 1 = 12), 9:8 bank count (0 = 8, 1 = 16, 2 = 32, 3 reserved), 3:0 chip revision. Others zero | Board and chip straps |
//! | `0x30` | R/W | Bit 0 holds TE immediately and forces TBSY high. Clear hold and restart to resume accepting new work | `0x0000` |
//! | `0x32` | R | 9:0 current TE microcode address, upper bits zero | undefined |
//! | `0x34–0x3A, 0x3E, 0x40` | — | Reserved | — |
//! | `0x3C` | R/W | 8:0 raster-hit comparator, immediate | `0x0000` |
//! | `0x42` | R/W | 16-bit memory test, software writes zero for normal operation | `0x0000` |
//! | `0x60–0x7E` | R | Sixteen 16-bit results, ascending halfword addresses | undefined |
//! | `0x80–0xFE` | W | 16-bit rasterizer test inputs, use only while TE held | unspecified |
//! | `0x10000–0x1FFFE` | R/W | Packed texture aperture, aligned halfwords | texture contents unspecified |
//! | `0x20000–0x3FFFE` | R/W | Unpacked texture aperture, aligned halfwords | same texture contents |
//!
//! **2. Error status (official [1]).** Bit 11 reports active drawing from
//! completion of an enabled SCT load until its last pixel. Bits 10:8 report
//! standby, start/latch, scan tables, load table, start drawing, drawing, done
//! as 0 through 6. Start/latch, start drawing and done each take one system
//! clock. Bits 7:4 respectively indicate memory access forbidden to PE,
//! texture access forbidden to PE, pixel FIFO empty and PE idle. Bits 3:0
//! respectively indicate TE microcode busy, undelivered primitive data, TE
//! using the front primitive-file bank and command FIFO state machine idle.
//! These signals are live.
//!
//! **3. Interrupt sources (official [1, 2, 3]).** Bits 15 through 0 of mask,
//! clear and status are shared. Masking leaves the latch intact. The board IRQ
//! controller receives Aurora on bit 0. For a same-cycle conflict per bit, a
//! status write wins over a hardware set, which wins over a clear write.
//!
//! | Bit | Cause and assertion event |
//! | --- | --- |
//! | 15 | RHIT, raster comparator changes from unequal to equal |
//! | 14 | HBL, programmed horizontal blank begins |
//! | 13 | VBL, programmed vertical blank begins |
//! | 12 | HSY, external active-low Hsync detected |
//! | 11 | VSY, external active-low Vsync detected |
//! | 10 | RBDONE, readback data posted |
//! | 9 | TESYNC, TE executes the sync command |
//! | 8 | SPDONE, sprite list completes |
//! | 7 | CMDONE, command macro finishes |
//! | 6 | PESYNC, PE executes a control write with PES set |
//! | 5 | AEMP, available words reach or exceed the almost-empty threshold |
//! | 4 | CSE, command packet sync/format error |
//! | 3 | AFL, available words fall to the almost-full threshold or below |
//! | 2 | OVF, attempted FIFO overflow may lose data |
//! | 1 | FSY, frame sync divider expires |
//! | 0 | Always zero |
//!
//! **4. CPU stream and recovery (official [1]).** Physical FIFO capacity is
//! 32 halfwords. Free count measures space, so packets larger than the FIFO
//! can stream while the TE consumes words. Status flags are independent of
//! their IRQ enable mask. A missing required terminator or an inconsistent
//! command length sets CSE. The chip can continue with an out-of-phase parser.
//! Recover from CSE or OVF with software restart. Software restart clears
//! FIFO contents and internal state machines except the memory controller,
//! and preserves programmable registers. It also releases engines stopped
//! by automatic frame sync or after clearing a TE hold. Wait 6 cycles
//! (approximately 300 ns) after restart or 10 (approximately 500 ns) after
//! hard reset before touching registers or issuing commands. Hard reset
//! restores power-on defaults. Other software restart use is unspecified.
//!
//! **5. Texture memory, one store (official [1]).** A bank contains 65,536
//! texels, indexed by `x + 256*y`. The documented card format uses 9-bit
//! texels. Packed access at byte offset `n` within the aperture reads the
//! low octets of texels `n` and `n+1` into low and high byte respectively.
//! Packed writes clear the upper texel bit for each affected texel. A packed
//! CMT, SCT or parameter word uses this same little-endian representation.
//! Unpacked access at byte offset `2*n` reads or writes texel `n` in bits
//! 8:0. The prose says all texel bits transfer and the original unpacked
//! diagram shows zero in 15:12, with an inconsistent width annotation.
//! The documented 9-bit format implies zero in 15:9 (U-1759). Direct access
//! takes its bank from `0x06` at each access. See U-1755 for retail straps.
//!
//! ## Command packets (G1–G3, G6)
//!
//! **6. Framing (official [1]).** Header bits 15:12 are opcode, 11:8 option,
//! 7:0 length `L`. The count excludes the header and includes the end
//! halfword `0xBEEF` even when omitted. The body is at most 254 halfwords.
//! Length zero on NOP uses no terminator. With NTRM set, the word at the
//! terminator position is consumed if it equals `0xBEEF`, otherwise it
//! begins a new header. Change NTRM only with the TE synchronized and FIFO
//! empty. An oversized length on a fixed-length command with NTRM set is
//! ignored and the normal operation executes. A zero length on a variable
//! primitive suppresses error and end detection and needs a restart. Reserved
//! opcodes, options and other malformed stream effects are in U-1759.
//!
//! **7. Primitive payloads (official [1]).** Opcodes 1, 2, 3 and 4 draw
//! triangle strip, independent triangles, polyline and independent lines.
//! `P` is X, Y, Z and `N` is Nx, Ny, Nz, each component one signed
//! `1.0.15` halfword. Normals are supplied unit length. `C` is one color
//! word with 15:12 zero (I-C in 11:0 or index). `UV` is two halfwords U
//! then V, each unsigned 8-bit in the low byte. Concatenate the fields in
//! the order shown. Length is payload words plus one.
//!
//! | Option | Ordinary vertex | Vertex completing a facet | Meaning |
//! | --- | --- | --- | --- |
//! | 0 | C P | C P | Vertex color |
//! | 1 | C P N | C P N | Vertex color and vertex normal |
//! | 2 | P | C P N | Facet color and facet normal |
//! | 4 | UV P | UV P | Texture, triangles only |
//! | 5 | UV P N | UV P N | Texture and vertex normal, triangles only |
//! | 6 | UV P | UV P N | Texture and facet normal, triangles only |
//! | 8 | P | P | Default color |
//! | 9 | P N | P N | Default color and vertex normal |
//! | A | P | P N | Default color and facet normal |
//!
//! The completing vertex is every vertex after the first two in a strip,
//! every third vertex in a triangle list, every vertex after the first in
//! a polyline and every second vertex in a line list. Reuse shared strip or
//! polyline vertices. For strips, reverse the winding convention on
//! alternating triangles. I-C primitives interpolate I and take the final
//! vertex's C. Indexed primitives use the final vertex's index throughout.
//! Textured lit primitives use the default color's I for TE lighting and
//! add the TE UV offsets to all texture coordinates.
//!
//! **8. Image, readback and synchronization packets (official [1]).** Lengths
//! are in halfwords following the header, with the nominal terminator. Rect
//! is left, top, right, bottom, one word each, X 9 bits and Y 8 bits. Image
//! data traverses the rectangle in row order, X fastest. `n` is pixel count.
//!
//! | Opcode/option | Body | Length | Effect |
//! | --- | --- | --- | --- |
//! | `0/0` | empty | 0 | NOP |
//! | `6/0` | constant Z, rect, n display words | n+6 (n ≤ 249) | Write display and common Z |
//! | `6/1` | rect, n color words | n+5 (n ≤ 250) | Write PE-selected texture bank, packed per quirk 15 |
//! | `6/2` | rect, n pairs of display then Z | 2n+5 (n ≤ 125) | Write display and per-pixel Z |
//! | `7/0` | X, Y | 3 | Read display back buffer or Z per RBSEL |
//! | `7/1` | X, Y | 3 | Read PE-selected texture bank |
//! | `A/0` | rect, display word, Z | 7 | Fill constant display and Z |
//! | `A/1` | repeated P | 3n+1 | Extend vertex-test bounds |
//! | `A/2` | empty | 1 | TE sync |
//! | `C/0` | TE address | 2 | Read one TE value |
//! | `D/0–C` | empty | 1 | Read PE register selected by option |
//! | `E/1–3` | 12-bit color (high four bits zero) | 2 | Write overlay LUT entry |
//! | `F/1–3` | empty | 1 | Read overlay LUT entry |
//!
//! Read commands deliver one word through `0x12`, regardless of PE write mask.
//! Upper bits of a texture readback are undefined above the returned value.
//! RBDONE orders the read. Opcodes 5 and B and unlisted options are reserved.
//!
//! **9. TE write packets and command register map (official [1]).** Opcode 8
//! takes the following payloads. Length is the payload size plus one. Matrices
//! are row-major. Address lists below are decimal and follow payload order.
//! Opcode C reads by the same addresses, including TE control at 255. The
//! addressed write cannot write 255. Only TE control has a defined reset,
//! `0x0000`. Writes take effect for subsequent commands.
//!
//! | Option | Body / format | Address(es) |
//! | --- | --- | --- |
//! | 0 | 16 object matrix values, `1.8.7` | 2, 4, 12, 14, 16, 20, 22, 30, 32, 34, 38, 40, 48, 50, 52, 54 |
//! | 1 | 9 normal matrix values, `1.0.15` | 56, 58, 60, 62, 64, 66, 68, 70, 72 |
//! | 2 / 3 | 3 light-vector values each, `1.0.15` | 74, 76, 78 / 80, 82, 84 |
//! | 4 | ambient, diffuse 1, diffuse 2, specular 1, specular 2, each `0.0.15` | 55, 57, 59, 61, 63 |
//! | 6 | TE control | 255 (read or whole-register packet only) |
//! | 7 | clip rect | 65, 67, 69, 71 |
//! | 8 | scale X, translate X, scale Y, translate Y, each `1.15.0` | 75, 77, 79, 81 |
//! | 9 | 4×4 mesh pattern | 73 |
//! | A | 16 source matrix values, format selected by operation | 97 + 2 times linear index |
//! | B | 6 vertex-test seeds, `1.8.7`, alias source matrix's first six words | 97, 99, 101, 103, 105, 107 |
//! | C | unsigned 8-bit U and V offsets, in separate halfwords | 86, 88 |
//! | D | 12-bit default color, upper bits zero | 90 |
//! | F | address then one value | As selected |
//!
//! TE control has bits 15:10 zero, 9 RJM (allow coincident projected
//! vertices), 8 MSH (disable mesh), 7:6 TTST (test, write zero), 5 LTEN
//! (light with ICM and a normal), 4 SPEN (specular with LTEN), 3 SOVF
//! (skip transform overflow check), 2 BCE (backface cull), 1 NNF (flip
//! normals facing negative view Z), 0 ICM (I-C mode, zero is indexed).
//!
//! **10. PE write packets and command register map (official [1]).** Opcode 9
//! writes one halfword (`L=2`). Opcode D reads the same selector.
//!
//! | Option | Register and bits | Reset |
//! | --- | --- | --- |
//! | 0 | Texture bank in 4:0 | `0000` |
//! | 1 | Target. Bits 2:1 enable Z and display writes respectively. Bit 0 selects Z (1) or display (0) for reads | `0006` |
//! | 2 | Display write mask, one enables that bit | `FFFF` |
//! | 3 | PE control (below) | `0200` |
//! | 4 | Clear Z, 16 bits | `0000` |
//! | 5 | Frame control. Bit 3 SWV, 2:1 BSL, 0 SWP | `000C` |
//! | 6 | Clear color, 16-bit display word | `0000` |
//! | 7 | I-C selection mask in 11:0 | `0E3F` |
//! | 8 | Flash I-C in 11:0 | undefined |
//! | 9 | Clear/copy texture bank in 4:0, intensity shift in 9:8 (0 none, 1 right one, 2 right two, 3 left one) | `0000` |
//! | A | Display clear mask, one enables that bit | `FFFF` |
//! | B | Copy X offset 8:0, 14:13 group width (0 = 4 banks, 1 = 1, 2 = 2, 3 reserved), 15 wrap | `0000` |
//! | C | Copy Y offset 7:0, 13 group height (0 = 2 banks, 1 = 1), 15 wrap | `0000` |
//!
//! PE control bits 15 through 0 are SSFT (shadow shift 1 or 2), FWOZ (use
//! zero fog contribution from Z), RSDW (brighten shadow), SDW (shadow),
//! WDM (320×200), C12M (unpacked color), ZCAT (force depth pass), OLEN
//! (overlay enable), PES (sync strobe, reads zero), DZD (disable dither),
//! TLEN (texture lighting), TLM (replace texture intensity instead of
//! modulating it), FOG, RFOG (reverse fog), FLSH-I and FLSH-C (flash
//! replacements). WDM, C12M and OLEN take effect at swap. I-C mask changes
//! apply to later drawing commands and to video after swap. Clear parameters
//! take effect for future clear operations. Overlay entries 1–3 have
//! undefined reset and take effect on completion of their write.
//!
//! ## Transformation and lighting (G2)
//!
//! **11. Matrix and bounds operations (official [1]).** The fixed-point
//! notation counts sign, integer and fractional bits. Signed halfwords use
//! two's complement. The multiply-accumulate uses 16-bit operands and a
//! 32-bit accumulator. The 15-fraction operation drops the bottom 15 bits,
//! including for mixed `1.0.15` × `1.8.7` operands. The 7-fraction operation
//! on two `1.8.7` operands keeps accumulator bits 22:7 and does not check
//! overflow. These matrix operations truncate. The manual warns against
//! using `0x8000` for `−1` when a `1.0.15` product could become `+1`.
//! A 3×3 operation uses the upper-left block of the stored 4×4 matrix.
//!
//! | Opcode A option | Body | Length | Result |
//! | --- | --- | --- | --- |
//! | 3 | 3-vector | 4 | Source 3×3 times command column, truncate 15 bits |
//! | 4, 5 | 4×4, 3×3 command matrix respectively | 17, 10 | Command times source, truncate 15 bits |
//! | 6, 7 | 4×4, 3×3 command matrix respectively | 17, 10 | Command times source, truncate 7 bits |
//! | 8 | empty | 1 | Destination 4×4 to source |
//! | 9 | empty | 1 | Destination 4×4 to object |
//! | A | empty | 1 | Destination 3×3 to normal |
//! | B | empty | 1 | Destination 4×4 to result |
//! | C | empty | 1 | Source first six words to result first six words |
//! | D | empty | 1 | All 16 result words to source |
//! | E, F | empty | 1 | Destination vector to light 1 or 2 |
//!
//! Destination scratch is valid over a contiguous sequence of matrix/copy
//! operations. Source and result survive unrelated commands except when
//! overwritten. Vertex test shares source storage. The guest seeds six
//! `1.8.7` extrema, extends them with object-transformed view-space XYZ,
//! then copies source to result and waits for TE sync. Result order is
//! Xmax, Ymax, Zmax, Xmin, Ymin, Zmin. For matrix copies, the result is in
//! row order. The copy-to-light prose's array notation is inconsistent
//! with its three-element destination. See U-1757 for storage precision
//! and edge cases that need capture.
//!
//! **12. Projection, rejection and culling (official [1]).** Apply the
//! object matrix to the column (model X, Y, Z, 1) to obtain `(X,Y,Z,W)`.
//! The guest composes projection × world-to-view × model-to-world in that
//! order. For the documented perspective matrix, `W = 1 − viewZ/f`.
//! Orthographic projection uses W = 1. Divide X, Y and Z by W, then apply
//! device scale and translation independently to X and Y. Map normalized Z
//! to depth with `65536*z + 65535`. The usual 256-wide centered scale is
//! (128, −128) with translation (128, 128).
//!
//! A vertex outside normalized X/Y `[-7,8)`, normalized Z `[-8.5,7]`
//! or device X/Y `[-4088,4096)` rejects the entire primitive. A point
//! beyond the eye plane also rejects the primitive. With SOVF, coordinates
//! can wrap instead of triggering the normal overflow rejection. Clip
//! surviving primitives to the device window in X/Y and the normalized
//! Z interval `(-1,0]`. TE window defaults require initialization.
//! BCE accepts counterclockwise triangle lists, counterclockwise odd
//! strip triangles and clockwise even strip triangles. A line with normals
//! is front-facing if at least one points in positive view Z. A line with
//! no normals ignores BCE. NNF reverses negative-Z normals for shading.
//! With RJM clear, coincident device XY vertices reject a triangle.
//! With RJM set, the resulting line or point uses the first stream vertex's
//! I and Z throughout. Divider precision, rounding at clip intersections,
//! and depth at the far-plane boundary are unresolved (U-1757).
//!
//! **13. Lighting (official model [1], arithmetic details unknown).** Work
//! in view coordinates. Multiply the model-space normal column by the normal
//! matrix. The guest supplies unit normal and light vectors and a rotation-only
//! normal transform. Ambient is constant and diffuse varies with the dot
//! product of the transformed normal and each light direction. Coefficients
//! already combine reflectance and light intensity. With specular enabled,
//! each light can add a view-directed highlight. The material provides the
//! starting I, with the default color providing it for lit textures. Facet
//! normals produce flat shading. Vertex normals produce pseudo-Gouraud
//! intensity across the primitive. Hue is selected separately (quirk 7).
//! The manual leaves the sign clamp, internal sum and multiply order,
//! specular reflection approximation and intensity quantization open
//! (U-1757). For comparison, `PCFXemu`'s single-source lighting model sums
//! ambient, each diffuse coefficient times the positive normal/light dot
//! product, and optional specular terms. The latter use the positive dot
//! product of the normal and the normalized light/view half-vector, raised
//! to the eighth power, times the specular coefficient. The view direction
//! is +Z. It applies a capture-fitted response with offset 0.34 and gain
//! 0.86 bounded to [0.34, 1.16] on some paths. Its notes attribute the fit
//! to S-Video captures of Same Game FX, where the plain model drew the
//! letters too dark. This model adopts the response for one path only: a
//! texel modulated by a lit vertex is multiplied by the response, without the
//! default color's I. TLM and untextured primitives keep the plain model
//! (single source, U-1757). Untextured lit intensity
//! is scaled at vertices, interpolated, truncated and clamped to 0–63
//! before I-C mask selection. These formulas are reference evidence [4].
//!
//! ## Rasterization and pixels (G3)
//!
//! **14. Buffers and coordinate conversion (official [1]).** Two 256×256
//! display buffers hold 16-bit words. Bits 11:0 are display color. Bits 15:12
//! can hold collision flags, overlapping overlay at 15:14, hidden-clear
//! validity at 13:12 and dither data at 15:13. Ordinary primitives offer
//! ones to the upper nibble and respect the PE mask to preserve selected
//! planes. Put Image's packet supplies the full word for raw data including
//! dither. Z is one unsigned 256×256 plane shared between frames. Larger
//! means nearer (0 farthest, `0xFFFF` nearest).
//!
//! Logical display X through 255 maps directly. For X 256–319, physical
//! X is `X − 256 + 64*(Y mod 4)` and physical Y is `200 + floor(Y/4)`.
//! The same mapping applies to Z. The command chapter explicitly applies it
//! to display-coordinate commands and registers even in narrow mode. Thus
//! `(256,0)` aliases `(0,200)` by the equation (the manual's worked example
//! says 201). The normal texture bank stays 256×256.
//!
//! **15. Depth, transparency and color (official [1]).** Ordinary 3D passes
//! when incoming Z is greater than or equal to stored Z, or whenever ZCAT
//! is set. The target register gates display and Z writes. Disable depth
//! compare when the target prevents Z access, since comparison would be
//! undefined. The display mask merges enabled bits into the old word.
//! Put Image and Fill explicitly write payload Z and honor destination
//! enables. Primitive C is flat, I can interpolate. Z and mapped UV vary
//! across a primitive. Triangle edge inclusion, subpixel and line endpoint
//! rules, interpolant precision and whether UV uses perspective correction
//! are unresolved (U-1757). `PCFXemu` samples triangles at pixel centers,
//! includes edge equality and uses screen-linear depth and reciprocal-W
//! weighted UV. Those choices are single-source [4] and need hardware
//! comparison, particularly at shared edges and across a clipped primitive.
//!
//! In I-C color, bits 11:6 are I and 5:0 are C. Valid masks are `0xFC7`,
//! `0xF8F`, `0xF1F`, `0xE3F` for I/C widths 6/3, 5/4, 4/5, 3/6, and
//! `0xFFF` for twelve bits. Packing keeps the high I bits above the low
//! C bits. Unpacking restores the selected bit positions. The indexed setup
//! uses ICM=0 and C12M=1 with the color in bits 8:0. With C12M set, PE
//! transfers bypass I-C packing and unpacking. Put Image to texture takes
//! 12-bit colors and packs them with the current mask, so a sprite table
//! sent this way needs indexed mode or data prepared for the packing. The
//! direct apertures never pack. The manual does not say whether Read Pixel
//! unpacks a texel. This model returns it as stored. The card's texture window
//! still has a physical texel width. A texture fetch uses the selected
//! bank and the U/V coordinates after offsets, within an 8-bit address
//! on each axis. Exact interpolation overflow and wrap timing are U-1757.
//! Zero texels suppress writes to both planes. The `HuC6261` transparency
//! test on video output is a later operation. TLEN applies TE intensity
//! to textures by modulating their I or replacing I when TLM is set.
//!
//! **16. Pixel effects (official [1], arithmetic limits unknown).** For
//! primitives with MSH clear, draw only if mesh bit `(Y mod 4)*4 + X mod 4`
//! is one. Mesh does not affect images, fill or sprites. Shadow preserves C
//! and shifts the destination I by one or two, right normally and left
//! with RSDW. The documented shadow example preserves Z. It can apply to
//! only opaque texture samples. Fog adds a depth-dependent brightness for
//! distance and reverse fog subtracts it. The example uses a dither term
//! plus a Z term but does not state the Z conversion, and its displayed
//! formula and near/far prose disagree if raw unsigned Z is used. DZD
//! removes the dither term, and so does FOG clear: the manual enables
//! dither with `FOG = 1, DZD = 0`. FWOZ can leave dither alone with fog
//! enabled.
//! Dither data comes from preloaded destination bits 15:13 of both buffers.
//! Flash can replace source I, C, or both with the corresponding fields of
//! the flash register. Use both flash selects for indexed pixels. Priority,
//! intermediate rounding and overflow when combining effects remain in
//! U-1757.
//!
//! ## Video and buffer turnover (G4)
//!
//! **17. `HuC6261` connection (official [1, 2]).** SEL=1 immediately switches
//! the lower `HuC6270` input to Aurora. Keep the upper/lower source wiring
//! and priority calculation in the compositor. For Aurora, disable the
//! displaced `HuC6270`'s BG and sprites at its R05 bits 7:6. Set both `HuC6261`
//! R00 bits 9:8 for display and clear both to hide it. Set R00 bit 3 for
//! 320 dots (approximately 7 MHz), clear it for 256 (approximately 5 MHz).
//! The manual prescribes `HuC6261` R04=`0x8000`, uses the existing R08
//! BG/SP priorities, requires matched BG and SP cellophane selectors in
//! R0E, and requires R0F=`0xFFFF` when using cellophane on Aurora.
//!
//! Video Out selects the front word, packs I-C into a 9-bit palette
//! index in 9-bit I-C mode, and sends the uncompressed 12-bit display field
//! with C12M=1. The 9-bit index is transparent at the `HuC6261` when its low
//! nibble is zero. SVD11 even selects display bit 11 as `VDATA`[11], required
//! in 12-bit color. SVD11 values 1, 3, 5 and 7 select display bits 12, 13,
//! 14 and 15 respectively. VOD forces all 12 output bits zero. The manual's
//! C12M indexed recipe uses a 9-bit palette index in bits 8:0. How the
//! `HuC6261` interprets arbitrary nonzero upper bits of a full 12-bit color
//! stays open in U-1752. There is no documented direct RGB444 path.
//! With OLEN set, a nonzero two-bit overlay selects LUT 1–3 ahead of the
//! normal display plane. LUT output uses the low nine bits. Overlay zero
//! selects the underlying display plane.
//!
//! **18. Video clocks and raster (official [1, 2]).** Horizontal timing
//! takes effect on the next Hsync. From falling Hsync, output begins at EHB
//! plus 6 pixel clocks in narrow mode or 7 in wide, and ends at SHB plus
//! the same delay. Program SHB = EHB + active width per the `HuC6261` chapter,
//! which resolves the wide-mode width conflict in Aurora's table (256 there).
//! Vertical timing takes effect on the next Vsync. After falling Vsync,
//! start at EVB Hsyncs and end at SVB Hsyncs. Program SVB = EVB + active
//! height (240 or 200). Recommended narrow values are EHB 61, SHB 317,
//! EVB 22, SVB 262. Wide values allow EHB 82–103, SHB 402–423, EVB 22–62,
//! SVB 222–262 with the paired differences above. Compare RHC continuously
//! with the scan count reset by Vsync. A write that creates a match triggers
//! RHIT. The Vsync reset itself suppresses the raster-0 match. Use 511 to
//! avoid raster hits in normal timing. RHIT trails the corresponding HSY
//! by several unspecified cycles.
//!
//! **19. Swaps and clears (official [1]).** BSL selects buffer 0, buffer 1,
//! exchange front and back, or retain them (values 0–3). SWP=1 requests a
//! switch at next Hblank (SWV=0) or vertical blank/sync interval (SWV=1).
//! The command chapter names Vblank and Appendix A describes waiting for
//! Vsync. The precise edge is in U-1756. The memory controller asserts
//! busy from the request through the clear, preventing buffer access.
//! Apply new display controls at swap. Clear the new back buffer and shared
//! depth only after selecting the new buffer. BCM 0 leaves both intact.
//! BCM 1 clears Z and writes masked clear color to the back buffer.
//! With DTT it also copies the new back buffer's former image to texture.
//! BCM 2 clears Z and copies texture color into the back buffer, using
//! clear color bits 15:12 for the upper nibble. BCM 2 disables DTT.
//! BCM 3 is reserved. Respect the separate clear mask.
//!
//! Clear-with-texture and display-to-texture use the clear texture bank and
//! copy offsets. Texture banks form groups of four across and two down
//! (0–3 above 4–7, then repeat). Select 1, 2 or 4 banks across and 1 or 2
//! down. Each bank's logical copy size is 256×256 or 320×200. Out-of-group
//! coordinates wrap independently by axis when enabled. Without wrap,
//! CWT fills the missing area with clear color per the X/Y field definitions
//! (the overview names default color), and DTT skips it. The intensity
//! shift applies to copied texture color, excluding constant fill.
//!
//! **20. Swap ordering (official [1]).** An ordinary PE register write can
//! pass a pending swap. A subsequent clear uses the clear registers as
//! they stand at the clear operation, so a change can affect that pending
//! swap. Frame control accesses wait on the memory controller. For ordered
//! updates, queue the real swap, then a frame control write with SWP=0,
//! then the updates. For sprites, follow the dummy write with a PE control
//! write with PES set, await PESYNC and only then write Sprite Control.
//! Memory registers and the FIFO have independent ordering.
//!
//! **21. Auto-swap and hidden clear (official [1]).** FSC counts Vblank starts
//! per FSY, where zero means 64. The divider continues with ASWP clear.
//! To enable automatic swaps, program ASWP then perform an explicit swap
//! to latch it. At automatic frame sync, TE, rasterizer, sprite and CMT
//! work stop, the PE finishes its current pixel, and memory is fenced
//! during swap and clear. Restart releases the engines and clears queued
//! work. It may run during clear, so new commands can enter while pixels
//! must still wait. If a previous Hblank swap is clearing, a conflicting
//! FSY swap/clear is ignored.
//!
//! Hidden clear operates in 256×240 only. The video side clears validity
//! while scanning the front buffer, and the next draw treats invalid depth
//! as cleared. Configure BCM=0 and DTT=0 to avoid bulk work, SWV=1 and
//! BSL=2. Allow drawing bits 13:12 in the PE mask. Set the same bits in
//! the clear mask and zero in clear color, and use sprite flag-set low
//! two bits with collision checks excluding them. During scanout, only
//! bits 15:14 are physically cleared according to clear mask and color
//! in addition to validity handling. If also used for collisions, set
//! both those mask bits and zero their clear value. HCE is independent
//! of ordinary swap clear. Exact invalid-pixel output and the two
//! validity-bit transition sequence remain in U-1756.
//!
//! ## Sprites (G5)
//!
//! **22. Sprite Control Table (official [1]).** Each SCT uses 16 packed
//! words, aligned to 32 bytes. Merge the high and low fields at sprite start.
//! The first byte address is `bank*65536 + index*32`. The start count is
//! literal for 1–2047 and zero means 2048. Process entries in ascending
//! order, including disabled entries in the count. An SCT list can cross
//! a bank. Window coordinates are in logical display space, with the
//! hardware applying the display address conversion. The reset clip draws
//! no sprites. Do not modify the live window while drawing.
//!
//! | Word | Bit fields |
//! | --- | --- |
//! | 0 | 15:13 level (0 skip, 1 basic, 2 basic with explicit Z, 3 zoom/rotate, 4 per-line parameters, 5–7 undefined), 9 V flip, 8 H flip, 4:0 source bank |
//! | 1 | 15 collision enable, 14 suppress visible pixel (PDD), 13 Z compare, 12 Z write, 11 zero, 10:8 result group, 7:4 collision OR pattern, 3:0 collision check mask |
//! | 2 | 9:0 display X |
//! | 3 | 8:0 display Y |
//! | 4 | 15:8 display height minus one, 7:0 width minus one |
//! | 5 | 15:8 source Y, 7:0 source X |
//! | 6 | 16-bit Z |
//! | 7 | 15:8 source height minus one, 7:0 width minus one |
//! | 8, 9 | Source-relative X and Y integer offsets, signed `1.15.0` |
//! | 10, 11 | X and Y source scan steps, signed `1.7.8` |
//! | 12 | 4:0 parameter bank |
//! | 13 | parameter offset, low three bits zero |
//! | 14, 15 | reserved zero |
//!
//! Level 0 stops processing that entry after word 0. Levels 1–4 read
//! through words 5, 6, 11 and 13 respectively. Levels 1 and 2 use unit
//! sampling. Level 1 uses the PE clear Z as its Z source. Levels 2–4 use
//! SCT word 6. Z compare and Z write are independent. Compare passes for
//! incoming Z ≥ stored Z. Later passing sprites win color at overlap.
//!
//! **23. Sprite scan and collision (official [1]).** In level 3, source
//! starts at the source origin plus offsets and a half-texel bias on each
//! axis. For each destination X step it advances by (`XScan`, `YScan`). For
//! each destination row it advances the starting point by (−`YScan`, `XScan`).
//! H and V reverse the relevant scan direction. A sample outside the
//! source rectangle is transparent, as is texel zero. For level 4, fetch
//! `XOff`, `YOff`, `XScan` and `YScan` anew for each destination row. An entry
//! is four packed words, and the table consumes eight bytes per row.
//! Table bases are 16-byte aligned, offset as declared in the main manual
//! in packed words (the supplement's CPU direct-access example uses byte
//! addresses). A sprite's parameter table stays within its selected bank.
//! See U-1757 for exact edge wrap and address-unit confirmation.
//!
//! For an opaque sprite pixel, read prior collision flags from display bits
//! 15:12. With collision enabled, AND those flags with the check mask and
//! OR into the selected result nibble. OR the set pattern into the existing
//! per-pixel flags even with collision testing disabled. Software clears
//! both result words before a new test pass. PDD suppresses visible color
//! while permitting collision work. GSTD forces visible writes over FGST or
//! PDD. With GSTD clear, FGST forces all sprites to be ghosts. Overlay,
//! dither and validity can consume some or all collision bits. Exact
//! collision behavior for depth-rejected opaque pixels stays in U-1757.
//!
//! ## Macro execution and completion (G6)
//!
//! **24. Macro DMA (official [1]).** The byte-count write can start with
//! any FIFO occupancy. Snapshot bank, even start and even count for the
//! active macro. Feed packed words into the same FIFO in address order,
//! crossing bank boundaries. CPU writes to FIFO are ignored while CMBSY
//! is set and AFW reads zero. Another count write while active arms one
//! pending macro (CMPND). Changes to the staged registers while pending
//! apply when it starts at the active macro's completion. Direct access
//! can select a different bank in the meantime because active macro
//! addressing is latched. SWP commands can occur inside macro streams.
//! CMDONE and CMBSY report macro completion. Whether CMDONE can precede
//! the last command side effect is in U-1756.
//!
//! **25. Timing available to G6 (official [1], estimates only).** TBSY,
//! RZBSY, PBSY, SBSY and MBSY report TE, rasterizer, PE, sprite and memory
//! controller activity separately. BCBSY identifies swap clear. VBL and
//! VSY are live display signals. TESYNC orders earlier TE work, including
//! result copies. PESYNC means PE work before the sync write has finished.
//! It needs the dummy frame-control write to fence a swap (quirk 20).
//! RBDONE means readable data is posted. SBSY spans the list operation
//! and SPDONE latches after the list finishes. Clearing causes through the
//! interrupt register has no effect on live video or busy flags.
//!
//! Published peaks are about 100,000 triangles/s, 5 million pixels/s
//! for textured primitives or depth-tested 3D, and 10 million pixels/s
//! for untextured pixels without depth testing. Full display/Z clear
//! is about 6–6.5 ms. These are aggregate figures. Command-specific
//! latency, stalls, precise FIFO drain and sprite/PE arbitration need
//! cycle measurements (U-1756). Use the V810 machine timeline for scheduled
//! effects. `PCFXemu` estimates roughly 4.295 or 2.148 V810 cycles per
//! pixel from the slow and fast rates. Its unlit and lit vertex estimates
//! are 215 and 240 cycles. These are single-source estimates. It posts
//! cause flags without connecting the external IRQ [4].
//!
//! ## Board, loader and software evidence
//!
//! **26. Board decode (official [2, 3], retail capacities corroborated
//! by [7, 8]).** Use the card as a separate PC-FX composition. The retail
//! PC-98 card has 2 MiB main RAM at `0x00000000–0x001FFFFF`, a 1 MiB
//! debugger/IPL ROM, and 1 MiB KING RAM (two 256K×16 DRAMs).
//! The developer gate array can address 16 MiB main RAM. The board ROM
//! selects 4-Mbit DRAM mode in KING. The gate-array documentation gives a
//! 16-bit ROM region at `0xF0000000–0xFFFFFFFF` with 1 MiB images. The
//! board register table lists debugger ROM at `0xFF000000–0xFFFFFFFF`
//! and 8-bit debugger parallel ports at `0xF8000000`, `0xF8000002` and
//! `0xF8000004`. Resolve exact mirror and card revision decoding in U-1754.
//! The 16-bit gate-array version register is at memory `0x80000CC0` or
//! I/O `0x00000CC0`. Retail value and Aurora configuration readback
//! remain in U-1755. The board interrupt mask is bit 0 at I/O `0xE40`
//! (one inhibits), and level 7 from ILR0 bits 2:0 at `0xE80` on reset.
//! The gate array's status reflects the Aurora level without an extra latch.
//!
//! **27. BIOS and parallel startup (single-source [4, 6], except the
//! documented decode above).** Use the 1 MiB card BIOS identified by SHA-1
//! `a9372202a5db302064c994fcda9b24d29bb1b41c`. Both retail games have
//! native PC-FX CD boot headers. The card BIOS reaches a RUN prompt in
//! reference observations. Its minimum hostless handshake is unknown.
//! `PCFXemu` intercepts `0xF8000000–0xFFEFFFFF` ahead of its BIOS mirror,
//! exposes an eight-byte repeating latch, and assembles halfword reads and
//! writes little-endian. Writes at offset 6 use low-nibble 8/9 to set/clear
//! status bit 3 at offset 4 and A/B to clear/set bit 2 there. The documented
//! board table lists only offsets 0, 2 and 4. The reference stub is evidence
//! of the expected handshake for its boot route (U-1754).
//!
//! **28. `HuEXE` subset and startup (single-source [4, 6]).** For G7, the
//! reference accepts `HuEXE001` with a 0x40-byte file header and big-endian
//! header fields. The segment count is at 0x0C. The table begins at 0x40,
//! stride 0x30, with file offset at +0x10, memory size at +0x14 and
//! destination address at +0x24. Copy segment bytes into main RAM. The
//! reference uses zero fill for segments with no file backing or a short
//! final segment. Header fields at 0x14, 0x18 and 0x1C give symbol record
//! table offset, its byte size and string table size, respectively. The
//! NUL-separated names follow the record table, in record order. Each
//! record is a 32-bit word with the address in the low 24 bits. Its
//! entry-point preference is `__start`, then `main`, then `0x8000`.
//! Align the entry PC by clearing bit 0. The direct-boot reference waits
//! a fitted 120 frames with the card BIOS running, copies segments, sets
//! V810 r3 to `0x00000E00` and resumes at entry. Treat these as reference
//! details pending a documented BIOS handoff. A deterministic loader needs
//! a specified start boundary, ordered code and data files, and validated
//! file and RAM ranges. Some startup recipes upload a separate data file
//! before executing the program image. Session identity must cover file
//! order and the start state. U-1754 tracks exact symbols, segment flags,
//! relocation, BSS and register/BIOS state beyond this modeled subset.
//!
//! **29. Scope evidence (single-source [4, 6], oracle coverage unknown).**
//! The feasibility scan found Aurora address loads in Same Game FX and
//! N-nyuu. `PCFXemu` reports Same Game FX using FIFO, transform, lit normal
//! layouts, texture and composition paths. Its Bully Off notes report
//! unpacked writes, lit textures, sprites and swap timing. Some of those
//! paths use title-specific approximations. The second N-nyuu disc is
//! identified only as data in the reference disc table. A command, MMIO,
//! timing and video-mode inventory per supported disc or upload still
//! needs oracle traces (U-1758). No traced usage is established by this
//! specification.
//!
//! ## Reference divergences and known unknowns
//!
//! **30. Source conflicts (official [1–3, 5] against single-source [4]).**
//! The V810 transfer order and 16-bit texture access described above take
//! precedence over `PCFXemu`'s most-significant-halfword-first shortcuts.
//! The manual uses one texture store, live status and read-only result and
//! TE-code address registers, and reserves offset 0x40. The reference
//! splits texture storage and accepts writes to those read-only registers.
//! The board address table calls 0x40 a PE test register, which the reference
//! models as a latch. The chip manual reserves it. The reference resets
//! timing, window and display registers to different values. Soft restart
//! preserves control registers. `PCFXemu` also clears framebuffer memory. The documented Aurora output enters the `HuC6261`
//! before composition. The reference overlays host pixels after it.
//! Hardware preserves raw display words and all shared planes. `PCFXemu`
//! discards stray terminators and opcode-zero words to regain framing,
//! uses a same-bank macro stream and wraps SCT indices within a bank.
//! Follow the documented parser, macro queue and bank carry.
//!
//! * U-1752 — Full 12-bit `HuC6261` interpretation, offset and transparency.
//! * U-1753 — Confirm V810 halfword order and supported widths on the board.
//! * U-1754 — Parallel decoder/hostless handshakes and a real `HuEXE` handoff.
//! * U-1755 — Gate-array version, Aurora memory straps and retail board variants.
//! * U-1756 — Cycle latencies, contention, swap edge and hidden-clear sequencing.
//! * U-1757 — Numeric and raster exactness, sprite sampling/priority edge cases.
//! * U-1758 — In-scope title traces and the second N-nyuu disc.
//! * U-1759 — Undefined register bits, reserved accesses and malformed commands.
//!
//! ## References
//!
//! 1. Hudson Soft / Kubota, *`HuC6273` Device Description* and *Sprite
//!    Supplement*, PC-FXGA GMAKER Starter Kit 1.0, 1995, from
//!    [pcfx_toolchain at 0ba9e9814ece14c29206aa9bcad1c74f9432ed19](https://github.com/gameblabla/pcfx_toolchain/tree/0ba9e9814ece14c29206aa9bcad1c74f9432ed19/DOCUMENTATION).
//!    Original `C6273_1.WRI` §§1.1–1.2, `C6273_2.WRI` §§1.2.3–1.2.9,
//!    `C6273_3.WRI` §§1.3–1.10, `C6273_4.WRI` §§2.1–2.5 (maps, bit
//!    diagrams and reset tables), `C6273_5.WRI` §§3.1–3.6 (packet figures
//!    and command registers), `C6273_A.WRI` appendices A–B, and
//!    `C6273_S1.WRI` / `C6273_S2.WRI` chapters 1–5. English companion
//!    `C6273_1/C6273_1.md:216–276`, `C6273_2/C6273_2.md:1–375`,
//!    `C6273_3/C6273_3.md:1–399`, `C6273_4/C6273_4.md:5–241`,
//!    `C6273_5/C6273_5.md:5–466`, `C6273_A/C6273_A.md:1–150`,
//!    `C6273_S1/C6273_S1.md:109–308`, `C6273_S2/C6273_S2.md:1–307`.
//! 2. NEC Home Electronics / Hudson, *PC-FXGA Board Device Reference*
//!    and *`HuC6261` Device Reference*, GMAKER Starter Kit 1.0 (1995-11-10),
//!    same commit as [1]. Original `FXGABOAD.WRI` §§2.1–2.4 and 2.8.4,
//!    `C6261.WRI` §§2.3, 2.4 and 2.12, `C6272_1.WRI` K-RAM setup.
//!    English companion `FXGABOAD/FXGABOAD.md:30–75,239–244`,
//!    `C6261/C6261.md:286–384,519–558`, `C6272_1/C6272_1.md:1237`.
//! 3. NEC Home Electronics / Hudson, *PC-FXGA Gate Array Description*,
//!    GMAKER Starter Kit 1.0, same commit as [1]. `FXGA_GA.WRI` chapters
//!    1, 3 and 4, and its register appendix.
//! 4. [`PCFXemu` at 46e09734a9204c0bee09736bc54c68ba358abf55](https://github.com/gameblabla/pcfxemu/tree/46e09734a9204c0bee09736bc54c68ba358abf55).
//!    `mednafen/pcfx/huc6273/huc6273.c:80–215,241–335,627–719,1069–1332,1543–1781,1890–2015,3107–3447`,
//!    `mednafen/pcfx/mem-handler.inc:7–68,220–287`,
//!    `mednafen/pcfx/king.c:6026–6034`,
//!    `mednafen/pcfx/gamedb.inc:963,1212`, `shell/emu/core.cpp:114–121,950–1090,1261–1278`,
//!    `docs/FXGA_RENDER_NOTES.md:1–42`. Related: Mednafen 1.32.1 official
//!    archive, SHA-256 `de7eb94ab66212ae7758376524368a8ab208234b33796625ca630547dbc83832`,
//!    `src/pcfx/huc6273.cpp`, `src/pcfx/interrupt.cpp:208`. Its Aurora
//!    stub supplies no independent rendering evidence.
//! 5. NEC, [*V805, V810 User's Manual, Hardware*](https://files.virtual-boy.com/download/978646/u10661ej5v0um00.pdf#page=37),
//!    U10661EJ5V0UM00, §3.1 and Figure 3-1.
//! 6. [PC-FXGA feasibility study](https://github.com/Tower-of-Power/topemu/blob/main/docs/research/pcfx-fxga-feasibility.md)
//!    in this repository, BIOS, disc and upload evidence, including its [6]
//!    for the batch-file findings.
//! 7. [Project Team `DoGA`, PC-FXGA product specifications](https://doga.jp/1998/doga/fxga.htm),
//!    page revision 1997-10-15.
//! 8. [pce-devel/huc wiki, PC-FXGA PC-98 parts list](https://github.com/pce-devel/huc/wiki/PC-FXGA/fb27b1f617d7fd35f2010ef64bfdfc9b501cad06),
//!    board RAM and ROM device counts.
//!
//! ## Provenance
//!
//! Stage 1 research consulted the public Japanese device manuals, their
//! English companion and the cited emulator implementations. The author
//! and the spec reviewer are excluded from implementing `HuC6273`, the card
//! integration and the loader. This header describes hardware facts in
//! original wording. No vendor implementation, game media, emulator code,
//! or executable trace was incorporated. No emulator or target software
//! was run during this task.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate std;

mod command;
mod debug;
mod fifo;
mod geometry;
mod light;
pub mod pixel;
mod regs;
pub mod sprite;
mod state;
mod timing;
mod transform;
mod video;

pub use debug::{DebugPlane, DebugView, RetiredCommand};
pub use pixel::{
    ColorSource, DisplayControl, ImageOp, PixelEngine, PixelState, SUBPIXEL_BITS, Source,
    SwapTrigger, TextureMemory, Vertex, Work,
};
pub use sprite::{SpriteEngine, SpriteFlags, SpriteState};
pub use state::{AuroraState, CHUNK, SCHEMA, VERSION};

use state::FrontState;
use top_state::{MemBlock, StateError};

fn signed(word: u16) -> i16 {
    i16::from_ne_bytes(word.to_ne_bytes())
}

/// Number of populated texture banks. Each bank holds 65,536 texels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureBanks {
    /// Eight banks.
    Eight,
    /// Sixteen banks, the nominal manual configuration.
    #[default]
    Sixteen,
    /// Thirty-two banks.
    ThirtyTwo,
}

/// Board and chip straps visible through the configuration register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Straps {
    /// False for 9-bit texels, true for 12-bit texels.
    pub wide_texels: bool,
    /// Physical texture storage, which wraps at the populated bank count.
    pub banks: TextureBanks,
    /// Low four bits of the silicon revision.
    pub revision: u8,
}

impl Straps {
    /// Configuration value returned by a halfword read of offset 0x2E.
    #[must_use]
    pub fn bits(self) -> u16 {
        let banks = match self.banks {
            TextureBanks::Eight => 0,
            TextureBanks::Sixteen => 1,
            TextureBanks::ThirtyTwo => 2,
        };
        (u16::from(self.wide_texels) << 10) | (banks << 8) | u16::from(self.revision & 15)
    }

    /// Number of texels addressable by the configured board.
    #[must_use]
    pub const fn texel_count(self) -> u32 {
        match self.banks {
            TextureBanks::Eight => 8 * 65536,
            TextureBanks::Sixteen => 16 * 65536,
            TextureBanks::ThirtyTwo => 32 * 65536,
        }
    }

    const fn address_mask(self) -> u32 {
        self.texel_count() - 1
    }
}

/// Aurora command processor, texture store, and drawing engines.
pub struct HuC6273 {
    front: FrontState,
    texture: TextureMemory,
    pixel: PixelEngine,
    sprite: SpriteEngine,
    straps: Straps,
}

impl HuC6273 {
    /// Create a chip with power-on state and the selected board straps.
    #[must_use]
    pub fn new(straps: Straps) -> Self {
        let banks = match straps.banks {
            TextureBanks::Eight => 8,
            TextureBanks::Sixteen => 16,
            TextureBanks::ThirtyTwo => 32,
        };
        let texel_bits = if straps.wide_texels { 12 } else { 9 };
        Self {
            front: FrontState::default(),
            texture: TextureMemory::new(banks, texel_bits),
            pixel: PixelEngine::new(),
            sprite: SpriteEngine::new(),
            straps,
        }
    }

    /// Take a scalar snapshot of all engines and their in-progress work.
    #[must_use]
    pub fn state(&self) -> AuroraState {
        AuroraState {
            front: self.front,
            pixel: *self.pixel.state(),
            sprite: *self.sprite.state(),
        }
    }

    /// Restore a scalar snapshot. Restore the four volatile memory blocks
    /// at the same machine time, into a chip with the same board straps.
    ///
    /// # Errors
    /// Rejects inconsistent engine state.
    pub fn load_state(&mut self, state: &AuroraState) -> Result<(), StateError> {
        state.validate()?;
        self.pixel.load_state(state.pixel)?;
        self.sprite.load_state(state.sprite)?;
        self.front = state.front;
        Ok(())
    }

    /// Texture RAM, display buffer 0, display buffer 1 and Z in state-ID order.
    #[must_use]
    pub fn memory(&self) -> [&MemBlock; 4] {
        let [zero, one, depth] = self.pixel.memory();
        [self.texture.memory(), zero, one, depth]
    }

    /// The chip's four volatile blocks for the state visitor.
    pub fn memory_mut(&mut self) -> [&mut MemBlock; 4] {
        let [zero, one, depth] = self.pixel.memory_mut();
        [self.texture.memory_mut(), zero, one, depth]
    }

    /// Current level sent to the board interrupt controller.
    #[must_use]
    pub fn irq_line(&self) -> bool {
        self.front.regs.irq_status & self.front.regs.irq_mask & !1 != 0
    }

    /// The SEL pin selecting Aurora in place of the lower `HuC6270`.
    #[must_use]
    pub fn video_selected(&self) -> bool {
        self.front.regs.mode & regs::SEL != 0
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod drawing_tests;
