// SPDX-License-Identifier: MPL-2.0
//! Neo Geo line sprite controller (LSPC) and CD video — LSPC2-A2 / NEO-GRC / NEO-GRZ line sprite controller with NEO-B1 line buffers, the NEO-ZMC2 serializer function, fix layer and palette RAM.
//!
//! # Used in
//!
//! Neo Geo CD (front loader, early and late top loaders, and CDZ), where the
//! functions are integrated in NEO-GRC (front/top) and NEO-GRZ (CDZ). Board bus
//! decode, upload ownership strobes and IRQ routing live in
//! `crates/top-core/src/ngcd/board.rs`.
//!
//! Neo Geo AES and MVS cartridge boards (LSPC2-A2 with NEO-B1, and the
//! first-generation LSPC-A0 chipset): the cartridge contract is §9. Nothing in
//! §§1–8 changes for the Neo Geo CD.
//!
//! # Overview
//!
//! Draft behaviour specification for M-NGCD, this LSPC module, written
//! under the clean-room policy (`docs/process/CLEAN-ROOM.md`). The **demo
//! contract** chooses observable behaviour for the first implementation.
//! Confidence labels qualify the evidence, including cases where the demo
//! follows an emulator's timing. the NGCD board module
//! (`crates/top-core/src/ngcd/board.rs`) owns board decode, clock selection,
//! upload DMA, and IRQ routing. The video interfaces are timestamped register
//! and palette strobes, sprite and fix RAM transactions, CD graphics ownership
//! and display latches, the L0 lookup, raster output, and separate `VBlank` and
//! timer events.
//!
//! ## 0. Scope and provenance
//!
//! LSPC2-A2 generates tile addresses. NEO-B1 sequences the line buffers and
//! palette bus, and the serializer in NEO-ZMC2 supplies sprite pixels on
//! cartridge hardware. On CD the corresponding functions are integrated
//! differently. NEO-GRC combines LSPC2-A2, NEO-B1 and fast VRAM functions.
//! NEO-OFC interfaces with sprite DRAM on CD boards. CDZ's NEO-GRZ integrates
//! the serializer, buffers, fast VRAM, palette RAM and L0 lookup. Use
//! functional interfaces across these assemblies. \[1], \[2], \[3], \[4], \[5]
//! (single-source (`NeoGeo` Development Wiki) for chip assignments).
//!
//! ```text
//! Source                           Revision inspected
//! Geolith, contract on divergence  [b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43][6]
//! neocd_libretro                   [b1e04c738cb48a1dae0574b8877f6a116d270ca1][7]
//! MAME                             [7713cf7196a5f412c206117ce2c0d01320e5379f][8]
//! FBNeo                            [c6e0c6995e71524e90757740645c857257cefd44][9]
//! ```
//!
//! Citations use the first eight hex digits of these commits. This is static
//! source analysis. The Geolith path assumes 96 sprites per line, stock CPU
//! speed, BIOS busy-wait patches off, loading fast-forward off, and CD DMA
//! Length Limit off. Fast-forward can skip the render pipeline. The DMA option
//! can alter a firmware transfer length and its bookkeeping. Both Geolith
//! palette conversion options take the digital word and index data in this
//! spec. `ref:
//! Geolith@b165a0df:libretro/libretro_core_options.h:259-275,291-381`, `ref:
//! Geolith@b165a0df:libretro/libretro.c:1148-1186`, `ref:
//! Geolith@b165a0df:src/geo_cd.c:740-785,1912-1945,1974-1978`. SNK's manual
//! covers the shared cartridge-era interfaces. The owner projects provide
//! independently authored format and driver examples with emulator
//! verification. The sources below supply the contract without a corpus fetch.
//!
//! # Register / port map
//!
//! ## 1. VRAM and CPU access
//!
//! VRAM is word addressed. The lower zone has 32,768 words and the upper zone
//! has 2,048 words, for 68 KiB. \[10] Hardware pp. 1, 6 (official), \[11],
//! `ref: Geolith@b165a0df:src/geo_lspc.c:359-381` (single-source (Geolith) for
//! the full storage map).
//!
//! ```text
//! Inclusive word addresses   Function
//! $0000–$6FFF                SCB1, 64 words per possible sprite index. The evaluator visits a subset in §2.
//! $7000–$74FF                Fix tilemap, 40 columns × 32 words.
//! $7500–$7FFF                Lower-zone extension. Ordinary writable storage on CD.
//! $8000–$81FF                SCB2, shrink controls.
//! $8200–$83FF                SCB3, Y, chain and height.
//! $8400–$85FF                SCB4, X.
//! $8600–$867F / $8680–$86FF  Even/odd sprite-list areas in the documented layout. Each reserves 128 words for up to 96 candidates. Geolith leaves these areas CPU-writable and ignores them during evaluation (§2.4).
//! $8700–$87FF                Remaining writable upper VRAM.
//! ```
//!
//! Map evidence includes \[10] Hardware pp. 15–18 (official for the fix and
//! ordinary sprite entries), \[12], “Active lists” (single-source (`NeoGeo`
//! Development Wiki)), and `ref:
//! Geolith@b165a0df:src/geo_lspc.c:441-470,779-963` (single-source (Geolith)
//! for its evaluation and access).
//!
//! ```text
//! 68000 word port  Read in demo                      Write
//! $3C0000          Current VRAM word                 Set the 16-bit VRAM word address and its zone bit A15.
//! $3C0002          Current VRAM word                 Store at the current address, then add the modulo within the zone.
//! $3C0004          Modulo latch                      Replace the 16-bit modulo latch.
//! $3C0006          Raster and animation status (§5)  Animation and timer mode (§2.5, §5.2).
//! $3C0008          Alias of $3C0000 read             Timer reload high word.
//! $3C000A          Alias of $3C0002 read             Timer reload low word and optional load.
//! $3C000C          Alias of $3C0004 read             IRQ acknowledge.
//! $3C000E          Alias of $3C0006 read             PAL timer stop switch on LSPC2. Demo NTSC write has no effect.
//! ```
//!
//! Reads leave the address and modulo intact. The sum after a data write wraps
//! modulo $8000 and retains the original A15. A modulo of $FFFF steps backwards
//! one word. A write to the address port explicitly changes zones. The demo
//! drops writes at $8800–$FFFF but still applies the modulo, and returns $FFFF
//! for word data reads in that range as an open-bus stand-in. Geolith's direct
//! read there indexes past allocated VRAM, so it supplies no stable read value.
//! MAME mirrors the upper zone every $0800 words and prefetches on address
//! loads and data writes. `NeoCD` prefetches too, and its dropped-write behaviour
//! was taken from Geolith. \[10] Hardware pp. 6–8 (official for word access and
//! the bank-crossing rule), \[13], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:441-470`, `ref:
//! Geolith@b165a0df:src/geo_lspc.h:60-63`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:76-108`, `ref:
//! neocd_libretro@b1e04c73:src/memory_video.cpp:13-59` (single-source per
//! model), [U-0731].
//!
//! The first four port functions follow \[10] Hardware pp. 6–8 (official). For
//! upper read aliases use `ref:
//! Geolith@b165a0df:src/geo_cd.c:1549-1557,1690-1721` (single-source (Geolith))
//! and \[13]. The demo accepts an even-byte write by duplicating the byte in
//! both halves and drops odd-byte writes (consensus). A CD byte read returns
//! $FF on either lane (single-source (Geolith)). `NeoCD` and MAME return the high
//! half on the even lane with the odd lane unmapped. `FBNeo` also reads the even
//! byte and decodes the upper word aliases. `NeoCD` leaves the upper word-read
//! aliases unmapped. SNK documents word transfers. For CD address mirrors
//! outside the eight named word ports use the board decoder from the NGCD board
//! module (`crates/top-core/src/ngcd/board.rs`). `ref:
//! Geolith@b165a0df:src/geo_cd.c:1492-1518,1641-1647`, `ref:
//! neocd_libretro@b1e04c73:src/memory_video.cpp:13-35,123-138`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_v.cpp:228-272`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2355-2386,2498-2507`,
//! [U-0731].
//!
//! # Behaviour and quirks
//!
//! ### 1.1 CPU spacing and video visibility
//!
//! SNK specifies a register bus cycle with no added wait and recommends these
//! minimum intervals. The longer cross-zone rule takes precedence. \[10]
//! Hardware pp. 7–8 (official).
//!
//! ```text
//! From            To                                          68000 cycles  Master ticks at stock divider
//! Address change  Valid word read                             16            32
//! Data write      Address write crossing A15                  16            32
//! Data write      Next data write or same-zone address write  12            24
//! ```
//!
//! The wiki's \[11] summary gives 16 cycles after a data write before setting
//! an address without distinguishing zones. \[12] describes slow VRAM slots for
//! the two SCB1 words, CPU, and fix, and fast VRAM slots shared between
//! evaluation, rendering and CPU. Geolith exposes the effective value at the
//! register strobe and has no access spacing or prefetch delay. Use that
//! behaviour for the demo, including accesses inside the minimum intervals.
//! This is a Geolith simplification, not a hardware claim: only software that
//! ignores SNK's 12/16-cycle spacing depends on it. CD slot phase, missed-write
//! behaviour and stale-read values remain [U-0730] (unknown). \[12]
//! (single-source (`NeoGeo` Development Wiki)), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:441-470,977-1046` (single-source (Geolith)).
//! ## 2. Sprites
//!
//! ### 2.1 Control words
//!
//! A sprite is a one-tile-wide strip of up to 32 vertically arranged 16×16
//! four-bit tiles. SCB1 gives the tile and attributes for each strip row. Use
//! sprite number `i` and tile row `j` in the following map. \[10] Hardware pp.
//! 4, 17–18 (official), \[14], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:790-808,872-925`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:314-388` (consensus for the
//! decoded fields).
//!
//! ```text
//! Word address      Meaning
//! $0000 + 64i + 2j  Tile number bits 15–0.
//! $0001 + 64i + 2j  Bits 15–8 palette number, 7–4 tile number bits 19–16, 3 eight-frame animation, 2 four-frame animation, 1 vertical flip, 0 horizontal flip. CD fetch uses tile bits 14–0 (§6).
//! $8000 + i         Bits 11–8 horizontal shrink and 7–0 vertical shrink. Upper nibble is ordinary stored data.
//! $8200 + i         Bits 15–7 encoded Y, 6 sticky (chain), 5–0 height.
//! $8400 + i         Bits 15–7 X. Bits 6–0 are ordinary stored data.
//! ```
//!
//! ### 2.2 Position, extent and chaining
//!
//! Use a virtual 512×512 coordinate space. X is unsigned in SCB4 and is
//! relative to the leftmost active pixel. The logical Y origin is the 9-bit
//! negation of the SCB3 Y field. With the visible aperture starting at logical
//! Y=16, visible Y=0 encodes as $1F0 (496), or $F800 in the SCB3 position bits.
//! On physical line `n` in §5 the demo uses logical Y=`n−8` for the output
//! line. A candidate's relative row is the difference of logical Y and the
//! origin modulo 512. Heights 1–31 admit rows strictly less than 16×height.
//! Height 0 admits none. Height 32 admits all 512 and height 33 admits all 512
//! with the mirrored repeat in §2.3. Geolith admits all rows for 34–63 and
//! gives them the ordinary height-32 mapping. MAME applies the repeat to every
//! value above 32. \[10] Hardware pp. 12–14, 17 (official for the normal
//! fields), \[14], `ref: Geolith@b165a0df:src/geo_lspc.c:779-858,977-994`,
//! `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:277-279,327-371,477-493`,
//! `ref: neocd_libretro@b1e04c73:src/video.cpp:320-411,723-745`, [U-0733]
//! (consensus for position and ordinary nonzero extents, single-source
//! (Geolith) for the 34–63 rule and the scanline-coordinate mapping).
//!
//! A sticky strip inherits Y, height and vertical shrink from the last
//! non-sticky strip. Its X is the preceding strip's X plus the preceding
//! strip's shrunken width, modulo 512. Its horizontal shrink and SCB1 data are
//! its own. Resolve the chain even for an off-screen strip. Apply X wrap to
//! each retained pixel and clip the result to X=0–319. A width-16 strip
//! starting at X=508 shows source columns 4–15 at X=0–11. A sticky sprite 1
//! with no predecessor inherits height 0 in the demo. \[14], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:784-813,938-957`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:314-345,408-455`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:350-374,762-809` (consensus for
//! ordinary chaining and clipping, single-source (Geolith) for the initial
//! empty chain).
//! ### 2.3 Shrink and flips
//!
//! For horizontal shrink value H, keep H+1 of the 16 positions. The tap order
//! by admission as H increases is **8, 4, 12, 2, 14, 6, 10, 0, 9, 3, 15, 7, 13,
//! 1, 11, 5**. Keep the first H+1 of that sequence and emit them in increasing
//! column order. Under horizontal flip, the tap positions stay fixed and source
//! column `p` becomes `15−p`. A transparent kept tap still advances X. Hence
//! H=$3 keeps positions 2, 4, 8, 12, which fetch columns 13, 11, 7, 3 when
//! flipped. `NeoCD` instead reverses the compressed output, which differs on
//! asymmetric patterns. \[15], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:75-93,927-957`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:272-274,390-455`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:463-517,776-809` (single-source
//! (Geolith) contract for the divergence, MAME documents hardware verification
//! of the tap masks without a board-specific run log).
//!
//! For vertical shrink value Z, the 64 KiB L0 lookup contains 256 tables of 256
//! byte entries. The table address is 256×Z plus the selected row. For relative
//! row 0–255 use that row directly. For 256–511 use `511−row` and mark the
//! result mirrored. For height 33 only, fold that lookup row over a period of
//! `2×(Z+1)`. The first half keeps its row and mirror state. The second half
//! uses the reflected row within the period and toggles the mirror state. The
//! table byte selects tile slot in its high nibble and pixel row in its low
//! nibble. A mirrored result XORs the tile slot with $1F and the pixel row with
//! $F. SCB1 vertical flip then inverts the row within the selected tile. Shrink
//! leaves the evaluation extent from SCB3 intact and padding entries can repeat
//! an edge row. The catalogued 128 KiB L0 image has SHA-1
//! `5992277debadeb64d1c1c64b0a92d9293eaf7e4a`. The lookup uses the first 64
//! KiB. ADR-0016 and the NGCD board module
//! (`crates/top-core/src/ngcd/board.rs`) own validation and identity of the
//! external lookup, including on CDZ. \[16], \[15], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:809-858,925-928`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:723-751`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:1137-1154` (consensus for the lookup
//! and height 33, single-source (MAME) catalogue confirmed by \[16]).
//! ### 2.4 Evaluation, priority and line buffers
//!
//! The demo visits sprite numbers **1 through 381 inclusive** in ascending
//! order and admits the first 96 whose inherited height and Y cover the output
//! line. A vertically eligible strip counts even if clipped horizontally or
//! fully transparent. Each later admitted nonzero pen replaces an earlier
//! sprite pixel at the same X. Pen zero leaves that pixel intact. Opaque fix
//! pens cover all sprites. SNK assigns 96 slots per line and describes higher
//! priority sprites being lost at overflow. Its numbered table ends at 380.
//! MAME's parser covers 0–380 and skips height zero. `NeoCD` visits 1–381 and
//! also skips height zero in its indexed evaluator. `FBNeo` disables its sprite
//! limiter by default and its optional limiter calculates a whole-screen
//! cutoff. Follow Geolith for the demo's range and eligibility. \[10] Hardware
//! pp. 4, 18 and “Performance of Neo-Geo/MVS”, PDF p. 108 (official for the
//! documented count and overflow order), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:779-817,947-987`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:462-508`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:320-411,430-458`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_sprite.cpp:50-83,337-341`
//! (single-source (Geolith) for the exact range and count rule given the
//! divergences), [U-0733].
//!
//! \[12] describes separate stages. On line N−2, SCB3 evaluation writes a
//! parity list, with number zero used as filler. On N−1, list entries and tile
//! information populate a write-side sprite buffer. On N the other buffer is
//! read out and cleared. The wiki calls its detailed parser schedule a draft.
//! MAME writes parity lists at the start of the corresponding emulated line and
//! draws from those lists. `NeoCD` writes parity lists while building sprites for
//! N+2, and draws from its indexed candidates. Geolith combines evaluation and
//! sprite fetching at the N−2 event, writes palette indices to alternating
//! buffers, and leaves the list words in VRAM untouched. Use Geolith for demo
//! CPU-visible list words and deadline tests. Keep the pending buffers and
//! their phase in state. \[12] (single-source (`NeoGeo` Development Wiki) for
//! staging, unknown for the exact CD slots), `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:293-314,462-526`, `ref:
//! neocd_libretro@b1e04c73:src/timergroup.cpp:104-160`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:430-458`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:388-398,779-963,977-1040` (single-source
//! (Geolith) for the demo pipeline), [U-0732].
//! ### 2.5 Automatic animation
//!
//! SCB1 attribute bit 3 substitutes the animation counter into the lowest three
//! tile-number bits. With only bit 2 set it substitutes the lowest two bits.
//! With both clear, or MODE bit 3 set, fetch the programmed tile. The global
//! counter wraps modulo 8, is readable in MODE bits 2–0, and advances
//! independently of the substitution disable. MODE bits 15–8 set the reload for
//! an 8-bit field divider. With divider zero at a field tick, increment the
//! animation counter and load the programmed speed. Otherwise decrement the
//! divider. Speed S therefore gives a period of S+1 fields after the next
//! reload. Initialize both counters and speed to zero. Tick at line 8, cycle 29
//! (§5). MAME ticks on `VSync` start. `NeoCD` ticks with `VBlank`. `FBNeo` gates its
//! sequencer on the disable bit. \[10] Hardware pp. 6–7 (official for
//! controls), \[17], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:472-505,513-521,883-919,965-974,1017-1019`,
//! `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:136-158,377-384`, `ref:
//! neocd_libretro@b1e04c73:src/timergroup.cpp:25-43`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:4999-5008` (consensus for
//! substitution and S+1, single-source (Geolith) for the tick phase and
//! independent progression), [U-0735].
//! ## 3. Fix layer
//!
//! The map is column-major. Cell (column C, row R) is at $7000+32C+R. Its low
//! 12 bits select one of 4,096 tiles and its high nibble selects one of the
//! first 16 palettes of the selected palette bank. For visible pixel
//! coordinates (x,y), use column floor(x/8) and map row floor((y+16)/8). The
//! top-left visible cell is $7002, and the 224-line aperture uses rows 2–29.
//! This gives active X=0–319 with no extra left crop. A fix tile contains 32
//! bytes. For tile row r, the four successive pairs of pixels come from offsets
//! $10+r, $18+r, $00+r, $08+r, low nibble first in each byte. Pen zero passes
//! the sprite or backdrop through. \[10] Hardware pp. 4, 15, 21 (official for
//! dimensions, colours and map), \[18], \[19], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:535-602`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:262-317` (consensus for CD layout and
//! pixel ordering).
//!
//! CD has one 128 KiB fix tile store. The CD display uses this RAM for both
//! BIOS and game graphics. The cartridge board/cart fix-source strobes and
//! extension words used for certain cartridge per-row or per-tile banking leave
//! the CD fix source unchanged. The CD fix upload request/release switches
//! **access ownership** of that RAM. The palette bank is independent of both
//! tile source and ownership. \[20], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:604-735`, `ref:
//! Geolith@b165a0df:src/geo_cd.c:1614-1617,1630-1638,2010-2026`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:853-860` (consensus for one CD tile
//! store, single-source (Geolith) for the CD source-strobe policy).
//! ## 4. Palette and digital output
//!
//! Each bank has 256 palettes with 16 words each, 8 KiB per bank and 16 KiB
//! total. The selected bank occupies the 8 KiB CPU aperture beginning at
//! $400000. Use index `16×palette+pen` within it. Sprite pens can address every
//! palette. Fix uses 0–15. In either layer pen 0 is transparent. An uncovered
//! active pixel selects index $FFF, palette 255 pen 15. During horizontal
//! blanking outside vertical blank and sync, the hardware description selects
//! index $000 as the video reference. Software normally stores $8000 there.
//! Vertical blank forces blank DAC input. Represent blank and sync separately
//! from indexed active pixels. \[10] Hardware pp. 1, 8, 19 (official for
//! capacity and backdrop), \[21], \[22] (single-source (`NeoGeo` Development
//! Wiki) for the output reference), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:383-439,885-887`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:376-377` (consensus for bank
//! size and active backdrop).
//!
//! ```text
//! Word bits       Digital meaning
//! 15              D, shared dark attenuation control. Set means darker.
//! 14, 13, 12      Low bits of R, G, B respectively.
//! 11–8, 7–4, 3–0  Upper four bits of R, G, B respectively.
//! ```
//!
//! Retain the full word. Digital fixtures use `(bank, index, word)`, optionally
//! decoded to `(R5,G5,B5,D)`. $4F00 is (31,0,0,0), $8F00 is (30,0,0,1), $20F0
//! is (0,31,0,0), $100F is (0,0,31,0), and $8000 is (0,0,0,1). A separate
//! shadow latch is cleared by an odd byte write to $3A0001 and set by one to
//! $3A0011. Carry shadow as a separate output flag. Resistive and raw RGB
//! conversion are presentation choices for these fixtures. \[10] Hardware pp.
//! 8, 19 (official), \[23], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:95-142,267-312,507-510`, `ref:
//! Geolith@b165a0df:src/geo_cd.c:1606-1610,1624-1626`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_v.cpp:23-113`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_palette.cpp:41-108` (consensus for
//! digital format and dark control).
//!
//! **Bank and lane contract.** Pre-strobe boot selection is Geolith bank 0. The
//! odd byte strobes $3A000F and $3A001F select Geolith banks 1 and 0,
//! respectively, irrespective of the data byte. SNK, `NeoCD` and the wiki use the
//! opposite numbering for the two stores. Seed both banks through the strobes
//! in fixtures to expose selection independently of names. Word writes to the
//! palette aperture update the full entry. A CPU **byte write stores the byte in
//! both halves** of the addressed word, at an even or an odd address. The
//! 68000 drives a written byte on D15–D8 and D7–D0 together (M68000 User's
//! Manual, data strobe control table, which calls it implementation-specific),
//! and the wiki reports that the two palette RAM /WE pins are tied, so one strobe writes
//! both halves (\[21]). The AES and MV2B buffer forms that strobe from the
//! palette decode and R/W alone, without UDS or LDS (\[45]). MAME agrees: the
//! CD machine inherits the cartridge palette handler, which stores the full bus
//! word and takes no byte mask. The `MiSTer` core uses one unmasked 16-bit write
//! enable for cartridge and CD. Its author also wrote much of the wiki, so
//! the two are not independent.
//!
//! The CD evidence is by design continuity. The wiki lists palette RAM as a
//! separate part on the top-loading boards with NEO-GRC and NEO-GRZ (\[46],
//! \[47]). NEO-GRZ is also described as integrating palette RAM on the CDZ. No
//! CD board schematic or readback was found, so [U-0734] stays open.
//! Two divergences are recorded and not followed. Geolith, the reference
//! emulator for this system, picks one half from the **word index** parity,
//! which matches no 68000 strobe. `NeoCD` and `FBNeo` replace the half named by
//! address bit 0, which needs separate write enables. The CPU address's low bit
//! does choose the returned lane on a byte read. Confidence: consensus of the
//! wiki and MAME for the shared design, inferred for the CD chips. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_v.cpp:95-98`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.cpp:1719,1748-1750`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:922-924`, `ref:
//! NeoGeo_MiSTer@ffaab14c:neogeo.sv:1159,1464-1468,2005-2011`, `ref:
//! NeoGeo_MiSTer@ffaab14c:rtl/io/neo_g0.v`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_palette.cpp`, `ref: Geolith@b165a0df:src/geo_lspc.c:400-439,513-521`,
//! `ref: Geolith@b165a0df:src/geo_cd.c:1621-1639,1649-1652,1723-1725`, `ref:
//! neocd_libretro@b1e04c73:src/memory_paletteram.cpp:5-26`, `ref:
//! neocd_libretro@b1e04c73:src/memory_switches.cpp:49-73`, \[10] Hardware pp.
//! 8–9, \[21], \[13] (single-source (Geolith) for the bank labels).
//!
//! **Visibility contract.** A word write updates the selected store at its
//! strobe. Geolith samples colour for all pixels of the displayed line at cycle
//! 573, including the shadow state then current. Sprite pixels retain the bank
//! selected when that sprite line was built two lines earlier. Fix and backdrop
//! select the active bank at the output event. A palette word changed after
//! sprite preparation and before output therefore affects that prepared
//! sprite's colour. Subsequent changes affect the next sampled line, with the
//! first affected line for a bank change depending on the layer. `NeoCD` builds
//! sprites in resolved colour two lines ahead and can preserve an earlier
//! sprite colour. The wiki describes palette accesses taking the output bus
//! during active display and briefly displaying the accessed colour as snow.
//! The CD ASIC's DAC sampling phase and contention window remain unknown. Demo
//! output uses the Geolith whole-line sample and omits the transient bus
//! artefact. \[21], \[22] (single-source (`NeoGeo` Development Wiki) for the
//! hardware account), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:383-439,557-599,885-887,947-987,1028-1035`,
//! `ref: neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:463-488,762-764` (single-source per
//! model), [U-0734].
//! ## 5. Raster and IRQ timing
//!
//! ### 5.1 Coordinates and geometry
//!
//! Use master ticks for timing. An ordinary NTSC line has **384 dots**, each 4
//! master ticks or 2 stock 68000 cycles. A field has **264 lines**, 101,376
//! dots and 405,504 master ticks. Let H=0 be the rising edge of /HSYNC and let
//! line n=0 begin at the first vertical sync line (V=$0F8). H is the horizontal
//! dot position 0–383, modulo 384. The LSPC status port exposes V and
//! animation, with no H field. \[22], `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.h:32-40`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.h:9-16`, `ref:
//! Geolith@b165a0df:src/geo.c:48-53`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:472-481`, `ref:
//! neocd_libretro@b1e04c73:src/timer.h:13-38` (consensus for NTSC dot and line
//! counts and active dimensions).
//!
//! ```text
//! Axis  Half-open interval              Meaning
//! H     [0,28)                          Back porch.
//! H     [28,348)                        320 active dots. Visible x=H−28.
//! H     [348,356)                       Front porch.
//! H     [356,384)                       Horizontal sync low, returning high at H=0.
//! n     [0,8), V=$0F8–$0FF nominal      Vertical sync.
//! n     [8,24), V=$100–$10F nominal     Upper 16-line border.
//! n     [24,248), V=$110–$1EF nominal   224 active lines. Visible y=n−24.
//! n     [248,264), V=$1F0–$1FF nominal  Lower 16-line border.
//! ```
//!
//! Horizontal blank is 64 dots total. The vertical DAC blank transitions are
//! reported 14 dots after /HSYNC rises. The table labels the nominal line
//! intervals. The demo aperture is the 320×224 rectangle, with no frontend
//! overscan crop baked into guest coordinates. The \[22] account and \[24]
//! support the geometry (single-source (`NeoGeo` Development Wiki) for exact
//! sync/porch definitions). Geolith runs its render event on lines 8–247 and
//! precharges sprite lines at 6 and 7. Its libretro frontend defaults to a
//! 304×224 crop. Removing the left/right crop while keeping the default
//! vertical offset exposes precisely the demo rectangle. `ref:
//! Geolith@b165a0df:src/geo_lspc.h:35-49`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:977-994`, `ref:
//! Geolith@b165a0df:libretro/libretro.c:100-105,903-904,1176-1186`
//! (single-source (Geolith) for render and frontend policy).
//!
//! LSPCMODE word reads put V in 15–7, zero in 6–4, zero in bit 3 for the NTSC
//! demo, and the 3-bit animation counter in 2–0. Geolith changes V from
//! `$0F8+n` to the next value at cycle 712 on each physical line, wrapping $1FF
//! to $0F8. MAME maps its screen line zero to V=$100 and derives the read from
//! its current screen line. `NeoCD` uses the same $100 offset as MAME. A screen
//! origin at V=$100 is eight lines later than the origin in this spec. Geolith
//! and the wiki make bit 3 zero for NTSC. SNK's manual reverses that polarity.
//! SNK describes adding 16 displayed lines above and below plus 16 blanking
//! lines for PAL. The wiki describes 384×312 total and 320×256 active in PAL.
//! The demo fixture is NTSC regardless of BIOS region. CD PAL timing and the
//! timer-stop window remain [U-0739]. U-0740..U-0744 stay reserved for this
//! spec. \[10] Hardware pp. 2, 7 (official), \[13], \[22], \[24], `ref:
//! Geolith@b165a0df:src/geo_lspc.c:472-481,1038-1046`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_v.cpp:176-205`, `ref:
//! neocd_libretro@b1e04c73:src/memory_video.cpp:26-31` (single-source (Geolith)
//! for the demo counter phase and conflicting flag).
//!
//! Geolith exposes 59.599484 Hz across its CD profiles, equivalent to
//! 24,167,829 / 405,504 fields per second on this geometry. `FBNeo` uses a
//! 6,041,957 Hz CD pixel rate, and the current `NeoCD` clock constants use
//! 24,168,000 Hz master (~59.599905 fields/s). `NeoCD` records ~59.5983 `VBlank`
//! interrupts per second in a ten-minute stopwatch count with no board revision
//! identified. MAME uses 24 MHz master (~59.185606 fields/s). For all four
//! initial boards use a 24,168,000 Hz master, 6,042,000 Hz pixel clock
//! (master/4) and exactly 125875/2112 fields/s. Each master-tick label in the
//! raster table counts board master clocks (294 NGCD ticks each). This is a
//! common model pending per-board measurements (U-0703/0739). the NGCD board
//! module (`crates/top-core/src/ngcd/board.rs`), ADR-0016
//! (`docs/adr/0016-neo-geo-cd-family.md`). \[25], \[26], \[27], `ref:
//! Geolith@b165a0df:src/geo.h:68-69`, `ref:
//! Geolith@b165a0df:libretro/libretro.c:1057-1069`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:84-96`, `ref:
//! neocd_libretro@b1e04c73:src/timer.h:13-38`, `ref:
//! neocd_libretro@b1e04c73:src/neogeocd.cpp:215-225`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.h:32-36`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:1082-1097` (single-source (Geolith)
//! for the chosen exact rate, single-source (`neocd_libretro`) for the
//! board-unspecified count).
//! ### 5.2 Timer and event phase
//!
//! MODE bits 4–7 are independent controls. Bit 4 permits IRQ on expiry. Bit 5
//! loads the live counter on a write to TIMERLOW after both halves of the
//! reload word have been assembled. Bit 6 reloads once per field during `VBlank`,
//! and bit 7 reloads on expiry even with bit 4 clear. TIMERHIGH by itself only
//! changes the reload latch. The live counter advances once per dot. In Geolith
//! it is a 32-bit unsigned downcounter that expires when a decrement produces
//! zero. A nonzero reload R therefore expires on the Rth decrement, including
//! in repeat mode. A zero load wraps and takes 2^32 decrements to expire.
//! Without repeat, the zero result also wraps on the next decrement. MAME and
//! `NeoCD` schedule R+1 dots and SNK gives N−1 for a period of N dots and advises
//! against zero. `FBNeo` masks reload bit 31 and adds eight dot units to its
//! relative write delay. The demo takes Geolith's convention and tests R=1, R=0
//! and $FFFFFFFF separately. Also load immediately when a MODE write raises bit
//! 6 while the **readable** V count is $1F0 or higher, as Geolith does. \[10]
//! Hardware pp. 5–7 (official for the controls and N−1 recommendation), \[28],
//! `ref: Geolith@b165a0df:src/geo.c:771-800`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:483-505,1028-1035`, `ref:
//! Geolith@b165a0df:src/geo_cd.c:1702-1721`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.cpp:750-794,818-847`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:2453-2475`, `ref:
//! neocd_libretro@b1e04c73:src/memory_video.cpp:65-107`, `ref:
//! neocd_libretro@b1e04c73:src/timergroup.cpp:46-97` (single-source (Geolith)
//! for demo edge cases), [U-0736].
//!
//! The following event slots preserve Geolith's ordering within each scanline.
//! Cycle c is a stock 68000 cycle label with zero at H=0. In Geolith a step
//! crosses the slot when it spans c and reaches past it. ADR-0016 must turn
//! these labels into scheduler edges and settle exact ties with CPU and DMA
//! strobes, timer decrements and interrupt acknowledges. Keep the CPU
//! instruction batching out of fixture timestamps. `ref:
//! Geolith@b165a0df:src/geo_lspc.c:996-1046`, `ref:
//! Geolith@b165a0df:src/geo.c:759-804` (single-source (Geolith), implementation
//! contract for the labelled edges).
//!
//! ```text
//! Cycle c  Master-tick label 2c  Event
//! 29       58                    Animation tick on line 8. VBlank IRQ event on line 249 (V=$1F1).
//! 573      1146                  For n=8–247, output and clear the current sprite buffer over the current backdrop, prepare sprites for n+2 if enabled, and draw fix over n if enabled. Preparation on n=6 and 7 primes the buffers. With MODE bit 6 set, reload the timer on n=248 (V=$1F0) at this slot.
//! 712      1424                  Advance readable V. The physical line ends after cycle 767.
//! ```
//!
//! MAME schedules `VBlank` IRQ on V=$1F0 at master tick 58 and the reload on that
//! line at 1146. `NeoCD` uses V=$1F0, dots 14 and 285 respectively. SNK places
//! the reload in the first `VBlank` line. The precise CD edges are [U-0735].
//! $3C000C write bit 1 clears timer pending and bit 2 clears `VBlank` pending.
//! Both can be cleared in one write. In Geolith CD bit 0 also clears the
//! level-3 line shared by timer and reset. The demo sends `VBlank` as level 1
//! with vector byte offset $68 and timer as level 3 with offset $64. The vector
//! offsets alone do not identify the CPU IRQ levels. Geolith latches a pending
//! `VBlank` when the CD mask prevents delivery and forwards it when the mask
//! opens. Its interrupt acknowledge also clears the delivered line. the NGCD
//! board module (`crates/top-core/src/ngcd/board.rs`) owns mask, acknowledge
//! and vector routing outside the LSPC. \[10] Hardware p. 7 (official for
//! acknowledge bits 1–2), `ref: MAME@7713cf71:src/mame/snk/neogeo.h:38-40`,
//! `ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:750-752,805-815,838-859`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:862-863`, `ref:
//! neocd_libretro@b1e04c73:src/timer.h:21-30`, `ref:
//! neocd_libretro@b1e04c73:src/neogeocd.cpp:228-250`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:4045-4051`, `ref:
//! Geolith@b165a0df:src/geo_cd.c:1233-1239,1712-1719,1817-1825`, `ref:
//! Geolith@b165a0df:src/geo.c:523-530`, `ref:
//! Geolith@b165a0df:src/geo_m68k.c:1333-1364` (consensus for CD levels,
//! single-source (Geolith) for its vector and delivery behaviour).
//! ## 6. CD graphics RAM, ownership and display gates
//!
//! The renderer sees 4 MiB of sprite DRAM and 128 KiB of fix PSRAM. A sprite
//! tile is 128 bytes and the CD display uses tile number modulo 32,768. A fix
//! tile is 32 bytes and the display sees all 4,096 tiles directly. Sprite
//! upload bank selection ($FF01A1 bits 1–0) picks a 1 MiB CPU aperture, with
//! all four banks visible to the renderer through tile number bits 14–13. Fix
//! uploads select a single store. \[20], `ref:
//! Geolith@b165a0df:src/geo_cd.c:1207-1209,1290-1326,2009-2026`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:354-357,873-877,921-928`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:762-789`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:853-860` (consensus for capacities
//! and tile source, single-source (Geolith) for the exact upload bank selector
//! given the hardware caveat in [U-0737]).
//!
//! In CPU/upload byte order the right half of a sprite tile comes first (bytes
//! 0–63), then the left half (64–127). Within a half, row r starts at offset
//! 4r. Successive bytes contribute pen bits **1, 0, 3, 2**. Bit 0 of each byte
//! contributes to the leftmost pixel of that half, and bit 7 to the rightmost.
//! This order describes data arriving at the graphics RAM interface. MAME
//! swizzles bytes on transfer for its renderer. `FBNeo` decodes \[0,1,2,3] from
//! an internal store whose bytes are paired in reverse guest order. Its word
//! transfers write little-endian pairs and its byte transfers invert address
//! bit zero. The owner's native FMV encoder and Hong Kong 97 asset notes use
//! the same guest byte order. The desk calls the encoder measured and working.
//! The verification attached to the public owner sources is emulator-based.
//! \[29], owner and desk checkout references below, `ref:
//! Geolith@b165a0df:src/geo_cd.c:1362-1370,1391-1401`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:762-776,938-957`, `ref:
//! neocd_libretro@b1e04c73:src/video.cpp:762-794`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:410-452`, `ref:
//! FBNeo@c6e0c699:src/burn/burn_endian.h:4-23,66-71`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neogeo.cpp:342-377`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3684-3725` (consensus for
//! guest plane and bit order).
//!
//! ```text
//! CD byte strobe     Effect in demo
//! $FF0121 / $FF0141  Request / release CPU-side sprite RAM access. Geolith also treats $FF0131 as a sprite release.
//! $FF0129 / $FF0149  Request / release CPU-side fix RAM access.
//! $FF0111            Sprite preparation enabled for zero, disabled for any nonzero byte.
//! $FF0115            Fix rendering enabled for zero, disabled for any nonzero byte.
//! $FF0119            Video rendering enabled for any nonzero byte. Zero suppresses its render events.
//! ```
//!
//! Requests and releases are strobes and ignore the byte value. Geolith word
//! writes to the even word containing these odd addresses deliver its low byte.
//! At initialization neither graphics bus is requested, both layers are
//! individually enabled, and global video rendering is disabled. \[13], `ref:
//! Geolith@b165a0df:src/geo_cd.c:1112-1147,1283-1285,2033-2044`, `ref:
//! neocd_libretro@b1e04c73:src/memory_cdintf.cpp:204-247`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3433-3495` (consensus for the
//! listed primary strobes and enable polarities, single-source (Geolith) for
//! the alternate release and initial values).
//!
//! **Access/ownership contract.** CPU access to the selected graphics store
//! requires its request latch. With it held, the sprite port uses both byte
//! lanes, and the fix port uses the low byte of each word. With it released,
//! Geolith reads all ones and discards writes. Its mapped DMA destination path
//! selects the same storage and byte widths but bypasses those CPU permission
//! checks, even with its DMA Length Limit option off. DMA to palette RAM routes
//! to the normal word-write interface. Geolith does not gate sprite or fix
//! fetches with the upload-request latches. MAME and `FBNeo` hide the
//! corresponding layer while the CPU has the bus, and `NeoCD`'s source records
//! sprite disappearance on an unidentified real board but does not model it in
//! its renderer. Use Geolith's independent request and display latches for the
//! demo. Exact contention and DMA permissions remain [U-0737]. the NGCD board
//! module (`crates/top-core/src/ngcd/board.rs`) supplies the selected transfer
//! target and timestamped writes. \[20], \[1] (single-source (`NeoGeo`
//! Development Wiki) for the physical switch), `ref:
//! Geolith@b165a0df:src/geo_cd.c:651-736,1288-1425`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:977-994`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:278-315,410-478,1070-1079`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:3450-3495`, `ref:
//! neocd_libretro@b1e04c73:src/memory_cdintf.cpp:13-21`, `ref:
//! neocd_libretro@b1e04c73:src/timergroup.cpp:123-157` (single-source per
//! model).
//!
//! **Gate timing contract.** Global video off preserves the previously
//! published pixels, both sprite buffers and the buffer selector. Beam and IRQ
//! timing keep running. With video on, the sprite gate suppresses preparation
//! and the consequent buffer swap, while the usual output and clear of the
//! selected buffer still runs. This permits an already prepared line to drain
//! and the other buffer to retain its indices until the selector advances
//! again. The fix gate takes effect at the next line-output event. `NeoCD` draws
//! black with video disabled and explicitly tracks whether a future sprite line
//! is ready. MAME lacks the three independent display gates in its CD rendering
//! path and uses bus ownership instead. For the demo follow Geolith's
//! stale-buffer behaviour, with deterministic empty buffers and black output
//! before any pixels have been published. The hardware blank and recovery
//! sequencing remain [U-0738]. `ref:
//! Geolith@b165a0df:src/geo_lspc.c:339-352,388-398,961-994,1017-1046`, `ref:
//! Geolith@b165a0df:libretro/libretro.c:1015-1017,1176-1186`, `ref:
//! neocd_libretro@b1e04c73:src/timergroup.cpp:123-157`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeocd.cpp:271-315,1070-1079` (single-source
//! (Geolith) for the demo gates).
//! ## 7. Synthetic fixture expectations
//!
//! These are derived expectations, with no board runs implied. Use digital
//! `(bank,index,word)` triples and display coordinates from §5.1. Start gates
//! and banks explicitly, clear fix/sprite inputs, let the sprite pipeline fill,
//! and use steady mode unless a fixture changes it. Unless a fixture states its
//! own table, supply a synthetic `000-lo.lo` lookup at the chip interface in
//! which vertical shrink $FF maps row r to byte r (tile slot r>>4, pixel row
//! r&15), so every fixture runs without the firmware file. Use [U-0732],
//! [U-0734] and [U-0735] to label fixtures whose sampling edges are
//! model-specific.
//!
//! ```text
//! Fixture                            Stimulus                                                                                                                                                                                                                                                                                                                                    Expected result and evidence
//! Distinct pens and layering         On bank 0 set $FFF=$8000, $231=$4F00, $242=$20F0, $033=$100F. Place sprite 1 with constant pen 1 on palette $23, then overlapping sprite 2 on $24 with alternating pens 2 and 0. Put fix palette 3 pen 3 over the first pixel only. Both sprites begin at X=0, SCB3=$F801, SCB2=$0FFF.                                                      First visible row, x=0,1,2,16 give (0,$033,$100F), (0,$231,$4F00), (0,$242,$20F0), (0,$FFF,$8000). Derived from §2.4, §3 and §4 (consensus for order, single-source (Geolith) for line setup).
//! 96 and 97                          Enable sprites 1–97 at y=0, one tile high. Sprites 1–95 cover the line but sit at X=320 or use transparent tiles. Put sprite 96 at X=20 with pen 1 on palette $23, and 97 there with pen 2 on $24. Fix clear.                                                                                                                               x=20 shows (0,$231,$4F00). Change sprite 1's height to zero, resample after the two-line preparation lag, and x=20 shows (0,$242,$20F0). A write of a marker to an unused list word stays intact after both preparations. Derived from §2.4 (single-source (Geolith)).
//! Odd horizontal shrink and flip     Take a tile row with pens 1 through 15 in columns 0–14 and pen 0 in column 15. Use H=$3, palette $23, and let entry $230+p contain $0100+p for p=1–15.                                                                                                                                                                                      Four consecutive pixels have indices $233,$235,$239,$23D with words $0103,$0105,$0109,$010D. Under flip they have indices $23E,$23C,$238,$234 with words $010E,$010C,$0108,$0104. The next pixel is backdrop. A sticky successor starts four pixels after the origin independently of its own H. Derived from §2.2–2.3 (single-source (Geolith) for flipped subsampling).
//! Odd vertical shrink and height 33  At the isolated chip lookup interface provide a synthetic table for Z=$03 whose rows 0,1,2,3 return $01,$23,$45,$67. Use height 33, X shrink $0, no flips. Assign palette $24 to every tile and set the one kept tap in the source rows listed below to distinct pens 1–8 respectively. Set entries $241–$248 to $0201–$0208.               At relative rows 0–7 expect (tile,row) pairs (0,1), (2,3), (4,5), (6,7), (25,8), (27,10), (29,12), (31,14), hence indices $241–$248 and words $0201–$0208. Relative row 8 repeats the first pair, and 511 repeats the last. Change the SCB3 origin to expose each relative row inside the active field. Derived from §2.3 (consensus for fold and lookup at height 33).
//! CD plane order                     Use an otherwise zero sprite tile with left-half row bytes $01,$02,$04,$08 at offsets 64–67 and only byte 1 of the right-half row set to $01. Set bank 0 palette $23 pens p=1–15 to $0100+p and leave X shrink at $F.                                                                                                                       Relative x=0,1,2,3,8 give indices $232,$231,$238,$234,$231 and words $0102,$0101,$0108,$0104,$0101. x=4 and 9 show backdrop. Derived from §6 (consensus).
//! Animation substitution             Program tile $000D with both animation attribute bits set and arrange $000B, $000F and $000D to produce pens 1, 2 and 3 of palette $23 respectively. Set pens 1–3 to $4F00, $20F0, $100F. Use MODE speed 1 and sample a sprite line prepared with counter 3. Repeat with only the four-frame bit set and again with substitution disabled.  Both bits set fetch $000B and give (0,$231,$4F00). The four-frame bit alone fetches $000F and gives (0,$232,$20F0). Disabled substitution uses $000D and gives (0,$233,$100F) as the counter continues. Once the speed is loaded, successive counter changes are two fields apart. Derived from §2.5 (single-source (Geolith) for phase and independent progression).
//! Mid-line word write                Prepare an opaque bank-0 sprite line using index $231 across 16 pixels. On target line N write $20F0 over $4F00 at $231, first at cycle 400 and then in a separate run at 700.                                                                                                                                                              The entire strip on line N is (0,$231,$20F0) in the first run, and (0,$231,$4F00) in the second. N+1 uses the new word in both runs. The write lies in nominal active H in the first run and after the output sample in the second. Derived from §4 and §5 (single-source (Geolith)).
//! Mid-line bank select               Set bank 0 $231 to $4F00 and bank 1 $231 to $20F0. Set fix index $033 in bank 1 to $100F and cover an adjacent pixel. Switch 0→1 at cycle 400 of N.                                                                                                                                                                                         Sprite on N and N+1 keeps (0,$231,$4F00), and on N+2 becomes (1,$231,$20F0). Fix on N already shows (1,$033,$100F). Derived from §4 and §5 (single-source (Geolith)).
//! Mid-line SCB write                 Prepare a red sprite at X=20. Change SCB4 to X=40 at cycle 400 on N, with the tile visible on N through N+3. Repeat with the write at cycle 700.                                                                                                                                                                                            The first run moves (0,$231,$4F00) from x=20 to x=40 on N+2, and the second on N+3. Newly uncovered pixels show (0,$FFF,$8000). Add t−1/t/t+1 tests once ADR-0016 fixes the same-tick order. Derived from §2.4 and §5 (single-source (Geolith)).
//! Timer arithmetic and status        With MODE bits 4+5 set, high word zero, write low $0001 away from any other event. Repeat with low zero, then both halves $FFFF. Separately observe MODE on each side of the cycle-712 slot in line 263.                                                                                                                                    R=1 expires on the next decrement. R=0 expires at 2^32 decrements with no intervening reload. R=$FFFFFFFF takes 2^32−1. The V field changes $1FF→$0F8. Derived from §5 (single-source (Geolith)).
//! ```
//!
//! ## 8. ADR-0016 decisions and outstanding evidence
//!
//! - Bind the exact board clock and supported display standard to profile
//!   identity. Keep H/V geometry and host crop as separate parameters.
//!
//! - Assign an exclusive scheduler boundary to the annotated cycle slots. Order
//!   CPU and DMA writes, timer decrement/reload, line sample, V increment, and
//!   IRQ assertion/acknowledge for simultaneous edges.
//!
//! - Preserve the two prepared sprite buffers, bank-qualified indices, buffer
//!   selector, raster phase, animation divider and live timer state across
//!   save/restore. Assign ownership of graphics latches and pending IRQs
//!   between the LSPC and CD board composition. Bind L0 firmware by hash.
//!
//! - Choose how the demo's Geolith timing and unresolved CD access behaviours
//!   are represented in accuracy claims. The unknowns below propose
//!   independent board probes and name the current contract for each one.
//!
//! No CD-board-specific capture of palette snow, fast VRAM slots, or gate
//! recovery was found in the SNK manual, `NeoGeo` Development Wiki articles, four
//! emulator trees, desk platform notes or owner-project verification records.
//! The Toshiba datasheet specifies a 128K×8 mask ROM for the TC531001 (official
//! for capacity). The LSPC lookup addressing comes from the video evidence in
//! §2.3. \[30], \[16].
//!
//! Local corroboration was read at these revisions:
//!
//! - archived project notes `7928a1d1da4e0d0620e85539629aee9c7418306f`,
//!   `knowledge/platforms/neo-geo-cd.md:49-65` and
//!   `knowledge/platforms/neo-geo.md:216-245`. The latter covers the
//!   direction-dependent MODE register. Also inspected the archived `Sprites`,
//!   `Sprite_shrinking`, `Sprite_graphics_format`, `Fix_layer`,
//!   `Fix_graphics_format`, `Memory_mapped_registers` and `Palettes` wiki
//!   articles against their online counterparts.
//!
//! - Owner FMV player `0fc8cef97b705b71084c2ef0189ed3e093791dff`,
//!   `tools/encode_native_stream.py:245-257`, `src/main.asm:775-809` and
//!   `docs/benchmarks.md:19-34`. The upload loop requests and releases the
//!   sprite bus around the batch. The benchmark uses MAME CDZ.
//!
//! - Owner Hong Kong 97 port `bf74576a5fc2f258d3ff4b73f6f3f0464b020cb4`,
//!   `docs/assets.md:8-28`, `src/neogeo/main.c:159-170` and
//!   `docs/verification.md:19-42`. The port exercises the CD video path in
//!   MAME.
//!
//! ## 9. Cartridge boards (AES and MVS)
//!
//! Amendment for M-NG (S-NG-AV, #861). It adds the cartridge-board contract of
//! this chip beside the Neo Geo CD contract above. **Nothing in §§1–8 changes and
//! no change to Neo Geo CD behaviour is proposed**: a CD-side difference is
//! recorded here as a difference, and the CD code keeps its current behaviour
//! (15 tile bits, the CD plane order, a fixed 128 KiB fix store, the Neo Geo CD
//! time grid) until a witness says otherwise. This is stage 1 of the clean-room
//! pipeline only. Nothing here was run: every item is static source analysis at the
//! pinned revisions below, and the runnable oracle (I-NG-ORACLE0, #831) has not
//! produced a trace yet. Wiki pages are single-source and are pinned by `oldid`.
//!
//! ```text
//! Source                                   Revision                                   Role for cartridge boards
//! MAME                                     7713cf7196a5f412c206117ce2c0d01320e5379f   Contract for the cartridge board (CLEAN-ROOM.md row)
//! Geolith                                  b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43   Contract for the shared chip (this crate)
//! FBNeo                                    c6e0c6995e71524e90757740645c857257cefd44   Third voice
//! NeoGeo Development Wiki                  pinned per reference below                 Hardware account, single-source
//! ```
//!
//! Citations in this section use the first eight hex digits, as above. When
//! MAME and Geolith differ on something that lives on the cartridge board (tile
//! address masking, fix banking), the board contract is MAME. When they differ on
//! something inside the LSPC (sprite evaluation, shrink, timing), §§1–8 and
//! Geolith decide.
//!
//! ### 9.1 Device clock inputs
//!
//! This crate takes its time grid from `top_time::NgcdTimebase` today (the `Grid`
//! alias in `lib.rs` and the event slots in `raster.rs`). That is a property of the
//! CD profile, not of the chip. A cartridge profile needs these inputs from the
//! board, as integer tick counts of its own grid per input clock edge: the master
//! clock, the dot clock (master ÷ 4), dots per line (384), lines per field (264,
//! or 312 for PAL, §9.7) and the field-start phase. The slot labels of §5.2 stay
//! valid on every board, because they are 68000 cycle counts and the 68000 runs at
//! master ÷ 2 in both references (cycle c is 2c master clocks).
//!
//! ```text
//! Board profile       Master clock (Hz)   Dot (÷4)       Line (384 dots)   Field (264 lines)   Evidence
//! MVS, every slot     24,000,000          6,000,000      15,625            59.185606           MAME@7713cf71:src/mame/snk/neogeo.h:32-36; Geolith@b165a0df:src/geo.h:69; wiki Framerate
//! AES                 24,167,829          6,041,957.25   15,733.8          59.599484           Geolith@b165a0df:src/geo.h:68; wiki Clock and Framerate; MAME uses 24 MHz
//! Neo Geo CD (§5.1)   24,168,000          unchanged      unchanged         unchanged           this crate, unchanged
//! ```
//!
//! The master-clock-to-field arithmetic is the same on every board: 1,536 master
//! clocks per line and 405,504 per field. Geolith runs both cartridge systems on
//! that count and changes only the reported presentation rate (it picks 59.185606
//! Hz for MVS and the Universe BIOS and 59.599484 Hz for AES). MAME runs the AES
//! on its 24 MHz constant. So the crystal changes the real-time scale and no
//! reference changes a chip ratio. The AES crystal value 24,167,829 Hz is
//! single-source (wiki \[39], \[40]) corroborated by Geolith's presentation constant; the
//! MVS 24 MHz is consensus (MAME, Geolith, wiki). Whether the AES revisions all
//! share one crystal and the oscillator tolerance are U-2478. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.cpp:2151-2162`, `ref:
//! Geolith@b165a0df:src/geo.c:48-54`, `ref: Geolith@b165a0df:src/geo_mixer.c:127-135`.
//!
//! Requirements for the shared-chip cut (I-NG-SHARE1, #872):
//!
//! - The chip takes a board-supplied grid and rejects a foreign grid before it
//!   mutates state, in both argument orders. The CD profile keeps
//!   `NgcdTimebase` bit for bit, and the NGCD baselines (NGCD-BASE0, #833) stay
//!   identical.
//! - The raster event table of §5.2 is written once in master-clock labels. A
//!   board's grid scales those labels, so a cartridge profile adds no new slot.
//! - Field-start phase and the readable V counter origin (§5.1) stay the
//!   Geolith phase for every board. MAME's origin is eight lines later and is a
//!   recorded divergence, not a board property.
//!
//! **Implemented (I-NG-SHARE1, #872).** `BoardGrid` is the board input: the
//! grid domain and the ticks per master clock. `Lspc::with_grid` builds the
//! chip on it and `Lspc::new` is the CD profile, `BoardGrid::NGCD`. The slot
//! labels are written once in `grid.rs` as master-clock counts, and the raster
//! reads them through the grid. `BoardGrid::edge` and `BoardGrid::order` take a
//! `Time` and reject a time of another grid, the second operand as well as the
//! first, before a board acts on it. The chip's own methods take tick counts,
//! so the board converts at its boundary. `Stateful::Config` is the grid, and
//! the restore check that a timer deadline lies on a dot uses it, so a board
//! state is validated on its own grid. Scalars, blocks and the chunk version
//! are unchanged, so every CD file loads and saves byte for byte as before.
//!
//! ### 9.2 Board fetch adapters
//!
//! The CD profile passes the `Graphics` struct: fixed arrays of 4 MiB sprite RAM,
//! 128 KiB fix RAM and the 64 KiB lookup, with three CD limits written into the
//! renderer: the sprite tile number is masked to 15 bits, the fix cell addresses a
//! fixed 128 KiB store through 12 tile bits, and `sprite_pen` reads the CD plane
//! order (§6). A cartridge profile must not reuse those three choices. It supplies
//! four read-only functions of storage, each a pure function with no time input:
//!
//! ```text
//! Adapter           Input                                                         Output       Owner of the policy
//! Sprite pen        20-bit tile number, pixel row 0–15, pixel column 0–15         4-bit pen    Board (C ROM size, mirror, plane order)
//! Fix pen           source (SFIX or S), 14-bit tile index, row 0–7, column 0–7    4-bit pen    Board (S size, bank selection input)
//! Lookup byte       shrink table 0–255, row 0–255                                 byte         Board (one 64 KiB ROM, as on CD)
//! Fix bank type     none, per line, per tile                                      parameter    Cartridge recipe (S-NG-PROT, #843)
//! ```
//!
//! Auto-animation substitution (§2.5), vertical flip, horizontal flip and the
//! shrink taps stay in the chip, so the adapter sees the final row and column.
//! The CD adapter keeps its 15-bit mask and its plane order inside itself. A
//! cartridge adapter keeps the other policies of §9.3 and §9.4 inside itself.
//! Chip code never branches on the board name.
//!
//! **Implemented (I-NG-SHARE1, #872).** The `Fetch` trait carries the three pure
//! functions: `sprite_pen` takes the 20-bit tile number (auto-animation
//! applied, SCB1 bits 7–4 as tile bits 19–16), the final row and the final
//! column, `fix_pen` takes the 12-bit tile number of the map cell and the row
//! and column inside the 8 by 8 tile, and `lookup` takes the shrink table and
//! the row. `Graphics` is the CD adapter and keeps the 15-bit mask, the CD
//! plane order and the 128 KiB fix store inside itself. The banked fix input
//! (§9.4) widens `fix_pen` (I-NG-LSPC2, below). Palette word storage is `PaletteRam`:
//! it takes a bank-qualified offset, a word and the `Lanes` to replace. The
//! byte-lane choice is not in the chip. The CD board writes both lanes (§4)
//! (`crates/top-core/src/ngcd/board.rs`), and a cartridge board picks its own
//! (U-2476).
//!
//! **Implemented (I-NG-LSPC2, #877).** `fix_pen` takes the bank of the cell as a
//! new input, and `Fetch::fix_bank` asks the board for it once per cell per line.
//! The chip hands the adapter a read-only view of its VRAM words and never
//! branches on a bank type: the default answers bank 0 without reading VRAM, so
//! the CD adapter is unchanged. The cartridge adapter is
//! `top_neogeo::fetch::CartridgeFetch`, which holds the 20-bit mask, the plane
//! order, the S and SFIX masks and the two bank types, with the recipe's type
//! as its parameter. `Lspc::vram_bytes` is a peek for the debugger viewers.
//!
//! ### 9.3 Cartridge sprite tile addressing
//!
//! **Tile number.** The sprite tile is 20 bits. SCB1's even word holds tile bits
//! 15–0 and bits 7–4 of the odd word hold tile bits 19–16 (§2.1). The cartridge
//! board uses all 20 bits, which can address 2^20 tiles of 128 bytes (128 MiB).
//! The CD renderer's 15-bit mask comes from the CD sprite RAM size and is not a
//! chip property. The P bus carries the C ROM address as a 20-bit tile number, a
//! half select (CA4) and a 4-bit line number (wiki \[31], single-source (wiki)).
//! Auto-animation (§2.5) replaces the low two or three bits of the 20-bit number.
//! `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:373-384`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:872-878,925-928` (consensus MAME and Geolith for
//! the field positions and for substitution on the full number).
//!
//! **C ROM pair layout.** Cartridge C ROMs come in pairs. The pair image
//! interleaves bytes: the odd-numbered ROM of a pair (C1, C3, …) supplies even
//! byte offsets and the even-numbered ROM (C2, C4, …) supplies odd offsets. A tile
//! is 128 bytes of the pair image.
//!
//! ```text
//! Byte offset in the 128-byte tile   Content
//! $00–$3F                            Pixels 8–15 (the right half), rows 0–15, four bytes per row
//! $40–$7F                            Pixels 0–7 (the left half), rows 0–15, four bytes per row
//! Within a row, the four bytes at +0, +1, +2, +3 are bit planes 0, 2, 1, 3 respectively
//! Within a plane byte, bit 0 is the left-most pixel of that half and bit 7 the right-most
//! Pen = plane 3 in bit 3, plane 2 in bit 2, plane 1 in bit 1, plane 0 in bit 0
//! ```
//!
//! So the odd ROM of a pair carries planes 0 and 1 and the even ROM carries
//! planes 2 and 3, as the wiki states for cartridge systems. MAME, Geolith and
//! `FBNeo` agree on every item of the table, each in its own container. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:631-643,662-696` (decoder of the pair
//! image), `ref: MAME@7713cf71:src/mame/snk/neogeo.cpp:3083` (the driver tags C1 as
//! planes 0 and 1, loaded on the even bytes), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:737-777,925-957` (cartridge order 0, 2, 1, 3,
//! and half selection), `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neogeo.cpp:255-310`, wiki \[29] Sprite
//! graphics format (consensus of three). The CD upload order of §6 stores the same
//! four planes in a different byte arrangement: byte 0 feeds pen bit 1, byte 1
//! feeds bit 0, byte 2 feeds bit 3 and byte 3 feeds bit 2, while the cartridge
//! image feeds bits 0, 2, 1 and 3 from bytes 0 to 3. Geolith and `FBNeo` decode the
//! two arrangements with separate routines (`ref:
//! Geolith@b165a0df:src/geo_lspc.c:755-775`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neogeo.cpp:342-377`), so a board adapter
//! selects the arrangement and the chip does not.
//!
//! **Region size and mirroring.** The pair image is addressed by tile number
//! masked to the next power of two of its size in tiles. For a power-of-two image
//! the masking is an address mirror, and all three references agree. For an image
//! that is not a power of two (for example 24,576 tiles), they differ:
//!
//! ```text
//! Reference   Tile number between the image size and the next power of two
//! MAME        Its decoded array is zero-filled up to the next power of two, so every pen is 0 (transparent).
//! FBNeo       Marks those tiles transparent. Mask is the next power of two of the image size.
//! Geolith     Wraps the byte offset modulo the image size, so the tile shows the tile at (number mod size).
//! ```
//!
//! The board contract is MAME and `FBNeo` (consensus of two against one on a
//! board-side address mask): **the tile number is masked to the next power of two
//! of the populated tile count. A masked number below the populated count maps
//! directly and one at or above it reads transparent. For a power-of-two image
//! the second case cannot occur, so the mask is a pure mirror.** Geolith's modulo
//! differs only for non-power-of-two images. Whether real C ROM sockets with unpopulated address
//! lines mirror or float is U-2465. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:393,542-562,662-696`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_run.cpp:665-667,729`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_sprite.cpp:307-330`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:355-357,925-928`, `ref:
//! Geolith@b165a0df:src/geo.c:153-172`.
//!
//! **Unchanged.** Positions, chaining, heights, shrink taps, the lookup table,
//! the 96-per-line limit and the 1–381 range follow §2. The only addressing
//! changes of this section are the mask width and the plane arrangement.
//!
//! ### 9.4 S ROM, SFIX and banked fix fetches
//!
//! **Sources.** A cartridge S ROM holds 4,096 tiles (128 KiB) of 32 bytes without
//! banking. MVS boards also carry the board SFIX ROM (64 KiB or 128 KiB, wiki
//! \[44]). The AES has no SFIX ROM. The S address is a 12-bit tile number, then a
//! half bit (right half = 0), a column-in-half bit and a 3-bit line number, which
//! is the byte layout of §3 (wiki \[19], \[31]).
//!
//! **Selector.** An odd-byte write to $3A000B (`REG_BRDFIX`) selects the board SFIX
//! and a write to $3A001B (`REG_CRTFIX`) selects the cartridge S ROM. The data
//! byte is ignored. The same latch bit also selects the Z80 program ROM: SM1 on
//! the board for $3A000B and the cartridge M1 for $3A001B. MAME wires one
//! system-latch output to both (`set_use_cart_audio`), and Geolith's two cases
//! switch both. The latch bit is outside this crate; the board tells the chip
//! which source is current. On the **AES** the latch has no effect: MAME connects
//! the latch output to nothing on the AES and fixes the source to the cartridge.
//! Geolith's AES path would select a null SFIX on a `REG_BRDFIX` write, which is
//! not adopted. Geolith selects the cartridge source at load, and MAME's power-on
//! value follows its latch reset, which was not read here. The BIOS writes the
//! latch early: U-2479. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.cpp:1133-1138,1992,2131-2140`, `ref:
//! Geolith@b165a0df:src/geo_m68k.c:1069-1073,1108-1112,1323-1324`, `ref:
//! Geolith@b165a0df:src/geo_neo.c:130` (consensus for the switch on MVS,
//! single-source (MAME) for the AES rule).
//!
//! **Size and mirroring.** Fix tile addressing masks the byte address with the
//! source size minus one, so a 64 KiB SFIX or S ROM mirrors every 2,048 tiles
//! (MAME). Geolith does not mask the plain S ROM, which reads past a short array
//! and is not adopted. `ref: MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:180-245`,
//! `ref: Geolith@b165a0df:src/geo_lspc.c:535-602`.
//!
//! **Banked fix (S larger than 128 KiB).** Late cartridges carry up to 512 KiB of
//! S data as four banks of 4,096 tiles. The cartridge chip adds two bank bits to
//! the 12-bit tile number. The bank bits are inverted: a stored 0 selects bank 3
//! and a stored 3 selects bank 0. They come from VRAM words $7500–$75DF, which sit
//! outside the 40 × 32 map the chip draws. Banking applies to the cartridge S ROM
//! only and never to the SFIX. All three references use the same two algorithms
//! and differ in how they choose one.
//!
//! ```text
//! Type 1, per line (Garou, Metal Slug 3 and 4; wiki: NEO-CMC 042 and 050)
//!   Words are walked in pairs: the flag word at $7500+2i and the bank word at $7580+2i, i = 0, 1, ...
//!   A pair is a switch when the flag word is $0200 and the high byte of the bank word is $FF.
//!   A switch sets the current bank to (bank word & 3) ^ 3 and gives that bank to two successive map rows.
//!   Any other pair gives the current bank to one map row. The bank persists across rows until the next switch.
//!   The map row r (2–29 on the visible aperture) uses entry r − 2 of the resulting list of 32 rows.
//!   Initial bank before the first switch: 3 in MAME and FBNeo, 0 in Geolith.
//!
//! Type 2, per tile (King of Fighters 2000, Matrimelee, SVC Chaos, King of Fighters 2003; wiki: NEO-CMC 050)
//!   The word for map column x and map row r is at $7500 + (r − 1) + 32 × floor(x / 6).
//!   Its 2-bit group for column x is at bit shift (5 − (x mod 6)) × 2, left-most column of the six in bits 11–10.
//!   The bank is (group) ^ 3. The tile number gains bank × 4,096.
//! ```
//!
//! The board contract is MAME for the algorithms (consensus of the three), with
//! **initial bank 3** (MAME and `FBNeo`). Geolith's initial bank 0 is a divergence.
//! Which of the three types a cartridge uses (none, 1 or 2) is a recipe property
//! (S-NG-PROT, #843): MAME stores it in each cartridge device, Geolith in its
//! per-title table and `FBNeo` from a hardware flag, and `FBNeo` turns banking on from
//! 256 KiB of S data while MAME's test is more than 128 KiB. When banking is not
//! selected the plain map is drawn even if the S data is larger. The hardware
//! account (wiki \[32]) says the cartridge chip latches the extra bits while the
//! LSPC fetches the off-screen part of the map; no reference models the latch, and
//! all three read VRAM at draw time. What the chip holds at the first line of a
//! field, on which VRAM state a mid-frame write acts, and how many rows a switch
//! covers on hardware are U-2466. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_spr.cpp:180-245`, `ref:
//! MAME@7713cf71:src/devices/bus/neogeo/cmc.h:23-215` (types per device), `ref:
//! Geolith@b165a0df:src/geo_lspc.c:605-734`, `ref:
//! Geolith@b165a0df:src/geo_neo.c:205-340`, `ref:
//! FBNeo@c6e0c699:src/burn/drv/neogeo/neo_text.cpp:84-136,374-393`.
//!
//! ### 9.5 Serializer (NEO-ZMC2, PRO-CT0, NEO-CMC) placement
//!
//! The serializer turns the 32 bits of C ROM data (two 16-bit ROMs) into the
//! eight pixels of a half line. Its inputs are a 12 MHz clock, the flip control H
//! (reverse the pixel order for horizontal flip), EVEN (swap the two pixel outputs),
//! LOAD and chip selects, and its outputs are two opacity bits and two 4-bit pens
//! (wiki \[33]). It holds no state that is visible to software, and no reference
//! models it as a separate device: its effect is the pixel order of §9.3 and the
//! flip rule of §2.3. Placement differs by board generation, from the wiki
//! (single-source):
//!
//! ```text
//! Part                  Placement
//! PRO-CT0               First serializer. AES and MVS cartridges, and the MV4 and MV6 mainboards. Later replaced by NEO-ZMC2 and then NEO-CMC.
//! NEO-ZMC2              AES cartridges, and the mainboards of the MV1, MV1A, MV1F family and MV2 family. On a cartridge it also carries the Z80 bank function (cartridge spec, #840).
//! NEO-CMC (042, 050)    Cartridges only. It contains the NEO-ZMC2 function, so the serializer travels with the cartridge on both AES and MVS.
//! NEO-GRC2, NEO-GRZ     MV1B family and MV1C mainboards: integrated, no separate serializer chip.
//! ```
//!
//! Two facts follow for the model. The AES board has no serializer, so an AES
//! cartridge always carries one. An MVS mainboard may carry one, and an older MVS
//! cartridge may then rely on it. A board that has a serializer on the mainboard
//! and a cartridge that has its own give the same pixels, because the serializer is
//! a pure transform. The wiki board list is incomplete for some boards (the MV4F
//! row is cut off), and the per-board table belongs to the board spec (S-NG-SYS
//! #836, S-NG-MVS #845). Which cartridges depend on the mainboard part, and whether the
//! three parts differ in any observable corner (for example EVEN and H for
//! non-power-of-two images), is U-2467. Wiki \[33], \[34], \[35], \[42], \[43].
//!
//! ### 9.6 LSPC-A0
//!
//! The first-generation chipset (LSPC-A0 with PRO-B0 and PRO-C0, instead of
//! LSPC2-A2 with NEO-B1) is on the first AES revision and on the MV1, MV2, MV4 and
//! MV6 boards. PRO-B0 holds the palette-number half of the line buffers and PRO-C0
//! the colour-number half (wiki \[37], \[42]). The wiki says the two LSPC chips do
//! approximately the same thing. MAME, Geolith and `FBNeo` have one video model for
//! every cartridge board and none of them names a behavioural difference. **Contract:
//! the LSPC-A0 boards use the LSPC2-A2 contract of §§1–8 and §9.1–§9.5.** Whether
//! register read-back bits, the timer, the sprite limit or the line-buffer
//! visibility differ is U-2468 and needs a hardware witness; no difference is
//! proposed without one.
//!
//! ### 9.7 LSPC2 PAL
//!
//! The LSPC2-A2 has a `PAL/NTSC` (`VMODE`) pin latched at reset (wiki \[36],
//! `NeoGeoFPGA-sim@c08fb1fb` \[48], `NeoGeo_MiSTer@ffaab14c` \[49]). Selecting
//! PAL (`VMODE = 1`) leaves the horizontal line geometry at 384 dots (1,536
//! master clocks per line, 4 master clocks per dot) and widens the vertical
//! counter and active aperture:
//!
//! ```text
//! Field / signal        NTSC (VMODE = 0)                PAL (VMODE = 1)
//! RASTERC reload value  $0F8 (248)                      $0C8 (200)
//! RASTERC range         $0F8–$1FF (264 lines)           $0C8–$1FF (312 lines)
//! Total dots / mclk     101,376 / 405,504               119,808 / 479,232
//! Active aperture       320 × 224 ($110–$1EF)           320 × 256 ($100–$1FF)
//! Top / bottom borders  16 + 16 lines, blanked          16 + 16 lines, active
//! VBlank (BNK = 1)      $1F0–$1FF and $0F8–$10F (40)    $0C8–$0FF (56 lines)
//! VSYNC                 $0F8–$0FF (8 lines)             ~$0D8–$0DF (8 lines; flip-flop phase open)
//! LSPCMODE ($3C0006) b3 0                               1
//! Auto-animation clock  $0FF → $100 (RASTERC\[8] rise)  $0FF → $100 (RASTERC\[8] rise)
//! MODE b6 timer reload  $1F0 (BNKB falling edge)        $0C8 (BNKB falling edge)
//! VBlank IRQ source     BNK rising edge ($1EF → $1F0)   BNK rising edge ($1FF → $0C8)
//! REG_TIMERSTOP b0      no effect                       pauses dot timer while V ∈ [$0D0, $0FF] (48 lines)
//! ```
//!
//! **Line count and vertical counter (`consensus` die-traced + wiki).** The two
//! 4-bit raster counter stages load `{3'b011, ~VMODE, ~VMODE, 3'b100}` (with
//! `RASTERC[0]` driven by the line toggle) whenever the counter wraps past
//! `$1FF` (\[48] `Video/videosync.v:63-67`, \[49] `rtl/video/videosync.v:123-139`).
//! That gives `$0F8..=$1FF` (264 lines) when `VMODE = 0` and `$0C8..=$1FF`
//! (312 lines) when `VMODE = 1`. The 48 extra PAL lines appear at the start of
//! vertical blanking before `$100`.
//!
//! **Visible window and vertical blank (`consensus` die-traced + wiki).** In
//! PAL, `BNKB` equals `RASTERC[8]` and `BNK` is its complement (\[48]
//! `Video/videosync.v:85-88`, \[49] `rtl/video/videosync.v:177-180`). Vertical
//! blanking therefore covers all 56 lines `$0C8..=$0FF`, and all 256 lines
//! `$100..=$1FF` are active: the 16 top-border lines (`$100..=$10F`), the 224
//! standard lines (`$110..=$1EF`), and the 16 bottom-border lines
//! (`$1F0..=$1FF`), matching the wiki's 320 × 256 active frame (\[24], \[41]).
//! Using the same `logical_y = V − $100` coordinate mapping as NTSC exposes all
//! 32 fix tilemap rows (0–31) and keeps sprite `SCB3` Y coordinates aligned
//! with NTSC (`$110` remains `logical_y = 16`). `VSYNC` is gated from
//! `RASTERC[8]`, `RASTERC[5]` and `RASTERC[4:3]` and delayed through two
//! flip-flops, placing an 8-line sync pulse around `$0D8..=$0DF`; the exact
//! single-line edge phase depends on reset `FLIP` polarity and remains open in
//! U-2469.
//!
//! **Status register flag polarity (`consensus` die-traced + wiki + Geolith).**
//! `REG_LSPCMODE` (`$3C0006`) reads `{RASTERC[8:0], 3'b0, VMODE, AA_COUNT[2:0]}`
//! (\[48] `Video/lspc_regs.v:83`), placing `0` for NTSC and `1` for PAL in bit 3.
//! SNK's manual reverses this polarity (§5.1).
//!
//! **Vertical interrupt, auto-animation, and timer reload points (`single-source`
//! die-traced, corroborated by NTSC contract).** Because `BNKB = RASTERC[8]`
//! in PAL, `BNK` rises (triggering the `VBlank` IRQ latch) and `BNKB` falls
//! (triggering the `MODE` bit 6 `RELOAD_MODE1` one-shot) at the `$1FF → $0C8`
//! boundary (\[48] `Video/timer.v:71-76`, \[49] `rtl/video/lspc_timer.v:121-143`,
//! \[48] `Video/lspc2_a2.v`). Placing the PAL field cut at physical line 0
//! (`V = $0C8`) aligns the field boundary with that edge: `VBlank` IRQ at label
//! 58 of `$0C8`, `MODE` bit 6 reload at label 1,146 of `$0C8`, auto-animation
//! clock at label 58 of line 56 (`V = $100`, the rising
//! edge of `RASTERC[8]`, \[48] `Video/autoanim.v`), and priming sprite
//! preparation on lines 54 and 55 (`V = $0FE, $0FF`). Raising `MODE` bit 6
//! while readable `V < $100` (inside PAL VBlank) reloads immediately.
//!
//! **PAL timer-stop switch (`$3C000E` bit 0; `consensus` of two die-traced
//! models, diverges from wiki prose).** Both \[48] (`Video/timer.v:88-92`,
//! `Video/lspc_regs.v:139`) and \[49] (`rtl/video/lspc_timer.v:154-157`,
//! `rtl/video/lspc_regs.v`) gate the 32-bit dot timer off when `VMODE = 1`,
//! the latched `$3C000E` bit 0 is `1`, `RASTERC[8] = 0`, and `RASTERC[5:4] ≠ 00`.
//! That pauses the counter across `$0D0..=$0FF`: **48 lines (18,432 dots)**,
//! leaving exactly `312 − 48 = 264` active timer lines (**101,376 dots**) per
//! PAL field — the same active dot count as an NTSC field. The wiki prose
//! (\[13]) describes "the first and last 16 lines (32 total)", which disagrees
//! with the die-traced gate equation and is recorded in U-2469. Note that
//! \[48] wires the flip-flop's inverted output `nQ` into the un-inverted gate
//! input while \[49] corrects the naming to `Q` with `~TIMER_STOP`; both yield
//! the same observable rule (writing bit 0 = `1` enables the pause; reset
//! clears it to `0`).
//!
//! **Field rate and audio rate relation (AES crystal).** On the documented
//! 24,167,829 Hz AES crystal (\[39], U-2406, U-2478), `DomainId::NgAes` ticks
//! at `386,685,264,000` Hz (16,000 ticks per master clock). One PAL field is
//! `312 × 384 × 4 = 479,232` master clocks = `7,667,712,000` ticks, giving the
//! exact reduced rational field rate
//! `24,167,829 / 479,232 = 8,055,943 / 159,744` fields/s (≈ 50.430332 Hz; the
//! wiki rounds to 50.429). The 48 kHz audio output pair period is unchanged at
//! `386,685,264,000 / 48,000 = 8,055,943` ticks (≈ 951.808 stereo pairs per PAL
//! field). The AES video clock cleaner divides the main clock against the colour
//! burst, which is analogue and has no digital effect (wiki Video PLL \[26]).
//! MAME and Geolith model NTSC only, so there is no emulator oracle. U-2469.
//! The cartridge board selects this mode through the `aes-pal` variant.
//!
//! ### 9.8 RGB DAC levels per board
//!
//! The digital word, the dark bit, the shadow latch and the bank rules of §4 are the
//! same on every cartridge board, because the palette store, the strobes and the
//! DAC ladder are the same parts. The analogue stage is a resistor ladder with
//! five bit resistors of 3,900, 2,200, 1,000, 470 and 220 Ω (bit 4 to bit 0), an
//! 8,200 Ω pull-down that the dark bit enables and a 150 Ω pull-down that the
//! shadow latch enables (both pull-downs together are the parallel value). MAME
//! and Geolith use the same resistor values and the same model (consensus):
//! output = sum of the conductances of the set bits divided by the sum of all five
//! conductances plus the enabled pull-downs, then scaled so that the unshadowed
//! full-scale value is 255. From these resistors, the full-scale output relative to
//! the plain full scale is:
//!
//! ```text
//! Dark   Shadow   Full-scale output relative to the plain value
//! 0      0        1.0000
//! 1      0        0.9857
//! 0      1        0.5571
//! 1      1        0.5526
//! ```
//!
//! These four ratios are derived arithmetic from the five resistors and the two
//! pull-downs and a fixture can check them (§9.9). The **board** differences are
//! after the ladder: an MVS sends the ladder output straight to the JAMMA edge as
//! a 0–3.5 V signal, and an AES divides it by 2,200 ÷ (6,800 + 2,200) = 0.244
//! before the video encoder, about 0.86 V full scale (wiki \[38], single-source).
//! No reference models the AES divider: both emulators normalise every board to
//! full scale. The digital contract of §4 is unchanged and the per-board analogue
//! level is a presentation profile, not core state. The byte-write lane rule for
//! palette RAM on cartridges is not settled either: MAME's palette handler takes a
//! word and no byte mask, Geolith uses one routine for CD and cartridge that picks
//! the lane by word-index parity (the divergence §4 records for CD), and the wiki
//! describes a byte copied to both lanes. The cartridge question is the same as
//! U-0734 and is carried with the DAC chain in U-2476. `ref:
//! MAME@7713cf71:src/mame/snk/neogeo_v.cpp:23-113`, `ref:
//! MAME@7713cf71:src/mame/snk/neogeo.cpp:1719`, `ref:
//! Geolith@b165a0df:src/geo_lspc.c:96-142,282-312,413-428`, `ref:
//! Geolith@b165a0df:src/geo_m68k.c:1135,1235`.
//!
//! ### 9.9 Cartridge fixture expectations
//!
//! Derived expectations in the style of §7, with no board runs implied. Supply the
//! 64 KiB lookup table at the chip interface as in §7.
//!
//! ```text
//! Fixture                      Stimulus                                                                                        Expected result and evidence
//! 20-bit tile, mirrored        SCB1 even word 0, odd word bits 7–4 = 1, so tile 65,536. C image of 4 MiB (32,768 tiles).       Tile 0 shows (mask mirror). All three references agree for a power-of-two image. Derived from §9.3.
//! 20-bit tile, populated       The same tile number with an 8 MiB image whose tile 65,536 differs from tile 0.                 The image's tile 65,536 shows. Derived from §9.3 (consensus).
//! Non-power-of-two image       C image of 3 MiB (24,576 tiles) and tile number 24,576.                                         Transparent (MAME, FBNeo). Geolith would show tile 0. Contract MAME. Derived from §9.3, U-2465.
//! Plane bytes                  Left-half row bytes at offsets $40–$43 equal $01, $00, $00, $00, then $00, $00, $01, $00,       Pixel 0 of the row has pen 1, then pen 2, then pen 4, then pen 8 in the four cases.
//!                              then $00, $01, $00, $00, then $00, $00, $00, $01 in four separate runs.                         Derived from §9.3 (consensus).
//! Half order                   One set bit in a right-half byte (offset $00) and one in a left-half byte (offset $40).          The right-half bit appears at pixel 8, the left-half bit at pixel 0. Derived from §9.3 (consensus).
//! CD arrangement is separate   The same tile in the CD plane arrangement fed to the CD adapter.                                 Same pixels as the cartridge arrangement. Derived from §6 and §9.3.
//! Fix source switch (MVS)      Write $3A001B, then $3A000B, with different tiles in S and SFIX.                                 First S tile, then SFIX tile. The Z80 program ROM switches with it (board spec). Derived from §9.4.
//! Fix source on AES            Write $3A000B on an AES profile.                                                                Cartridge S ROM stays selected. Derived from §9.4 (single-source (MAME)).
//! Fix bank, no markers         S of 512 KiB, type 1, VRAM $7500–$75BF all zero.                                                Every map row uses bank 3. Geolith would use bank 0. Derived from §9.4, U-2466.
//! Fix bank type 2              S of 512 KiB, type 2, word $7501 with bits 11–10 = 3 and the rest 0, tile at column 0, row 2.    That tile uses bank 0. With bits 11–10 = 0 it uses bank 3. Derived from §9.4 (consensus).
//! Fix size mirror              SFIX of 64 KiB and tile 2,048 on the board source.                                              Shows tile 0 (mirror). Derived from §9.4 (single-source (MAME)).
//! DAC full scale               Palette words $7FFF (dark clear) and $FFFF (dark set), each with the shadow latch clear and set.   Output ratios 1.0000, 0.9857, 0.5571, 0.5526 of the plain full scale. Derived from §9.8.
//! ```
//!
//! ### 9.10 Decisions for the implementation cuts
//!
//! - I-NG-SHARE1 (#872): the board-supplied grid and the three adapters of
//!   §9.2. The CD adapter keeps the 15-bit mask and the 1, 0, 3, 2 arrangement and
//!   the NGCD baselines stay identical. Done: `BoardGrid`, `Fetch` and
//!   `PaletteRam`, with fixtures in `board_tests.rs` written in raw ticks.
//! - I-NG-LSPC2 (#877): the cartridge sprite adapter (§9.3), the S and SFIX
//!   adapter with the three bank types (§9.4) and fixtures of §9.9. Banking
//!   parameters come from the recipe, never from the chip. Done in
//!   `top_neogeo::fetch`, with the fixtures of §9.9 written from this section
//!   and one comparison against the pinned oracle manifest of the synthetic
//!   cartridge (`crates/top-content/tests/neogeo_oracle.rs`).
//! - ADR (M-NG): the MVS and AES time grids (§9.1), how the divergences of §9.3 and
//!   §9.4 are shown in accuracy claims, and whether the DAC profile of §9.8 is an
//!   integrity-relevant setting.
//!
//! # Known unknowns
//!
//! - [U-0731] — Undefined VRAM offsets and video-port read lanes
//! - [U-0730] — CPU VRAM access slots on CD
//! - [U-0733] — CD sprite range, zero filler and undocumented heights
//! - [U-0732] — CD sprite list and fix fetch deadlines
//! - [U-0735] — CD raster counter, `VBlank` and animation phase
//! - [U-0734] — CD palette byte lanes and output arbitration
//! - [U-0739] — CD PAL flag, aperture and timer gating
//! - [U-0736] — Raster timer terminal count and reload races
//! - [U-0737] — CD graphics ownership during CPU and DMA upload
//! - [U-0738] — CD video gate blanking and buffer recovery
//! - U-2465 — Cartridge C ROM sizes that are not a power of two: tile numbers above the populated count, and sockets with unpopulated address lines (§9.3)
//! - U-2466 — Banked fix: initial bank, latch timing, which VRAM state a mid-frame write acts on, and rows covered by a switch (§9.4)
//! - U-2467 — Serializer placement per board and cartridge, and any observable difference between PRO-CT0, NEO-ZMC2 and NEO-CMC (§9.5)
//! - U-2468 — Behavioural differences of the first-generation LSPC-A0 chipset (§9.6)
//! - U-2469 — LSPC2 PAL mode: `REG_TIMERSTOP` 48-line die-traced window vs wiki 32-line prose, exact PAL `VSYNC` edge phase, and real-hardware confirmation of PAL `VBlank` IRQ / `MODE` bit 6 reload phase (§9.7)
//! - U-2476 — Board RGB DAC chain, the AES output divider and palette byte-write lanes on cartridges (§9.8)
//! - U-2478 — AES crystal value and clock phase relations, shared with the OPNB header (§9.1)
//! - U-2479 — Power-on and timing of the board and cartridge fix-source switch (§9.4)
//!
//! # References
//!
//! 1. Pipeline,
//!    [Pipeline](https://wiki.neogeodev.org/index.php/Graphics_pipeline)
//!
//! 2. GRC, [GRC](https://wiki.neogeodev.org/index.php/NEO-GRC)
//!
//! 3. OFC, [OFC](https://wiki.neogeodev.org/index.php/NEO-OFC)
//!
//! 4. GRZ, [GRZ](https://wiki.neogeodev.org/index.php?title=NEO-GRZ&oldid=9372)
//!
//! 5. ZMC2, [ZMC2](https://wiki.neogeodev.org/index.php/NEO-ZMC2)
//!
//! 6. Geolith,
//!    [Geolith](https://github.com/libretro/geolith-libretro/tree/b165a0dfbfcb3b048f6da3f61cbeab2cc57f9a43)
//!
//! 7. `NeoCD`,
//!    [NeoCD](https://github.com/libretro/neocd_libretro/tree/b1e04c738cb48a1dae0574b8877f6a116d270ca1)
//!
//! 8. MAME,
//!    [MAME](https://github.com/mamedev/mame/tree/7713cf7196a5f412c206117ce2c0d01320e5379f)
//!
//! 9. `FBNeo`,
//!    [FBNeo](https://github.com/finalburnneo/FBNeo/tree/c6e0c6995e71524e90757740645c857257cefd44)
//!
//! 10. SNK, [SNK](https://www.neogeodev.org/NG.pdf)
//!
//! 11. VRAM, [VRAM](https://wiki.neogeodev.org/index.php/VRAM)
//!
//! 12. Rendering,
//!     [Rendering](https://wiki.neogeodev.org/index.php?title=Rendering_logic&oldid=9273)
//!
//! 13. Registers,
//!     [Registers](https://wiki.neogeodev.org/index.php/Memory_mapped_registers)
//!
//! 14. Sprites,
//!     [Sprites](https://wiki.neogeodev.org/index.php?title=Sprites&oldid=8486)
//!
//! 15. Shrinking,
//!     [Shrinking](https://wiki.neogeodev.org/index.php?title=Sprite_shrinking&oldid=9276)
//!
//! 16. L0, [L0](https://wiki.neogeodev.org/index.php?title=L0_ROM&oldid=9277)
//!
//! 17. Animation,
//!     [Animation](https://wiki.neogeodev.org/index.php/Auto_animation)
//!
//! 18. Fix, [Fix](https://wiki.neogeodev.org/index.php/Fix_layer)
//!
//! 19. Fix format, [Fix
//!     format](https://wiki.neogeodev.org/index.php?title=Fix_graphics_format&oldid=5713)
//!
//! 20. DRAM, [DRAM](https://wiki.neogeodev.org/index.php?title=DRAM&oldid=4931)
//!
//! 21. Palettes,
//!     [Palettes](https://wiki.neogeodev.org/index.php?title=Palettes&oldid=6365)
//!
//! 22. Display timing, [Display
//!     timing](https://wiki.neogeodev.org/index.php/Display_timing)
//!
//! 23. Colors,
//!     [Colors](https://wiki.neogeodev.org/index.php?title=Colors&oldid=6144)
//!
//! 24. Frame size, [Frame
//!     size](https://wiki.neogeodev.org/index.php?title=Frame_size&oldid=5568)
//!
//! 25. Clock, [Clock](https://wiki.neogeodev.org/index.php/Clock)
//!
//! 26. Video PLL, [Video
//!     PLL](https://wiki.neogeodev.org/index.php?title=Video_PLL&oldid=5281)
//!
//! 27. Framerate,
//!     [Framerate](https://wiki.neogeodev.org/index.php?title=Framerate&oldid=5921)
//!
//! 28. Timer, [Timer](https://wiki.neogeodev.org/index.php/Timer_interrupt)
//!
//! 29. Sprite format, [Sprite
//!     format](https://wiki.neogeodev.org/index.php?title=Sprite_graphics_format&oldid=9316)
//!
//! 30. Toshiba,
//!     [Toshiba](https://www.alldatasheet.com/datasheet-pdf/pdf/115078/TOSHIBA/TC531001.html)
//!
//! 31. P bus,
//!     [P bus](https://wiki.neogeodev.org/index.php?title=P_bus&oldid=6048)
//!
//! 32. Fix bankswitching,
//!     [Fix bankswitching](https://wiki.neogeodev.org/index.php?title=Fix_bankswitching&oldid=9247)
//!
//! 33. NEO-ZMC2,
//!     [NEO-ZMC2](https://wiki.neogeodev.org/index.php?title=NEO-ZMC2&oldid=9311)
//!
//! 34. PRO-CT0,
//!     [PRO-CT0](https://wiki.neogeodev.org/index.php?title=PRO-CT0&oldid=9171)
//!
//! 35. NEO-CMC,
//!     [NEO-CMC](https://wiki.neogeodev.org/index.php?title=NEO-CMC&oldid=9366)
//!
//! 36. LSPC2-A2,
//!     [LSPC2-A2](https://wiki.neogeodev.org/index.php?title=LSPC2-A2&oldid=6156)
//!
//! 37. LSPC-A0,
//!     [LSPC-A0](https://wiki.neogeodev.org/index.php?title=LSPC-A0&oldid=6155)
//!
//! 38. Video DAC,
//!     [Video DAC](https://wiki.neogeodev.org/index.php?title=Video_DAC&oldid=6615)
//!
//! 39. Clock (cartridge),
//!     [Clock (cartridge)](https://wiki.neogeodev.org/index.php?title=Clock&oldid=9305)
//!
//! 40. Framerate (cartridge),
//!     [Framerate (cartridge)](https://wiki.neogeodev.org/index.php?title=Framerate&oldid=5921)
//!
//! 41. Display timing (pinned),
//!     [Display timing (pinned)](https://wiki.neogeodev.org/index.php?title=Display_timing&oldid=5920)
//!
//! 42. MVS board types,
//!     [MVS board types](https://wiki.neogeodev.org/index.php?title=MVS_board_types&oldid=9405)
//!
//! 43. NEO-AES board,
//!     [NEO-AES board](https://wiki.neogeodev.org/index.php?title=NEO-AES_board&oldid=6522)
//!
//! 44. SFIX ROM,
//!     [SFIX ROM](https://wiki.neogeodev.org/index.php?title=SFIX_ROM&oldid=9404)
//!
//! 45. NEO-G0, palette RAM /WE generation,
//!     [NEO-G0](https://wiki.neogeodev.org/index.php?title=NEO-G0&oldid=6592)
//!
//! 46. NEO-CDM3-2 board,
//!     [NEO-CDM3-2 board](https://wiki.neogeodev.org/index.php?title=NEO-CDM3-2_board&oldid=5318)
//!
//! 47. NEO-CDM4-1 board,
//!     [NEO-CDM4-1 board](https://wiki.neogeodev.org/index.php?title=NEO-CDM4-1_board&oldid=5319)
//!
//! 48. `NeoGeoFPGA-sim` (die-traced LSPC2-A2 simulation),
//!     [`c08fb1fb`](https://github.com/neogeodev/NeoGeoFPGA-sim/tree/c08fb1fbae8ccbca88277893721c0d68f5043411)
//!     (`Video/videosync.v`, `Video/lspc_regs.v`, `Video/timer.v`, `Video/autoanim.v`,
//!     `Video/lspc2_a2.v`, `System/irq.v`)
//!
//! 49. `NeoGeo_MiSTer` (synchronous rewrite of `NeoGeoFPGA-sim`),
//!     [`ffaab14c`](https://github.com/MiSTer-devel/NeoGeo_MiSTer/tree/ffaab14c)
//!     (`rtl/video/videosync.v`, `rtl/video/lspc_regs.v`, `rtl/video/lspc_timer.v`)
//!
//! [U-0731]: archived source
//! [U-0730]: archived source
//! [U-0733]: archived source
//! [U-0732]: archived source
//! [U-0735]: archived source
//! [U-0734]: archived source
//! [U-0739]: archived source
//! [U-0736]: archived source
//! [U-0737]: archived source
//! [U-0738]: archived source
#![no_std]
#![forbid(unsafe_code)]

