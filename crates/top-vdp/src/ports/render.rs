// SPDX-License-Identifier: MPL-2.0
//! Stable-width Mode 5 fetch pipeline: planes and the window, sprites,
//! shadow/highlight, video DAC levels, blanking and display-disabled
//! behaviour. Slot numbers start at the H fetch. Crate-level behaviour
//! notes, the claim index and references are in
//! `crates/top-vdp/src/lib.rs`.
//!
//! ### Rendering
//!
//! Mode 5 draws two scrolling planes, a window that replaces plane A in a rectangle, a sprite layer, and a backdrop. The DAC sees one colour index per pixel, then applies shadow/highlight, then blanking.
//!
//! #### Planes and the window
//!
//! A nametable entry is one word:
//!
//! ```
//! bit 15     priority
//! bits 14–13 palette
//! bit 12     vertical flip
//! bit 11     horizontal flip
//! bits 10–0  tile index
//! ```
//!
//! A tile is 8×8 pixels, 32 bytes, in four rows of 4 bytes. In Mode 5 each byte is two pixels, high nibble on the left. The colour is the 4-bit nibble. Palette and priority come from the nametable word, not from the tile. Vertical flip exchanges rows; horizontal flip exchanges pixels inside the row. In interlace mode 2 a cell is 8×16 pixels and the tile index addresses that taller cell; the line inside the cell uses the extra vertical bit.
//!
//! Horizontal scroll is a pair of 10-bit words per selected line: plane A, then plane B, at the `$0D` base, two words apart. The line index is masked as in register `$0B`. The value is the number of pixels the plane is shifted; the low 4 bits select the pixel inside the first tile, and the rest select the column. The leftmost partial column is why the schedule fetches a column at index −1.
//!
//! Vertical scroll is 10 bits in VSRAM, plane A in even words and plane B in odd words, read as a pair. Whole-plane mode uses words 0 and 1 for the entire frame. Per-column mode uses pair `n` for the 16-pixel column `n` (up to 16 pairs in H32, 20 in H40). The column-−1 partial cell does **not** use pair `n` for a later column.
//!
//! H40, the partial column. `BlastEm` splits by board. On MD2 VA4 and later (its VSRAM population larger than the minimum) the partial column uses VSRAM pair 0, the same value as column 0. On earlier boards the comment says the value varies by console: a stable AND of the two latched words, always zero, or an unstable AND, and the code implements the AND for now. ares always ANDs the last two words of the 40-word VSRAM (words 38 and 39) and cites Wing of Wor / Gynoug. That unconditional AND is the wrong default for a late board. Implement the late-board rule: the partial column uses column 0's VSRAM pair. The early-board AND / zero / unstable-AND split is `unknown` and per die (`U-0003` / `U-0012`, and new unknowns). Exodus's fork of this AND differs from `08f388f` by a comment and by spacing around a constant; the operation is the same, so the fork is not a behaviour change.
//!
//! H32. ares uses 0. `BlastEm` uses 0 and comments that this is supposed to be true and that the H40 tests were not repeated in H32. `single-source` until that H32 test. Implement 0.
//!
//! VSRAM population is 40 words (80 bytes) on the boards the manual describes: 20 columns × 2 planes in H40. Whether any revision has a different population is `U-0012`. A read of an unpopulated word returns whatever that RAM does; do not define it as zero. `unknown`, same entry.
//!
//! The window uses the same pixel format and its own nametable, selected per two-cell column by the test under `$11`/`$12`.
//!
//! **Window nametable layout.** A window row is 64 entries (128 bytes) in H40 and 32 entries (64 bytes) in H32, whatever `$10` says. There are 32 rows. The entry for cell column `x` (0–39 or 0–31) and cell row `y` is at `base + 2·(y·64 + x)` (H40) or `base + 2·(y·32 + x)` (H32), with `y` = internal V bits 7–3. In interlace mode 2 that row index still comes from the counter, so a window row is one 8 × 16 cell. The window is never scrolled. Neither `$0D`/`$0B` horizontal scroll nor VSRAM moves it, and it starts at cell 0 at display X = 0. Plane B is unaffected and keeps scrolling under it. Confidence: `hw-measured` by die analysis (Nuked-MD gate equations for the address; simulated pixel output with a row-coded window nametable: row 1 column 0 showed entry 64 in H40 and entry 32 in H32, and a plane-A fine scroll of 3 did not move the window). `consensus` with `BlastEm` (64/32-word line offset, no scroll term), ares (`hmask` 63/31, `hscroll` and `vscroll` 0) and Genesis Plus GX (`ntwb | (line >> 3) << (6 + H40)`).
//!
//! **Window edge with a left window and fine-scrolled plane A.** When the window is on the left (RIGT = 0, 0 < WHP < width) and plane A's fine horizontal scroll `f = hscroll mod 16` is not 0, the first `f` pixels after the window boundary are not plane A's true pixels. They repeat the same `f` pixel positions of the **next** two-cell column, the first full plane-A column after the window. If the boundary is display X `B = 16·WHP`, the plane pixel that should appear at X = `B + i` (for `0 ≤ i < f`) is plane pixel `B + i − hscroll`; the hardware shows plane pixel `B + i − hscroll + 16`. From X = `B + f` onward plane A is correct. A right-side window (RIGT = 1) has no such artefact: plane A is correct up to the boundary and is cut there. Confidence: `hw-measured` by die analysis (Nuked-MD sim: WHP = 5, plane-A scroll 3, a plane pattern that encodes the plane X in each pixel; X = 80–82 showed plane pixels 93–95 instead of 77–79, and X = 83 onward was correct; same in H32). `consensus` with ares (`Layer`: "repeats next column" when the previous column was windowed and fine scroll is non-zero) and Genesis Plus GX ("window bug": the partial column takes `nt[index]` instead of `nt[index − 1]` when plane A starts after the window). The earlier text called this the "first window cell" and rated it `single-source`; both were wrong.
//!
//! Plane priority at a pixel, after transparency (nibble 0 is absent):
//!
//! 1. Sprite, priority 1, nibble ≠ 0
//! 2. Plane A or window, priority 1, nibble ≠ 0
//! 3. Plane B, priority 1, nibble ≠ 0
//! 4. Sprite, priority 0, nibble ≠ 0
//! 5. Plane A or window, priority 0, nibble ≠ 0
//! 6. Plane B, priority 0, nibble ≠ 0
//! 7. Backdrop
//!
//! A plane cell's priority bit is remembered for a transparent pixel as well. Shadow/highlight reads that bit. The pixel is still transparent for the list above.
//!
//! #### Sprites
//!
//! 80 sprites in H40, 64 in H32. Each is 8 bytes (4 words) at the `$05` base:
//!
//! | word | bits |
//! |---|---|
//! | 0 | bits 9–0: Y. In interlace mode 2, Y is 10 bits. |
//! | 1 | bits 11–10: width in tiles minus 1 (0–3 → 1–4). bits 9–8: height in tiles minus 1. bits 6–0: link. |
//! | 2 | same packing as a nametable word (priority, palette, flips, tile). |
//! | 3 | bits 8–0: X. |
//!
//! Y and X are stored with a bias of 128: a sprite with Y = 128 starts on the first active line, a sprite with X = 128 starts on the first active pixel. Interlace mode 2 doubles the height in pixels (each tile row is 16 pixels) and uses the extra Y bit.
//!
//! **Interlace mode 2 Y.** Y is compared as a 10-bit number against the doubled line, and the bias is 256: the sprite's first row is doubled line `Y − 256`. Doubled line `d` is shown on field line `d >> 1` of the field whose odd flag equals `d & 1`. A sprite with Y = 256 starts on doubled line 0, one with Y = 257 starts on doubled line 1, and a sprite with Y = 128 is 128 doubled lines above the top of the screen, not on line 0. Cells are 8 × 16, so a tile index addresses 64 bytes and a sprite of height `h` covers `16·h` doubled lines. Confidence: `hw-measured` by die analysis (Nuked-MD sim, interlace mode 2, both fields decoded: Y = 296 drew on field line 20 in both fields, Y = 257 drew on lines 0–7 of one field and 1–8 of the other, Y = 128 did not appear). `consensus` with Genesis Plus GX (`parse_satb_m5_im2` compares 10-bit Y against `((line + 0x81) << 1) + odd`) and ares (`Sprite`, `y = (129 + vcounter) << 1 | field` against `y & 1023`).
//!
//! **Tile order inside a sprite.** Tiles are column-major. The tile at column `x` (0 … width−1, left to right) and row `y` (0 … height−1, top to bottom) of an unflipped sprite is `tile + x·height + y`. Horizontal flip mirrors the whole sprite: column `x` on screen shows stored column `width−1−x`, and each tile's pixels are mirrored. Vertical flip mirrors the whole sprite: row `y` on screen shows stored row `height−1−y`, and each tile's rows are mirrored. Both flips do both. An unflipped sprite's tiles are fetched left to right; the fetch order under horizontal flip was not traced, only the picture. Confidence: `hw-measured` by die analysis (Nuked-MD sim: a 4 × 3 sprite with a different colour per tile and corner markers per tile, drawn unflipped, H, V and HV; and the VRAM-bus trace, where a 4 × 4 sprite on its row 16 fetched tiles +2, +6, +10, +14). The column-major rule matches every core and the manual's sprite diagram (`consensus`). The flip rows Tiido reported for a Y changed after phase 1 (see phase 2) are a different case and stay `single-source`.
//!
//! The link is an index of the next sprite to test. Link 0 ends the scan. A link at or past the population (64 or 80) ends the scan. The hardware walks at most 64 (H32) or 80 (H40) links per line, so a cycle in the list does not hang the VDP; it can select the same sprite more than once, which does not change the picture unless the debug register is involved.
//!
//! Four phases, Kabuto (`hw-measured`):
//!
//! 1. **Two lines before the line is shown.** Walk the linked list using the cached Y and size. Keep the first 20 (H40) or 16 (H32) sprites whose Y range covers the line. The rate is two sprites per slot, which is one sprite per pixel: Kabuto's "VDP cycle" in this paragraph is the two-pixel cycle, not a pixel and not a 68000 clock. The previous draft swapped that rate with the window length (two sprites per pixel for 40 pixels). The window is 40 slots on H40, which tests 80 sprites, the walk limit. It starts 6 slots after the first sprite-pattern fetch of the `s×23` burst and does not scan the external slot between `s×23` and `s×11`. A sprite-table write in that slot does not affect the first 34 sprites and does affect the 46 after them, which is 17 scan slots (34 sprites) already done when the hole arrives. The other 12 slots of the 40 are after that burst. ares also checks two sprites per call and calls it 40 times on an H40 line with the display on, but it starts on the fifth sprite-pattern slot (4 slots after the first fetch, not 6) and has scanned 38 sprites by the hole. **Divergence** on the start and on the 34-versus-38 split. Implement Kabuto's 6-slot start and the 34/46 split. The sprite ROM's rewrite-during-that-slot result is the test. H32 walks at most 64 sprites, so 32 slots at the same rate; Kabuto puts the 64 in parentheses next to the 80 and states the 40-cycle figure for the H40 walk. ares calls the scan 32 times on an H32 line with the display on. No sprites are checked while the display is disabled (Kabuto, and ares returns immediately). The result is a 20-deep (or 16-deep) shift register of sprite indices. The cache is write-through: a VRAM write whose address matches the sprite table updates the cached Y or size/link word. Moving register `$05` does not rebuild the cache. The cache compare includes A16 even in 64 KiB mode. A 68000 or bus-DMA word written to VRAM reaches the cache as the word that was on the port, and address bit 0 takes no part: the high data byte updates the high half (Y bits 9–8, or size) and the low data byte the low half (Y bits 7–0, or link). This holds in 64 KiB mode as well as in 128 KiB mode. VRAM itself does swap the two bytes when the address is odd in 64 KiB mode, so after an odd-address write into Y or size/link the cache and VRAM hold opposite byte orders. Confidence: die analysis, by static trace of the `Nuked-MD` netlist (*Nuked-MD static*), not simulated and not run on a console. **Divergence:** `BlastEm`, ares and Genesis Plus GX all update the cache with the swapped bytes, that is, with what VRAM holds. The die-derived model wins by the rule in `docs/process/CLEAN-ROOM.md`. Kabuto left this case as a TODO; the console check is U-0109. Fill and copy steps keep the per-byte rule (the cache follows the VRAM byte written), which is what the three cores do; the netlist trace of those two paths is not conclusive (U-0109).
//!
//! 2. **One line before.** For each index kept in phase 1, fetch X and the tile word (`S` slots). Unused slots fetch sprite 0 and discard it. Y and size are read from the cache again. The row inside the sprite is `(line − Y) mod 32`, added to the tile address. If software changes Y after phase 1, the sprite is still drawn, using that 5-bit row, so a sprite looks 32 pixels tall and repeating. Vertical flip, per Tiido via Kabuto: height 1 shows rows 0,1,2,3 each flipped; height 2 shows 1,0,3,2; height 3 shows 2,1,0,3; height 4 shows 3,2,1,0. Kabuto did not re-test height 1. `single-source` for the flip order.
//!
//! 3. **The 40 (H40) or 32 (H32) `s` slots that end just before the line is shown.** Phase 3 for display line `L` uses slots 175–197 and 199–209 (H40), or the 26 `s` slots of 143–169 (H32, every slot except E14), of the table row of line `L − 1`. That is the burst after E16 (E13 in H32). It then uses slots 1, 2, 3, 4, 6 and 10 of the row of line `L`. That makes 23 + 11 + 6 = 40, or 26 + 6 = 32. In time it starts at display X ≈ 303 (H40) or 239 (H32) of line `L − 1`, which is during the last 17 active pixels of that line, not in blanking. It crosses the V-counter increment, runs through the right border, horizontal blank and sync, and ends at slot 10, display X ≈ −27 of line `L`, in the left blanking. The old wording, "horizontal blank of the line being shown", meant this window loosely. Confidence: `hw-measured` by die analysis (Nuked-MD sim: tile addresses fetched in the burst and in slots 1–10 belong to the same sprite row, the row of line `L`). The slot positions are Kabuto's table (`hw-measured`), with the H32 mid-burst slot as in U-0301. For each phase-2 slot, fetch `width` tile rows (`s` slots) and composite them into a 320-pixel (H40) or 256-pixel (H32) line buffer. The buffer cell is 7 bits: 4 colour, 2 palette, 1 priority. Nibble 0 does not overwrite an earlier sprite. Later sprites lose to earlier ones regardless of priority. The buffer was cleared to 0 during phase 4 of the previous line. Slots past the last real sprite still fetch, and the data is discarded. Fetching past slot 20 reads addresses that are not a real cache entry; Kabuto saw slots 32–39 alias onto slots 0–7 because the index is 5 bits.
//!
//! 4. **The line itself.** The line buffer is a third plane in the priority list. It is shifted out 8 pixels at a time. The cell is cleared as it is displayed (Kabuto's best fit: clear on the 7th pixel of each group of 8). The buffer is not read and not cleared during vertical blank or while the display is disabled.
//!
//! **Sprite mask.** (H32: see the note at the end of this paragraph.) If a phase-3 slot has X = 0 and the previous slot that was read had X ≠ 0, no further sprite pixels are composited on this line. Fetches still happen. The mask clears at the start of the next line. A line whose first sprites have X = 0 is masked only when the previous line used every pattern slot and the last of those belonged to a sprite with X ≠ 0. Unused slots at the end of a short line behave as X = 0, so a real sprite with X ≠ 0 followed by the padding masks the rest. Kabuto did not test H32. The die model applies the same rule in H32 (Nuked-MD sim, H32 and H40 side by side: an X = 0 sprite after an X ≠ 0 sprite hid the next sprite on its lines; an X = 0 sprite first on a line hid nothing; X = 1 is an ordinary off-screen sprite). H32 masking is therefore `hw-measured` by die analysis and `consensus` with ares. The Nemesis sprite-masking ROM on a console is the confirmation (U-0110).
//!
//! **Caps.** Phase 1 keeps at most 16 (H32) or 20 (H40) sprites. Phase 3 fetches at most 32 or 40 tile rows (256 or 320 pixels). The count cap sets SOVR. Whether the pixel cap also sets it is `unknown`; see Status register. Sprites with an index ≥ 80 have no cache row: phase 1 reuses the previous sprite's Y/size/link with bits falling to 0, and can enqueue an index ≥ 80. Kabuto could not make the resulting picture repeatable. `unknown` past "indices ≥ 80 are not ordinary sprites".
//!
//! In H32 the cached Y/size/link of sprites 64–79 is left over from the last H40 frame. Phase 1 will still follow a link into that range. Phase 2 then fetches X and the pattern from sprites 0–15. Kabuto, from Tiido. `single-source`.
//!
//! The line immediately before the first active line is internal line 511. Phases 1–3 run for it so that line 0's sprites exist. It is not normally visible. The line after the last active line (224 in V28) only gets four pattern fetches before the prefetch for line 511 resets the sprite index. Forcing those pixels on with the debug register shows at most those four, unless the mask rule above preserves them. Kabuto. The die model places those four fetches at slots 175–178 (H40) or 143–146 (H32) of the last active row, and the line-511 burst from slot 179 (147) of the `0x1FE` row; see Slot schedule, *Where the schedule switches*. By Kabuto's phase-1 placement (six slots after the burst starts, slot 181 in H40), line 0's phase 1 runs after the switch to the active column. Phase 1 reads the sprite cache, not VRAM, so the bus trace cannot show it directly; line 0's sprites are drawn, so it ran. Line 0's phase 2 and phase 3 run on the `0x1FF` row.
//!
//! #### Shadow and highlight
//!
//! When register `$0C` bit 3 is set, the colour index from the priority list is drawn in one of three analog gains: shadow, normal, highlight. The CRAM word is not modified. The gain is chosen as follows (Kabuto, and the same decisions are in ares's pixel function):
//!
//! - Start from the planes. If either plane cell that covers this pixel has priority 1, start at normal. If both have priority 0, start at shadow. This uses the cell's priority bit even when that plane's nibble is 0.
//! - If the winning pixel is a sprite:
//!   - Colour index `0x3F` (palette 3, colour 15): do not draw the sprite; force shadow on whatever is behind.
//!   - Colour index `0x3E` (palette 3, colour 14): do not draw the sprite; if the pixel was normal, make it highlight; if it was shadow, make it normal.
//!   - Colour index `0x0E`, `0x1E` or `0x2E`: draw the sprite, and force normal. The test Kabuto deduced is "low nibble = 14", without checking the palette. That is why palettes 0–2 colour 14 also suppress shadow.
//!   - Any other sprite colour: draw it. If the sprite cell has priority 1, force at least normal (a high-priority sprite is not shadowed). If it has priority 0, keep the plane-derived gain, so a low-priority sprite is shadowed exactly when both planes are low priority.
//!
//! Shadow and highlight do not apply a separate analog amplifier or a digital `>> 1` shift. They select lower or upper taps on the same 17-tap on-die RGB DAC ladder that produces normal and Mode 4 colours; see Video DAC output levels. Do not ship a `>> 1` shift and call it measured.
//!
//! #### Video DAC output levels
//!
//! Each of the three RGB channels has an on-die tapped-resistor DAC. `TmEE` describes it from die shots as a resistive strip between the analog supply and analog ground, tapped along its length, each tap switched by one of 17 transistors under 17 logic signals; `Plutiedev-ramp` describes the taps as evenly spaced. `SEGAChips-DAC` publishes two unannotated micrographs titled "RGB DAC" that show three identical blocks beside five bond pads. That page has no text, so reading the pads as AVDD, R, G, B and AVSS is ours, not the source's. The ladder exposes **17 discrete voltage taps** per channel: 15 ordered taps for Mode 5 (`L[0]` through `L[14]`, covering normal, shadow and highlight) plus 2 dedicated intermediate taps for Mode 4 (Master System compatibility). In a stock console the response is non-linear — steeper at the dark and bright ends and compressed through the middle — rather than a uniform linear step (`TmEE`, `Plutiedev-ramp`, `SpritesMind-4.7V`).
//!
//! The curve is a property of the VDP under the board's load, not of the ladder alone. In 2022 `TmEE` and Eke reported that the unloaded VDP output is roughly linear, and that the compression comes from the DAC's high output impedance driving the board's voltage dividers, which all measured models share (`TmEE`, `SpritesMind` `t=2189`, posts `p37497`–`p37498`). The table below is the stock-load output. A board with a different load (another divider or encoder, an RGB amplifier mod) can bend it differently; that is open in U-0106.
//!
//! **Mode 5 tap indexing.** For a 3-bit CRAM component `c ∈ 0..=7` (CRAM bus nibble `2c`: `0, 2, 4, 6, 8, A, C, E`), the DAC selects one of the 15 Mode 5 taps `L[0..=14]`:
//!
//! - **Normal:** `L[2c]` (even taps: `0, 2, 4, 6, 8, 10, 12, 14`).
//! - **Shadow:** `L[c]` (lower eight taps: `0..=7`).
//! - **Highlight:** `L[c + 7]` (upper eight taps: `7..=14`).
//!
//! Consequences of the shared ladder: shadow `c = 7` and highlight `c = 0` drive the exact same tap (`L[7]`, ~50.8 % of peak); shadow on even `c = 2k` (`0, 2, 4, 6`) drives the same tap as normal `k` (`0, 1, 2, 3`); highlight on odd `c = 2k − 7` (`1, 3, 5, 7`) drives the same tap as normal `k` (`4, 5, 6, 7`); and highlight `c = 7` drives `L[14]`, identical to normal `c = 7` (peak white does not exceed normal white).
//!
//! **Complete 17-tap measurement (`TmEE`).** Measured by Tiido Priimägi (`TmEE`) in 2015 with test ROMs that show the 8 normal, 8 shadow and 8 highlight levels. The readings are in millivolts at the board RGB voltage-divider output before the video encoder, relative to the lowest output level rather than ground, taken at the centre of a noisy trace. His earlier readings at the VDP pins differed from these by ±1 8-bit level. He found the same levels on MD1, several MD2 ASICs and the ASIC shared by MD2 and Genesis 3, and on all three channels (`TmEE`, `SpritesMind` `t=2188` posts `p27350` and `p27361`; Mode 4 levels from `t=2189` post `p27367`). The 17 taps are consolidated in `NESdev` `t=18403#p233530` (2019). Identical 8-bit values, without attribution, are on `Plutiedev-ramp`:
//!
//! | DAC tap | Mode 5 index | measured (mV) | reported ratio | `mV / 951` | published 8-bit | modes using tap |
//! |---:|---:|---:|---:|---:|---:|---|
//! | 0 | 0 | 0 | 0.000 | 0.0000 | 0 | Normal `0`, Shadow `0`, Mode 4 `0` |
//! | 1 | 1 | 108 | 0.113 | 0.1136 | 29 | Shadow `1` |
//! | 2 | 2 | 192 | 0.202 | 0.2019 | 52 | Normal `1`, Shadow `2` |
//! | 3 | 3 | 261 | 0.274 | 0.2744 | 70 | Shadow `3` |
//! | 4 | 4 | 324 | 0.341 | 0.3407 | 87 | Normal `2`, Shadow `4` |
//! | 5 | — | 368 | 0.387 | 0.3870 | 99 | Mode 4 `1` |
//! | 6 | 5 | 378 | 0.397 | 0.3975 | 101 | Shadow `5` |
//! | 7 | 6 | 432 | 0.454 | 0.4543 | 116 | Normal `3`, Shadow `6` |
//! | 8 | 7 | 483 | 0.508 | 0.5079 | 130 | Shadow `7`, Highlight `0` |
//! | 9 | 8 | 537 | 0.565 | 0.5647 | 144 | Normal `4`, Highlight `1` |
//! | 10 | 9 | 588 | 0.618 | 0.6183 | 158 | Highlight `2` |
//! | 11 | — | 604 | 0.634 | 0.6351 | 162 | Mode 4 `2` |
//! | 12 | 10 | 642 | 0.675 | 0.6751 | 172 | Normal `5`, Highlight `3` |
//! | 13 | 11 | 699 | 0.735 | 0.7350 | 187 | Highlight `4` |
//! | 14 | 12 | 768 | 0.807 | 0.8076 | 206 | Normal `6`, Highlight `5` |
//! | 15 | 13 | 849 | 0.893 | 0.8927 | 228 | Highlight `6` |
//! | 16 | 14 | 951 | 1.000 | 1.0000 | 255 | Normal `7`, Highlight `7`, Mode 4 `3` |
//!
//! Arithmetic note on `TmEE`'s table: at Mode 5 index 2 (`192 mV`), `192 / 951 = 0.20189…`, which `TmEE` printed rounded to `0.202` and scaled to `round(0.202 × 255) = 52` (also the value published by `Plutiedev-ramp`), whereas direct `round(192 × 255 / 951) = 51`. At Mode 4 tap 11 (`604 mV`), `TmEE`'s SMS-mode measurement (`t=2189`) had a `952 mV` peak (`604 / 952 = 0.6345 → 0.634`), and both ratios round to `162`. All other 15 entries match `round(mV × 255 / 951)` identically. The ratio column is not a uniform rounding of `mV / 951` either: taps 1 and 14 print `0.113` and `0.807` against `0.1136` and `0.8076`, which does not change their 8-bit values.
//!
//! **Tap 2 carries 52, not 51.** The profile uses the published 8-bit column, which is `round(reported ratio × 255)` at all 17 taps, and does not recompute from millivolts. Reasons: (1) `TmEE` published the 8-bit table first (`p27350`, "derived from hardware measurements") and the millivolt list a day later (`p27361`), so the millivolt list is not shown to be the sole input of the 8-bit table; (2) the 51/52 difference (0.48/255) is below the ±1-level uncertainty the author states for his own readings; (3) 52 is the value every downstream source carries, so a profile that says 51 would look like a disagreement where there is none. An implementer hard-codes the 15 + 2 published values and does not derive them from the millivolt column.
//!
//! **Mode 5 CRAM lookup and source comparison.** The table below lists `TmEE` / `Plutiedev-ramp` alongside a second, independent 0.0–4.7 V measurement (`SpritesMind-4.7V`: an oscilloscope capture at the VDP's R and G output pins in a working console, which is before the board divider but under its load, read to 0.1 V; scaled here as `round(V / 4.7 × 255)`). Do **not** average the two tables:
//!
//! | CRAM nibble | `c` | Normal (`TmEE`, mV / 8-bit) | Shadow (`TmEE`, mV / 8-bit) | Highlight (`TmEE`, mV / 8-bit) | `SpritesMind-4.7V` (N / S / H, 8-bit) |
//! |---|---:|---|---|---|---|
//! | `0` | 0 | 0 mV / **0** | 0 mV / **0** | 483 mV / **130** | 0 / 0 / 130 (0.0 / 0.0 / 2.4 V) |
//! | `2` | 1 | 192 mV / **52** | 108 mV / **29** | 537 mV / **144** | 49 / 27 / 146 (0.9 / 0.5 / 2.7 V) |
//! | `4` | 2 | 324 mV / **87** | 192 mV / **52** | 588 mV / **158** | 87 / 49 / 157 (1.6 / 0.9 / 2.9 V) |
//! | `6` | 3 | 432 mV / **116** | 261 mV / **70** | 642 mV / **172** | 119 / 71 / 174 (2.2 / 1.3 / 3.2 V) |
//! | `8` | 4 | 537 mV / **144** | 324 mV / **87** | 699 mV / **187** | 146 / 87 / 190 (2.7 / 1.6 / 3.5 V) |
//! | `A` | 5 | 642 mV / **172** | 378 mV / **101** | 768 mV / **206** | 174 / 103 / 206 (3.2 / 1.9 / 3.8 V) |
//! | `C` | 6 | 768 mV / **206** | 432 mV / **116** | 849 mV / **228** | 206 / 119 / 228 (3.8 / 2.2 / 4.2 V) |
//! | `E` | 7 | 951 mV / **255** | 483 mV / **130** | 951 mV / **255** | 255 / 130 / 255 (4.7 / 2.4 / 4.7 V) |
//!
//! Every entry of `SpritesMind-4.7V` is within −3 to +3 of `TmEE` on the 0–255 scale. Scaling `TmEE`'s ratios to 4.7 V and rounding to 0.1 V reproduces 14 of the 15 readings. The exception is Mode 5 index 6 (normal 3, shadow 6): the scaled value is 2.134 V, but the reading is 2.2 V, 0.066 V higher and just outside half a reading step (+3/255). The two measurements are independent: different people and instruments, five years apart, and different probe points (VDP pin against divider output, which `TmEE` found to differ by ±1 level). They agree on the 15-level shared-ladder topology and the curve shape, to within about ±3/255. That makes `SpritesMind-4.7V` a coarse cross-check of `TmEE`: it confirms the shape, but not the individual values below its resolution. It covers R and G only. Both sources were directly retrieved on 2026-12-04.
//!
//! **Projection policy (DAC voltage to displayed RGB).** This is a project presentation decision, not a hardware claim. The 8-bit values above map the black-referenced level `V / V_max` linearly onto 8-bit sRGB code values, using the published column (`round(reported ratio × 255)`; see *Tap 2 carries 52* above). The VDP's analog RGB output is treated as a gamma-encoded video signal, the same as sRGB code values, which is `top-gfx`'s composition space (frontend plan Q27). Black is level 0 and peak white is 255. No black-level offset or encoder gain is modelled. No extra display gamma or CRT phosphor transform is baked into the DAC table; monitor transfer curves belong to shaders and final presentation (ADR-0005 §3.2, §8.1).
//!
//! **Confidence and die/revision scope.**
//!
//! - **`TmEE` 17-tap table and shared-ladder S/H indexing:** `hw-measured` (`TmEE`). The shape and topology are cross-checked by an independent coarse measurement (`SpritesMind-4.7V`, 0.1 V). The individual values are not cross-checked below about ±3/255, and blue is covered only by `TmEE`'s statement that all channels match. `Plutiedev-ramp` states the indexing (normal every other value, shadow the first eight, highlight the last eight) which agrees with the `NSHs` column of `TmEE`'s 2019 table. `SEGAChips-DAC` shows three identical DAC blocks and no more.
//! - **Die/revision scope and per-component caveat:** `TmEE` reported identical curves across the MD1 (315-5313 / YM7101) and MD2 ASIC boards he measured and across R, G and B, but published one combined table without per-VA, per-die, instrument or termination-load records. `Plutiedev-ramp` carries an explicit warning under Mode 4 stating that *"ramps can be slightly different per component, and again this differs per VDP revision, so consider this information outdated"* without publishing replacement numbers. Per-die and per-board variations across YM7101 rev C/D/E, FC1001, FC1004, FF1004, Toshiba T9N13BF / TC6158AF, FJ3002 and FQ8007 (plus board voltage dividers and video encoders CXA1145 / CXA1645 / MB3514 / KA2195D) are therefore unsettled and belong to U-0004, while bench cross-checking and per-channel verification remain open in U-0106 (and 32X mux relative levels in U-0334).
//!
//! #### Blanking, the left column, and CRAM dots
//!
//! Blanking is applied after the palette lookup. A CRAM dot that falls in a blanked pixel is not visible. Kabuto.
//!
//! Register `$00` bit 5 replaces the leftmost 8 active pixels with the backdrop, after the planes have been drawn.
//!
//! A CRAM write uses the CRAM for the CPU at the same time the DAC wants it for the pixel at that slot. The pixel shows the write data, or a corrupted mix, for one pixel, and for a second pixel when another CRAM write is already the next FIFO entry (the dot stretches). ares draws the dot at internal-H×2+1 and, if the FIFO still has a CRAM write or a refresh collides, holds it for the next pixel. Kabuto places the first *visible* dot opportunity at display X = −3, which is external slot E1. Dots on E0 and on E17 are in blanking and are invisible. The 15 mid-tile slots and the two end-of-line slots are the ones captures show. Implement the dot on the external slot that performs the CRAM write, at the X in the anchor table. In internal-H terms the dot leaves the DAC two pixels after the slot starts (slot at `h`, dot at `h + 2`), in both modes, with X = 0 at `0x01A`. Confidence of the X coordinates: the anchor is `hw-measured`, the other X values are derived from it.
//!
//! Mid-line register writes take effect at the next slot that reads that register, not at the next line, except where a latch is documented:
//!
//! - The horizontal mode (register `$0C` bits 7 and 0) is sampled per pixel for the clock, and sampling it mid-line is the hazardous case in Slot schedule.
//! - Display enable is sampled per slot for "is this slot external?".
//! - The window registers `$11` and `$12` are latched once per line at internal H `0x148` (H40) or `0x108` (H32). A mid-line write applies from the next line. The earlier text said "sampled per cell"; the die model and three cores latch per line.
//! - Horizontal-scroll mode and the scroll base are read at the `H` slot.
//! - Backdrop is read per pixel.
//!
//! There is no general "registers latch at horizontal blank" rule. The manual's diagram that suggests the horizontal interrupt is the moment settings change is the software convention, not a hardware latch.
//!
//! #### Display disabled
//!
//! Register `$01` bit 6 clear:
//!
//! - The border-force stage is on, so the DAC outputs the backdrop. It turns on and off a few pixels early, and the pixels fetched on the bus at that moment leak through as garbage. Kabuto.
//! - Sprite pixels are forced off as well.
//! - The slot table's inactive column applies, including the extra refresh at slot 6 (see the confidence note there). Deep vertical blank uses that same column while the display is still enabled. Turning the display off is not required for a full-line DMA during deep blank.
//! - Phase 1 does not scan, and phase 3 does not composite. Missing an `S` slot (because the display was off when that slot arrived) masks later sprites on that line. Missing an `s` slot delays the sprite fetch and reduces how many tiles fit. Missing the `H` slot reuses the previous line's scroll. Kabuto. He also notes that the number of access slots lost to a disabled display is not exactly the same for phase 1 and phase 3, which is his own reason not to treat "every non-refresh cycle is an access slot" as slot-accurate for the scan.
//!
//! Disabling the display only in the border is the case that preserves the active picture, at the cost of sprite slots. Disabling it mid-picture breaks both planes and sprites.
//!
//! C3 telemetry timestamps these model operations at their service slots.
//! Sprite targets follow the two-line scan and one-line attribute lead.
//! The window latch is sampled at the counter tick, while vertical scroll
//! reports the actual input used by each nametable fetch.
//!
use super::Ports;
use crate::{Access, Line, Raster, Width};
use crate::{Control, Region};
use top_bus::av::md_layers::{MdLayerEvent, MuxDot};
use top_bus::av::md_raster::{
    MdRasterBeam, MdRasterEvent, MdRasterEventKind as RasterEvent, SpriteScanDecision,
    SpriteTileResult,
};
use top_bus::av::{Fetch, FieldCut, Layer, LayerSink, PixelCode, Position};
use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Cell {
    attr: u16,
    x: i16,
    row: u8,
    window: bool,
}
pod_struct!(Cell {1 => attr:u16, 2 => x:i16, 3 => row:u8, 4 => window:bool});
const EMPTY: Cell = Cell {
    attr: 0,
    x: 0,
    row: 0,
    window: false,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sprite {
    attr: u16,
    x: u16,
    row: u8,
    width: u8,
    height: u8,
    index: u8,
}
pod_struct!(Sprite {1=>attr:u16,2=>x:u16 => 0..512,3=>row:u8 => 0..64,4=>width:u8 => 1..5,5=>height:u8 => 1..5,6=>index:u8 => 0..80});
const UNUSED: Sprite = Sprite {
    attr: 0,
    x: 0,
    row: 0,
    width: 1,
    height: 1,
    index: 0,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent saved latches.
pub(super) struct Pipeline {
    pub(super) line: u16,
    debug: u16,
    pub(super) running: bool,
    pub(super) transition: bool,
    /// Marker of the retired HACK-0006, kept for the saved layout only.
    pub(super) uncertain_sat: bool,
    pub(super) window: [u8; 2],
    /// Screen X of the first plane-A group following a left-side window.
    sliver_x: u16,
    scroll: [u16; 2],
    cells: [[Cell; 2]; 2],
    planes: [[u8; 64]; 2],
    pub(super) sat: [[u8; 4]; 80],
    pub(super) selected: [u8; 20],
    pub(super) count: u8,
    link: u8,
    scanned: u8,
    pub(super) target: u16,
    sprites: [Sprite; 20],
    attr_count: u8,
    sprite: u8,
    column: u8,
    pub(super) masked: bool,
    last_x: bool,
    pixels: [u8; 320],
    /// The final display groups of the line on screen, moved aside when
    /// phase 3 of the next line starts (see `HELD`).
    held: [u8; HELD],
    holding: bool,
    shift: [u8; 8],
    pub(super) flags: u8,
    pub(super) previous_colour: u16,
    pub(super) pending_address: u8,
    pub(super) pending_dot: u16,
    pub(super) pending_pixels: u8,
    pub(super) dot_delay: u8,
    pub(super) dot: u16,
    pub(super) dot_pixels: u8,
}
pod_struct!(Pipeline {
    1=>line:u16 => 0..512,2=>scroll:[u16;2],3=>cells:[[Cell;2];2],4=>planes:[[u8;64];2],
    5=>sat:[[u8;4];80],6=>selected:[u8;20],7=>count:u8 => 0..21,8=>link:u8,9=>scanned:u8,
    10=>target:u16 => 0..512,11=>sprites:[Sprite;20],12=>attr_count:u8 => 0..21,13=>sprite:u8 => 0..21,
    14=>column:u8 => 0..4,15=>masked:bool,16=>last_x:bool,17=>pixels:[u8;320],18=>shift:[u8;8],
    19=>flags:u8,20=>dot:u16,21=>dot_pixels:u8 => 0..3,22=>running:bool,23=>transition:bool,24=>uncertain_sat:bool,25=>debug:u16,
    26=>held:[u8;24],27=>holding:bool,28=>window:[u8;2],29=>sliver_x:u16,
    30=>pending_dot:u16,31=>pending_pixels:u8 => 0..3,32=>dot_delay:u8 => 0..3,
    33=>previous_colour:u16,34=>pending_address:u8 => 0..128
});
/// Pixels of the current line still undisplayed when phase 3 of the next
/// line begins. The first `s` slot of the tail burst (H40 slot 175, H32 slot
/// 143) starts at display X = 301 / 237, so the groups at
/// 296–319 / 232–255 have not all been cleared yet. crates/top-vdp/src/lib.rs § Sprites says
/// phase 3 composites into a buffer that phase 4 of the previous line has
/// already cleared, so those three groups are set aside for the display.
const HELD: usize = 24;
pub(super) const PICTURE_START: u16 = 0x01a;
impl Pipeline {
    pub(super) fn new(mut seed: u32) -> Self {
        let mut byte = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed.to_be_bytes()[0]
        };
        Self {
            line: 0,
            debug: 0,
            running: false,
            transition: false,
            uncertain_sat: false,
            window: [0; 2],
            sliver_x: u16::MAX,
            scroll: core::array::from_fn(|_| u16::from_le_bytes([byte(), byte()]) & 1023),
            cells: [[EMPTY; 2]; 2],
            planes: [[0; 64]; 2],
            sat: core::array::from_fn(|_| core::array::from_fn(|_| byte())),
            selected: [0; 20],
            count: 0,
            link: 0,
            scanned: 80,
            target: 0,
            sprites: [UNUSED; 20],
            attr_count: 0,
            sprite: 0,
            column: 0,
            masked: false,
            last_x: false,
            pixels: [0; 320],
            held: [0; HELD],
            holding: false,
            shift: [0; 8],
            flags: 0,
            dot: 0,
            dot_pixels: 0,
            previous_colour: 0,
            pending_address: 0,
            pending_dot: 0,
            pending_pixels: 0,
            dot_delay: 0,
        }
    }
}

pub use top_bus::HackId;

/// Independently selectable hypotheses, also used to report observed firings.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct VideoHacks(u32);

impl core::fmt::Debug for VideoHacks {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut ids = f.debug_set();
        let mut bits = self.0;
        while bits != 0 {
            ids.entry(&format_args!("HACK-{:04}", bits.trailing_zeros() + 1));
            bits &= bits - 1;
        }
        ids.finish()
    }
}

