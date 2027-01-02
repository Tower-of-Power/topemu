//! SNK K1GE (K1 Graphics Engine) and K2GE (K2 Graphics Engine), part numbers unknown.
//!
//! # Used in
//!
//! K1GE drives the monochrome Neo Geo Pocket LCD. K2GE drives the Neo Geo
//! Pocket Color LCD, including when it runs monochrome software. The manual
//! and board model distinguish the chips by console. \[1]\[2]\[8]
//!
//! # Overview
//!
//! Both chips combine two scrolling tile maps and 64 sprites into a
//! 160 × 152 LCD image. Tiles and sprites share 512 writable patterns.
//! SNK describes two alternating internal line buffers. K1GE outputs one of
//! eight shades. K2GE outputs 12-bit RGB in both display modes.
//! The video timing domain runs at 6.144 MHz without a predivider
//! (official line period and consensus clock). The outputs include the LCD
//! signal, vertical interrupt on INT4 and horizontal timing on TI0.
//! \[1] §§1–3, 4 \[2] §§2–4, 6 \[7]\[8]
//!
//! # Register / port map
//!
//! Addresses below are in the main CPU's `$008000–$00BFFF` aperture.
//! Registers are byte-sized, with aligned little-endian words for K2GE
//! color RAM. Reset values are chip defaults, before BIOS setup. A dagger
//! marks a reset value or access detail qualified in the notes. \[1] §§3–5
//! \[2] §§4–8 \[4] \[7]–\[10]
//!
//! ```text
//! Address     Access  Reset  Register or memory
//! $8000       R/W     $00†   D7 VINT enable, D6 HINT enable
//! $8002/3     R/W     $00    Window origin X/Y (WBA.H/V)
//! $8004/5     R/W     $FF    Window size X/Y (WSI.H/V)
//! $8006       R/W†    $C6    Inclusive terminal line (REF)
//! $8008       R       live   Horizontal raster position (RAS.H)
//! $8009       R       $00    Vertical raster position (RAS.V)
//! $8010       R       $00    D7 character over, D6 vertical blank
//! $8012       R/W     $00    D7 NEG, D2:0 outside-window shade/index
//! $8020/1     R/W     $00    Global sprite X/Y offset
//! $8030       R/W     $00    D7 foreground plane (0 = plane 1, 1 = plane 2)
//! $8032/3     R/W     $00    Plane 1 X/Y scroll
//! $8034/5     R/W     $00    Plane 2 X/Y scroll
//! $8100–07    R/W†    $07    Sprite shade LUTs
//! $8108–0F    R/W†    $07    Plane 1 shade LUTs
//! $8110–17    R/W†    $07    Plane 2 shade LUTs
//! $8118       R/W†    $07†   D7:6 background control, D2:0 shade/index
//! $8200–83FF  R/W16   undef  K2GE RGB palette RAM, 256 words
//! $8400       R/W     $FF    LED control, D2:0 fixed high in reference model
//! $8402       R/W     $80    LED flash cycle
//! $87E0       W       —      Write $52 for graphics reset
//! $87E2       R/W†    $00    K2GE MODE, D7 selects K1GE compatibility
//! $87F0       ?       ?      Reported MODE write gate (U-1340)
//! $87FE       R       $3F†   Reserved input port, reference read value
//! $8800–88FF  R/W     ?      Sprite records, 64 × 4 bytes
//! $8C00–8C3F  R/W     ?      K2GE native sprite palette selectors, 64 × 1 byte
//! $8C40–8CFF  W†      —      K2GE sprite palette selector write repeats (reads zero)
//! $9000–97FF  R/W     ?      Plane 1 tile map
//! $9800–9FFF  R/W     ?      Plane 2 tile map
//! $A000–BFFF  R/W     ?      Pattern RAM
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Reset and unused addresses.** SNK gives `$FF` window sizes and `$07`
//!    for the 18 writable shade LUT bytes. The `$8118` register sheet gives
//!    `$07`, while the K2GE manual describes the low field resetting to zero.
//!    Use the register sheet value for the register model. Its background
//!    control bits are 00 at either reset value (see quirk 6). MAME and
//!    Mednafen give `$8000=$00` at device reset (consensus). ares powers up
//!    with `$C0`, zero window sizes,
//!    and zero LUTs. Mednafen's synthetic boot and RACE's boot initialization
//!    also install `$C0`. These boot writes are distinct from the chip reset.
//!    On K1GE, `$87E0=$52` restores register defaults (official). ares resets
//!    only timing/IRQ/plane-priority state and Mednafen resets its register set
//!    while keeping the RAM. RAM power-on contents beyond the documented undefined
//!    RGB palette and K2GE software-reset scope are U-1344. Use a deterministic
//!    zero seed for undefined RAM as ares does. ares returns zero at unused
//!    addresses, and `$3F` at `$87FE`. Writes to `$8C40–$8CFF` on K2GE
//!    update the sprite palette selector indexed by the address's low six bits.
//!    Reads in that repeat range return zero (single-source, ares, U-1345). \[1] §§3-10,
//!    3-11 \[2] §§4-6, 4-15 \[4] \[7]–\[10]
//!
//! 2. **Viewport and scroll.** The window is a clip rectangle on the LCD,
//!    with an inclusive origin and exclusive origin-plus-size limit on each
//!    axis. Coordinates and sizes are unsigned bytes. For sums up to 256,
//!    intersect that rectangle with the 160 × 152 display. A zero dimension
//!    or an origin beyond the panel leaves only the outside-window color.
//!    The window leaves the scroll origin in screen coordinates. K2GE warns
//!    of display and interrupt disruption when a sum exceeds 256 (U-1341).
//!    Each plane has its own unsigned X/Y scroll offsets. Add the offsets to
//!    screen coordinates modulo 256 to address its 32 × 32, row-major map
//!    of 8 × 8 tiles. Each little-endian map word has tile index in bits
//!    8:0, native color palette in 12:9 (K2GE only), shade LUT select in 13,
//!    V flip in 14 and H flip in 15. Flips reverse the corresponding coordinate
//!    within the tile. The priority bit swaps which plane is in front.
//!    Official for geometry and attributes, consensus for normal clipping and
//!    scroll wrap. \[1] §3-4 \[2] §§4-4, 4-5, 5-1 \[7]–\[10]
//!
//! 3. **Shared pattern format.** Each tile uses 16 bytes at
//!    `$A000 + 16 × tile`, with two bytes per row. In the little-endian row
//!    word, bits 15:14 are the leftmost pixel and bits 1:0 the rightmost.
//!    A pixel code of zero is transparent before either type of palette lookup.
//!    A nonzero pixel code can map to shade zero or RGB black and still occlude.
//!    Official. \[1] §§3-3-5, 3-7 \[2] §§4-3-5, 4-12, 4-15
//!
//! 4. **Sprites and composition.** Sprite `i` starts at `$8800 + 4 × i`.
//!    The first two bytes form a little-endian attribute word with the tile
//!    in 8:0, V chain in 9, H chain in 10, depth in 12:11, shade LUT select
//!    in 13, V flip in 14 and H flip in 15. The last two bytes are X then Y.
//!    Each chain bit independently makes that coordinate relative to the
//!    previous sprite's resolved coordinate, starting from zero for sprite 0.
//!    Resolve the chain in ascending order, including hidden sprites, then add
//!    the global offset once. Coordinates and per-pixel coverage wrap modulo
//!    256 before clipping to the LCD and window. For example, an X of 252
//!    exposes the last four columns on the left. Depth zero hides the sprite.
//!    In ares the lowest-numbered sprite with a nontransparent pixel wins the
//!    sprite overlap even across different depths (single-source for mixed
//!    depths). MAME composites the three sprite groups independently.
//!    From back to front the layers are background, depth 1 sprite, rear
//!    plane, depth 2 sprite, front plane, depth 3 sprite and the outside-window
//!    fill. SNK documents the layer order and sprite scan order. It allows
//!    up to all 64 sprites per line when the line buffer finishes in time.
//!    \[1] §3-3 \[2] §4-3, figs. 3–4 \[7]–\[10]
//!
//! 5. **Shade lookup and RGB palettes.** Each layer has two shade LUTs of
//!    three writable entries. For a layer base of `$8100`, `$8108` or
//!    `$8110`, use `base + 4 × select + pixel` for pixels 1–3 and take
//!    bits 2:0. SNK reserves the six pixel-zero addresses. ares ignores
//!    writes and reads zero there. For K1GE output, map shade `s` linearly
//!    to equal RGB intensities of `(7 − s) / 7` of full scale, from white at
//!    shade 0 to black at shade 7 under normal display (single-source, ares).
//!    K2GE palette words have R in 3:0, G in 7:4 and B in 11:8. Bits 15:12
//!    read as zero and discard writes (ares and MAME).
//!
//!    ```text
//!    Layer       Native base   Compatible base
//!    Sprite      $8200         $8380
//!    Plane 1     $8280         $83A0
//!    Plane 2     $8300         $83C0
//!    Background  $83E0         $83E0
//!    Window      $83F0         $83F0
//!    ```
//!
//!    In native mode each foreground layer has 16 palettes of four words.
//!    Use `base + 2 × (4 × palette + pixel)`. A sprite uses bits 3:0 of
//!    `$8C00 + i`, and a plane tile uses its map word. In compatibility mode
//!    first obtain the shade using the one-bit selector and the shade LUT.
//!    Use `base + 2 × (8 × select + shade)` for that layer's final RGB value.
//!    This gives each layer two independently programmable banks of eight
//!    RGB colors. The RGB RAM remains programmable in either mode, and mode
//!    selects which banks feed rendering. Native pixel-zero words still
//!    store 12 bits. SNK specifies word accesses and warns that byte access
//!    is unreliable (U-1343). Use the ares byte-write baseline. An even-byte
//!    write replaces bits 7:0, and an odd-byte write replaces bits 11:8
//!    with its low nibble. Each leaves the other byte's stored bits intact.
//!    MAME also masks the high nibble, while Mednafen retains the raw bytes.
//!    \[1] §§3-5, 3-7 \[2] §§4-12–4-15, 5 \[3]\[4]\[7]–\[9]
//!
//! 6. **Background, negative display and LED.** Inside the window and beneath
//!    transparent layers, `$8118[7:6]` equal to binary 10 enables the
//!    background color (SNK). On K2GE, 00 enables it too (single-source, ares
//!    cites Ogre Battle, a Color game). On K1GE, 00 does not: the monochrome
//!    BIOS hands over with the reset value `$07`, and monochrome games that
//!    never write the register draw dark text that needs a white background.
//!    Mednafen's monochrome renderer also accepts only 10. When enabled,
//!    `$8118[2:0]` selects a shade on K1GE or the RGB word at
//!    `$83E0 + 2 × index` on K2GE. Every other value gives shade 0 or RGB zero
//!    (U-1345). Outside the window, `$8012[2:0]` selects
//!    the shade or `$83F0 + 2 × index` in either color mode. NEG affects
//!    the final output, including the fill. Complement the three shade bits
//!    or the three RGB nibbles (SNK specifies negative RGB output on K2GE,
//!    also modeled in Mednafen native color mode). ares inverts only K1GE.
//!    SNK specifies immediate LED control. `$8400=$FF` gives steady on,
//!    lower effective values flash, and `$8402` sets the cycle in roughly
//!    10.6 ms units (`$80` ≈ 1.36 s). ares stores both registers but resets
//!    control to `$07` and does not drive an LED signal. \[1] §§3-6, 3-8, 3-9
//!    \[2] §§4-6, 4-11, 5-4, 5-5 \[4]\[7]–\[9]\[11]
//!
//! 7. **Mode and write privilege.** On K2GE, `$87E2[7]=0` is native
//!    color (reset) and 1 is K1GE upper-palette compatibility. SNK reserves
//!    writes for privileged system software. The BIOS chooses the mode from
//!    the cartridge header and exposes an immediate `VECT_GEMODESET` call
//!    (parameter `$00` for compatibility or `$10` for native).
//!    For direct writes use the ares approximation of accepting a main-CPU PC
//!    in `$FF0000–$FFFFFF` (single-source). The Color BIOS's
//!    `VECT_GEMODESET` writes `$AA` to `$87F0`, sets MODE, then writes
//!    `$55` to `$87F0` (BIOS trace in system spec quirk 10 \[12]). MAME
//!    requires the `$AA` latch, and `NeoPop`'s notes list `$55` to lock it.
//!    Mednafen accepts direct writes unconditionally. The exact silicon
//!    authorization and gate reset are U-1340. K1GE has no mode switch.
//!    \[2] §§4-9, 5-1 \[5]\[7]–\[9]\[11]
//!
//! 8. **Line period and raster readback.** A line is 515 video clocks
//!    (about 83.82 µs). At reset REF is `$C6` = 198, the last raster number,
//!    so 0–198 is **199 lines** (102,485 clocks, about 59.95 Hz). Lines
//!    0–151 are visible. SNK restricts REF writes to privileged software
//!    on K2GE. In the ares baseline, REF accepts writes from any PC. The
//!    MODE PC check does not apply. Readback updates immediately, with a
//!    minimum value of 152, and the next line transition compares against
//!    the current REF (single-source, ares, see system spec quirk 12 \[12]).
//!    Mednafen accepts full-byte writes and tests equality after increment,
//!    MAME uses a fixed 199 lines, and RACE wraps after line 198. SNK gives
//!    no runtime write/compare rules (U-1338).
//!    Read `$8009` for the current line through blanking. `$8008` reads
//!    bits 9:2 of a 10-bit **down counter** through drawing and blanking
//!    (official). Mednafen approximates it by `(515 − elapsed) >> 2`.
//!    ares and MAME count up instead, and ares only advances its exposed H
//!    count during pixel output. Exact reload and sub-clock phase are U-1339.
//!    \[1] §§3-4-13, 4 \[2] §§4-7, 4-8, 6 \[7]–\[11]
//!
//! 9. **Horizontal and vertical events.** At reset there are 152 horizontal
//!    events per frame, on lines 0–150 and terminal line 198. Line 151 and
//!    the intervening vertical blank lines have none. The terminal-line event
//!    prepares line 0. SNK labels HINT at the beginning of eligible lines and
//!    shows a roughly 5 µs software-access interval at the end of drawing.
//!    It does not show both pin transitions. For a reference waveform with
//!    `$8000[6]` enabled, ares drives /HBLANK low at clock 480 on lines
//!    0–150 and high at their 515-clock boundary. It drives low at clock 0
//!    on the terminal line and releases at wrap. TI0 counts the rising edge
//!    when timer 0 selects that input. MAME puts its assertion at clock 0 and
//!    releases at 480. Mednafen reports the event at line end. The measured
//!    phase relative to the raster readout remains U-1337. Eligible lines
//!    are consensus, SNK's timing description is official, and the pin
//!    waveform is single-source (ares). \[1] §§3-4-10, 4 \[2] §6 \[7]–\[10]
//!
//!    `VBlank` begins on entry to line 152 for every window size and ends at
//!    wrap to line 0 (consensus). BLNK (`$8010[6]`) reflects this interval
//!    regardless of IRQ enable. When `$8000[7]` is enabled, VINT asserts on
//!    the same line-152 transition through /VBLANK to the MCU's INT4
//!    (also TI4 on PB0). SNK says the control write takes effect immediately,
//!    while ares checks enable on entry to `VBlank`. MAME recomputes the output
//!    on a control write. SNK's window-extent wording remains a hardware
//!    measurement question in U-1341.
//!    \[1] §§3-4-4, 3-4-10–3-5, 4
//!    \[2] §§4-5, 4-10, 6 \[7]–\[10]
//!
//! 10. **Sampling and micro-DMA.** Scroll X/Y, global sprite X/Y, plane order,
//!     background index/control, NEG and outside-window index take effect on
//!     the next drawn line (official). Keep each effective value constant for
//!     that line. For window bounds, SNK's K1GE prose says next frame, while
//!     the register sheet marks all four bounds as H-latched. MAME snapshots
//!     the bounds on line 0, Mednafen at its H event and ares uses live
//!     per-pixel values. For raster work use the register sheet's horizontal
//!     latch, with the physical edge and any chip difference in U-1341.
//!     The CPU-visible registers can retain newly written values before
//!     their display latches take effect. For the other next-line registers,
//!     Mednafen samples at its H event and ares reads most live per pixel.
//!     SNK's HINT example routes TI0 through timer 0 and micro-DMA to `$8034`
//!     once per line, so a transfer that reaches the next-line latch changes
//!     that whole line. A transfer that misses it waits for a later line.
//!     For a line-based model, sample when drawing begins and apply committed
//!     writes from before that sample. The hardware phase and ties between
//!     latch and bus commit are U-1336.
//!
//!     Shade LUT writes and aligned RGB palette writes take effect immediately
//!     (official), so they may affect later pixels on the same line. A write to
//!     the sprite attributes or native sprite palette selector is different.
//!     ares captures the 64 records' relevant fields and global offsets when
//!     a visible line begins. It reads pattern pixels and the selected LUT/RGB
//!     entries during output. Mednafen evaluates the sprites as part of drawing
//!     the whole line and RACE caches sprite setup on line 0. Use the ares
//!     line-start snapshot where the manual leaves the sprite fetch edge open
//!     (single-source). The actual buffer-fill and fetch deadlines are U-1342.
//!     \[1] §§3–4 \[2] §§4, 6 \[4]\[6] \[7]–\[10]
//!
//! 11. **VRAM contention.** The CPU can read and write sprite VRAM, scroll
//!     VRAM and pattern RAM during drawing. SNK says these accesses can delay
//!     the engine's line-buffer work. If the delay exhausts the line budget,
//!     sprite pixels can be missing and C.OVR (`$8010[7]`) stays set until
//!     vertical blank ends. Register accesses do not take these fetch slots, and
//!     K2GE RGB palette RAM supports zero extra waits even during rendering
//!     (official).
//!     The official figure leaves roughly 5 µs of horizontal margin. There
//!     is no verified arbitration schedule, extra CPU wait count or dropout
//!     order. The ares baseline applies ordinary bus timing and never sets
//!     C.OVR from contention (single-source, ares, U-1342).
//!     \[1] §§3-5, 4 \[2] §§4-10, 4-15, 6 \[7]
//!
//! # Implementation contract
//!
//! The chip is a pure function of its scalar state and the 16 KiB `$8000`
//! aperture, which the board keeps as one memory block. This crate never owns
//! the aperture. It classifies each access, normalises stored bytes and
//! renders from a borrowed slice. These choices fill gaps the spec leaves
//! open. Each is recorded against the unknown that owns it.
//!
//! - **Pixel clock (U-1337, U-1339).** Pixel column `x` of a visible line is
//!   output at clock `3 x` after the line starts, so 160 columns end at clock
//!   480, where the pin waveform of quirk 9 places the end of drawing. The
//!   `$8008` read value is `(515 − elapsed) >> 2`.
//! - **Latch point (U-1336, U-1341).** Scroll, plane order, sprite offsets,
//!   background control, NEG, outside index and the four window bounds are
//!   sampled once, when a line starts. A write that commits on the same tick
//!   as the line start misses that line. The 64 sprite records and selectors
//!   are snapshotted at the same moment.
//! - **Immediate state.** Shade LUTs, RGB palette words, tile maps, patterns
//!   and the K2GE mode bit apply to later columns of the line being drawn.
//!   The renderer catches up to the column of the write before storing it.
//! - **Reads and writes of unmapped bytes** return zero and are ignored, the
//!   same as the reserved shade LUT slots and K1GE-absent colour apertures.
//!   `$87F0` keeps whatever was written. `$87E0` accepts only `$52`. It
//!   restores the register defaults and leaves every RAM, the palette and
//!   MODE untouched (U-1344).
//! - **Output.** A K1GE pixel is its three-bit shade. A K2GE pixel is the
//!   12-bit RGB word, R in 3:0, G in 7:4, B in 11:8, in both display modes.
//! - **Character over (U-1342).** `$8010` bit 7 stays clear.
//! - **Debugger edits.** [`access`] classifies a byte write to an aperture offset as stored,
//!   scalar (control, terminal line, graphics reset), read-only, a reserved shade slot,
//!   privileged (MODE and its gate, U-1340) or absent, from the same rule table the bus
//!   uses, and [`Kge::debug_store`] returns what the chip would store for a stored class.
//!   The mutation facet refuses every other class with its name
//!   (`docs/debug-mutation.md` §4.3.2).
//!
//! # Known unknowns
//!
//! - U-1336 — Next-line register latch phase and micro-DMA commit ordering.
//! - U-1337 — Horizontal blank pin edges, phase and enable changes.
//! - U-1338 — REF privilege, legal values and live changes.
//! - U-1339 — Horizontal counter reload phase and raster read coherency.
//! - U-1340 — K2GE MODE write authorization and lock state.
//! - U-1341 — Window latch, shortened-window VINT and overflow cases.
//! - U-1342 — Sprite and tile fetch slots, VRAM arbitration and character over.
//! - U-1343 — K2GE palette byte accesses and output latency.
//! - U-1344 — Reset scope and RAM retention.
//! - U-1345 — Reserved address readback and background control exceptions.
//!
//! # References
//!
//! 1. SNK, [K1GE Technical Reference](https://neogeopocket.es/articles/desarrollo-docs/k1ge-technical-reference/).
//! 2. SNK, [K2GE Technical Reference, v1.00](https://neogeopocket.es/articles/desarrollo-docs/k2ge-technical-reference/).
//! 3. SNK / K. Takeda, [K2GE Color Palette Table, v1.0](https://neogeopocket.es/articles/desarrollo-docs/k2ge-palette/).
//! 4. SNK / K. Takeda, [K2GE register table, v1.0](https://neogeopocket.es/articles/desarrollo-docs/k2ge-resolution/).
//! 5. SNK, [System Calls, v1.0](https://neogeopocket.es/articles/desarrollo-docs/system-calls/),
//!    `VECT_GEMODESET`.
//! 6. SNK, [Micro DMA, v0.2](https://neogeopocket.es/articles/desarrollo-docs/micro-dma/),
//!    HINT example.
//! 7. [ares, 99a40a48677075c4b6b120ef69c656fe48fbed98](https://github.com/ares-emulator/ares/tree/99a40a48677075c4b6b120ef69c656fe48fbed98/ares/ngp).
//!    Under `ares/ngp/`: `kge/kge.cpp:14–25,40–103`, `kge/kge.hpp:135–178`,
//!    `kge/memory.cpp:1–179,182–343`, `kge/window.cpp:1–17`,
//!    `kge/sprite.cpp:1–75`, `kge/plane.cpp:1–40`, `kge/dac.cpp:1–92`,
//!    `kge/color.cpp:1–19`, `cpu/cpu.hpp:35–44,244–270`,
//!    `cpu/cpu.cpp:277–281`, `cpu/timers.cpp:40–44`, `cpu/io.cpp:1004–1005`.
//! 8. [MAME, c94e98df8fa5e863db1cd7eca379200a96936d6a](https://github.com/mamedev/mame/tree/c94e98df8fa5e863db1cd7eca379200a96936d6a/src/mame/snk).
//!    Under `src/mame/snk/`: `ngp.cpp:15–28,563,635–644,852–907`,
//!    `k1ge.cpp:45–149,152–366,368–421,436–499`, `k1ge.h:37`.
//! 9. [Mednafen 1.32.1, mirror at f80af54b1fbbfea159942fda990203636c5021b9](https://github.com/krisfremen/mednafen/tree/f80af54b1fbbfea159942fda990203636c5021b9/src/ngp).
//!    Under `src/ngp/`: `gfx.cpp:35–178,232–305,328–393`,
//!    `gfx_scanline_colour.cpp:83–117,140–266`,
//!    `gfx_scanline_mono.cpp:115–247`, `interrupt.cpp:230–280`,
//!    `interrupt.h:24`, `mem.cpp:622–659`.
//! 10. [RACE, c660d9ab5aafb47aefff90182ca90d319ad9b077](https://github.com/libretro/RACE/tree/c660d9ab5aafb47aefff90182ca90d319ad9b077).
//!     `graphics.c:309–360,625–747`, `main.c:96–115`, `race-memory.c:455–463`.
//! 11. [NeoPop memory-map notes, OpenEmu archive at 97476411f99618126ef9c6fda51b26306b12eb8f](https://github.com/OpenEmu/NeoPop-Core/blob/97476411f99618126ef9c6fda51b26306b12eb8f/Core/docs/Memory%20Map.txt#L231-L328).
//!
//! 12. [TopEmu NGP system spec](https://github.com/Tower-of-Power/topemu/blob/541b9cb40b57e7d3e8c0866215a486da651a412c/crates/top-core/src/ngp/mod.rs), `crates/top-core/src/ngp/mod.rs:319–325,356–372`.
//!
//! Clean-room provenance for issue #322. The researcher read emulator source
//! from ares, MAME, Mednafen and RACE, plus the `NeoPop` memory-map document.
//! The review follow-up also consulted the pinned ares KGE source.
//! The researcher may also implement K1GE/K2GE.

#![no_std]
#![forbid(unsafe_code)]

mod chip;
mod render;

pub use chip::{
    APERTURE, Access, CLOCK_TICKS, DRAW_CLOCKS, DRAW_TICKS, HEIGHT, Kge, Kind, LINE_CLOCKS,
    LINE_TICKS, RasterView, WIDTH, Write, access, register_defaults, rgb8,
};
