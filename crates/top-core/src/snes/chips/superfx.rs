// SPDX-License-Identifier: MPL-2.0
//! Super FX (GSU) — MARIO CHIP 1, GSU-1, GSU-1A, GSU-2 and GSU-2-SP1 RISC graphics coprocessor.
//!
//! # Used in
//!
//! Super Famicom and Super Nintendo Entertainment System cartridges equipped
//! with an Argonaut / Nintendo Graphics Support Unit (GSU). Eight original
//! commercial retail titles shipped between 1993 and 1997 (deduplicated across
//! regional releases and mask-ROM revisions; consensus \[1]\[3]\[5]\[7]\[8]).
//!
//! ## Original retail titles (8)
//!
//! ```text
//! Title (regional aliases)                  Year       Part             Example PCB(s)              ROM      RAM (battery)
//! Star Fox (Starwing)                       1993       MARIO CHIP 1     SHVC-1C0N (blob),           1 MiB    32 KiB (no)
//!                                                                       SHVC/SNSP-1C0N5S-01/-02,
//!                                                                       LR0G1807
//! Stunt Race FX (Wild Trax)                 1994       GSU-1            SHVC-1CA6B-01               1 MiB    64 KiB (yes)
//! Vortex                                    1994       GSU-1            SHVC-1CA0N5S-01             512 KiB  32 KiB (no)
//! Dirt Trax FX                              1995       GSU-1            SHVC-1CA0N6S-01             512 KiB  64 KiB (no)
//! Dirt Racer                                1995 (EU)  GSU-1            SHVC-1CA0N5S-01             512 KiB  32 KiB (no)
//! Super Mario World 2: Yoshi's Island       1995       GSU-2 /          SHVC-1CB5B-01/-10 (GSU-2),  2 MiB    32 KiB (yes)
//!   (Super Mario: Yossy Island)                        GSU-2-SP1        SHVC-1CB5B-20 (GSU-2-SP1)
//! Doom                                      1995–1996  GSU-2            SHVC-1CB0N7S-01             2 MiB    64 KiB (no)
//! Winter Gold (FX Skiing)                   1996 (EU)  GSU-2            SHVC-1CB7B-01               2 MiB    64 KiB (yes)
//! ```
//!
//! ## Competition editions, prototypes and later releases (separate)
//!
//! These are excluded from the eight-title retail count \[1]\[3]\[5]\[7]:
//!
//! - **Competition / kiosk cartridges:** *Star Fox: Super Weekend* /
//!   *Starwing Competition* (1993, US/EU, `SHVC-1C0N` / `LR0G1802`, MARIO CHIP 1,
//!   1 MiB ROM, 32 KiB RAM); *Star Fox* v1.1 inside the hotel Super Famicom Box
//!   `PSS61` (`GS 0871-102`, MARIO CHIP 1).
//! - **Completed 1995 prototype with later official digital release:**
//!   *Star Fox 2* (completed 1995 for GSU-2, 1 MiB ROM, 64 KiB battery-backed
//!   RAM; shelved in 1995; leaked prototypes circulated prior to its official
//!   release on the Super NES Classic Edition in 2017 and Nintendo Switch Online
//!   in 2019).
//! - **Cancelled / unreleased prototypes and demos:** *Powerslide* (Elite
//!   Systems, 1994 ECTS demo on `SHVC-1RA2B6S-01` / `SHVC-1RA3B6S-01` with
//!   GSU-1A, 512 KiB ROM); *FX Fighter* (Argonaut, cancelled SNES GSU-2 title);
//!   *Comanche* (`NovaLogic`, cancelled voxel prototype); *Super Mario FX*
//!   (Nintendo EAD, cancelled); *Super FX voxel demo* (384 KiB non-power-of-two
//!   ROM, tracked in ares `Super Famicom.bml` \[3]).
//! - **Pre-production retail prototypes and homebrew:** Development EPROM boards
//!   such as `SHVC-1R0N-X1` (*Star Fox*), `SHVC-1RA3B6S-01` (*Stunt Race FX*),
//!   `SHVC-4RB3B7S-RE-01` (*Yoshi's Island*), and modern homebrew (for example
//!   *Star Fox EX*).
//!
//! # Overview
//!
//! The Super FX is a 16-bit RISC-like cartridge coprocessor designed for
//! polygon rendering, 2D sprite scaling/rotation, and bitmap-to-bitplane
//! conversion into cartridge Game Pak RAM, which the S-CPU then transfers to
//! VRAM via DMA. Internally it integrates:
//!
//! - Sixteen 16-bit general-purpose registers (`R0`–`R15`), most carrying
//!   dedicated hardware roles alongside general ALU use.
//! - A 1-byte opcode/operand prefetch pipeline (`Pipeline`), yielding a
//!   single-byte branch/jump delay slot.
//! - A 512-byte instruction cache organized as 32 lines of 16 bytes, backed by
//!   a 16-byte-aligned base register (`CBR`).
//! - Two 8-pixel write-back pixel caches (primary and secondary) that pack
//!   plotted pixels into SNES 2bpp, 4bpp or 8bpp planar tiles in Game Pak RAM.
//! - A 1-byte asynchronous ROM read-ahead buffer (triggered by `R14` updates)
//!   and a 1-byte asynchronous RAM write buffer.
//! - Four buses: the SNES A/D host bus, the cartridge ROM bus, the Game Pak
//!   RAM bus, and the internal code-cache bus \[7].
//!
//! Clocking uses either the console master clock (nominal 21.47727 MHz NTSC /
//! 21.28137 MHz PAL) or a cartridge-local ~21.48 MHz crystal depending on PCB
//! wiring (see [U-1577]). Internally, `CLSR` bit 0 selects half-rate operation
//! (`0`: ÷2, nominal 10.74 MHz) or full-rate operation (`1`: ÷1, nominal
//! 21.48 MHz). In the primary reference (Mesen2, stock `GsuClockSpeed = 100%`),
//! GSU cycle counters step directly in console master-clock units with no
//! separate crystal domain: cached fetches cost 2 master clocks at `CLSR = 0`
//! and 1 master clock at `CLSR = 1`, while external ROM/RAM byte transfers cost
//! 6 master clocks at `CLSR = 0` and 5 master clocks at `CLSR = 1` (consensus on
//! cycle counts across Mesen2, ares and bsnes v115 \[2]\[3]\[4]; single-source
//! (Mesen2) on master-clock lockstep \[2]).
//!
//! # Register / port map
//!
//! ## S-CPU cartridge address map
//!
//! Physical bus decoding differs by revision and PCB family (consensus across
//! ares board definitions and Fullsnes \[3]\[7]). Mesen2 registers a single
//! unified GSU-2-class map across all Super FX titles \[2].
//!
//! ```text
//! Region (S-CPU view)          MARIO CHIP 1 (1C0N*)    GSU-1 (1CA*)             GSU-2 (1CB*)              Mesen2 unified [2]
//! $00–3F,$80–BF:$3000–34FF     $3000–347F I/O/cache    $3000–34FF I/O/cache     $3000–34FF I/O/cache      $3000–3FFF (addr & $33FF)
//! $00–3F,$80–BF:$6000–7FFF     Unmapped (open bus)     RAM $70:0000–1FFF (8K)   RAM $70:0000–1FFF (8K)    $00–3E,$80–BE only (note §8)
//! $00–1F,$80–9F:$8000–FFFF     LoROM (up to 1 MiB)     LoROM (banks $00–3F/     $00–3F LoROM (2 MiB);     $00–3F,$80–BF LoROM
//! $20–3F,$A0–BF:$8000–FFFF     Unmapped (open bus)       $80–BF, up to 1 MiB)     $80–BF S-CPU ROM (opt)    (mirrors of same ROM)
//! $40–5F,$C0–DF:$0000–FFFF     Unmapped (open bus)     HiROM linear mirror      $40–5F HiROM (2 MiB);     $40–5F,$C0–DF HiROM
//!                                                                                 $C0–FF S-CPU ROM (opt)    linear mirror
//! $60–7D,$E0–FF:$0000–FFFF     Game Pak RAM (mirror)   $70–71,$F0–F1 RAM only   $70–71 RAM (up to 128K);  $70–71,$F0–F1 RAM
//!                                                                                 $78–79 Backup RAM (opt)
//! ```
//!
//! ## GSU internal address map
//!
//! Consensus across Mesen2, ares, bsnes v115 and Fullsnes \[2]\[3]\[4]\[7]:
//!
//! ```text
//! GSU address           Target
//! $00–3F:$0000–7FFF     Mirror of LoROM $00–3F:$8000–FFFF (32 KiB per bank)
//! $00–3F:$8000–FFFF     Game Pak ROM, LoROM mapping (32 KiB per bank, up to 2 MiB)
//! $40–5F:$0000–FFFF     Game Pak ROM, linear HiROM mapping (64 KiB per bank, up to 2 MiB)
//! $70–71:$0000–FFFF     Game Pak RAM (up to 128 KiB; wraps by installed RAM mask)
//! Other banks           Unmapped (Mesen2 returns $00; ares returns open-bus value)
//! ```
//!
//! ## Host MMIO register map (`$00–3F,$80–BF:$3000–32FF`)
//!
//! While `SFR.G == 1` (GSU running), only `SFR` (`$3030–$3031`), `SCMR`
//! (`$303A`) and `VCR` (`$303B`) are accessible to the S-CPU under the
//! reference contract (single-source (Mesen2) \[2]; see §1 and [U-3021]).
//!
//! ```text
//! Address       Name     Access  Reset   Meaning and bit fields
//! $3000–$301F   R0–R15   R/W     $0000   16×16-bit registers (even=low, odd=high).
//!                                        Writing $301F (R15 high) sets SFR.G=1.
//! $3030         SFR lo   R/W*    $00     [6] R (ROM read pending, R), [5] G (Go/run, R/W),
//!                                        [4] OV, [3] S, [2] CY, [1] Z (all R/W), [7,0] 0
//! $3031         SFR hi   R*      $00     [7] IRQ (cleared on read, clears /IRQ),
//!                                        [4] B (WITH prefix), [3] IH, [2] IL,
//!                                        [1] ALT2, [0] ALT1, [6:5] 0
//! $3033         BRAMR    W       $00     [0] Backup RAM enable ($78–79, unused on retail PCBs)
//! $3034         PBR      R/W     $00     [6:0] Program bank ($00–$7F); write invalidates cache
//! $3036         ROMBR    R       $00     [6:0] Game Pak ROM data bank (set by ROMB)
//! $3037         CFGR     W       $00     [7] IRQ disable (0=enable, 1=mask),
//!                                        [5] MS0 multiplier speed (0=standard, 1=fast)
//! $3038         SCBR     W       $00     [7:0] Screen base in 1 KiB units ($700000 + SCBR*$400)
//! $3039         CLSR     W       $00     [0] Clock select (0=10.74 MHz, 1=21.48 MHz)
//! $303A         SCMR     W       $00     [5] HT1, [4] RON (ROM to GSU), [3] RAN (RAM to GSU),
//!                                        [2] HT0, [1:0] MD (0=2bpp, 1=4bpp, 2=res/4bpp, 3=8bpp)
//! $303B         VCR      R       $04*    Version code ($01 MC1 blob, $04 GSU-2; see §8, U-3020)
//! $303C         RAMBR    R       $00     [0] Game Pak RAM data bank ($70/$71; set by RAMB)
//! $303E–$303F   CBR      R       $0000   [15:4] Cache base address (bits [3:0] always 0)
//! $3100–$32FF   CACHE    R/W     $00     512 B instruction cache RAM at (CBR + offset) & $1FF;
//!                                        writing byte 15 of a line sets that line's valid flag
//! ```
//!
//! Internal-only registers (not directly mapped to S-CPU MMIO): `COLR` (8-bit
//! color register), `POR` (5-bit plot option register: `[4]` OBJ, `[3]` freeze
//! high nibble, `[2]` high nibble select, `[1]` dither, `[0]` plot color 0),
//! `Sreg`/`Dreg` (4-bit source/destination register indices, reset to 0),
//! `RAMADDR` (16-bit last RAM address for `SBK`), `ROMDR` (8-bit ROM read
//! buffer), `RAMAR`/`RAMDR` (16-bit/8-bit pending RAM write buffer), and
//! `Pipeline` (8-bit prefetched opcode/operand byte, initialized to `$01`).
//!
//! ## Complete instruction set map (`$00`–`$FF`)
//!
//! All 256 primary opcodes decode deterministically under `(B, ALT2, ALT1)`
//! (consensus across Mesen2, ares, bsnes v115 and MAME 0.289 \[2]\[3]\[4]\[5]).
//! Base cycle counts below assume cached execution at `CLSR = 1` (1 clock per
//! opcode/operand byte; double for `CLSR = 0`) excluding external buffer waits
//! and pixel-cache flushes (see §4–§6). `Sreg` and `Dreg` denote `R[Sreg]`
//! and `R[Dreg]`.
//!
//! ```text
//! Opcode   ALT0 (default)      ALT1                ALT2                ALT3                Flags (Z,CY,S,OV)
//! $00      STOP                STOP                STOP                STOP                G=0, IRQ* (see §7)
//! $01      NOP                 NOP                 NOP                 NOP                 —
//! $02      CACHE               CACHE               CACHE               CACHE               —
//! $03      LSR                 LSR                 LSR                 LSR                 Z,CY,S (S=0)
//! $04      ROL                 ROL                 ROL                 ROL                 Z,CY,S
//! $05 ee   BRA e               BRA e               BRA e               BRA e               — (keeps prefixes)
//! $06 ee   BGE e ((S^OV)==0)   BGE e               BGE e               BGE e               — (keeps prefixes)
//! $07 ee   BLT e ((S^OV)==1)   BLT e               BLT e               BLT e               — (keeps prefixes)
//! $08 ee   BNE e (Z==0)        BNE e               BNE e               BNE e               — (keeps prefixes)
//! $09 ee   BEQ e (Z==1)        BEQ e               BEQ e               BEQ e               — (keeps prefixes)
//! $0A ee   BPL e (S==0)        BPL e               BPL e               BPL e               — (keeps prefixes)
//! $0B ee   BMI e (S==1)        BMI e               BMI e               BMI e               — (keeps prefixes)
//! $0C ee   BCC e (CY==0)       BCC e               BCC e               BCC e               — (keeps prefixes)
//! $0D ee   BCS e (CY==1)       BCS e               BCS e               BCS e               — (keeps prefixes)
//! $0E ee   BVC e (OV==0)       BVC e               BVC e               BVC e               — (keeps prefixes)
//! $0F ee   BVS e (OV==1)       BVS e               BVS e               BVS e               — (keeps prefixes)
//! $10–1F   TO Rn (B=0) /       (same; checks B)    (same; checks B)    (same; checks B)    — (TO keeps prefixes;
//!          MOVE Rn (B=1)                                                                   MOVE resets prefixes)
//! $20–2F   WITH Rn             WITH Rn             WITH Rn             WITH Rn             B=1 (keeps ALT1/2)
//! $30–3B   STW (Rn)            STB (Rn)            STW (Rn)            STB (Rn)            —
//! $3C      LOOP                LOOP                LOOP                LOOP                Z,S (on R12-1)
//! $3D      ALT1                ALT1                ALT1                ALT1                ALT1=1, B=0
//! $3E      ALT2                ALT2                ALT2                ALT2                ALT2=1, B=0
//! $3F      ALT3                ALT3                ALT3                ALT3                ALT1=1, ALT2=1, B=0
//! $40–4B   LDW (Rn)            LDB (Rn)            LDW (Rn)            LDB (Rn)            —
//! $4C      PLOT                RPIX                PLOT                RPIX                PLOT:—; RPIX:Z,S*
//! $4D      SWAP                SWAP                SWAP                SWAP                Z,S
//! $4E      COLOR               CMODE               COLOR               CMODE               —
//! $4F      NOT                 NOT                 NOT                 NOT                 Z,S
//! $50–5F   ADD Rn              ADC Rn              ADD #n              ADC #n              Z,CY,S,OV
//! $60–6F   SUB Rn              SBC Rn              SUB #n              CMP Rn (no write)   Z,CY,S,OV
//! $70      MERGE               MERGE               MERGE               MERGE               Z,CY,S,OV (special)
//! $71–7F   AND Rn              BIC Rn              AND #n              BIC #n              Z,S
//! $80–8F   MULT Rn             UMULT Rn            MULT #n             UMULT #n            Z,S (+mult clocks)
//! $90      SBK                 SBK                 SBK                 SBK                 —
//! $91–94   LINK #1..#4         LINK #1..#4         LINK #1..#4         LINK #1..#4         —
//! $95      SEX                 SEX                 SEX                 SEX                 Z,S
//! $96      ASR                 DIV2                ASR                 DIV2                Z,CY,S
//! $97      ROR                 ROR                 ROR                 ROR                 Z,CY,S
//! $98–9D   JMP Rn (n=8..13)    LJMP Rn (n=8..13)   JMP Rn              LJMP Rn             — (LJMP flushes cache)
//! $9E      LOB                 LOB                 LOB                 LOB                 Z,S (S=bit 7)
//! $9F      FMULT               LMULT               FMULT               LMULT               Z,CY,S (+mult clocks)
//! $A0–AF   IBT Rn,#pp          LMS Rn,(yy)         SMS (yy),Rn         LMS Rn,(yy)         —
//! $B0–BF   FROM Rn (B=0) /     (same; checks B)    (same; checks B)    (same; checks B)    FROM:— (keeps);
//!          MOVES Rn (B=1)                                                                  MOVES:Z,S,OV=bit7
//! $C0      HIB                 HIB                 HIB                 HIB                 Z,S (S=bit 7)
//! $C1–CF   OR Rn               XOR Rn              OR #n               XOR #n              Z,S
//! $D0–DE   INC Rn (n=0..14)    INC Rn              INC Rn              INC Rn              Z,S
//! $DF      GETC                GETC                RAMB                ROMB                —
//! $E0–EE   DEC Rn (n=0..14)    DEC Rn              DEC Rn              DEC Rn              Z,S
//! $EF      GETB                GETBH               GETBL               GETBS               —
//! $F0–FF   IWT Rn,#xx          LM Rn,(xx)          SM (xx),Rn          LM Rn,(xx)          —
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Registers, special roles and host MMIO access.**
//!    The sixteen 16-bit registers serve both general-purpose and hardware roles
//!    (consensus \[2]\[3]\[4]\[5]\[7]):
//!
//!    - `R0`: default `Sreg` and `Dreg` whenever not overridden by a prefix.
//!    - `R1`: `PLOT`/`RPIX` X coordinate (low 8 bits); `PLOT` increments `R1`
//!      by 1 after plotting (even when a transparent pixel is skipped).
//!    - `R2`: `PLOT`/`RPIX` Y coordinate (low 8 bits).
//!    - `R4`: receives the lower 16 bits of the 32-bit `LMULT` product.
//!    - `R6`: implicit signed 16-bit multiplier operand for `FMULT` and `LMULT`.
//!    - `R7`, `R8`: source registers for `MERGE` (`(R7 & $FF00) | (R8 >> 8)`).
//!    - `R10`: stack pointer by software convention only (no hardware push/pop).
//!    - `R11`: `LINK #n` destination (`R11 = R15 + n`, where `R15` already
//!      points to the byte following `LINK`).
//!    - `R12`: `LOOP` counter (decremented by 1; updates `Z` and `S`).
//!    - `R13`: `LOOP` jump target (loaded into `R15` when `R12 != 0`).
//!    - `R14`: Game Pak ROM byte pointer for `GETB`/`GETBH`/`GETBL`/`GETBS`/
//!      `GETC`; writing `R14` starts an asynchronous ROM read-ahead fetch from
//!      `[ROMBR:R14]`.
//!    - `R15`: 16-bit program counter within bank `PBR`. Any instruction that
//!      explicitly writes `R15` acts as a jump (with a 1-byte delay slot) and
//!      suppresses the normal end-of-instruction `R15 += 1`.
//!
//!    **Host register write latching (divergence — single-source (Mesen2)).**
//!    In Mesen2 (`Gsu.cpp:544–563`) and Fullsnes \[2]\[7], an S-CPU write to an
//!    even address in `$3000–$301E` stores the byte in a shared 8-bit register
//!    latch without altering `R[n]`, and a write to an odd address `$3001–$301F`
//!    commits `(value << 8) | latch` into `R[n]`; writing `$301D` starts a ROM
//!    prefetch (`SFR.R = 1`) and writing `$301F` sets `SFR.G = 1` to start GSU
//!    execution. By contrast, ares, bsnes v115 and MAME 0.289 update low and
//!    high bytes of `R[n]` directly on even and odd writes (`io.cpp:62–68`,
//!    `superfx.cpp:484–499`), with ares/bsnes triggering a ROM prefetch on both
//!    `$301C` and `$301D` and MAME triggering no prefetch on host `R14` writes
//!    \[3]\[4]\[5]. Contract follows Mesen2; tracked in [U-3021].
//!
//!    **Host MMIO gating while `SFR.G == 1` (divergence — single-source
//!    (Mesen2)).** Mesen2 masks S-CPU MMIO addresses with `addr & $33FF` and,
//!    while `SFR.G == 1`, allows only reads from `$3030`, `$3031` and `$303B`
//!    (returning `$00` for all other addresses) and writes to `$3030` and
//!    `$303A` (ignoring all other writes, including `$3031` and `$3100–$32FF`)
//!    (`Gsu.cpp:481–626` \[2]). FXPAK v1.12.0 gates `$3000–$301F`, `PBR`,
//!    `ROMBR`, `RAMBR` and `CBR` reads to open bus while `G == 1` (`gsu.v:671–687`
//!    \[6]). ares, bsnes v115 and MAME 0.289 do not enforce the `G == 1` MMIO
//!    gate (`io.cpp:1–113`, `superfx.cpp:421–546` \[3]\[4]\[5]). Contract
//!    follows Mesen2; exact MC1/GSU-2 mirrors and open-bus behavior are tracked
//!    in [U-3021].
//!
//! 2. **Pipeline, delay slots and prefix flags (`ALT1`, `ALT2`, `ALT3`, `B`).**
//!    The GSU maintains a 1-byte prefetch buffer (`Pipeline`) initialized to
//!    `$01` (`NOP`) at power-on, reset and `STOP` (consensus \[2]\[3]\[4]\[5]).
//!    Each instruction begins by consuming `Pipeline` as the opcode and
//!    prefetching `[PBR:R15]` into `Pipeline`. Every immediate operand read
//!    consumes `Pipeline`, increments `R15` by 1, and prefetches `[PBR:R15]`.
//!    At the end of an instruction, if the instruction did not write `R15`,
//!    `R15` increments by 1 (consensus \[2]\[3]\[4]\[5]).
//!
//!    Consequently, after any branch (`$05–$0F`), `JMP`, `LJMP`, `LOOP` or
//!    explicit ALU/move write to `R15`, the single byte immediately following
//!    the jump instruction is already in `Pipeline` and executes as the next
//!    opcode (delay slot) before fetching continues at the target `R15`. If
//!    that delay-slot byte is the first byte of a multi-byte instruction, its
//!    operand byte(s) are fetched from the jump target address (consensus
//!    \[2]\[3]\[4]\[5]\[7]).
//!
//!    Prefix rules (consensus \[2]\[3]\[4]\[5]\[7]):
//!
//!    - `TO Rn` (`$10–$1F` with `B = 0`) sets `Dreg = n`, leaving `Sreg`,
//!      `ALT1`, `ALT2` and `B` intact.
//!    - `FROM Rn` (`$B0–$BF` with `B = 0`) sets `Sreg = n`, leaving `Dreg`,
//!      `ALT1`, `ALT2` and `B` intact.
//!    - `WITH Rn` (`$20–$2F`) sets `Sreg = n`, `Dreg = n`, `SFR.B = 1`, leaving
//!      `ALT1` and `ALT2` intact.
//!    - `ALT1` (`$3D`), `ALT2` (`$3E`), `ALT3` (`$3F`) set the corresponding
//!      `SFR.ALT1`/`ALT2` bits and clear `SFR.B = 0`, leaving `Sreg` and `Dreg`
//!      intact.
//!    - When `SFR.B == 1`, `$10–$1F` executes `MOVE Rn` (`R[n] = Sreg`, no
//!      flags modified) and `$B0–$BF` executes `MOVES Rn` (`Dreg = R[n]`,
//!      setting `Z`, `S = bit 15`, `OV = bit 7`); both reset all prefix state.
//!    - Conditional and unconditional branches (`$05–$0F`) preserve `B`, `ALT1`,
//!      `ALT2`, `Sreg` and `Dreg` across the branch (relied on by *Doom* \[7]).
//!      Every other non-prefix opcode (including `NOP`, `STOP`, `CACHE`, `JMP`,
//!      `LJMP` and `LOOP`) resets `B = 0`, `ALT1 = 0`, `ALT2 = 0`, `Sreg = 0`,
//!      `Dreg = 0`.
//!    - Unassigned `ALT1`/`ALT2`/`ALT3` combinations fall back according to the
//!      table above (notably `ALT3 + $A0–$AF` acts as `LMS`, `ALT3 + $F0–$FF`
//!      acts as `LM`, and `ALT1 + $DF` acts as `GETC`).
//!    - `SFR` bits 10–11 (`IL` and `IH`) are exposed in `$3031` bits 2–3, but
//!      none of Mesen2, ares, bsnes v115, MAME 0.289 or FXPAK v1.12.0 ever
//!      assert them during immediate fetches; tracked in [U-3022].
//!
//! 3. **Instruction semantics and ALU / memory quirks.**
//!    All arithmetic and shift semantics below are consensus across Mesen2,
//!    ares, bsnes v115 and MAME 0.289 \[2]\[3]\[4]\[5], with hardware caveats
//!    noted:
//!
//!    - **`$06` (`BGE`) vs `$07` (`BLT`):** Opcode `$06` branches when
//!      `(S ^ OV) == 0` (signed `>=`, `BGE`); opcode `$07` branches when
//!      `(S ^ OV) == 1` (signed `<`, `BLT`). Nintendo's Book II printed the two
//!      mnemonics swapped, and ares/bsnes/MAME carry swapped source comments
//!      while implementing the hardware-correct conditions (`instruction.cpp:44–45`
//!      \[3]\[4], `superfx.cpp:876–892` \[5], Fullsnes \[7]).
//!    - **`SUB` / `SBC` / `CMP`:** Carry uses non-inverted borrow (`CY = 1`
//!      when `Sreg - operand - borrow >= 0`; `SBC` subtracts `1 - CY`).
//!      `CMP Rn` (`ALT3 + $6n`) always subtracts register `R[n]` (never
//!      immediate `#n`), updates `Z, CY, S, OV`, and performs no register write.
//!    - **`DIV2` (`ALT1 + $96`):** Arithmetic shift right by 1, except input
//!      `$FFFF` (`-1`) yields `$0000` (`((i16)src >> 1) + ((src + 1) >> 16)`),
//!      with `CY = src & 1`, `Z` and `S` updated.
//!    - **`LOB` (`$9E`) and `HIB` (`$C0`):** Zero-extend the selected 8-bit
//!      half into `Dreg`, set `Z = (byte == 0)`, and set `S` from **bit 7** of
//!      that byte (not bit 15).
//!    - **`MERGE` (`$70`):** Writes `(R7 & $FF00) | (R8 >> 8)` to `Dreg` and
//!      sets `S = (val & $8080) != 0`, `OV = (val & $C0C0) != 0`,
//!      `CY = (val & $E0E0) != 0`, `Z = (val & $F0F0) != 0` (note: `Z = 1` when
//!      masked bits are *nonzero*).
//!    - **`RPIX` (`ALT1 + $4C`):** Zero-extends the read 8-bit pixel index into
//!      `Dreg`, sets `Z = (val == 0)`, and tests `S` against bit 15 (`& $8000`,
//!      always 0) in all four emulators (`Gsu.Instructions.cpp:581` \[2],
//!      `instructions.cpp:133` \[3]\[4], `superfx.cpp:1022` \[5]); whether real
//!      silicon tests bit 7 or clears `S` is tracked in [U-3023].
//!    - **Word RAM alignment (`LDW`, `STW`, `LM`, `SM`, `SBK`):** Low byte uses
//!      `addr` and high byte uses `addr ^ 1` (never `addr + 1`), so an odd
//!      address swaps the two bytes within the aligned 16-bit word. `LMS` and
//!      `SMS` shift their 8-bit immediate left by 1, always addressing an aligned
//!      word at `(yy << 1)` and `(yy << 1) | 1`.
//!    - **`SBK` (`$90`):** Writes `Sreg` as a word to `RAMADDR` / `RAMADDR ^ 1`
//!      in current bank `RAMBR`, where `RAMADDR` is latched by `LDW`, `LDB`,
//!      `STW`, `STB`, `LM`, `LMS`, `SM` and `SMS`. Whether hardware omits
//!      certain opcodes or latches `RAMBR` alongside `RAMADDR` is tracked in
//!      [U-3023].
//!    - **`FMULT` / `LMULT` (`$9F`):** Computes signed 32-bit product
//!      `(i16)Sreg * (i16)R6`. `LMULT` (`ALT1`) writes the low 16 bits to `R4`,
//!      then both forms write the upper 16 bits to `Dreg`, setting `CY` from bit
//!      15 of the 32-bit product, `S` from bit 31, and `Z` from upper 16 bits
//!      being zero. In all four emulators, `Dreg = R4` overwrites `R4` with the
//!      high word for both `FMULT` and `LMULT`; Fullsnes notes hardware reports
//!      that `FMULT` with `Dreg = R4` leaves `R4` unchanged (tracked in
//!      [U-3024]).
//!    - **`R14` ROM prefetch trigger timing (divergence — single-source
//!      (Mesen2)):** Writing `R14` sets `SFR.R = 1` and starts a countdown of 5
//!      (`CLSR = 1`) or 6 (`CLSR = 0`) clocks; on expiry, `[ROMBR:R14]` is read
//!      into `ROMDR` and `SFR.R` clears. Mesen2 starts the countdown immediately
//!      inside `WriteRegister(14, ...)` (`Gsu.cpp:365–372` \[2]), whereas ares
//!      and bsnes v115 check `r[14].modified` after the instruction returns in
//!      `SuperFX::main()` (`superfx.cpp:35–38` \[3]\[4]). Contract follows
//!      Mesen2. Executing `ROMB` (`ALT3 + $DF`) waits for any pending `R14`
//!      prefetch to finish before updating `ROMBR = Sreg & $7F`, so a subsequent
//!      `GETB`/`GETC` reads data from the *old* `ROMBR` (consensus). Hardware
//!      errata for `CACHE` shortly after writing `R14` and `STOP` shortly after
//!      a RAM write on MARIO CHIP 1 are not modeled by the emulators and are
//!      tracked in [U-3025].
//!
//! 4. **Speed modes (`CLSR`, `MS0`) and cycle timing.**
//!    The baseline clock table below gives master-clock costs in Mesen2 (stock
//!    `GsuClockSpeed = 100%`, `Gsu.cpp:94–105,301–465`, `Gsu.Instructions.cpp:
//!    298,318,638,708–718` \[2]):
//!
//!    ```text
//!    Operation                               CLSR=0 (10.74 MHz)   CLSR=1 (21.48 MHz)   Confidence / notes
//!    Cached opcode/operand fetch (hit)       2                    1                    consensus [2][3][4] (MAME bug [5])
//!    Cache line miss (16-byte fill)          96 (+2 in Mesen2)    80 (+1 in Mesen2)    single-source (Mesen2) (+hit) [2]
//!    Uncached opcode/operand (ROM or RAM)    6 (+pending sync)    5 (+pending sync)    consensus [2][3][4]
//!    ROM read buffer (on R14 write)          6                    5                    consensus [2][3][4][5]
//!    RAM write buffer (STB/STW/SM/SMS/SBK)   6 per byte           5 per byte           consensus [2][3][4][5]
//!    RAM data load (LDB/LDW/LM/LMS)          0 (+pending sync)    0 (+pending sync)    emulator consensus [2][3][4][5], U-3026
//!    MULT / UMULT extra (MS0=0 / MS0=1)      2 / 1 (Mesen2)       2 / 1 (Mesen2)       single-source (Mesen2) [2], U-3026
//!    FMULT / LMULT extra (MS0=0 / MS0=1)     14 / 6               7 / 3                consensus [2][3][4]
//!    Pixel cache flush (full 8px, per bpp)   6 × bpp              5 × bpp              consensus [2][3][4][5]
//!    Pixel cache flush (partial, per bpp)    12 × bpp             10 × bpp             consensus [2][3][4][5]
//!    RPIX readback (after flushing caches)   6 × bpp              5 × bpp              consensus [2][3][4][5]
//!    ```
//!
//!    **Recorded timing divergences:**
//!
//!    - **`MULT`/`UMULT` latency:** Mesen2 unconditionally steps `1` clock when
//!      `CFGR.MS0 == 1` and `2` clocks when `CFGR.MS0 == 0`, ignoring `CLSR`
//!      (`Gsu.Instructions.cpp:298` \[2]). ares, bsnes v115 and FXPAK v1.12.0
//!      step `0` extra clocks when `MS0 == 1`, and `1` (`CLSR = 1`) or `2`
//!      (`CLSR = 0`) extra clocks when `MS0 == 0` (`instructions.cpp:229`
//!      \[3]\[4], `gsu.v:464` \[6]). MAME 0.289 steps `2` clocks when `MS0 == 0`
//!      and `0` when `MS0 == 1`, and forcibly clears `CFGR.MS0` whenever
//!      `CLSR == 1` (`superfx.cpp:62–65,1165–1168` \[5]). Contract follows
//!      Mesen2 (`single-source (Mesen2)`); tracked in [U-3026].
//!    - **`FMULT`/`LMULT` latency:** Mesen2, ares and bsnes v115 agree on
//!      `(MS0 ? 3 : 7) * (CLSR ? 1 : 2)` extra clocks (`Gsu.Instructions.cpp:318`
//!      \[2], `instructions.cpp:306` \[3]\[4]). FXPAK v1.12.0 clamps `CLSR = 1`
//!      to `7` regardless of `MS0` (`gsu.v:463` \[6]). MAME 0.289 computes
//!      `4 + (MS0 ? 4 : 0)` (inverted `MS0` polarity, `superfx.cpp:1232` \[5]).
//!      Combining `CLSR = 1` and `CFGR.MS0 = 1` is forbidden by Nintendo's
//!      documentation because the multiplier can produce corrupted products on
//!      real hardware (ares note `gsu.cpp:4–6` \[3], Fullsnes \[7]; tracked in
//!      [U-3024]).
//!    - **Cache-miss extra hit step:** On a cache miss, Mesen2 charges the
//!      16-byte line fill (`80` or `96` clocks) and then falls through to charge
//!      the `1`- or `2`-clock hit step (`Gsu.cpp:340–344` \[2]), whereas ares
//!      and bsnes v115 charge only the 16-byte fill (`memory.cpp:44–55` \[3]\[4]).
//!      MAME 0.289 has a bug charging `m_memory_access_speed` (5 or 6) even on
//!      cache hits (`superfx.cpp:365` \[5]) and decrements `m_icount` by 1 per
//!      instruction instead of by clock cost (`superfx.cpp:1442` \[5]). Contract
//!      follows Mesen2; real-hardware streaming cache fill behavior is tracked in
//!      [U-3026].
//!    - **RAM read latency:** All four emulators wait only for any pending RAM
//!      write and charge 0 additional bus clocks for `LDB`/`LDW`/`LM`/`LMS`
//!      reads; Fullsnes reports 6–11 cycles for cached RAM loads (tracked in
//!      [U-3026]).
//!
//! 5. **Instruction cache (`512 B`, `32 × 16-byte` lines, `CBR`, `CACHE`).**
//!    The instruction cache holds 512 bytes in 32 lines of 16 bytes with a
//!    32-bit valid vector, indexed relative to `CBR` (16-byte aligned, bits 3:0
//!    always zero; consensus \[2]\[3]\[4]\[5]\[7]):
//!
//!    - **Lookup:** Compute wrapping 16-bit offset `delta = R15.wrapping_sub(CBR)`.
//!      If `delta < 512`, the fetch hits line `delta >> 4`. If that line is
//!      invalid, the GSU first synchronizes and checks bus ownership for `PBR`
//!      (ROM for `PBR <= $5F`, RAM otherwise), fills all 16 bytes of that line,
//!      and marks `valid[delta >> 4] = true`.
//!    - **Line-fill bank wrap (divergence — single-source (Mesen2)):** When
//!      `CBR + (delta & $1F0)` would overflow 16 bits (for example `CBR >= $FE10`
//!      and `R15` wraps past `$FFFF`), Mesen2 computes
//!      `(PBR << 16) + CBR + (delta & $1F0)` without wrapping within the 16-bit
//!      bank (`Gsu.cpp:316` \[2]), whereas ares, bsnes v115 and MAME 0.289 mask
//!      `((CBR + dp) & $FFF0)` to 16 bits (`memory.cpp:47` \[3]\[4],
//!      `superfx.cpp:354` \[5]). Contract follows Mesen2.
//!    - **Invalidation rules (consensus \[2]\[3]\[4]\[5]):**
//!      - `CACHE` (`$02`): if `CBR != (R15 & $FFF0)`, sets `CBR = R15 & $FFF0`
//!        and clears all 32 valid flags; if equal, leaves cache intact.
//!      - `LJMP` (`ALT1 + $98–$9D`): sets `PBR = R[n] & $7F`, `R15 = Sreg`,
//!        `CBR = R15 & $FFF0`, and unconditionally clears all 32 valid flags.
//!      - S-CPU write to `PBR` (`$3034`): updates `PBR = val & $7F` and clears
//!        all 32 valid flags.
//!      - S-CPU write to `SFR` low (`$3030`) transitioning `G` from `1` to `0`:
//!        sets `CBR = $0000` and clears all 32 valid flags.
//!      - GSU `STOP` (`$00`): clears `G` *without* clearing `CBR` or invalidating
//!        cache lines (restarting with `G = 1` can reuse cached code \[7]).
//!    - **Host cache RAM window (`$3100–$32FF`):** S-CPU accesses at
//!      `offset = addr - $3100` address `cache[(CBR + offset) & $1FF]`. Writing
//!      the 16th byte of a line (`((CBR + offset) & $0F) == $0F`) sets
//!      `valid[((CBR + offset) & $1FF) >> 4] = true` (consensus \[2]\[3]\[4]\[5]),
//!      allowing the S-CPU to pre-load executable routines into cache RAM and
//!      run them without setting `RON` or `RAN` (as long as `R15` and the
//!      post-`STOP` prefetch stay within the loaded lines \[7]).
//!
//! 6. **Pixel caches, `PLOT`, `RPIX`, `FLUSH`, bitplane layout, transparency,
//!    dithering and `OBJ` mode.**
//!    Two 8-pixel caches (Primary and Secondary) buffer `PLOT` writes before
//!    converting them into SNES planar tile rows in Game Pak RAM (consensus
//!    \[2]\[3]\[4]\[5]\[7]):
//!
//!    - **Color loading (`COLOR`, `GETC`) and `POR` (`CMODE`):**
//!      - `POR.2` (`HighNibble = 1`): `COLR = (COLR & $F0) | (src >> 4)`
//!        (takes priority over `POR.3`).
//!      - `POR.3` (`FreezeHigh = 1`, `POR.2 = 0`): `COLR = (COLR & $F0) | (src & $0F)`.
//!      - Otherwise: `COLR = src`.
//!    - **Transparency and dithering (divergence — single-source (Mesen2)):**
//!      - If `POR.0 == 0` (transparency active), Mesen2 tests raw `COLR`
//!        *before* dithering (`Gsu.Instructions.cpp:646–670` \[2]): transparent
//!        when `(COLR & $03) == 0` in 2bpp (`MD = 0`), `(COLR & $0F) == 0` in
//!        4bpp (`MD = 1, 2`), and `(COLR & $0F) == 0` (if `POR.3 == 1`) or
//!        `COLR == 0` (if `POR.3 == 0`) in 8bpp (`MD = 3`). If transparent,
//!        `PLOT` skips writing the pixel cache but still increments `R1 += 1`.
//!      - If `POR.1 == 1` (dither enabled) and `MD != 3` (2bpp/4bpp only),
//!        `PLOT` selects `(COLR >> 4) & $0F` when `(x ^ y) & 1 != 0`, else
//!        `COLR & $0F`.
//!      - **Divergence:** ares and bsnes v115 also test transparency *before*
//!        dithering on raw `COLR`, but test `(COLR & $0F) == 0` even in 2bpp
//!        mode (`core.cpp:11–28` \[3]\[4]). MAME 0.289 and FXPAK v1.12.0 apply
//!        dithering *first* and then test transparency on the dithered nibble
//!        (`superfx.cpp:173–209` \[5], `gsu.v:1954–1962,2100` \[6]). Contract
//!        follows Mesen2; tracked in [U-3027].
//!    - **Primary / Secondary flush rules (consensus \[2]\[3]\[4]\[5]):**
//!      - Coordinates use the low 8 bits of `R1` (`x`) and `R2` (`y`). Sliver
//!        tag is `(x & $F8, y)`; pixel bit index is `bit = (x & 7) ^ 7`
//!        (MSB-first within each bitplane byte).
//!      - When `PLOT` targets a sliver different from Primary's `(X, Y)`:
//!        flush Secondary to RAM (if `Secondary.ValidBits != 0`), move
//!        `Primary -> Secondary`, and initialize Primary to the new `(x & $F8, y)`
//!        with `ValidBits = 0`.
//!      - Store the pixel color into `Primary.Pixels[bit]` and set
//!        `Primary.ValidBits |= 1 << bit`. If `Primary.ValidBits == $FF` (full
//!        8-pixel sliver), immediately flush Secondary to RAM, move
//!        `Primary -> Secondary`, and clear `Primary.ValidBits = 0`.
//!      - `RPIX` (`ALT1 + $4C`) unconditionally flushes Secondary to RAM, then
//!        flushes Primary to RAM, then reads `bpp` bitplane bytes directly from
//!        Game Pak RAM to reconstruct the pixel at `(R1 & $FF, R2 & $FF)`.
//!      - `STOP` does *not* flush pixel caches; software must execute `RPIX`
//!        before `STOP` or before changing `SCMR` geometry/depth (consensus).
//!      - Modifying `R1` or `R2` alone does not trigger a flush in any reference
//!        emulator (consensus \[2]\[3]\[4]\[5]).
//!    - **Bitplane tile addressing (consensus \[2]\[3]\[4]\[5]\[7]):**
//!      - `SCMR.MD` (`[1:0]`): `0 -> 2 bpp` (16 B/tile), `1 -> 4 bpp` (32 B/tile),
//!        `2 -> 4 bpp` (reserved, behaves as 4 bpp), `3 -> 8 bpp` (64 B/tile).
//!      - Effective screen-height mode `hm = POR.4 ? 3 : ((SCMR.5 << 1) | SCMR.2)`:
//!        - `hm = 0` (256×128, 16 tiles/col): `cn = ((x & $F8) << 1) + ((y & $F8) >> 3)`
//!        - `hm = 1` (256×160, 20 tiles/col): `cn = ((x & $F8) << 1) + ((x & $F8) >> 1) + ((y & $F8) >> 3)`
//!        - `hm = 2` (256×192, 24 tiles/col): `cn = ((x & $F8) << 1) + (x & $F8) + ((y & $F8) >> 3)`
//!        - `hm = 3` (OBJ 256×256, four 128×128 quadrants of 16×16 row-major tiles):
//!          `cn = ((y & $80) << 2) + ((x & $80) << 1) + ((y & $78) << 1) + ((x & $78) >> 3)`
//!      - Row address: `addr = $700000 + (SCBR << 10) + cn * (bpp << 3) + (y & 7) * 2`.
//!        All four emulators ignore `RAMBR` when computing `addr`; Book II p. 258
//!        claimed `RAMBR` affected screen base (tracked in [U-3023]).
//!      - Bitplane `p` in `0..bpp` maps to byte offset `((p >> 1) << 4) + (p & 1)`
//!        (planes `0,1` at `+0,+1`; `2,3` at `+16,+17`; `4,5` at `+32,+33`;
//!        `6,7` at `+48,+49`). If `ValidBits != $FF`, flushing performs a
//!        read-modify-write preserving unplotted bits `~ValidBits`.
//!
//! 7. **ROM/RAM ownership hand-off (`RON`/`RAN`), conflicts and `IRQ`/`G`
//!    interrupt handoff.**
//!    `SCMR.RON` (bit 4) and `SCMR.RAN` (bit 3) arbitrate bus ownership between
//!    the S-CPU (`0`) and the GSU (`1`), and may be written by the S-CPU even
//!    while `SFR.G == 1` (consensus \[2]\[3]\[4]\[5]\[7]):
//!
//!    - **S-CPU ROM read during conflict (`G == 1 && RON == 1`):** Instead of
//!      mask ROM bytes, the GSU drives a fixed 16-byte hardware vector table
//!      indexed by `addr & $0F`:
//!      `[$00, $01, $00, $01, $04, $01, $00, $01, $00, $01, $08, $01, $00, $01, $0C, $01]`.
//!      This maps S-CPU native vectors `$FFE4` (`COP` -> `$0104`), `$FFE6`
//!      (`BRK` -> `$0100`), `$FFE8` (`ABT` -> `$0100`), `$FFEA` (`NMI` ->
//!      `$0108`) and `$FFEE` (`IRQ` -> `$010C`) into console WRAM page `$01xx`
//!      so interrupts remain serviceable while the GSU owns ROM (consensus across
//!      Mesen2, ares, bsnes v115 and Fullsnes \[2]\[3]\[4]\[7]; MAME 0.289 only
//!      applies this table in `$40–$5F` and leaves `$00–$3F` reading ROM,
//!      `sfx.cpp:128–145` \[5]).
//!    - **S-CPU RAM access during conflict (`G == 1 && RAN == 1`) (divergence —
//!      single-source (Mesen2)):** Mesen2 returns `$00` on S-CPU reads and drops
//!      S-CPU writes (`GsuRamHandler.h:19–46` \[2]). ares and bsnes v115 return
//!      S-CPU MDR (open bus) on reads but still allow writes through to RAM
//!      (`bus.cpp:36–43` \[3]\[4]). MAME 0.289 returns `$FF` on reads and drops
//!      writes (`sfx.cpp:149–161` \[5]). Contract follows Mesen2; tracked in
//!      [U-3028].
//!    - **GSU stall when `RON == 0` or `RAN == 0` (divergence — single-source
//!      (Mesen2)):** When the GSU needs the ROM bus with `RON == 0` or the RAM
//!      bus with `RAN == 0`, execution stalls until the S-CPU sets `RON = 1` or
//!      `RAN = 1` via `SCMR`. Mesen2 latches a wait flag (`_waitForRomAccess` /
//!      `_waitForRamAccess`) and pauses the GSU before the next instruction
//!      dispatch (`Gsu.cpp:395–413,608–615` \[2]), whereas ares and bsnes v115
//!      spin-wait inside `SuperFX::read`/`write` stepping 6 clocks at a time
//!      until the bit rises (`memory.cpp:3–35` \[3]\[4]), and MAME 0.289 does
//!      not stall the GSU at all. Contract follows Mesen2; exact mid-instruction
//!      stall phase is tracked in [U-3028].
//!    - **Interrupt handoff (`STOP`, `CFGR.IRQ`, `SFR.IRQ`):** `CFGR` bit 7 is
//!      an active-high IRQ *mask* (`0` = enabled, `1` = disabled; consensus
//!      \[2]\[3]\[4]\[5]\[6]\[7]). Executing `STOP` (`$00`) clears `SFR.G = 0`,
//!      loads `Pipeline = $01` (`NOP`), resets prefixes, leaves `R15` at
//!      `STOP_addr + 2` (due to the prefetched byte after `STOP` plus the
//!      end-of-instruction increment), and if `CFGR.IRQ == 0`, sets
//!      `SFR.IRQ = 1` and asserts cartridge `/IRQ` to the S-CPU (consensus
//!      \[2]\[3]\[4]\[5]\[6]; whether silicon sets `SFR.IRQ` even when masked by
//!      `CFGR.IRQ` is tracked in [U-3022]). Reading `$3031` (`SFR` high byte)
//!      returns the pre-clear value, clears `SFR.IRQ = 0`, and deasserts
//!      cartridge `/IRQ` (consensus). Writing `$3031` is ignored in Mesen2
//!      (`Gsu.cpp:535–620` \[2]) whereas ares, bsnes v115, MAME 0.289 and FXPAK
//!      allow writing `$3031` (`io.cpp:85–87` \[3]\[4], `superfx.cpp:515–517`
//!      \[5], `gsu.v:747` \[6]); contract follows Mesen2 ([U-3021]).
//!
//! 8. **Differences between `MARIO CHIP 1`, `GSU-1` and `GSU-2` (and [U-1577]).**
//!    Board and package differences combine PCB surveys, ares board definitions
//!    and Fullsnes \[1]\[3]\[7]\[8]; Mesen2 models a single GSU-2-class device
//!    with `VCR = $04` and master-clock gating \[2].
//!
//!    ```text
//!    Property            MARIO CHIP 1 (MC1)            GSU-1 / GSU-1A                GSU-2 / GSU-2-SP1
//!    Package             100-pin QFP or black blob     100-pin QFP                   112-pin QFP
//!    VCR ($303B)         $01 (blob hw-measured [7]);   Unconfirmed (emulators $04;   $04 (GSU-2 hw-measured [7]);
//!                        SMD unconfirmed (U-3020)      U-3020)                       GSU-2-SP1 unconfirmed (U-3020)
//!    Max GSU ROM         1 MiB (LoROM $00–1F/$80–9F)   1 MiB (LoROM + HiROM $40–5F)  2 MiB (LoROM $00–3F + HiROM $40–5F)
//!    Extra S-CPU ROM     None                          None                          Optional $80–BF Lo / $C0–FF Hi (unused retail)
//!    Game Pak RAM        32 KiB retail ($60–7D/$E0–FF) 32–64 KiB ($70–71,$F0–F1 +    32–64 KiB retail, 128 KiB max ($70–71 +
//!                                                      $00–3F/$80–BF:$6000–7FFF 8K)  $00–3F/$80–BF:$6000–7FFF 8K)
//!    Backup RAM (BRAMR)  None                          None (retail)                 Pinout $78–79 gated by $3033.0 (unused retail)
//!    Clock / CLSR        Console master ÷2 (10.74M);   21.48 MHz capable via CLSR;   21.48 MHz capable via CLSR;
//!                        CLSR exists on blob [7],      oscillator/wiring U-1577      oscillator/wiring U-1577
//!                        fast mode reliability U-1577
//!    CFGR.MS0 fast mult  Unimplemented on blob [7]     Unconfirmed (U-3020)          Supported at 10.74 MHz only [7]
//!    STOP-after-write    Hang erratum reported [7]     Possibly affected (U-3025)    Fixed on GSU-2 [7]
//!    ```
//!
//!    **Mesen2 mapping note:** In `Gsu.cpp:52–55` \[2], Mesen2's loop
//!    `for (int i = 0; i < 0x3F; i++)` registers the 8 KiB RAM mirror at
//!    `$6000–$7FFF` only in banks `$00–$3E` and `$80–$BE`, omitting banks `$3F`
//!    and `$BF`, whereas ares board definitions (`Super Famicom Boards.bml:
//!    207,237` \[3]) and Fullsnes \[7] include `$3F` and `$BF`. Board profiles
//!    from `#859` supply the exact PCB address map and RAM size (for example
//!    32 KiB for *Star Fox*, avoiding Mesen2's 64 KiB headerless fallback at
//!    `BaseCartridge.cpp:246–249` \[2]).
//!
//! 9. **Reset, power-on state and deterministic RAM policy.**
//!    At power-on and reset, all registers (`R0`–`R15`, `SFR`, `PBR`, `ROMBR`,
//!    `RAMBR`, `CBR`, `SCBR`, `SCMR`, `COLR`, `POR`, `BRAMR`, `CFGR`, `CLSR`,
//!    `Sreg`, `Dreg`, `RAMADDR`, `ROMDR`, `RomDelay`, `RamDelay`) reset to `0`,
//!    `Pipeline` resets to `$01` (`NOP`), all 32 instruction-cache valid flags
//!    clear to `false`, and both pixel caches clear `ValidBits = $00` (consensus
//!    \[2]\[3]\[4]\[5]). Mesen2 initializes pixel cache `(X, Y)` to `(0, 0)`
//!    (`Gsu.cpp:27,469` \[2]), whereas ares, bsnes v115 and MAME 0.289 set
//!    `offset = $FFFF` (`superfx.cpp:74–77` \[3], `superfx.cpp:104–108` \[5]);
//!    because `ValidBits == 0`, no stale write occurs on the first `PLOT`.
//!
//!    **Deterministic RAM policy (D1 / CLEAN-ROOM.md \[1]):** Battery-backed
//!    Game Pak RAM (`SHVC-1CA6B`, `SHVC-1CB5B`, `SHVC-1CB7B`) loads persisted
//!    save data when present; otherwise, volatile Game Pak RAM and the 512-byte
//!    instruction cache RAM are deterministically zero-filled (`$00`) at
//!    power-on (matching stock deterministic Mesen2 `RamState::AllZeros`, ares,
//!    bsnes v115 and MAME 0.289). On warm reset, Mesen2 clears registers, valid
//!    flags and cache RAM while preserving Game Pak RAM (`Gsu.cpp:467–479` \[2]),
//!    whereas MAME zeroes Game Pak RAM on reset (`sfx.cpp:40–43` \[5]); contract
//!    preserves Game Pak RAM on warm reset (tracked in [U-3028]).
//!
//! # Known unknowns
//!
//! - [U-1577] — Super FX clock pins, local oscillators and `CLSR` across revisions and regions (filed in #859).
//! - [U-3020] — Exact `VCR` (`$303B`) values and `MS0` support across MC1, GSU-1, GSU-1A, GSU-2 and GSU-2-SP1.
//! - [U-3021] — Exact MMIO mirrors (`$3000–$34FF`), `G == 1` gating/open-bus values, register byte-latching and `$3031` writability.
//! - [U-3022] — `SFR` `IL`/`IH` flag transitions during immediate fetches and `SFR.IRQ` setting when masked by `CFGR.IRQ`.
//! - [U-3023] — `RPIX` sign-flag bit, `SBK` `RAMADDR`/`RAMBR` latching scope, and `RAMBR` interaction with `SCBR`.
//! - [U-3024] — `FMULT`/`LMULT` behavior when `Dreg == R4` and multiplier corruption when `CLSR = 1` and `MS0 = 1`.
//! - [U-3025] — Hardware errata windows: `STOP` after RAM write on MC1/GSU-1 and `CACHE` shortly after writing `R14`.
//! - [U-3026] — Real-hardware cycle latencies for `MULT`/`UMULT`, RAM loads, streaming cache fills and pixel writeback overlap.
//! - [U-3027] — Exact `PLOT` transparency-vs-dither ordering and 2bpp transparency bitmask (`& $03` vs `& $0F`).
//! - [U-3028] — S-CPU RAM conflict read/write behavior (`G = 1, RAN = 1`), mid-instruction `RON`/`RAN` stall boundary and warm-reset RAM retention.
//!
//! # References
//!
//! 1. `TopEmu` M-SNES decisions, Stage 1 cartridge inventory and brief,
//!    <https://github.com/Tower-of-Power/topemu/issues/651> (D1–D12),
//!    <https://github.com/Tower-of-Power/topemu/issues/859> (`crates/top-cart/src/snes/mod.rs` §8–§9),
//!    <https://github.com/Tower-of-Power/topemu/issues/911>.
//! 2. `SourMesen`, Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//!    <https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb>.
//!    `Core/SNES/Coprocessors/GSU/GsuTypes.h:5–102`, `Gsu.h:16–177`,
//!    `Gsu.cpp:18–75,94–274,301–479,481–626`, `Gsu.Instructions.cpp:6–735`,
//!    `GsuRomHandler.h:19–40`, `GsuRamHandler.h:19–46`,
//!    `Core/SNES/BaseCartridge.cpp:242–249,265–271,450–455,536–539`,
//!    `Core/SNES/BaseCartridge.h:144–149`, `Core/SNES/SnesMemoryManager.cpp:221`.
//! 3. ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!    <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>.
//!    `ares/component/processor/gsu/gsu.cpp:1–39`, `registers.hpp:1–167`,
//!    `instruction.cpp:1–94`, `instructions.cpp:1–424`,
//!    `ares/sfc/coprocessor/superfx/superfx.cpp:28–84`, `bus.cpp:11–62`,
//!    `core.cpp:1–103`, `io.cpp:1–113`, `memory.cpp:1–100`, `timing.cpp:1–49`,
//!    `ares/sfc/cartridge/load.cpp:259–294`,
//!    `mia/Database/Super Famicom Boards.bml:185–259,784–793`,
//!    `mia/Database/Super Famicom.bml`.
//! 4. Near, bsnes v115 `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`,
//!    <https://github.com/bsnes-emu/bsnes/tree/v115>.
//!    `bsnes/processor/gsu/instructions.cpp:1–424`,
//!    `bsnes/sfc/coprocessor/superfx/superfx.cpp:25–71`, `bus.cpp:1–41`,
//!    `core.cpp:1–103`, `io.cpp:1–113`, `memory.cpp:1–100`, `timing.cpp:1–49`.
//! 5. MAME 0.289 (`mame0289`),
//!    <https://github.com/mamedev/mame/tree/mame0289>.
//!    `src/devices/cpu/superfx/superfx.cpp:57–66,119–256,344–384,421–567,823–1454`,
//!    `src/devices/bus/snes/sfx.cpp:40–43,82–162`, `hash/snes.xml`.
//! 6. ikari / project sd2snes, FXPAK firmware v1.12.0
//!    `d3cf84be83c8353834f438026cb94dedb7be019c`,
//!    <https://github.com/mrehkopf/sd2snes/tree/v1.12.0>.
//!    `verilog/sd2snes_gsu/gsu.v:458–465,646–760,1954–1962,2100`.
//! 7. Martin Korth (nocash), [Fullsnes — SNES Cart GSU-n](https://problemkaputt.de/fullsnes.htm#snescartgsunprogrammablerisccpuakasuperfxmariochip10games)
//!    (chip versions, PCBs, memory/I/O maps, opcode errata, caches and hardware bugs).
//! 8. Snes Central, [Super FX chip archive](https://snescentral.com/chips.php?chiptype=SuperFX)
//!    and PCB database.
//!
//! [U-1577]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-1577-superfx-clock-selection.md
//! [U-3020]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3020-gsu-vcr-and-revision-features.md
//! [U-3021]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3021-gsu-mmio-mirrors-and-bus-gating.md
//! [U-3022]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3022-gsu-sfr-il-ih-and-irq-mask.md
//! [U-3023]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3023-gsu-rpix-sign-and-sbk-rambr.md
//! [U-3024]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3024-gsu-multiplier-edge-cases.md
//! [U-3025]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3025-gsu-hardware-errata-stop-and-cache.md
//! [U-3026]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3026-gsu-cycle-timing-and-streaming-cache.md
//! [U-3027]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3027-gsu-plot-dither-transparency-order.md
//! [U-3028]: https://github.com/Tower-of-Power/topemu/blob/main/docs/unknowns/U-3028-gsu-bus-conflict-and-stall-phase.md
//!
//! # Fixture list
//!
//! Project-authored GSU test programs required from the Stage 2 implementation
//! cut (`#926`). Run under deterministic zero-filled RAM and stock 100% clock.
//!
//! 1. **Prefix state, delay slot and branch preservation** (consensus \[2]\[3]\[4]\[5], §2–§3).
//!    Execute `TO`/`FROM`/`WITH`/`MOVE`/`MOVES`/`ALT1–3`, a taken and untaken
//!    `BGE` (`$06`) and `BLT` (`$07`) pair with `S != OV` and `S == OV`, a
//!    prefixed `BRA` whose delay-slot byte consumes the preserved `ALT1` and
//!    `FROM` state, and a multi-byte `IWT` placed in a `JMP` delay slot whose
//!    two immediate bytes come from the jump target. Verify final registers
//!    `R0–R15` and `SFR` flags (`Z, CY, S, OV, B, ALT1, ALT2`).
//! 2. **ALU, byte and multiplier edge cases** (consensus / Mesen2 \[2]\[3]\[4], §3–§4).
//!    Test `ADD`/`ADC`/`SUB`/`SBC`/`CMP` borrow and signed overflow boundaries,
//!    `DIV2` on `$FFFF` (yields `$0000`, `CY=1`), `LOB`/`HIB` sign flag from
//!    bit 7 (`$0080` sets `S=1`), `MERGE` special flags on `$0000`, `$1000`,
//!    `$2000`, `$4000`, `$8000`, `MULT`/`UMULT` (register and immediate), and
//!    `FMULT`/`LMULT` (checking `R4`, `Dreg`, and `CY` from bit 15 of the
//!    32-bit product). Measure master-clock deltas across `CLSR ∈ {0, 1}` and
//!    `CFGR.MS0 ∈ {0, 1}` and verify the Mesen2 contract cycle counts.
//! 3. **ROM prefetch (`R14`/`ROMB`), RAM word alignment and `SBK`** (consensus \[2]\[3]\[4], §3).
//!    Load `R14` and execute `GETB`/`GETBH`/`GETBL`/`GETBS`/`GETC`; execute
//!    `ROMB` while a prefetch is pending and confirm `GETB` returns the byte
//!    from the *old* bank. Execute `STW`/`LDW`/`SM`/`LM` at an odd RAM address
//!    (e.g. `$0011`) and confirm low byte maps to `$0011` and high byte maps to
//!    `$0010` (`addr ^ 1`). Follow `LM` with `SBK` and confirm writeback to the
//!    latched address in `RAMBR`.
//! 4. **Instruction cache (`CBR`, `CACHE`, `LJMP`, host preload)** (consensus \[2]\[3]\[4], §5).
//!    Pre-load a 16-byte routine via S-CPU writes to `$3100–$310F` with `GO=0`,
//!    confirm writing `$310F` marks line 0 valid, and run it with `RON=0, RAN=0`
//!    (placing `STOP` before byte 15 so the post-`STOP` prefetch stays inside
//!    line 0). Verify `CACHE` invalidates only when `CBR != (R15 & $FFF0)`,
//!    `LJMP` updates `PBR`/`CBR` and invalidates, `STOP` preserves `CBR` and
//!    valid flags, and writing `SFR.G` from `1 -> 0` clears `CBR = $0000` and
//!    invalidates all 32 lines.
//! 5. **Pixel caches, `PLOT`/`RPIX`, bitplanes, dithering and `OBJ` mode**
//!    (consensus / Mesen2 \[2]\[3]\[4], §6).
//!    Plot partial and full 8-pixel slivers across 2bpp, 4bpp and 8bpp modes
//!    and heights 128, 160, 192 and OBJ (`POR.4 = 1`). Verify that pending
//!    pixels do not appear in RAM after `STOP` until flushed by sliver change,
//!    8-pixel completion or `RPIX`. Verify `POR.0` transparency (including
//!    2bpp `(COLR & $03) == 0` under Mesen2), `POR.1` checkerboard dithering,
//!    `POR.2`/`POR.3` nibble loading, `R1` increment on skipped transparent
//!    pixels, exact bitplane byte layout (`+0/+1/+16/+17/+32/+33/+48/+49`),
//!    and `RPIX` readback value and `Z`/`S` flags.
//! 6. **Bus ownership (`RON`/`RAN`), conflict vectors and `STOP`/`IRQ` handoff**
//!    (consensus / Mesen2 \[2]\[3]\[4], §1, §7).
//!    With `G=1, RON=1`, verify S-CPU reads of `$00:FFE4–$00:FFEF` return the
//!    fixed `$0104/$0100/$0100/$0108/$0100/$010C` vector table; with `G=1,
//!    RAN=1`, verify S-CPU reads return `$00` and writes are ignored (Mesen2
//!    contract), and verify non-`SFR`/`SCMR`/`VCR` MMIO reads return `$00`.
//!    Clear `RON` mid-run, confirm the GSU stalls until `SCMR` restores `RON=1`.
//!    Verify `STOP` sets `R15 = STOP_addr + 2`, clears `G`, asserts `/IRQ` and
//!    `SFR.IRQ` when `CFGR.IRQ == 0` (and suppresses `/IRQ` when `CFGR.IRQ == 1`),
//!    and reading `$3031` clears `SFR.IRQ` and deasserts `/IRQ`.
//! 7. **Host latch protocol, power-on determinism and warm reset** (consensus /
//!    Mesen2 \[2], §1, §9).
//!    Write even byte `$3000` and confirm `R0` is unchanged until odd byte
//!    `$3001` commits the 16-bit word; verify `$301F` starts execution. Verify
//!    all registers, `Pipeline = $01`, valid flags, and volatile Game Pak RAM
//!    are deterministically zeroed at power-on, and that warm reset resets GSU
//!    registers and cache RAM while preserving Game Pak RAM.
//!
//! # Provenance
//!
//! Stage 1 author: `gemini-4-neon`, issue `#911` (part of M-SNES epic `#651`).
//! Source-only inspection of pinned Mesen2 (`20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//! stock `GsuClockSpeed = 100%`, deterministic zero-filled RAM), ares
//! (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), bsnes v115
//! (`8e80d2f8a43e34a82931e25143b279e5fbcfaedc`), MAME 0.289 (`mame0289`),
//! FXPAK v1.12.0 (`d3cf84be83c8353834f438026cb94dedb7be019c`), Fullsnes and
//! Snes Central. `snes9x` was reserved for black-box observation only; no
//! `snes9x` observation was collected in this pass. Zero original vendor
//! source or ROM/media bytes were opened. Under `TopEmu`'s two-stage clean-room
//! policy (`docs/process/CLEAN-ROOM.md`), Stage 1 author `gemini-4-neon` is
//! excluded from implementing `#926` (`X3-SNES-GSU: Super FX implementation`).