mod fetch;
mod grid;
mod inspect;
mod palette;
mod raster;
mod render;

#[cfg(test)]
mod board_tests;
#[cfg(test)]
mod tests;

pub use fetch::{Fetch, FixSample, SpriteSample};
pub use grid::BoardGrid;
pub use inspect::{CellSamples, FixHit, HitTest, RenderSlot, SpriteHit};
pub use palette::{Lanes, PaletteRam};
use raster::Raster;
pub use raster::{
    Beam, DOTS, Events, FIELD_CUT_LINE, FIRST_VISIBLE_DOT, FIRST_VISIBLE_LINE, LINE_SAMPLE, LINES,
    NTSC_V_START, PAL_FIELD_CUT_LINE, PAL_FIRST_VISIBLE_LINE, PAL_LINES, PAL_TIMER_STOP_END_LINE,
    PAL_TIMER_STOP_START_LINE, PAL_V_START, PAL_VSYNC_END_LINE, PAL_VSYNC_START_LINE, V_ADVANCE,
};

/// Latches a debugger may read without strobing a port.
///
/// The mode port's read value is [`Controls::mode_read`]. The animation
/// divider, the substitution disable and the shadow latch are not that read:
/// they are the state the picture is built from (LSPC §§2.5 and 4).
#[allow(clippy::struct_excessive_bools)] // Each latch is an independent wire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Controls {
    /// The board shadow latch. Set means the darker output.
    pub shadow: bool,
    /// The palette bank selected for output. `false` is bank 0.
    pub palette_bank: bool,
    pub video_enabled: bool,
    pub sprites_disabled: bool,
    pub fix_disabled: bool,
    /// Animation counter, 0 to 7. This is what a mode-port read returns in bits 2–0.
    pub animation: u8,
    /// Countdown until the next animation step. Zero means the next field tick increments.
    pub animation_divider: u8,
    /// Programmed reload of the divider (mode bits 15–8).
    pub animation_speed: u8,
    /// Mode bit 3: tile-number substitution is off.
    pub substitution_disabled: bool,
    /// The value a read of the mode port would return at `at`.
    pub mode_read: u16,
    pub beam: Beam,
}
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, file, pod_struct};
#[cfg(test)]
use top_time::NgcdTimebase as Grid;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 224;
pub const PAL_HEIGHT: usize = 256;
pub const SPRITE_BYTES: usize = 0x40_0000;
pub const FIX_BYTES: usize = 0x2_0000;
pub const ZOOM_BYTES: usize = 0x1_0000;
pub const PALETTE_BANK_BYTES: usize = 0x2000;
pub const PATH: [u8; 4] = *b"LSPC";
const VRAM_BYTES: usize = 0x8800 * 2;
const PIXEL_BYTES: usize = 4;
const INDEX_MASK: u16 = 0x0fff;
/// Byte offset of each pixel pair of a fix tile row in the CD fix store.
const FIX_PAIRS: [usize; 4] = [0x10, 0x18, 0, 8];
const BANK: u16 = 0x1000;
const SHADOW: u16 = 0x2000;
const ACTIVE: u16 = 0x4000;

