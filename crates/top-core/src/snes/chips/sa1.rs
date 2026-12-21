// SPDX-License-Identifier: MPL-2.0
//! Nintendo SA-1 (Super Accelerator 1, Ricoh RF5A123) — 65C816 cartridge
//! coprocessor.
//!
//! # Used in
//!
//! Super Nintendo Entertainment System (NTSC) and Super Famicom (NTSC-J), plus
//! PAL Super Nintendo cartridges via the integrated region-strapped CIC and
//! console master clock \[1]\[5]\[6]\[8].
//!
//! Verified PCB families carrying the SA-1 include:
//!
//! - `SHVC-1L0N3S-01` / `SNSP-1L0N3S-01`: SA-1 with 8 KiB volatile BW-RAM and
//!   no battery (for example, *Dragon Ball Z: Hyper Dimension* JP/EU) \[3]\[8].
//! - `SHVC-1L3B-01/02/10/11`: SA-1 with 8 KiB battery-backed BW-RAM (for
//!   example, *Kirby Super Star*, *PGA Tour '96*, *PGA European Tour*,
//!   *Power Rangers Zeo: Battle Racers*) \[3]\[8].
//! - `SHVC-1L5B-11/20`: SA-1 with 32 KiB battery-backed BW-RAM (for example,
//!   *Super Mario RPG: Legend of the Seven Stars*, *Kirby's Dream Land 3*,
//!   *Mini 4WD Shining Scorpion Let's & Go!!*) \[3]\[8].
//! - `BSC-1L3B-01` / `BSC-1L5B-01`: SA-1 with BW-RAM plus a Satellaview BS-X
//!   memory pack slot (*Itoi Shigesato no Bass Tsuri No. 1*, *SD Gundam G
//!   Next*) \[3].
//! - Battery-backed I-RAM variant with zero BW-RAM: *Pachi-Slot Monogatari -
//!   PAL Kougyou Special* (Japan), where battery backup preserves the 2 KiB
//!   internal RAM instead of external BW-RAM \[2]\[8].
//!
//! **Deduplicated retail title count: 34 confirmed retail titles** (regional
//! releases and mask-ROM revisions deduplicated under one parent title,
//! matching the cartridge inventory in #859) \[1]\[5]\[8]. Informal lists
//! occasionally cite 35 titles by splitting *Asahi Shinbun Rensai: Katou
//! Hifumi Kudan Shougi: Shingiryuu* under two romanizations ("Katou
//! Ichi-Ni-San" and "Katou Hifumi"). MAME 0.289's `hash/snes.xml` also
//! contains 34 `lorom_sa1` parent entries, but via two offsetting catalog
//! errors: `pga` (*PGA Tour Golf*, a 1992 plain `LoROM` title) is misclassified
//! as `lorom_sa1`, whereas `pslotmp` (*Pachi-Slot Monogatari - PAL Kougyou
//! Special*, a confirmed SA-1 title) is misclassified as plain `lorom`
//! \[5]\[8] (see U-1575 and U-3008).
//!
//! # Overview
//!
//! The SA-1 is a custom 128-pin QFP Ricoh ASIC (`RF5A123`) combining a second
//! WDC 65C816-compatible CPU core with cartridge bus arbitration, a Super MMC
//! bank controller (up to 8 MiB ROM), 2 KiB of internal static RAM (I-RAM), a
//! controller for up to 256 KiB of external Backup/Work RAM (BW-RAM) with a
//! 2bpp/4bpp chunky bitmap aperture, a DMA controller supporting direct and
//! planar character-conversion transfers, a 16-bit signed/unsigned arithmetic
//! unit with a 40-bit multiply-accumulate register, a variable-length
//! bitstream decoder, an H/V or 18-bit linear interval timer, inter-CPU
//! interrupt/message registers, and an integrated CIC lockout circuit
//! \[2]\[3]\[4]\[5]\[6]\[7]. The SA-1 carries no user-supplied internal
//! firmware roles (D6) \[1].
//!
//! The SA-1 has no crystal of its own. Cartridge edge pin 1 (`SYSCLK`, routed
//! to SA-1 pin 121) supplies the console master clock, which the SA-1 divides
//! by 2 to produce its internal execution clock (consensus \[2]\[3]\[4]\[5],
//! official \[6]\[7]):
//!
//! ```text
//! Domain                   NTSC (Hz)            PAL (Hz)
//! Console master (SYSCLK)  21,477,272.72...     21,281,370
//! SA-1 CPU clock (÷ 2)     10,738,636.36...     10,640,685
//! BW-RAM access rate (÷ 4)  5,369,318.18...      5,320,342.5
//! Timer dot rate (÷ 4)      5,369,318.18...      5,320,342.5
//! ```
//!
//! SA-1 pin 127 (`Region`) straps the package to GND for NTSC or VCC (+5 V)
//! for PAL to configure the integrated CIC and regional parameters (official
//! pinout \[7], U-3007).
//!
//! # Register / port map
//!
//! ## Dual-CPU address map
//!
//! Both CPUs share ROM, I-RAM, BW-RAM, and parts of the `$2200–$23FF` MMIO
//! aperture. Console WRAM (`$7E–$7F`, `$00–$3F/$80–$BF:$0000–$1FFF`), S-PPU,
//! S-APU, and 5A22 registers exist only on the S-CPU bus; the SA-1 CPU cannot
//! see them (consensus \[2]\[3]\[4]\[5]).
//!
//! ```text
//! Region (banks : offset)             S-CPU access                          SA-1 CPU access
//! 00–3F,80–BF : 0000–07FF             Console WRAM (low 2 KiB)              I-RAM (2 KiB, CIWP)
//! 00–3F,80–BF : 0800–1FFF             Console WRAM (upper 6 KiB)            Unmapped (note 3)
//! 00–3F,80–BF : 2200–23FF             SA-1 host MMIO                        SA-1 coprocessor MMIO
//! 00–3F,80–BF : 3000–37FF             I-RAM (2 KiB, SIWP)                   I-RAM (2 KiB, CIWP)
//! 00–3F,80–BF : 3800–3FFF             Unmapped (note 3)                     Unmapped (note 3)
//! 00–3F,80–BF : 6000–7FFF             BW-RAM 8 KiB bank (BMAPS)             BW-RAM 8 KiB bank (BMAP, linear/bitmap)
//! 00–1F       : 8000–FFFF             ROM slot C (fixed 0 or CXB)           ROM slot C (fixed 0 or CXB)
//! 20–3F       : 8000–FFFF             ROM slot D (fixed 1 or DXB)           ROM slot D (fixed 1 or DXB)
//! 80–9F       : 8000–FFFF             ROM slot E (fixed 2 or EXB)           ROM slot E (fixed 2 or EXB)
//! A0–BF       : 8000–FFFF             ROM slot F (fixed 3 or FXB)           ROM slot F (fixed 3 or FXB)
//! 40–4F       : 0000–FFFF             BW-RAM linear (up to 256 KiB mirror)  BW-RAM linear (up to 256 KiB mirror)
//! 50–5F       : 0000–FFFF             Unmapped (open bus)                   BW-RAM linear mirror (note 2, U-3005)
//! 60–6F       : 0000–FFFF             Unmapped (open bus)                   BW-RAM bitmap (2bpp or 4bpp, BBF)
//! C0–CF       : 0000–FFFF             ROM 1 MiB bank CXB[2:0]               ROM 1 MiB bank CXB[2:0]
//! D0–DF       : 0000–FFFF             ROM 1 MiB bank DXB[2:0]               ROM 1 MiB bank DXB[2:0]
//! E0–EF       : 0000–FFFF             ROM 1 MiB bank EXB[2:0]               ROM 1 MiB bank EXB[2:0]
//! F0–FF       : 0000–FFFF             ROM 1 MiB bank FXB[2:0]               ROM 1 MiB bank FXB[2:0]
//! 00          : FFEA–FFEB,FFEE–FFEF   ROM or SNV/SIV when SCNT.4/6 = 1      ROM (SA-1 uses CRV/CNV/CIV vectors)
//! ```
//!
//! ## MMIO register map (`$2200–$23FF`)
//!
//! Accessible in banks `$00–$3F` and `$80–$BF`. "Owner" names which CPU writes
//! (or reads) the register; accesses by the non-owning CPU are ignored on
//! write and return unmapped/open-bus values on read (consensus
//! \[2]\[3]\[4]\[5], official \[6]). Unlisted addresses in `$2200–$23FF` are
//! unused holes (U-3007).
//!
//! ```text
//! Addr    Name   Dir  Owner   Reset  Bit fields
//! $2200   CCNT   W    S-CPU   $20    [7] SA1-IRQ, [6] SA1-RDYB (wait), [5] SA1-RESB (reset),
//!                                    [4] SA1-NMI, [3:0] SMEG (S-CPU -> SA-1 message)
//! $2201   SIE    W    S-CPU   $00    [7] CPU-IRQEN, [5] CHDMA-IRQEN
//! $2202   SIC    W    S-CPU   $00    [7] CPU-IRQCL, [5] CHDMA-IRQCL
//! $2203   CRVL   W    S-CPU   $00    SA-1 reset vector low byte
//! $2204   CRVH   W    S-CPU   $00    SA-1 reset vector high byte
//! $2205   CNVL   W    S-CPU   $00    SA-1 NMI vector low byte
//! $2206   CNVH   W    S-CPU   $00    SA-1 NMI vector high byte
//! $2207   CIVL   W    S-CPU   $00    SA-1 IRQ vector low byte
//! $2208   CIVH   W    S-CPU   $00    SA-1 IRQ vector high byte
//! $2209   SCNT   W    SA-1    $00    [7] CPU-IRQ, [6] CPU-IVSW (SIV override),
//!                                    [4] CPU-NVSW (SNV override), [3:0] CMEG (SA-1 -> S-CPU msg)
//! $220A   CIE    W    SA-1    $00    [7] SA1-IRQEN, [6] TIMER-IRQEN, [5] DMA-IRQEN, [4] SA1-NMIEN
//! $220B   CIC    W    SA-1    $00    [7] SA1-IRQCL, [6] TIMER-IRQCL, [5] DMA-IRQCL, [4] SA1-NMICL
//! $220C   SNVL   W    SA-1    $00    S-CPU NMI override vector low byte
//! $220D   SNVH   W    SA-1    $00    S-CPU NMI override vector high byte
//! $220E   SIVL   W    SA-1    $00    S-CPU IRQ override vector low byte
//! $220F   SIVH   W    SA-1    $00    S-CPU IRQ override vector high byte
//! $2210   TMC    W    SA-1    $00    [7] HVSELB (0=H/V, 1=18-bit linear), [1] VEN, [0] HEN
//! $2211   CTR    W    SA-1    —      Write restarts SA-1 timer counters to 0
//! $2212   HCNTL  W    SA-1    $00    Timer H-count target bits [7:0]
//! $2213   HCNTH  W    SA-1    $00    Timer H-count target bit [0] (bit 8 of 9-bit H target)
//! $2214   VCNTL  W    SA-1    $00    Timer V-count target bits [7:0]
//! $2215   VCNTH  W    SA-1    $00    Timer V-count target bit [0] (bit 8 of 9-bit V target)
//! $2220   CXB    W    S-CPU   $00    [7] CBMODE (LoROM $00–$1F override), [2:0] bank C (1 MiB)
//! $2221   DXB    W    S-CPU   $01    [7] DBMODE (LoROM $20–$3F override), [2:0] bank D (1 MiB)
//! $2222   EXB    W    S-CPU   $02    [7] EBMODE (LoROM $80–$9F override), [2:0] bank E (1 MiB)
//! $2223   FXB    W    S-CPU   $03    [7] FBMODE (LoROM $A0–$BF override), [2:0] bank F (1 MiB)
//! $2224   BMAPS  W    S-CPU   $00    [4:0] S-CPU 8 KiB BW-RAM bank at $6000–$7FFF (0..31)
//! $2225   BMAP   W    SA-1    $00    [7] SW46 (0=linear $40–$43, 1=bitmap $60–$6F), [6:0] bank
//! $2226   SBWE   W    S-CPU   $00    [7] SWEN (S-CPU BW-RAM write enable)
//! $2227   CBWE   W    SA-1    $00    [7] CWEN (SA-1 BW-RAM write enable)
//! $2228   BWPA   W    S-CPU   $0F    [3:0] BW-RAM protected area size = 256 << BWPA bytes
//! $2229   SIWP   W    S-CPU   $00    [7:0] S-CPU I-RAM write enable per 256 B block (1=writable)
//! $222A   CIWP   W    SA-1    $00    [7:0] SA-1 I-RAM write enable per 256 B block (1=writable)
//! $2230   DCNT   W    SA-1    $00    [7] DMAEN, [6] DPRIO, [5] CDEN, [4] CDSEL,
//!                                    [2] DD (0=I-RAM, 1=BW-RAM), [1:0] SD (0=ROM, 1=BW, 2=I-RAM)
//! $2231   CDMA   W    Shared  $00    [7] CHDEND (end CC1), [4:2] SIZE (width 1<<n tiles, max 5),
//!                                    [1:0] CB (0=8bpp, 1=4bpp, 2=2bpp)
//! $2232   SDAL   W    Shared  $00    DMA source start address [7:0]
//! $2233   SDAH   W    Shared  $00    DMA source start address [15:8]
//! $2234   SDAB   W    Shared  $00    DMA source start address [23:16]
//! $2235   DDAL   W    Shared  $00    DMA destination start address [7:0]
//! $2236   DDAH   W    Shared  $00    DMA destination [15:8] (triggers Normal->I-RAM or CC1 DMA)
//! $2237   DDAB   W    Shared  $00    DMA destination [23:16] (triggers Normal->BW-RAM DMA)
//! $2238   DTCL   W    SA-1    $00    DMA terminal counter [7:0]
//! $2239   DTCH   W    SA-1    $00    DMA terminal counter [15:8]
//! $223F   BBF    W    SA-1    $00    [7] BW-RAM bitmap depth (0=4bpp, 1=2bpp)
//! $2240–  BRF0–  W    SA-1    $00    Bitmap register file (16 bytes; $2247/$224F trigger CC2)
//! $224F   BRF15
//! $2250   MCNT   W    SA-1    $00    [1] ACM (1=cumulative sum & clear MR), [0] MD (0=mul, 1=div)
//! $2251   MAL    W    SA-1    $00    Multiplicand / dividend [7:0]
//! $2252   MAH    W    SA-1    $00    Multiplicand / dividend [15:8]
//! $2253   MBL    W    SA-1    $00    Multiplier / divisor [7:0]
//! $2254   MBH    W    SA-1    $00    Multiplier / divisor [15:8] (starts arithmetic op)
//! $2258   VBD    W    SA-1    $00*   [7] HL (0=fixed, 1=auto-inc), [3:0] VB shift (0 means 16)
//! $2259   VDAL   W    SA-1    $00    Variable-length data start address [7:0]
//! $225A   VDAH   W    SA-1    $00    Variable-length data start address [15:8]
//! $225B   VDAB   W    SA-1    $00    Variable-length data start address [23:16] (resets bit pos)
//! $2300   SFR    R    S-CPU   $00    [7] CPU-IRQFL, [6] CPU-IVSW, [5] CHDMA-IRQFL,
//!                                    [4] CPU-NVSW, [3:0] CMEG
//! $2301   CFR    R    SA-1    $00    [7] SA1-IRQFL, [6] TIMER-IRQFL, [5] DMA-IRQFL,
//!                                    [4] SA1-NMIFL, [3:0] SMEG
//! $2302   HCRL   R    SA-1    $00    Latches HCR & VCR, returns H-count [7:0]
//! $2303   HCRH   R    SA-1    $00    Returns latched H-count [8] (upper bits 0)
//! $2304   VCRL   R    SA-1    $00    Returns latched V-count [7:0]
//! $2305   VCRH   R    SA-1    $00    Returns latched V-count [8] (upper bits 0)
//! $2306–  MR0–   R    SA-1    $00    Arithmetic result bytes [7:0]..[39:32] (LE)
//! $230A   MR4
//! $230B   OF     R    SA-1    $00    [7] Arithmetic cumulative-sum overflow flag
//! $230C   VDPL   R    SA-1    —      Variable-length 16-bit window low byte
//! $230D   VDPH   R    SA-1    —      Variable-length 16-bit window high byte (auto-inc if HL=1)
//! $230E   VC     R    S-CPU   open   Documented version code; returns open bus on silicon
//! ```
//!
//! `*` At power-on, ares and bsnes initialize the effective VBD shift width
//! `VB` to `16` (`0` encoding), whereas Mesen2 and MAME initialize raw `VBD`
//! state to `0` (`Sa1.cpp:850`, `sa1.cpp:259`, `sa1.cpp:193`).
//!
//! # Behaviour and quirks
//!
//! 1. **Super MMC ROM banking (`$2220–$2223`) and BS-X memory pack.** Four
//!    S-CPU-writable registers (`CXB`, `DXB`, `EXB`, `FXB`) partition up to
//!    8 MiB of ROM into 1 MiB banks selectable into eight regions shared by
//!    both CPUs (consensus \[2]\[3]\[4]\[5], `Sa1.cpp:668–686`,
//!    `rom.cpp:32–56`, `sa1.cpp:1049–1067`):
//!
//!    - Linear HiROM-style banks `$C0–$CF`, `$D0–$DF`, `$E0–$EF`, and
//!      `$F0–$FF` always map the 1 MiB bank selected by bits `2:0` of `CXB`,
//!      `DXB`, `EXB`, and `FXB`, respectively.
//!    - LoROM-style upper-half banks (`$00–$1F`, `$20–$3F`, `$80–$9F`, and
//!      `$A0–$BF` at `$8000–$FFFF`, 32 KiB per bank = 1 MiB per 32-bank
//!      group) map fixed ROM banks `0`, `1`, `2`, and `3` when bit 7
//!      (`*BMODE`) of the corresponding register is `0`, and map the selected
//!      `[2:0]` bank when bit 7 is `1`.
//!    - Power-on defaults are `CXB = $00`, `DXB = $01`, `EXB = $02`, and
//!      `FXB = $03` (consensus \[2]\[3]\[4]\[5]).
//!    - Physical ROM smaller than 8 MiB mirrors per the cartridge binary-decode
//!      folding rule (`top-core/src/snes/cart.rs`, note 2). On `BSC-1L3B-01`
//!      and `BSC-1L5B-01` boards with an attached BS-X memory pack, ROM
//!      addresses with bit 22 set (1 MiB banks `4..7`) route to the memory
//!      pack instead of mask ROM (single-source ares/bsnes \[3]\[4],
//!      `rom.cpp:26–29`).
//!
//! 2. **BW-RAM apertures, bitmap mode, and write protection (`$2224–$2228`,
//!    `$223F`).** External BW-RAM (up to 256 KiB; retail PCBs install 0, 8, or
//!    32 KiB, wrapped to installed power-of-two size) is accessible through
//!    four views (consensus \[2]\[3]\[4]\[5]):
//!
//!    - **Linear window**: `$40–$4F:0000–$FFFF` for both CPUs (mirroring the
//!      256 KiB BW-RAM space across the 1 MiB aperture). On the SA-1 CPU side
//!      only, banks `$50–$5F:0000–$FFFF` also mirror linear BW-RAM in Mesen2
//!      and ares (`Sa1.cpp:70`, `memory.cpp:37`), while MAME leaves `$50–$5F`
//!      unmapped (`sa1.cpp:1299–1305`) (consensus Mesen2/ares \[2]\[3],
//!      U-3005).
//!    - **S-CPU banked window (`$00–$3F/$80–$BF:$6000–$7FFF`)**: selects an
//!      8 KiB linear bank `BMAPS[4:0] * $2000` (0..31) (consensus
//!      \[2]\[3]\[4]\[5]).
//!    - **SA-1 banked window (`$00–$3F/$80–$BF:$6000–$7FFF`)**: controlled by
//!      `BMAP` (`$2225`). When bit 7 (`SW46`) is `0`, the window projects an
//!      8 KiB linear bank (`(BMAP & $1F) * $2000` in ares/bsnes; `BMAP[6:0] *
//!      $2000` masked to BW-RAM size in Mesen2 — identical for ≤ 256 KiB
//!      BW-RAM). When `SW46` is `1`, the window projects an 8 KiB slice
//!      `BMAP[6:0] * $2000` (0..127) of the `$60–$6F` bitmap view (consensus
//!      \[2]\[3]\[4]\[5]).
//!    - **SA-1 bitmap window (`$60–$6F:0000–$FFFF`)**: 1 MiB pixel-addressed
//!      view of BW-RAM controlled by `BBF` (`$223F` bit 7) (consensus
//!      \[2]\[3]\[4]\[5], `Sa1BwRamHandler.h:89–113`, `bwram.cpp:86–130`):
//!      - `BBF = 0` (4bpp): byte offset `a` maps to BW-RAM byte `(a >> 1)`
//!        nibble `(a & 1) * 4` (bits `[3:0]` for even `a`, `[7:4]` for odd
//!        `a`). Reads return `0x00..0x0F`; writes preserve the untouched
//!        nibble.
//!      - `BBF = 1` (2bpp): byte offset `a` maps to BW-RAM byte `(a >> 2)`
//!        crumb `(a & 3) * 2` (bits `[1:0]`, `[3:2]`, `[5:4]`, `[7:6]`). Reads
//!        return `0x00..0x03`; writes preserve the other three pixel fields.
//!    - **Write protection (`SBWE` `$2226`, `CBWE` `$2227`, `BWPA` `$2228`)**:
//!      `BWPA[3:0]` specifies a protected region starting at BW-RAM offset `0`
//!      of length `256 << min(BWPA, 10)` bytes (256 B at `BWPA = 0` up to all
//!      256 KiB at `BWPA >= 10`; power-on default `BWPA = $0F` protects all
//!      BW-RAM). *Kirby's Dream Land 3* proves that writes to the protected
//!      range are blocked **only when both `SWEN` (`$2226.7`) and `CWEN`
//!      (`$2227.7`) are `0`** — if either CPU sets its write-enable bit, both
//!      CPUs may write the protected range (consensus Mesen2/ares \[2]\[3],
//!      `CpuBwRamHandler.h:44–53`, `Sa1BwRamHandler.h:39–48`,
//!      `bwram.cpp:39–41,76–82`). *Divergences*: bsnes v115 and MAME 0.289 do
//!      not enforce BW-RAM write protection (`bwram.cpp:35–43,73–75`,
//!      `sa1.cpp:27,1143,1218`). Furthermore, Mesen2 enforces `BWPA`/`SWEN`/
//!      `CWEN` on SA-1 bitmap-mode writes (`Sa1BwRamHandler.h:104–112`),
//!      whereas ares's `writeBitmap` bypasses protection
//!      (`bwram.cpp:108–130`). Baseline contract follows Mesen2 (enforcing
//!      protection on bitmap writes too; U-3005).
//!
//! 3. **I-RAM mapping, write protection (`$2229–$222A`), and battery backup.**
//!    The 2 KiB internal RAM is mapped at `$00–$3F/$80–$BF:$3000–$37FF` for
//!    both CPUs, and additionally mirrored at `$00–$3F/$80–$BF:$0000–$07FF`
//!    for the SA-1 CPU (providing direct-page and stack memory in bank `$00`)
//!    (consensus \[2]\[3]\[4]\[5]).
//!
//!    - **Write protection**: `SIWP` (`$2229`, S-CPU) and `CIWP` (`$222A`,
//!      SA-1) each contain eight independent write-enable bits covering the
//!      eight 256-byte blocks (`bit k` = block `$k00–$kFF`, `0` = protected,
//!      `1` = writable). Both reset to `$00` at power-on; `CIWP` also resets
//!      to `$00` when S-CPU releases SA-1 reset (`CCNT.5` `1 -> 0`) (consensus
//!      \[2]\[3]\[4]\[5], `Sa1IRamHandler.h:44–49`, `iram.cpp:23–35`,
//!      `sa1.cpp:1138–1140,1203–1204`).
//!    - **Upper unmapped half (`$0800–$0FFF`, `$3800–$3FFF`)**: *Divergence* —
//!      Mesen2 maps `Sa1IRamHandler` across the full 4 KiB page and returns
//!      `$00` for reads with bit 11 set (`Sa1.cpp:41–47`,
//!      `Sa1IRamHandler.h:13–20`), whereas ares, bsnes v115, and MAME map only
//!      the 2 KiB `$0000–$07FF` / `$3000–$37FF` apertures and leave the upper
//!      2 KiB unmapped (open bus on S-CPU, open bus / `$FF` on SA-1)
//!      (`memory.cpp:47–55`, `sa1.cpp:1121,1244`). Contract follows Mesen2's
//!      `$00` readback on the SA-1 bus while noting the open-bus divergence
//!      (U-3005).
//!    - **Battery-backed I-RAM**: When a board profile declares battery backup
//!      with zero BW-RAM (*Pachi-Slot Monogatari - PAL Kougyou Special*), the
//!      2 KiB I-RAM is the durable battery-backed memory extent (consensus
//!      Mesen2/ares \[2]\[3], `Sa1.cpp:910–922`, `save.cpp:50–52`).
//!
//! 4. **Memory contention with the S-CPU and ROM prefetch penalties.** The
//!    S-CPU is always the priority bus master: **the S-CPU never waits for the
//!    SA-1**. Whenever the SA-1 CPU or SA-1 normal DMA accesses a memory class
//!    that the S-CPU is currently accessing, the SA-1 stalls until the S-CPU
//!    releases that memory (official \[6], consensus \[2]\[3]\[4]\[5]):
//!
//!    ```text
//!    SA-1 access target      Base SA-1 cycles   Extra wait on S-CPU conflict   Condition for conflict
//!    Internal / MMIO         1 (2 mclk)         0                              Never conflicts
//!    ROM (read/write)        1 (2 mclk)         +1                             S-CPU accessing ROM ($00–3F/80–BF:$8000–FFFF, $C0–FF)
//!    ROM jump/return target  +1 penalty         +1 if ROM conflict             JMP/JML/JSR/JSL/RTS/RTL/RTI landing in ROM
//!    ROM taken odd branch    +1 penalty         0 (Mesen2) / +1 (ares/bsnes)   Bcc/BRA/BRL taken to odd PC in ROM
//!    I-RAM (read/write)      1 (2 mclk)         +1 (+2 if FastROM / ares/MAME) S-CPU accessing I-RAM ($00–3F/80–BF:$3000–37FF)
//!    BW-RAM (all windows)    2 (4 mclk)         +2 (Mesen2/ares/bsnes) / +2*   S-CPU accessing BW-RAM ($00–3F/80–BF:$6000–7FFF, $40–4F)
//!    ```
//!
//!    *Note*: MAME adds 3 wait cycles on BW-RAM conflict (`-3` extra on top of
//!    the 1-cycle CPU cycle = 4 total cycles, matching Mesen2/ares/bsnes's
//!    2 base + 2 wait = 4 total cycles) (`sa1.cpp:1207–1220`).
//!
//!    - **16-bit ROM prefetch penalties**: Because the SA-1 reads cartridge
//!      ROM over a 16-bit data bus at 5.37 MHz (delivering two bytes every two
//!      10.74 MHz cycles sequentially), non-sequential control transfers into
//!      ROM (`JMP`, `JML`, `JSR`, `JSL`, `RTS`, `RTL`, `RTI`) incur a 1-cycle
//!      refill penalty (plus 1 cycle if the S-CPU conflicts on ROM), and taken
//!      branches (`Bcc`, `BRA`, `BRL`) targeting an odd ROM address incur a
//!      1-cycle penalty (consensus Mesen2/ares/bsnes \[2]\[3]\[4],
//!      `Sa1Cpu.cpp:91–114`, `memory.cpp:5–19`; MAME omits jump/branch
//!      penalties). *Divergences*: Mesen2 does not add a ROM-conflict wait on
//!      odd-address branches (`Sa1Cpu.cpp:106–114`), whereas ares/bsnes call
//!      `idleJump()` and add +1 on conflict (`memory.cpp:16–19`); ares/bsnes
//!      also call `idleJump()` at the end of generic `WDC65816::interrupt()`
//!      (note SA-1 overrides `interrupt()` without calling `idleJump()`).
//!    - **I-RAM conflict and S-CPU bus state**: *Divergences* — Mesen2
//!      determines S-CPU bus occupancy from the last Bus-A memory type
//!      (`GetMemoryTypeBusA()`, which persists across S-CPU internal idle
//!      cycles and DRAM refresh), adding +1 wait cycle on I-RAM conflict and a
//!      second wait cycle only when the S-CPU speed is 6 master clocks
//!      (`Sa1Cpu.cpp:116–144`, `SnesMemoryManager.cpp:259,326`). ares and
//!      bsnes test `cpu.r.mar` per wait step (up to +2 cycles on I-RAM and
//!      BW-RAM) and suppress I-RAM conflict during DRAM refresh
//!      (`cpu.refresh() == 0`), while still testing `cpu.r.mar` during
//!      non-refresh idle cycles (`iram.cpp:1–4`, `memory.cpp:36–55`). Baseline
//!      contract follows Mesen2 (`single-source (Mesen2)` for the exact wait
//!      formula) with hardware silicon arbitration tracked in U-3000.
//!
//! 5. **Normal SA-1 DMA (`$2230–$2239`).** Configured by `DCNT` (`$2230`:
//!    `DMAEN = 1`, `CDEN = 0`), `SDA` (`$2232–$2234`, 24-bit source), `DDA`
//!    (`$2235–$2237`, 24-bit destination), and `DTC` (`$2238–$2239`, 16-bit
//!    byte count). Writing `$2236` (`DDAH`) triggers transfer when destination
//!    is I-RAM (`DD = 0`); writing `$2237` (`DDAB`) triggers transfer when
//!    destination is BW-RAM (`DD = 1`) (consensus \[2]\[3]\[4]\[5],
//!    `Sa1.cpp:352–368`, `io.cpp:469–484`, `sa1.cpp:926–947`).
//!
//!    - **Valid paths and per-byte timing** (consensus \[2]\[3]\[4]\[5],
//!      `Sa1.cpp:605–657`, `dma.cpp:2–45`, `sa1.cpp:322–384`):
//!      - ROM → I-RAM: 1 SA-1 cycle/byte; +1 if S-CPU conflicts on ROM or
//!        I-RAM; +1 more (total 3) if S-CPU conflicts on I-RAM.
//!      - ROM → BW-RAM: 2 SA-1 cycles/byte; +2 (total 4) if S-CPU conflicts
//!        on BW-RAM.
//!      - BW-RAM → I-RAM and I-RAM → BW-RAM: 2 SA-1 cycles/byte; +1 if S-CPU
//!        conflicts on BW-RAM or I-RAM; +1 more (total 4) if S-CPU conflicts
//!        on BW-RAM.
//!    - Each transferred byte increments `SDA` and `DDA` by 1 and decrements
//!      `DTC` by 1. Completion sets `DMA-IRQFL` (`CFR.5`) and asserts SA-1 IRQ
//!      if `DMA-IRQEN` (`CIE.5`) is enabled. Both Mesen2 and ares bypass
//!      `CIWP`/`SIWP` and `BWPA`/`SWEN`/`CWEN` write protection during normal
//!      DMA (`Sa1.cpp:595–603`, `dma.cpp:13–39`).
//!    - *Divergences and omissions*: `DPRIO` (`$2230.6`, SA-1 CPU vs DMA
//!      priority) is latched but unmodeled in all four references — every
//!      reference halts the SA-1 CPU until normal DMA finishes (Mesen2 steps
//!      one byte per `Run()` iteration while blocking CPU execution; ares,
//!      bsnes, and MAME run the entire loop inside the `$2236`/`$2237` write
//!      handler). `DTC = 0` transfers 0 bytes and raises `DMA-IRQFL` in
//!      Mesen2, ares, bsnes, and MAME (with ares/bsnes/MAME post-decrementing
//!      `DTC` to `$FFFF`, whereas Mesen2 leaves `DTC = 0`). bsnes v115
//!      truncates `DDA` to 16 bits (`dma.cpp:6`), fixed to 24 bits in ares and
//!      Mesen2. Invalid same-device combinations (`BW-RAM -> BW-RAM`, `I-RAM
//!      -> I-RAM`, `SD = 3`) are no-ops. Baseline follows Mesen2; hardware
//!      `DPRIO`, `DTC = 0`, and write-protection rules are tracked in U-3004.
//!
//! 6. **Character-conversion DMA (Type 1 and Type 2).** Converts linear chunky
//!    pixel bitmaps into SNES planar 8×8 tile format (bitplanes 0–1 interleaved
//!    at offsets `+0..+15`, bitplanes 2–3 at `+16..+31`, bitplanes 4–5 at
//!    `+32..+47`, bitplanes 6–7 at `+48..+63`, MSB = leftmost pixel `x = 0`)
//!    (consensus \[2]\[3]\[4]\[5]). `CDMA` (`$2231`) sets color depth `CB`
//!    (`0 = 8bpp`, `1 = 4bpp`, `2 = 2bpp`; `3` clamped to `2`) and virtual
//!    horizontal width `1 << min(SIZE, 5)` tiles (`1, 2, 4, 8, 16, 32` tiles).
//!
//!    - **Type 1 (automatic, `DCNT`: `DMAEN = 1, CDEN = 1, CDSEL = 1`)**:
//!      Writing `$2236` (`DDAH`) activates CC1 mode and sets `CHDMA-IRQFL`
//!      (`SFR.5`), asserting S-CPU IRQ if `CHDMA-IRQEN` (`SIE.5`) is enabled.
//!      (*Divergence*: Mesen2 omits checking `DMAEN` on the `$2236` CC1 branch
//!      at `Sa1.cpp:357`, whereas ares/bsnes/MAME require `DMAEN = 1` at
//!      `io.cpp:472`, `sa1.cpp:931`.) While CC1 is active, S-CPU reads from
//!      BW-RAM (typically via S-CPU DMA to PPU VRAM) do not return raw BW-RAM;
//!      whenever `(addr & ((bpp * 8) - 1)) == 0`, the SA-1 converts the 8×8
//!      tile at `tile = ((addr - SDA) & bwram_mask) >> (6 - CB)` (grid
//!      coordinates `tx = tile & (tiles_per_line - 1)`, `ty = tile >> SIZE`,
//!      source `SDA + ty * 8 * bytes_per_line + tx * bpp`, where
//!      `bytes_per_line = (tiles_per_line * 8) >> CB`) from packed pixels in
//!      BW-RAM into planar bytes in I-RAM at `(DDA + offset) & $7FF` and
//!      serves `I-RAM[(DDA + (addr & mask)) & $7FF]` to the S-CPU (consensus
//!      \[2]\[3]\[4]\[5], `Sa1.cpp:776–814`, `dma.cpp:63–104`,
//!      `sa1.cpp:964–1007`). Writing `$2231` with bit 7 (`CHDEND`) = 1 ends
//!      CC1 mode and restores normal BW-RAM reads. On physical silicon, CC1
//!      double-buffers two tiles in I-RAM in the background rather than
//!      converting instantaneously on byte 0 (U-3004).
//!    - **Type 2 (semi-automatic, `DCNT`: `DMAEN = 1, CDEN = 1, CDSEL = 0`)**:
//!      The SA-1 CPU writes 8 pixels (1 pixel per byte, low `bpp` bits used)
//!      into `BRF` bank 0 (`$2240–$2247`) or bank 1 (`$2248–$224F`). Writing
//!      `$2247` or `$224F` converts the 8-byte bank selected by `row & 1` into
//!      planar row bytes at I-RAM base
//!      `dest = (DDA & $7FF & ~((bpp << 4) - 1)) + ((row & 8) * bpp) + ((row & 7) * 2)`,
//!      storing each bitplane `p` at `dest + ((p >> 1) << 4) + (p & 1)`, then
//!      advances `row = (row + 1) & 15` across two consecutive tiles in I-RAM
//!      (consensus \[2]\[3]\[4]\[5], `Sa1.cpp:211–236,816–842`,
//!      `dma.cpp:107–128`, `sa1.cpp:393–410`). Writing `DCNT` (`$2230`) with
//!      `DMAEN = 0` resets `row` to `0` (Mesen2, ares, bsnes; MAME does not
//!      reset `m_cconv2_line` on `DMAEN = 0`).
//!
//! 7. **Arithmetic unit (`$2250–$2254`, `$2306–$230B`).** Controlled by `MCNT`
//!    (`$2250`: bit 1 = `ACM` cumulative sum, bit 0 = `MD` division; `ACM = 1`
//!    forces multiply-accumulate regardless of `MD` and immediately clears the
//!    40-bit `MR` accumulator to `0`). Writing `$2254` (`MBH`) starts the
//!    selected operation (official \[6], consensus \[2]\[3]\[4]\[5]):
//!
//!    - **Signed multiplication (`ACM = 0, MD = 0`)**: `MR[31:0] = (i16)MA *
//!      (i16)MB` (zero-extended into bits `[39:32]` in Mesen2/ares/bsnes).
//!      Duration: **5 SA-1 cycles** (official \[6], Mesen2 `Sa1.cpp:731`).
//!      `MA` is preserved; `MB` is cleared to `0` on completion.
//!    - **Signed-by-unsigned division (`ACM = 0, MD = 1`)**: `(i16)MA /
//!      (u16)MB`, storing signed 16-bit quotient in `MR[15:0]` (`$2306–$2307`)
//!      and unsigned 16-bit remainder in `MR[31:16]` (`$2308–$2309`).
//!      Duration: **5 SA-1 cycles**. Both `MA` and `MB` are cleared to `0` on
//!      completion (consensus Mesen2/ares/bsnes \[2]\[3]\[4]; MAME leaves
//!      `MA`/`MB` intact at `sa1.cpp:856–867`).
//!      - *Negative-dividend and divide-by-zero divergences*: For `MA < 0` and
//!        `MB > 0`, ares and bsnes compute Euclidean/floored division toward
//!        −∞ (`remainder = ((MA % MB) + MB) % MB`, `quotient = (MA -
//!        remainder) / MB`, so `0 <= remainder < MB`, `io.cpp:388–392`).
//!        Mesen2 implements the same floored formula except `if (dividend < 0)
//!        remainder += divisor` omits the outer `% divisor`, causing exact
//!        negative multiples (for example, `-6 / 3`) to yield `remainder = MB`
//!        and `quotient = q - 1` (`Sa1.cpp:754–760`). MAME uses C++ truncating
//!        division toward 0 (`sa1.cpp:862–865`). For `MB == 0`, all four
//!        emulators return `MR = 0` (`Sa1.cpp:751–753`, `io.cpp:385–387`,
//!        `sa1.cpp:858–859`), whereas hardware notes report quotient
//!        `$FFFF`/`$0001` and remainder `|MA|` \[7] (U-3002).
//!    - **Cumulative multiply-accumulate (`ACM = 1`)**: adds signed 32-bit
//!      `(i16)MA * (i16)MB` (sign-extended to 64 bits) to the 40-bit `MR`
//!      register (`$2306–$230A`), stores the carry-out bit 40 into `OF`
//!      (`$230B` bit 7), masks `MR` to 40 bits, preserves `MA`, and clears
//!      `MB` to `0`. Duration: **6 SA-1 cycles** (official \[6], Mesen2
//!      `Sa1.cpp:731–744`; ares/bsnes/MAME compute instantaneously at `$2254`
//!      write).
//!    - **Cycle latency**: Mesen2 gates result commit behind 5 cycles
//!      (mul/div) or 6 cycles (cumulative sum) using `MathStartClock`, leaving
//!      prior `MR` visible until completion; ares, bsnes, and MAME publish
//!      results immediately. Baseline follows Mesen2's 5/6-cycle latency
//!      (`single-source (Mesen2)`), with exact intermediate bit-serial states
//!      and division edge cases tracked in U-3002.
//!
//! 8. **Variable-length bit decoder (`$2258–$225B`, `$230C–$230D`).** Extracts
//!    unaligned 16-bit windows from a 24-bit byte cursor `VDA` (`$2259–$225B`)
//!    plus 3-bit sub-byte bit offset `vbit` (`0..7`) (official \[6], consensus
//!    \[2]\[3]\[4]\[5], used in retail by *Jumpin' Derby*):
//!
//!    - Writing `$225B` (`VDAB`, high address byte) latches bits `[23:16]` of
//!      `VDA` and resets `vbit` to `0`.
//!    - Reading `$230C` (`VDPL`) returns bits `[7:0]` of the 24-bit window
//!      `(byte(VDA) | (byte(VDA+1) << 8) | (byte(VDA+2) << 16)) >> vbit`.
//!      Reading `$230D` (`VDPH`) returns bits `[15:8]` of that window.
//!    - Writing `$2258` (`VBD`) sets mode bit 7 (`HL`: `0` = fixed mode, `1` =
//!      auto-increment mode) and shift width `VB = VBD[3:0]` (with `0`
//!      encoding a 16-bit shift).
//!      - In **fixed mode (`HL = 0`)**, the write to `$2258` immediately
//!        advances `vbit += VB; VDA += vbit >> 3; vbit &= 7`. Reads of `$230C`
//!        and `$230D` do not advance the cursor.
//!      - In **auto-increment mode (`HL = 1`)**, writing `$2258` does not
//!        advance the cursor; each read of `$230D` (`VDPH`) returns the
//!        current high byte and then advances `vbit`/`VDA` by `VB`.
//!    - *Divergences*: Mesen2 checks `value == 0 ? 16 : (value & 0x0F)` at
//!      `Sa1.cpp:280`, so `$2258 = $80` (auto-increment with `VB = 0`) yields
//!      a 0-bit shift in Mesen2 instead of 16 bits, whereas ares, bsnes, and
//!      MAME mask `data & 0x0F` first and treat `0` as `16` in both modes
//!      (`io.cpp:410–413`, `sa1.cpp:881–883`). Also, Mesen2 fetches stream
//!      bytes through `ReadSa1()` (full SA-1 mapping), whereas ares, bsnes,
//!      and MAME use a dedicated VBR path excluding MMIO and bitmap BW-RAM
//!      (`memory.cpp:110–130`, `sa1.cpp:282–320`). None of the four references
//!      models reload latency or ROM contention on VBR fetches (U-3006).
//!
//! 9. **Inter-CPU interrupts, vector overrides, and H/V & linear timers
//!    (`$2200–$2215`, `$2300–$2305`, `$230E`).**
//!
//!    - **S-CPU → SA-1 interrupts (`CCNT` `$2200`, `CIE` `$220A`, `CIC`
//!      `$220B`, `CFR` `$2301`)**: S-CPU sends a 4-bit message (`SMEG`), an
//!      SA-1 IRQ (`CCNT.7`), and an SA-1 NMI (`CCNT.4`). SA-1 reads status in
//!      `CFR` (`$2301`: bit 7 `SA1-IRQFL`, bit 6 `TIMER-IRQFL`, bit 5
//!      `DMA-IRQFL`, bit 4 `SA1-NMIFL`, bits `3:0` `SMEG`), masks each source
//!      in `CIE` (`$220A`), and clears latched flags by writing `1` bits to
//!      `CIC` (`$220B`).
//!    - **SA-1 → S-CPU interrupts (`SCNT` `$2209`, `SIE` `$2201`, `SIC`
//!      `$2202`, `SFR` `$2300`)**: SA-1 sends a 4-bit message (`CMEG`) and an
//!      S-CPU IRQ (`SCNT.7`). Character-conversion Type 1 also raises
//!      `CHDMA-IRQFL` (`SFR.5`). S-CPU reads status in `SFR` (`$2300`: bit 7
//!      `CPU-IRQFL`, bit 6 `CPU-IVSW`, bit 5 `CHDMA-IRQFL`, bit 4 `CPU-NVSW`,
//!      bits `3:0` `CMEG`), enables sources in `SIE` (`$2201`), and clears
//!      flags in `SIC` (`$2202`).
//!    - **Vector overrides (`CRV`/`CNV`/`CIV`, `SNV`/`SIV`)**:
//!      - For the **SA-1 CPU**, reset, NMI, and IRQ vectors come from `CRV`
//!        (`$2203–$2204`), `CNV` (`$2205–$2206`), and `CIV` (`$2207–$2208`)
//!        rather than ROM (`BRK`/`COP` still read ROM) (consensus
//!        \[2]\[3]\[4]\[5]). *Divergence*: ares and bsnes inject `CNV`/`CIV`
//!        regardless of emulation mode (`sa1.cpp:91–116`), whereas Mesen2
//!        replaces only native addresses `$FFEA`/`$FFFC`/`$FFEE`, letting
//!        emulation-mode `$FFFA`/`$FFFE` read ROM (`Sa1Cpu.cpp:41–48`,
//!        `Sa1.cpp:892–903`).
//!      - For the **S-CPU**, when `SCNT.4` (`CPU-NVSW`) = 1, reads of
//!        `$00:FFEA–$00:FFEB` return `SNV` (`$220C–$220D`) instead of ROM;
//!        when `SCNT.6` (`CPU-IVSW`) = 1, reads of `$00:FFEE–$00:FFEF` return
//!        `SIV` (`$220E–$220F`) (consensus \[2]\[3]\[4]\[5],
//!        `Sa1VectorHandler.h:19–35`, `rom.cpp:19–24`, `sa1.cpp:1071–1075`).
//!    - **`CCNT`/`SCNT` write-zero divergence**: In ares, bsnes v115, and MAME
//!      (`io.cpp:121–130,217–225`, `sa1.cpp:609–615,695–699`), writing `1` to
//!      `CCNT.7`/`CCNT.4`/`SCNT.7` latches the flag and writing `0` leaves it
//!      set until cleared via `CIC`/`SIC`. In Mesen2 (`Sa1.cpp:83–89,306–311`),
//!      writing `0` to those bits immediately clears the request flag. Also,
//!      Mesen2's `ProcessInterrupts()` re-pulses SA-1 NMI whenever
//!      `Sa1NmiRequested && Sa1NmiEnabled` is true (`Sa1.cpp:477–479`). This
//!      divergence is tracked in U-3003.
//!    - **H/V and linear timers (`$2210–$2215`, `$2302–$2305`)**:
//!      *Divergence*: Mesen2 latches timer configuration writes (`$2210–$2215`)
//!      but leaves timer counting, `HCR`/`VCR` readback, `CFR.6`, `CIC.6`, and
//!      timer IRQ unimplemented (`Sa1.h:16`, `Sa1.cpp:122–155,369–380`). ares,
//!      bsnes v115, and MAME implement both modes identically on a 1-dot
//!      (4-master-clock / 2-SA-1-clock) cadence (consensus across comparison
//!      emulators \[3]\[4]\[5], `sa1.cpp:58–87`, `io.cpp:36–47`,
//!      `sa1.cpp:208–258`):
//!      - `TMC.7 = 0` (**H/V timer**): `H` increments each dot (`0..340`,
//!        wrapping at 341 dots = 1364 master clocks) and carries into `V`
//!        (`0..261` NTSC, `0..311` PAL).
//!      - `TMC.7 = 1` (**18-bit linear timer**): 9-bit `H` (`0..511`) carries
//!        into 9-bit `V` (`0..511`), wrapping every `2^18` dots (`2^20` master
//!        clocks).
//!      - Writing `$2211` (`CTR`) resets `H = 0, V = 0`. Reading `$2302`
//!        (`HCRL`) atomically latches current `H` and `V` into `HCR`/`VCR` and
//!        returns `HCR[7:0]`; `$2303–$2305` read the latched values.
//!      - Timer IRQ triggers `TIMER-IRQFL` (`CFR.6`) when `(HEN && !VEN && H
//!        == HCNT)`, `(!HEN && VEN && V == VCNT && H == 0)`, or `(HEN && VEN
//!        && V == VCNT && H == HCNT)`. Because Mesen2 lacks timers, the
//!        comparison consensus (ares/bsnes/MAME) supplies the baseline timer
//!        contract while silicon PPU-sync and halt behavior remain U-3001.
//!    - **Version code (`$230E` `VC`)**: Documented in official manuals \[6],
//!      but unimplemented in silicon; S-CPU reads return S-CPU open bus
//!      (consensus \[2]\[3]\[4]\[5], `Sa1.cpp:458–467`, `io.cpp:15–17`,
//!      `sa1.cpp:427–430`).
//!
//! 10. **Reset, power-on state, and deterministic RAM policy.**
//!
//!     - **Cold power-on / console reset**: The SA-1 starts held in reset
//!       (`CCNT = $20`, i.e., `SA1-RESB = 1`, `SA1-RDYB = 0`), with `BWPA =
//!       $0F` (all BW-RAM write-protected), `SBWE = $00`, `CBWE = $00`,
//!       `SIWP = $00`, `CIWP = $00`, `CXB/DXB/EXB/FXB = $00/$01/$02/$03`, all
//!       interrupt enables/flags and DMA/math/timer/VBD registers cleared
//!       (consensus \[2]\[3]\[4]\[5], `Sa1.cpp:844–859`, `sa1.cpp:124–280`,
//!       `sa1.cpp:158–209`).
//!     - **SA-1 reset release (`CCNT.5` `1 -> 0`)**: Clears `CIWP` to `$00`
//!       and starts the SA-1 CPU at `00:CRV`. *Divergence*: Mesen2 and MAME
//!       perform a full 65C816 hardware reset of the SA-1 core (emulation mode
//!       = 1, `I = 1, D = 0, M = 1, X = 1`, `D = 0, DBR = 0, PBR = 0, SP =
//!       $01xx`, `STP = 0, WAI = 0`, `PC = CRV`) (`Sa1.cpp:299–304`,
//!       `sa1.cpp:600–605`), whereas ares only resets `PC`, `DBR`, `STP`, and
//!       `CIWP` (`io.cpp:99–111`) and bsnes v115 only reloads `PC`
//!       (`io.cpp:110–113`). Baseline follows Mesen2/MAME full 65C816 reset
//!       (U-3003).
//!     - **Wait/Ready (`CCNT.6` `SA1-RDYB = 1`)**: Pauses SA-1 CPU execution
//!       without resetting registers. In Mesen2 (`Sa1.cpp:585`), `RDYB = 1`
//!       or `RESB = 1` also pauses an active normal DMA; in ares, `WAI`/`STP`
//!       checks precede `RDYB`/`RESB` (`sa1.cpp:40–47`).
//!     - **Deterministic RAM initialization policy**: Hardware cold SRAM
//!       contents (volatile I-RAM and non-battery/uninitialized BW-RAM) are
//!       unspecified in silicon (U-3007). Inside `top-core`, zero host
//!       randomness or wall-clock entropy is permitted (`AGENTS.md`). The
//!       default deterministic boot profile zero-fills volatile I-RAM and
//!       uninitialized BW-RAM (matching D1 reference settings, ares, and MAME),
//!       with optional deterministic seeded fill patterns supplied solely by
//!       explicit configuration for uninitialized-RAM testing. Battery-backed
//!       BW-RAM (or battery-backed I-RAM on zero-BW-RAM boards) loads from its
//!       persistent save extent before boot.
//!
//! 11. **Bus and clock attachment contract for the M-SNES ADR sync rules.**
//!     Per M-SNES decision D3 \[1], the console has two time domains (S-CPU
//!     master and APU); **the SA-1 adds no third time domain**. Because the
//!     SA-1 clock is an exact integer division of the console master clock
//!     (`2` master ticks per SA-1 cycle, `4` master ticks per BW-RAM access
//!     and timer dot), the SA-1 attaches directly to the **S-CPU master
//!     domain** in `top-time` (ADR-0002 \[10]).
//!
//!     - **Conservative synchronization boundary (default Exact & Play entry
//!       contract)**: Every cross-CPU observable boundary must synchronize the
//!       S-CPU and SA-1 to the exact master-clock edge before applying the
//!       effect:
//!       1. Any S-CPU read or write to SA-1 MMIO (`$2200–$23FF`), I-RAM
//!          (`$3000–$37FF`), BW-RAM (`$6000–$7FFF`, `$40–$4F`), or overridden
//!          vectors (`$00:FFEA–$00:FFEB`, `$00:FFEE–$00:FFEF`).
//!       2. Any SA-1 read or write to MMIO (`$2200–$23FF`), I-RAM, or BW-RAM.
//!       3. Any S-CPU Bus-A cycle targeting ROM, I-RAM, or BW-RAM (including
//!          S-CPU DMA/HDMA beats) while the SA-1 is active (not `RESB = 1` and
//!          not `RDYB = 1` with no active DMA), because S-CPU bus occupancy
//!          alters SA-1 contention wait cycles on the very next SA-1 cycle.
//!       4. Any SA-1 IRQ/NMI assertion or de-assertion targeting S-CPU, and any
//!          CC1 activation/termination (`$2236`/`$2231`) changing S-CPU BW-RAM
//!          read semantics.
//!       5. Any S-CPU or SA-1 reset, debugger stop, or savestate cut (ADR-0013
//!          \[10]).
//!     - **ADR-0008 effect-lookahead constraints**: Under ADR-0008 \[10], a
//!       master cycle may retire ahead of the peer's frontier only when it is
//!       *quiet*, *covered*, and immune to peer reset/disturbance before its
//!       edge `e`:
//!       - **Ineligible for lookahead (must sync conservatively)**:
//!         - All SA-1 ROM, I-RAM, and BW-RAM cycles while the S-CPU is not
//!           provably executing exclusively on console-private space (WRAM /
//!           5A22 / PPU / APU), because an S-CPU access to the same memory
//!           class injects contention wait cycles into the SA-1 (`covered` and
//!           `timing-independence` fail).
//!         - All MMIO accesses (`$2200–$23FF`), CC1 reads, vector-override
//!           reads, and DMA transfers touching shared memory (not *quiet*).
//!         - Any SA-1 cycle while an S-CPU write to `CCNT` (`$2200`) could
//!           assert `SA1-RESB` or `SA1-RDYB` before edge `e`.
//!       - **Conditionally eligible for lookahead (only when proven per
//!         ADR-0008)**:
//!         - SA-1 internal cycles (`Idle`), when the S-CPU frontier cannot
//!           reach `CCNT` (`$2200`) before `e` and no SA-1 timer IRQ deadline
//!           fires before `e`.
//!         - S-CPU accesses strictly confined to console-private space (WRAM,
//!           5A22, PPU, APU) while the SA-1 has no pending or schedulable
//!           S-CPU IRQ, no `SCNT` vector-switch write, and no shared-memory
//!           interaction before the S-CPU's next cartridge access — because
//!           the S-CPU never stalls for the SA-1.
//!         - Any lookahead proof in `#922` / M-SNES ADR (#869) must verify
//!           identical canonical state and ordered effect lists at irregular
//!           mid-instruction and mid-DMA cuts, not solely end-of-frame hashes
//!           (epic #651 architecture rules \[1]).
//!     - **Savestate cut requirements (ADR-0003 / ADR-0013)**: An exact cut
//!       must serialize the full SA-1 65C816 core state (registers, `WAI`/
//!       `STP`, cycle counter / master-phase parity), all 2 KiB I-RAM, all
//!       BW-RAM, every MMIO latch (`$2200–$225B`, `$2300–$230B`), pending math
//!       start clock/countdown, live DMA source/dest/counter/running state,
//!       CC1 active flag and CC2 row counter, timer counters (`H`, `V`,
//!       sub-dot phase) and latched `HCR`/`VCR`, VBD `VDA`/`vbit`/`VB`/`HL`,
//!       SA-1 open bus, and last-access memory class.
//!
//! # Known unknowns
//!
//! - U-1575 — completeness of part-specific retail PCB attribution (from #859).
//! - U-3000 — exact silicon SA-1 bus-contention stalls, DRAM-refresh masking,
//!   and ROM prefetch penalties.
//! - U-3001 — SA-1 H/V and 18-bit linear timer PPU synchronization, phase, and
//!   halt behavior on silicon.
//! - U-3002 — SA-1 arithmetic unit cycle-by-cycle intermediate states,
//!   negative-dividend division, divide-by-zero, and overflow flag edge cases.
//! - U-3003 — `CCNT`/`SCNT` write-zero semantics, NMI edge re-arming,
//!   emulation-mode vector overrides, and `CCNT.5` reset scope.
//! - U-3004 — `DPRIO` CPU/DMA interleaving, `DTC = 0` count, DMA write
//!   protection, and CC1/CC2 silicon pipeline timing.
//! - U-3005 — BW-RAM `BWPA = 0` / bitmap write protection, `$50–$5F` mirror,
//!   and unmapped I-RAM upper-half readback.
//! - U-3006 — VBD `$2258 = $80` shift count, VBR bus reach, and reload cycle
//!   penalties.
//! - U-3007 — cold power-on RAM/register state, unmapped `$2200–$23FF` hole
//!   readback, and PAL `Region` pin effects.
//! - U-3008 — SA-1 PCB revision survey and MAME `snes.xml` misclassification
//!   reconciliation.
//!
//! # References
//!
//! 1. `TopEmu`, [M-SNES epic #651](https://github.com/Tower-of-Power/topemu/issues/651)
//!    (decisions D1–D12 and architecture rules),
//!    [S-SNES-CART #859](https://github.com/Tower-of-Power/topemu/issues/859)
//!    (`crates/top-cart/src/snes/mod.rs`, `crates/top-core/src/snes/cart.rs`),
//!    and [S-SNES-SA1 #904](https://github.com/Tower-of-Power/topemu/issues/904).
//! 2. `SourMesen`, Mesen2 `20ba206cef5ba207c21203176d02cb9f43dda9fb`,
//!    <https://github.com/SourMesen/Mesen2/tree/20ba206cef5ba207c21203176d02cb9f43dda9fb>.
//!    Under `Core/SNES/Coprocessors/SA1/`:
//!    `Sa1.h:15–103`, `Sa1Types.h:5–110`, `Sa1.cpp:21–1024`,
//!    `Sa1Cpu.h:10–353`, `Sa1Cpu.cpp:25–176`,
//!    `CpuBwRamHandler.h:12–63`, `Sa1BwRamHandler.h:11–123`,
//!    `Sa1IRamHandler.h:7–65`, `Sa1VectorHandler.h:7–62`.
//!    Bus/clock hooks: `Core/SNES/SnesMemoryManager.cpp:198–215,250–340,451–454`,
//!    `Core/SNES/RegisterHandlerB.cpp:39–41,78–80`,
//!    `Core/SNES/BaseCartridge.h:144–149`,
//!    `Core/SNES/SnesCpu.Instructions.h:214–245,413–518`.
//! 3. ares contributors, ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`,
//!    <https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558>.
//!    Under `ares/sfc/coprocessor/sa1/`:
//!    `sa1.hpp:1–302`, `sa1.cpp:1–312`, `io.cpp:1–488`, `memory.cpp:1–165`,
//!    `rom.cpp:1–69`, `bwram.cpp:1–130`, `iram.cpp:1–36`, `dma.cpp:1–128`.
//!    Cartridge/board wiring: `ares/sfc/cartridge/load.cpp:225–258`,
//!    `ares/sfc/cartridge/save.cpp:44–53`,
//!    `mia/Database/Super Famicom Boards.bml:78–105,353–395,651–665`,
//!    `mia/medium/super-famicom.cpp:419–425,557,599`.
//! 4. Near, bsnes v115 `8e80d2f8a43e34a82931e25143b279e5fbcfaedc`,
//!    <https://github.com/bsnes-emu/bsnes/tree/v115>.
//!    Under `bsnes/sfc/coprocessor/sa1/`:
//!    `sa1.hpp:1–287`, `sa1.cpp:1–314`, `io.cpp:1–522`, `memory.cpp:1–139`,
//!    `rom.cpp:1–71`, `bwram.cpp:1–121`, `iram.cpp:1–36`, `dma.cpp:1–128`.
//! 5. MAME contributors, MAME `mame0289` (0.289),
//!    <https://github.com/mamedev/mame/tree/mame0289>.
//!    `src/devices/bus/snes/sa1.h:1–188`, `src/devices/bus/snes/sa1.cpp:1–1374`,
//!    `hash/snes.xml` (`lorom_sa1` parent entries, `pga`, `pslotmp`).
//! 6. Nintendo, *Super NES Development Manual*, Book II (SA-1 Super
//!    Accelerator chip architecture, register descriptions `$2200–$230E`,
//!    arithmetic timings, DMA/character conversion, and memory maps).
//! 7. Martin Korth (nocash), [Fullsnes — SNES Cart SA-1](https://problemkaputt.de/fullsnes.htm);
//!    `SNESdev` Wiki, [SA-1 Pinout and Hardware Notes](https://snes.nesdev.org/);
//!    `SNESlab`, SA-1 register notes (`$2200–$230E`).
//! 8. Snes Central, [PCB Listing (`SHVC-1L*`)](https://snescentral.com/pcblisting.php)
//!    and SA-1 cartridge board photographs.
//! 9. Snes9x (black-box reference only per D1; compatibility tweaks such as
//!    idle-loop shutdown skips are excluded from the contract).
//! 10. `TopEmu` architecture documents:
//!     `docs/adr/0002-timebase-and-scheduling.md`,
//!     `docs/adr/0003-state-model.md`,
//!     `docs/adr/0008-effect-lookahead.md`,
//!     `docs/adr/0013-debugger-stop-and-replay.md`.
//!
//! Stage 1 author: `gemini-4-neon`. Source-only inspection of pinned Mesen2,
//! ares, bsnes v115, and MAME 0.289 under stock accuracy assumptions and
//! deterministic zero-filled RAM, with no runtime traces collected. snes9x was
//! treated strictly as a black-box secondary note and excluded from the
//! contract. No vendor source, ROM, BIOS, or firmware bytes were opened.
//! **Clean-room provenance**: Stage 1 author (`gemini-4-neon`) may NOT
//! implement `#922` (`X1-SNES-SA1: SA-1 implementation`).
//!
//! ## Fixture list
//!
//! Project-authored test programs that `#922` must ship, each with its
//! expected observable result:
//!
//! 1. **Boot, reset release, and Super MMC banking** (consensus \[2]\[3]\[4]\[5],
//!    notes 1, 10):
//!    Construct a 4 MiB (or 8 MiB) ROM with distinct bank-ID signatures at
//!    offset `$0000` and `$8000` of every 1 MiB bank. Confirm that after
//!    cold reset the SA-1 remains halted (`CCNT = $20`) and executes zero
//!    instructions until S-CPU programs `CRV` (`$2203–$2204`), enables an
//!    I-RAM block in `CIWP`/`SIWP`, and clears `CCNT.5` (`1 -> 0`). Verify
//!    that `CIWP` resets to `$00` on the `1 -> 0` edge and SA-1 enters
//!    emulation mode at `00:CRV`. Write `CXB/DXB/EXB/FXB` with bit 7 clear
//!    and set across banks `0..7` and observe matching bank signatures from
//!    both S-CPU and SA-1 in `$C0–$FF` and `$00–$3F/$80–$BF:$8000–$FFFF`.
//! 2. **BW-RAM linear, banked, bitmap (2bpp/4bpp), and protection** (notes 2,
//!    3; Mesen2 baseline for bitmap protection):
//!    With 32 KiB BW-RAM, write sentinel bytes via S-CPU `$40:0000` and banked
//!    `$00:6000` (`BMAPS`). Switch `BMAP` (`SW46 = 0` and `SW46 = 1`) and
//!    `BBF` (`0` = 4bpp, `1` = 2bpp) on the SA-1; verify that writing pixels
//!    `0..3` to `$60:0000..$60:0003` in 2bpp packs byte `(3<<6)|(2<<4)|(1<<2)|0`
//!    (`$E4`) at linear `$40:0000`, and writing `$A`, `$5` to `$60:0000..$01`
//!    in 4bpp packs `$5A` at `$40:0000` without disturbing neighboring bits.
//!    Verify `BWPA = $02` (1 KiB protected): with `SBWE = $00` and `CBWE =
//!    $00`, writes to `$40:0000..$40:03FF` fail from both CPUs while writes to
//!    `$40:0400` succeed; setting either `SBWE = $80` or `CBWE = $80` alone
//!    permits writes to `$40:0000..$40:03FF` from both CPUs (the *Kirby's
//!    Dream Land 3* rule), including through the bitmap window.
//! 3. **I-RAM protection and zero-BW-RAM battery persistence** (notes 3, 10):
//!    Probe all eight 256-byte I-RAM blocks (`$3000–$37FF` from S-CPU;
//!    `$0000–$07FF` and `$3000–$37FF` from SA-1) with walking-1 patterns in
//!    `SIWP` (`$2229`) and `CIWP` (`$222A`). Verify each CPU can write only
//!    its enabled blocks and reads reflect the shared 2 KiB array. On a
//!    battery-backed zero-BW-RAM profile, write a signature to I-RAM, save
//!    battery, cold-reboot, and confirm the signature persists in I-RAM.
//! 4. **Memory contention and ROM prefetch timing witness** (note 4, Mesen2
//!    baseline):
//!    Run a fixed-length SA-1 loop out of ROM, I-RAM, and BW-RAM while
//!    counting SA-1 iterations over a fixed S-CPU window (measured via S-CPU
//!    WRAM counter). Compare: (a) S-CPU looping solely in WRAM (uncontended
//!    baseline: ROM 1 cyc, I-RAM 1 cyc, BW-RAM 2 cyc); (b) S-CPU reading ROM
//!    continuously (SA-1 ROM loop slows by conflict wait while S-CPU cycle
//!    count is completely unchanged); (c) S-CPU polling I-RAM and BW-RAM
//!    (SA-1 stalls on matching class only). Measure a ROM `JMP`/`RTS` loop and
//!    an even-vs-odd taken `BRA` loop in ROM to confirm the +1 prefetch
//!    penalty on jumps and odd-aligned taken branches.
//! 5. **Normal DMA and completion IRQ** (note 5):
//!    Execute normal SA-1 DMA for all four valid paths (ROM → I-RAM, ROM →
//!    BW-RAM, BW-RAM → I-RAM, I-RAM → BW-RAM) of 256 bytes each, triggering
//!    via `$2236` for I-RAM destinations and `$2237` for BW-RAM destinations.
//!    Verify exact byte contents, final `SDA`/`DDA` advance, `DTC = 0`,
//!    `CFR.5` (`DMA-IRQFL`) assertion, SA-1 IRQ delivery when `CIE.5 = 1`,
//!    clear via `CIC.5`, and bypass of `CIWP`/`BWPA` write protection. Also
//!    execute a `DTC = 0` transfer and verify zero bytes modified and
//!    `CFR.5` set.
//! 6. **Character-conversion DMA Type 1 and Type 2** (note 6):
//!    - *Type 1*: Populate a 2-tile-wide packed bitmap in BW-RAM for each of
//!      2bpp, 4bpp, and 8bpp (`CDMA`: `CB = 2, 1, 0`, `SIZE = 1`). Trigger CC1
//!      via `$2236`, verify `SFR.5` (`CHDMA-IRQFL`) and S-CPU IRQ delivery,
//!      perform an S-CPU DMA read from BW-RAM across 4 tiles, verify exact
//!      SNES planar bitplane bytes both in the S-CPU destination and in the
//!      I-RAM buffer at `DDA`, then write `CDMA.7 = 1` (`CHDEND`) and verify
//!      subsequent S-CPU BW-RAM reads return raw linear BW-RAM again.
//!    - *Type 2*: Enable CC2 (`DCNT = $A0`) for 2bpp, 4bpp, and 8bpp. Write
//!      16 rows alternating `$2240–$2247` and `$2248–$224F`, verify two full
//!      planar tiles written at aligned `DDA` in I-RAM, then clear `DCNT.7`
//!      and re-enable to confirm the row counter resets to `0`.
//! 7. **Arithmetic unit: mul, div, cumulative sum, latency, and overflow**
//!    (note 7, Mesen2 5/6-cycle latency baseline):
//!    Test signed multiply (`-32768 * -32768 = $40000000`, `-7 * 3 = -21`),
//!    signed÷unsigned divide (`+100 / 7 = q 14, r 2`; `-7 / 3 = q -3, r 2`;
//!    division by `0` yielding `MR = 0`), and 40-bit cumulative multiply-
//!    accumulate across positive and negative terms triggering `OF` (`$230B`
//!    bit 7 = 1) and clearing `MR` on `$2250` write with bit 1 = 1. Verify
//!    `MA` preserved / `MB` cleared after mul & MAC, both `MA` & `MB` cleared
//!    after div, and that reading `$2306` before 5 cycles (mul/div) or 6
//!    cycles (MAC) returns the previous `MR` while reading at/after the
//!    deadline returns the committed result.
//! 8. **Variable-length bit decoder (fixed and auto-increment)** (note 8):
//!    Point `VDA` (`$2259–$225B`) at a known multi-byte ROM bit pattern.
//!    Verify `$225B` resets `vbit = 0`. Extract mixed widths (1, 3, 5, 7, 16
//!    bits) in fixed mode (`$2258` bit 7 = 0) and auto-increment mode (`$2258`
//!    bit 7 = 1, advancing on `$230D` reads while `$230C` reads do not
//!    advance), confirming exact bit windows across byte and 16-bit
//!    boundaries. Include explicit witness for `$2258 = $00` (fixed 16-bit)
//!    and `$2258 = $80` (documenting baseline policy per U-3006).
//! 9. **Inter-CPU interrupts, vector overrides, and H/V & linear timers**
//!    (note 9):
//!    Verify S-CPU → SA-1 IRQ (`CCNT.7`, `CIE.7`, `CFR.7`, `CIC.7`, `CIV`),
//!    NMI (`CCNT.4`, `CIE.4`, `CFR.4`, `CIC.4`, `CNV`), and 4-bit `SMEG`;
//!    SA-1 → S-CPU IRQ (`SCNT.7`, `SIE.7`, `SFR.7`, `SIC.7`), 4-bit `CMEG`,
//!    and `SNV`/`SIV` overrides at `$00:FFEA–$00:FFEB` and `$00:FFEE–$00:FFEF`
//!    toggled by `SCNT.4`/`SCNT.6`; plus `$230E` returning S-CPU open bus.
//!    Exercise SA-1 H-only, V-only, H+V, and 18-bit linear timers (`TMC`,
//!    `CTR`, `HCNT`, `VCNT`), verify atomic `HCR`/`VCR` latching on `$2302`
//!    read, `CFR.6` firing at the exact dot target, and `CIC.6` clearing.
//! 10. **Irregular savestate cut and Play/Exact equivalence** (note 11,
//!     ADR-0008 / ADR-0013):
//!     Take savestate cuts mid-stream while (a) normal DMA is mid-transfer,
//!     (b) a math operation is 2 cycles into its 5/6-cycle latency, (c) CC1
//!     is active between S-CPU tile reads, and (d) the H/V timer is 3 dots
//!     before IRQ fire. Restore each cut and compare every subsequent I-RAM,
//!     BW-RAM, register, and interrupt timestamp against an uninterrupted run,
//!     confirming bit-for-bit identical state and ordered effect lists.