use super::super::cart::{Select, mirror};
use core::borrow::Borrow;
use top_cart::snes::GsuRevision;
use top_gsu::{Bus, ReadBus};
use top_state::{MemBlock, MemClass, MemId};

const CACHE_SIZE: usize = 512;

pub(crate) struct Attachment {
    pub(crate) revision: GsuRevision,
    pub(crate) cache: MemBlock,
}

impl Attachment {
    pub(crate) fn new(revision: GsuRevision) -> Self {
        Self {
            revision,
            cache: MemBlock::new(
                MemId {
                    path: [0; 4],
                    key: 14,
                },
                MemClass::Volatile,
                CACHE_SIZE,
            ),
        }
    }

    pub(crate) fn reset(&mut self) {
        let wrote = self.cache.write(0, &[0; CACHE_SIZE]);
        debug_assert!(wrote);
    }

    pub(crate) fn register(&self, address: u32) -> Option<u16> {
        let [lo, hi, bank, _] = address.to_le_bytes();
        let reg = u16::from_le_bytes([lo, hi]);
        let end = if self.revision == GsuRevision::MarioChip1 {
            0x347f
        } else {
            0x34ff
        };
        (bank & 0x40 == 0 && (0x3000..=end).contains(&reg)).then_some(reg & 0x33ff)
    }
}