/// Borrowed graphics inputs. CD RAM stores bytes in CPU/upload order.
///
/// This is the Neo Geo CD fetch adapter (spec section 9.2). It keeps the CD
/// choices inside itself: the 15-bit sprite tile number, the CD plane order
/// and the fixed 128 KiB fix store addressed through 12 tile bits.
pub struct Graphics<'a> {
    pub sprites: &'a [u8; SPRITE_BYTES],
    pub fix: &'a [u8; FIX_BYTES],
    pub zoom: &'a [u8; ZOOM_BYTES],
}

impl Fetch for Graphics<'_> {
    fn sprite_sample(&self, tile: u32, row: usize, col: usize) -> Option<SpriteSample> {
        // CD has 15 tile-address bits and stores planes in upload order.
        let base = (tile & 0x7fff) as usize * 128;
        Some(SpriteSample::read(
            self.sprites,
            base,
            row,
            col,
            [1, 0, 3, 2],
        ))
    }

    fn fix_sample(&self, tile: u16, _bank: u8, row: usize, col: usize) -> Option<FixSample> {
        let base = usize::from(tile & 0x0fff) * 32;
        let byte = base + FIX_PAIRS[col / 2 % 4] + row;
        Some(FixSample::read(self.fix, base, byte, col))
    }

    fn lookup(&self, table: usize, row: usize) -> u8 {
        self.zoom[table * 256 + row]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pixel {
    pub bank: bool,
    pub index: u16,
    pub word: u16,
    pub shadow: bool,
}

impl Pixel {
    #[must_use]
    pub const fn rgb5(self) -> [u8; 3] {
        let [hi, lo] = self.word.to_be_bytes();
        [
            ((hi & 15) << 1) | ((hi >> 6) & 1),
            ((lo >> 4) << 1) | ((hi >> 5) & 1),
            ((lo & 15) << 1) | ((hi >> 4) & 1),
        ]
    }

    #[must_use]
    pub const fn dark(self) -> bool {
        self.word & 0x8000 != 0
    }
}

/// Digital result at a beam position. Horizontal reference includes a
/// palette sample. Sync and vertical blank force blank DAC input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Signal {
    Active(Option<Pixel>),
    HorizontalReference(Pixel),
    Blank,
}

