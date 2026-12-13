// SPDX-License-Identifier: MPL-2.0
//! Mega Drive / Genesis TMSS boot ROM and the board latches that implement it:
//! the 2,048-byte internal boot ROM ($000000-$07FF), the $A14000 security
//! signature register, the $A14100-$A14101 ROM/cartridge switch register, the
//! $A14000 VDP lockout, reset retention, and the authoritative hand-off
//! contract at cartridge entry. The clean-room open replacement firmware in
//! `firmware/md-tmss/` (`boot.s`) implements the ROM sequence below; this
//! module (`Board`, `BoardState`) implements the overlay, signature and
//! boot-select latches, the firmware image store and the locked-access rule,
//! and `crates/top-core/src/md/decode.rs` decodes the addresses. The
//! differential acceptance test is in `crates/top-core/tests/support/tmss.rs`.
//!
//! # Used in
//!
//! Standalone Mega Drive / Genesis TMSS boards: MD1 VA5 (transitional),
//! VA6/VA6.5/VA6.8 (315-5433), MD1 VA7 and MD2 VA0/VA1/VA1.8/VA3 (FC1004 or
//! FF1004), MD2 VA2/VA2.3 (Toshiba T9N13BF / TC6158AF), MD2 VA4 and Genesis 3
//! VA1 (FJ3002), Genesis 3 VA2 (FQ8007), Nomad (FF1004), and CDX/Multi-Mega
//! and Wondermega/X'Eye with a cartridge inserted (FC1004, bypassed with no
//! cartridge). MD1 VA0-VA4 have no TMSS. The Sega TeraDrive 4 KiB ROM is a
//! different contract and out of scope. Detail and per-revision evidence are
//! in section 4.1 below.
//!
//! # Overview
//!
//! The internal TMSS mask ROM is 2,048 bytes ($0000-$07FF, 1,024 big-endian
//! words) \[3][4][5] (consensus). When the overlay is active it answers reads
//! in the low external window ($000000-$3FFFFF) and suppresses cartridge
//! /CE0; the FC1004 die model enables it only with /CART low and /M3 high
//! (single-source, die-derived \[3]). $A14101 bit 0 selects the ROM (0) or
//! the cartridge (1), reversibly, by byte read-modify-write at the odd
//! address or by word write (consensus \[3][4][6][7]). $A14000/$A14002 hold
//! the "SEGA" signature words ($5345/$4741); a matching pair unlocks VDP
//! access and any other pair re-locks it (official \[1], consensus
//! \[3][4][5]). On locked-access profiles a VDP access while locked stalls
//! the 68000; the FC1004 die model asserts /HALT and /RESET only when the
//! overseas/export strap is active (single-source \[3]; region scope
//! U-0011). The canonical ROM (SHA-1
//! 3f50b76b0529db7f79c396b5e808cc0786ffc311, MD5
//! d3293ebaaa7f4eb2a6766b68a0fb4609) is a single firmware image read by two
//! independent disassemblies \[2]; that agreement is `single-source` for the
//! image, while hardware claims carry their own citations below.
//!
//! # Register / port map
//!
//! ```text
//! Address               Access        Function
//! $000000-$3FFFFF       R (overlay)   TMSS ROM when $A14101 bit 0 = 0 and
//!                                     /CART low and /M3 high; else cartridge
//!                                     /CE0. ROM repeats every 2048 bytes.
//! $A14000               W word        Signature high word, expected $5345 ("SE")
//! $A14002               W word        Signature low word, expected $4741 ("GA")
//!                                     (both words = longword "SEGA" $53454741)
//! $A14100               W word        Boot select: D0 = overlay bit
//! $A14101               W byte (RMW)  Boot select: D0 = 0 ROM, 1 cartridge
//! $A10001               R byte        Hardware Version register (low nibble)
//! $C00000               R/W           VDP data port (see top-vdp ports.rs)
//! $C00004               R/W           VDP control/status port (see top-vdp)
//! $C00011               W byte        PSG mute port used by the boot ROM
//! $FF0000-$FFFFFF       R/W           Work RAM; boot ROM writes only the
//!                                     $FFC000-$FFC07F trampoline and stack
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Overlay and qualifiers.** ROM size and $000000 overlay are consensus
//!    \[3][4][5][6][7]; /CART and /M3 qualification is single-source
//!    die-derived \[3]. Decode-width divergences above $07FF are in section
//!    4.2 (MAME loads a 16 KiB image; this implementation repeats 2 KiB
//!    across /CE0, U-0340).
//! 2. **Boot select.** $A14101 readback differs between sources (select bit
//!    vs floating bus \[3][4]); byte RMW works under both (consensus).
//!    Decode and /DTACK edges are U-0141.
//! 3. **Signature and lockout.** Only aligned word writes to both signature
//!    words unlock in the die model \[3]; BlastEm also accepts bytes
//!    (divergence, U-0141). Locked VDP access stalls missing /DTACK on the
//!    conventional profile \[4][5][6][8]; the die model gates the reset by
//!    the overseas strap \[3] (U-0011).
//! 4. **Reset state.** Cold /MRES clears the overlay bit to 0 (ROM mapped)
//!    and clears the match latch; raw signature-word power-on values are
//!    unknown (consensus, U-0011). /VRES preserves both latches on the two
//!    hardware-tested boards and in the die and GPGX models
//!    (hw-measured scoped \[10]; U-0341). This module's `host_reset`
//!    currently clears both, matching cold /MRES (see `BoardState`).
//! 5. **ROM sequence.** Steps 0-6 in section 2 are the ordered observable
//!    behaviour of the canonical image \[2]: vector table, version check and
//!    conditional unlock, VDP register programming, 64 KiB VRAM DMA Fill,
//!    CRAM/VSRAM clear, PSG mute, the Work RAM trampoline, the exact
//!    "SEGA" / " SEGA" header check, the licence screen, the busy-wait
//!    delay, VDP re-lock and cartridge hand-off. Z80, YM2612/YM3438, I/O
//!    ports $A10003-$A1001F, development mode and Work RAM (outside the
//!    trampoline and stack) are not touched.
//! 6. **Hand-off contract.** Section 3 is the single authoritative state at
//!    T_handoff (cartridge initial PC with both prefetch words fetched and
//!    zero cartridge instructions executed), including the exact CPU
//!    registers (SR = $2704, D2 preserved), the 65,400 untouched Work RAM
//!    bytes, VDP/DMA/FIFO state (data-port code VRAM write at $C7BE), PSG
//!    mute with noise-attenuation latch, and the +/-140 MCLK timing bound.
//! 7. **Observables.** Cartridges observe the re-lock, /VRES bypass timing
//!    for Micro Machines (USA), leftover VDP/Work RAM state, disabled
//!    interrupts and the ~3.07 s (NTSC) / ~3.10 s (PAL) uncontended boot
//!    duration (section 5).
//! 8. **Clean-room replacement.** Section 6 fixes the non-affiliation
//!    notice, the ban on original header/font/code, the required protocol
//!    constants, and the screen/register/timing rules that keep every
//!    non-excepted hand-off requirement in section 3. Section 7 is the
//!    acceptance suite (unconditional tests plus the TOP_MD_TMSS_ROM-gated
//!    differential test).
//!
//! ## 1. Boot ROM mapping, registers, and reset state
//!
//! ### 1.1 Internal ROM size and `$000000` overlay
//!
//! - **Physical ROM size**: The TMSS mask boot ROM embedded in standalone Mega Drive / Genesis ASICs is **2,048 bytes (`$0000–$07FF`, 1,024 big-endian 16-bit words)** (`FC` `tmss.c:31,109`, `ROM`, `G` `genesis.c:49`, `A` `cpu.cpp:14`, `consensus`).
//! - **Overlay range and mirroring**: When the internal boot overlay is active, reads in the low external `/CE0` window (`$000000–$3FFFFF`) are answered by the TMSS ROM rather than the cartridge slot, and external cartridge `/CE0` is suppressed (`FC` `tmss.c:55-57,106-112`, `single-source` die-derived; `consensus` for `$000000` overlay across `G`, `B`, `A`, `M`). In `FC`, the ROM array is indexed by `A10–A1`, repeating every 2,048 bytes across `/CE0`. For emulator decode-width divergences above `$0007FF`, see §4.2 and bus.md §Divergences (`docs/specs/md/bus.md`).
//! - **Hardware qualifiers for enabling the overlay**: In the `FC` die model (`tmss.c:55-57`), the TMSS ROM overlay is enabled only when **both** cartridge presence (`/CART` low) and Mega Drive 16-bit mode (`/M3` high) hold. When `/CART` is high (no cartridge inserted, e.g. Mega CD or CDX CD boot) or `/M3` is low (Master System / Power Base Converter mode), the overlay is forced off and `/CE0` passes through to the external bus (`single-source` die-derived; consistent with `TK` and CD/SMS boot behaviour).
//!
//! ### 1.2 ROM/cartridge switch register (`$A14100–$A14101`)
//!
//! - **Address and strobe**: `$A14101` (odd byte) or `$A14100` (16-bit word). `FC` (`tmss.c:46,51`) decodes `A23–A1` matching `$A14100` qualified by `/LDS` (lower byte lane `D7–D0`) (`single-source` die-derived; `consensus` with `B`, `A`, `G` for odd-byte/word `D0` write).
//! - **Bit 0 (`D0`) semantics**:
//!   - `D0 = 0`: Internal TMSS boot ROM mapped at `$000000`; cartridge `/CE0` suppressed.
//!   - `D0 = 1`: External cartridge mapped at `$000000`; internal TMSS boot ROM disengaged.
//!   - Switching is **reversible** at any time by writing `0` or `1` to `D0` from code outside `/CE0` (e.g. Work RAM at `$FF0000–$FFFFFF`) (`FC` `tmss.c:51-57`, `ROM`, `G` `genesis.c:428-443`, `B` `genesis.c:1951-1958`, `consensus`).
//! - **Readback and RMW bus cycle**: The canonical TMSS ROM updates `$A14101` bit 0 using 68000 memory bit-set / bit-clear operations at odd address `$A14101`, which execute an indivisible **read-modify-write** byte transaction (`ROM`, `single-source`; `MC` §8, `official`). In `FC` (`tmss.c:46-66,106-112`), `$A14101` asserts `/DTACK` on both reads and writes without exposing a dedicated select-bit read mux (`single-source` die-derived; bus.md (`docs/specs/md/bus.md`), U-0141). Because setting or clearing bit 0 forces the written bit regardless of the byte sampled during the read phase, the ROM operates identically whether `$A14101` reads back the select latch (`G` `genesis.c:445-453`) or floats (`FC`) (`consensus`).
//!
//! ### 1.3 Security signature register (`$A14000–$A14003`)
//!
//! - **Address and strobe**: Two 16-bit word latches at `$A14000` (expected `$5345` = ASCII `"SE"`) and `$A14002` (expected `$4741` = ASCII `"GA"`), written by software as a 32-bit big-endian longword `"SEGA"` (`$53454741`) to `$A14000` (`Sega` p. 82 `official`; `FC` `tmss.c:32-33,45,59-64`, `ROM`, `consensus`). `FC` requires both `/UDS` and `/LDS` (aligned word accesses); `B` also accepts byte writes (bus.md (`docs/specs/md/bus.md`), U-0141).
//! - **Unlock and re-lock**: Writing `$5345` to `$A14000` and `$4741` to `$A14002` sets the security match latch and unlocks VDP access. Writing any non-matching pair (the boot ROM writes `$00000000` to `$A14000`) clears the match latch and **re-locks** the VDP (`ROM`, `FC` `tmss.c:36-41`, `G` `genesis.c:394-425`, `consensus`).
//! - **Lockout mechanism**: On the conventional locked-access emulator profile (`G`, `B`, `A`, `E`, `top-core` baseline in bus.md (`docs/specs/md/bus.md`)), any VDP access while locked stalls the 68000 (missing `/DTACK`). In the `FC` die model (`tmss.c:36-43`, `fc1004.c:87-89`), a VDP-range access while the match latch is `0` captures lockout into a flip-flop that asserts `/HALT` and `/RESET` to the 68000 **only when the overseas/export strap (`ext_jap == 1`) is active**, suppressing lockout on domestic/Japan (`ext_jap == 0`) (`single-source` die-derived; per-revision lockout behaviour is U-0011).
//!
//! ### 1.4 State at power-on and reset
//!
//! | Event | `$A14101` bit 0 (overlay) | `$A14000–$A14003` (VDP security) | Evidence & confidence |
//! |---|---|---|---|
//! | Power-on / cold reset (`/MRES`, `/SRES`) | Cleared to `0` → TMSS boot ROM mapped at `$000000` (when `/CART` low and `/M3` high). | Security match latch cleared (`dff1 = 0`, VDP locked until `"SEGA"` is written). Raw power-on contents of the two 16-bit signature word registers (`l1`, `l2`) before any CPU write are `unknown` (bus.md (`docs/specs/md/bus.md`), U-0011); only the boot ROM's explicit `$00000000` write sets them to zero. | `FC` `tmss.c:36-37,51`, `G` `genesis.c:308-335`, `A` `cpu.cpp:115-118` (`consensus` for overlay-on and locked match state; `unknown` for raw signature word power-on values). |
//! | Soft reset (`/VRES`, front-panel Reset button or cartridge pin B27) | **Preserved** on the two hardware-tested boards (`315-5433` MD1 VA6 and `315-5660`/`FC1004` MD2 VA1.8), so Reset skips the TMSS screen after boot and `/VRES`-pulsing cartridges (*Micro Machines (USA)*) keep the cartridge mapped. Untested on Toshiba, `FJ3002`, and `FQ8007`. | **Preserved** in the `FC` die model (`tmss.c:36-37`, reset only on `ext_sres`) and `G` (`hard_reset` guard). Unmeasured on real `315-5433`, Toshiba, `FJ3002`, and `FQ8007`. | `TK` (`hw-measured` for `$A14101` on `315-5433` and `FC1004` only), `G` reference 350 (`single-source`), `FC` (`single-source` die-derived); per-ASIC `/VRES` and 68000 `RESET` instruction scope tracked in U-0341. |
//!
//! *(Emulator note: `crates/top-core/src/md/board.rs` (`BoardState::host_reset`) currently resets both `signature` and `boot_internal` on `host_reset`, matching a cold `/MRES` reset; separating `/VRES` soft reset from `/MRES` cold reset is tracked in U-0341.)*
//!
//! ---
//!
//! ## 2. Ordered externally observable behaviour
//!
//! The steps below define the observable bus transactions and state transitions of the canonical 2,048-byte TMSS boot ROM (`md-tmss-us.bin`, SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`), derived from `ROM` (`single-source` for this canonical firmware image) and cross-referenced with hardware specs. No code, identifiers, or literal Sega licence/header text are reproduced.
//!
//! ### Step 0: Vector table (`$0000–$00FF`) and ROM metadata area (`$0100–$01FF`)
//!
//! 1. **68000 reset state**: On reset release, the 68000 clears `T`, sets Supervisor mode (`S = 1`), and sets Interrupt Priority Mask = 7 (`SR ← (old_SR & $001F) | $2700`, masking all maskable interrupts). Cold power-on CCR (`X, N, Z, V, C`) is unspecified on silicon, and warm reset preserves the prior CCR (m68000.md §1.2 (`docs/specs/md/m68000.md`), `official` / `consensus`).
//! 2. **Vector table (`$0000–$00FF`, 64 big-endian longwords)** (`ROM`, `single-source`):
//!    - Vector 0 (`$0000–$0003`): Initial Supervisor Stack Pointer (`SSP` / `A7`) = **`$00FFFF00`**.
//!    - Vector 1 (`$0004–$0007`): Initial Program Counter (`PC`) pointing to the ROM's boot entry point inside `$000200–$0007FF`.
//!    - Vectors 2–63 (`$0008–$00FF`): All 62 exception and interrupt vectors point to an infinite self-branch halt loop inside `$000200–$0007FF`.
//! 3. **ROM metadata area (`$0100–$01FF`)**: The original 2 KiB ROM carries a standard Mega Drive-format metadata block at `$0100–$01FF` (`ROM`, `single-source`). The boot ROM never reads its own `$0100–$01FF` header; external software can observe it only by switching `$A14101` bit 0 back to `0`. Our clean-room replacement **must not** reproduce Sega's trademark, copyright, or original header strings (see §6.1).
//!
//! ### Step 1: Hardware version check and initial TMSS VDP unlock
//!
//! 1. Reads the hardware Version register byte at **`$A10001`** and masks its low four bits (`Version & $0F`) (`ROM`, `single-source`; matches `Sega` p. 82 `official`).
//! 2. **If `(Version & $0F) != 0`**: writes the 32-bit big-endian longword **`$53454741`** (`"SEGA"`) to **`$A14000`** (two aligned word writes: `$5345` to `$A14000`, then `$4741` to `$A14002`), unlocking the VDP for the boot ROM's own initialisation and display output (`ROM`, `single-source`; `Sega` p. 82 `official`).
//! 3. **If `(Version & $0F) == 0`**: skips the `$A14000` write (`ROM`, `single-source`; `Sega` p. 82 `official`).
//!
//! ### Step 2: Hardware initialisation
//!
//! All accesses in Step 2 occur in strict order while interrupts remain masked (`IPL = 7`) (`ROM`, `single-source`):
//!
//! 1. **Clear VDP control-port command latch**: Performs one 16-bit read of the VDP status register at **`$C00004`** (discarding the value), clearing the two-word command latch (`ROM`, `single-source`; crates/top-vdp/src/lib.rs §Status register, `consensus`).
//! 2. **Clear User Stack Pointer**: Sets **`USP = $00000000`** (`ROM`, `single-source`).
//! 3. **Program all 24 VDP registers (`R$00` through `R$17`)** sequentially via 16-bit register writes `$8004`, `$8114`, …, `$9780` to **`$C00004`**. Note that the arithmetic used while stepping through the register commands produces no carry, which clears `SR.X = 0` independently of the cold/warm reset CCR (`ROM` + `MC`, `single-source`):
//!
//! | VDP Reg | Word written | Value | Function / hardware effect (per crates/top-vdp/src/lib.rs) |
//! |---:|---:|---:|---|
//! | `$00` | `$8004` | `$04` | Mode Set 1: H-int off (`IE1=0`), HV counter live (`M3=0`), legacy `M4` bit set (`bit 2=1`, ignored for rendering in Mode 5 per crates/top-vdp/src/lib.rs §$00). |
//! | `$01` | `$8114` | `$14` | Mode Set 2: **Display OFF** (`DISP=0`), V-int off (`IE0=0`), **DMA ON** (`M1=1`), V28 (`M2=0`), Mode 5 (`M5=1`), 64 KiB VRAM (`bit 7=0`). |
//! | `$02` | `$8230` | `$30` | Plane A nametable base = **`$C000`**. |
//! | `$03` | `$833C` | `$3C` | Window nametable base = **`$F000`** (bit 1 ignored in H40). |
//! | `$04` | `$8407` | `$07` | Plane B nametable base = **`$E000`**. |
//! | `$05` | `$856C` | `$6C` | Sprite Attribute Table (SAT) base = **`$D800`**. |
//! | `$06` | `$8600` | `$00` | Sprite Pattern Generator base (128 KiB mode; unused). |
//! | `$07` | `$8700` | `$00` | Backdrop colour = Palette 0, Colour 0. |
//! | `$08` | `$8800` | `$00` | Unused (Mode 4 H-scroll). |
//! | `$09` | `$8900` | `$00` | Unused (Mode 4 V-scroll). |
//! | `$0A` | `$8AFF` | `$FF` | H-int counter reload = 255. |
//! | `$0B` | `$8B00` | `$00` | Mode Set 3: Ext int off (`IE2=0`), full-screen V-scroll (`0`), full-screen H-scroll (`00`). |
//! | `$0C` | `$8C81` | `$81` | Mode Set 4: **H40** (320-pixel wide, `RS1=1, RS0=1`), no shadow/highlight, no interlace. |
//! | `$0D` | `$8D37` | `$37` | H-scroll table base = **`$DC00`**. |
//! | `$0E` | `$8E00` | `$00` | Nametable Pattern Generator base (128 KiB mode; unused). |
//! | `$0F` | `$8F01` | `$01` | Auto-increment = **1 byte** (for byte-wise VRAM DMA Fill). |
//! | `$10` | `$9001` | `$01` | Plane size = **64×32 cells** (`$1000` bytes per nametable). |
//! | `$11` | `$9100` | `$00` | Window horizontal position = 0 (disabled). |
//! | `$12` | `$9200` | `$00` | Window vertical position = 0 (disabled). |
//! | `$13` | `$93FF` | `$FF` | DMA length low byte = `$FF` (initial programmed value). |
//! | `$14` | `$94FF` | `$FF` | DMA length high byte = `$FF` (total programmed fill count = `$FFFF` = 65,535 bytes). |
//! | `$15` | `$9500` | `$00` | DMA source low = `$00` (initial programmed value). |
//! | `$16` | `$9600` | `$00` | DMA source mid = `$00` (initial programmed value). |
//! | `$17` | `$9780` | `$80` | DMA mode = **VRAM Fill** (`DMD1:0 = 10`). |
//!
//! *(Register sequence: `ROM`, `single-source`; register bit semantics: crates/top-vdp/src/lib.rs, `official` / `hw-measured` / `consensus`.)*
//!
//! 4. **Clear entire 64 KiB VRAM via DMA Fill**:
//!    - Writes longword command **`$40000080`** to **`$C00004`** (VRAM write with DMA arm `CD5=1`, destination `$0000`).
//!    - Writes 16-bit word **`$0000`** to **`$C00000`** (VDP data port), triggering VRAM Fill with fill byte `$00`. Per crates/top-vdp/src/lib.rs §Fill (`consensus`), the initial data-port word consumes **2 VRAM slots** (writing `$0000` to `$0000–$0001` and incrementing the VDP address to `$0001`), followed by **`$FFFF` (65,535) single-byte fill beats** writing `$00` to `(address XOR 1)` with increment `+1` (**65,537 VRAM slot uses** total). All 65,536 bytes of VRAM (`$0000–$FFFF`) end at `$00`; `R$13`/`R$14` count down to `$00`/`$00`; and the internal DMA source low/mid counter (`R$15`/`R$16`) increments 65,535 times (`$0000 → $FFFF`) in cores that increment source during fill (crates/top-vdp/src/lib.rs §Fill, `consensus`).
//!    - Polls VDP status register **`$C00004`** bit 1 (`DMA` busy) until `0` (`ROM`, `single-source`). Under crates/top-vdp/src/lib.rs §DMA's 6-refresh inactive-line model (`204` external slots per `3,420`-MCLK H40 line), 65,537 VRAM slot uses span `≈ 321.26` H40 lines (`≈ 1,098,709` MCLK ≈ `156,958` 68000 clocks), plus fill startup and poll-loop alignment (`single-source` calculated from crates/top-vdp/src/lib.rs).
//! 5. **Disable DMA and set auto-increment to 2**:
//!    - Writes **`$8104`** (`R$01 = $04`: Display OFF, V-int OFF, DMA OFF, V28, Mode 5) and **`$8F02`** (`R$0F = $02`: auto-increment = 2 bytes) to **`$C00004`** (`ROM`, `single-source`).
//! 6. **Clear all 128 bytes of CRAM (`$00–$7F`)**:
//!    - Writes longword command **`$C0000000`** to **`$C00004`** (CRAM write at `$0000`), then writes 32 longwords (64 words = 128 bytes) of `$0000` to **`$C00000`** (`ROM`, `single-source`).
//! 7. **Clear 80 bytes of VSRAM (`$00–$4F`)**:
//!    - Writes longword command **`$40000010`** to **`$C00004`** (VSRAM write at `$0000`), then writes 20 longwords (40 words = 80 bytes) of `$0000` to **`$C00000`** (`ROM`, `single-source`). *(40 words is the documented VSRAM population in crates/top-vdp/src/lib.rs §Planes and the window; any larger population on later revisions is U-0012, `unknown`.)*
//! 8. **Mute all four PSG channels**:
//!    - Writes 4 bytes in order to **`$C00011`**: **`$9F`**, **`$BF`**, **`$DF`**, **`$FF`** (Tone 0, Tone 1, Tone 2, and Noise attenuation = 15 / silent), leaving the PSG command latch targeting Noise attenuation (`ROM`, `single-source`; PSG attenuation format per PSG (`crates/top-psg/src/lib.rs`), `official`).
//!
//! **Subsystems explicitly NOT touched by the TMSS boot ROM** (`ROM`, `single-source`):
//! - **Z80 and Z80 control (`$A00000–$A0FFFF`, `$A11100`, `$A11200`)**: Although the ROM's startup constant table loads Z80/YM base addresses into registers during Step 1, it **never reads or writes** `$A11100` (Z80 BUSREQ), `$A11200` (Z80 RESET), `$A00000–$A01FFF` (Z80 RAM), `$A06000` (Z80 bank register), or **`$A04000–$A04003`** (YM2612 / YM3438). The Z80 remains in its power-on reset state (`/ZRES` asserted, BUSREQ deasserted, Z80 bank `0`, Z80 RAM and FM chip untouched) (bus.md (`docs/specs/md/bus.md`), z80.md (`docs/specs/md/z80.md`), `consensus` for cold-reset Z80 state).
//! - **Controller / serial I/O ports (`$A10003–$A1001F`)**: Never read or written. Only `$A10001` (Version) is read (`ROM`, `single-source`).
//! - **Development memory mode (`$A11000`)**: Never written (`ROM`, `single-source`).
//! - **Work RAM (`$FF0000–$FFFFFF`)**: **Not cleared.** Only the 128-byte trampoline (`$FFC000–$FFC07F`) and up to 8 bytes of stack (`$FFFEF8–$FFFEFF` on pass; 4 bytes `$FFFEFC–$FFFEFF` on failure) are written during boot (`ROM`, `single-source`).
//!
//! ### Step 3: Copy RAM-resident trampoline and enter Work RAM
//!
//! Because setting `$A14101` bit 0 = `1` removes the TMSS boot ROM from `$000000–$3FFFFF`, the cartridge check and hand-off sequence must execute from Work RAM (`ROM`, `single-source`):
//!
//! 1. Copies **128 bytes (64 words)** of position-independent trampoline code into Work RAM at **`$FFFFC000–$FFFFC07F`** (physical Work RAM `$FFC000–$FFC07F`).
//! 2. Transfers control to `$FFFFC000` via a subroutine call that pushes a 4-byte return address (pointing to an infinite self-branch inside the TMSS ROM) onto the supervisor stack at **`$FFFEFC–$FFFEFF`** (`SSP` becomes `$00FFFEFC`).
//!
//! ### Step 4: Cartridge `"SEGA"` header check and failure path
//!
//! Executing from Work RAM (`$FFFFC000–$FFFFC07F`) (`ROM`, `single-source`):
//!
//! 1. **Map cartridge onto bus**: Sets bit 0 of **`$A14101`** via byte RMW (`D0 = 1`), disengaging the TMSS ROM and enabling cartridge `/CE0`.
//! 2. **Exact header comparison**: Reads cartridge `$000100–$000104` and accepts **if and only if** one of these two byte sequences matches:
//!    - **Form 1 (`$100–$103`)**: 4 bytes = **`"SEGA"`** (`$53, $45, $47, $41`), tested first as a big-endian longword at `$000100`.
//!    - **Form 2 (`$100–$104`)**: 5 bytes = **`" SEGA"`** (`$20, $53, $45, $47, $41`), tested second as a big-endian longword `" SEG"` (`$20534547`) at `$000100` followed by byte `'A'` (`$41`) at `$000104`.
//!    - **No `$101` wildcard**: Any non-space byte at `$000100` followed by `"SEGA"` at `$000101–$000104` **fails** the check.
//!    - **Uncontended path difference**: Form 2 executes 48 more uncontended 68000 CPU clocks than Form 1 (`ROM` + `MC`, `single-source` calculated). Actual elapsed MCLK delta may vary by a few CPU clocks if external/Work RAM refresh boundaries shift.
//! 3. **Failure path (neither form matches)**:
//!    - Re-engages TMSS boot ROM: clears bit 0 of **`$A14101`** via byte RMW (`D0 = 0`).
//!    - Reads `$A10001` and masks `& $0F`. If non-zero, writes **`$00000000`** to **`$A14000`** (re-locking the VDP).
//!    - Returns from the RAM trampoline (`SSP` returns to **`$00FFFF00`**) into the TMSS ROM's infinite self-branch halt loop inside `$000200–$0007FF`.
//!    - **Observable failure state**: Display remains **OFF** (`R$01 = $04`, black screen, CRAM all `$0000`, VRAM all `$00`), TMSS ROM remains mapped (`$A14101` bit 0 = `0`), VDP is re-locked (`$A14000 = $00000000`), `SSP = $00FFFF00`, `SR` retains `IPL = 7`, cartridge `/CE0` never serves an instruction fetch, and only Work RAM `$FFC000–$FFC07F` (128 B) and `$FFFEFC–$FFFEFF` (4 B) were written.
//!
//! ### Step 5: Licence screen display and software delay
//!
//! On header check pass, executing from Work RAM (`$FFFFC000–$FFFFC07F`) (`ROM`, `single-source`):
//!
//! 1. **Re-engages TMSS boot ROM**: Clears bit 0 of **`$A14101`** via byte RMW (`D0 = 0`) so the ROM's palette, tile data, and message layout are mapped at `$000000`.
//! 2. **Loads CRAM palette entries 1 and 2** (subroutine call into ROM, touching stack `$FFFEF8–$FFFEFB`):
//!    - Sets CRAM write address to **`$0002`** (`$C0020000` to `$C00004`, Palette 0 Colour 1).
//!    - Writes 2 words to `$C00000`:
//!      - `CRAM[$02–$03]` (Palette 0, Colour 1) = **`$0EEE`** (white: R=7, G=7, B=7 in 9-bit `0000 BBB0 GGG0 RRR0` format).
//!      - `CRAM[$04–$05]` (Palette 0, Colour 2) = **`$0EE8`** (light cyan/turquoise: B=7, G=7, R=4).
//!    - All other 62 CRAM entries (`$00–$01`, `$06–$7F`) remain `$0000` (black). The displayed screen is **white foreground text on a black background**. Colour 2 (`$0EE8`) corresponds to four unused tiles loaded into VRAM that are never placed in the nametable.
//! 3. **Uploads 31 font tiles to VRAM `$0C20–$0FFF`**:
//!    - Sets VRAM write address to **`$0C20`** (`$4C200000` to `$C00004`, tile index **`$61`**).
//!    - Writes 248 longwords (**992 bytes = 31 8×8 4bpp tiles**) to `$C00000`:
//!      - Tiles `$61–$7A` (`$0C20–$0F5F`): 26 uppercase Latin letters `A`–`Z` in colour index 1.
//!      - Tile `$7B` (`$0F60–$0F7F`): period `.` in colour index 1.
//!      - Tiles `$7C–$7F` (`$0F80–$0FFF`): 4 unused colour-index-2 tiles (loaded into VRAM, never referenced by Plane A).
//!    - All other VRAM tiles (`$00–$60`, `$80–$7FF`) remain `$00`.
//! 4. **Draws a centred 3-row double-spaced licence message on Plane A** (subroutine call into ROM, touching stack `$FFFEF8–$FFFEFB`):
//!    - Targets Plane A at `$C000` (64×32 cells = `$80` bytes/row), palette 0, priority 0, no flip (cell words `0x0000 | tile_index`).
//!    - Writes **57 nametable words** across three double-spaced rows (`$0100` byte row stride = 2 cell rows) starting at column 10 of the 40-column H40 display:
//!      - **Row 11, columns 10–26 (`$C594–$C5B5`, 17 cells)**: first line of the licence message (with leading blank-tile cells and foreground letter tiles from `$61–$7A`).
//!      - **Row 13, columns 10–28 (`$C694–$C6B9`, 19 cells)**: second line of the licence message.
//!      - **Row 15, columns 10–30 (`$C794–$C7BD`, 21 cells)**: third line of the licence message (ending with period tile `$7B` at column 30, `$C7BC`).
//!    - Leaves the VDP data-port code at **`000001` (VRAM write)** and the auto-incremented VDP data-port address at **`$C7BE`** (`ROM` + crates/top-vdp/src/lib.rs §Command port, `single-source`).
//!    - Note that the two row-stride additions (`+$01000000` on the VDP command longword) also produce no carry, reinforcing `SR.X = 0` (`ROM` + `MC`, `single-source`).
//! 5. **Enables display**: Writes register word **`$8144`** to **`$C00004`** (`R$01 = $44`: Display ON, V-int OFF, DMA OFF, V28, Mode 5). Per crates/top-vdp/src/lib.rs §Command port, this register write leaves the command latch clear and leaves the VDP data-port code/address (`VRAM write`, `$C7BE`) intact.
//! 6. **Executes software busy-wait delay in Work RAM**:
//!    - Calls a nested busy-wait loop resident in Work RAM (`$FFC000–$FFC07F`, touching stack `$FFFEF8–$FFFEFB`) that runs **61 outer × 38,351 inner iterations** (`2,339,411` inner steps) while the licence message is visible (`ROM`, `single-source`).
//!    - **Calculated uncontended duration** (`ROM` + `MC`, `single-source` calculated): **`23,395,498` 68000 clocks** (`163,768,486` MCLK) — **`≈ 3.050 s` (`≈ 182.8` frames)** on NTSC (`53,693,175` Hz, `896,040` MCLK/frame) and **`≈ 3.078 s` (`≈ 153.0` frames)** on PAL (`53,203,424` Hz, `1,070,460` MCLK/frame), before Work RAM refresh waits.
//!    - **Work RAM refresh effect**: Because the delay loop executes from Work RAM (`$E00000–$FFFFFF`), real hardware adds board-dependent Work RAM DRAM refresh waits (0–3 C alignment-dependent waits observed by Eke, period unverified; bus.md (`docs/specs/md/bus.md`), U-0005, `unknown`).
//! 7. **Disables display**: Writes register word **`$8104`** to **`$C00004`** (`R$01 = $04`: Display OFF, V-int OFF, DMA OFF, V28, Mode 5), again preserving the VDP data-port code (`VRAM write`) and address (`$C7BE`).
//!
//! ### Step 6: VDP re-lock and cartridge hand-off
//!
//! Immediately after disabling display, still executing from Work RAM (`ROM`, `single-source`):
//!
//! 1. **Re-locks VDP security**: Reads `$A10001` and masks `& $0F`. If non-zero, writes 32-bit longword **`$00000000`** to **`$A14000`** (`$0000` to `$A14000`, `$0000` to `$A14002`), clearing the security match latch so the cartridge must write `"SEGA"` to `$A14000` before touching the VDP on locked-access boards.
//! 2. **Maps cartridge onto bus**: Sets bit 0 of **`$A14101`** via byte RMW (`D0 = 1`), handing `$000000–$3FFFFF` back to external cartridge `/CE0` (reversible per §1.2).
//! 3. **Loads cartridge reset vectors and transfers control**: Clears `D0` (establishing `Z=1, N=0, V=0, C=0` while preserving `X=0`, yielding `SR = $2704`), reads cartridge initial `SSP` from `$000000–$000003` into `A7`, reads cartridge initial `PC` from `$000004–$000007` into `A0`, and transfers execution to that cartridge initial `PC` — fetching both initial cartridge instruction prefetch words (`cart_pc` and `cart_pc + 2` from external cartridge `/CE0`) before executing the first cartridge instruction.
//!
//! ---
//!
//! ## 3. Authoritative hand-off state and timing contract
//!
//! This section is the **single authoritative contract** for the complete machine state and timing at **`T_handoff`** — defined precisely as the master-clock timestamp immediately after the 68000 completes the transfer to cartridge initial `PC` (`cart_pc`) with `$A14101` bit 0 == `1` and both initial cartridge prefetch words (`cart_pc` and `cart_pc + 2`) fetched from cartridge `/CE0`, with the first cartridge opcode loaded in `IRD` ready to execute (zero cartridge instructions executed yet; m68000.md §2.2 (`docs/specs/md/m68000.md`)). Sections §6 and §7 reference this table directly and introduce no conflicting rules.
//!
//! All state values below apply on a TMSS board (`Version & $0F != 0`, valid Form 1 or Form 2 header). Evidence: `ROM` + `MC` + crates/top-vdp/src/lib.rs + bus.md (`docs/specs/md/bus.md`) (`single-source` for ROM-derived register/memory contents; `official` / `consensus` for hardware semantics).
//!
//! ### 3.1 68000 CPU state at `T_handoff`
//!
//! | Register | Exact value at `T_handoff` | Replacement acceptance rule | Notes |
//! |---|---|---|---|
//! | `D0` | `$00000000` | **Exact match** | Cleared before vector load. |
//! | `D1` | `$0000FFFF` | **Exact match** | High word `0`, low word wrapped `$FFFF` by inner delay counter. |
//! | `D2` | **Unmodified** (equals initial power-on/reset seed) | **Exact match** | Never written by the TMSS boot ROM. |
//! | `D3` | `$0000FFFF` | **Exact match** | High word `0`, low word wrapped `$FFFF` by CRAM clear counter. |
//! | `D4` | `$20534547` | **Exact match** | Functional header-check constant (`" SEG"`). |
//! | `D5` | `$47940003` | **Exact match** | Final Plane A VRAM write command longword. |
//! | `D6` | `$0000FFFF` | **Exact match** | High word `0`, low word wrapped `$FFFF` by tile upload counter. |
//! | `D7` | `$53454741` | **Exact match** | Functional header-check constant (`"SEGA"`). |
//! | `A0` | `[cart $000004]` | **Exact match** | Cartridge initial `PC`. |
//! | `A1` | `$0000078C` | **Exact match** | End-of-message ROM pointer in the canonical 2 KiB ROM; replacement restores `$0000078C` before hand-off so zero CPU registers are excepted. |
//! | `A2` | `$00A14000` | **Exact match** | TMSS signature register base. |
//! | `A3` | `$00A14101` | **Exact match** | TMSS ROM/cartridge selector address. |
//! | `A4` | `$00C00004` | **Exact match** | VDP control port address. |
//! | `A5` | `$00C00000` | **Exact match** | VDP data port address. |
//! | `A6` | `$00A10001` | **Exact match** | Hardware Version register address. |
//! | `A7` (`SSP`) | `[cart $000000]` | **Exact match** | Cartridge initial Supervisor Stack Pointer. |
//! | `USP` | `$00000000` | **Exact match** | Cleared in Step 2. |
//! | `SR` | **`$2704`** | **Exact match** | `T=0, S=1, I2:0=7` (interrupts masked), `X=0` (cleared by no-carry arithmetic in Steps 2 & 5 independently of initial reset CCR), `N=0, Z=1, V=0, C=0`. |
//! | `PC` / `IRD` / `IRC` | `PC = [cart $000004]`; `IRD = cart[PC]`; `IRC = cart[PC+2]` | **Exact match** | Both prefetch beats fetched from cartridge `/CE0` (`$A14101` bit 0 == `1`). |
//!
//! ### 3.2 Work RAM (`$FF0000–$FFFFFF`, 65,536 bytes) at `T_handoff`
//!
//! | Work RAM range | Byte count | State at `T_handoff` | Replacement acceptance rule |
//! |---|---:|---|---|
//! | `$FF0000–$FFBFFF` | 49,152 | Untouched from power-on seed | **Exact byte-for-byte match** |
//! | `$FFC000–$FFC07F` | 128 | RAM-resident trampoline code | **Excepted** (clean-room trampoline machine code) |
//! | `$FFC080–$FFFEF7` | 15,992 | Untouched from power-on seed | **Exact byte-for-byte match** |
//! | `$FFFEF8–$FFFEFF` | 8 | Two stacked 32-bit return addresses below `$00FFFF00` | **Excepted** (clean-room ROM/trampoline return addresses) |
//! | `$FFFF00–$FFFFFF` | 256 | Untouched from power-on seed | **Exact byte-for-byte match** |
//! | **Total** | **65,536** | **65,400 bytes untouched; 136 bytes written** | **65,400 exact; 136 excepted** |
//!
//! ### 3.3 VDP, VRAM, CRAM, VSRAM, PSG, Z80, YM2612/YM3438, I/O, and TMSS latches at `T_handoff`
//!
//! | Domain | Exact state at `T_handoff` | Replacement acceptance rule |
//! |---|---|---|
//! | **VDP registers `R$00–R$12`, `R$17`** | `R$00=$04`, `R$01=$04`, `R$02=$30`, `R$03=$3C`, `R$04=$07`, `R$05=$6C`, `R$06=$00`, `R$07=$00`, `R$08=$00`, `R$09=$00`, `R$0A=$FF`, `R$0B=$00`, `R$0C=$81`, `R$0D=$37`, `R$0E=$00`, `R$0F=$02`, `R$10=$01`, `R$11=$00`, `R$12=$00`, `R$17=$80`. | **Exact match** |
//! | **VDP DMA counters (`R$13–R$16`)** | Programmed values in Step 2: `R$13=$FF`, `R$14=$FF`, `R$15=$00`, `R$16=$00`. Live counters after `$FFFF`-byte fill: `R$13=$00`, `R$14=$00`; internal source counter `R$15`/`R$16` = **`$FF`/`$FF`** in cores implementing crates/top-vdp/src/lib.rs §Fill source increment (65,535 increments from `$0000`), or `$00`/`$00` if unincremented. | **Exact match** on both live DMA length (`$00/$00`) and live DMA source counter (`R$15/$16`) against the original ROM in the same emulator. |
//! | **VDP command port & FIFO** | Command latch = **clear** (`false`); DMA active = **`false`**; FIFO = **empty**; data-port code = **`000001` (VRAM write)**; data-port address = **`$C7BE`** (preserved across `$8144` and `$8104` register writes per crates/top-vdp/src/lib.rs §Command port). | **Exact match** (including data-port code `0x01` and address `$C7BE`; see §6.2). |
//! | **VDP status & pending IRQs (side-effect-free inspection)** | Inspect internal VDP state directly (do **not** issue a bus read of `$C00004`). Undriven bits `15–10` (bus residue) are excluded. Static/latched status bits: `EMPT` (bit 9) = `1`, `FULL` (bit 8) = `0`, `VINT` pending (bit 7) = **`1`** (set on VBlank during the ~3 s boot and never acknowledged because `IE0=0` and `IPL=7`, per crates/top-vdp/src/lib.rs §Interrupts), `SOVR` (bit 6) = `0`, `COL` (bit 5) = `0`, `VBL` (bit 3) = **`1`** (forced `1` while display is disabled per crates/top-vdp/src/lib.rs §Status register), `DMA` (bit 1) = `0`, `PAL` (bit 0) = region strap. Internal pending flags (`vint_pending`, `hint_pending`, `ext_pending`) depend on the cold-boot VDP raster/counter reset phase (U-0010); under the pinned `top-core` profile (`crates/top-vdp/src/lib.rs:145-166,290-301` at `5a794c3d`), `Raster::new` starts at `v = 0` with `reload_counter = 0`, so the first active-line advance sets horizontal pending (`pending |= 2`) even while display is disabled, writing `$FF` to `R$0A` changes only the reload register, and the boot ROM never acknowledges level 4 — yielding **`vint_pending = true`, `hint_pending = true`, `ext_pending = false`**. Dynamic timing-phase bits: `HBL` (bit 2) and `ODD` (bit 4). | **Exact side-effect-free differential match** against the original ROM under the same seed and profile on status bits `{9,8,7,6,5,3,1,0}` (mask `$03EB`) and on `{vint_pending, hint_pending, ext_pending}` (expected `{true, true, false}` on the pinned `top-core` profile). Bits `{4,2}` (`ODD`, `HBL`) and H/V counters match exactly when `T_handoff_delta == 0`, and are verified via the §3.4 `±140 MCLK` timing bound when `T_handoff_delta != 0`. |
//! | **VRAM `$0000–$0C1F`** (3,104 B) | All `$00` (tiles `$00–$60`). | **Exact byte-for-byte match** |
//! | **VRAM `$0C20–$0FFF`** (992 B) | 31 tiles (`$61–$7F`). | **Excepted** (original glyphs) |
//! | **VRAM `$1000–$C593`** (46,484 B) | All `$00` (includes Plane A rows 0–10 and row 11 cols 0–9). | **Exact byte-for-byte match** |
//! | **VRAM Plane A text mask** (126 B) | Three exact 21-cell row slices: **`$C594–$C5BD`** (row 11, cols 10–30, 42 B), **`$C694–$C6BD`** (row 13, cols 10–30, 42 B), **`$C794–$C7BD`** (row 15, cols 10–30, 42 B). | **Excepted** (replacement screen nametable cells) |
//! | **VRAM Plane A gaps & tail (`$C5BE–$C693`, `$C6BE–$C793`, `$C7BE–$FFFF`)** (14,830 B) | All `$00` (includes rows 12 & 14, SAT `$D800`, H-scroll `$DC00`, Plane B `$E000`, Window `$F000`). | **Exact byte-for-byte match** |
//! | **CRAM `$00–$7F`** (128 B) | `$02–$03 = $0EEE`, `$04–$05 = $0EE8`, all other 124 bytes `$00`. | **Exact byte-for-byte match** (zero CRAM exceptions) |
//! | **VSRAM `$00–$4F`** (80 B; plus `$50–$7F` if optional 128 B profile) | `$00–$4F` all `$00`; any bytes above `$4F` in an optional extended-VSRAM profile remain untouched from power-on seed. | **Exact byte-for-byte match** |
//! | **PSG** | All 4 channels muted (`attenuation = [15, 15, 15, 15]`), command latch targeting Noise attenuation (`$FF`). Free-running tone/noise counters and LFSR advance deterministically from pinned power-on state at `MCLK / 240` (PSG (`crates/top-psg/src/lib.rs`)). | **Exact match** on all 4 attenuations, channel/type latch, and tone/noise period registers. Free-running counters & LFSR match **exact** when stepped to a common MCLK boundary (or at `T_handoff` when `T_handoff_delta == 0`). |
//! | **Z80, Z80 RAM, YM2612/YM3438** | Untouched from power-on seed (`/ZRES` asserted, BUSREQ deasserted, Z80 registers/RAM/bank untouched, FM untouched). | **Exact match** |
//! | **I/O chip (`$A10001–$A1001F`)** | Untouched from power-on seed. | **Exact match** |
//! | **TMSS hardware latches** | `$A14101` bit 0 = **`1`** (cartridge mapped); `$A14000–$A14003` = **`[0x0000, 0x0000]`** (VDP re-locked). | **Exact match** |
//!
//! ### 3.4 Timing milestones, nominal cycle budget, and acceptance tolerance
//!
//! #### Ordered behaviour-only milestones
//!
//! Both the original ROM and the open replacement must traverse these externally observable bus milestones in strict order (every edge timestamped in master clocks `MCLK` from reset release `T_reset = 0` under identical pinned board settings):
//!
//! 1. `M0` — Reset release (`T = 0`), vector fetch of SSP (`$00FFFF00`) and PC from internal TMSS ROM (`$A14101` bit 0 == `0`).
//! 2. `M1` — Version byte read at `$A10001`, followed (if `Version & $0F != 0`) by `"SEGA"` longword write to `$A14000`.
//! 3. `M2` — Status read at `$C00004`, followed by sequential writes to VDP `R$00–R$17` (including H40 select `$8C81` and DMA Fill setup `$93FF/$94FF/$9500/$9600/$9780`).
//! 4. `M3` — VRAM DMA Fill trigger (`$40000080` to `$C00004`, `$0000` to `$C00000`) and completion (first status read observing `DMA == 0`).
//! 5. `M4` — `$8104` / `$8F02` register writes, 128 B CRAM clear, 80 B VSRAM clear, 4-byte PSG mute (`$9F,$BF,$DF,$FF`), and 128 B Work RAM trampoline copy (`$FFC000–$FFC07F`).
//! 6. `M5` — First cartridge switch (`$A14101` bit 0 = `1`), `$000100` header read(s), and TMSS re-engage (`$A14101` bit 0 = `0`).
//! 7. `M6` — CRAM entries 1–2 load, 31-tile VRAM upload (`$0C20–$0FFF`), Plane A text writes, and **display-enable write `$8144`** (`T_disp_on`).
//! 8. `M7` — Work-RAM busy-wait delay followed by **display-disable write `$8104`** (`T_disp_off`).
//! 9. `M8` — Version read at `$A10001`, `$A14000 = $00000000` VDP re-lock (if `Version & $0F != 0`), cartridge switch (`$A14101` bit 0 = `1`), cartridge SSP/PC vector reads, and completion of both cartridge prefetch beats (**`T_handoff`**).
//!
//! #### Nominal uncontended 68000 cycle budget (Form 1: `"SEGA"` at `$100`, `Version & $0F != 0`)
//!
//! Every row below is an analytical uncontended calculation from `ROM` + `MC` + crates/top-vdp/src/lib.rs (no external-window refresh, no Work RAM refresh, no VDP FIFO stalls):
//!
//! | Phase | Nominal uncontended 68000 clocks | Citation & confidence | Notes |
//! |---|---:|---|---|
//! | Reset vector fetch (`M0`) | 40 | `MC` Table 8-14 (`official`) | Six supervisor-program reads + 16 idle clocks (m68000.md §1.2 (`docs/specs/md/m68000.md`)). |
//! | Version check + initial `$A14000` unlock (`M1`) | 136 | `ROM` + `MC` (`single-source` calculated) | 114 clocks if `Version & $0F == 0`. |
//! | Status clear + `USP=0` + `R$00–R$17` writes (`M2`) | 748 | `ROM` + `MC` (`single-source` calculated) | — |
//! | VRAM DMA Fill trigger + busy wait (`M3`) | ~156,986 | `ROM` + `MC` + crates/top-vdp/src/lib.rs (`single-source` calculated) | `28` trigger clocks + `65,537` VRAM slot uses (`2` initial word + `65,535` fill beats) at `204` inactive external slots / `3,420`-MCLK H40 line (`≈ 321.26` lines = `1,098,709` MCLK ≈ `156,958` 68k clocks), excluding startup and poll-loop phase alignment. |
//! | `R$01/$0F` + CRAM/VSRAM clear + PSG mute (`M4a`) | 1,342 | `ROM` + `MC` (`single-source` calculated) | Display off, but FIFO stalls remain possible if writes outpace slot drain (crates/top-vdp/src/lib.rs §FIFO). |
//! | 128 B Work RAM trampoline copy + call (`M4b`) | 1,538 | `ROM` + `MC` (`single-source` calculated) | — |
//! | Cartridge switch + header check (`M5`) | 42 | `ROM` + `MC` (`single-source` calculated) | Form 2 (`" SEGA"`) adds `+48` uncontended CPU clocks (`90` clocks); actual elapsed MCLK delta may vary slightly with refresh alignment. |
//! | Re-engage + CRAM + 31 tiles + 57 cells + `$8144` (`M6`) | 10,536 | `ROM` + `MC` (`single-source` calculated) | Display off during upload; FIFO stalls remain possible under adverse slot/refresh alignment (crates/top-vdp/src/lib.rs §FIFO). |
//! | Work-RAM busy-wait delay (`M7a`) | 23,395,498 | `ROM` + `MC` (`single-source` calculated) | `163,768,486` MCLK (`≈ 3.050 s` / `182.8` NTSC frames; `≈ 3.078 s` / `153.0` PAL frames before Work RAM refresh). |
//! | `$8104` + re-lock + cart switch + hand-off (`M7b–M8`) | 112 | `ROM` + `MC` (`single-source` calculated) | Includes both initial cartridge prefetch beats into `IRD`/`IRC`. |
//! | **Nominal uncontended sum** | **23,566,978** | **Calculated sum of rows above** | **`164,968,846` MCLK** (`≈ 184.11` NTSC frames / `3.072 s`; `≈ 154.11` PAL frames / `3.101 s`), **excluding** external-window refresh, Work RAM refresh (U-0005), DMA startup/poll alignment, and any FIFO waits. |
//!
//! #### Timing acceptance criterion and rationale
//!
//! Because exact elapsed MCLK on real silicon and inside `top-core` depends on external-window refresh (bus.md (`docs/specs/md/bus.md`)), Work RAM DRAM refresh (U-0005), VDP DMA-fill startup/poll phase, and FIFO slot alignment — all of which shift by a handful of 68000 clocks when clean-room instructions have different pre-delay boundaries — the acceptance gate uses an **explicit bounded differential tolerance** measured inside the **same pinned `top-core` configuration and seed**:
//!
//! - **Total boot duration**: `|T_handoff(replacement) - T_handoff(original)| <= 140 MCLK` (**±20 68000 CPU clocks**, ≈ 2.6 µs, `< 0.041` of one H40 scanline, `< 0.000085%` of the ~165M-MCLK boot) on both NTSC and PAL, for both Cart A (`"SEGA"`) and Cart B (`" SEGA"`).
//! - **Visible display duration**: `|(T_disp_off - T_disp_on)(replacement) - (T_disp_off - T_disp_on)(original)| <= 140 MCLK` (±20 68000 CPU clocks).
//! - **Pre-DMA / DMA-completion ordering**: Both ROMs trigger and complete the `$FFFF`-byte VRAM DMA Fill while display is disabled (`M3`) before enabling display (`M6`).
//! - **Pinned profile inputs required by the differential test**: region (`NTSC` and `PAL`), deterministic cold-boot VDP H/V starting phase, pinned external-window refresh setting (`bus.md` baseline), pinned Work RAM refresh setting (`top-core` default profile), and identical non-zero seeds for CPU (`D2`, initial `CCR`), Work RAM, Z80 RAM, VDP memories, and PSG counters.
//!
//! ---
//!
//! ## 4. Version, region, hardware differences, and divergences
//!
//! ### 4.1 Hardware revisions and console variants
//!
//! | Hardware / revision | ASIC / chipset | TMSS boot ROM & lockout behaviour | Evidence & confidence |
//! |---|---|---|---|
//! | **MD1 VA0–VA4** | `315-5308`/`315-5364` + `315-5309` | **No TMSS**, Version nibble `0`, no boot ROM, `$A14000`/`$A14101` unmapped (open wait). | `VA`, bus.md (`docs/specs/md/bus.md`) (`consensus`). |
//! | **MD1 VA5** | `315-5402` | Transitional part; Version nibble `1` reported on two variants: one tested unit shows no TMSS screen and hangs on `$A14100`, another reportedly shows TMSS only when strapped overseas. | `VA`, `VA5`, U-0011 (`hw-measured` for single unit / `single-source`). |
//! | **MD1 VA6 / VA6.5 / VA6.8** | `315-5433` | First widespread TMSS ASIC; Version nibble `1`, 2 KiB internal boot ROM; `/VRES` confirmed to preserve `$A14101` on MD1 VA6 (`TK`). *(Kabuto reports an early pre-TMSS VA6 unit; select by actual ASIC/profile.)* | `VA`, `TK` (`hw-measured` for VA6 `/VRES` selector retention), bus.md (`docs/specs/md/bus.md`) (`single-source`). |
//! | **MD1 VA7; MD2 VA0, VA1, VA1.8, VA3** | `FC1004` / `FF1004` | 2 KiB internal TMSS ROM; Version nibble `1`; `/VRES` confirmed to preserve `$A14101` on MD2 VA1.8 (`TK`). In `FC`, the **boot ROM overlay runs regardless of region strap** (`ext_jap`), while the **VDP lockout CPU-reset gate is qualified by `ext_jap == 1` (overseas/export)** and suppressed on domestic/Japan (`ext_jap == 0`). | `FC` `tmss.c:36-57`, `md.c:419-428` (`single-source` die-derived), `TK` (`hw-measured` for VA1.8 `/VRES` selector retention), `VA`. |
//! | **MD2 VA2 / VA2.3** | Toshiba `T9N13BF` / `TC6158AF` + discrete YM2612 | TMSS present; exact ROM byte identity, strobe decode, and `/VRES` retention unverified. | `VA`, U-0011, U-0340, U-0341 (`single-source` / `unknown`). |
//! | **MD2 VA4; Genesis 3 VA1 / VA2** | `FJ3002` (VA4 / Gen3 VA1), `FQ8007` (Gen3 VA2) | TMSS present (displays licence screen and rejects cartridges lacking `"SEGA"` header). Whether VSRAM is larger than 80 bytes on later revisions remains `unknown` in crates/top-vdp/src/lib.rs and U-0012; if an optional 128-byte VSRAM profile is configured, the canonical 20-longword clear loop leaves bytes `$50–$7F` untouched. Exact ROM byte identity and `/VRES` retention on `FJ3002`/`FQ8007` remain unverified. | `VA`, U-0012, U-0340, U-0341 (`single-source` / `unknown`). |
//! | **Sega Nomad** | `FF1004` | Standalone handheld with TMSS (same ASIC family as MD2); no physical Reset button and no CD expansion slot. Exact ROM hash unverified. | `VA`, `PL`, bus.md (`docs/specs/md/bus.md`), U-0142, U-0340 (`single-source`). |
//! | **Sega CDX / Multi-Mega; Wondermega / X'Eye** | `FC1004` + integrated Mega CD | With a cartridge inserted (`/CART` low), FC1004 runs the standard MD TMSS boot ROM. With no cartridge inserted (`/CART` high), FC1004 bypasses the TMSS ROM overlay (`w31 = 1`) and boots the Mega CD BIOS at `$000000`. | `VA`, `FC` `tmss.c:55-57`, bus.md (`docs/specs/md/bus.md`), U-0142 (`single-source`). |
//! | **Genesis vs Mega Drive (US / PAL / JP)** | `315-5433`, `FC1004`, etc. | Existing emulators (`G`, `A`, `B`) share the single 2 KiB ROM (`md-tmss-us.bin`) across US, PAL, and Japanese TMSS profiles, with regional differences driven by hardware straps (`$A10001` bits 7–6, `ext_jap`). Per-ASIC/per-region byte identity across all standalone consoles has not been proven → U-0340. | `G`, `A`, `FC`, `ROM`, U-0340 (`consensus` for emulator single-image choice; `unknown` for unproven ASICs). |
//! | **Sega TeraDrive (out of scope)** | Discrete MD1 + IBM 286 switch | **Completely different 4 KiB TMSS/init ROM**: uses TeraDrive bus switches (`$AE0001–$AE0003`, `$AF1162–$AF1167`), asserts Z80 BUSREQ/RESET and uploads Z80 programs, decodes its own licence string, and runs on a Version-0 MD bus where `$A14000` gates 286 access rather than VDP lockout. | `TD`, bus.md (`docs/specs/md/bus.md`) (`single-source`). |
//!
//! ### 4.2 Summary of source and emulator divergences
//!
//! | Topic | Observed divergence | Spec choice & tracking |
//! |---|---|---|
//! | **Boot ROM size & mapping above `$0007FF`** | MegaDrive Wiki prose says "4 KB" while its own `D1` loads 2 KiB (`$0800`). `FC` mirrors 2 KiB across `/CE0` (`A10–A1`); `G` mirrors 2 KiB across `$000000–$00FFFF`; `B` mirrors across allocated cartridge ROM chunks; `M` loads a 16 KiB `tmss_usa.bin` (`CRC 5f5e64eb`, `SHA-1 453fca4e1db6fae4a10657c4451bccbb71955628`) at `$000000–$003FFF` and returns `$FFFF` above `$003FFF`. | Canonical mask ROM is 2,048 bytes (`consensus`); follow `top-core` / `FC` 2 KiB repeat across `/CE0`. MAME 16 KiB layout tracked in U-0340. |
//! | **`$A14101` readback** | `G` returns the select bit; `FC` acknowledges reads without a select-bit read mux (floating bus). | Replacement uses byte RMW or explicit write so it works identically under both; hardware decode stays in U-0141. |
//! | **`$A14000` lockout & region gating** | `G`, `B`, `A`, `E`, and `top-core` baseline hang the CPU (missing `/DTACK`) on locked VDP access regardless of region; `FC` asserts `/HALT`+`/RESET` only when `ext_jap == 1` (overseas/export). `B` accepts byte writes to `$A14000–$A14003`; `FC` and `A` require word writes. | Replacement always writes aligned longword (`2` word writes) to `$A14000`; lockout-profile differences stay in U-0011 and U-0141. |
//! | **Display delay duration** | `D1`, `D2`, and MegaDrive Wiki comments informally state "~2.5 seconds", whereas the actual `61 × 38,351` loop takes `23,395,498` uncontended 68000 clocks (`≈ 3.050 s` NTSC / `3.078 s` PAL before Work RAM refresh). | Follow the calculated cycle count and differential timing oracle against `md-tmss-us.bin` (§3.4). |
//! | **DMA Fill `R$15`/`R$16` increment** | `B` and `A` increment `R$15`/`R$16` on every fill beat (`$0000 → $FFFF` after `$FFFF` beats; crates/top-vdp/src/lib.rs §Fill); cores that omit the increment leave `$00`/`$00`. | Differential test runs both ROMs in the same emulator and asserts exact match on `R$15`/`R$16` (§3.3). |
//! | **Soft reset (`/VRES`) retention** | `FC` (`tmss.c:36-37,51`) and `G` (`hard_reset`) preserve `$A14101` and `$A14000` across `/VRES`; `TK` confirms `$A14101` retention on `315-5433` and `FC1004`; `top-core` `host_reset` currently clears both. | Tracked in U-0341. |
//!
//! ---
//!
//! ## 5. What games and test ROMs could observe
//!
//! 1. **VDP re-lock enforcement (on export / locked-access profiles)**: Because Step 6 writes `$00000000` to `$A14000`, any cartridge that accesses the VDP without first writing `"SEGA"` to `$A14000` triggers VDP lockout immediately after the boot screen — even if it passed the `$000100` header check. Observed in *Sprite Masking Test ROM* (`G` #69, `single-source`), early pre-TMSS EA cartridges (*Budokan*, *Populous*, *Zany Golf*; `consensus` across hardware/emulator documentation), and early unlicensed titles (*Hei Tao 2*, `G` reference 115, `single-source`). On `FC`'s domestic/Japan strap (`ext_jap == 0`), hardware lockout is suppressed (U-0011).
//! 2. **Cartridge `/VRES` bypass timing window**: *Micro Machines (USA)* (16S25HB1 PAL chip; `G` reference 350, `single-source`) lacks `"SEGA"` at `$100` and monitors the bus for a write of `D0 = 1` to `$A14101`, asserting `/VRES` a few VCLK cycles later to reset the 68000 while `$A14101` stays `1`. Our replacement **must** execute the same Work-RAM `$A14101` bit 0 = `1` → `$000100` check → `$A14101` bit 0 = `0` sequence so bypass cartridges and emulated mappers trigger identically.
//! 3. **Leftover VDP state & memory**: Cartridges enter with the exact §3.3 VDP register, command-port (`VRAM write`, `$C7BE`), `VINT`-pending (`bit 7 = 1`), VRAM, CRAM, and VSRAM state. Software that enables display without clearing Plane A or tiles `$61–$7F`, or writes `$C00000` without first issuing a control-port command (after unlocking `$A14000`), observes that leftover state (`ROM`, `single-source`; crates/top-vdp/src/lib.rs §Command port).
//! 4. **Leftover Work RAM**: 65,400 of 65,536 bytes of Work RAM are never written (§3.2). Software that preserves warm-boot signatures or reads uninitialised RAM outside `$FFC000–$FFC07F` and `$FFFEF8–$FFFEFF` depends on the boot ROM not clearing Work RAM (`ROM`, `PL`, `single-source`).
//! 5. **CPU registers and interrupts**: Interrupts are disabled (`SR = $2704`, `IPL = 7`), `USP = 0`, `D2` is preserved from power-on, and the remaining registers hold the exact §3.1 values (`ROM`, `single-source`).
//! 6. **Z80, YM2612/YM3438, PSG, and I/O**: Z80 stays in power-on reset, YM2612/YM3438 and I/O ports `$A10003–$A1001F` are untouched, and PSG has all 4 channels muted with Noise attenuation latched (`ROM`, `single-source`).
//! 7. **Boot duration and VDP H/V counter phase**: Cartridges that seed an RNG from `$C00008` (HV counter) at startup, and deterministic TAS/replay runs with TMSS enabled, observe the elapsed master-clock count `T_handoff` (~3.07 s NTSC / ~3.10 s PAL uncontended, plus Work RAM refresh; `ROM` + `MC`, `single-source` calculated).
//!
//! ---
//!
//! ## 6. Clean-room replacement specification
//!
//! Tower of Power ships its own open-source 2,048-byte 68000 boot ROM image authored strictly from this specification, without reading the original binary or any disassembly.
//!
//! ### 6.1 Legal and clean-room constraints
//!
//! - **Non-affiliation notice** (owner decision, 2026-12-12). Display the three lines below in original, blocky uppercase 8×8 glyphs in the style of period licence screens. Centre each line independently in H40, with one empty tile row between lines. Draw `NOT` in slanted red lettering and the rest of the text in upright white on black. Render the company name in plain text and keep the screen free of logos.
//!
//!   ```text
//!   NOT PRODUCED BY OR
//!   UNDER LICENSE FROM
//!   SEGA ENTERPRISES LTD.
//!   ```
//! - **No original ROM metadata strings**: `$0100–$01FF` must NOT reproduce Sega's ROM header strings, serial numbers, copyright strings, or title strings. Use neutral project metadata or blank padding.
//! - **No copied font bitmaps or code**: Every 8×8 glyph bitmap and every 68000 instruction must be newly authored from this behaviour spec.
//! - **Required functional protocol constants**: The 4-byte ASCII protocol values `$53454741` (`"SEGA"`), `$20534547` (`" SEG"`), and `$41` (`'A'`) are required hardware interface constants for the `$000100` cartridge header check and the `$A14000` unlock register.
//!
//! ### 6.2 Boot screen effects and implementer rules
//!
//! Every non-excepted hand-off requirement is defined in **§3**.
//!
//! | Surface | Replacement screen | Implementer rule |
//! |---|---|---|
//! | **ROM binary (`$000000–$0007FF`)** | Clean-room code, project `$0100–$01FF` header, original font tiles and the notice in §6.1. | Pad binary to **exactly 2,048 bytes**. Only visible if external code explicitly re-maps `$A14101` bit 0 = `0`. |
//! | **VRAM font tiles (`$0C20–$0FFF`, tiles `$61–$7F`)** | Original 8×8 letter and period bitmaps in palette colour 1, plus three slanted `NOT` tiles at `$7C–$7E` in palette colour 2. Spaces use a cleared tile. | Upload tiles strictly within **`$0C20–$0FFF`** (992 B) so `$0000–$0C1F` and `$1000–$C593` stay `$00`. |
//! | **VRAM Plane A text mask** | The 18-cell lines start at column 11 in rows 11 and 13. The 21-cell line starts at column 10 in row 15. | Write the 57 nametable words within the three 21-cell row slices **`$C594–$C5BD`**, **`$C694–$C6BD`**, and **`$C794–$C7BD`**. Leave all other Plane A cells, SAT, H-scroll, Plane B, and Window `$00`. |
//! | **VDP data-port address & code** | The palette restore changes the command address after the final nametable write. | After the palette restore, issue the VRAM write command `$47BE0003` to `$C00004`, leaving code `000001` and address **`$C7BE`** at hand-off per §3.3. |
//! | **CRAM (`$00–$7F`)** | Colour 2 (`$04–$05`) is red (`$044E`) while the screen is visible. | Set entry 1 to `$0EEE` and restore entry 2 to `$0EE8` after display-off and before hand-off. Leave all other entries at `$0000` per §3.3. |
//! | **Work RAM (`$FF0000–$FFFFFF`)** | Different clean-room trampoline bytes in **`$FFC000–$FFC07F`** (128 B) and return addresses in **`$FFFEF8–$FFFEFF`** (8 B on pass; `$FFFEFC–$FFFEFF` 4 B on fail). | Keep trampoline strictly inside `$FFC000–$FFC07F`, use initial `SSP = $00FFFF00` with at most 2 nested calls (1 call on failure), and never touch the remaining 65,400 bytes (§3.2). |
//! | **CPU registers (`D0–D7`, `A0–A7`, `USP`, `SR`, `PC`)** | None. | Leave every register at its exact §3.1 value (never modify `D2`; ensure no-carry arithmetic clears `SR.X = 0` before the final zeroing of `D0`; restore `A1 = $0000078C` and `D5 = $47940003` before hand-off). |
//! | **Timing (`M0–M8`, `T_handoff`)** | Different font/text upload sizes shift pre-delay cycles. | Execute the same Step 1–6 milestone order, run the delay loop in Work RAM (`$FFC000–$FFC07F`), and calibrate the delay-loop count plus fine constant-cycle padding before `$8104` to meet the §3.4 `±140 MCLK` differential timing criterion on both NTSC and PAL for both Cart A and Cart B. |
//!
//! ---
//!
//! ## 7. Acceptance test specification
//!
//! The acceptance suite validates our open 2,048-byte replacement ROM inside `top-core` in two tiers: **unconditional standalone tests** (always run in `cargo test`) and a **differential comparison against the original Sega ROM** (gated on the owner's private corpus file).
//!
//! ### 7.1 Original reference image and environment variable
//!
//! - **Reference corpus file**: Owner's private `md-tmss-us.bin` (exact size: **2,048 bytes**; SHA-1: **`3f50b76b0529db7f79c396b5e808cc0786ffc311`**; MD5: `d3293ebaaa7f4eb2a6766b68a0fb4609`). **Never committed** to the repository, tests, PRs, or logs.
//! - **Environment variable**: **`TOP_MD_TMSS_ROM`** — path to `md-tmss-us.bin`.
//! - **Gate convention**: Differential tests are marked `#[ignore = "requires private md-tmss-us.bin in TOP_MD_TMSS_ROM"]` (matching `TOP_CORPUS_DIR` / `TOP_MD_TESTROM_DIR` conventions). Before running, the harness asserts `bytes.len() == 2048` and exact SHA-1 `3f50b76b0529db7f79c396b5e808cc0786ffc311`.
//!
//! ### 7.2 Pinned test configuration, seeds, and synthetic cartridges
//!
//! All test cartridges are generated in memory by the Rust harness (no copyrighted ROM data). Every test run pins:
//! - **Board profile**: `tmss: true, boot_tmss: true, version: 1`, tested under both **NTSC** (`pal: false`) and **PAL** (`pal: true`), using `top-core`'s deterministic cold-boot VDP H/V starting phase, pinned external-window refresh profile, and pinned Work RAM refresh profile.
//! - **Deterministic non-zero power-on seeds** (identical across both ROM runs):
//!   - **68000 CPU**: `D2 = $CAFEBABE`, initial `CCR = $1F` (all 5 flags `X, N, Z, V, C` set to `1`, proving `X` is actively cleared to `0` to reach `SR = $2704` and `D2` is preserved untouched).
//!   - **Memories**: deterministic non-zero pseudo-random patterns in Work RAM (64 KiB), Z80 RAM (8 KiB), VRAM (64 KiB), CRAM (128 B), and VSRAM (80 B; plus 128 B in an optional extended-VSRAM profile).
//!   - **PSG**: pinned deterministic initial tone/noise periods, attenuations, LFSR seed, and channel-visit phase.
//! - **Cartridge entry address**: All passing synthetic cartridges place their entry point at **`$00001000`** (`SSP = $00FFFC00`) — strictly outside the 2 KiB boot ROM's `$000000–$0007FF` address space — and contain a distinctive entry sentinel instruction at `$00001000`. Cartridge entry is detected **only** when the 68000 fetches `PC == $00001000` with **`$A14101` bit 0 == `1`** (external cartridge `/CE0` active), preventing any confusion with the boot ROM's internal halt loop.
//!
//! | Fixture | `$000100–$00010F` header | Entry & purpose |
//! |---|---|---|
//! | **Cart A** | `"SEGA TEST CART  "` | `PC = $00001000`, `SSP = $00FFFC00`. Form 1 pass (`"SEGA"` at `$100`). Primary differential hand-off snapshot (NTSC & PAL). |
//! | **Cart B** | `" SEGA TEST CART "` | `PC = $00001000`, `SSP = $00FFFC00`. Form 2 pass (`" SEGA"` at `$100`). Verifies leading-space acceptance and differential timing parity (NTSC & PAL). |
//! | **Cart C** | `"XSEGA TEST CART "` | `PC = $00001000`. Non-space `$100` + `"SEGA"` at `$101`. Must **fail** (never execute from cartridge `/CE0`). |
//! | **Cart D** | `"OPEN HOMEBREW   "` | `PC = $00001000`. Missing `"SEGA"`. Must **fail** identically to Cart C. |
//! | **Cart E** | `"SEGA TEST CART  "` | `PC = $00001000`: performs a VDP status read (`$C00004`) **without** writing `"SEGA"` to `$A14000` first. On `top-core`'s locked-access export profile, must stall on VDP access, proving the replacement re-locked `$A14000` before hand-off. |
//! | **Cart F (optional extended-VSRAM profile)** | `"SEGA TEST CART  "` | Same as Cart A on an optional 128-byte VSRAM profile, verifying bytes `$00–$4F` are zeroed while `$50–$7F` retain their non-zero power-on seed identically under both ROMs. |
//! | **Cart G (`version: 0` bus-trace check)** | `"SEGA TEST CART  "` | Run with `tmss: true, boot_tmss: true, version: 0` (under current `top-core` rules, `tmss: true` starts VDP locked so skipping `$A14000` stalls at the first `$C00004` read): trace bus accesses up to the stall and assert `$A10001` was read and **zero writes occurred to `$A14000–$A14003`**. *(If the test harness also provides a non-locking mock board with boot-ROM overlay, verify zero `$A14000` writes across the full boot through hand-off.)* |
//!
//! ### 7.3 Differential hand-off comparison (Carts A & B; NTSC & PAL)
//!
//! Run both `md-tmss-us.bin` and the open replacement to **`T_handoff`** (cartridge entry at `PC == $00001000` with `$A14101` bit 0 == `1`, both initial prefetch words fetched from cartridge `/CE0`, zero cartridge instructions executed). Assert every exact-match rule and bounded exception defined in **§3.1–§3.4**:
//!
//! - **Timing (§3.4)**: `|T_handoff(replacement) - T_handoff(original)| <= 140 MCLK` and `|(T_disp_off - T_disp_on)(replacement) - (T_disp_off - T_disp_on)(original)| <= 140 MCLK`; milestones `M0–M8` occur in identical order.
//! - **68000 CPU (§3.1)**: Exact match on all registers (`D0–D7`, `A0–A7`, `USP`, `SR = $2704`, `PC`, `IRD`, `IRC`), including `D2 == $CAFEBABE` preserved and `SR.X == 0` cleared from initial `CCR = $1F`.
//! - **Work RAM (§3.2)**: Exact byte-for-byte match on all **65,400** bytes outside `$FFC000–$FFC07F` (128 B) and `$FFFEF8–$FFFEFF` (8 B).
//! - **VDP, VRAM, CRAM, VSRAM (§3.3)**: Exact match on `R$00–R$17` (including live DMA length `$00/$00` and live DMA source counter `R$15/$16`), command latch (`false`), DMA (`false`), FIFO (`empty`), data-port code (`0x01`) and address (`$C7BE`), side-effect-free differential match against the original ROM under the same seed and profile on status bits `{9,8,7,6,5,3,1,0}` (mask `$03EB`) and pending flags `{vint_pending, hint_pending, ext_pending}` (`{true, true, false}` on the pinned `top-core` profile per `crates/top-vdp/src/lib.rs:145-166,290-301` at `5a794c3d`), all 128 B of CRAM, all 80 B of VSRAM (plus `$50–$7F` untouched on Cart F), and all **64,418** bytes of VRAM outside `$0C20–$0FFF` (992 B) and the three Plane A text slices `$C594–$C5BD`, `$C694–$C6BD`, `$C794–$C7BD` (126 B).
//! - **PSG, Z80, YM2612/YM3438, I/O, TMSS latches (§3.3)**: Exact match on PSG attenuations `[15,15,15,15]`, latch (Noise attenuation), period registers, and (at a common MCLK boundary) free-running PSG counters/LFSR; exact match on untouched Z80/YM/I/O state; exact match on `$A14101` bit 0 == `1` and `$A14000–$A14003 == [0x0000, 0x0000]`.
//!
//! ### 7.4 Failure-path, lockup, boot screen, and clean-room guards
//!
//! 1. **Failure-path parity (Carts C & D)**: Run both images for `10,000,000` MCLK past reset (well past `M5`). Assert for both images that:
//!    - External cartridge `/CE0` never serves an instruction fetch (specifically, no instruction fetch occurs while `$A14101` bit 0 == `1` and `PC` never reaches `$00001000`);
//!    - `$A14101` bit 0 == `0` (internal TMSS ROM re-mapped);
//!    - `PC` is executing inside the mapped boot ROM (`$00000200–$000007FF`) and remains trapped on the same halt address across subsequent cycles;
//!    - `SSP == $00FFFF00` (trampoline return popped the single stacked return address);
//!    - `$A14000–$A14003 == [0x0000, 0x0000]` (VDP re-locked);
//!    - VDP `R$01 == $04` (display OFF, black screen) and `SR` interrupt mask == `7`;
//!    - Work RAM outside `$FFC000–$FFC07F` (128 B) and **`$FFFEFC–$FFFEFF` (4 B)** matches the initial non-zero seed byte-for-byte (confirming `$FFFEF8–$FFFEFB` was not written on failure).
//! 2. **VDP re-lock enforcement (Cart E)**: On `top-core`'s locked-access export profile, verify the cartridge stalls on its first `$C00004` access under both images.
//! 3. **Boot screen visual regression & clean-room check (unconditional, runs without `TOP_MD_TMSS_ROM`)**:
//!    - Capture a full rendered field from our open replacement during the display-on window (`T_disp_on < T < T_disp_off`) and compare it with the committed golden hash for the notice in §6.1. Verify black (`CRAM[0]`) outside the three text rows, red (`CRAM[2]`) in the `NOT` cells, and white (`CRAM[1]`) in the rest of the text.
//!    - Assert the assembled open replacement binary is **exactly 2,048 bytes**, with the project metadata at `$0100–$01FF`. Allow the two functional protocol constants and the exact encoded notice when scanning for branding and licence strings.
//!
//! ---
//!
//! # Known unknowns
//!
//! New unknowns filed by this spec:
//!
//! 1. **U-0340** — Whether the canonical 2 KiB TMSS mask boot ROM (`3f50b76b0529db7f79c396b5e808cc0786ffc311`) is byte-identical across all standalone TMSS ASICs and regions (`315-5433`, `FC1004`/`FF1004`, Toshiba `T9N13BF`/`TC6158AF`, `FJ3002`, `FQ8007`; US/PAL/JP; Nomad/CDX/Wondermega/Genesis 3), and the exact relationship of MAME's 16 KiB `tmss_usa.bin` (`453fca4e1db6fae4a10657c4451bccbb71955628`) to the 2 KiB image.
//! 2. **U-0341** — Whether `/VRES` (front-panel/cartridge soft reset) and the 68000 `RESET` instruction preserve both `$A14101` and `$A14000` latches across every TMSS ASIC.
//!
//! Existing unknowns referenced by this spec:
//!
//! - U-0005 — Work RAM DRAM refresh period/waits affecting the RAM-resident delay loop.
//! - U-0010 — Undefined power-on Work RAM / VDP / VSRAM contents preserved outside initialised regions.
//! - U-0011 — Per-revision TMSS VDP lockout mechanism (including `315-5402`, `FC1004` `ext_jap` gating, and raw signature word reset state).
//! - U-0012 — Board revision fingerprints including VSRAM population on later revisions.
//! - U-0086 — 68000 `RESET` instruction peripheral scope.
//! - U-0098 — Z80 power-on state left untouched by TMSS.
//! - U-0141 — TMSS page decode, byte/word strobes, readback, and `/DTACK` edges.
//! - U-0142 — Nomad, CDX/Multi-Mega, and TeraDrive boot/bus differences.
//! - U-0170 — I/O chip Version nibble and power-on state.
//!
//! # References
//!
//! Confidence levels follow `docs/process/CLEAN-ROOM.md`: `hw-measured`,
//! `official`, `consensus`, `single-source`, `unknown`.
//!
//! 1. ``Sega`` — Sega, *Genesis Software Manual* (Rev. 02/24/92), p. 82 (startup security sequence) and ROM header specification (pp. 83–84), archived project notes `segaretro-mega-drive-official/genesissoftwaremanual.txt`; *Genesis Technical Overview 1.00*, pp. 4–10, 72–76; *Genesis Technical Bulletins* (address map `$A14000` security write-only word). `official`.
//!
//! 2. ``ROM`` — Agreement of two independent public disassemblies of the canonical 2,048-byte boot ROM (`MD5 d3293ebaaa7f4eb2a6766b68a0fb4609` / `SHA-1 3f50b76b0529db7f79c396b5e808cc0786ffc311`): `D1` (Tristan Seifert, MegaDrive Wiki `TMSS_Disassembly.zip`, 2012-07-04, loaded length `$0800`) and `D2` (Kelsey Boey, `WinFutureX/md-tmss@0dbbe69e98e043a88146c7895db67f180c220181:tmss.asm`). Used strictly to derive externally observable behaviour; no code, identifiers, text, or artwork copied. `single-source` (one canonical firmware image).
//!
//! 3. ``FC`` — `ref: Nuked-MD@594ca2a494104df559a907db7c8f5602a93b2078:tmss.c:31-74,106-112`, `fc1004.c:45-108`, `md.c:419-430`. Gate-level FC1004 TMSS model derived from die photographs (`single-source`, die-derived).
//!
//! 4. ``G`` — `ref: Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:core/genesis.c:49,308-335,394-455` and `core/cart_hw/md_cart.c:875-886`; issues [#69](https://github.com/ekeeke/Genesis-Plus-GX/issues/69), [#115](https://github.com/ekeeke/Genesis-Plus-GX/issues/115), [#350](https://github.com/ekeeke/Genesis-Plus-GX/issues/350). `single-source`.
//!
//! 5. ``B`` — `ref: blastem@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:genesis.c:1944-1988,3022-3085`. `single-source`.
//!
//! 6. ``A`` — `ref: archived ares reference@f14ca4059b788e1f8e57ccafa98d70b0bdfcb558:ares/md/cpu/cpu.cpp:14-25,111-118`, `ares/md/cpu/io.cpp:170-189`, `ares/md/bus/inline.hpp:6`. `single-source`.
//!
//! 7. ``M`` — `ref: mamedev/mame@d066f16134121f02a2fd9716582a17f8ee66f6d5:src/mame/sega/mdconsole.cpp:99-145,282-288`. `single-source`.
//!
//! 8. ``E`` — `ref: exodus-linux@ec0056151f3ff1c334d09ee375abb30a68fdfec5:Devices/MD1600IO/MDBusArbiter.cpp:598-615,1029-1035`. `single-source`.
//!
//! 9. ``VA`` — `ref: emu-russia/SEGAChips@1b378b45c8f0a88501ba593cc480dc5159149a8d:MDRevisions/Models.md`; `VA5` observations in [bus.md](bus.md#board-profiles) (`TmEE` thread `t=2191`). `single-source` (photographed board identities `hw-measured`).
//!
//! 10. ``TK`` — `wurthless-elektroniks/sega-tmss-killer-attiny85` (`readme.md`, hardware `/VRES` bypass tests on MD1 VA6 `315-5433` and MD2 VA1.8 `315-5660`/`FC1004`). `hw-measured` scoped strictly to those two tested boards.
//!
//! 11. ``TD`` — `mikepavone/teradrive_tmss_disassembly` (`teradrive_tmss.s68`, 4 KiB TeraDrive boot/TMSS ROM). `single-source` (TeraDrive contrast only).
//!
//! 12. ``MC`` — Motorola *MC68000 User's Manual* (MC68000UM), §8 instruction execution times and [m68000.md](m68000.md). `official`.
//!
//! 13. ``PL`` — Sik / Plutiedev, [ROM Header](https://plutiedev.com/rom-header) and [Hardware Issues](https://plutiedev.com/hardware-issues). `consensus` for header conventions, `single-source` for hardware notes.
use alloc::{boxed::Box, sync::Arc};