impl Default for VideoHacks {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl VideoHacks {
    pub const STRICT: Self = Self(0);
    /// Registry defaults for the discrete TI VDP.
    pub const TI_DEFAULT: Self = Self::STRICT.with(HackId::TiVdpAccessPhase, true);
    /// Registry defaults for video hypotheses.
    pub const DEFAULT: Self = Self::STRICT
        .with(HackId::DisplayTransition, true)
        .with(HackId::DebugForcing, true)
        .with(HackId::DebugUnresolved, true);
    /// Registry defaults for the PBC video profile.
    pub const PBC_DEFAULT: Self = Self::DEFAULT;

    #[must_use]
    pub const fn with(self, id: HackId, enabled: bool) -> Self {
        let bit = 1 << (id as u32 - 1);
        Self((self.0 & !bit) | ((enabled as u32) * bit))
    }
    #[must_use]
    pub const fn used(self, id: HackId) -> bool {
        self.0 & (1 << (id as u32 - 1)) != 0
    }
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The original MD state and configuration fields use a 16-bit mask.
    ///
    /// # Panics
    /// Panics if a hypothesis requires a bit outside that format.
    #[must_use]
    pub const fn legacy_bits(self) -> u16 {
        assert!(
            self.0 <= u16::MAX as u32,
            "hack mask does not fit the MD state format"
        );
        let [lo, hi, ..] = self.0.to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    fn require(self, enabled: Self) -> Result<(), RenderError> {
        let missing = Self(self.0 & !enabled.0);
        if missing == Self::STRICT {
            Ok(())
        } else {
            Err(RenderError::DisabledHacks(missing))
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum RenderError {
    UnknownClock,
    DisabledHacks(VideoHacks),
    DmaCopyCd4Clear,
    Slot,
    LegacySchedule,
    UnsupportedPlaneSize,
    DebugMode,
    DebugWrite {
        selector: u8,
        word: u16,
        master: u8,
        pc: Option<u32>,
        required: VideoHacks,
    },
    PsgOverride(u16),
    PbcTransferBusy,
}

struct RasterTap<'a> {
    tick: u64,
    emit: &'a mut dyn FnMut(MdRasterEvent),
}

impl LayerSink for RasterTap<'_> {
    const ENABLED: bool = false;
    const MD_RASTER: bool = true;

    fn fetch(&mut self, _: Fetch, _: &[u8]) {}

    fn md_raster(&mut self, beam: MdRasterBeam, kind: RasterEvent) {
        (self.emit)(MdRasterEvent {
            tick: self.tick,
            beam,
            kind,
        });
    }
}

/// Forwards the ordinary layer records of one dot.
struct MuxTap<'a>(&'a mut dyn FnMut(MdLayerEvent<'_>));

impl LayerSink for MuxTap<'_> {
    const ENABLED: bool = true;

    fn state(&mut self, _: Position, _: &[u8; 24], cram: &[u8]) {
        (self.0)(MdLayerEvent::Palette(cram));
    }
    fn mux(&mut self, dot: MuxDot) {
        (self.0)(MdLayerEvent::Dot(dot));
    }
    fn fetch(&mut self, fetch: Fetch, bytes: &[u8]) {
        (self.0)(MdLayerEvent::Fetch(fetch, bytes));
    }
}

impl Ports {
    #[inline]
    fn tick_for(&mut self, sink: &mut impl DotSink, at: u64) -> bool {
        let before = sink.raster_before(&self.raster);
        let window_latched = self.tick_pixel_latches();
        sink.ticked_from(&self.raster, at, before);
        window_latched
    }

    fn raster_beam(&self) -> MdRasterBeam {
        MdRasterBeam {
            counters: self.raster.observed_position(),
            line: if self.raster.mode4() {
                self.mode4_output_line()
            } else {
                self.picture.line
            },
            h40: self.raster.width() == Width::H40,
        }
    }

    #[inline]
    fn raster_event(&self, tap: &mut impl LayerSink, kind: RasterEvent) {
        if self.raster.state.reg[1] & 4 != 0 {
            tap.md_raster(self.raster_beam(), kind);
        }
    }

    /// Observe the accepted register effect at the control port.
    #[doc(hidden)]
    pub fn write_control_raster(
        &mut self,
        word: u16,
        tick: u64,
        master: u8,
        emit: &mut dyn FnMut(MdRasterEvent),
    ) -> Control {
        let beam = self.raster_beam();
        let [high, after] = word.to_be_bytes();
        let register = high & 31;
        let before = self.raster.state.reg.get(usize::from(register)).copied();
        let result = self.write_control(word);
        if result == Control::Register
            && let Some(before) = before
            && before != after
        {
            emit(MdRasterEvent {
                tick,
                beam,
                kind: RasterEvent::RegisterChange {
                    master,
                    register,
                    before,
                    after,
                },
            });
        }
        result
    }

    pub(super) fn sat_base(&self) -> u32 {
        let mask = if self.raster.width() == Width::H40 {
            0xfe
        } else {
            0xff
        };
        u32::from(self.raster.state.reg[5] & mask) << 9
    }
    /// Every mode passes the Mode 5 address, so the sprite cache keeps
    /// matching VRAM across a native Mode 4 session.
    pub(super) fn store_byte(&mut self, address: u32, data: u8) {
        let _ = self.vram.set(address as usize & 0xffff, data);
        self.cache_byte(address, data);
    }
    /// Store one byte of a FIFO word, `lane` 1 for the high half. With M5
    /// set the sprite cache takes the port lane (phase 1, U-0109). With M5 clear
    /// the address order changes and the cache follows the Mode 5 address.
    pub(super) fn store_word_half(&mut self, address: u32, lane: u32, data: u8) {
        if self.raster.mode5() {
            let _ = self.vram.set((address ^ lane) as usize & 0xffff, data);
            self.cache_byte((address & !1) | lane, data);
        } else {
            self.store_byte(self.vram_address(address) ^ lane, data);
        }
    }
    pub(super) fn cache_byte(&mut self, address: u32, data: u8) {
        let delta = address.wrapping_sub(self.sat_base());
        let limit = if self.raster.width() == Width::H32 {
            64
        } else {
            80
        };
        if delta / 8 < limit && delta & 7 < 4 {
            self.picture.sat[(delta / 8) as usize][(delta & 3) as usize] = data;
        }
    }
    fn word(&self, address: u32) -> u16 {
        let bytes = self.vram.bytes();
        if self.wide() {
            let byte = bytes[Self::remap(address)];
            return u16::from_le_bytes([byte, byte]);
        }
        let address = address as usize;
        u16::from_le_bytes([bytes[address & 0xffff], bytes[(address + 1) & 0xffff]])
    }
    fn height(&self) -> u16 {
        if self.raster.interlace() == 3 { 16 } else { 8 }
    }
    /// Sprite Y is 9 bits, and 10 in interlace mode 2 (crates/top-vdp/src/lib.rs § Sprites).
    fn y_mask(&self) -> u16 {
        if self.height() == 16 { 1023 } else { 511 }
    }
    fn field_y(&self, line: u16) -> u16 {
        if self.height() == 16 {
            line * 2 + u16::from(self.raster.state.odd)
        } else {
            line
        }
    }
    pub(super) fn refresh_plane_size(&mut self) {
        let reg = self.raster.state.reg[16];
        let hsz = reg & 3;
        let stride = [32, 64, 32, 128][usize::from(hsz)];
        let vsz = u16::from((reg >> 4) & 3);
        let rows = if hsz == 2 {
            0
        } else {
            (vsz * 32 + 31) & (4096 / stride - 1)
        };
        let legal = matches!(reg, 0 | 1 | 3 | 0x10 | 0x11 | 0x30);
        let mode5_64k = self.raster.state.reg[1] & 0x84 == 4;
        self.plane_size = (legal || (mode5_64k && reg & !0x33 == 0)).then_some((stride, rows));
    }
    fn names<T: LayerSink>(
        &mut self,
        plane: usize,
        group: u16,
        dimensions: (u16, u16),
        tap: &mut T,
    ) {
        let r = &self.raster.state.reg;
        let (w, row_mask) = dimensions;

        let height = self.height();
        let start = (i16::from_ne_bytes(group.to_ne_bytes()) - 1) * 16;
        let [horizontal, vertical] = self.picture.window;
        let by_column =
            group != 0 && ((group > u16::from(horizontal & 31)) == (horizontal & 128 != 0));
        let by_row =
            (((self.picture.line >> 3) & 31) < u16::from(vertical & 31)) != (vertical & 128 != 0);
        let window = plane == 0 && (by_column || by_row);
        if plane == 0
            && !window
            && horizontal & 128 == 0
            && group > 1
            && group == u16::from(horizontal & 31) + 1
        {
            self.picture.sliver_x = (group - 1) * 16;
        }
        let scroll = if window {
            0
        } else {
            self.picture.scroll[plane]
        };
        let col = if r[11] & 4 != 0 {
            group.saturating_sub(1)
        } else {
            0
        };
        let vi = usize::from(col) * 4 + plane * 2;
        let zero = window || (group == 0 && r[11] & 4 != 0 && self.raster.width() == Width::H32);
        let vs = if zero {
            0
        } else {
            u16::from_be_bytes([self.vsram.bytes()[vi], self.vsram.bytes()[vi + 1]]) & 1023
        };
        if T::MD_RASTER {
            self.raster_event(
                tap,
                RasterEvent::PlaneScroll {
                    plane: u8::from(plane != 0),
                    group,
                    hscroll: scroll,
                    vscroll: vs,
                    vsram_word: (!zero).then(|| (vi / 2).to_le_bytes()[0]),
                    window,
                },
            );
        }
        let y = self.field_y(self.picture.line) + vs;
        let base = if window {
            let mask = if self.raster.width() == Width::H40 {
                0x3c
            } else {
                0x3e
            };
            u32::from(r[3] & (mask | 0x40)) << 10
        } else if plane == 0 {
            u32::from(r[2] & 0x78) << 10
        } else {
            u32::from(r[4] & 15) << 13
        };
        let stride = if window {
            if self.raster.width() == Width::H40 {
                64
            } else {
                32
            }
        } else {
            w
        };
        for tile in 0..2 {
            let source =
                start.wrapping_sub(i16::from_ne_bytes((scroll & 0x3f0).to_ne_bytes())) + tile * 8;
            let col = (u16::from_ne_bytes(source.to_ne_bytes()) / 8) & (stride - 1);
            let row = (y / height) & (if window { 31 } else { row_mask });
            let attr = self.word(base | (2 * u32::from(row * stride + col)));
            self.picture.cells[plane][usize::from(u16::from_ne_bytes(tile.to_ne_bytes()))] = Cell {
                attr,
                row: (y % height).to_le_bytes()[0],
                x: start + tile * 8 + i16::from_ne_bytes((scroll & 15).to_ne_bytes()),
                window,
            };
        }
    }
    fn pattern<T: LayerSink>(
        &self,
        tile: u16,
        upper_bank: bool,
        attr: u16,
        row: u8,
        tap: &mut T,
        record: impl FnOnce(u32) -> Fetch,
    ) -> [u8; 8] {
        let height = self.height();
        let size = height * 4;
        let base =
            u32::from(tile.wrapping_mul(size)) | (u32::from(self.wide() && upper_bank) << 16);
        let row = if attr & 0x1000 != 0 {
            height - 1 - u16::from(row) % height
        } else {
            u16::from(row) % height
        };
        if T::ENABLED {
            if self.wide() {
                let mut bytes = [0; 64];
                let tile = &mut bytes[..usize::from(size)];
                for (pair, offset) in tile
                    .chunks_exact_mut(2)
                    .zip((0..u32::from(size)).step_by(2))
                {
                    pair.copy_from_slice(&self.word(base + offset).to_le_bytes());
                }
                tap.fetch(record(base), tile);
            } else {
                tap.fetch(
                    record(base),
                    &self.vram.bytes()[base as usize..base as usize + usize::from(size)],
                );
            }
        }
        let address = base + u32::from(row) * 4;
        let bits = u32::from(self.word(address)) << 16 | u32::from(self.word(address + 2));
        let palette = (attr >> 9).to_le_bytes()[0] & 0x70;
        // Spread the eight packed nibbles into eight byte lanes, then
        // apply the row's palette/priority to every lane in one operation.
        let mut lanes = u64::from(bits);
        lanes = (lanes | lanes << 16) & 0x0000_ffff_0000_ffff;
        lanes = (lanes | lanes << 8) & 0x00ff_00ff_00ff_00ff;
        lanes = (lanes | lanes << 4) & 0x0f0f_0f0f_0f0f_0f0f;
        lanes |= u64::from_ne_bytes([palette; 8]);
        if attr & 0x800 == 0 {
            lanes.to_be_bytes()
        } else {
            lanes.to_le_bytes()
        }
    }
    fn plane_row<T: LayerSink>(&mut self, plane: usize, slot: u16, tap: &mut T) {
        let cell = self.picture.cells[plane][usize::from((slot + 1) % 2)];
        let layer = if cell.window {
            Layer::Window
        } else if plane == 0 {
            Layer::PlaneA
        } else {
            Layer::PlaneB
        };
        let bank_mask = if plane == 0 { 1 } else { 0x11 };
        let upper_bank = self.raster.state.reg[14] & bank_mask == bank_mask;
        let pixels = self.pattern(
            cell.attr & 2047,
            upper_bank,
            cell.attr,
            cell.row,
            tap,
            |pattern| Fetch {
                layer,
                line: self.picture.line,
                slot,
                x: cell.x,
                pattern,
                row: cell.row,
                attributes: cell.attr,
                masked: false,
            },
        );
        let boundary = usize::from(self.picture.sliver_x);
        let fine = usize::from(self.picture.scroll[0] & 15);
        let start = usize::from(u16::from_ne_bytes(cell.x.to_ne_bytes()));
        let offset = start & 63;
        if offset <= 56
            && (plane != 0 || start + 8 <= boundary + 16 || start >= boundary + 16 + fine)
        {
            self.picture.planes[plane][offset..offset + 8].copy_from_slice(&pixels);
            return;
        }
        // Repeat the end of this group into the gap left by the window.
        for (i, pixel) in pixels.into_iter().enumerate() {
            let x = start + i;
            self.picture.planes[plane][x & 63] = pixel;
            if plane == 0 && (boundary + 16..boundary + 16 + fine).contains(&x) {
                self.picture.planes[plane][(x - 16) & 63] = pixel;
            }
        }
    }
    fn sprite_y_row(&self, line: u16, y: u16) -> u16 {
        let bias = if self.height() == 16 { 256 } else { 128 };
        (self.field_y(line) + bias).wrapping_sub(y) & self.y_mask()
    }
    fn scan<T: LayerSink>(&mut self, cap: u8, tap: &mut T) {
        for _ in 0..2 {
            let index = usize::from(self.picture.link);
            if self.picture.scanned >= cap * 4 || index >= 80 {
                break;
            }
            let [yl, yh, link, size] = self.picture.sat[index];
            let y = u16::from_le_bytes([yl, yh]) & self.y_mask();
            let row = self.sprite_y_row(self.picture.target, y);
            let order = self.picture.count;
            let decision = if row >= self.height() * u16::from(1 + (size & 3)) {
                SpriteScanDecision::OutsideLine
            } else if order == cap {
                self.picture.flags |= 0x40;
                SpriteScanDecision::LineLimit
            } else if order < cap {
                self.picture.selected[usize::from(order)] = self.picture.link;
                self.picture.count += 1;
                SpriteScanDecision::Selected { order }
            } else {
                SpriteScanDecision::SelectionFull
            };
            if T::MD_RASTER {
                self.raster_event(
                    tap,
                    RasterEvent::SpriteScan {
                        target: self.picture.target,
                        index: self.picture.link,
                        link: link & 127,
                        y,
                        size,
                        row,
                        decision,
                    },
                );
            }
            self.picture.scanned += 1;
            self.picture.link = if link.trailing_zeros() >= 7 {
                255
            } else {
                link & 127
            };
        }
    }
    fn sprite_attr<T: LayerSink>(&mut self, slot: u16, tap: &mut T) {
        let i = ((slot - 18) / 8).to_le_bytes()[0];
        if i != self.picture.attr_count || i >= self.picture.count {
            return;
        }
        let index = self.picture.selected[usize::from(i)];
        let Some(&[yl, yh, _, size]) = self.picture.sat.get(usize::from(index)) else {
            return;
        };
        let alias = if self.raster.width() == Width::H32 {
            index & 63
        } else {
            index
        };
        let addr = self.sat_base() + u32::from(alias) * 8;
        let y = u16::from_le_bytes([yl, yh]) & self.y_mask();
        let target = (self.picture.line + 1) & 511;
        let row = self.sprite_y_row(target, y);
        let sprite = Sprite {
            attr: self.word(addr + 4),
            x: self.word(addr + 6) & 511,
            row: (row % (self.height() * 4)).to_le_bytes()[0],
            index,
            width: 1 + ((size >> 2) & 3),
            height: 1 + (size & 3),
        };
        self.picture.sprites[usize::from(i)] = sprite;
        self.picture.attr_count += 1;
        if T::MD_RASTER {
            self.raster_event(
                tap,
                RasterEvent::SpriteAttribute {
                    target,
                    order: i,
                    index,
                    address: addr + 4,
                    y,
                    x: sprite.x,
                    row: sprite.row,
                    width: sprite.width,
                    height: sprite.height,
                    attribute: sprite.attr,
                },
            );
        }
    }
    #[inline]
    fn sprite_row<T: LayerSink>(&mut self, slot: u16, tap: &mut T) {
        let s = if self.picture.sprite < self.picture.attr_count {
            self.picture.sprites[usize::from(self.picture.sprite)]
        } else {
            UNUSED
        };
        self.picture.masked |= self.picture.last_x && s.x == 0;
        self.picture.last_x = s.x != 0;
        if self.picture.sprite >= self.picture.attr_count {
            return;
        }
        let height = self.height().to_le_bytes()[0];
        let column = self.picture.column;
        let tile_x = if s.attr & 0x800 != 0 {
            s.width.wrapping_sub(1 + column)
        } else {
            column
        };
        let tile_y = s.row / height;
        let tile_y = if s.attr & 0x1000 != 0 {
            match s.height {
                2 => tile_y ^ 1,
                3 => [2, 1, 0, 3][usize::from(tile_y & 3)],
                4 => tile_y ^ 3,
                _ => tile_y,
            }
        } else {
            tile_y
        };
        let tile = (s.attr & 2047) + u16::from(tile_x) * u16::from(s.height) + u16::from(tile_y);
        let x = i16::from_ne_bytes(s.x.to_ne_bytes()) - 128 + i16::from(column) * 8;
        let target = if slot >= 143 {
            (self.picture.line + 1) & 511
        } else {
            self.picture.line
        };
        let pixels = self.pattern(
            tile & 2047,
            self.raster.state.reg[6] & 32 != 0,
            s.attr,
            s.row % height,
            tap,
            |pattern| Fetch {
                layer: Layer::Sprite(s.index),
                slot,
                line: target,
                x,
                pattern,
                row: s.row % height,
                attributes: s.attr,
                masked: self.picture.masked,
            },
        );
        let result = self.compose_sprite_tile::<T>(x, pixels);
        if T::MD_RASTER {
            self.raster_event(
                tap,
                RasterEvent::SpriteTile {
                    target,
                    order: self.picture.sprite,
                    index: s.index,
                    column,
                    x,
                    tile: tile & 2047,
                    row: s.row % height,
                    result,
                },
            );
        }
        self.picture.column += 1;
        if self.picture.column >= s.width {
            self.picture.column = 0;
            self.picture.sprite += 1;
        }
    }
    #[inline]
    fn compose_sprite_tile<T: LayerSink>(&mut self, x: i16, pixels: [u8; 8]) -> SpriteTileResult {
        if self.picture.masked {
            return SpriteTileResult::Masked;
        }
        if self.picture.debug & 0x2000 != 0 {
            return SpriteTileResult::DebugInhibited;
        }
        let mut written = 0;
        let mut collisions = 0;
        for (i, color) in pixels.into_iter().enumerate() {
            if let Some(old) = usize::try_from(i32::from(x) + i32::from(i.to_le_bytes()[0]))
                .ok()
                .and_then(|n| self.picture.pixels.get_mut(n))
                && color & 15 != 0
            {
                if old.trailing_zeros() >= 4 {
                    *old = color;
                    if T::MD_RASTER {
                        written += 1;
                    }
                } else {
                    self.picture.flags |= 0x20;
                    if T::MD_RASTER {
                        collisions += 1;
                    }
                }
            }
        }
        let opaque = if T::MD_RASTER {
            pixels
                .into_iter()
                .fold(0, |n, color| n + u8::from(color & 15 != 0))
        } else {
            0
        };
        SpriteTileResult::Composited {
            opaque,
            written,
            collisions,
        }
    }
    /// Service a composition-supplied slot, including DMA and FIFO.
    /// # Errors
    /// Returns before consuming an unsupported schedule or address mode.
    pub fn render_slot<T: LayerSink>(
        &mut self,
        slot: u16,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<(), RenderError> {
        if self.raster.mode4() {
            self.native_mode4_ready()?;
        }
        let line = if slot == 0 {
            self.raster.state.v
        } else {
            self.picture.line
        };
        self.fixed_hypothesis()
            .union(self.dynamic_hypothesis(Some(slot), self.vblank_range().contains(&line)))
            .require(VideoHacks::STRICT)?;
        self.service_render_slot(slot, tap, read)
    }
    #[inline]
    fn service_render_slot<T: LayerSink>(
        &mut self,
        slot: u16,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<(), RenderError> {
        let w = self.raster.width();
        let line = if slot == 0 {
            self.raster.line_at(self.raster.state.v)
        } else {
            self.line_schedule
        };
        if self.raster.state.reg[1] & 4 == 0 && self.raster.state.reg[1] & 64 != 0 {
            return Err(RenderError::LegacySchedule);
        }
        let line = w.schedule_column(slot, line);
        let access = w.access(slot, line).ok_or(RenderError::Slot)?;
        self.fetch_slot::<true, _>(slot, w, line, access, tap)?;
        self.service_bus_slot(access, read);
        Ok(())
    }

    #[inline]
    fn fetch_slot<const EVENTS: bool, T: LayerSink>(
        &mut self,
        slot: u16,
        w: Width,
        line: Line,
        access: Access,
        tap: &mut T,
    ) -> Result<(), RenderError> {
        if matches!(access, Access::NameA | Access::NameB) {
            // SPEC-QUESTION: U-0105. Reject an unmodelled extended size before any scan
            // or bus side effects, so the slot can be retried.
            let size = self.plane_size.ok_or(RenderError::UnsupportedPlaneSize)?;
            if access == Access::NameA {
                self.names(0, (slot - 5) / 8, size, tap);
            } else {
                self.names(1, (slot - 9) / 8, size, tap);
            }
        }
        if EVENTS {
            let (tail, cap, hole) = if w == Width::H40 {
                (175, 20, 198)
            } else {
                (143, 16, 157)
            };
            if slot <= 13 || slot >= tail {
                self.line_events(slot, w, tail, line, tap);
                if line == Line::Active
                    && slot != hole
                    && (slot >= tail + 6 || slot < if w == Width::H40 { 12 } else { 11 })
                {
                    if self.picture.debug & 0x4000 == 0 {
                        self.scan(cap, tap);
                    } else if T::MD_RASTER && slot != tail + 6 {
                        self.raster_event(
                            tap,
                            RasterEvent::SpriteScanFrozen { reset_target: None },
                        );
                    }
                }
            }
        }
        match access {
            Access::HScroll => {
                let r = &self.raster.state.reg;
                let mode = r[11] & 3;
                let line = self.picture.line & [0, 7, 248, 255][usize::from(mode)];
                let addr = (u32::from(r[13] & 127) << 10) + u32::from(line) * 4;
                self.picture.scroll = [self.word(addr) & 1023, self.word(addr + 2) & 1023];
                if T::MD_RASTER {
                    self.raster_event(
                        tap,
                        RasterEvent::HScrollLatch {
                            address: addr,
                            mode,
                            scroll: self.picture.scroll,
                        },
                    );
                }
            }
            Access::PatternA => self.plane_row(0, slot, tap),
            Access::PatternB => self.plane_row(1, slot, tap),
            Access::SpriteAttributes if self.picture.debug & 0x1000 == 0 => {
                self.sprite_attr(slot, tap);
            }
            Access::SpritePattern => self.sprite_row(slot, tap),
            _ => (),
        }
        Ok(())
    }
    /// Line-boundary latches: the H slot starts the line, slot 13 the
    /// attribute fetch, the tail burst phase 3, and tail + 6 phase 1.
    #[inline]
    fn line_events<T: LayerSink>(
        &mut self,
        slot: u16,
        w: Width,
        tail: u16,
        line: Line,
        tap: &mut T,
    ) {
        if slot == 0 {
            self.picture.transition = false;
            self.picture.line = self.raster.state.v;
            self.refresh_line();
            self.picture.holding = false;
            self.picture.sliver_x = u16::MAX;
            if T::MD_RASTER {
                if self.raster.state.reg[1] & 4 != 0 {
                    self.raster_event(
                        tap,
                        RasterEvent::LineStart {
                            scroll: self.picture.scroll,
                            window: self.picture.window,
                            display_active: self.line_active,
                            sprite_debug: self.picture.debug,
                        },
                    );
                } else {
                    tap.md_raster(
                        self.raster_beam(),
                        RasterEvent::UnsupportedMode {
                            native_mode4: false,
                        },
                    );
                }
            }
        }
        if T::MD_RASTER && slot == 13 {
            self.observe_sprite_checkpoint(tap);
        }
        if slot == 13 && line == Line::Active && self.picture.debug & 0x1000 == 0 {
            self.picture.attr_count = 0;
        }
        if slot == tail {
            if T::MD_RASTER {
                self.raster_event(
                    tap,
                    RasterEvent::SpriteFetchStart {
                        target: (self.picture.line + 1) & 511,
                        selected: self.picture.count,
                        attributes: self.picture.attr_count,
                    },
                );
            }
            self.picture.sprite = 0;
            self.picture.column = 0;
            self.picture.masked = false;
            self.hold_tail(w);
        }
        if slot == tail + 6 && self.picture.debug & 0x4000 == 0 {
            self.picture.link = 0;
            self.picture.count = 0;
            self.picture.scanned = 0;
            self.picture.target = (self.picture.line + 2) & 511;
            if T::MD_RASTER {
                self.raster_event(
                    tap,
                    RasterEvent::SpriteScanStart {
                        target: self.picture.target,
                        limit: if w == Width::H40 { 20 } else { 16 },
                    },
                );
            }
        } else if T::MD_RASTER && slot == tail + 6 {
            self.raster_event(
                tap,
                RasterEvent::SpriteScanFrozen {
                    reset_target: Some((self.picture.line + 2) & 511),
                },
            );
        }
    }

    fn observe_sprite_checkpoint(&self, tap: &mut impl LayerSink) {
        let p = &self.picture;
        self.raster_event(
            tap,
            RasterEvent::SpriteFetchEnd {
                target: p.line,
                attributes: p.attr_count,
                completed: p.sprite,
                partial_tiles: p.column,
            },
        );
        self.raster_event(tap, RasterEvent::SpriteScanCheckpoint);
    }

    pub(super) fn refresh_line(&mut self) {
        let line = self.picture.line;
        self.line_schedule = self.raster.line_at(line);
        self.line_program = self.raster.width().program(self.line_schedule);
        self.line_active = self.raster.state.reg[1] & 64 != 0 && self.raster.picture_active(line);
    }
    fn vblank_range(&self) -> core::ops::Range<u16> {
        match (self.raster.config.region, self.raster.active_lines()) {
            (Region::Ntsc, 224) => 232..501,
            (Region::Pal, 224) => 256..474,
            (Region::Pal, _) => 264..482,
            // NTSC V30 never vertically blanks the DAC.
            _ => 0..0,
        }
    }
    fn fixed_hypothesis(&self) -> VideoHacks {
        VideoHacks::STRICT
            .with(HackId::DebugForcing, self.picture.debug & 0x1c0 != 0)
            .with(HackId::DebugUnresolved, self.picture.debug & 0x803f != 0)
    }
    #[inline]
    fn dynamic_hypothesis(&self, slot: Option<u16>, blank: bool) -> VideoHacks {
        VideoHacks::STRICT.with(
            HackId::DisplayTransition,
            self.picture.transition && slot != Some(0) && !blank,
        )
    }
    #[must_use]
    pub fn debug_subset_supported(&self) -> bool {
        self.raster.state.reg[1] & 0x84 == 4
    }

    #[must_use]
    pub const fn debug_word(&self) -> u16 {
        self.picture.debug
    }

    /// MD1 debug word at $C0001C. Bits 6–8 force layers and bits 12–14
    /// freeze sprite storage. Bit 6 alone does not change slot ownership.
    /// # Errors
    /// Reports unresolved effects outside the Mode 5 / 64 KiB profile.
    pub fn write_debug(&mut self, word: u16) -> Result<(), RenderError> {
        if word & 0x803f != 0 && !self.debug_subset_supported() {
            return Err(RenderError::DebugMode);
        }
        if (self.picture.debug ^ word) & 0x71c0 != 0 {
            self.picture.transition |= self.picture.running;
        }
        self.picture.debug = word;
        self.refresh_sample_plan();
        Ok(())
    }
    /// Use this control-port entry when recording mid-line composition changes.
    pub fn write_control_observed<T: LayerSink>(&mut self, word: u16, tap: &mut T) -> Control {
        let event = self.write_control(word);
        if T::ENABLED && event == Control::Register {
            tap.state(self.position(), &self.raster.state.reg, self.cram.bytes());
        }
        event
    }
    fn position(&self) -> Position {
        Position {
            line: self.picture.line,
            h: self.raster.state.h,
        }
    }
    /// Emit one raster dot, servicing its memory slot before palette selection.
    /// The composition timestamps this sample at its start. A returned hack ID
    /// is an observation for the machine's runtime hack log.
    /// # Errors
    /// Unknown clocks, slot phases or memory maps require a model decision.
    pub fn step_video<T: LayerSink>(
        &mut self,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        if self.raster.mode4() {
            self.native_mode4_ready()?;
            let dot = self.native_mode4_dot(tap, read);
            self.tick_pixel();
            return Ok(dot);
        }
        let plan = self.dot_plan()?;
        let dot = self.dot(&plan, hack, tap, read)?;
        self.tick_pixel();
        Ok(dot)
    }

    /// Clock and sample every dot that starts before `until`: for each, the
    /// counters advance to it, its memory slot is serviced and its DAC code
    /// is taken, without advancing to the next edge. `next` is the start of
    /// the first dot. The dot at instant zero is sampled without a tick, as
    /// power-on leaves the counters on it. During disabled legacy-mode boot
    /// only the inactive schedule is needed.
    ///
    /// The register plan is rebuilt at the writes that change it and on
    /// restore. Each run uses one plan; the composition performs CPU
    /// port accesses between calls. The sink sees every dot at its own start,
    /// in order.
    /// # Errors
    /// Returns the first unsupported rendering mode or disabled hypothesis.
    /// The failing dot has been ticked and is not delivered.
    // Keep the dot loop together when plain and profiled sinks are both
    // instantiated. Inlining it into the caller outlines its pixel helpers.
    #[inline(never)]
    pub fn sample_dots<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        if self.raster.mode4() {
            return self.sample_native_mode4(next, until, sink, |_, _| {});
        }
        if sink.wants_palette() {
            return self.sample_palette_dots(hack, next, until, sink);
        }
        if sink.wants_md_transparency() {
            self.sample_spans::<true, S>(hack, next, until, sink)
        } else {
            self.sample_spans::<false, S>(hack, next, until, sink)
        }
    }

    /// Sample the same dot and slot operations with an enabled raster tap.
    /// Use the scalar slot path so each observation has its exact edge.
    /// # Errors
    /// Returns the first unsupported rendering mode or disabled hypothesis.
    #[cold]
    #[inline(never)]
    pub fn sample_dots_raster<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
        emit: &mut dyn FnMut(MdRasterEvent),
    ) -> Result<(), RenderError> {
        if self.raster.mode4() {
            return self.sample_native_mode4(next, until, sink, |ports, tick| {
                if ports.raster.state.h == 0 {
                    emit(MdRasterEvent {
                        tick,
                        beam: ports.raster_beam(),
                        kind: RasterEvent::UnsupportedMode { native_mode4: true },
                    });
                }
            });
        }
        let plan = self.sample_plan.clone();
        let palette = sink.wants_palette();
        let mux = !palette && sink.wants_md_transparency();
        while next < until {
            let mut tap = RasterTap { tick: next, emit };
            let window_latched = next != 0 && self.tick_for(sink, next);
            if window_latched {
                self.raster_event(
                    &mut tap,
                    RasterEvent::WindowLatch {
                        window: self.picture.window,
                    },
                );
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let source = |address| sink.source(address, next);
            let dot = if mux {
                self.dot_with_mux::<true, _>(plan, hack, &mut tap, source)?
            } else {
                self.dot(plan, hack, &mut tap, source)?
            };
            if S::BACKDROP {
                sink.backdrop(self.ld_backdrop(dot.code));
            }
            if palette {
                sink.palette(self.palette_attribution(dot.code));
            }
            self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
            sink.dot(next, &dot);
            next = next.saturating_add(u64::from(dot.period));
        }
        Ok(())
    }

    /// Sample the same dot and slot operations and report the layer records
    /// a presentation compositor needs. Mode 4 has none.
    /// # Errors
    /// Returns the first unsupported rendering mode or disabled hypothesis.
    #[cold]
    #[inline(never)]
    pub fn sample_dots_layers<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
        emit: &mut dyn FnMut(MdLayerEvent<'_>),
    ) -> Result<(), RenderError> {
        if self.raster.mode4() || sink.wants_palette() {
            return self.sample_dots(hack, next, until, sink);
        }
        let plan = self.sample_plan.clone();
        let mux = sink.wants_md_transparency();
        let mut tap = MuxTap(emit);
        while next < until {
            if next != 0 {
                self.tick_for(sink, next);
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let source = |address| sink.source(address, next);
            let dot = if mux {
                self.dot_with_mux::<true, _>(plan, hack, &mut tap, source)?
            } else {
                self.dot(plan, hack, &mut tap, source)?
            };
            if S::BACKDROP {
                sink.backdrop(self.ld_backdrop(dot.code));
            }
            self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
            sink.dot(next, &dot);
            next = next.saturating_add(u64::from(dot.period));
        }
        Ok(())
    }

    fn sample_spans<const MUX: bool, S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let plan = self.sample_plan.clone();
        while next < until {
            if next != 0 {
                self.tick_for(sink, next);
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let h = self.raster.state.h;
            let x = h.wrapping_sub(PICTURE_START);
            let period = u64::from(plan.timing.picture_period);
            // Inside this interval H advances linearly, with no window latch,
            // V increment, sprite scan, tail hold or phase-3 sprite writes.
            let group = x % 8 == 0 && x < plan.timing.width - 32 && until - next > 7 * period;
            if S::SPANS
                && hack == VideoHacks::DEFAULT
                && (until - next > period || sink.wants_codes())
                && (4..PICTURE_START + plan.timing.width - 32).contains(&h)
                && let Some(size) = self.plane_size
            {
                let mut left = PICTURE_START + plan.timing.width - 32 - h;
                if sink.wants_codes()
                    && self.line_active
                    && self.picture.debug == 0
                    && self.group_palette_stable()
                {
                    if x < plan.timing.width - 32 {
                        let clocks = until - next - 1;
                        let budget = 1 + if period == 24 {
                            clocks / 24
                        } else {
                            clocks / 30
                        };
                        let count = if group {
                            let groups = (left / 8)
                                .min(4)
                                .min(u16::try_from(budget / 8).unwrap_or(4));
                            self.sample_groups::<MUX, _>(plan, next, groups, size, sink)?;
                            groups * 8
                        } else {
                            let count = (8 - x % 8).min(u16::try_from(budget).unwrap_or(8));
                            self.sample_edge::<MUX, _>(plan, next, count, size, sink)?;
                            count
                        };
                        next = next.saturating_add(u64::from(count) * period);
                        continue;
                    }
                    left = left.min(PICTURE_START - h);
                }
                if until - next > period {
                    let budget = (until - next - 1).min(31 * period);
                    let count = if period == 24 {
                        budget / 24
                    } else {
                        budget / 30
                    } + 1;
                    let count = usize::from(left).min(usize::try_from(count).unwrap_or(32));
                    self.sample_interior::<MUX, _>(plan, next, count, sink)?;
                    next = next.saturating_add(count as u64 * period);
                    continue;
                }
            }
            if S::SPANS && hack == VideoHacks::DEFAULT && self.plane_size.is_some() {
                let (limit, clocks) = plan.timing.tail_runs[usize::from(h)];
                if limit > 1 && until - next > u64::from(clocks) {
                    let count = limit.min(
                        u8::try_from(1 + (until - next - 1) / u64::from(clocks)).unwrap_or(u8::MAX),
                    );
                    self.sample_tail::<MUX, _>(plan, next, usize::from(count), clocks, sink)?;
                    next = next.saturating_add(u64::from(count) * u64::from(clocks));
                    continue;
                }
            }
            if group
                && self.count == 0
                && !self.prefetch
                && self.dma.phase == super::DmaPhase::Idle
                && self.dma.startup == 0
                && self.picture.dot_delay == 0
                && self.picture.dot_pixels == 0
                && self.picture.debug == 0
                && let Some(size) = self.plane_size
            {
                self.sample_tile::<MUX, _>(plan, hack, next, x, size, sink)?;
                next = next.saturating_add(8 * period);
            } else {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.scalar += 1);
                let dot = self.dot_with_mux::<MUX, _>(plan, hack, &mut (), |address| {
                    sink.source(address, next)
                })?;
                if S::BACKDROP {
                    sink.backdrop(self.ld_backdrop(dot.code));
                }
                self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
                sink.dot(next, &dot);
                next = next.saturating_add(u64::from(dot.period));
            }
        }
        Ok(())
    }

    #[cold]
    fn sample_native_mode4(
        &mut self,
        mut next: u64,
        until: u64,
        sink: &mut impl DotSink,
        mut observe: impl FnMut(&Self, u64),
    ) -> Result<(), RenderError> {
        if next >= until {
            return Ok(());
        }
        if next != 0 {
            self.tick_for(sink, next);
        }
        self.native_mode4_ready()?;
        loop {
            observe(self, next);
            self.native_mode4_slot(|address| sink.source(address, next));
            self.emit_mode4_dot(next, VideoHacks::STRICT, sink);
            next = next.saturating_add(u64::from(super::pbc::DOT_TICKS));
            if next >= until {
                return Ok(());
            }
            self.tick_for(sink, next);
        }
    }

    /// Debug-register effects are only modelled for Mode 5.
    pub(crate) const fn native_mode4_ready(&self) -> Result<(), RenderError> {
        if self.picture.debug != 0 {
            return Err(RenderError::DebugMode);
        }
        Ok(())
    }

    pub(crate) fn native_mode4_dot<T: LayerSink>(
        &mut self,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> VideoDot {
        self.native_mode4_slot(read);
        let (dot, _, _) = self.mode4_output(VideoHacks::STRICT);
        if T::ENABLED {
            tap.native(
                Position {
                    line: dot.line,
                    h: self.raster.state.h,
                },
                dot.code,
            );
        }
        dot
    }

    // Full palette attribution also reports gain and the winning layer.
    fn sample_palette_dots<S: DotSink>(
        &mut self,
        hack: VideoHacks,
        mut next: u64,
        until: u64,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let plan = self.sample_plan.clone();
        while next < until {
            if next != 0 {
                self.tick_for(sink, next);
            }
            let plan = plan.as_ref().map_err(|e| *e)?;
            let dot = self.dot(plan, hack, &mut (), |address| sink.source(address, next))?;
            if S::BACKDROP {
                sink.backdrop(self.ld_backdrop(dot.code));
            }
            sink.palette(self.palette_attribution(dot.code));
            self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
            sink.dot(next, &dot);
            next = next.saturating_add(u64::from(dot.period));
        }
        Ok(())
    }

    pub(super) fn pbc_render_mode5(
        &mut self,
        at: u64,
        hacks: VideoHacks,
        sink: &mut impl DotSink,
    ) -> Result<(), RenderError> {
        let plan = self.dot_plan()?;
        let dot = self.dot(&plan, hacks, &mut (), |_| None)?;
        sink.palette(self.palette_attribution(dot.code));
        self.observe_backdrop(sink, core::slice::from_ref(&dot.code));
        sink.dot(at, &dot);
        Ok(())
    }

    pub(super) fn emit_mode4_dot<S: DotSink>(&mut self, at: u64, hack: VideoHacks, sink: &mut S) {
        let (mut dot, palette, different) = self.mode4_output(hack);
        if S::BACKDROP {
            sink.backdrop(palette.0 & 256 != 0);
        }
        sink.palette(palette);
        if sink.wants_md_transparency() && palette.0 & 0x20f == 0x200 {
            dot.code.0 |= PixelCode::MD_TRANSPARENT;
        }
        if different && sink.wants_backdrop() {
            sink.non_backdrop();
        }
        sink.dot(at, &dot);
    }

    fn mode4_output(&mut self, hack: VideoHacks) -> (VideoDot, PixelCode, bool) {
        use super::pbc::{self, HEIGHT};
        let s = &self.raster.state;
        let region = self.raster.config.region;
        let line = self.mode4_output_line();
        let h = s.h;
        // The borders and the blanking move with the picture.
        let start = self.mode4_picture_start();
        let border = H32_TIMING.border_start + start - PICTURE_START;
        let x = h.wrapping_sub(start);
        let mode4 = self.raster.mode4();
        let physical = pbc::physical_row(region, line);
        let blank = !mode4
            || crate::sms::vertical_blank(HEIGHT, region == crate::Region::Pal).contains(&physical)
            || h < border
            || h >= start + 256 + 14;
        let backdrop = crate::sms::render::backdrop_index(&s.reg);
        let active =
            line < HEIGHT && x < 256 && s.reg[1] & 0x40 != 0 && (x >= 8 || s.reg[0] & 0x20 == 0);
        let (code, palette, different) = if blank {
            (PixelCode(1 << 18), PixelCode(0), false)
        } else {
            let index = active.then(|| self.mode4_pixel(x));
            let winner = index.unwrap_or(backdrop);
            let colour = self.mode4_colour(winner);
            (
                PixelCode(PixelCode::MD_MODE4 | u32::from(colour)),
                attributed_palette(winner, 0, index.is_none()),
                colour != self.mode4_colour(backdrop),
            )
        };
        (
            VideoDot {
                code,
                line,
                period: pbc::DOT_TICKS,
                hack,
            },
            palette,
            different,
        )
    }

    /// The converter keeps the Mode 5 origin.
    const fn mode4_picture_start(&self) -> u16 {
        if self.pbc.is_some() {
            PICTURE_START
        } else {
            crate::mode4::NATIVE_PICTURE_START
        }
    }

    fn mode4_colour(&self, index: u8) -> u16 {
        let word = self.palette[usize::from(index)];
        if self.pbc.is_some() {
            // Compatibility byte writes already expand RGB222 into the DAC lanes.
            word
        } else {
            // Native CRAM word layout bbg-grr- (MD VDP spec, Mode 4).
            (word & 6) | ((word & 8) << 2) | ((word & 0x20) << 1) | ((word & 0xc0) << 3)
        }
    }

    // crates/top-core/src/mld/video.rs note 5: CRAM dots and generated fill key as backdrop.
    // No DAC signal has no marker.
    fn ld_backdrop(&self, code: PixelCode) -> bool {
        code.0 & (1 << 18) == 0
            && (self.picture.dot_pixels != 0 || self.palette_attribution(code).0 & 256 != 0)
    }

    /// Low six bits: CRAM index; 6–7: gain; 8: backdrop; 9: valid.
    /// Blanking and bus-driven CRAM dots have no palette winner.
    fn palette_attribution(&self, code: PixelCode) -> PixelCode {
        if code.0 & (1 << 18) != 0 || self.picture.dot_pixels != 0 {
            return PixelCode(0);
        }
        let x = self.raster.state.h.wrapping_sub(PICTURE_START);
        let active = x < self.raster.width().pixels() && self.line_active;
        let (index, gain) = self.colour_index(x, active);
        let backdrop = if active && !(x < 8 && self.raster.state.reg[0] & 32 != 0) {
            let lane = usize::from(x);
            let plane_a = self.picture.planes[0][lane & 63];
            let plane_b = self.picture.planes[1][lane & 63];
            let sprite = self.picture.shift[lane & 7];
            backdrop_wins(plane_a, plane_b, sprite, self.raster.state.reg[12] & 8 != 0)
        } else {
            true
        };
        attributed_palette(index, gain, backdrop)
    }

    #[inline]
    fn group_palette_stable(&self) -> bool {
        self.dma.phase == super::DmaPhase::Idle
            && self.picture.dot_delay == 0
            && self.picture.dot_pixels == 0
            && self.fifo[..usize::from(self.count)]
                .iter()
                .all(|entry| entry.code & 15 != 3)
    }

    fn sample_tail<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: usize,
        period: u16,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.tail += 1);
        let program = self.line_program;
        let width = self.raster.width();
        let (tail, cap) = if width == Width::H40 {
            (175, 20)
        } else {
            (143, 16)
        };
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let output = sink.wants_codes();
        let mut codes = [PixelCode(1 << 18); 32];
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        for (i, code) in codes[..count].iter_mut().enumerate() {
            if i != 0 {
                self.raster.state.h += 1;
                self.tick_dac();
            }
            if i + 1 == count {
                observed = observed.union(self.dynamic_hypothesis(None, blank));
            }
            let h = self.raster.state.h;
            let slot = plan.timing.dots[usize::from(h)].0;
            if slot != NO_SLOT {
                let op = program[usize::from(slot)];
                if op.latch {
                    #[cfg(feature = "span-coverage")]
                    crate::span_coverage::record(|hits| hits.tail_latch += 1);
                    self.line_events(slot, width, tail, op.column, &mut ());
                }
                if op.scan && self.picture.debug & 0x4000 == 0 {
                    #[cfg(feature = "span-coverage")]
                    crate::span_coverage::record(|hits| hits.tail_scan += 1);
                    self.scan(cap, &mut ());
                }
                self.fetch_slot::<false, _>(slot, width, op.column, op.access, &mut ())?;
                self.service_bus_slot(op.access, |addr| {
                    sink.source(addr, at.saturating_add(i as u64 * u64::from(period)))
                });
            }
            // Tail sprite pattern fetches and shifts share the same buffer.
            if h < PICTURE_START + plan.timing.width + 14
                && (output || h < PICTURE_START + plan.timing.width)
            {
                *code = self.pixel::<MUX>(plan);
                self.observe_backdrop(sink, core::slice::from_ref(code));
            }
            if S::BACKDROP && output {
                sink.backdrop(self.ld_backdrop(*code));
            }
        }
        self.picture.running = true;
        sink.span(
            at,
            line,
            period,
            observed,
            count,
            &codes[..if output { count } else { 0 }],
        );
        Ok(())
    }

    /// Before the tail the line schedule stays in one column, and no
    /// interrupt or hold release can precede the next possible source beat.
    /// A full FIFO needs an external destination slot first. With space,
    /// even a plane fetch can take the source beat.
    pub(super) fn bus_dma_distance(&self) -> Option<(u64, u64)> {
        let plan = self.sample_plan.as_ref().ok()?;
        let h = self.raster.state.h;
        if !(3..PICTURE_START + plan.timing.width - 32).contains(&h) {
            return None;
        }
        let distance =
            if self.count == 4 && matches!(self.line_schedule, Line::Active | Line::LastActive) {
                plan.timing.next_external[usize::from(h)]
            } else {
                1 + (h & 1) as u8
            };
        #[cfg(feature = "span-coverage")]
        if distance > 1 {
            crate::span_coverage::record(|hits| {
                if self.count == 4 && distance > 2 {
                    hits.dma_full += 1;
                } else if self.count < 4 {
                    hits.dma_space += 1;
                }
            });
        }
        Some((
            u64::from(distance),
            u64::from(plan.timing.picture_period / 3),
        ))
    }

    /// One constant-period run before the window latch, HINT and sprite tail.
    /// Slots remain interleaved with pixels: CRAM writes can change both the
    /// palette and the delayed DAC dot, and a pattern fetch can change a plane.
    #[allow(clippy::too_many_lines)] // Keep the VDP slot, pixel and optional winner in the same loop.
    fn sample_interior<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: usize,
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let period = plan.timing.picture_period;
        let output = sink.wants_codes();
        let first = self.raster.state.h;
        let last = first + u16::try_from(count - 1).expect("span fits in H");
        let blank_run = blank || last < plan.timing.border_start;
        let border_run = !blank_run
            && first >= plan.timing.border_start
            && (!self.line_active || last < PICTURE_START)
            && self.picture.debug == 0
            && self.picture.dot_pixels == 0
            && self.picture.dot_delay == 0
            && self.count == 0
            && !self.bus_request();
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| {
            hits.with_output += u64::from(output);
            hits.without_output += u64::from(!output);
            hits.short += u64::from(count < 8);
            hits.blank += u64::from(blank_run && output);
            hits.border += u64::from(border_run && output);
            hits.queued += u64::from(self.count != 0);
        });
        let fill = if output && border_run {
            self.palette_code::<MUX>(self.raster.state.reg[7] & 63, 0)
        } else {
            PixelCode(1 << 18)
        };
        let mut codes = [fill; 32];
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        let pixels = output && !blank_run && !border_run;
        if S::BACKDROP && output && !pixels {
            for _ in 0..count {
                sink.backdrop(border_run);
            }
        }
        // An interior slot can fetch sprite attributes, but cannot write the
        // sprite pixel buffer. When the mixer is idle, visit only load/clear
        // positions, independently of plane fetches.
        if !pixels && (self.line_active || (line == 511 && self.raster.state.reg[1] & 64 != 0)) {
            let start = first.max(PICTURE_START) - PICTURE_START;
            let end = last.saturating_sub(PICTURE_START);
            if last >= PICTURE_START {
                for group in (start & !7..=end).step_by(8) {
                    if group >= start {
                        self.shift_sprites(usize::from(group), usize::from(plan.timing.width));
                    }
                    if (start..=end).contains(&(group + 6)) {
                        self.shift_sprites(usize::from(group + 6), usize::from(plan.timing.width));
                    }
                }
            }
        }
        let quiet_bus = self.count == 0
            && !self.prefetch
            && self.dma.phase == super::DmaPhase::Idle
            && self.dma.startup == 0;
        let width = self.raster.width();
        let program = self.line_program;
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.program += 1);
        if !pixels && quiet_bus && self.picture.dot_delay == 0 && self.picture.dot_pixels == 0 {
            #[cfg(feature = "span-coverage")]
            crate::span_coverage::record(|hits| hits.quiet_slots += 1);
            // Neither DAC delays nor FIFO/DMA state need intermediate ticks.
            // Every odd H owns a slot throughout this horizontal interval.
            for h in (first | 1..=last).step_by(2) {
                let slot = plan.timing.dots[usize::from(h)].0;
                let access = program[usize::from(slot)].access;
                self.fetch_slot::<false, _>(slot, width, self.line_schedule, access, &mut ())?;
                self.dma.after_refresh = access == Access::Refresh;
            }
            self.raster.state.h = last;
        } else {
            let mut time = at;
            for (i, code) in codes[..count].iter_mut().enumerate() {
                if i != 0 {
                    self.raster.state.h += 1;
                    self.tick_dac();
                }
                if i + 1 == count {
                    observed = observed.union(self.dynamic_hypothesis(None, blank));
                }
                let h = self.raster.state.h;
                let slot = plan.timing.dots[usize::from(h)].0;
                if slot != NO_SLOT {
                    let access = program[usize::from(slot)].access;
                    self.fetch_slot::<false, _>(slot, width, self.line_schedule, access, &mut ())?;
                    self.service_bus_slot(access, |addr| sink.source(addr, time));
                }
                if pixels {
                    *code = self.pixel::<MUX>(plan);
                    if S::BACKDROP {
                        sink.backdrop(self.ld_backdrop(*code));
                    }
                    self.observe_backdrop(sink, core::slice::from_ref(code));
                }
                time = time.saturating_add(u64::from(period));
            }
        }
        self.picture.running = true;
        sink.span(
            at,
            line,
            period,
            observed,
            count,
            &codes[..if output { count } else { 0 }],
        );
        Ok(())
    }