/// Borrowed row-major digital aperture. A pixel with no output history is blank.
#[derive(Clone, Copy)]
pub struct Surface<'a> {
    bytes: &'a [u8],
    height: usize,
}

impl Surface<'_> {
    /// Active aperture width in pixels (320 on both NTSC and PAL).
    #[must_use]
    pub const fn width(self) -> usize {
        WIDTH
    }

    /// Active aperture height in pixels (224 NTSC, 256 PAL).
    #[must_use]
    pub const fn height(self) -> usize {
        self.height
    }

    #[must_use]
    pub fn pixel(self, x: usize, y: usize) -> Option<Pixel> {
        (x < WIDTH && y < self.height)
            .then(|| decode_pixel(&self.bytes[(y * WIDTH + x) * PIXEL_BYTES..]))
            .flatten()
    }

    pub fn pixels(&self) -> impl ExactSizeIterator<Item = Option<Pixel>> + '_ {
        self.bytes.chunks_exact(PIXEL_BYTES).map(decode_pixel)
    }

    #[must_use]
    pub fn digest(self) -> u64 {
        top_state::xxh64(0, self.bytes)
    }
}

fn decode_pixel(bytes: &[u8]) -> Option<Pixel> {
    let tag = read_word(bytes, 0);
    (tag & ACTIVE != 0).then(|| Pixel {
        bank: tag & BANK != 0,
        index: tag & INDEX_MASK,
        word: read_word(bytes, 2),
        shadow: tag & SHADOW != 0,
    })
}

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independently wired latches.
pub struct Scalars {
    raster: Raster,
    address: u16,
    modulo: u16,
    last_address: Option<u64>,
    last_write: Option<u64>,
    bank: bool,
    shadow: bool,
    video_enabled: bool,
    sprite_disabled: bool,
    fix_disabled: bool,
    selected: bool,
    timer_stop: bool,
}