use top_bus::{Class, CycleKind, CycleReq, CycleStatus, Receiving, RecordPhase, Size, Transaction};
use top_state::{MemBlock, MemClass, MemId, StateError, pod_struct, xxh64};
use top_time::Time;

use crate::{Exec, Execution, Storage, exec::SubmitError};

use super::{
    BUSREQ, MAIN, MAIN_CLOCK, RESETS, Resource, SOUND, TIMEBASE,
    decode::{Map, Route, Target, bus_word, byte_value, lower, upper},
    effects::Object,
    scheduler::{Arbiter, GrantClass, Mode, align},
};

pub(super) const HOST_CAPACITY: u16 = 64;
const HOST_SLOTS: usize = HOST_CAPACITY as usize;

/// A periodic refresh profile, in MD ticks.
///
/// The collision rule is the **lockstep crossing profile** that
/// `docs/specs/md/bus.md` permits and tags `unknown`: a qualified beat pays
/// `wait` when its half-open `[grant, nominal end)` contains a period
/// boundary, and a boundary no beat contains is dropped. It is not the
/// measured rule. The measurement (Kabuto) is that the next bus access
/// after each period is slowed; whether an idle gap defers or drops the
/// charge is U-0005. Timing-sensitive test ROMs must not be gated on this
/// profile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refresh {
    pub period: u32,
    pub phase: u32,
    /// Added 68000 clocks on a qualified beat.
    pub wait: u8,
}