/// Cartridge-side physical selects for the retail wiring rows (§8).
pub(in crate::snes) fn host_select(
    revision: GsuRevision,
    address: u32,
    rom_len: usize,
    sram_bytes: usize,
) -> Option<Select> {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let bank = bank & 0x7f;
    let offset = usize::from(u16::from_le_bytes([lo, hi]));
    let mario = revision == GsuRevision::MarioChip1;
    let ram_offset =
        if mario && (0x60..=0x7f).contains(&bank) || !mario && matches!(bank, 0x70 | 0x71) {
            Some(usize::from(bank & 1) * 0x10000 + offset)
        } else if !mario && bank < 0x40 && (0x6000..0x8000).contains(&offset) {
            Some(offset & 0x1fff)
        } else {
            None
        };
    if let Some(raw) = ram_offset {
        return (sram_bytes != 0).then(|| Select::Sram(raw & (sram_bytes - 1)));
    }
    let raw = match bank {
        0x00..=0x3f if offset >= 0x8000 && (!mario || bank < 0x20) => {
            usize::from(bank) * 0x8000 + (offset & 0x7fff)
        }
        0x40..=0x5f if !mario => usize::from(bank & 31) * 0x10000 + offset,
        _ => return None,
    };
    (rom_len != 0).then(|| Select::Rom(mirror(raw, rom_len)))
}