    /// Sample a complete shift-register group in the interior of the line.
    /// There are four fetch slots. Capture the plane ring at the corresponding
    /// dots, including when a window sliver overwrites part of the current row.
    fn sample_tile<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        at: u64,
        x: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = self.dynamic_hypothesis(None, blank);
        observed.require(hack)?;
        let mut codes = [PixelCode(0); 8];
        let mask = self.tile_codes::<false, MUX, S>(plan, x, size, &mut observed, &mut codes)?;
        if S::BACKDROP {
            for i in 0..8 {
                sink.backdrop(mask & (1 << i) != 0);
            }
        }
        let period = plan.timing.picture_period;
        let mut time = at;
        self.observe_backdrop(sink, &codes);
        for code in codes {
            if time != at {
                self.raster.state.h += 1;
                sink.ticked(&self.raster, time);
            }
            sink.dot(
                time,
                &VideoDot {
                    code,
                    line,
                    period,
                    hack: observed,
                },
            );
            time = time.saturating_add(u64::from(period));
        }
        Ok(())
    }

    /// Compose only the lanes before the cut. The next call samples the
    /// registers, palette and plane ring again after any intervening port write.
    fn sample_edge<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        count: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = plan.hypothesis.union(self.dynamic_hypothesis(None, blank));
        let x = self.raster.state.h - PICTURE_START;
        let start = usize::from(x & 7);
        let lanes = start..start + usize::from(count);
        let width = usize::from(plan.timing.width);
        if start == 0 {
            self.shift_sprites(usize::from(x), width);
        }
        let planes = self.tile_planes::<true>(plan, x, size, &mut observed, lanes.clone())?;
        if lanes.contains(&6) {
            self.shift_sprites(usize::from(x & !7) + 6, width);
        }
        let back = self.raster.state.reg[7] & 63;
        let sh = self.raster.state.reg[12] & 8 != 0;
        let mut codes = [PixelCode(0); 8];
        if S::BACKDROP {
            for i in lanes.clone() {
                sink.backdrop(
                    !blank
                        && (x < 8 && self.raster.state.reg[0] & 32 != 0
                            || backdrop_wins(
                                planes[0][i],
                                planes[1][i],
                                self.picture.shift[i],
                                sh,
                            )),
                );
            }
        }
        let dest = &mut codes[..usize::from(count)];
        if blank {
            dest.fill(PixelCode(1 << 18));
        } else if x < 8 && self.raster.state.reg[0] & 32 != 0 {
            dest.fill(self.palette_code::<MUX>(back, 0));
        } else if sh {
            for (code, i) in dest.iter_mut().zip(lanes) {
                let (index, gain) = mix(
                    planes[0][i],
                    planes[1][i],
                    self.picture.shift[i],
                    back,
                    true,
                );
                *code = self.palette_code::<MUX>(index, gain);
            }
        } else {
            let indices = mix_group(planes, self.picture.shift, back);
            for (code, &index) in dest.iter_mut().zip(&indices[lanes]) {
                *code = self.palette_code::<MUX>(index, 0);
            }
        }
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| hits.edge_dots += u64::from(count));
        self.picture.running = true;
        self.raster.state.h += count - 1;
        self.observe_backdrop(sink, dest);
        sink.span(
            at,
            line,
            plan.timing.picture_period,
            observed,
            usize::from(count),
            dest,
        );
        Ok(())
    }

    fn sample_groups<const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        at: u64,
        groups: u16,
        size: (u16, u16),
        sink: &mut S,
    ) -> Result<(), RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let mut observed = self.dynamic_hypothesis(None, blank);
        let first = self.raster.state.h;
        let count = usize::from(groups) * 8;
        let mut local = [PixelCode(0); 32];
        let mut flags = 0u32;
        let direct = sink.group_buffer(count);
        let buffered = direct.is_some();
        let dest = direct.unwrap_or(&mut local[..count]);
        #[cfg(feature = "span-coverage")]
        crate::span_coverage::record(|hits| {
            hits.multi_group += u64::from(groups > 1);
            hits.direct_groups += u64::from(buffered);
        });
        for (i, row) in (0..groups).zip(dest.chunks_exact_mut(8)) {
            self.raster.state.h = first + 8 * i;
            observed = observed.union(self.dynamic_hypothesis(None, blank));
            let mask = self.tile_codes::<true, MUX, S>(
                plan,
                self.raster.state.h - PICTURE_START,
                size,
                &mut observed,
                row.try_into().expect("chunk of eight codes"),
            )?;
            if S::BACKDROP {
                flags |= u32::from(mask) << (i * 8);
            }
        }
        if S::BACKDROP {
            for i in 0..count {
                sink.backdrop(flags & (1 << i) != 0);
            }
        }
        self.raster.state.h += 7;
        if !buffered {
            self.observe_backdrop(sink, &local[..count]);
        }
        sink.span(
            at,
            line,
            plan.timing.picture_period,
            observed,
            count,
            if buffered { &[] } else { &local[..count] },
        );
        Ok(())
    }

    fn tile_codes<const GROUP: bool, const MUX: bool, S: DotSink>(
        &mut self,
        plan: &DotPlan,
        x: u16,
        size: (u16, u16),
        observed: &mut VideoHacks,
        codes: &mut [PixelCode; 8],
    ) -> Result<u8, RenderError> {
        let line = self.picture.line;
        let blank = plan.vblank.contains(&line);
        let display = self.raster.state.reg[1] & 64 != 0;
        let active = self.line_active;
        let shift = active || (display && line == 511);
        if shift {
            self.shift_sprites(usize::from(x), usize::from(plan.timing.width));
        }
        let planes = self.tile_planes::<GROUP>(plan, x, size, observed, 0..8)?;
        if shift {
            self.shift_sprites(usize::from(x) + 6, usize::from(plan.timing.width));
        }
        self.picture.running = true;
        let back = self.raster.state.reg[7] & 63;
        let sh = self.raster.state.reg[12] & 8 != 0;
        let mut mask = 0;
        if S::BACKDROP && !blank {
            for (i, &sprite) in self.picture.shift[..8].iter().enumerate() {
                let back = !active
                    || x == 0 && self.raster.state.reg[0] & 32 != 0
                    || backdrop_wins(planes[0][i], planes[1][i], sprite, sh);
                mask |= u8::from(back) << i;
            }
        }
        let compose = |i: usize| {
            if blank {
                return PixelCode(1 << 18);
            }
            let (index, gain) = if active && !(x == 0 && self.raster.state.reg[0] & 32 != 0) {
                mix(planes[0][i], planes[1][i], self.picture.shift[i], back, sh)
            } else {
                (back, 0)
            };
            if GROUP {
                return self.palette_code::<MUX>(index, gain);
            }
            let address = usize::from(index) * 2;
            let cram = self.cram.bytes();
            PixelCode(
                u32::from(u16::from_be_bytes([cram[address], cram[address + 1]]) & 0xeee)
                    | gain << 16
                    | md_transparency::<MUX>(index),
            )
        };
        if GROUP {
            #[cfg(feature = "span-coverage")]
            crate::span_coverage::record(|hits| hits.group += 1);
            if sh || blank || x == 0 && self.raster.state.reg[0] & 32 != 0 {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.gain_or_blank += 1);
                *codes = core::array::from_fn(compose);
            } else {
                #[cfg(feature = "span-coverage")]
                crate::span_coverage::record(|hits| hits.packed += 1);
                let indices = mix_group(planes, self.picture.shift, back);
                *codes = core::array::from_fn(|i| self.palette_code::<MUX>(indices[i], 0));
            }
            return Ok(mask);
        }
        *codes = core::array::from_fn(compose);
        Ok(mask)
    }

    fn tile_planes<const GROUP: bool>(
        &mut self,
        plan: &DotPlan,
        x: u16,
        size: (u16, u16),
        observed: &mut VideoHacks,
        lanes: core::ops::Range<usize>,
    ) -> Result<[[u8; 8]; 2], RenderError> {
        let group_h = usize::from(self.raster.state.h) - lanes.start;
        let width = self.raster.width();
        let program = self.line_program;
        let mut planes = [[0; 8]; 2];
        let offset = usize::from(x & 0x38);
        for (plane, row) in planes.iter_mut().enumerate() {
            row.copy_from_slice(&self.picture.planes[plane][offset..offset + 8]);
        }
        let bus = GROUP && (self.count != 0 || self.prefetch || self.dma.startup != 0);
        #[cfg(feature = "span-coverage")]
        if bus {
            crate::span_coverage::record(|hits| hits.group_bus += 1);
        }
        for i in (lanes.start | 1..lanes.end).step_by(2) {
            let slot = plan.timing.dots[group_h + i].0;
            let access = if GROUP {
                program[usize::from(slot)].access
            } else {
                width
                    .access(slot, self.line_schedule)
                    .ok_or(RenderError::Slot)?
            };
            match access {
                Access::NameA => self.names(0, (slot - 5) / 8, size, &mut ()),
                Access::NameB => self.names(1, (slot - 9) / 8, size, &mut ()),
                a @ (Access::PatternA | Access::PatternB) => {
                    let plane = usize::from(a == Access::PatternB);
                    self.plane_row(plane, slot, &mut ());
                    planes[plane][i..]
                        .copy_from_slice(&self.picture.planes[plane][offset + i..offset + 8]);
                }
                Access::SpriteAttributes => self.sprite_attr(slot, &mut ()),
                _ => (),
            }
            if bus {
                if i + 1 == lanes.end {
                    *observed = observed.union(
                        self.dynamic_hypothesis(None, plan.vblank.contains(&self.picture.line)),
                    );
                }
                self.service_bus_slot(access, |_| None);
                if i + 2 == lanes.end {
                    // The last lane is slotless. It observes the preceding drain.
                    *observed = observed.union(
                        self.dynamic_hypothesis(None, plan.vblank.contains(&self.picture.line)),
                    );
                }
            } else {
                self.dma.after_refresh = access == Access::Refresh;
            }
        }
        Ok(planes)
    }
    /// Nominal active area at the current mode, in reference ticks from the
    /// captured scanline origin (slot zero) and raster counters from row zero.
    #[must_use]
    pub fn active_area(&self) -> (core::ops::Range<u16>, u16) {
        if self.pbc_fixed_raster() || self.raster.mode4() {
            let start = H32_TIMING.active_offset;
            return (
                start..start + 256 * H32_TIMING.picture_period,
                super::pbc::HEIGHT,
            );
        }
        let timing = self.raster.horizontal_timing();
        let start = timing.active_offset;
        let end = start + timing.width * timing.picture_period;
        (start..end, self.raster.active_lines())
    }

    /// Relative phase of the current progressive dot, in reference ticks.
    #[must_use]
    pub fn progressive_phase(&self) -> Option<(u64, u64, bool)> {
        self.raster.progressive_phase()
    }

    /// Gun coordinates use the next active DAC dot on the current line.
    #[must_use]
    pub fn beam_position(&self) -> Option<(u16, u16)> {
        let w = self.raster.width();
        let h = self.raster.state.h;
        if self.raster.mode4() {
            let x = h.checked_sub(self.mode4_picture_start())?;
            let y = self.mode4_output_line();
            return (x < 256 && y < super::pbc::HEIGHT && self.raster.state.reg[1] & 64 != 0)
                .then_some((x, y));
        }
        let x = h.checked_sub(PICTURE_START)?;
        let y = self.picture.line;
        (x < w.pixels() && self.raster.state.reg[1] & 64 != 0 && self.raster.picture_active(y))
            .then_some((x, y))
    }
    /// The checks and tables that depend only on registers 0–18 and the debug
    /// word. None of these change inside a
    /// `render_until` call: only CPU port writes reach them, between calls.
    pub(crate) fn dot_plan(&self) -> Result<DotPlan, RenderError> {
        self.make_dot_plan(false)
    }

    pub(super) fn refresh_sample_plan(&mut self) {
        self.sample_plan = self.make_dot_plan(self.raster.state.reg[1] & 64 == 0);
    }

    fn make_dot_plan(&self, blank_boot: bool) -> Result<DotPlan, RenderError> {
        if self.picture.debug & 0x803f != 0 && self.raster.state.reg[1] & 0x84 != 4 {
            return Err(RenderError::DebugMode);
        }
        if self.raster.state.reg[1] & 4 == 0 && !blank_boot {
            return Err(RenderError::LegacySchedule);
        }
        let timing = match self.raster.state.reg[12] & 0x81 {
            0 => &H32_TIMING,
            1 => &H40_FAST_TIMING,
            0x81 => &H40_TIMING,
            _ => return Err(RenderError::UnknownClock),
        };
        Ok(DotPlan {
            timing,
            vblank: self.vblank_range(),
            hypothesis: self.fixed_hypothesis(),
        })
    }
    /// One dot under a plan from `dot_plan` taken since the last port write.
    #[inline]
    pub(crate) fn dot<T: LayerSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        self.dot_with_mux::<false, T>(plan, hack, tap, read)
    }

    #[inline]
    fn dot_with_mux<const MUX: bool, T: LayerSink>(
        &mut self,
        plan: &DotPlan,
        hack: VideoHacks,
        tap: &mut T,
        read: impl FnOnce(u32) -> Option<u16>,
    ) -> Result<VideoDot, RenderError> {
        let h = usize::from(self.raster.state.h & 511);
        let (raw_slot, period) = plan.timing.dots[h];
        let slot = Some(raw_slot).filter(|&s| s != NO_SLOT);
        let raster_line = if slot == Some(0) {
            self.raster.state.v
        } else {
            self.picture.line
        };
        let observed = plan
            .hypothesis
            .union(self.dynamic_hypothesis(slot, plan.vblank.contains(&raster_line)));
        observed.require(hack)?;
        if let Some(s) = slot {
            self.service_render_slot(s, tap, read)?;
        }
        self.picture.running = true;
        let line = self.picture.line;
        let code = if T::ENABLED {
            let pos = self.position();
            let dot = self.picture.dot_pixels != 0;
            if slot == Some(0) || dot {
                tap.state(pos, &self.raster.state.reg, self.cram.bytes());
            }
            let x = self.raster.state.h.wrapping_sub(PICTURE_START);
            let sliver = x < plan.timing.width
                && x >= self.picture.sliver_x
                && x - self.picture.sliver_x < (self.picture.scroll[0] & 15);
            let native = sliver
                || dot
                || self.picture.dot_delay != 0
                || self.raster.state.reg[1] & 64 == 0
                || self.picture.debug & 0x1c0 != 0;
            let sample = self.pixel::<MUX>(plan);
            if native {
                tap.native(pos, sample);
            } else if x < plan.timing.width
                && self.line_active
                && !plan.vblank.contains(&line)
                && !(x < 8 && self.raster.state.reg[0] & 32 != 0)
            {
                let column = usize::from(x);
                tap.mux(MuxDot {
                    at: pos,
                    x,
                    columns: plan.timing.width,
                    plane_a: self.picture.planes[0][column & 63],
                    plane_b: self.picture.planes[1][column & 63],
                    sprite: self.picture.shift[column & 7],
                    backdrop: self.raster.state.reg[7] & 63,
                    shadow_highlight: self.raster.state.reg[12] & 8 != 0,
                    code: sample,
                });
            }
            sample
        } else {
            self.pixel::<MUX>(plan)
        };
        Ok(VideoDot {
            code,
            line,
            period,
            hack: observed,
        })
    }

    fn hold_tail(&mut self, w: Width) {
        if self.picture.debug & 0x2000 == 0 {
            let end = usize::from(w.pixels());
            let rest = &mut self.picture.pixels[end - HELD..end];
            self.picture.held.copy_from_slice(rest);
            rest.fill(0);
            self.picture.holding = true;
        }
    }
    /// Phase 4: load a group of eight into the shift register on its first
    /// pixel and clear it on its seventh.
    #[inline]
    fn shift_sprites(&mut self, x: usize, width: usize) {
        let group = x & !7;
        let cells = if self.picture.holding && group >= width - HELD {
            let g = group + HELD - width;
            &mut self.picture.held[g..g + 8]
        } else {
            &mut self.picture.pixels[group..group + 8]
        };
        if x % 8 == 0 {
            self.picture.shift.copy_from_slice(cells);
        }
        if x % 8 == 6 && self.picture.debug & 0x2000 == 0 {
            cells.fill(0);
        }
    }
    /// Drive the current DAC sample and advance exactly one pixel edge.
    #[cfg(test)]
    fn render_pixel(&mut self) -> PixelCode {
        let plan = self.dot_plan();
        let code = self.pixel::<false>(&plan.expect("test planes use a renderable mode"));
        self.tick_pixel();
        code
    }
    #[inline]
    fn pixel<const MUX: bool>(&mut self, plan: &DotPlan) -> PixelCode {
        let h = self.raster.state.h;
        let (left, width) = (PICTURE_START, plan.timing.width);
        let x = h.wrapping_sub(left);
        let line = self.picture.line;
        let display = self.raster.state.reg[1] & 64 != 0;
        let active = x < width && self.line_active;
        // Phase 4 (shift out and clear) runs on every line outside vertical
        // blank. V blank clears on 0x1FE→0x1FF, so line 511 clears what
        // phase 3 left for the first blank line before line 0 composites;
        // the border hides it (crates/top-vdp/src/lib.rs § Sprites, phase 4; § Vertical counter).
        // Only the first and seventh pixel of a group touch the buffer.
        if matches!(x & 7, 0 | 6) && (active || (display && x < width && line == 511)) {
            self.shift_sprites(usize::from(x), usize::from(width));
        }
        // Blanking wins over everything after it, CRAM dots included.
        let out = if plan.vblank.contains(&line)
            || h < plan.timing.border_start
            || h >= left + width + 14
        {
            1 << 18
        } else if self.picture.dot_pixels != 0 {
            u32::from(self.picture.dot)
        } else {
            let (index, gain) = self.colour_index(x, active);
            let address = 2 * usize::from(index & 63);
            let colour = if self.picture.dot_delay != 0
                && address == usize::from(self.picture.pending_address)
            {
                self.picture.previous_colour
            } else {
                let cram = &self.cram.bytes()[address..address + 2];
                u16::from_be_bytes([cram[0], cram[1]])
            };
            u32::from(colour & 0xeee) | gain << 16 | md_transparency::<MUX>(index)
        };
        PixelCode(out)
    }

    #[inline]
    fn palette_code<const MUX: bool>(&self, index: u8, gain: u32) -> PixelCode {
        PixelCode(
            u32::from(self.palette[usize::from(index)])
                | gain << 16
                | md_transparency::<MUX>(index),
        )
    }
    #[inline]
    fn backdrop_code(&self) -> PixelCode {
        let index = usize::from(self.raster.state.reg[7] & 63);
        let colour = if self.picture.dot_delay != 0
            && index * 2 == usize::from(self.picture.pending_address)
        {
            self.picture.previous_colour & 0xeee
        } else {
            self.palette[index]
        };
        PixelCode(u32::from(colour))
    }

    #[inline]
    fn observe_backdrop(&self, sink: &mut impl DotSink, codes: &[PixelCode]) {
        if sink.wants_backdrop()
            && contains_non_backdrop(
                codes,
                self.backdrop_code(),
                self.raster.state.reg[12] & 8 != 0,
            )
        {
            sink.non_backdrop();
        }
    }

    /// The CRAM index and gain of an unblanked dot.
    #[inline]
    fn colour_index(&self, x: u16, active: bool) -> (u8, u32) {
        let r = &self.raster.state.reg;
        let backdrop = r[7] & 63;
        let i = usize::from(x);
        let picture = active && !(x < 8 && r[0] & 32 != 0);
        let (plane_a, plane_b, sprite) = (
            self.picture.planes[0][i & 63],
            self.picture.planes[1][i & 63],
            self.picture.shift[i & 7],
        );
        let sh = r[12] & 8 != 0;
        let (index, gain) = if picture {
            mix(plane_a, plane_b, sprite, backdrop, sh)
        } else {
            (backdrop, 0)
        };
        if self.picture.debug & 0x1c0 != 0 && r[1] & 64 != 0 {
            let selected = match (self.picture.debug >> 7) & 3 {
                1 => sprite & 63,
                2 => plane_a & 63,
                3 => plane_b & 63,
                _ => backdrop,
            };
            // The backdrop takes no part in the AND.
            if self.picture.debug & 64 != 0
                || !picture
                || backdrop_wins(plane_a, plane_b, sprite, sh)
            {
                (selected, gain)
            } else {
                (index & selected, gain)
            }
        } else {
            (index, gain)
        }
    }
}