impl Default for Refresh {
    fn default() -> Self {
        Self {
            period: 1,
            phase: 0,
            wait: 0,
        }
    }
}

pod_struct!(Refresh { 1 => period: u32, 2 => phase: u32, 3 => wait: u8 });

impl Refresh {
    pub(super) fn extra(self, start: u64, length: u64) -> u64 {
        // SPEC-QUESTION: 1. Gap-expiring half-open crossing is a lockstep
        // placeholder (bus.md, U-0005), including phase zero.
        let period = u64::from(self.period);
        let phase = u64::from(self.phase);
        let origin = start % period;
        let offset = if origin <= phase {
            phase - origin
        } else {
            period - (origin - phase)
        };
        if offset < length {
            u64::from(self.wait) * u64::from(MAIN_CLOCK.period.get())
        } else {
            0
        }
    }

    fn valid(self, max_wait: u8) -> bool {
        self.phase < self.period && self.wait <= max_wait
    }
}

/// Straps and selectable baseline board policies from the MD bus spec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent straps and board policies.
pub struct Board {
    pub overseas: bool,
    pub pal: bool,
    pub version: u8,
    pub tmss: bool,
    pub boot_tmss: bool,
    pub tas_work_ram_write: bool,
    pub external_refresh: Option<Refresh>,
    pub work_refresh: Option<Refresh>,
    /// Compare alternate same-edge arbitration for the lockstep gate.
    pub reverse_priority: bool,
}