use top_state::{MemBlock, pod_struct};
use top_w65c816::{Cpu, CycleCompletion, CycleKind, CycleProposal, InterruptLines, Registers};

use crate::snes::{
    cart::{Cartridge, mirror},
    machine::{offset, system_bank},
};

const ADDRESS_MASK: u32 = 0xff_ffff;
const RESULT_MASK: u64 = (1 << 40) - 1;
pub(in crate::snes) const IRAM_LEN: usize = 0x800;

/// One completed SA-1 CPU cycle on the SNES master timeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sa1Cycle {
    pub pins: CycleProposal,
    pub data: u8,
    pub before: Registers,
    pub retired: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::snes) enum Target {
    Rom(usize),
    Iram(usize),
    Bwram(usize),
    Bitmap(usize),
    Register(u16),
    Zero,
    Open,
}

const PRIVATE: u8 = 0;
const ROM: u8 = 1;
const IRAM: u8 = 2;
const BWRAM: u8 = 3;

impl Target {
    fn class(self) -> u8 {
        match self {
            Self::Rom(_) => ROM,
            Self::Iram(_) | Self::Zero => IRAM,
            Self::Bwram(_) | Self::Bitmap(_) => BWRAM,
            Self::Register(_) | Self::Open => PRIVATE,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::snes) struct HostMap {
    pub bank: [u8; 4],
    pub bw_bank: u8,
    pub cc1: bool,
    pub vector_switch: u8,
}

impl HostMap {
    pub(in crate::snes) fn target(self, address: u32) -> Target {
        decode(address, self.bank, self.bw_bank, false)
    }

    pub(in crate::snes) fn vector_register(self, address: u32) -> Option<u16> {
        match address {
            0xffea..=0xffeb if self.vector_switch & 0x10 != 0 => {
                Some(offset(address) - 0xffea + 0x220c)
            }
            0xffee..=0xffef if self.vector_switch & 0x40 != 0 => {
                Some(offset(address) - 0xffee + 0x220e)
            }
            _ => None,
        }
    }
}

#[inline]
fn decode(address: u32, banks: [u8; 4], bw_bank: u8, sa1: bool) -> Target {
    let bank = usize::from(address.to_le_bytes()[2]);
    let addr = usize::from(offset(address));
    // Note: BSC-1L3B-01 / BSC-1L5B-01 bit-22 BS-X memory-pack routing (spec §1)
    // is intentionally deferred until SA-1 + BS-X multi-media composition and
    // savestate schema support are added.
    if bank >= 0xc0 {
        return Target::Rom(
            usize::from(banks[(bank - 0xc0) >> 4] & 7) * 0x10_0000 + (bank & 15) * 0x1_0000 + addr,
        );
    }
    if system_bank(address) {
        return match addr {
            0x8000..=0xffff => {
                let slot = (bank >> 5 & 1) | (bank >> 6 & 2);
                let mb = if banks[slot] & 0x80 == 0 {
                    slot
                } else {
                    usize::from(banks[slot] & 7)
                };
                Target::Rom(mb * 0x10_0000 + (bank & 31) * 0x8000 + (addr & 0x7fff))
            }
            0..=0x7ff if sa1 => Target::Iram(addr),
            0x3000..=0x37ff => Target::Iram(addr & 0x7ff),
            0x800..=0xfff | 0x3800..=0x3fff if sa1 => Target::Zero,
            0x2200..=0x23ff => Target::Register(offset(address)),
            0x6000..=0x7fff if sa1 && bw_bank & 0x80 != 0 => {
                Target::Bitmap(usize::from(bw_bank & 0x7f) * 0x2000 + (addr & 0x1fff))
            }
            0x6000..=0x7fff => Target::Bwram(usize::from(bw_bank & 31) * 0x2000 + (addr & 0x1fff)),
            _ => Target::Open,
        };
    }
    match bank {
        0x40..=0x4f => Target::Bwram((bank & 3) * 0x1_0000 + addr),
        0x50..=0x5f if sa1 => Target::Bwram((bank & 3) * 0x1_0000 + addr),
        0x60..=0x6f if sa1 => Target::Bitmap((bank & 15) * 0x1_0000 + addr),
        _ => Target::Open,
    }
}

#[derive(Clone, Copy, Default)]
struct Pending {
    pins: CycleProposal,
    clocks: u8,
}

pod_struct!(Pending {
    1 => pins: CycleProposal, 2 => clocks: u8,
});

#[derive(Clone, Copy, Default)]
struct Math {
    remaining: u8,
    mode: u8,
    a: u16,
    b: u16,
}

pod_struct!(Math {
    1 => remaining: u8, 2 => mode: u8, 3 => a: u16, 4 => b: u16,
});

#[derive(Clone, Copy)]
#[allow(clippy::struct_excessive_bools)] // Independent bus, DMA, CPU and math latches.
pub(in crate::snes) struct Sa1Scalars {
    cpu: Cpu,
    pending: Option<Pending>,
    // Write registers from CCNT (2200) through VDAB (225B).
    regs: [u8; 92],
    host_flags: u8,
    flags: u8,
    mdr: u8,
    host_bus: u8,
    host_fast: bool,
    opcode: u8,
    branch_taken: bool,
    instruction_active: bool,
    prefetch: u8,
    dma_clocks: u8,
    dma_active: bool,
    cc1: bool,
    cc2_row: u8,
    math: Math,
    result: u64,
    overflow: bool,
    vbit: u8,
    h: u16,
    v: u16,
    latched_h: u16,
    latched_v: u16,
}

pod_struct!(Sa1Scalars {
    1 => cpu: Cpu, 2 => pending: Option<Pending>, 3 => regs: [u8; 92],
    4 => host_flags: u8, 5 => flags: u8, 6 => mdr: u8, 7 => host_bus: u8,
    8 => host_fast: bool, 9 => opcode: u8, 10 => branch_taken: bool,
    11 => prefetch: u8, 12 => dma_clocks: u8, 13 => dma_active: bool,
    14 => cc1: bool, 15 => cc2_row: u8, 16 => math: Math, 17 => result: u64,
    18 => overflow: bool, 19 => vbit: u8, 20 => h: u16, 21 => v: u16,
    22 => latched_h: u16, 23 => latched_v: u16, 24 => instruction_active: bool,
});

impl Default for Sa1Scalars {
    fn default() -> Self {
        let mut regs = [0; 92];
        regs[0] = 0x20;
        regs[0x20..=0x23].copy_from_slice(&[0, 1, 2, 3]);
        regs[0x28] = 15;
        Self {
            cpu: Cpu::new(),
            pending: None,
            regs,
            host_flags: 0,
            flags: 0,
            mdr: 0,
            host_bus: PRIVATE,
            host_fast: false,
            opcode: 0,
            branch_taken: false,
            instruction_active: false,
            prefetch: 0,
            dma_clocks: 0,
            dma_active: false,
            cc1: false,
            cc2_row: 0,
            math: Math::default(),
            result: 0,
            overflow: false,
            vbit: 0,
            h: 0,
            v: 0,
            latched_h: 0,
            latched_v: 0,
        }
    }
}

impl Sa1Scalars {
    pub(in crate::snes) fn valid(&self) -> bool {
        self.cpu
            .valid_continuation(self.pending.map(|cycle| cycle.pins))
            && self
                .pending
                .is_none_or(|cycle| (1..=4).contains(&cycle.clocks))
            && self.host_bus <= BWRAM
            && self.prefetch <= 2
            && self.dma_clocks <= 4
            && (!self.dma_active || (self.dma_valid() && self.word(0x2238) != 0))
            && self.cc2_row < 16
            && self.math.mode <= 3
            && self.math.remaining <= 6
            && self.result <= RESULT_MASK
            && self.vbit < 8
            && [self.h, self.v, self.latched_h, self.latched_v]
                .into_iter()
                .all(|count| count < 512)
    }

    fn reg(&self, reg: u16) -> u8 {
        self.regs[usize::from(reg - 0x2200)]
    }

    fn set(&mut self, reg: u16, value: u8) {
        self.regs[usize::from(reg - 0x2200)] = value;
    }

    fn word(&self, reg: u16) -> u16 {
        u16::from_le_bytes([self.reg(reg), self.reg(reg + 1)])
    }

    fn addr(&self, reg: u16) -> u32 {
        u32::from_le_bytes([self.reg(reg), self.reg(reg + 1), self.reg(reg + 2), 0])
    }

    fn set_addr(&mut self, reg: u16, address: u32) {
        let [lo, hi, bank, _] = address.to_le_bytes();
        self.set(reg, lo);
        self.set(reg + 1, hi);
        self.set(reg + 2, bank);
    }

    fn banks(&self) -> [u8; 4] {
        [
            self.reg(0x2220),
            self.reg(0x2221),
            self.reg(0x2222),
            self.reg(0x2223),
        ]
    }

    #[inline]
    pub(in crate::snes) fn host_map(&self) -> HostMap {
        HostMap {
            bank: self.banks(),
            bw_bank: self.reg(0x2224),
            cc1: self.cc1,
            vector_switch: self.reg(0x2209),
        }
    }

    #[inline]
    pub(in crate::snes) fn host_access(&mut self, address: u32, fast: bool) {
        self.host_bus = self.host_map().target(address).class();
        self.host_fast = fast;
    }

    pub(in crate::snes) fn host_irq(&self) -> bool {
        self.host_flags & self.reg(0x2201) & 0xa0 != 0
    }

    pub(in crate::snes) fn registers(&self) -> Registers {
        self.cpu.registers()
    }

    pub(in crate::snes) fn pending_pc(&self) -> Option<u32> {
        let cycle = self.pending?;
        (!self.paused()
            && !self.dma_active
            && self.prefetch == 0
            && cycle.clocks == 1
            && cycle.pins.kind == CycleKind::ValidProgramFetch)
            .then_some(cycle.pins.addr)
    }

    fn paused(&self) -> bool {
        self.reg(0x2200) & 0x60 != 0
    }

    fn lines(&self) -> InterruptLines {
        let pending = self.flags & self.reg(0x220a);
        InterruptLines {
            irq: pending & 0xe0 != 0,
            nmi: pending & 0x10 != 0 && !self.cpu.in_interrupt(),
            ..InterruptLines::default()
        }
    }

    #[inline]
    pub(in crate::snes) fn host_peek(
        &self,
        cart: &Cartridge,
        iram: &MemBlock,
        address: u32,
        open: u8,
    ) -> Option<u8> {
        let map = self.host_map();
        if let Some(reg) = map.vector_register(address) {
            return Some(self.reg(reg));
        }
        let target = map.target(address);
        if matches!(target, Target::Open) {
            return None;
        }
        if self.cc1 && !cart.sram.is_empty() {
            if let Target::Bwram(raw) = target {
                return Some(self.cc1_byte(cart, iram, raw));
            }
        }
        Some(match target {
            Target::Register(0x2300) => self.host_flags | (self.reg(0x2209) & 0x5f),
            _ => self.read_memory(cart, iram, address, target, open),
        })
    }

    #[inline]
    pub(in crate::snes) fn host_read_plain_rom(
        &self,
        cart: &Cartridge,
        address: u32,
    ) -> Option<u8> {
        if matches!(address, 0xffea..=0xffeb | 0xffee..=0xffef) || !cart.cheats_empty() {
            return None;
        }
        let map = self.host_map();
        if map.vector_register(address).is_some() {
            return None;
        }
        match map.target(address) {
            Target::Rom(raw) => {
                let len = cart.rom.len();
                if len == 0 {
                    return None;
                }
                let idx = if len.is_power_of_two() {
                    raw & (len - 1)
                } else {
                    mirror(raw, len)
                };
                cart.rom.get(idx).copied()
            }
            _ => None,
        }
    }

    #[inline]
    pub(in crate::snes) fn host_read(
        &mut self,
        cart: &Cartridge,
        iram: &mut MemBlock,
        address: u32,
        open: u8,
    ) -> Option<u8> {
        let target = self.host_map().target(address);
        if let (Target::Bwram(raw), true) = (target, self.cc1 && !cart.sram.is_empty()) {
            let bpp = self.bpp();
            let index = raw & (8 * bpp - 1);
            let dst = self.iram_destination();
            if index == 0 {
                for (i, byte) in self
                    .cc1_tile(cart, raw)
                    .into_iter()
                    .take(8 * bpp)
                    .enumerate()
                {
                    let _ = iram.write((dst + i) & 0x7ff, &[byte]);
                }
            }
            return Some(iram.bytes()[(dst + index) & 0x7ff]);
        }
        self.host_peek(cart, iram, address, open)
    }

    pub(in crate::snes) fn host_write(
        &mut self,
        cart: &mut Cartridge,
        iram: &mut MemBlock,
        address: u32,
        value: u8,
    ) -> bool {
        let target = self.host_map().target(address);
        match target {
            Target::Register(reg) => self.write_reg(iram, reg, value, false),
            Target::Open => return false,
            _ => self.write_memory(cart, iram, target, value, false),
        }
        true
    }

    pub(in crate::snes) fn peek(&self, cart: &Cartridge, iram: &MemBlock, address: u32) -> u8 {
        let target = self.target(address);
        match target {
            Target::Register(reg) => self.peek_reg(cart, iram, reg),
            _ => self.read_memory(cart, iram, address, target, self.mdr),
        }
    }

    #[inline]
    fn target(&self, address: u32) -> Target {
        decode(address, self.banks(), self.reg(0x2225), true)
    }

    fn bitmap(&self, pixel: usize) -> (usize, u8, u8) {
        if self.reg(0x223f) & 0x80 != 0 {
            (
                pixel >> 2,
                3,
                u8::try_from(pixel & 3).unwrap_or_default() * 2,
            )
        } else {
            (
                pixel >> 1,
                15,
                u8::try_from(pixel & 1).unwrap_or_default() * 4,
            )
        }
    }

    #[inline]
    fn read_memory(
        &self,
        cart: &Cartridge,
        iram: &MemBlock,
        addr: u32,
        target: Target,
        open: u8,
    ) -> u8 {
        match target {
            Target::Rom(raw) => cart
                .read_rom(addr, mirror(raw, cart.rom.len()))
                .unwrap_or(open),
            Target::Iram(raw) => iram.bytes()[raw],
            Target::Bwram(raw) => read_bwram(cart, raw, open),
            Target::Bitmap(pixel) => {
                let (raw, mask, shift) = self.bitmap(pixel);
                if cart.sram.is_empty() {
                    open
                } else {
                    (read_bwram(cart, raw, open) >> shift) & mask
                }
            }
            Target::Zero => 0,
            Target::Open | Target::Register(_) => open,
        }
    }

    #[inline]
    fn write_memory(
        &self,
        cart: &mut Cartridge,
        iram: &mut MemBlock,
        target: Target,
        value: u8,
        sa1: bool,
    ) {
        match target {
            Target::Iram(raw) => {
                let wp = self.reg(if sa1 { 0x222a } else { 0x2229 });
                if wp & (1 << (raw >> 8)) != 0 {
                    let _ = iram.write(raw, &[value]);
                }
            }
            Target::Bwram(raw) => self.write_bwram(cart, raw, 0xff, 0, value),
            Target::Bitmap(pixel) => {
                let (raw, mask, shift) = self.bitmap(pixel);
                self.write_bwram(cart, raw, mask, shift, value);
            }
            Target::Register(_) | Target::Rom(_) | Target::Open | Target::Zero => {}
        }
    }

    fn write_bwram(&self, cart: &mut Cartridge, raw: usize, mask: u8, shift: u8, value: u8) {
        if cart.sram.is_empty() {
            return;
        }
        let index = raw & (cart.sram.len() - 1);
        let protected = 256 << (self.reg(0x2228) & 15).min(10);
        if index >= protected || (self.reg(0x2226) | self.reg(0x2227)) & 0x80 != 0 {
            let preserve = cart.sram.bytes()[index] & !(mask << shift);
            let _ = cart
                .sram
                .write(index, &[preserve | ((value & mask) << shift)]);
        }
    }

    fn write_reg(&mut self, iram: &mut MemBlock, reg: u16, value: u8, sa1: bool) {
        let old = match (sa1, reg) {
            (false, 0x2200..=0x2208 | 0x2220..=0x2224 | 0x2226 | 0x2228..=0x2229)
            | (
                true,
                0x2209..=0x2215
                | 0x2225
                | 0x2227
                | 0x222a
                | 0x2230
                | 0x2238..=0x2239
                | 0x223f..=0x2254
                | 0x2258..=0x225b,
            )
            | (_, 0x2231..=0x2237) => self.reg(reg),
            _ => return,
        };
        self.set(reg, value);
        match reg {
            0x2200 => {
                self.flags = (self.flags & !0x90) | (value & 0x90);
                if old & 0x20 != 0 && value & 0x20 == 0 {
                    self.set(0x222a, 0);
                    self.cpu = Cpu::from_registers(Registers {
                        pc: self.word(0x2203),
                        ..Cpu::new().registers()
                    });
                    self.pending = None;
                    self.instruction_active = false;
                    self.prefetch = 0;
                }
            }
            0x2202 => self.host_flags &= !(value & 0xa0),
            0x2209 => self.host_flags = (self.host_flags & !0x80) | (value & 0x80),
            0x220b => self.flags &= !(value & 0xf0),
            0x2211 => {
                self.h = 0;
                self.v = 0;
            }
            0x2230 if value & 0x80 == 0 => self.cc2_row = 0,
            0x2231 if value & 0x80 != 0 => self.cc1 = false,
            0x2236..=0x2237 => self.dma_trigger(reg),
            0x2247 | 0x224f if self.reg(0x2230) & 0xb0 == 0xa0 => self.cc2(iram),
            0x2250 if value & 2 != 0 => self.result = 0,
            0x2254 => {
                let mode = self.reg(0x2250) & 3;
                self.math = Math {
                    remaining: if mode & 2 == 0 { 5 } else { 6 },
                    mode,
                    a: self.word(0x2251),
                    b: self.word(0x2253),
                };
            }
            0x2258 if value & 0x80 == 0 => self.advance_bits(),
            0x225b => self.vbit = 0,
            _ => {}
        }
    }

    fn peek_reg(&self, cart: &Cartridge, iram: &MemBlock, reg: u16) -> u8 {
        match reg {
            0x2301 => self.flags | (self.reg(0x2200) & 15),
            0x2302 => self.h.to_le_bytes()[0],
            0x2303 => self.latched_h.to_le_bytes()[1],
            0x2304..=0x2305 => self.latched_v.to_le_bytes()[usize::from(reg - 0x2304)],
            0x2306..=0x230a => self.result.to_le_bytes()[usize::from(reg - 0x2306)],
            0x230b => u8::from(self.overflow) << 7,
            0x230c..=0x230d => {
                let addr = self.addr(0x2259);
                let byte = |step| {
                    let at = (addr + step) & ADDRESS_MASK;
                    match self.target(at) {
                        Target::Register(0x230c | 0x230d) => self.mdr,
                        Target::Register(register) => self.peek_reg(cart, iram, register),
                        target => self.read_memory(cart, iram, at, target, self.mdr),
                    }
                };
                let window = u32::from_le_bytes([byte(0u32), byte(1), byte(2), 0]) >> self.vbit;
                window.to_le_bytes()[usize::from(reg - 0x230c)]
            }
            _ => self.mdr,
        }
    }

    fn advance_bits(&mut self) {
        let control = self.reg(0x2258);
        let shift = if control == 0 { 16 } else { control & 15 };
        let next = shift + self.vbit;
        self.set_addr(0x2259, self.addr(0x2259) + u32::from(next / 8));
        self.vbit = next & 7;
    }

    fn tick_timer(&mut self, pal: bool) {
        let mode = self.reg(0x2210);
        let (width, height) = if mode & 0x80 == 0 {
            (341, if pal { 312 } else { 262 })
        } else {
            (512, 512)
        };
        self.h += 1;
        if self.h >= width {
            self.h = 0;
            self.v += 1;
            if self.v >= height {
                self.v = 0;
            }
        }
        let h_match = self.h == (self.word(0x2212) & 511);
        let v_match = self.v == (self.word(0x2214) & 511);
        if match mode & 3 {
            1 => h_match,
            2 => v_match && self.h == 0,
            3 => h_match && v_match,
            _ => false,
        } {
            self.flags |= 0x40;
        }
    }

    fn tick_math(&mut self) {
        let math = &mut self.math;
        if math.remaining == 0 {
            return;
        }
        math.remaining -= 1;
        if math.remaining != 0 {
            return;
        }
        let a = i32::from(i16::from_le_bytes(math.a.to_le_bytes()));
        let b = i32::from(i16::from_le_bytes(math.b.to_le_bytes()));
        let product = a * b;
        match math.mode {
            0 => self.result = u64::from(u32::from_le_bytes(product.to_le_bytes())),
            1 => {
                let divisor = i32::from(math.b);
                self.result = if divisor == 0 {
                    0
                } else {
                    let remainder = a % divisor + if a < 0 { divisor } else { 0 };
                    let [q0, q1, ..] = ((a - remainder) / divisor).to_le_bytes();
                    let [r0, r1, ..] = remainder.to_le_bytes();
                    u64::from(u32::from_le_bytes([q0, q1, r0, r1]))
                };
                self.set(0x2251, 0);
                self.set(0x2252, 0);
            }
            _ => {
                let sum = self
                    .result
                    .wrapping_add(u64::from_le_bytes(i64::from(product).to_le_bytes()));
                self.overflow = sum & (1 << 40) != 0;
                self.result = sum & RESULT_MASK;
            }
        }
        self.set(0x2253, 0);
        self.set(0x2254, 0);
    }

    fn dma_valid(&self) -> bool {
        matches!(self.reg(0x2230) & 7, 0 | 1 | 4 | 6)
    }

    fn dma_trigger(&mut self, reg: u16) {
        let control = self.reg(0x2230);
        if reg == 0x2236 && control & 0x30 == 0x30 {
            self.cc1 = true;
            self.host_flags |= 0x20;
        }
        let destination_register = 0x2236 + u16::from((control >> 2) & 1);
        if reg == destination_register && control & 0xa0 == 0x80 && self.dma_valid() {
            self.dma_active = self.word(0x2238) != 0;
            self.dma_clocks = 0;
            if !self.dma_active {
                self.flags |= 0x20;
            }
        }
    }

    fn tick_dma(&mut self, cart: &mut Cartridge, iram: &mut MemBlock) {
        let path = self.reg(0x2230) & 7;
        if !self.dma_valid() {
            self.dma_active = false;
            self.dma_clocks = 0;
            return;
        }
        if self.dma_clocks == 0 {
            self.dma_clocks = match (path, self.host_bus) {
                (0 | 1 | 6, IRAM) => 3,
                (0, ROM) | (1 | 6 | 4, PRIVATE | ROM) | (4, IRAM) => 2,
                (1 | 6 | 4, BWRAM) => 4,
                _ => 1,
            };
        }
        self.dma_clocks -= 1;
        if self.dma_clocks != 0 {
            return;
        }
        let source = self.addr(0x2232);
        let dst = self.addr(0x2235);
        let raw = addr_index(source);
        let value = match path & 3 {
            0 => self.read_memory(cart, iram, source, self.target(source), self.mdr),
            1 => read_bwram(cart, raw, self.mdr),
            _ => iram.bytes()[raw & 0x7ff],
        };
        if path & 4 == 0 {
            let _ = iram.write(addr_index(dst) & 0x7ff, &[value]);
        } else if !cart.sram.is_empty() {
            let index = addr_index(dst) & (cart.sram.len() - 1);
            let _ = cart.sram.write(index, &[value]);
        }
        self.set_addr(0x2232, source + 1);
        self.set_addr(0x2235, dst + 1);
        let count = self.word(0x2238).wrapping_sub(1);
        let [lo, hi] = count.to_le_bytes();
        self.set(0x2238, lo);
        self.set(0x2239, hi);
        if count == 0 {
            self.dma_active = false;
            self.flags |= 0x20;
        }
    }

    fn bpp(&self) -> usize {
        8 >> (self.reg(0x2231) & 3).min(2)
    }

    fn iram_destination(&self) -> usize {
        usize::from(self.word(0x2235) & 0x7ff)
    }

    fn cc1_byte(&self, cart: &Cartridge, iram: &MemBlock, raw: usize) -> u8 {
        let index = raw & (8 * self.bpp() - 1);
        if index == 0 {
            self.cc1_tile(cart, raw)[0]
        } else {
            iram.bytes()[(self.iram_destination() + index) & 0x7ff]
        }
    }

    fn cc1_tile(&self, cart: &Cartridge, raw: usize) -> [u8; 64] {
        let bpp = self.bpp();
        let width = 1 << (self.reg(0x2231) >> 2 & 7).min(5);
        let source = addr_index(self.addr(0x2232));
        let tile = (raw.wrapping_sub(source) & (cart.sram.len() - 1)) / (8 * bpp);
        let stride = width * bpp;
        let base = source + (tile / width) * 8 * stride + (tile % width) * bpp;
        let mut planar = [0; 64];
        for y in 0..8 {
            let pixel = |x: usize| {
                let bit = x * bpp;
                let byte = read_bwram(cart, base + y * stride + bit / 8, 0);
                (byte >> (bit & 7)) & (u8::MAX >> (8 - bpp))
            };
            for p in 0..bpp {
                planar[y * 2 + plane_offset(p)] = plane(pixel, p);
            }
        }
        planar
    }

    fn cc2(&mut self, iram: &mut MemBlock) {
        let bpp = self.bpp();
        let row = usize::from(self.cc2_row);
        let src = 0x40 + (row & 1) * 8;
        let dst = (self.iram_destination() & !(16 * bpp - 1)) + (row & 8) * bpp + (row & 7) * 2;
        for p in 0..bpp {
            let byte = plane(|x| self.regs[src + x], p);
            let _ = iram.write(dst + plane_offset(p), &[byte]);
        }
        self.cc2_row = (self.cc2_row + 1) & 15;
    }

    pub(in crate::snes) fn tick(
        &mut self,
        cart: &mut Cartridge,
        iram: &mut MemBlock,
        master: u64,
        pal: bool,
    ) -> Option<Sa1Cycle> {
        self.tick_math();
        if master & 3 == 3 {
            self.tick_timer(pal);
        }
        if self.paused() {
            return None;
        }
        if self.dma_active {
            self.tick_dma(cart, iram);
            return None;
        }
        if self.prefetch != 0 {
            self.prefetch -= 1;
            if self.prefetch != 0 {
                return None;
            }
        }
        let mut cycle = None;
        if let Some(mut pending) = self.pending.take() {
            pending.clocks -= 1;
            if pending.clocks != 0 {
                self.pending = Some(pending);
                return None;
            }
            cycle = Some(self.complete(cart, iram, pending.pins));
        }
        if self.prefetch == 0 && !self.dma_active {
            let lines = self.lines();
            if let Some(pins) = self.cpu.propose_cycle(lines) {
                let clocks = self.cycle_clocks(pins);
                self.pending = Some(Pending { pins, clocks });
            }
        }
        cycle
    }

    fn cycle_clocks(&self, pins: CycleProposal) -> u8 {
        if !(pins.valid_address() || pins.is_write()) {
            return 1;
        }
        #[allow(clippy::match_same_arms)]
        match (self.target(pins.addr).class(), self.host_bus) {
            (ROM, ROM) => 2,
            (IRAM, IRAM) => 2 + u8::from(self.host_fast),
            (BWRAM, BWRAM) => 4,
            (BWRAM, _) => 2,
            _ => 1,
        }
    }

    fn complete(
        &mut self,
        cart: &mut Cartridge,
        iram: &mut MemBlock,
        pins: CycleProposal,
    ) -> Sa1Cycle {
        let target = self.target(pins.addr);
        let before = self.cpu.registers();
        let data = if pins.is_write() {
            match target {
                Target::Register(reg) => self.write_reg(iram, reg, pins.data, true),
                _ => self.write_memory(cart, iram, target, pins.data, true),
            }
            pins.data
        } else if pins.valid_address() {
            match (pins.vector_pull(), pins.addr, target) {
                (true, 0xffea..=0xffeb, _) => self.reg(0x2205 + (offset(pins.addr) - 0xffea)),
                (true, 0xffee..=0xffef, _) => self.reg(0x2207 + (offset(pins.addr) - 0xffee)),
                (true, 0xfffc..=0xfffd, _) => self.reg(0x2203 + (offset(pins.addr) - 0xfffc)),
                (_, _, Target::Register(reg)) => self.read_reg(cart, iram, reg),
                _ => self.read_memory(cart, iram, pins.addr, target, self.mdr),
            }
        } else {
            self.mdr
        };
        self.mdr = data;
        if pins.kind == CycleKind::ValidProgramFetch {
            self.opcode = data;
            self.branch_taken = branch_taken(data, before.p);
            self.instruction_active = true;
        }
        let lines = self.lines();
        let _ = self.cpu.complete_cycle(CycleCompletion { data, lines });
        let retired = self.cpu.at_instruction_boundary() && self.instruction_active;
        if retired {
            self.instruction_active = false;
            self.prefetch = self.refill_clocks();
        }
        Sa1Cycle {
            pins,
            data,
            before,
            retired,
        }
    }

    /// Batch odd-master-edge SA-1 advancement over `[start_master, end_master)`
    /// in Play mode without constructing `Sa1Cycle` trace records or copying
    /// full register snapshots per cycle.
    #[inline]
    pub(in crate::snes) fn tick_batch_play(
        &mut self,
        cart: &mut Cartridge,
        iram: &mut MemBlock,
        start_master: u64,
        end_master: u64,
        pal: bool,
    ) {
        let mut edge = if start_master & 1 != 0 {
            start_master
        } else {
            start_master + 1
        };
        if edge >= end_master {
            return;
        }
        let mut timer_mode = self.reg(0x2210);
        while edge < end_master {
            if self.math.remaining != 0 {
                self.tick_math();
            }
            if edge & 3 == 3 {
                if timer_mode & 3 != 0 {
                    self.tick_timer(pal);
                } else {
                    let (width, height) = if timer_mode & 0x80 == 0 {
                        (341, if pal { 312 } else { 262 })
                    } else {
                        (512, 512)
                    };
                    self.h += 1;
                    if self.h >= width {
                        self.h = 0;
                        self.v += 1;
                        if self.v >= height {
                            self.v = 0;
                        }
                    }
                }
            }
            if self.paused() {
                edge += 2;
                continue;
            }
            if self.dma_active {
                self.tick_dma(cart, iram);
                edge += 2;
                continue;
            }
            if self.prefetch != 0 {
                self.prefetch -= 1;
                if self.prefetch != 0 {
                    edge += 2;
                    continue;
                }
            }
            if let Some(mut pending) = self.pending.take() {
                pending.clocks -= 1;
                if pending.clocks != 0 {
                    self.pending = Some(pending);
                    edge += 2;
                    continue;
                }
                self.complete_play(cart, iram, pending.pins);
                timer_mode = self.reg(0x2210);
            }
            if self.prefetch == 0 && !self.dma_active {
                let lines = self.lines();
                if let Some(pins) = self.cpu.propose_cycle(lines) {
                    let clocks = self.cycle_clocks(pins);
                    self.pending = Some(Pending { pins, clocks });
                }
            }
            edge += 2;
        }
    }

    #[inline]
    fn complete_play(&mut self, cart: &mut Cartridge, iram: &mut MemBlock, pins: CycleProposal) {
        let target = self.target(pins.addr);
        let data = if pins.is_write() {
            match target {
                Target::Register(reg) => self.write_reg(iram, reg, pins.data, true),
                _ => self.write_memory(cart, iram, target, pins.data, true),
            }
            pins.data
        } else if pins.valid_address() {
            match (pins.vector_pull(), pins.addr, target) {
                (true, 0xffea..=0xffeb, _) => self.reg(0x2205 + (offset(pins.addr) - 0xffea)),
                (true, 0xffee..=0xffef, _) => self.reg(0x2207 + (offset(pins.addr) - 0xffee)),
                (true, 0xfffc..=0xfffd, _) => self.reg(0x2203 + (offset(pins.addr) - 0xfffc)),
                (_, _, Target::Register(reg)) => self.read_reg(cart, iram, reg),
                _ => self.read_memory(cart, iram, pins.addr, target, self.mdr),
            }
        } else {
            self.mdr
        };
        self.mdr = data;
        if pins.kind == CycleKind::ValidProgramFetch {
            self.opcode = data;
            self.branch_taken = branch_taken(data, self.cpu.registers().p);
            self.instruction_active = true;
        }
        let lines = self.lines();
        let _ = self.cpu.complete_cycle(CycleCompletion { data, lines });
        if self.cpu.at_instruction_boundary() && self.instruction_active {
            self.instruction_active = false;
            self.prefetch = self.refill_clocks();
        }
    }

    #[inline]
    fn refill_clocks(&self) -> u8 {
        let is_jump = matches!(
            self.opcode,
            0x20 | 0x22 | 0x40 | 0x4c | 0x5c | 0x60 | 0x6b | 0x6c | 0x7c | 0xdc | 0xfc
        );
        if !is_jump && !self.branch_taken {
            return 0;
        }
        let pc = self.cpu.instruction_address();
        if self.target(pc).class() != ROM {
            0
        } else if is_jump {
            1 + u8::from(self.host_bus == ROM)
        } else {
            u8::from(pc & 1 != 0)
        }
    }

    fn read_reg(&mut self, cart: &Cartridge, iram: &MemBlock, reg: u16) -> u8 {
        let data = self.peek_reg(cart, iram, reg);
        if reg == 0x2302 {
            self.latched_h = self.h;
            self.latched_v = self.v;
        }
        if reg == 0x230d && self.reg(0x2258) & 0x80 != 0 {
            self.advance_bits();
        }
        data
    }
}

fn addr_index(addr: u32) -> usize {
    let [lo, hi, bank, _] = addr.to_le_bytes();
    usize::from(u16::from_le_bytes([lo, hi])) | (usize::from(bank) << 16)
}

fn read_bwram(cart: &Cartridge, raw: usize, open: u8) -> u8 {
    if cart.sram.is_empty() {
        open
    } else {
        cart.sram.bytes()[raw & (cart.sram.len() - 1)]
    }
}

fn plane(pixels: impl Fn(usize) -> u8, p: usize) -> u8 {
    (0..8).fold(0, |bits, x| bits | (((pixels(x) >> p) & 1) << (7 - x)))
}

fn plane_offset(p: usize) -> usize {
    (p / 2) * 16 + (p & 1)
}

fn branch_taken(opcode: u8, status: u8) -> bool {
    match opcode {
        0x10 => status & 0x80 == 0,
        0x30 => status & 0x80 != 0,
        0x50 => status & 0x40 == 0,
        0x70 => status & 0x40 != 0,
        0x90 => status & 1 == 0,
        0xb0 => status & 1 != 0,
        0xd0 => status & 2 == 0,
        0xf0 => status & 2 != 0,
        0x80 | 0x82 => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