/// Select the normal-mode winner in eight independent byte lanes. Adding 15
/// to the low nibble sets bit 4 exactly when a pattern pixel is opaque.
fn mix_group(planes: [[u8; 8]; 2], sprites: [u8; 8], back: u8) -> [u8; 8] {
    const ONE: u64 = u64::from_le_bytes([1; 8]);
    let opaque = |v: u64| (((v & (15 * ONE)) + 15 * ONE) >> 4) & ONE;
    let high = |v: u64| (v >> 6) & ONE;
    let select = |bits: u64, yes: u64, no: u64| {
        let mask = bits * 255;
        (yes & mask) | (no & !mask)
    };
    let [a, b] = planes.map(u64::from_le_bytes);
    let s = u64::from_le_bytes(sprites);
    let b_high = opaque(b) & high(b);
    let plane = select(opaque(b), b, u64::from(back) * ONE);
    let plane = select(opaque(a) & (high(a) | !b_high), a, plane);
    let winner = select(
        opaque(s) & (high(s) | !(b_high | (opaque(a) & high(a)))),
        s,
        plane,
    );
    (winner & (63 * ONE)).to_le_bytes()
}

/// Winning layer per opacity/priority combination: bits 0–1 are the winner
/// (0 backdrop, 1 plane A or window, 2 plane B, 3 sprite) by the list
/// S1, A1, B1, S0, A0, B0, backdrop; bits 2–3 are the best plane layer,
/// which is what a shadow/highlight operator sprite leaves visible.
/// Index bits: 0 B priority, 1 B opaque, 2 A priority, 3 A opaque,
/// 4 sprite priority, 5 sprite opaque.
static MIX: [u8; 64] = {
    let mut table = [0; 64];
    let mut k = 0;
    while k < 64 {
        let (b1, b, a1, a, s1, s) = (
            k & 1 != 0,
            k & 2 != 0,
            k & 4 != 0,
            k & 8 != 0,
            k & 16 != 0,
            k & 32 != 0,
        );
        let plane = if a && a1 {
            1
        } else if b && b1 {
            2
        } else if a {
            1
        } else if b {
            2
        } else {
            0
        };
        let winner = if s && s1 {
            3
        } else if (a && a1) || (b && b1) || !s {
            plane
        } else {
            3
        };
        table[k] = winner | plane << 2;
        k += 1;
    }
    table
};