pod_struct!(Board {
    1 => overseas: bool, 2 => pal: bool, 3 => version: u8, 4 => tmss: bool,
    5 => boot_tmss: bool, 6 => tas_work_ram_write: bool,
    7 => external_refresh: Option<Refresh>, 8 => work_refresh: Option<Refresh>,
    9 => reverse_priority: bool,
});

impl Board {
    /// Baseline cartridge boot with early-board straps. Refresh phase and
    /// collision rules are placeholders. Work RAM refresh is configurable.
    pub const EARLY_NTSC: Self = Self {
        overseas: true,
        pal: false,
        version: 0,
        tmss: false,
        boot_tmss: false,
        tas_work_ram_write: false,
        external_refresh: Some(Refresh {
            period: 2688,
            phase: 0,
            wait: 2,
        }),
        work_refresh: None,
        reverse_priority: false,
    };

    /// Configure cartridge boot and return the image for the selected board.
    /// Hosts pass a verified file, or an empty slice to use our open firmware.
    #[must_use]
    pub fn select_tmss(&mut self, enabled: bool, supplied: Box<[u8]>) -> Box<[u8]> {
        self.boot_tmss = enabled;
        if enabled {
            // Enabling firmware on the early-board preset selects the TMSS
            // version strap. Honor the straps on explicitly supplied TMSS boards.
            if !self.tmss && self.version == 0 {
                self.version = 1;
            }
            self.tmss = true;
            if supplied.is_empty() {
                return super::OPEN_TMSS_ROM.as_slice().into();
            }
        }
        supplied
    }