pod_struct!(Scalars {
    1 => raster: Raster, 2 => address: u16, 3 => modulo: u16, 4 => last_address: Option<u64>,
    5 => last_write: Option<u64>, 6 => bank: bool, 7 => shadow: bool,
    8 => video_enabled: bool, 9 => sprite_disabled: bool, 10 => fix_disabled: bool,
    11 => selected: bool, 12 => timer_stop: bool,
});

/// `LSPC` v1, before `REG_TIMERSTOP` (`$3C000E` bit 0) was stored.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Matches the v1 wire layout.
pub struct ScalarsV1 {
    raster: Raster,
    address: u16,
    modulo: u16,
    last_address: Option<u64>,
    last_write: Option<u64>,
    bank: bool,
    shadow: bool,
    video_enabled: bool,
    sprite_disabled: bool,
    fix_disabled: bool,
    selected: bool,
}

pod_struct!(ScalarsV1 {
    1 => raster: Raster, 2 => address: u16, 3 => modulo: u16, 4 => last_address: Option<u64>,
    5 => last_write: Option<u64>, 6 => bank: bool, 7 => shadow: bool,
    8 => video_enabled: bool, 9 => sprite_disabled: bool, 10 => fix_disabled: bool,
    11 => selected: bool,
});

const V1_FILE_SCHEMA: file::Schema<ScalarsV1> = file::Schema {
    tag: Lspc::CHUNK,
    version: 1,
    previous: None,
};