/// Each input contributes two bits to the priority-table index.
static MIX_BITS: [u8; 256] = {
    let mut bits = [0; 256];
    let mut i = 0;
    while i < 256 {
        bits[i] = ((i & 64) != 0) as u8 | (((i & 15) != 0) as u8) << 1;
        i += 1;
    }
    bits
};

// A shadow/highlight operator changes the intensity of the layer behind it.
// The backdrop can share both the palette index and the colour of that layer.
#[inline]
fn backdrop_wins(a: u8, b: u8, s: u8, sh: bool) -> bool {
    let key =
        MIX_BITS[usize::from(b)] | MIX_BITS[usize::from(a)] << 2 | MIX_BITS[usize::from(s)] << 4;
    let entry = MIX[usize::from(key)];
    let operator = sh && entry & 3 == 3 && matches!(s & 63, 62 | 63);
    (if operator { entry >> 2 } else { entry & 3 }) == 0
}

/// Priority is independent of colour zero. Transparent cells still set plane gain.
#[inline]
fn mix(a: u8, b: u8, s: u8, back: u8, sh: bool) -> (u8, u32) {
    let key =
        MIX_BITS[usize::from(b)] | MIX_BITS[usize::from(a)] << 2 | MIX_BITS[usize::from(s)] << 4;
    let entry = MIX[usize::from(key)];
    let layers = [back, a & 63, b & 63, s & 63];
    let winner = layers[usize::from(entry & 3)];
    if !sh {
        return (winner, 0);
    }
    let shadow = u32::from((a | b) & 64 == 0);
    if entry & 3 == 3 {
        let behind = layers[usize::from(entry >> 2)];
        match winner {
            63 => (behind, 1),
            62 => (behind, if shadow == 0 { 2 } else { 0 }),
            14 | 30 | 46 => (winner, 0),
            _ if s & 64 != 0 => (winner, 0),
            _ => (winner, shadow),
        }
    } else {
        (winner, shadow)
    }
}