    pub(super) fn validate(self, tmss_rom: &[u8]) -> Result<(), StateError> {
        if self.version > 15
            || (self.boot_tmss && tmss_rom.is_empty())
            || !(tmss_rom.is_empty() || (self.tmss && tmss_rom.len() == 2048))
            || self.external_refresh.is_some_and(|r| !r.valid(2))
            || self.work_refresh.is_some_and(|r| !r.valid(3))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn fingerprint(self, firmware: &[u8]) -> u64 {
        let digest = top_state::scalar_hash([0; 4], *b"BRD ", &self);
        xxh64(digest, firmware)
    }

    const fn version(self) -> u8 {
        0x20 | ((self.overseas as u8) << 7) | ((self.pal as u8) << 6) | self.version
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PinChange {
    pub at: u64,
    pub asserted: bool,
}

impl PinChange {
    pub const NONE: Self = Self {
        at: u64::MAX,
        asserted: false,
    };
}

pod_struct!(PinChange { 1 => at: u64, 2 => asserted: bool });

#[derive(Clone, Copy)]
pub(super) struct HostChange {
    pub at: u64,
    pub asserted: bool,
    pub input: Option<HostInput>,
}

pod_struct!(HostChange { 1 => at: u64, 2 => asserted: bool, 3 => input: Option<HostInput> });

impl HostChange {
    const NONE: Self = Self {
        at: u64::MAX,
        asserted: false,
        input: None,
    };
}

#[derive(Clone, Copy, Default)]
pub(super) struct HostInput {
    pub port: top_io::PortId,
    pub record: top_io::InputRecord,
}

pod_struct!(HostInput { 1 => port: top_io::PortId, 2 => record: top_io::InputRecord });

#[derive(Clone, Copy)]
pub struct IslandScalars<const N: usize> {
    pub(super) main: top_m68000::Scalars,
    pub(super) sound: top_z80::Z80State,
    pub(super) board: Scalars<N>,
}

pod_struct!([const N: usize] IslandScalars<N> { 1 => board: Scalars<N>, 2 => main: top_m68000::Scalars, 3 => sound: top_z80::Z80State });

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent physical pin and map latches.
pub(super) struct Scalars<const N: usize> {
    pub transactions: [Transaction; N],
    targets: [Target; N],
    addresses: [u32; N],
    resources: [u8; N],
    pub reservations: [Arbiter; 2],
    pub svp_buses: [Arbiter; 2],
    // Exceptional DMA/VDP blocking is separate from the fixed handoff.
    pub bank_resume: u64,
    // Projected main exclusion while an outward bank byte is still open.
    pub bank_main_end: u64,
    pub mode: [Mode; N],
    pub reset: [Receiving<1>; N],
    pub decided: [u64; N],
    pub awaiting_release: [bool; N],
    pub open_ready: [Option<u64>; N],
    pub busreq: Receiving<0>,
    pub busack: Receiving<0>,
    pub ack_pending: PinChange,
    pub sound_wake: Option<u64>,
    pub main_wake: Option<u64>,
    pub host: [HostChange; HOST_SLOTS],
    pub pin: bool,
    bank: u16,
    pub(super) residue: u16,
    signature: [u16; 2],
    boot_internal: bool,
    development: bool,
    pub e_origin: u64,
    host_reset: bool,
    sound_reset: bool,
}

pod_struct!([const N: usize] Scalars<N> {
    1 => transactions: [Transaction; N], 2 => targets: [Target; N],
    3 => addresses: [u32; N], 4 => resources: [u8; N],
    5 => reservations: [Arbiter; 2], 6 => mode: [Mode; N],
    7 => reset: [Receiving<1>; N], 8 => decided: [u64; N],
    9 => busreq: Receiving<0>, 10 => busack: Receiving<0>,
    11 => ack_pending: PinChange, 12 => sound_wake: Option<u64>,
    13 => host: [HostChange; HOST_SLOTS], 14 => pin: bool,
    15 => bank: u16 => 0..512, 16 => residue: u16,
    17 => signature: [u16; 2], 18 => boot_internal: bool,
    19 => development: bool, 20 => e_origin: u64, 21 => host_reset: bool, 22 => sound_reset: bool,
    23 => awaiting_release: [bool; N], 24 => open_ready: [Option<u64>; N], 25 => main_wake: Option<u64>, 26 => svp_buses: [Arbiter; 2], 27 => bank_resume: u64, 28 => bank_main_end: u64,
});

// Portable board schema before fixed bank-access budgets.
#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent physical pin and map latches.
pub(super) struct ScalarsV3<const N: usize> {
    pub transactions: [Transaction; N],
    targets: [Target; N],
    addresses: [u32; N],
    resources: [u8; N],
    pub reservations: [Arbiter; 2],
    pub svp_buses: [Arbiter; 2],
    pub mode: [Mode; N],
    pub reset: [Receiving<1>; N],
    pub decided: [u64; N],
    pub awaiting_release: [bool; N],
    pub open_ready: [Option<u64>; N],
    pub busreq: Receiving<0>,
    pub busack: Receiving<0>,
    pub ack_pending: PinChange,
    pub sound_wake: Option<u64>,
    pub main_wake: Option<u64>,
    pub host: [HostChange; HOST_SLOTS],
    pub pin: bool,
    bank: u16,
    residue: u16,
    signature: [u16; 2],
    boot_internal: bool,
    development: bool,
    pub e_origin: u64,
    host_reset: bool,
    sound_reset: bool,
}

pod_struct!([const N: usize] ScalarsV3<N> {
    1 => transactions: [Transaction; N], 2 => targets: [Target; N],
    3 => addresses: [u32; N], 4 => resources: [u8; N],
    5 => reservations: [Arbiter; 2], 6 => mode: [Mode; N],
    7 => reset: [Receiving<1>; N], 8 => decided: [u64; N],
    9 => busreq: Receiving<0>, 10 => busack: Receiving<0>,
    11 => ack_pending: PinChange, 12 => sound_wake: Option<u64>,
    13 => host: [HostChange; HOST_SLOTS], 14 => pin: bool,
    15 => bank: u16 => 0..512, 16 => residue: u16,
    17 => signature: [u16; 2], 18 => boot_internal: bool,
    19 => development: bool, 20 => e_origin: u64, 21 => host_reset: bool, 22 => sound_reset: bool,
    23 => awaiting_release: [bool; N], 24 => open_ready: [Option<u64>; N], 25 => main_wake: Option<u64>, 26 => svp_buses: [Arbiter; 2],
});

impl<const N: usize> From<Scalars<N>> for ScalarsV3<N> {
    fn from(s: Scalars<N>) -> Self {
        Self {
            transactions: s.transactions,
            targets: s.targets,
            addresses: s.addresses,
            resources: s.resources,
            reservations: s.reservations,
            svp_buses: s.svp_buses,
            mode: s.mode,
            reset: s.reset,
            decided: s.decided,
            awaiting_release: s.awaiting_release,
            open_ready: s.open_ready,
            busreq: s.busreq,
            busack: s.busack,
            ack_pending: s.ack_pending,
            sound_wake: s.sound_wake,
            main_wake: s.main_wake,
            host: s.host,
            pin: s.pin,
            bank: s.bank,
            residue: s.residue,
            signature: s.signature,
            boot_internal: s.boot_internal,
            development: s.development,
            e_origin: s.e_origin,
            host_reset: s.host_reset,
            sound_reset: s.sound_reset,
        }
    }
}

impl<const N: usize> From<ScalarsV3<N>> for Scalars<N> {
    fn from(s: ScalarsV3<N>) -> Self {
        // A pre-contract pending byte may already have spent more than
        // its fixed budget behind CPU fetches. Keep the saved handoff
        // frontier as its migration origin rather than projecting a new
        // completion into the old request's past.
        let bank_resume = if s
            .transactions
            .get(usize::from(SOUND))
            .is_some_and(|r| r.phase() == RecordPhase::Posted && r.req().addr >= 0x8000)
        {
            align(
                usize::from(SOUND),
                s.reservations
                    .iter()
                    .filter_map(|r| r.release_edge())
                    .max()
                    .unwrap_or(0),
            )
        } else {
            0
        };
        Self {
            transactions: s.transactions,
            targets: s.targets,
            addresses: s.addresses,
            resources: s.resources,
            reservations: s.reservations,
            svp_buses: s.svp_buses,
            mode: s.mode,
            reset: s.reset,
            decided: s.decided,
            awaiting_release: s.awaiting_release,
            open_ready: s.open_ready,
            busreq: s.busreq,
            busack: s.busack,
            ack_pending: s.ack_pending,
            sound_wake: s.sound_wake,
            main_wake: s.main_wake,
            host: s.host,
            pin: s.pin,
            bank: s.bank,
            residue: s.residue,
            signature: s.signature,
            boot_internal: s.boot_internal,
            development: s.development,
            e_origin: s.e_origin,
            host_reset: s.host_reset,
            sound_reset: s.sound_reset,
            bank_resume,
            bank_main_end: 0,
        }
    }
}

impl<const N: usize> Scalars<N> {
    #[cfg(test)]
    pub fn seed_bank(&mut self, bank: u16) {
        self.bank = bank;
    }
    pub fn bank_value(&self) -> u16 {
        self.bank
    }

    /// Write the wake latches, which nothing will read again, in their one
    /// spelling, given each CPU's clock. The scheduler clears a wake lazily,
    /// when it next enters the CPU, so its live value at a cut depends on
    /// where a run call ended: Play can run a CPU past its wake, where Exact
    /// stops at every edge. Once settled it changes no schedule: a CPU that
    /// is not dormant and has reached its wake needs no wake. (The reset
    /// wait needs no settling: the CPU's exit phase clears it, reference 251.)
    pub fn settle_latches(&mut self, now: [u64; 2], modes: [Mode; 2]) {
        let stale = |wake: Option<u64>, i: usize| {
            wake.filter(|edge| modes[i] == Mode::Dormant || *edge > now[i])
        };
        self.main_wake = stale(self.main_wake, 0);
        self.sound_wake = stale(self.sound_wake, 1);
    }

    pub fn validate(&self, config: &Board) -> Result<(), StateError> {
        for (i, record) in self.transactions.iter().enumerate() {
            if !record.is_valid()
                || (record.phase() != RecordPhase::Idle
                    && (usize::from(record.req().master) != i
                        || record.req().request.domain != MAIN_CLOCK.domain))
                || (record.phase() == RecordPhase::Idle && self.route(i) != EMPTY_ROUTE)
                || (matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
                    && u16::from(self.targets[i] as u8) != record.target())
                || self.resources[i] & !3 != 0
                || self.decided[i] > self.reset[i].edge_id
                || self.open_ready[i].is_some_and(|at| {
                    self.mode[i] != Mode::Waiting
                        || record.pending_effect().is_none_or(|effect| effect <= at)
                })
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let invalid_host = self.host.windows(2).any(|pair| pair[0].at > pair[1].at)
            || self.host.iter().any(|e| {
                (e.at == u64::MAX && (e.asserted || e.input.is_some()))
                    || (e.asserted && e.input.is_some())
            });
        let invalid_reset = self.reset.iter().any(|r| {
            r.level > 1
                || r.prev > 1
                || r.seen > 1
                || r.was > 1
                || r.changed_at.domain != MAIN_CLOCK.domain
                || r.seen_at > r.tap_edge
                || !r.captures_valid(RESET_ASSERTED)
        });
        let sound = &self.transactions[usize::from(SOUND)];
        let invalid_bank = self.bank_main_end != 0
            && (sound.phase() != RecordPhase::Granted
                || sound.timing().end.is_some()
                || !self.route(usize::from(SOUND)).uses(super::Resource::Main)
                || !self.reservations[0].holds_open(SOUND)
                || !self.reservations[1].holds_open(SOUND));
        if invalid_bank
            || self.bank_resume % u64::from(super::SOUND_CLOCK.period.get()) != 0
            || invalid_host
            || invalid_reset
            || self
                .reservations
                .iter()
                .chain(&self.svp_buses)
                .any(|arb| !arb.valid(N))
            || (self.boot_internal && !config.tmss)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub fn validate_profile(&self, pbc: bool) -> Result<(), StateError> {
        for (i, record) in self.transactions.iter().enumerate() {
            let route = self.route(i);
            if route.target.is_pbc() && (!pbc || i != usize::from(SOUND))
                || pbc
                    && matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
                    && (i != usize::from(SOUND)
                        || route != super::decode::pbc_sound(record.req())
                        || record.req().size != Size::Byte)
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if self.host.iter().filter_map(|e| e.input).any(|input| {
            input.record.is_converter_pause() && (!pbc || input.port != top_io::PortId::One)
        }) {
            return Err(StateError::InvalidScalar);
        }
        if pbc
            && (self.reset[0].level != RESET_ASSERTED
                || self.reset[0].seen != RESET_ASSERTED
                || self.sound_reset
                || self.reset[usize::from(SOUND)].level != u8::from(self.host_reset)
                || self.boot_internal
                || self.main_wake.is_some()
                || self.busreq.level != 0
                || self.busack.level != 0
                || self.ack_pending != PinChange::NONE
                || self.bank != 0
                || self.reservations[0] != Arbiter::FREE
                || self.transactions.iter().enumerate().any(|(i, tx)| {
                    i != usize::from(SOUND)
                        && (self.mode[i] != Mode::Dormant || tx.phase() != RecordPhase::Idle)
                }))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub const fn route(&self, i: usize) -> Route {
        Route {
            target: self.targets[i],
            address: self.addresses[i],
            buses: self.resources[i],
        }
    }

    pub fn set_route(&mut self, i: usize, route: Route) {
        self.targets[i] = route.target;
        self.addresses[i] = route.address;
        self.resources[i] = route.buses;
    }

    pub fn clear_route(&mut self, i: usize) {
        self.set_route(i, EMPTY_ROUTE);
    }

    pub fn queue_reset(&mut self, at: u64, asserted: bool) -> Result<(), SubmitError> {
        self.queue(HostChange {
            at,
            asserted,
            input: None,
        })
    }

    pub fn queue(&mut self, change: HostChange) -> Result<(), SubmitError> {
        let at = change.at;
        if at == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        let free = self
            .host
            .iter()
            .position(|event| event.at == u64::MAX)
            .ok_or(SubmitError::Full)?;
        let position = self.host[..free].partition_point(|event| event.at <= at);
        self.host[position..=free].rotate_right(1);
        self.host[position] = change;
        Ok(())
    }

    pub fn pop_host(&mut self) -> Option<HostChange> {
        let event = self.host[0];
        if event.at == u64::MAX {
            return None;
        }
        self.host.rotate_left(1);
        self.host[HOST_SLOTS - 1] = HostChange::NONE;
        Some(event)
    }
}

// Every reset receiver on this board has one stage and counts changes
// into the asserted level (`RESETS`, `chips::RECEIVERS`).
const RESET_ASSERTED: u8 = 1;
const _: () = {
    assert!(matches!(
        RESETS[0].edge_rule,
        top_bus::EdgeRule::Into(RESET_ASSERTED)
    ));
    assert!(matches!(
        RESETS[1].edge_rule,
        top_bus::EdgeRule::Into(RESET_ASSERTED)
    ));
};

const EMPTY_ROUTE: Route = Route {
    target: Target::Open,
    address: 0,
    buses: 0,
};

pub(super) struct BoardState<const N: usize> {
    // Entry-local execution debit: drained before the scheduler can yield.
    pub bank_stolen: u32,
    pub config: Board,
    pub svp: bool,
    pub pbc: bool,
    pub state: Scalars<N>,
    // External source mutations; runtime effects refresh their own slots.
    pub schedule_dirty: u8,
    #[cfg(test)]
    pub capture_host_reset_at_write: bool,
    // Derived from each latched CPU grant and the fixed storage map.
    pub grant_classes: [Option<GrantClass>; N],
    pub work: MemBlock,
    pub sound: MemBlock,
    pub(super) fixture_rom: Arc<[u8]>,
    firmware: Box<[u8]>,
}

impl<const N: usize> BoardState<N> {
    #[cfg(any(test, feature = "calendar-verify"))]
    pub(super) fn oracle_copy(&self, receivers: &[top_bus::Receiver; N]) -> Self {
        let mut copy = Self::new(
            self.config,
            self.fixture_rom.as_ref().into(),
            self.firmware.clone(),
            receivers,
        );
        copy.state = self.state;
        copy.svp = self.svp;
        copy.pbc = self.pbc;
        copy.bank_stolen = self.bank_stolen;
        copy.schedule_dirty = self.schedule_dirty;
        copy.grant_classes = self.grant_classes;
        assert!(copy.work.write(0, self.work.bytes()));
        assert!(copy.sound.write(0, self.sound.bytes()));
        #[cfg(test)]
        {
            copy.capture_host_reset_at_write = self.capture_host_reset_at_write;
        }
        copy
    }

    pub fn new(
        config: Board,
        fixture_rom: Box<[u8]>,
        firmware: Box<[u8]>,
        receivers: &[top_bus::Receiver; N],
    ) -> Self {
        let block = |key, len| MemBlock::new(MemId { path: [0; 4], key }, MemClass::Volatile, len);
        Self {
            config,
            fixture_rom: fixture_rom.into(),
            svp: false,
            pbc: false,
            firmware,
            work: block(1, 0x10000),
            sound: block(2, 0x2000),
            schedule_dirty: 0,
            grant_classes: [None; N],
            #[cfg(test)]
            capture_host_reset_at_write: false,
            bank_stolen: 0,
            state: Scalars {
                transactions: [Transaction::default(); N],
                targets: [Target::Open; N],
                addresses: [0; N],
                resources: [0; N],
                reservations: [Arbiter::FREE; 2],
                svp_buses: [Arbiter::FREE; 2],
                bank_resume: 0,
                bank_main_end: 0,
                mode: core::array::from_fn(|i| if i == 1 { Mode::Dormant } else { Mode::Running }),
                reset: core::array::from_fn(|i| {
                    Receiving::new(u8::from(i == 1), Time::md(0), receivers[i].filter)
                }),
                decided: [0; N],
                awaiting_release: core::array::from_fn(|i| i == 1),
                open_ready: [None; N],
                busreq: Receiving::default(),
                busack: Receiving::default(),
                ack_pending: PinChange::NONE,
                sound_wake: None,
                main_wake: None,
                host: [HostChange::NONE; HOST_SLOTS],
                pin: false,
                bank: 0,
                residue: 0xffff,
                signature: [0; 2],
                boot_internal: config.boot_tmss,
                development: false,
                e_origin: 0,
                host_reset: false,
                sound_reset: true,
            },
        }
    }

    #[cfg(test)]
    pub(super) fn foreign_work_word(&mut self, addr: u32, write: Option<u16>) -> u16 {
        let index = (addr as usize & 0xffff) / 2;
        let old = storage_sample(StorageSample::Word(self.work.bytes()), index * 2).0;
        if let Some(value) = write {
            let ok = self.work.set_lane(index, value, true, true);
            assert!(ok);
        }
        old
    }

    pub fn effect_map_inputs(&self) -> (u16, [u16; 2], bool, bool) {
        (
            self.state.bank,
            self.state.signature,
            self.state.boot_internal,
            self.state.development,
        )
    }

    #[cfg(test)]
    pub(super) fn storage_backdoor(&mut self, at: u64) {
        let line = &mut self.state.busreq;
        line.drive(&TIMEBASE, &BUSREQ, 1, Time::md(at));
    }

    pub fn has_fixture_rom(&self) -> bool {
        !self.fixture_rom.is_empty()
    }

    pub(super) fn firmware_byte(&self, index: usize) -> Option<u8> {
        self.firmware.get(index & 0x7ff).copied()
    }

    pub(super) fn diagnostic_tmss(&self) -> crate::DiagnosticEvent {
        crate::DiagnosticEvent::Tmss {
            boot_rom: self.internal_boot(),
            unlocked: self.vdp_unlocked(),
        }
    }

    pub fn internal_boot(&self) -> bool {
        self.state.boot_internal && !self.firmware.is_empty()
    }

    fn vdp_unlocked(&self) -> bool {
        !self.config.tmss || self.state.signature == [0x5345, 0x4741]
    }

    pub(super) fn cold_export_vdp_locked(&self) -> bool {
        // The native board starts with no captured main RESET assertions.
        // A front-panel pulse advances this receiver, including after reload.
        self.state.reset[0].edge_id == 0
            && self.config.overseas
            && !self.vdp_unlocked()
            && !self.internal_boot()
    }

    pub fn route(&self, req: &CycleReq) -> Route {
        self.route_profile(req, self.pbc)
    }

    #[inline]
    pub(super) fn route_profile(&self, req: &CycleReq, pbc: bool) -> Route {
        if pbc && req.master == SOUND {
            return super::decode::pbc_sound(req);
        }
        if req.master == SOUND
            && req.addr <= 0x3fff
            && !matches!(
                req.kind,
                CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
            )
        {
            return Route {
                target: Target::SoundRam,
                address: req.addr,
                buses: Resource::Sound.bit(),
            };
        }
        Map {
            bank: self.state.bank,
            sound_accessible: self.state.busack.level != 0
                && self.state.busreq.level != 0
                && self.state.reset[1].level == 0,
            tmss: self.config.tmss,
            internal_boot: self.internal_boot(),
            // SPEC-QUESTION: 6. Use the baseline missing-/DTACK profile
            // pending per-ASIC signature qualification and re-lock traces.
            unlocked: self.vdp_unlocked(),
        }
        .route(req)
    }

    pub fn host_reset(&mut self, change: HostChange) {
        self.schedule_dirty |= 3;
        let at = Time::md(change.at);
        if super::pbc::WARM_RESET_Z80_ONLY && self.pbc {
            self.state.host_reset = change.asserted;
            self.drive_sound_reset(at);
            return;
        }
        let reset = &mut self.state.reset[0];
        let driven = at;
        #[cfg(test)]
        let driven = if self.capture_host_reset_at_write && change.asserted {
            Time::md(at.edge.saturating_sub(1))
        } else {
            driven
        };
        reset.drive(&TIMEBASE, &RESETS[0], u8::from(change.asserted), driven);
        #[cfg(test)]
        if self.capture_host_reset_at_write && change.asserted {
            // Script a write to the receiving stage at the host change's
            // instant, independent of the front-panel reset latency.
            reset.advance(&TIMEBASE, &RESETS[0], at);
        }
        // SPEC-QUESTION: 2. Front-panel reset scope is profile policy.
        self.state.host_reset = change.asserted;
        self.drive_sound_reset(at);
        if change.asserted {
            self.state.signature = [0; 2];
            self.state.boot_internal = self.config.boot_tmss;
        }
    }

    pub(super) fn enter_pbc(&mut self) {
        self.pbc = true;
        self.state.mode.fill(Mode::Dormant);
        self.state.mode[usize::from(SOUND)] = Mode::Running;
        self.state.reset[0] = Receiving::new(1, Time::md(0), RESETS[0].filter);
        self.state.reset[1] = Receiving::new(0, Time::md(0), RESETS[1].filter);
        self.state.awaiting_release[0] = true;
        self.state.awaiting_release[1] = false;
        self.state.sound_reset = false;
        assert!(self.sound.set(0x1fff, 0x06));
    }

    fn drive_sound_reset(&mut self, at: Time) {
        self.schedule_dirty |= 1 << SOUND;
        let level = u8::from(self.state.host_reset || self.state.sound_reset);
        let reset = &mut self.state.reset[1];
        if reset.level != level {
            reset.drive(&TIMEBASE, &RESETS[1], level, at);
        }
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // Board sampling keeps separate inputs for device and storage paths.
    pub fn read<X: Exec>(
        &self,
        route: Route,
        req: &CycleReq,
        at: u64,
        exec: &mut Execution<'_, X>,
        device: Option<(u16, u16)>,
        storage: Option<Object>,
        linear_rom: Option<top_cart::LinearRom<'_>>,
        audit_foreign: Option<u16>,
    ) -> (u32, CycleStatus) {
        if req.kind.is_write() || req.kind == CycleKind::Pin {
            return (0, CycleStatus::Ok);
        }
        let addr = route.address;
        let index = addr as usize;
        if storage == Some(Object::Sound) && req.size == Size::Byte {
            let result = (
                u32::from(storage_sample(StorageSample::Sound(self.sound.bytes()), index).0),
                CycleStatus::Ok,
            );
            audit(exec, Storage::SoundRam, req, Class::Sample, at, 3, result);
            return result;
        }
        let (value, driven) = if let Some(storage) = storage {
            match storage {
                Object::Cartridge => match linear_rom {
                    Some(rom) => storage_sample(StorageSample::Linear(rom, req, addr), index),
                    None => storage_sample(StorageSample::Word(&self.fixture_rom), index),
                },
                Object::Firmware => {
                    storage_sample(StorageSample::Word(&self.firmware), index & 0x7ff)
                }
                Object::Work => {
                    storage_sample(StorageSample::Word(self.work.bytes()), index & 0xffff)
                }
                Object::Sound => duplicate(
                    storage_sample(StorageSample::Sound(self.sound.bytes()), index)
                        .0
                        .to_le_bytes()[0],
                ),
                _ => unreachable!("composition rejected a non-storage object"),
            }
        } else if let Some(value) = device {
            value
        } else {
            match route.target {
                Target::SoundFloat | Target::Bank if req.master == MAIN => duplicate(0xff),
                Target::Version => duplicate(self.config.version()),
                // Isolated scheduler fixtures supply no chip endpoints.
                Target::Io | Target::Ym | Target::VdpData | Target::VdpCounter
                    if cfg!(any(test, feature = "md-bench")) =>
                {
                    (0, 0xffff)
                }
                Target::VdpStatus if cfg!(any(test, feature = "md-bench")) => (0, 0x03ff),
                Target::BusRequest if req.master == SOUND && upper(req, addr) => (0x0100, 0x0100),
                Target::BusRequest if upper(req, addr) => {
                    let at = Time::md(at);
                    let before = |line: &Receiving<0>| {
                        if line.changed_at == at {
                            line.prev
                        } else {
                            line.level
                        }
                    };
                    let reset = &self.state.reset[1];
                    let reset = if reset.changed_at == at {
                        reset.prev
                    } else {
                        reset.level
                    };
                    let granted = before(&self.state.busack) != 0
                        && before(&self.state.busreq) != 0
                        && reset == 0;
                    (u16::from(!granted) << 8, 0x0100)
                }
                Target::Signature => (self.state.signature[(index >> 1) & 1], 0xffff),
                Target::Autovector => return (24 + ((req.addr >> 1) & 7), CycleStatus::Ok),
                _ => (0, 0),
            }
        };
        // SPEC-QUESTION: 4. Power-on residue and lane decay are unknown.
        let reads_residue = driven != 0xffff && req.master != SOUND;
        let residue = if reads_residue {
            if let Some(foreign) = audit_foreign
                && let super::effects::Access::Shared(owner, bus) =
                    Object::Residue.access(N > 2, foreign)
                && req.master != owner
                && !self.state.reservations[bus as usize].holds_through(req.master, at)
            {
                exec.audit_access(
                    Storage::Residue,
                    req.master,
                    at,
                    crate::AuditDeclaration::Witness(bus),
                );
            }
            self.state.residue
        } else {
            0xffff
        };
        let word = (value & driven) | (residue & !driven);
        let [high, low] = word.to_be_bytes();
        let (data, mask) = if req.size == Size::Byte {
            if addr & 1 == 0 {
                (u32::from(high), 0xff00)
            } else {
                (u32::from(low), 0xff)
            }
        } else {
            (u32::from(word), 0xffff)
        };
        let result = (
            data,
            if driven & mask == 0 {
                CycleStatus::OpenBus
            } else {
                CycleStatus::Ok
            },
        );
        if audit_foreign.is_some() {
            let storage = match route.target {
                Target::Cartridge | Target::Svp if !exec.serial_cart_stream() => {
                    Some((Storage::Cartridge, master_mask::<N>()))
                }
                Target::TmssRom => Some((Storage::TmssRom, master_mask::<N>())),
                Target::WorkRam => Some((Storage::WorkRam, master_mask::<N>())),
                Target::SoundRam => Some((Storage::SoundRam, 3)),
                Target::BusRequest if req.master == MAIN && upper(req, addr) => {
                    Some((Storage::BusControl, 3))
                }
                Target::Signature => Some((Storage::BoardLatches, 3)),
                Target::VdpData | Target::VdpStatus | Target::VdpCounter => {
                    Some((Storage::VdpPort, 3))
                }
                _ => None,
            };
            if let Some((storage, peers)) = storage {
                exec.storage(storage, req, Class::Sample, at, peers, result);
            }
            if reads_residue {
                exec.storage(Storage::Residue, req, Class::Sample, at, 1, result);
            }
        }
        result
    }

    #[allow(clippy::too_many_lines, clippy::too_many_arguments)] // Board write decode and its storage hooks.
    pub fn change<X: Exec>(
        &mut self,
        route: Route,
        req: &CycleReq,
        data: u32,
        at: u64,
        storage: Option<Object>,
        exec: &mut Execution<'_, X>,
        receipt: impl FnOnce() -> (top_bus::Timing, CycleStatus),
    ) {
        let result = (data, CycleStatus::Ok);
        if req.kind == CycleKind::Fetch && req.master == MAIN {
            storage_change(
                StorageChange::Residue(&mut self.state.residue, data),
                req,
                0,
            );
            audit(exec, Storage::Residue, req, Class::Change, at, 1, result);
        }
        if let Some(storage) = storage {
            if req.kind.is_write() {
                match storage {
                    Object::Sound => {
                        storage_change(StorageChange::Sound(&mut self.sound), req, route.address);
                        if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_RAM_WRITES {
                            observe_ram_write(exec, req, route.address, at, top_bus::MdRam::Sound);
                        }
                        audit(exec, Storage::SoundRam, req, Class::Change, at, 3, result);
                    }
                    Object::Work
                        if req.kind != CycleKind::RmwWrite || self.config.tas_work_ram_write =>
                    {
                        storage_change(StorageChange::Work(&mut self.work), req, route.address);
                        if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_RAM_WRITES {
                            observe_ram_write(exec, req, route.address, at, top_bus::MdRam::Work);
                        }
                        audit(
                            exec,
                            Storage::WorkRam,
                            req,
                            Class::Change,
                            at,
                            master_mask::<N>(),
                            result,
                        );
                    }
                    _ => {}
                }
            }
            return;
        }
        if req.kind == CycleKind::Pin {
            self.state.pin = req.data != 0;
            audit(
                exec,
                Storage::BoardLatches,
                req,
                Class::Change,
                at,
                3,
                result,
            );
        }
        if !req.kind.is_write() {
            return;
        }
        let addr = route.address;
        let word = bus_word(req);
        match route.target {
            Target::Bank => {
                self.state.bank = (self.state.bank >> 1) | (u16::from(byte_value(req) & 1) << 8);
                audit(exec, Storage::Bank, req, Class::Change, at, 3, result);
            }
            Target::MemoryMode if upper(req, addr) => {
                self.state.development = word & 0x100 != 0;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::BusRequest if upper(req, addr) => {
                audit(exec, Storage::BusControl, req, Class::Change, at, 3, result);
                let level = u8::from(word & 0x100 != 0);
                if self.state.busreq.level != level {
                    self.state
                        .busreq
                        .drive(&TIMEBASE, &BUSREQ, level, Time::md(at));
                    if X::OBSERVED && <X::Obs as top_bus::Observer>::MD_EVENTS {
                        use top_bus::{Observer, observe as obs};
                        let (timing, status) = receipt();
                        let cause = super::scheduler::bus_cause(
                            req,
                            route,
                            timing,
                            status,
                            self.config.reverse_priority,
                        );
                        let fact = obs::ObservationFact::new(
                            obs::CLAIM_Z80_REQUEST,
                            obs::KIND_Z80_BUS_REQUEST,
                            obs::SOURCE_Z80_OWNERSHIP,
                            obs::SOURCE_Z80,
                            Time::md(at),
                            cause,
                            obs::Detail::Ownership {
                                asserted: level != 0,
                                decision: None,
                            },
                        );
                        if let Some(observer) = exec.exec.observer() {
                            observer.md_fact(fact);
                        }
                    }
                    self.state.sound_wake = Some(align(usize::from(SOUND), at.saturating_add(1)));
                }
            }
            Target::Reset if upper(req, addr) => {
                self.state.sound_reset = word & 0x100 == 0;
                self.drive_sound_reset(Time::md(at));
                audit(exec, Storage::BusControl, req, Class::Change, at, 3, result);
            }
            Target::Signature => {
                self.state.signature[(addr as usize >> 1) & 1] = word;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::BootSelect if !self.firmware.is_empty() => {
                self.state.boot_internal = word & 1 == 0;
                audit(
                    exec,
                    Storage::BoardLatches,
                    req,
                    Class::Change,
                    at,
                    3,
                    result,
                );
            }
            Target::VdpData | Target::VdpStatus | Target::VdpDebug | Target::Psg => {
                audit(exec, Storage::VdpPort, req, Class::Change, at, 3, result);
            }
            _ => {}
        }
    }
}

fn observe_ram_write<X: Exec>(
    exec: &mut Execution<'_, X>,
    req: &CycleReq,
    address: u32,
    at: u64,
    storage: top_bus::MdRam,
) {
    use top_bus::{MdRam, MdRamWrite, Observer};
    let (offset, lanes, value) = match storage {
        MdRam::Work => (
            address & 0xffff,
            u8::from(upper(req, address)) << 1 | u8::from(lower(req, address)),
            if req.size == Size::Byte {
                u16::from(byte_value(req))
            } else {
                bus_word(req)
            },
        ),
        MdRam::Sound => (address & 0x1fff, 1, u16::from(byte_value(req))),
    };
    if let Some(observer) = exec.exec.observer() {
        observer.md_ram_write(MdRamWrite {
            master: req.master,
            storage,
            address: req.addr,
            offset: u16::try_from(offset).expect("physical RAM offset"),
            lanes,
            value,
            at: Time::md(at),
        });
    }
}

const fn master_mask<const N: usize>() -> u8 {
    u8::MAX >> (8 - N)
}

fn audit<X: Exec>(
    exec: &mut Execution<'_, X>,
    storage: Storage,
    req: &CycleReq,
    class: Class,
    at: u64,
    peers: u8,
    result: (u32, CycleStatus),
) {
    if exec.audit() {
        exec.storage(storage, req, class, at, peers, result);
    }
}

fn duplicate(byte: u8) -> (u16, u16) {
    (u16::from_be_bytes([byte; 2]), 0xffff)
}

// The storage door takes only the selected backing object. Board and
// device state are deliberately absent from this interface.
#[derive(Clone, Copy)]
enum StorageSample<'a> {
    Word(&'a [u8]),
    Linear(top_cart::LinearRom<'a>, &'a CycleReq, u32),
    Sound(&'a [u8]),
}

fn storage_sample(sample: StorageSample<'_>, index: usize) -> (u16, u16) {
    match sample {
        StorageSample::Word(bytes) => lanes(bytes, index),
        StorageSample::Linear(rom, req, addr) => {
            let sample = rom.read(&CycleReq { addr, ..*req });
            let shift = if req.size == Size::Byte && addr & 1 == 0 {
                8
            } else {
                0
            };
            (sample.data << shift, sample.mask << shift)
        }
        StorageSample::Sound(bytes) => (u16::from(bytes[index & 0x1fff]), 0xff),
    }
}

enum StorageChange<'a> {
    Sound(&'a mut MemBlock),
    Work(&'a mut MemBlock),
    Residue(&'a mut u16, u32),
}

fn storage_change(change: StorageChange<'_>, req: &CycleReq, addr: u32) {
    match change {
        StorageChange::Sound(block) => {
            let ok = block.set(addr as usize & 0x1fff, byte_value(req));
            debug_assert!(ok);
        }
        StorageChange::Work(block) => {
            let ok = block.set_lane(
                (addr as usize & 0xffff) / 2,
                bus_word(req),
                upper(req, addr),
                lower(req, addr),
            );
            debug_assert!(ok);
        }
        StorageChange::Residue(residue, data) => {
            let [lo, hi, ..] = data.to_le_bytes();
            *residue = u16::from_le_bytes([lo, hi]);
        }
    }
}

fn lanes(bytes: &[u8], index: usize) -> (u16, u16) {
    let index = index & !1;
    let hi = bytes.get(index).copied();
    let lo = bytes.get(index + 1).copied();
    (
        u16::from_be_bytes([hi.unwrap_or(0), lo.unwrap_or(0)]),
        u16::from_be_bytes([u8::from(hi.is_some()) * 255, u8::from(lo.is_some()) * 255]),
    )
}

pub(super) fn resources(route: Route, req: &CycleReq) -> u8 {
    let bridge = (req.master == MAIN && route.uses(Resource::Sound))
        || (req.master == SOUND && route.uses(Resource::Main));
    let board = matches!(
        route.target,
        Target::BusRequest
            | Target::Reset
            | Target::Bank
            | Target::Signature
            | Target::BootSelect
            | Target::MemoryMode
            | Target::ResetPin
    );
    let vdp = matches!(
        route.target,
        Target::VdpData | Target::VdpStatus | Target::VdpCounter | Target::VdpDebug | Target::Psg
    );
    (route.buses | (u8::from(bridge) * Resource::Bridge.bit()))
        | (u8::from(board) * Resource::Board.bit())
        | (u8::from(vdp) * Resource::Vdp.bit())
}

#[cfg(test)]
#[test]
fn board_file_schema_and_legacy_budget() {
    extern crate std;
    use top_state::file::layout;
    let row = std::format!("4d442020 4 {:016x}", layout::<Scalars<3>>());
    assert!(
        include_str!("../../../../schema.lock")
            .lines()
            .any(|line| line == row),
        "missing {row}"
    );
    assert_eq!(layout::<ScalarsV3<3>>(), 0x0907_5fb5_33b7_0195);
    let mut board = BoardState::new(
        Board::EARLY_NTSC,
        Box::default(),
        Box::default(),
        &super::RESETS,
    );
    board.state.bank_resume = 90;
    let old = ScalarsV3::from(board.state);
    let migrated = Scalars::from(old);
    assert_eq!(migrated.bank_resume, 0);
    board.state.transactions[usize::from(SOUND)] = Transaction::posted(top_bus::CycleReq {
        master: SOUND,
        addr: 0x8000,
        request: Time::md(0),
        ..top_bus::CycleReq::default()
    });
    board.state.reservations[0] = Arbiter::reserved_for_test(MAIN, 4200);
    let pending = Scalars::from(ScalarsV3::from(board.state));
    assert_eq!(pending.bank_resume, 4230);
}