fn upgrade_scalars_v1(prior: file::Prior<'_>, out: &mut Scalars) -> Result<(), file::Error> {
    let mut old = ScalarsV1 {
        raster: out.raster,
        address: out.address,
        modulo: out.modulo,
        last_address: out.last_address,
        last_write: out.last_write,
        bank: out.bank,
        shadow: out.shadow,
        video_enabled: out.video_enabled,
        sprite_disabled: out.sprite_disabled,
        fix_disabled: out.fix_disabled,
        selected: out.selected,
    };
    prior.decode(&V1_FILE_SCHEMA, &mut old)?;
    *out = Scalars {
        raster: old.raster,
        address: old.address,
        modulo: old.modulo,
        last_address: old.last_address,
        last_write: old.last_write,
        bank: old.bank,
        shadow: old.shadow,
        video_enabled: old.video_enabled,
        sprite_disabled: old.sprite_disabled,
        fix_disabled: old.fix_disabled,
        selected: old.selected,
        timer_stop: false,
    };
    Ok(())
}

/// File chunk schema for `LSPC` v2 with automatic migration from v1 (`timer_stop = false`).
pub const FILE_SCHEMA: file::Schema<Scalars> = file::Schema {
    tag: Lspc::CHUNK,
    version: Lspc::VERSION,
    previous: Some(upgrade_scalars_v1),
};