const NO_SLOT: u16 = u16::MAX;
/// Slot serviced at each internal H. Both widths place slot 22 at
/// internal H 0x015 (display X = −3), two pixels per slot across the hole. Same arithmetic as `Raster::h40_slot`, tabulated.
const fn slot_table(h40: bool) -> [u16; 512] {
    let mut table = [NO_SLOT; 512];
    let mut h: u16 = 0;
    while h < 512 {
        let (pixel, length) = if h40 {
            match h {
                0..=0x16c => (h, 420),
                0x1c9..=0x1ff => (h - 92, 420),
                _ => (NO_SLOT, 420),
            }
        } else if h >= 0x1d2 {
            (h - 170, 342)
        } else {
            (h, 342)
        };
        if pixel != NO_SLOT {
            let offset = (pixel + 23) % length;
            if offset % 2 == 0 {
                table[h as usize] = offset / 2;
            }
        }
        h += 1;
    }
    table
}
/// Register-selected horizontal orbit. Pair slot ownership and dot duration
/// so even a one-dot CPU cut only needs one table lookup.
struct HorizontalTiming {
    dots: [(u16, u16); 512],
    phase: [u16; 512],
    next_external: [u8; 512],
    tail_runs: [(u8, u16); 512],
    width: u16,
    border_start: u16,
    picture_period: u16,
    active_offset: u16,
    cut_offset: u16,
    line_ticks: u16,
}
impl HorizontalTiming {
    #[allow(clippy::too_many_lines)] // Derive the raster tables from the same horizontal orbit.
    const fn new(h40: bool, edclk: bool) -> Self {
        let slots = slot_table(h40);
        let mut dots = [(NO_SLOT, 0); 512];
        let mut h = 0u16;
        while h < 512 {
            let clocks = if edclk {
                crate::h40_clocks(h)
            } else if h40 {
                8
            } else {
                10
            };
            dots[h as usize] = (slots[h as usize], clocks as u16 * 3);
            h += 1;
        }
        let cut = if h40 { 0x14a } else { 0x10a };
        let (jump_from, jump_to) = if h40 { (0x16c, 0x1c9) } else { (0x127, 0x1d2) };
        let mut phase = [0; 512];
        let mut ticks = 0;
        h = 0;
        while h < 512 {
            phase[h as usize] = ticks;
            if h <= jump_from || h >= jump_to {
                ticks += dots[h as usize].1;
            }
            h += 1;
        }
        // The captured scanline starts at slot zero, after the H-counter
        // jump. Measure both the active start and the cut in that coordinate
        // system, including H40's stretched dots in sync and the back porch.
        let mut line_ticks = 0;
        let mut slot_zero_ticks = 0;
        let mut picture_ticks = 0;
        h = cut;
        loop {
            if slots[h as usize] == 0 {
                slot_zero_ticks = line_ticks;
            }
            if h == PICTURE_START {
                picture_ticks = line_ticks;
            }
            line_ticks += dots[h as usize].1;
            h = if h == jump_from {
                jump_to
            } else {
                (h + 1) & 511
            };
            if h == cut {
                break;
            }
        }
        let mut next_external = [1; 512];
        let mut h = if h40 { 320 } else { 256 };
        while h > 0 {
            h -= 1;
            let slot = slots[h + 1];
            if slot == NO_SLOT
                || !matches!(
                    crate::slots::schedule(if h40 { Width::H40 } else { Width::H32 }, slot, false),
                    Access::External
                )
            {
                next_external[h] = 1 + next_external[h + 1];
            }
        }
        let mut tail_runs = [(1u8, 0); 512];
        let mut i = 512;
        while i > 0 {
            i -= 1;
            let clocks = dots[i].1;
            let latch = if h40 { 0x148 } else { 0x108 };
            let jump = if h40 { 0x16c } else { 0x127 };
            let tail_start = PICTURE_START as usize + if h40 { 320 } else { 256 } - 32;
            let next = i + 1;
            // Each run starts after the caller has ticked its first dot.
            // End before a raster event, a new line's slot 0 or a clock change.
            let count = if i >= tail_start
                && next < 512
                && i != jump
                && next != latch
                && next != latch + 2
                && slots[i] != 0
                && slots[next] != 0
                && dots[next].1 == clocks
            {
                if tail_runs[next].0 == 32 {
                    32
                } else {
                    tail_runs[next].0 + 1
                }
            } else {
                1
            };
            tail_runs[i] = (count, clocks);
        }
        Self {
            active_offset: picture_ticks - slot_zero_ticks,
            cut_offset: line_ticks - slot_zero_ticks,
            line_ticks,
            dots,
            phase,
            tail_runs,
            next_external,
            width: if h40 { 320 } else { 256 },
            border_start: if h40 { 13 } else { 12 },
            picture_period: if h40 { 24 } else { 30 },
        }
    }
}
static H32_TIMING: HorizontalTiming = HorizontalTiming::new(false, false);
static H40_TIMING: HorizontalTiming = HorizontalTiming::new(true, true);
static H40_FAST_TIMING: HorizontalTiming = HorizontalTiming::new(true, false);