pub(crate) const ROM_CONFLICT: [u8; 16] = [0, 1, 0, 1, 4, 1, 0, 1, 0, 1, 8, 1, 0, 1, 12, 1];

pub(crate) struct GsuBus<'a, Ram, Cache> {
    pub(crate) rom: &'a [u8],
    pub(crate) ram: Ram,
    pub(crate) cache: Cache,
}

pub(crate) fn program_byte(rom: &[u8], ram: &MemBlock, address: u32) -> u8 {
    let [lo, hi, bank, _] = address.to_le_bytes();
    let offset = usize::from(u16::from_le_bytes([lo, hi]));
    let raw = match bank {
        0x00..=0x3f => usize::from(bank) * 0x8000 + (offset & 0x7fff),
        0x40..=0x5f => usize::from(bank & 31) * 0x10000 + offset,
        0x70..=0x71 => return ram_byte(ram, usize::from(bank & 1) * 0x10000 + offset),
        _ => return 0,
    };
    rom[mirror(raw, rom.len())]
}

fn ram_byte(ram: &MemBlock, offset: usize) -> u8 {
    ram.bytes()[offset & (ram.len() - 1)]
}

impl<R: Borrow<MemBlock>, C: Borrow<MemBlock>> ReadBus for GsuBus<'_, R, C> {
    fn program_byte(&self, address: u32) -> u8 {
        program_byte(self.rom, self.ram.borrow(), address)
    }

    fn ram_byte(&self, offset: u32) -> u8 {
        ram_byte(
            self.ram.borrow(),
            usize::try_from(offset).unwrap_or_default(),
        )
    }

    fn cache_byte(&self, offset: u16) -> u8 {
        self.cache.borrow().bytes()[usize::from(offset)]
    }
}

impl Bus for GsuBus<'_, &mut MemBlock, &mut MemBlock> {
    fn write_ram(&mut self, offset: u32, value: u8) {
        let offset = usize::try_from(offset).unwrap_or_default() & (self.ram.len() - 1);
        let wrote = self.ram.set(offset, value);
        debug_assert!(wrote);
    }

    fn write_cache(&mut self, offset: u16, value: u8) {
        let wrote = self.cache.set(usize::from(offset), value);
        debug_assert!(wrote);
    }
}