impl Scalars {
    const fn timer_deadline_on_grid(&self, grid: BoardGrid) -> bool {
        self.raster.expiry == u64::MAX || self.raster.expiry % grid.dot() == 0
    }

    /// Whether the continuation is consistent with a cut on the Neo Geo CD grid.
    #[must_use]
    pub fn valid_at(self, cut: u64) -> bool {
        self.valid_on(BoardGrid::NGCD, cut)
    }

    /// Whether the continuation is consistent with a cut on a board's grid.
    #[must_use]
    pub fn valid_on(self, grid: BoardGrid, cut: u64) -> bool {
        self.raster.expiry >= cut
            && self.timer_deadline_on_grid(grid)
            && self.last_address.is_none_or(|at| at < cut)
            && self.last_write.is_none_or(|at| at < cut)
    }
}

pub struct Lspc {
    grid: BoardGrid,
    state: Scalars,
    vram: MemBlock,
    palette: PaletteRam,
    prepared: MemBlock,
    picture: MemBlock,
}

impl Default for Lspc {
    fn default() -> Self {
        Self::new()
    }
}

impl Lspc {
    /// The chip on the Neo Geo CD grid.
    #[must_use]
    pub fn new() -> Self {
        Self::with_grid(BoardGrid::NGCD)
    }