impl Raster {
    /// Relative phase of the current dot in a progressive field, measured
    /// from the start of picture on row zero. An adapter resamples this
    /// after a timing-register write. The returned units are reference ticks.
    #[must_use]
    pub fn progressive_phase(&self) -> Option<(u64, u64, bool)> {
        let r = self;
        if r.interlace() != 0 {
            return None;
        }
        let (timing, jump, resume, line) = match r.clock_select() {
            0 => (&H32_TIMING, 0x127, 0x1d2, 3420 * 3),
            0x81 => (&H40_TIMING, 0x16c, 0x1c9, 3420 * 3),
            _ => return None,
        };
        let h = r.state.h;
        if h > jump && h < resume {
            return None;
        }
        let horizontal = u64::from(timing.phase[usize::from(h)]);
        let (last, first) = r.field_rows(top_bus::av::Parity::Progressive);
        let rows = u64::from(last + 1 + 512 - first);
        let v = r.state.v;
        let row = if v <= last {
            v
        } else if v >= first {
            last + 1 + (v - first)
        } else {
            return None;
        };
        let row = (u64::from(row) + rows - u64::from(h >= r.v_step())) % rows;
        let period = line * rows;
        // The beam phase above is counted from H = 0, not capture slot zero.
        let start = if r.mode4() {
            crate::mode4::NATIVE_PICTURE_START
        } else {
            PICTURE_START
        };
        let origin = u64::from(start * timing.picture_period);
        Some((
            (row * line + horizontal + period - origin) % period,
            period,
            r.width() == Width::H40,
        ))
    }

    pub(crate) const fn pbc_field_cut() -> FieldCut {
        FieldCut {
            raster: super::pbc::HEIGHT - 1,
            offset: H32_TIMING.cut_offset as u64,
            line_ticks: H32_TIMING.line_ticks as u64,
        }
    }
}

impl Raster {
    fn horizontal_timing(&self) -> &'static HorizontalTiming {
        match self.clock_select() {
            1 => &H40_FAST_TIMING,
            0x81 => &H40_TIMING,
            _ => &H32_TIMING,
        }
    }

    pub(crate) fn field_cut(&self) -> FieldCut {
        let timing = self.horizontal_timing();
        FieldCut {
            raster: self.active_lines() - 1,
            offset: u64::from(timing.cut_offset),
            line_ticks: u64::from(timing.line_ticks),
        }
    }
}

#[derive(Clone)]
pub(crate) struct DotPlan {
    timing: &'static HorizontalTiming,
    vblank: core::ops::Range<u16>,
    hypothesis: VideoHacks,
}

fn attributed_palette(index: u8, gain: u32, backdrop: bool) -> PixelCode {
    PixelCode(u32::from(index) | gain << 6 | u32::from(backdrop) << 8 | 1 << 9)
}

// Only resolved palette colours reach this helper. Blanking and bus-driven
// CRAM dots leave the flag clear, matching the mux's palette attribution rule.
#[inline]
#[allow(clippy::verbose_bit_mask)] // The low nibble is the colour within the palette.
fn md_transparency<const MUX: bool>(index: u8) -> u32 {
    if MUX && index & 15 == 0 {
        PixelCode::MD_TRANSPARENT
    } else {
        0
    }
}

/// Blanked dots and the backdrop's normal and shadow gains are background.
#[must_use]
fn contains_non_backdrop(codes: &[PixelCode], backdrop: PixelCode, shadow: bool) -> bool {
    codes.iter().any(|code| {
        let code = PixelCode(code.0 & !PixelCode::MD_TRANSPARENT);
        code != PixelCode(1 << 18)
            && code != backdrop
            && !(shadow && code == PixelCode(backdrop.0 | 1 << 16))
    })
}

/// What the composition does at each dot of `Ports::sample_dots`.
pub trait DotSink {
    fn pbc_slot(
        &mut self,
        _at: u64,
        _line: u16,
        _dot: u16,
        _slot: u16,
        _transfer: Option<top_bus::observe::PbcTransfer>,
    ) {
    }

    fn raster_before(
        &self,
        _raster: &crate::Raster,
    ) -> Option<(top_bus::observe::RasterPosition, top_bus::observe::Irq)> {
        None
    }
    fn ticked_from(
        &mut self,
        raster: &crate::Raster,
        at: u64,
        _before: Option<(top_bus::observe::RasterPosition, top_bus::observe::Irq)>,
    ) {
        self.ticked(raster, at);
    }
    fn wants_palette(&self) -> bool {
        false
    }
    fn palette(&mut self, _code: PixelCode) {}
    /// Include the 32X mux's MD transparency bit in native pixel codes.
    /// A sink requesting full attribution uses its separate palette stream.
    fn wants_md_transparency(&self) -> bool {
        false
    }
    /// Opt in only when interior raster ticks have no independent observers.
    const SPANS: bool = false;
    /// PAC-only winner track, emitted in code order even for direct groups.
    const BACKDROP: bool = false;
    fn backdrop(&mut self, _backdrop: bool) {}
    fn wants_codes(&self) -> bool {
        true
    }
    /// Whether this consumer still needs to test codes against the live backdrop.
    fn wants_backdrop(&self) -> bool {
        false
    }
    fn non_backdrop(&mut self) {}
    /// Optionally reserve exactly `count` codes for aligned groups. When
    /// provided, the following span supplies timing with an empty codes slice.
    /// A consumer observing backdrop codes returns None while that check is armed.
    fn group_buffer(&mut self, _count: usize) -> Option<&mut [PixelCode]> {
        None
    }
    /// Constant-period interior run. Codes are absent when the sink discards pixels.
    fn span(
        &mut self,
        _at: u64,
        _line: u16,
        _period: u16,
        _hack: VideoHacks,
        _count: usize,
        _codes: &[PixelCode],
    ) {
        unreachable!("only span-capable sinks receive interior runs")
    }

    /// The counters have just reached the dot that starts at `at`.
    fn ticked(&mut self, raster: &crate::Raster, at: u64);
    /// One aligned DMA source word, as the callback of `service_bus_slot`.
    fn source(&mut self, address: u32, at: u64) -> Option<u16>;
    /// The dot that starts at `at` has been serviced and sampled.
    fn dot(&mut self, at: u64, dot: &VideoDot);
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct VideoDot {
    pub code: PixelCode,
    pub line: u16,
    pub period: u16,
    pub hack: VideoHacks,
}

#[cfg(test)]
mod tests;