    /// The chip on a board's grid. Every tick count the chip takes or returns
    /// is a count of that grid.
    #[must_use]
    pub fn with_grid(grid: BoardGrid) -> Self {
        let block = |key, len| MemBlock::new(MemId { path: PATH, key }, MemClass::Volatile, len);
        Self {
            grid,
            state: reset_scalars(grid, 0),
            vram: block(1, VRAM_BYTES),
            palette: PaletteRam::new(PATH),
            prepared: block(3, 2 * WIDTH * 2),
            picture: block(4, WIDTH * grid.active_height() * PIXEL_BYTES),
        }
    }

    /// The grid this chip was built for.
    #[must_use]
    pub const fn grid(&self) -> BoardGrid {
        self.grid
    }

    /// Reset the controls and discard in-flight prepared lines.
    /// The published picture and VRAM/palette storage survive warm reset.
    ///
    /// # Panics
    /// If the internal line-buffer layout violates its fixed geometry.
    pub fn reset(&mut self, at: u64) {
        self.state = reset_scalars(self.grid, at);
        assert!(self.prepared.fill(0, self.prepared.len(), 0));
    }

    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        self.state
    }

    #[must_use]
    pub fn surface(&self) -> Surface<'_> {
        Surface {
            bytes: self.picture.bytes(),
            height: self.grid.active_height(),
        }
    }

    /// The latches and the beam at `at`, without moving the address, the modulo
    /// or a counter. The same read the viewer takes.
    #[must_use]
    pub fn controls(&self, at: u64) -> Controls {
        let raster = self.state.raster;
        Controls {
            shadow: self.state.shadow,
            palette_bank: self.state.bank,
            video_enabled: self.state.video_enabled,
            sprites_disabled: self.state.sprite_disabled,
            fix_disabled: self.state.fix_disabled,
            animation: raster.animation,
            animation_divider: raster.animation_divider(),
            animation_speed: raster.mode.to_be_bytes()[0],
            substitution_disabled: raster.mode & 8 != 0,
            mode_read: self.grid.specialized(|grid| raster.mode_read(grid, at)),
            beam: Beam::on(self.grid, at),
        }
    }

    /// Combines the independent sync/blank flags with the digital output.
    /// The aperture is line-sampled, so active positions refer to the
    /// retained picture. The horizontal reference uses the current palette.
    #[must_use]
    pub fn signal(&self, at: u64) -> (Beam, Signal) {
        let beam = Beam::on(self.grid, at);
        let x = beam.h.checked_sub(FIRST_VISIBLE_DOT);
        let y = beam.line.checked_sub(self.grid.first_visible_line());
        let signal = if beam.vblank || beam.vsync || beam.hsync {
            Signal::Blank
        } else if let (Some(x), Some(y)) = (x, y)
            && x < WIDTH
            && y < self.grid.active_height()
        {
            Signal::Active(self.surface().pixel(x, y))
        } else {
            Signal::HorizontalReference(Pixel {
                bank: self.state.bank,
                index: 0,
                word: self.palette.word(self.bank_offset()),
                shadow: self.state.shadow,
            })
        };
        (beam, signal)
    }

    pub fn set_shadow(&mut self, shadow: bool) {
        self.state.shadow = shadow;
    }

    pub fn select_bank(&mut self, bank: bool) {
        self.state.bank = bank;
    }

    #[must_use]
    pub const fn bank(&self) -> bool {
        self.state.bank
    }

    /// Latched `REG_TIMERSTOP` (`$3C000E` bit 0). Stored on both standards; acts only in PAL.
    #[must_use]
    pub const fn timer_stop(&self) -> bool {
        self.state.timer_stop
    }

    pub fn enable_video(&mut self, enabled: bool) {
        self.state.video_enabled = enabled;
    }

    pub fn disable_sprites(&mut self, disabled: bool) {
        self.state.sprite_disabled = disabled;
    }

    pub fn disable_fix(&mut self, disabled: bool) {
        self.state.fix_disabled = disabled;
    }

    #[must_use]
    pub fn palette_bytes(&self) -> &[u8] {
        self.palette.bytes()
    }

    /// Physical word selected for the next data-port strobe. An address
    /// beyond fast VRAM still advances the register but stores nothing.
    #[must_use]
    pub fn vram_write_address(&self) -> Option<u16> {
        let address = self.state.address;
        (usize::from(address) < VRAM_BYTES / 2).then_some(address)
    }

    /// The chip's VRAM as big-endian words, for a debugger viewer. A peek: it
    /// never moves the address register or the read-ahead.
    #[must_use]
    pub fn vram_bytes(&self) -> &[u8] {
        self.vram.bytes()
    }

    /// Replace the selected lanes of one word through the selected CPU
    /// aperture. The aperture offset mirrors every 8 KiB and a byte offset
    /// inside a word addresses that word. The chip never chooses the lanes: a
    /// byte write picks them in the board that calls this (both on the Neo Geo
    /// CD, which replicates the byte), and `value` carries the data of each lane
    /// that is replaced.
    pub fn palette_write(&mut self, aperture_offset: usize, value: u16, lanes: Lanes) {
        self.palette.write(
            self.bank_offset() + (aperture_offset & (PALETTE_BANK_BYTES - 2)),
            value,
            lanes,
        );
    }

    /// Full-word write through the selected CPU aperture.
    pub fn palette_word_write(&mut self, aperture_offset: usize, value: u16) {
        self.palette_write(aperture_offset, value, Lanes::BOTH);
    }

    /// Full-word write to a bank-qualified byte offset latched by the board DMA.
    pub fn palette_dma_write(&mut self, bank_offset: usize, value: u16) {
        self.palette.write(bank_offset, value, Lanes::BOTH);
    }

    const fn bank_offset(&self) -> usize {
        (self.state.bank as usize) * PALETTE_BANK_BYTES
    }

    #[must_use]
    pub fn port_read(&self, port: usize, at: u64) -> u16 {
        match port & 6 {
            4 => self.state.modulo,
            6 => {
                let raster = self.state.raster;
                self.grid.specialized(|grid| raster.mode_read(grid, at))
            }
            _ => self.vram_word(usize::from(self.state.address)),
        }
    }

    /// Reports whether a word-equivalent strobe needs the immediate VRAM
    /// hypothesis. Ignored byte lanes should be filtered by the board.
    #[must_use]
    pub fn needs_immediate_vram(&self, port: usize, write: bool, value: u16, at: u64) -> bool {
        let within = |last: Option<u64>, cycles: u64| {
            last.is_some_and(|last| at.saturating_sub(last) < cycles * 2 * self.grid.master())
        };
        match (write, port) {
            (false, 0 | 2 | 8 | 10) => within(self.state.last_address, 16),
            (true, 0) => {
                let crossing = (value ^ self.state.address) & 0x8000 != 0;
                within(self.state.last_write, if crossing { 16 } else { 12 })
            }
            (true, 2) => within(self.state.last_write, 12),
            _ => false,
        }
    }

    /// Applies a word-equivalent strobe and returns the board IRQ clear mask.
    ///
    /// # Panics
    /// If the internal VRAM layout violates its fixed geometry.
    pub fn port_write(&mut self, port: usize, value: u16, at: u64) -> u16 {
        match port {
            0 => {
                self.state.address = value;
                self.state.last_address = Some(at);
            }
            2 => {
                let addr = self.state.address;
                if usize::from(addr) < VRAM_BYTES / 2 {
                    assert!(self.vram.set16w(usize::from(addr), value));
                }
                self.state.address =
                    (addr & 0x8000) | (addr.wrapping_add(self.state.modulo) & 0x7fff);
                if self.state.address != addr {
                    self.state.last_address = Some(at);
                }
                self.state.last_write = Some(at);
            }
            4 => self.state.modulo = value,
            6 => {
                self.state
                    .raster
                    .mode_write_with_stop(self.grid, at, value, self.state.timer_stop);
            }
            8 => self.state.raster.timer_high(value),
            10 => {
                self.state
                    .raster
                    .timer_low_with_stop(self.grid, at, value, self.state.timer_stop);
            }
            12 => return value,
            14 => {
                let next = value & 1 != 0;
                let prev = self.state.timer_stop;
                self.state.timer_stop = next;
                self.state
                    .raster
                    .timer_stop_changed(self.grid, at, prev, next);
            }
            _ => {}
        }
        0
    }

    #[must_use]
    pub const fn timer_deadline(&self) -> u64 {
        self.state.raster.expiry
    }

    #[must_use]
    pub fn next(&self, from: u64) -> u64 {
        let (raster, video_enabled) = (self.state.raster, self.state.video_enabled);
        self.grid
            .specialized(|grid| raster.next(grid, from, video_enabled))
    }

    pub fn service<F: Fetch + ?Sized>(&mut self, at: u64, fetch: &F) -> Events {
        self.service_with_scopes(at, fetch, || (), || ())
    }

    /// Bracket raster events and scanline production at their due edges.
    pub fn service_with_scopes<F: Fetch + ?Sized, T, R>(
        &mut self,
        at: u64,
        fetch: &F,
        timing_scope: impl FnOnce() -> T,
        render_scope: impl FnOnce() -> R,
    ) -> Events {
        let grid = self.grid;
        let timer_stop = self.state.timer_stop;
        let raster = &mut self.state.raster;
        let events =
            grid.specialized(|grid| raster.service_with_stop(grid, at, timer_stop, timing_scope));
        let render_line = if self.state.video_enabled {
            grid.specialized(|grid| {
                (at % grid.line() == grid.line_sample()).then(|| raster::line(grid, at))
            })
        } else {
            None
        };
        if let Some(line) = render_line {
            let _scope = render_scope();
            grid.specialized(|grid| self.render_slot(grid, line, fetch));
        }
        events
    }

    fn vram_word(&self, index: usize) -> u16 {
        if index < VRAM_BYTES / 2 {
            read_word(self.vram.bytes(), index * 2)
        } else {
            0xffff
        }
    }
}

fn reset_scalars(grid: BoardGrid, at: u64) -> Scalars {
    Scalars {
        raster: Raster::new(grid, at),
        address: 0,
        modulo: 0,
        last_address: None,
        last_write: None,
        bank: false,
        shadow: false,
        video_enabled: false,
        sprite_disabled: false,
        fix_disabled: false,
        selected: false,
        timer_stop: false,
    }
}

fn read_word(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

impl Stateful for Lspc {
    type Scalars = Scalars;
    type Config = BoardGrid;
    const CHUNK: [u8; 4] = *b"LSPC";
    const VERSION: u16 = 2;

    fn config(&self) -> &BoardGrid {
        &self.grid
    }
    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Scalars) {
        self.state = *src;
    }
    fn validate(s: &Scalars, grid: &BoardGrid) -> Result<(), StateError> {
        if s.timer_deadline_on_grid(*grid) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for block in [
            &self.vram,
            self.palette.block(),
            &self.prepared,
            &self.picture,
        ] {
            f(block);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for block in [
            &mut self.vram,
            self.palette.block_mut(),
            &mut self.prepared,
            &mut self.picture,
        ] {
            f(block);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _: &Scalars,
        _: top_time::Time,
    ) -> Result<(), StateError> {
        let valid = match id.key {
            3 => wire.chunks_exact(2).all(|word| {
                let index = read_word(word, 0);
                index == 0 || index < (BANK << 1) && index & 15 != 0
            }),
            4 => wire.chunks_exact(PIXEL_BYTES).all(|pixel| {
                let tag = read_word(pixel, 0);
                tag & 0xc000 == ACTIVE || pixel == [0; PIXEL_BYTES]
            }),
            _ => true,
        };
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
