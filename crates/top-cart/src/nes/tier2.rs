// SPDX-License-Identifier: MPL-2.0
#![deny(clippy::float_arithmetic)]
//! NES / Famicom tier-2 cartridge boards (`S-NES-BOARD2`): Bandai FCG &
//! `X24C01`/`X24C02` EEPROM family, corpus-pinned `Holy Mapperel` v0.02 tier-2
//! boards, and high-share commercial licensed ASIC/discrete boards.
//!
//! # Used in
//!
//! Tier-2 NES / Famicom cartridge board resolution, `loader.rs` geometry and
//! submapper validation, `top-core::nes` closed-enum board execution (`I-NES-BOARD2`,
//! `#848`), durable SRAM and serial EEPROM save persistence (`SaveKey`), and
//! `NESC` savestate serialization across `top-cart::nes`, `top-core::nes`, and
//! `top-session::nes` (`M-NES`, epic `#353`, issue `#805`) \[9]\[11]\[12].
//!
//! # Overview
//!
//! This specification extends the tier-1 board contract in
//! `crates/top-cart/src/nes/mod.rs` (`S-NES-BOARD`, `#513`) \[10] to the next
//! tier of NES / Famicom cartridge hardware. The matrix below lists the boards
//! specified in this header; a board added later in its own file under `tier2/`
//! has its specification in the header of that file.
//! See `oeka.rs` for mapper 96's PPU latch and `event2.rs` for mapper 555's
//! competition timer and MMC3 wiring. See `simple_latches.rs` for 27, 244,
//! 285, 481, 497, 521, 533 and 553, and `rt01.rs` for 328 and
//! `three_d_block.rs` for 355. See `mmc3_variants.rs` for 123,
//! 198, 219, 262, 263 and 512. See `huang.rs` for 14, 91.1, 116 and 292.
//! See `pegasus.rs` for 104, `future_media.rs` for 117 and `education.rs`
//! for 257.2, 514 and 560. See `t9552.rs` for 4.5 and 249, `microwire_93c66.rs`
//! for 164 and 558, `racermate.rs` for 168, `mmc3_extra.rs` for 208 and 513,
//! and `jy_company.rs` for 90, 209 and 211.
//! Every board plugs into the existing closed-enum `NesBoard` seam defined in
//! `ADR-0029` §6.1 without changing CPU/PPU bus signatures: `observe_cpu`,
//! `read_cpu` (`Driven` / `Partial` / `OpenBus`), `write_cpu` (with board
//! bus-conflict `AND` where enabled), `observe_ppu_addr` (including raw
//! `$3000–$3EFF` and address-only `$2006`/`$2007` transitions), `read_ppu` /
//! `write_ppu`, `tick_m2`, level-sensitive `irq_asserted()`, side-effect-free
//! `peek_cpu`/`peek_ppu`, and confirmed-only durable save tracking \[10]\[12].
//!
//! ## Census-driven selection rationale (`TopEmu policy` \[9]\[11])
//!
//! Per the static board census in `docs/compatibility/nes.md:54-69` (`#672`),
//! no retail ROM set is committed or was available to measure empirical
//! percentages locally \[11]. Selection for `S-NES-BOARD2` therefore combines
//! four objective criteria:
//!
//! 1. **Explicit `#805` requirement (Bandai FCG + serial EEPROM):** Mappers
//!    `16` (submappers `4` and `5`, plus legacy submapper `0`), `159`
//!    (`X24C01`), and `153` (`8 KiB` PRG-RAM + outer PRG banking), reusing the
//!    Xicor `X24C01`/`X24C02` I²C protocol already specified in
//!    `crates/top-cart/src/eeprom.rs` \[13].
//! 2. **Corpus-pinned `Holy Mapperel` v0.02 tier-2 coverage:** All four
//!    tier-2 mapper families pinned in `corpus/testroms/nes.sha256` (`118`
//!    `TxSROM`, `180` inverted `UNROM`, `78.3` `Holy Diver`, and `28`
//!    `Action 53`), paired with companion `MMC3` variant `119` (`TQROM`, which
//!    is **not** present in `corpus/testroms/nes.sha256` but shares the
//!    `NES-TQROM` UNIF mapping already declared in
//!    `crates/top-cart/src/nes/loader.rs:693,752`) \[9]\[10].
//! 3. **Public licensed NES / Famicom library share:** The highest-share
//!    commercial third-party ASIC and discrete boards outside Tier 1 — Jaleco
//!    `SS 88006` (`18`) & `JF-05..14` (`87`, `140`), Irem `G-101` (`32`),
//!    `H3001` (`65`), & `IF-12`/`JF-16` (`78`), Taito `TC0190`/`TC0690` (`33`,
//!    `48`) & `X1-005` (`80`, `207`), Tengen `RAMBO-1` (`64`), Sunsoft-1/2/4
//!    (`184`, `93`, `68`), Bandai `74x161/161/32` (`70`, `152`), Konami `VRC1`
//!    (`75`), AVE `NINA-03/06` & HES (`79`, `113`), Namco `3433`/`3443`/`3453`
//!    (`88`, `154`) & `175`/`340` (`210`), Capcom `HVC-UN1ROM` (`94`), and
//!    Camerica `BF9096` Quattro (`232`) \[1]\[2]\[5]\[6].
//! 4. **Reference coverage:** Every selected board is backed by pinned
//!    `Mesen2` (`b9fa69dd`) \[1] and `ares` (`f14ca405`) \[2] models plus
//!    public `NESdev` hardware documentation \[3]\[4]\[5]\[6]\[7], following
//!    the clean-room baseline policy in `docs/process/CLEAN-ROOM.md` \[8].
//!
//! Mapper `148` joined the set later (issue `#2131`): a released game on the
//! Tengen `800008` board was refused at load. Its specification uses public
//! hardware documentation only \[15]\[16].
//!
//! ## Clocking, reset, and power-on contract (`TopEmu policy` \[1]\[10]\[12])
//!
//! - **Clock source:** Synchronous to CPU `M2` (`tick_m2`) for cycle-counted
//!   IRQs (`16`/`153`/`159`, `18`, `64` CPU÷4 mode, `65`, `68` licensing timer)
//!   and to PPU external `A12` edges (`observe_ppu_addr`) for scanline IRQs
//!   (`48`, `64` A12 mode, `118`, `119`). No wall-clock time or host RNG is
//!   ever permitted inside `top-core`.
//! - **Cold power-on:** Follow the versioned deterministic cold-boot policy
//!   from `S-NES-BOARD` (`U-1147`): zero-filled volatile PRG-RAM, CHR-RAM,
//!   and virgin non-volatile SRAM/EEPROM arrays unless a board explicitly
//!   fixes a bank or bit on silicon (noted per board below) \[10].
//! - **`M2`-only soft reset:** Standard 60-pin Famicom and 72-pin NES
//!   cartridge edges carry no `/RESET` pin (only `M2` pauses during reset).
//!   Cartridge bank latches, mirroring bits, and EEPROM/SRAM contents survive
//!   soft console reset unless a board includes explicit `M2`-loss reset
//!   circuitry; no other board specified here resets its latches on
//!   soft reset (`consensus` \[1]\[2]\[10]).
//! - **Exception, Mapper `37` (added later):** the lockout chip's reset line
//!   clears its outer latch, so a console reset clears it (item 21).
//!
//! # Register / port map
//!
//! ## Summary matrix of the mappers specified here
//!
//! ```text
//! Mapper  Board / ASIC          Submappers     CPU register decode      PRG / CHR layout               IRQ / Mirroring / RAM
//! 16      Bandai FCG-1/2 &      0, 4 (FCG1/2), 4: $6000-$7FFF (&$000F)  16K + 16K fix / 8x 1K CHR      16-bit M2 down-cnt / V,H,1A,1B /
//!         LZ93D50 + X24C02      5 (LZ93D50)    5: $8000-$FFFF (&$000F)                                 sub 5: 0 or 256 B X24C02 EEPROM
//! 159     Bandai LZ93D50+24C01  0              $8000-$FFFF (&$000F),    16K + 16K fix / 8x 1K CHR      16-bit M2 latched / V,H,1A,1B /
//!                                              R: $6000-$7FFF bit 4                                    128 B X24C01 EEPROM
//! 153     Bandai LZ93D50+WRAM   0              $8000-$FFFF (&$000F)     16K+16K fix w/ 256K outer /    16-bit M2 latched / V,H,1A,1B /
//!                                                                       8K CHR-RAM                     8K PRG-RAM ($800D.5 enable)
//! 118     Nintendo TxSROM       0              $8000-$FFFF (&$E001)     MMC3 PRG / MMC3 CHR            MMC3 A12 / CHR bit 7 -> CIRAM A10 /
//!                                                                                                      optional 8K PRG-RAM (TKSROM)
//! 119     Nintendo TQROM        0              $8000-$FFFF (&$E001)     MMC3 PRG / MMC3 CHR w/ bit 6   MMC3 A12 / V,H / no PRG-RAM /
//!                                                                       selecting 8K CHR-RAM           64K CHR-ROM + 8K CHR-RAM
//! 180     HVC-UNROM (inverted)  0, 1, 2        $8000-$FFFF (conflicts*) 16K fix(0) + 16K sw / 8K CHR   None / H or V pad / no PRG-RAM
//! 78      Irem/Jaleco 74x161/32 0, 1 (JF-16),  $8000-$FFFF (BC)         16K + 16K fix / 8K CHR         None / sub 1: 1A/1B; sub 3: H/V /
//!                               3 (IF-12)                                                              no PRG-RAM
//! 28      Action 53             0              $5000-$5FFF sel,         32K or 16K+16K multi-outer /   None / 1A,1B,V,H / no PRG-RAM /
//!                                              $8000-$FFFF data         8K CHR-RAM (up to 32K)         8K..32K CHR-RAM
//! 18      Jaleco SS 88006       0              $8000-$FFFF (&$F003)     8K*3 + 8K fix / 8x 1K CHR      4/8/12/16-bit M2 / H,V,1A,1B /
//!                                                                                                      optional 8K PRG-RAM
//! 32      Irem G-101            0, 1 (MajorL)  $8000-$BFFF (&$F000/$7)  8K*2 + 16K fix (swappable) /   None / sub 0: V,H; sub 1: 1A fix /
//!                                                                       8x 1K CHR                      optional 8K PRG-RAM
//! 33      Taito TC0190          0              $8000-$BFFF (&$A003)     8K*2 + 16K fix / 2K*2 + 1K*4   None / $8000.6 V,H / no PRG-RAM
//! 48      Taito TC0690          0, 1           $8000-$FFFF (&$E003)     8K*2 + 16K fix / 2K*2 + 1K*4   Delayed inverted A12 / $E000.6 V,H
//! 64      Tengen RAMBO-1        0              $8000-$FFFF (&$E001)     8K*3 + 8K fix (rot) /          Dual A12 or M2/4 / V,H /
//!                                                                       2K*2+1K*4 or 8x 1K CHR         no PRG-RAM
//! 65      Irem H3001            0              $8000-$C000 exact        8K*3 + 8K fix / 8x 1K CHR      16-bit M2 1-shot / V,H(,1A) /
//!                                                                                                      no PRG-RAM
//! 68      Sunsoft-4             0, 1 (NTB)     $8000-$FFFF (&$F000)     16K + 16K fix (+ext ROM) /     None (NTB timer) / V,H,1A,1B +
//!                                                                       4x 2K CHR + 2x 1K ROM NT       CHR-ROM NT / optional 8K PRG-RAM
//! 70      Bandai 74x161/161/32  0              $8000-$FFFF (BC)         16K + 16K fix / 8K CHR         None / H or V pad / no PRG-RAM
//! 152     Bandai 74x161/161/32A 0              $8000-$FFFF (BC)         16K + 16K fix / 8K CHR         None / bit 7 -> 1A/1B / no PRG-RAM
//! 75      Konami VRC1           0              $8000-$FFFF (&$F000)     8K*3 + 8K fix / 2x 4K CHR      None / V,H (or 4-scr) / no PRG-RAM
//! 79      AVE NINA-03 / NINA-06 0              $4100-$5FFF (&$E100)     32K / 8K CHR                   None / H or V pad / no PRG-RAM
//! 113     HES NINA-06 multicart 0              $4100-$5FFF (&$E100)     32K (3-bit) / 8K CHR (4-bit)   None / bit 7 -> H/V / no PRG-RAM
//! 148     Tengen 800008 /       0              $8000-$FFFF (BC)         32K (1-bit) / 8K CHR (3-bit)   None / H or V pad / no PRG-RAM
//!         Sachen SA-008-A
//! 185     CNROM + CHR disable   4, 5, 6, 7     $8000-$FFFF (BC)         16K/32K fix / 8K CHR, on or off None / H or V pad / no PRG-RAM
//! 13      NES-CPROM             0              $8000-$FFFF (BC)         32K fix / 4K fix(0) + 4K sw    None / H or V wired / no PRG-RAM /
//!                                                                                                      16K CHR-RAM
//! 89      Sunsoft-2 on the      0              $8000-$FFFF (BC)         16K (3-bit) + 16K fix / 8K CHR None / bit 3 -> 1A/1B / no PRG-RAM
//!         Sunsoft-3 board                                               (4-bit, split field)
//! 97      Irem TAM-S1           0              $8000-$BFFF              16K fix(last) + 16K (4-bit) /  None / bit 7 -> H/V / no PRG-RAM
//!                                                                       8K CHR-RAM
//! 77      Irem discrete,        0              $8000-$FFFF (BC)         32K (4-bit) / 2K CHR (4-bit) + None / 4 pages: 2 on 8K RAM, 2 in
//!         RAM as nametables                                             6K CHR-RAM fix                 CIRAM / no PRG-RAM
//! 80      Taito X1-005          0              $7EF0-$7EFF exact        8K*3 + 8K fix / 2K*2 + 1K*4    None / $7EF6.0 H,V / 128 B int RAM
//! 207     Taito X1-005A         0              $7EF0-$7EFF exact        8K*3 + 8K fix / 2K*2 + 1K*4    None / $7EF0/$7EF1.7 NT / 128 B RAM
//! 87      Jaleco JF-05..10      0              $6000-$7FFF              16K/32K fix / 8K CHR (swapped) None / H or V pad / no PRG-RAM
//! 140     Jaleco JF-11 / JF-14  0              $6000-$7FFF              32K (2-bit) / 8K CHR (4-bit)   None / H or V pad / no PRG-RAM
//! 88      Namco 3433 / 3443     0              $8000-$9FFF (&$E001*)    8K*2 + 16K fix / 2K*2+1K*4+A12 None / H or V pad / no PRG-RAM
//! 154     Namco 3453            0              $8000-$FFFF (mirr D6)    8K*2 + 16K fix / 2K*2+1K*4+A12 None / bit 6 -> 1A/1B / no PRG-RAM
//! 37      MMC3 multicart        0              $6000-$7FFF outer,       MMC3 PRG in 64K/128K block /    MMC3 A12 / V,H / no PRG-RAM
//!                                              $8000-$FFFF (&$E001)     MMC3 CHR in 128K block
//! 47      NES-QJ                0              $6000-$7FFF outer,       MMC3 PRG in 128K block /        MMC3 A12 / V,H / no PRG-RAM
//!                                              $8000-$FFFF (&$E001)     MMC3 CHR in 128K block
//! 76      Namcot 3446           0              $8000-$9FFF (&$E001)     8K*2 + 16K fix / 4x 2K CHR     None / H or V pad / no PRG-RAM
//! 95      Namcot 3425           0              $8000-$9FFF (&$E001)     8K*2 + 16K fix / 2K*2 + 1K*4   None / CHR bit 5 -> CIRAM A10 / no RAM
//! 93      Sunsoft-2 (CHR-RAM)   0              $8000-$FFFF (BC)         16K + 16K fix / 8K CHR-RAM     None / H or V pad / no PRG-RAM
//! 94      HVC-UN1ROM            0, 1, 2        $8000-$FFFF (conflicts*) 16K (D4:2) + 16K fix / 8K CHR  None / H or V pad / no PRG-RAM
//! 184     Sunsoft-1             0              $6000-$7FFF              32K fix / 2x 4K CHR (H|4)      None / H or V pad / no PRG-RAM
//! 210     Namco 175 / 340       0, 1 (N175),   $8000-$F7FF (&$F800)     8K*3 + 8K fix / 8x 1K CHR      None / N175: H/V pad + 2K RAM;
//!                               2 (N340)                                                               N340: $E000.7:6 mirr, no RAM
//! 232     Camerica BF9096       0, 1 (Aladdin) $8000-$BFFF outer,       16K + 16K fix-in-64K-block /   None / H or V pad / no PRG-RAM
//!                                              $C000-$FFFF inner        8K CHR-RAM
//! ```
//!
//! (`*` Bus conflicts on Mappers `94` and `180` follow the NES 2.0 submapper
//! convention from `S-NES-BOARD`: submapper `1` = no conflicts, submapper `2`
//! = bitwise `AND` conflicts, submapper `0` = legacy `Inferred`.)
//!
//! ## Bandai FCG / `LZ93D50` register and EEPROM wiring (`Mappers 16, 153, 159`)
//!
//! ```text
//! Offset  R/W  FCG-1/2 (16.4: $6000-$7FFF)       LZ93D50 (16.5 / 159: $8000-$FFFF)     Mapper 153 ($8000-$FFFF)
//! +$00..7 W    CHR 1 KiB bank 0..7 (8-bit)       CHR 1 KiB bank 0..7 (8-bit)           +$00..$03 bit 0 -> outer PRG A18
//! +$08    W    PRG 16 KiB bank at $8000 (D3:0)   PRG 16 KiB bank at $8000 (D3:0)       PRG 16 KiB inner bank (D3:0)
//! +$09    W    Mirroring D1:0 (0=V,1=H,2=1A,3=1B) Mirroring D1:0 (0=V,1=H,2=1A,3=1B)   Mirroring D1:0 (0=V,1=H,2=1A,3=1B)
//! +$0A    W    IRQ control: D0=enable, ack /IRQ  IRQ control: D0=enable, counter=latch, Same as LZ93D50
//!              (does NOT reload counter)         ack /IRQ
//! +$0B    W    IRQ counter low byte (direct)     IRQ latch low byte (copied on +$0A)   Same as LZ93D50
//! +$0C    W    IRQ counter high byte (direct)    IRQ latch high byte (copied on +$0A)  Same as LZ93D50
//! +$0D    W    Unmapped / ignored                EEPROM control: R D C . ....          PRG-RAM enable: ..E. ....
//!                                                  D7 (R/OE): 1=read(Hi-Z), 0=write    D5=1 enables 8 KiB $6000-$7FFF
//!                                                  D6 (D/SDA): host I2C SDA output     RAM; D5=0 disables (open bus)
//!                                                  D5 (C/SCL): host I2C SCL clock
//! $6000-  R    Open bus (no EEPROM/RAM)          Partial readback: bit 4 = EEPROM SDA  8 KiB PRG-RAM / PRG-NVRAM
//! $7FFF                                          line (1=high, 0=low); other bits open (when $800D.5 == 1; else open bus)
//!                                                bus (mask $EF; Mesen2 masks $E7)
//! ```
//!
//! ## Detailed per-family register tables (complex ASICs)
//!
//! ### Jaleco `SS 88006` (`Mapper 18`, decode `addr & $F003`, low nibble `D3:0`)
//!
//! ```text
//! Addr    R/W  Bit layout & meaning
//! $8000/1 W    PRG 8 KiB slot 0 ($8000): $8000 = D3:0 (bits 3..0), $8001 = D3:0 (bits 7..4; silicon uses bits 5..4)
//! $8002/3 W    PRG 8 KiB slot 1 ($A000): $8002 = D3:0 (bits 3..0), $8003 = D3:0 (bits 7..4; silicon uses bits 5..4)
//! $9000/1 W    PRG 8 KiB slot 2 ($C000): $9000 = D3:0 (bits 3..0), $9001 = D3:0 (bits 7..4; silicon uses bits 5..4)
//! $9002   W    WRAM protect (silicon: D0=enable, D1=write enable; omitted by Mesen2/ares; see U-1180)
//! $A000.. W    Eight 1 KiB CHR banks, two registers per bank (even = low nibble D3:0, odd = high nibble D3:0):
//! $D003        $A000/1=CHR0, $A002/3=CHR1, $B000/1=CHR2, $B002/3=CHR3, $C000/1=CHR4, $C002/3=CHR5, $D000/1=CHR6, $D002/3=CHR7
//! $E000..3 W   16-bit IRQ reload nibbles: $E000=bits 3..0, $E001=bits 7..4, $E002=bits 11..8, $E003=bits 15..12
//! $F000   W    Reload full 16-bit IRQ counter from reload latch and acknowledge /IRQ
//! $F001   W    IRQ control & width (also acks /IRQ): D0=enable; width priority D3=4-bit, D2=8-bit, D1=12-bit, else 16-bit
//! $F002   W    Mirroring D1:0: 0=Horizontal, 1=Vertical, 2=1-screen A, 3=1-screen B
//! $F003   W    uPD7756 ADPCM speech trigger (optional board hardware; silent/ignored in tier-2)
//! ```
//!
//! ### Taito `TC0190` (`Mapper 33`) and `TC0690` (`Mapper 48`)
//!
//! ```text
//! Addr    TC0190 (mask $A003)                           TC0690 (mask $E003)
//! $8000   D6: mirror (0=V, 1=H); D5:0: 8K PRG at $8000  D5:0: 8K PRG at $8000 (D6 unused here)
//! $8001   D5:0: 8K PRG at $A000 ($C000=-2, $E000=-1)    D5:0: 8K PRG at $A000 ($C000=-2, $E000=-1)
//! $8002   D7:0: 2K CHR bank at $0000-$07FF (bank << 1)  D7:0: 2K CHR bank at $0000-$07FF (bank << 1)
//! $8003   D7:0: 2K CHR bank at $0800-$0FFF (bank << 1)  D7:0: 2K CHR bank at $0800-$0FFF (bank << 1)
//! $A000..3 D7:0: four 1K CHR banks at $1000-$1FFF       D7:0: four 1K CHR banks at $1000-$1FFF
//! $C000   Mirrors $8000 (mask $A003)                    IRQ reload latch (inverted: ~value [+1 sub 1]); acks /IRQ (Mesen2)
//! $C001   Mirrors $8001                                 IRQ clear/reload flag; acks /IRQ (Mesen2)
//! $C002   Mirrors $8002                                 IRQ enable
//! $C003   Mirrors $8003                                 IRQ disable & acknowledge /IRQ
//! $E000   Mirrors $A000                                 D6: mirror (0=V, 1=H)
//! ```
//!
//! ### Tengen `RAMBO-1` (`Mapper 64`, decode `addr & $E001`)
//!
//! ```text
//! Addr    R/W  Bit layout & meaning
//! $8000   W    CKP. RRRR: C(7)=CHR A12 invert, P(6)=PRG rotate mode, K(5)=full 1 KiB CHR mode, R(3:0)=reg index
//! $8001   W    Bank data for R0..R9, RF (R15): R0,R1 (2K when K=0, 1K when K=1); R8,R9 (1K when K=1);
//!              R2..R5 (four 1K banks); R6,R7,RF (three 8K PRG banks; $E000 fixed -1)
//! $A000   W    D0: mirroring (0=Vertical, 1=Horizontal)
//! $C000   W    IRQ reload latch (8-bit)
//! $C001   W    D0: IRQ clock mode (0=PPU A12 rising edge, 1=CPU M2 / 4); schedules reload & resets /4 prescaler
//! $E000   W    IRQ disable & acknowledge /IRQ
//! $E001   W    IRQ enable
//! ```
//!
//! ### Irem `H3001` (`Mapper 65`) and Sunsoft-4 (`Mapper 68`)
//!
//! ```text
//! H3001 (Mapper 65, exact addr)                         Sunsoft-4 (Mapper 68, mask $F000)
//! $8000   8K PRG bank 0 (D5:0 / 8-bit)                  $8000-$BFFF: four 2K CHR banks ($0000/$0800/$1000/$1800)
//! $9000   PRG mode D7 (ares/HW; ignored Mesen2, U-1180) $C000: 1K CHR-ROM nametable 0 ((val & $7F) | $80)
//! $9001   Mirror: D7 (0=V,1=H); D6 1-scr (ares, U-1180) $D000: 1K CHR-ROM nametable 1 ((val & $7F) | $80)
//! $9003   IRQ enable D7 (0=off, 1=on) & ack /IRQ        $E000: D4=ROM NT enable (1=CHR-ROM, 0=CIRAM),
//! $9004   Reload 16-bit IRQ counter from latch & ack           D1:0=mirror (0=V, 1=H, 2=1A, 3=1B)
//! $9005   IRQ reload high byte (bits 15..8)             $F000: D4=WRAM enable ($6000-$7FFF),
//! $9006   IRQ reload low byte (bits 7..0)                      D3=internal ROM select (0=ext NTB ROM if >128K),
//! $A000   8K PRG bank 1 (at $A000-$BFFF)                       D2:0=16K PRG bank at $8000 ($C000 fixed bank 7)
//! $B000..7 Eight 1K CHR banks ($0000-$1FFF)             $6000-$7FFF W: WRAM write (if D4=1) & reloads NTB 107,520-M2
//! $C000   8K PRG bank 2 ($C000; $E000 fixed -1)                        external-ROM licensing timer (submapper 1)
//! ```
//!
//! ### Taito `X1-005` / `X1-005A` (`Mappers 80, 207`) and `Action 53` (`Mapper 28`)
//!
//! ```text
//! Taito X1-005 / X1-005A (exact addr)                   Action 53 (Mapper 28)
//! $7EF0   2K CHR at $0000 (D7:1; M207: D7 -> NT 0,1)    $5000-$5FFF W: reg select R = (D7 >> 6) | D0 (0..3)
//! $7EF1   2K CHR at $0800 (D7:1; M207: D7 -> NT 2,3)    $8000-$FFFF W (target selected by R):
//! $7EF2..5 Four 1K CHR banks at $1000-$1FFF               R=0 ($00): CHR 8K bank D1:0; D4 -> 1-screen bit (if mirr<2)
//! $7EF6/7 M80: D0 mirror (0=H, 1=V); M207: ignored        R=1 ($01): PRG inner bank D3:0; D4 -> 1-screen bit (if mirr<2)
//! $7EF8/9 RAM permission: $A3 enables $7F00-$7FFF RAM     R=2 ($80): Mode: D5:4=game size (32K/64K/128K/256K),
//! $7EFA/B 8K PRG bank 0 ($8000-$9FFF)                                D3=PRG 16K mode (0=32K, 1=16K), D2=slot (0=$8000 fix,
//! $7EFC/D 8K PRG bank 1 ($A000-$BFFF)                                1=$C000 fix), D1:0=mirror (0=1A,1=1B,2=V,3=H)
//! $7EFE/F 8K PRG bank 2 ($C000-$DFFF; $E000 fixed -1)     R=3 ($81): PRG outer 32K bank D7:0 (left-shifted 1 for 16K)
//! $7F00..$7FFF R/W: 128 B internal RAM (mirrored at $7F80) when permission == $A3; else open bus
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. Bandai FCG family and `X24C01`/`X24C02` EEPROM (`Mappers 16, 153, 159`)
//!
//! 1. **EEPROM protocol reuse (`TopEmu policy` \[13], `consensus` \[1]\[2]\[4]).**
//!    - Do **not** duplicate the generic Xicor `X24C01`/`X24C02` I²C serial
//!      protocol in NES board code. Reuse `crates/top-cart/src/eeprom.rs`
//!      (`Part::X24c01` 128 B with 7-bit address + R/W first byte and 4-byte
//!      page writes; `Part::X24c02` 256 B with `1010` + 3-bit device select
//!      `straps = 0` + R/W byte, 8-bit word address, and 4-byte page writes;
//!      5 ms typical write cycle scheduled in emulated `M2` ticks via
//!      `Eeprom::new(part, ..., ticks_per_ms)` and `Serial::lines`/`advance`)
//!      \[13]\[14].
//!    - **Bandai `$800D` pin wiring (`consensus` \[1]\[2]\[4], `U-1148`):**
//!      Writes to `$800D` (mirrored across `$8000–$FFFF` via `addr & $000F == $0D`)
//!      drive the I²C pins as:
//!      - `bit 5` (`$20`): host `SCL` clock line (`0` = low, `1` = high),
//!      - `bit 6` (`$40`): host `SDA` data output (`0` = low, `1` = released/high),
//!      - `bit 7` (`$80`): direction / output enable (`OE`) documented on
//!        `LZ93D50` silicon (`1` = read / Hi-Z host SDA so the EEPROM can drive
//!        SDA; `0` = write / host drives SDA from bit 6) \[4]. Both Mesen2
//!        (`BandaiFcg.h:229-236`) and ares (`bandai-lz93d50.cpp:82-88`) ignore
//!        bit 7 and pass `(bit 5, bit 6)` directly to an open-drain I²C line
//!        model (where Bandai games set bit 6 = `1` while reading, releasing
//!        SDA). `TopEmu` feeds `scl = bit 5` and `sda = if bit 7 != 0 { true }
//!        else { bit 6 != 0 }` into `eeprom::Serial::lines` so both open-drain
//!        bit-6-high reads and explicit bit-7 Hi-Z reads work cleanly (`U-1148`).
//!    - **`$6000–$7FFF` readback (`consensus` \[1]\[2]\[4], `U-1148`):** On
//!      EEPROM-equipped `LZ93D50` boards (`16.5` with `256 B` NVRAM, `159`
//!      with `128 B` NVRAM), reading any address in `$6000–$7FFF` returns
//!      `Partial { value: u8::from(eeprom.line()) << 4, mask: 0x10 }`, driving
//!      **bit 4** with the open-drain SDA line level (`1` = high/idle, `0` =
//!      pulled low by EEPROM ACK or 0-bit) and leaving bits `7..5` and `3..0`
//!      at CPU open bus (matching ares `bandai-lz93d50.cpp:45-47`; note Mesen2
//!      `BandaiFcg.h:156` masks open bus with `$E7`, additionally zeroing bit 3
//!      which belongs to Mapper 157's Datach barcode reader — tracked in
//!      `U-1148`). When no EEPROM is populated (`16.4` or `16.5` with
//!      `prg_nvram_bytes == 0`), `$6000–$7FFF` returns `OpenBus`.
//!    - **`X24C01` bit order (`hw-measured` \[4]\[14], divergence `U-1148`):**
//!      Physical Xicor `X24C01` silicon is **MSB-first** (`A6..A0, R/W`,
//!      `D7..D0`), matching `crates/top-cart/src/eeprom.rs:71,78,352,406`
//!      and ares (`m24c.cpp:100-124`) \[2]\[13]\[14]. Mesen2 (`Eeprom24C01.h:11-26`)
//!      shifts `X24C01` **LSB-first** because Bandai's Famicom software routines
//!      clock single-byte accesses LSB-first (which on real MSB-first silicon
//!      simply permutes the 128 addresses and reverses bits within each stored
//!      byte transparently for single-byte operations) \[1]\[4]. `TopEmu` reuses
//!      `eeprom.rs`'s real-silicon MSB-first `Part::X24c01` (`U-1148` records
//!      the `.eeprom128` file-layout interoperability difference vs Mesen2).
//!    - **Durable EEPROM persistence key (`TopEmu policy` \[10]\[12]):**
//!      Battery-backed `X24C01` (`128 B`) and `X24C02` (`256 B`) arrays use
//!      `SaveKey` with `(payload_sha256, mapper, submapper, aperture_start =
//!      0x6000, aperture_bytes = 0x2000, bytes = 128 | 256)` and flush strictly
//!      on confirmed committed frames (never from speculative run-ahead/rewind).
//!
//! 2. **Mapper 16 submappers (`4`, `5`, and legacy `0`) (`consensus` \[1]\[2]\[4]).**
//!    - **Submapper `4` (`FCG-1` / `FCG-2`):** Registers decode strictly in
//!      `$6000–$7FFF` (`addr & $000F`, writes to `$8000–$FFFF` ignored); **no**
//!      EEPROM (`$6000–$7FFF` reads return `OpenBus`); **no** separate IRQ
//!      reload latch — writes to `+$0B` and `+$0C` modify `irq_counter`
//!      directly, and writes to `+$0A` set `irq_enabled = val & 1` and clear
//!      `/IRQ` **without** modifying `irq_counter` (`BandaiFcg.h:83-85,193-222`,
//!      `bandai-fcg.cpp:29-48`) \[1]\[2]\[4].
//!    - **Submapper `5` (`LZ93D50`):** Registers decode strictly in
//!      `$8000–$FFFF` (`addr & $000F`, writes to `$6000–$7FFF` ignored);
//!      optional `256 B` `X24C02` EEPROM populated iff NES 2.0 `prg_nvram_bytes
//!      == 256` (or `battery == true` in iNES 1.0); **latched** IRQ — writes
//!      to `+$0B`/`+$0C` modify `irq_latch`, and writes to `+$0A` copy
//!      `irq_counter = irq_latch`, set `irq_enabled = val & 1`, and clear
//!      `/IRQ` (`BandaiFcg.h:67-70,86-88,193-222`, `bandai-lz93d50.cpp:61-89`)
//!      \[1]\[2]\[4].
//!    - **Submapper `0` (legacy iNES 1.0 ambiguity policy, tagged `Inferred`):**
//!      Accept register writes across **both** `$6000–$7FFF` and `$8000–$FFFF`,
//!      use `LZ93D50` latched IRQ semantics (`$800A`/`$600A` copies latch to
//!      counter), and attach a `256 B` `X24C02` EEPROM (matching Mesen2
//!      `BandaiFcg.h:68-71,82-88` and ares `mia/medium/famicom.cpp:307-312`).
//!      Always tag resolved submapper `0` provenance as `Inferred` so NES 2.0
//!      submappers `4` and `5` remain authoritative \[1]\[10].
//!    - **PRG / CHR / Mirroring (`16` & `159`):** `$8000–$BFFF` = 4-bit 16 KiB
//!      PRG bank (`+$08` bits `3..0`), `$C000–$FFFF` fixed to bank `$0F` (last
//!      16 KiB bank of up to 256 KiB); eight 1 KiB CHR-ROM banks (`+$00..+$07`,
//!      8-bit -> up to 256 KiB); mirroring `+$09` bits `1..0` (`0` = V, `1` = H,
//!      `2` = 1A, `3` = 1B); **no bus conflicts** \[1]\[2].
//!    - **16-bit `M2` IRQ clocking (`single-source (Mesen2)` \[1], `U-1148`):**
//!      On every `M2` cycle while `irq_enabled == true`: if `irq_counter == 0`,
//!      assert `/IRQ`, then decrement `irq_counter = irq_counter.wrapping_sub(1)`
//!      keeping `irq_enabled == true` (so the counter wraps to `$FFFF` and
//!      continues counting, `BandaiFcg.h:129-139`). Compare ares
//!      (`bandai-fcg.cpp:15-21`, `bandai-lz93d50.cpp:33-40`), which checks
//!      `--irqCounter == 0xFFFF` and clears `irqEnable = false`. `TopEmu` adopts
//!      Mesen2 as baseline and tracks continuous-wrap vs auto-stop in `U-1148`.
//!
//! 3. **Mapper 159 (`LZ93D50` + `X24C01`, `consensus` \[1]\[2]\[4]).**
//!    - Identical to Mapper `16` submapper `5` (`$8000–$FFFF` register writes,
//!      latched `M2` IRQ, 256 KiB PRG, 256 KiB CHR, no bus conflicts) except
//!      the serial EEPROM is a `128 B` `Xicor X24C01` (`Part::X24c01`)
//!      (`BandaiFcg.h:59-61,73-81`, `mia/medium/famicom.cpp:682-687`) \[1]\[2].
//!
//! 4. **Mapper 153 (`LZ93D50` + `8 KiB` PRG-RAM + outer PRG bit, `consensus` \[1]\[2]\[4], `U-1148`).**
//!    - Used by *Famicom Jump II: Saikyou no 7 Nin* (`512 KiB` PRG-ROM + `8 KiB`
//!      CHR-RAM + `8 KiB` battery-backed PRG-RAM).
//!    - Registers decode strictly in `$8000–$FFFF` (`addr & $000F`); `$6000–$7FFF`
//!      maps `8 KiB` PRG-RAM/PRG-NVRAM gated by **`$800D` bit 5** (`1` = R/W,
//!      `0` = disabled / `OpenBus`) (`BandaiFcg.h:76-78,225-227`,
//!      `bandai-lz93d50.cpp:43-45,56-59,87`) \[1]\[2].
//!    - **Outer PRG bit (`PRG A18`):** CHR-RAM is fixed `8 KiB` at
//!      `$0000–$1FFF`. On hardware, the `LZ93D50` CHR bank output pin (`CHR
//!      A10` selected during PPU `$0000–$0FFF` via `$8000–$8003` bit 0) drives
//!      `PRG A18`, selecting the lower or upper `256 KiB` half for **both**
//!      `$8000–$BFFF` (`(outer << 4) | prg_page`) and `$C000–$FFFF`
//!      (`(outer << 4) | $0F`) \[2]\[4]. Notice ares (`bandai-lz93d50.cpp:52,63-66`)
//!      ORs bit 0 of `$8000–$8003`, whereas Mesen2 (`BandaiFcg.h:165-171`) ORs
//!      bit 0 of all eight `$8000–$8007`. `TopEmu` adopts Mesen2's `$8000–$8007`
//!      OR baseline for retail compatibility and records the exact PPU-muxed
//!      pin behaviour in `U-1148`.
//!    - Latched `M2` IRQ identical to Mapper `16.5`; no bus conflicts.
//!
//! ## 2. Corpus-pinned `Holy Mapperel` v0.02 tier-2 boards (`118`, `119`, `180`, `78`, `28`)
//!
//! 1. **Mapper 118 — `TxSROM` (`TKSROM` / `TLSROM`, `consensus` \[1]\[2]\[6]\[9], `U-1181`).**
//!    - Identical to `MMC3` (Mapper `4` submapper `0`: PRG/CHR banking, `A12`
//!      filtered scanline IRQ, optional `8 KiB` `$6000–$7FFF` PRG-RAM with
//!      `$A001` enable/write-protect on `TKSROM`, no bus conflicts) **except**
//!      `MMC3` `$A000` mirroring is ignored and `MMC3`'s `CHR A17` output pin
//!      (bit 7 of the active CHR bank register) is physically wired directly
//!      to `CIRAM A10` (`TxSRom.h:8-40`, `hvc-txrom.cpp:167-180`) \[1]\[2]\[6]:
//!      - When `$8000.7 == 0` (`CHR mode 0`): `R0.7` drives nametables `0` and
//!        `1` (`$2000–$27FF`), `R1.7` drives nametables `2` and `3`
//!        (`$2800–$2FFF`).
//!      - When `$8000.7 == 1` (`CHR mode 1`): `R2.7`, `R3.7`, `R4.7`, and
//!        `R5.7` independently drive nametables `0`, `1`, `2`, and `3`
//!        (`$2000`, `$2400`, `$2800`, `$2C00`).
//!    - **Live `$8000.7` recomputation (`hw-measured` \[2]\[6], `U-1181`):**
//!      Because `CHR A17 -> CIRAM A10` is combinational PCB wiring, toggling
//!      `$8000.7` immediately switches which registers (`R0/R1` vs `R2–R5`)
//!      drive `CIRAM A10` (matching ares `hvc-txrom.cpp:167-180`; compare
//!      Mesen2 `TxSRom.h:15-37`, which only refreshes nametable bindings on
//!      `$8001` writes). CHR-ROM addressing uses bits `6..0` (`128 KiB` max).
//!    - **Corpus fixture:** `M118_P128K_C64K.nes` (`corpus/testroms/nes.sha256:12`,
//!      SHA-256 `a8439589f83ae14c66c53dbfea3b139c6b9dd7f22b44ec24108b0655e0979cfd`) \[9].
//!
//! 2. **Mapper 119 — `TQROM` (`consensus` \[1]\[2]\[6]).**
//!    - Identical to `MMC3` (Mapper `4` submapper `0`: PRG/CHR banking, `$A000`
//!      V/H mirroring, `A12` filtered scanline IRQ, no PRG-RAM, no bus
//!      conflicts) **except** `CHR` bank bit 6 (`$40`) selects between `CHR-ROM`
//!      and `8 KiB` `CHR-RAM` on every 1 KiB CHR slot (`MMC3_ChrRam.h:15-23`,
//!      `hvc-txrom.cpp:193-197,216-220`) \[1]\[2]\[6]:
//!      - `bank & $40 == 0`: select 1 KiB page `bank & $3F` from `CHR-ROM`
//!        (max `64 KiB`); PPU writes ignored.
//!      - `bank & $40 != 0`: select 1 KiB page `bank & $07` from `8 KiB`
//!        `CHR-RAM`; PPU reads and writes both reach `CHR-RAM`.
//!    - **Corpus note:** `M119` is **not** present in `corpus/testroms/nes.sha256`
//!      (verified across lines `1–148`); `NES-TQROM` UNIF mapping is already
//!      listed in `crates/top-cart/src/nes/loader.rs:693,752` and requires
//!      authored unit tests in `#848` \[9]\[10].
//!
//! 3. **Mapper 180 — `HVC-UNROM` inverted / `UNROMA` (*Crazy Climber*, `consensus` \[1]\[2]\[5]\[9]).**
//!    - Discrete `74HC161` + `74HC08` (`AND`) variant of `UxROM`:
//!      - `$8000–$BFFF`: permanently fixed to 16 KiB PRG bank `0`.
//!      - `$C000–$FFFF`: switchable 16 KiB PRG bank selected by write to
//!        `$8000–$FFFF` bits `2..0` (`value & $07`, up to 128 KiB; extend
//!        modulo PRG bank count for oversize) (`UnRom_180.h:10-20`,
//!        `hvc-uxrom.cpp:42-55`) \[1]\[2].
//!      - Note PCB naming: Mapper `180` is `HVC-UNROM` with `74HC08` (`HVC-UNROMA`
//!        in ares), distinct from Mapper `94` (`HVC-UN1ROM`, *Senjou no Ookami*).
//!    - Fixed `8 KiB` CHR-RAM (or CHR-ROM if present), hardwired H/V mirroring,
//!      no PRG-RAM, no IRQ.
//!    - **Bus conflicts:** Original `HVC-UNROM` (`74HC08`) has bus conflicts;
//!      both Mesen2 (`UnRom_180.h:1-22`) and ares (`hvc-uxrom.cpp:48-55`) omit
//!      conflicts by default. Follow `S-NES-BOARD` submapper convention:
//!      submapper `1` = no conflicts, submapper `2` = bitwise `AND` conflicts,
//!      submapper `0` = no conflicts (`Inferred`, `U-1143`) \[5]\[10].
//!    - **Corpus fixtures:** `M180_P128K_CR8K_H.nes` (`corpus/testroms/nes.sha256:15`,
//!      SHA-256 `211c02ee86c90992fd89404874fa81c0c6c2091b98e81498275e7981d721521b`)
//!      and `M180_P128K_H.nes` (`corpus/testroms/nes.sha256:16`, SHA-256
//!      `2ebb89ca58dab86a1898689397224e0ad30fd9d4b2f3c63ea6500ad3b43c489f`) \[9].
//!
//! 4. **Mapper 78 — Irem `IF-12` (`Holy Diver`) vs Jaleco `JF-16` (`Cosmo Carrier`) (`consensus` \[1]\[2]\[5]\[9]).**
//!    - Single register at `$8000–$FFFF` with **bitwise `AND` bus conflicts**
//!      (`JalecoJf16.h:9,20-29`, `jaleco-jf16.cpp:36-47`) \[1]\[2]\[5]:
//!      - Bits `2..0`: 16 KiB PRG-ROM bank at `$8000–$BFFF` (`$C000–$FFFF`
//!        permanently fixed to last 16 KiB bank `-1`; max 128 KiB).
//!      - Bits `7..4`: 8 KiB CHR-ROM bank at `$0000–$1FFF` (max 128 KiB).
//!      - Bit `3` (`$08`): Mirroring select, differentiated by NES 2.0
//!        submapper \[5]:
//!        - **Submapper `1` (`JALECO-JF-16`, *Uchuusen: Cosmo Carrier*):**
//!          `0` = 1-screen A (`$2000`), `1` = 1-screen B (`$2400`).
//!        - **Submapper `3` (`IREM-IF-12`, *Holy Diver*):**
//!          `0` = Horizontal (`CIRAM A10 = PPU A11`), `1` = Vertical
//!          (`CIRAM A10 = PPU A10`).
//!        - **Submapper `0` (legacy iNES 1.0, `Inferred`):** Default to
//!          submapper `1` (`1A`/`1B`) unless iNES byte 6 bit 3 (`4-screen`
//!          legacy convention for *Holy Diver*) or a verified hash correction
//!          selects submapper `3` (`JalecoJf16.h:23-28`, `U-1143`) \[1]\[5].
//!    - No PRG-RAM, no IRQ.
//!    - **Corpus fixture:** `M78.3_P128K_C64K.nes` (`corpus/testroms/nes.sha256:43`,
//!      SHA-256 `459f50efc839872599091e3b66c48b972716df773342b42f4f6e0cbd94c232f0`) \[9].
//!
//! 5. **Mapper 28 — `Action 53` multicart CPLD (`consensus` \[1]\[2]\[6]\[9], `U-1181`).**
//!    - Two-port register interface, **no bus conflicts**, no PRG-RAM, no IRQ
//!      (`Action53.h:22-91`, `action53.cpp:20-90`) \[1]\[2]\[6]:
//!      - **`$5000–$5FFF` write (Register Select):** selects internal register
//!        `reg = ((val & $80) >> 6) | (val & $01)` (`0` = `$00` CHR bank,
//!        `1` = `$01` PRG inner bank, `2` = `$80` Mode, `3` = `$81` PRG outer bank).
//!      - **`$8000–$FFFF` write (Register Data):** updates `regs[reg]`.
//!    - **Mirroring (`regs[2]` bits `1..0`):** `0` = 1-screen A, `1` = 1-screen B,
//!      `2` = Vertical, `3` = Horizontal. Whenever `regs[2] & 2 == 0`
//!      (1-screen modes), writing `reg 0` or `reg 1` also updates the active
//!      1-screen bit from `val.bit(4)` (`(val >> 4) & 1`), mimicking `AxROM`
//!      single-write bank+nametable switches; writing `reg 2` updates the bit
//!      from `val.bit(0)` (`Action53.h:37-48,84-90`, `action53.cpp:50-65`) \[1]\[2].
//!    - **CHR banking:** `regs[0]` bits `1..0` select one of up to four 8 KiB
//!      `CHR-RAM` (or `CHR-ROM`) banks (`8 KiB`..`32 KiB`, modulo actual CHR
//!      size). Note ares (`action53.cpp:89`) forgets `characterBank << 13` on
//!      `writeCHR`, a bug in ares `f14ca405`; both reads and writes must apply
//!      `characterBank` (`Action53.h:56`) \[1].
//!    - **PRG banking (up to `4 MiB` / `8 MiB`):** Let `game_size = (regs[2] >> 4) & 3`
//!      (`0` = `32 KiB`, `1` = `64 KiB`, `2` = `128 KiB`, `3` = `256 KiB`),
//!      `prg_mode = (regs[2] >> 2) & 3` (`0`/`1` = 32 KiB, `2` = fix `$8000`,
//!      `3` = fix `$C000`), `outer16 = regs[3] << 1` (9-bit 16 KiB index),
//!      `inner = regs[1] & $0F`, `inner_mask = (2 << game_size) - 1`
//!      (`$01`, `$03`, `$07`, `$0F`), and `outer_mask = 0x1FF & !inner_mask`:
//!      - **32 KiB modes (`prg_mode < 2`):**
//!        `slot0 = (outer16 & outer_mask) | ((inner << 1) & inner_mask)`,
//!        `slot1 = (outer16 & outer_mask) | (((inner << 1) | 1) & inner_mask)`.
//!      - **16 KiB modes (`prg_mode == 2` fixes `$8000`, `prg_mode == 3` fixes `$C000`):**
//!        fixed slot = `(outer16 & 0x1FE) | (prg_mode & 1)`,
//!        switched slot = `(outer16 & outer_mask) | (inner & inner_mask)`
//!        (`Action53.h:50-76`, `action53.cpp:24-37`) \[1]\[2]\[6].
//!    - **Power-on (`U-1181`):** `$C000–$FFFF` MUST map the very last 16 KiB
//!      bank (`-1`) on power-on so the multicart menu boots (`Action53.h:24`,
//!      `action53.cpp:92-101`). `TopEmu` initializes `regs[3] = $FF`, `regs[2] = 0`
//!      (mapping `$8000 = -2, $C000 = -1`, matching real Action 53 CPLD power-on
//!      and ares `action53.cpp:96`, while noting Mesen2 initializes `_regs = 0`
//!      and calls `SelectPrgPage(1, -1)`).
//!    - **Corpus fixtures:** `M28_P512K.nes` (`corpus/testroms/nes.sha256:29`,
//!      SHA-256 `6b0c4fb33dda383f4fd81320e60b4959415f2cdce92f9c7aebbf071e3dc6ec02`)
//!      and `M28_P512K_CR32K.nes` (`corpus/testroms/nes.sha256:30`, SHA-256
//!      `d06782c2a893049aad4832e914f0d921e3cd2af8ccf644f51ff76590c6f1ee49`) \[9].
//!
//! ## 3. Commercial licensed tier-2 boards by library share
//!
//! 1. **Mapper 18 — Jaleco `SS 88006` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[6], `U-1180`).**
//!    - **Decode:** `$8000–$FFFF` masked by `$F003`; low nibble `D3:0` only on
//!      every register; no bus conflicts (`JalecoSs88006.h:106-153`,
//!      `jaleco-jf23.cpp:73-105`) \[1]\[2].
//!    - **PRG / CHR:** Three 8 KiB PRG banks (`$8000`, `$A000`, `$C000`, built
//!      from paired low/high nibble writes; `$E000` fixed `-1`; 6-bit silicon
//!      max `512 KiB`, Mesen2 permits 8-bit oversize up to `2 MiB`) and eight
//!      1 KiB CHR-ROM banks (`$A000–$D003`, 8-bit -> `256 KiB`) \[1]\[2].
//!    - **Mirroring:** `$F002` bits `1..0`: `0` = H, `1` = V, `2` = 1A, `3` = 1B.
//!    - **PRG-RAM:** Optional `8 KiB` PRG-RAM/NVRAM at `$6000–$7FFF` (e.g.,
//!      *Lord of King* / *Magic John*). Real `SS 88006` documents `$9002` RAM
//!      enable/write-protect (`D0`/`D1`), omitted by both Mesen2 and ares;
//!      keep RAM R/W when present pending hardware probe (`U-1180`) \[1]\[2]\[6].
//!    - **Multi-width `M2` IRQ (`single-source (Mesen2)` \[1], `U-1180`):**
//!      `$E000–$E003` load 4 nibbles of 16-bit `irq_reload`; `$F000` copies
//!      all 16 bits into `irq_counter` and clears `/IRQ`; `$F001` clears `/IRQ`,
//!      sets `irq_enabled = val & 1`, and priority-encodes counter width mask:
//!      `bit 3 -> $000F` (4-bit), else `bit 2 -> $00FF` (8-bit), else
//!      `bit 1 -> $0FFF` (12-bit), else `$FFFF` (16-bit) (`JalecoSs88006.h:14,137-146`;
//!      note ares `jaleco-jf23.cpp:36-41,102` has a bug treating bits `3..1` as
//!      an integer `0..3` so bit `3` yields case `4`). On every `M2` cycle while
//!      enabled, decrement `sub = irq_counter & mask`: in Mesen2
//!      (`JalecoSs88006.h:94-103`), if `--sub == 0` assert `/IRQ`, and write
//!      `(irq_counter & !mask) | (sub & mask)` without reloading from
//!      `irq_reload` (preserving upper bits). Compare ares
//!      (`jaleco-jf23.cpp:33-42`), which triggers on `0 -> FFFF` and reloads
//!      `irq_reload & mask`. `TopEmu` adopts Mesen2 as baseline (`U-1180`).
//!    - **`$F003` speech:** Optional `uPD7756` ADPCM speech trigger is ignored
//!      (silent) in tier-2 (`JalecoSs88006.h:151-153`, `jaleco-jf23.cpp:104`).
//!
//! 2. **Mapper 32 — Irem `G-101` (`consensus` \[1]\[2]\[5]).**
//!    - **Decode (`addr & $F000`, `$B000–$BFFF` also uses `addr & $0007`):**
//!      - `$8000–$8FFF`: 5-bit 8 KiB `prg0` (`value & $1F`, max `256 KiB`).
//!      - `$A000–$AFFF`: 5-bit 8 KiB `prg1` (always mapped at `$A000–$BFFF`).
//!      - `$9000–$9FFF`: `bit 0` = mirroring (`0` = V, `1` = H), `bit 1` =
//!        `prg_mode` (`0`: `$8000=prg0, $C000=-2`; `1`: `$8000=-2, $C000=prg0`);
//!        `$E000–$FFFF` always fixed `-1`.
//!      - `$B000–$BFFF`: eight 1 KiB CHR banks selected by `addr & $0007`
//!        (8-bit -> max `256 KiB`) (`IremG101.h:52-75`, `irem-g101.cpp:47-59`) \[1]\[2].
//!    - **Submapper `1` (*Major League*, `IREM-G101A`, `hw-measured` \[2]\[5]):**
//!      `CIRAM A10` is tied directly to a fixed 1-screen level (`ScreenAOnly`)
//!      and `$9000` writes cannot alter mirroring or PRG mode (`prg_mode`
//!      forced `0`, matching ares `irem-g101.cpp:54-64`; note Mesen2
//!      `IremG101.h:60-66` forces `_prgMode = 0` but erroneously still executes
//!      `SetMirroringType(...)` on `$9000` writes!).
//!    - Optional `8 KiB` `$6000–$7FFF` PRG-RAM (always R/W when populated),
//!      no IRQ, no bus conflicts.
//!
//! 3. **Mappers 33 & 48 — Taito `TC0190` and `TC0690` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[6], `U-1149`).**
//!    - **Mapper 33 (`TC0190`, `consensus` \[1]\[2]):** Decode `addr & $A003`.
//!      `$8000` bits `5..0` -> 8 KiB PRG at `$8000` and bit `6` -> mirroring
//!      (`0` = V, `1` = H); `$8001` bits `5..0` -> 8 KiB PRG at `$A000`;
//!      `$C000 = -2`, `$E000 = -1` (max `512 KiB` PRG). `$8002`/`$8003` ->
//!      two 2 KiB CHR banks (`bank << 1`, max `512 KiB` CHR); `$A000–$A003` ->
//!      four 1 KiB CHR banks at `$1000–$1FFF`. **No IRQ**, no PRG-RAM, no bus
//!      conflicts (`TaitoTc0190.h:16-39`, `taito-tc0190.cpp:28-56`) \[1]\[2].
//!    - **Mapper 48 (`TC0690`, `single-source (Mesen2)` \[1], `U-1149`):**
//!      Decode `addr & $E003`. Identical PRG/CHR banking to `TC0190`, **except**
//!      mirroring moves from `$8000.6` to **`$E000.6`** (`0` = V, `1` = H),
//!      and `$C000–$C003` implement an inverted `MMC3`-like `A12` scanline IRQ
//!      with delayed assertion (`TaitoTc0690.h:26-92`, `taito-tc0690.cpp:15-78`) \[1]\[2]:
//!      - `$C000`: sets `irq_reload = (value ^ $FF) + (submapper == 1 ? 1 : 0)`
//!        and clears `/IRQ` (Mesen2; ares uses `~value` without clearing `/IRQ`).
//!      - `$C001`: clears `irq_counter = 0`, sets `irq_reload_pending = true`,
//!        and clears `/IRQ` (Mesen2).
//!      - `$C002`: enables IRQ; `$C003`: disables and clears `/IRQ`.
//!      - **Delayed assertion (`U-1149`):** When the `A12` rising-edge counter
//!        (observed via `observe_ppu_addr` with `MMC3` M2-low filtering) hits
//!        `0` while enabled, start an `M2` countdown `irq_delay` before
//!        asserting `/IRQ`: `6` M2 cycles for submapper `1` (*The Jetsons*) vs
//!        `22` M2 cycles for submapper `0` (*The Flintstones* / *Captain Saver*)
//!        in Mesen2 (`TaitoTc0690.h:30-42`; compare ares `taito-tc0690.cpp:29`
//!        fixed `6` M2 cycles and missing `observe_ppu_addr`). `TopEmu` adopts
//!        Mesen2 as baseline and tracks silicon capture of `TC0690` /
//!        `TC0190+PAL16R4` delay in `U-1149`. No PRG-RAM, no bus conflicts.
//!
//! 4. **Mapper 64 — Tengen `RAMBO-1` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[6], `U-1149`).**
//!    - **Decode:** `$8000–$FFFF` masked by `$E001`; no PRG-RAM; no bus
//!      conflicts (`Rambo1.h:126-163`, `tengen-80003x.cpp:61-101`) \[1]\[2].
//!    - **PRG banking (8 KiB slots, `$E000` fixed `-1`, max `256 KiB` / 5-bit,
//!      8-bit oversize):** `$8000` bit `6` (`P`) rotates three switchable banks
//!      (`R6`, `R7`, `RF` = reg `15`):
//!      - `P == 0`: `$8000 = R6`, `$A000 = R7`, `$C000 = RF`, `$E000 = -1`.
//!      - `P == 1`: `$8000 = RF`, `$A000 = R6`, `$C000 = R7`, `$E000 = -1`
//!        (`Rambo1.h:97-105`; note ares `tengen-80003x.cpp:52-55` has a bug
//!        keeping `R7` at `$A000` like `MMC3` instead of rotating `RF, R6, R7`).
//!    - **CHR banking (`$8000` bit `7` = `C` A12 invert `^ 4`, bit `5` = `K`
//!      full 1 KiB mode):**
//!      - `K == 0`: slots `(0,1)^inv = (R0 & $FE, R0 | 1)` (note Mesen2
//!        `Rambo1.h:108,120` uses `R0, R0+1` without masking bit 0; ares
//!        `tengen-80003x.cpp:109-110` masks `& $FE`, tracked in `U-1149`),
//!        `(2,3)^inv = (R1 & $FE, R1 | 1)`, `(4..7)^inv = R2..R5`.
//!      - `K == 1`: eight independent 1 KiB slots: `(0,1,2,3)^inv = R0, R8, R1,
//!        R9` and `(4,5,6,7)^inv = R2, R3, R4, R5`.
//!      - Recompute PRG/CHR mappings immediately on **both** `$8000` and `$8001`
//!        writes (hardware behaviour matching ares `tengen-80003x.cpp:64-68`;
//!        Mesen2 `Rambo1.h:126-133` only calls `UpdateState()` on `$8001`).
//!    - **Mirroring:** `$A000` bit `0`: `0` = V, `1` = H.
//!    - **Dual-mode IRQ (`$C000`, `$C001`, `$E000`, `$E001`, `single-source (Mesen2)` \[1], `U-1149`):**
//!      - `$C000`: 8-bit `irq_reload`.
//!      - `$C001`: `bit 0` selects mode (`0` = PPU `A12` rising edge filtered by
//!        `> 30` PPU dots in Mesen2 `Rambo1.h:169` / `A12Watcher.h:26-52`, `1` =
//!        CPU `M2 ÷ 4` prescaler), schedules `need_reload = true`, resets
//!        `cpu_div4 = 0` when entering cycle mode, and when switching from cycle
//!        mode (`1`) to A12 mode (`0`) arms `force_clock = true` so the next
//!        `÷4` tick executes the pending reload (*Skull & Crossbones*,
//!        `Rambo1.h:66-73,145-154`) \[1].
//!      - **Clock step (`Rambo1.h:75-92`):** If `need_reload`, load `irq_counter =
//!        irq_reload + (irq_reload <= 1 ? 1 : 2)` (*Hard Drivin'*) and clear
//!        `need_reload`; else if `irq_counter == 0`, load `irq_reload + 1`.
//!        Decrement `irq_counter`; when `irq_counter == 0 && irq_enabled`, arm
//!        `irq_delay = 2` M2 cycles (A12 mode) or `1` M2 cycle (CPU÷4 mode)
//!        before asserting `/IRQ`. `$E000` disables and clears `/IRQ`; `$E001`
//!        enables IRQ. `TopEmu` adopts Mesen2 as baseline and tracks silicon
//!        prescaler-17 / `| 1` findings in `U-1149`.
//!
//! 5. **Mapper 65 — Irem `H3001` (`single-source (Mesen2)` \[1], compare \[2]\[6], `U-1180`).**
//!    - **Registers (exact address decode in Mesen2 `IremH3001.h:49-78` and ares
//!      `irem-h3001.cpp:36-60`):**
//!      - `$8000`, `$A000`, `$C000`: three independent 8 KiB PRG-ROM banks at
//!        `$8000`, `$A000`, `$C000` (`$E000` fixed `-1`, max `512 KiB`; power-on
//!        banks `0`, `1`, `$FE`, `-1`, `IremH3001.h:20-25`). Note ares
//!        (`irem-h3001.cpp:25-60`) omits `$C000` and instead implements `$9000`
//!        bit 7 PRG swap mode (`U-1180`).
//!      - `$B000–$B007`: eight 1 KiB CHR-ROM banks (max `256 KiB`).
//!      - `$9001`: bit `7` selects mirroring (`0` = V, `1` = H; ares also
//!        decodes bit `6` = `1` as 1-screen A, tracked in `U-1180`).
//!      - **16-bit one-shot `M2` IRQ (`$9003–$9006`):** `$9005` = reload high
//!        byte, `$9006` = reload low byte (big-endian); `$9004` copies
//!        `irq_counter = irq_reload` and clears `/IRQ`; `$9003` sets
//!        `irq_enabled = (val & $80) != 0` and clears `/IRQ`. On each `M2`
//!        cycle while `irq_enabled == true`: decrement `irq_counter`; when it
//!        reaches `0`, assert `/IRQ` and stop (`irq_enabled = false` in Mesen2
//!        `IremH3001.h:39-46`; compare ares `irem-h3001.cpp:15-17` guarding
//!        `irqCounter != 0`). No PRG-RAM, no bus conflicts.
//!
//! 6. **Mapper 68 — `Sunsoft-4` (`consensus` \[1]\[2]\[6], `U-1181`).**
//!    - **Decode:** `$8000–$FFFF` masked by `$F000`; no IRQ, no bus conflicts
//!      (`Sunsoft4.h:106-146`, `sunsoft-4.cpp:59-74`) \[1]\[2].
//!    - **CHR & ROM nametables:** `$8000–$B000` select four 2 KiB CHR-ROM banks
//!      (max `512 KiB`). `$C000` and `$D000` set two 1 KiB nametable CHR-ROM
//!      banks with bit 7 forced high (`(val & $7F) | $80`, selecting from the
//!      upper `128 KiB` of a `256 KiB` CHR-ROM). `$E000` sets mirroring in bits
//!      `1..0` (`0` = V, `1` = H, `2` = 1A, `3` = 1B) and ROM-nametable enable
//!      in bit `4`: when `bit 4 == 1`, PPU reads in `$2000–$3EFF` route through
//!      the active mirroring quadrant select (`0` or `1`) into `CHR-ROM` bank
//!      `nt_reg[0..1]` instead of `CIRAM`, and PPU writes to `$2000–$3EFF` are
//!      ignored (unless CHR-RAM is present) (`Sunsoft4.h:17-36`,
//!      `sunsoft-4.cpp:86-112`) \[1]\[2].
//!    - **PRG & WRAM (`$F000`):** Bits `2..0` select 16 KiB internal PRG bank
//!      at `$8000–$BFFF` (`$C000–$FFFF` fixed to bank `7`, last internal bank);
//!      bit `4` enables `8 KiB` PRG-RAM/NVRAM at `$6000–$7FFF` (`0` = `OpenBus`,
//!      `1` = R/W).
//!    - **Submapper `1` (*Nantettatte!! Baseball* external `NTB-ROM`, `U-1181`):**
//!      When PRG-ROM exceeds `128 KiB` and `$F000` bit `3` == `0`, `$8000–$BFFF`
//!      maps the external sub-cartridge PRG bank (`0x08 | ((val & 7) % ext_pages)`)
//!      **only** while `licensing_timer > 0` (otherwise returns `OpenBus`).
//!      Writing `$6000–$7FFF` reloads `licensing_timer = 107_520` (`1024 * 105`)
//!      `M2` cycles, which decrements by `1` per `M2` cycle (`Sunsoft4.h:76-104,132-144`,
//!      `sunsoft-4.cpp:25-65`) \[1]\[2]. Note Mesen2 (`Sunsoft4.h:59-68`) omits
//!      `_licensingTimer` from savestates; `TopEmu` MUST persist `licensing_timer`
//!      in `NESC`.
//!
//! 7. **Mappers 70 & 152 — Bandai `74x161/161/32` (`consensus` \[2]\[6], Mesen2 hack rejected).**
//!    - Single register at `$8000–$FFFF` with **bitwise `AND` bus conflicts** on
//!      real PCBs (`bandai-74161.cpp:32-44`, `Bandai74161_7432.h:24-40`) \[1]\[2]\[6]:
//!      - Bits `6..4`: 16 KiB PRG-ROM bank at `$8000–$BFFF` (`$C000–$FFFF` fixed
//!        to last bank `-1`, max `128 KiB`).
//!      - Bits `3..0`: 8 KiB CHR-ROM bank at `$0000–$1FFF` (max `128 KiB`).
//!    - **Mirroring:**
//!      - **Mapper `70` (`BANDAI-74161`):** Hardwired H/V solder pads from
//!        header/correction; bit `7` is ignored. (`TopEmu` explicitly **rejects**
//!        Mesen2 `Bandai74161_7432.h:20,26-34`'s forced-Vertical and dynamic
//!        bit-7 heuristic hack; bad headers are handled via ADR-0015 hash
//!        corrections.)
//!      - **Mapper `152` (`BANDAI-74161A`):** Bit `7` selects 1-screen mirroring
//!        (`0` = 1-screen A, `1` = 1-screen B).
//!    - No PRG-RAM, no IRQ.
//!
//! 8. **Mapper 75 — Konami `VRC1` (`consensus` \[1]\[2]\[6]).**
//!    - Decode `addr & $F000`; no PRG-RAM, no IRQ, no bus conflicts
//!      (`VRC1.h:32-64`, `konami-vrc1.cpp:33-58`) \[1]\[2]:
//!      - `$8000`, `$A000`, `$C000`: three 8 KiB PRG-ROM banks (`$E000` fixed
//!        `-1`; 4-bit `128 KiB` on silicon, Mesen2 supports 8-bit oversize).
//!      - `$9000`: bit `0` = mirroring (`0` = V, `1` = H; ignored if 4-screen
//!        VRAM wired), bit `1` = `chr0` bit `4` (`$10`), bit `2` = `chr1` bit `4`.
//!      - `$E000`: `chr0` low nibble bits `3..0` (4 KiB CHR bank at `$0000–$0FFF`).
//!      - `$F000`: `chr1` low nibble bits `3..0` (4 KiB CHR bank at `$1000–$1FFF`;
//!        5-bit combined -> max `128 KiB` CHR).
//!
//! 9. **Mappers 79 & 113 — AVE `NINA-03`/`NINA-06` and HES multicart (`consensus` \[1]\[2]\[6]).**
//!    - **Decode:** `$4100–$5FFF` where `(addr & $E100) == $4100` (i.e., `A15=0`,
//!      `A14=1`, `A13=0`, `A8=1`); no PRG-RAM, no IRQ, **no bus conflicts**
//!      (`Nina03_06.h:12-35`, `ave-nina-06.cpp:31-36`) \[1]\[2].
//!    - **Mapper `79` (`NINA-03`/`NINA-06`):** `bit 3` selects 32 KiB PRG-ROM
//!      bank (`0..1`, max `64 KiB`); bits `2..0` select 8 KiB CHR-ROM bank
//!      (`0..7`, max `64 KiB`); hardwired H/V mirroring.
//!    - **Mapper `113` (`HES` / *Mindblower Pak*):** Bits `5..3` select 32 KiB
//!      PRG-ROM bank (`0..7`, max `256 KiB`); `(val & $07) | ((val >> 3) & $08)`
//!      selects 4-bit 8 KiB CHR-ROM bank (`0..15`, max `128 KiB`); `bit 7`
//!      selects mirroring (`0` = H, `1` = V) (`Nina03_06.h:25-30`) \[1]\[6].
//!
//! 10. **Mappers 80 & 207 — Taito `X1-005` and `X1-005A` (`consensus` / `single-source (Mesen2)` \[1]\[2]\[6], `U-1181`).**
//!     - **Decode:** Exact addresses `$7EF0–$7EFF` (pairs `$7EF6/7`..`$7EFE/F`
//!       mirror across odd/even); no IRQ, no bus conflicts (`TaitoX1005.h:18-100`,
//!       `taito-x1-005.cpp:28-84`) \[1]\[2].
//!     - **PRG banking:** `$7EFA/B`, `$7EFC/D`, `$7EFE/F` select three 8 KiB
//!       PRG-ROM banks (`$8000`, `$A000`, `$C000`; `$E000` fixed `-1`; 6-bit
//!       silicon max `512 KiB`, 8-bit oversize).
//!     - **CHR banking:** `$7EF0`/`$7EF1` select two 2 KiB CHR-ROM banks at
//!       `$0000–$07FF` and `$0800–$0FFF` (hardware ignores bit 0: `val & $FE`,
//!       matching ares `taito-x1-005.cpp:54,69-70`; note Mesen2 `TaitoX1005.h:51-61`
//!       omits `& $FE`, tracked in `U-1181`); `$7EF2–$7EF5` select four 1 KiB
//!       CHR-ROM banks at `$1000–$1FFF` (max `256 KiB` CHR on both; on M207
//!       bit 7 also drives mirroring).
//!     - **Mirroring:**
//!       - **Mapper `80` (`X1-005`):** `$7EF6`/`$7EF7` bit `0`: `0` = H, `1` = V.
//!       - **Mapper `207` (`X1-005A`, *Fudou Myouou Den*):** `$7EF6`/`$7EF7` is
//!         ignored; `$7EF0` bit `7` drives `CIRAM A10` for nametables `0` and
//!         `1` (`$2000–$27FF`, PPU `A11 == 0`) and `$7EF1` bit `7` drives
//!         `CIRAM A10` for nametables `2` and `3` (`$2800–$2FFF`, PPU `A11 == 1`)
//!         (`TaitoX1005.h:53-65`; note ares `taito-x1-005.cpp:80-81` has a bug
//!         indexing `address >> 12 & 1` instead of `A11`).
//!     - **128-byte internal RAM (`$7F00–$7FFF`):** Native `128 B` internal RAM
//!       mirrored twice across `$7F00–$7F7F` and `$7F80–$7FFF` (`addr & $7F`).
//!       Accessible (R/W) **only** when `$7EF8`/`$7EF9` holds exact magic key
//!       **`$A3`**; any other value disables `$7F00–$7FFF` (`OpenBus` on read,
//!       writes ignored) (`TaitoX1005.h:12,38-46,82-85`, `taito-x1-005.cpp:31-34,47-50,61`)
//!       \[1]\[2]. Battery-backed when `battery == true` (`128 B` `SaveKey` at
//!       aperture `$7F00`, length `$0100`, capacity `128 B`).
//!
//! 11. **Mappers 87 & 140 — Jaleco `JF-05..10` and `JF-11`/`JF-14` (`consensus` \[1]\[2]\[6]).**
//!     - **Decode:** Writes to `$6000–$7FFF` (no PRG-RAM, no IRQ, **no bus
//!       conflicts** because registers sit outside ROM space); hardwired H/V
//!       mirroring (`JalecoJfxx.h:11-31`, `JalecoJf11_14.h:8-24`,
//!       `jaleco-jf05.cpp:25-32`, `jaleco-jf11.cpp:34-46`) \[1]\[2].
//!     - **Mapper `87` (`JF-05..10`):** Fixed `16 KiB`/`32 KiB` PRG-ROM; 8 KiB
//!       CHR-ROM bank selected with **swapped low two bits**:
//!       `((value & $01) << 1) | ((value & $02) >> 1)` (max `32 KiB` CHR).
//!     - **Mapper `140` (`JF-11`/`JF-14`):** Bits `5..4` select 32 KiB PRG-ROM
//!       bank (`0..3`, max `128 KiB`); bits `3..0` select 8 KiB CHR-ROM bank
//!       (`0..15`, max `128 KiB`).
//!
//! 12. **Mappers 88 & 154 — Namco `3433`/`3443` and `3453` (`consensus` \[1]\[2]\[6], `U-1146`).**
//!     - Extend `Namco 108` / `DxROM` (Mapper `206` in `mod.rs` §6.13): 4-bit
//!       8 KiB PRG banks (`$8000=R6`, `$A000=R7`, `$C000=-2`, `$E000=-1`, max
//!       `128 KiB`), 2 KiB `R0`/`R1` at `$0000–$0FFF` (`& $3E`), four 1 KiB
//!       `R2–R5` at `$1000–$1FFF`, **no IRQ**, **no PRG-RAM**, no bus conflicts
//!       (`Namco108_88.h:5-19`, `Namco108_154.h:6-13`, `namco-118.cpp:47-100`)
//!       \[1]\[2].
//!     - **PPU `A12 -> CHR A16` split (`128 KiB` CHR-ROM):** Pattern table
//!       `$0000–$0FFF` (`PPU A12 == 0`) forces CHR bank bit `6` = `0` (`R0`/`R1`
//!       masked `& $3F`); pattern table `$1000–$1FFF` (`PPU A12 == 1`) forces
//!       CHR bank bit `6` = `1` (`R2–R5` `ORed` `| $40`) \[1]\[2].
//!     - **Mirroring:**
//!       - **Mapper `88` (`NAMCOT-3433`/`3443`):** Hardwired H/V solder pads.
//!       - **Mapper `154` (`NAMCOT-3453`, *Devil Man*):** Any write to
//!         `$8000–$FFFF` latches bit `6` (`value & $40`) to `CIRAM A10`
//!         (`0` = 1-screen A, `1` = 1-screen B) (`Namco108_154.h:9-13`,
//!         `namco-118.cpp:48,93-95`) \[1]\[2].
//!     - Register decode follows Mapper `206` (`$8000–$9FFF` mask `$E001` in
//!       ares/hardware vs `$8000–$FFFF` mask `$8001` in Mesen2; see `U-1146`).
//!
//! 13. **Mappers 93, 94, 184 — `Sunsoft-2`, `HVC-UN1ROM`, and `Sunsoft-1` (`consensus` / `hw-measured` \[1]\[2]\[6], `U-1181`).**
//!     - **Mapper `93` (`SUNSOFT-2` CHR-RAM, *Fantasy Zone* JP):** Writes to
//!       `$8000–$FFFF` select 16 KiB PRG-ROM bank at `$8000–$BFFF` in bits
//!       `6..4` (`(val >> 4) & 7`, `$C000` fixed `-1`, max `128 KiB`), and
//!       enable `8 KiB` `CHR-RAM` via `bit 0` (`1` = enabled, `0` = disabled /
//!       unmapped in Mesen2 `Sunsoft93.h:16-23`; omitted in ares `sunsoft-2.cpp:40-46`).
//!       Hardwired H/V mirroring; no PRG-RAM; no IRQ; real PCB has bus conflicts
//!       (omitted by both Mesen2 and ares; tracked in `U-1181`) \[1]\[2]\[6].
//!     - **Mapper `94` (`HVC-UN1ROM`, *Senjou no Ookami*):** Writes to
//!       `$8000–$FFFF` select 16 KiB PRG-ROM bank at `$8000–$BFFF` in **bits
//!       `4..2`** (`(val >> 2) & 7`, `$C000` fixed `-1`, max `128 KiB`); fixed
//!       `8 KiB` CHR-RAM; hardwired H/V mirroring; no PRG-RAM; no IRQ
//!       (`UnRom_94.h:10-23`, `hvc-uxrom.cpp:42-55`) \[1]\[2]. Bus conflicts
//!       follow submapper `1` (off) / `2` (AND) / `0` (off `Inferred`, `U-1143`).
//!     - **Mapper `184` (`SUNSOFT-1`, *Atlantis no Nazo* / *Wing of Madoola*):**
//!       Writes to `$6000–$7FFF` (no PRG-RAM, no bus conflicts) bank two 4 KiB
//!       CHR-ROM slots: `$0000–$0FFF = val & $07` (`L`), `$1000–$1FFF = ((val >> 4) & $03) | $04`
//!       (`H`, with bit `2` forced high on hardware, matching ares
//!       `sunsoft-1.cpp:28-32,57-60` and `NESdev` \[2]\[6]; note Mesen2
//!       `Sunsoft184.h:22` has a typo `0x80 | ((value >> 4) & 0x07)` that wraps
//!       bit 7 away on 32 KiB CHR-ROMs — tracked in `U-1181`). Fixed `32 KiB`
//!       PRG-ROM (or `16 KiB` mirrored), hardwired H/V mirroring, no IRQ.
//!
//! 14. **Mapper 210 — Namco `175` (submapper `1`) and `340` (submapper `2`) (`consensus` \[1]\[2]\[5], `U-1181`).**
//!     - Stripped-down `Namco 163` derivatives lacking expansion audio, IRQ,
//!       and CHR-RAM nametables; decode `addr & $F800`, no bus conflicts
//!       (`Namco163.h:45-50,79-85,204-273`, `namco-340.cpp:27-81`) \[1]\[2]\[5]:
//!       - `$8000–$B800` (stride `$0800`): eight 1 KiB CHR-ROM banks (max `256 KiB`).
//!       - `$E000`, `$E800`, `$F000`: three 6-bit 8 KiB PRG-ROM banks (CPU
//!         `$E000–$FFFF` fixed `-1`, max `512 KiB`).
//!     - **Submapper `1` (`NAMCOT-175`):** Hardwired H/V mirroring (`$E000` bits
//!       `7..6` ignored); **`2 KiB`** PRG-RAM/NVRAM mirrored 4× across
//!       `$6000–$7FFF` (`addr & $07FF`), gated by `$C000` bit `0`: `1` = R/W,
//!       `0` = Read-only in Mesen2 (`Namco163.h:47`) vs disabled/`OpenBus` in
//!       ares (`namco-340.cpp:31-35,50-53`) — adopt Mesen2 baseline (`U-1181`).
//!     - **Submapper `2` (`NAMCOT-340`):** **No** PRG-RAM (`$6000–$7FFF` returns
//!       `OpenBus`); `$E000` bits `7..6` select mirroring:
//!       - **Hardware / `NESdev` / ares (`namco-340.cpp:74-79`):** `0` = 1-screen A,
//!         `1` = Vertical, `2` = 1-screen B, `3` = Horizontal \[2]\[6].
//!       - **Mesen2 (`Namco163.h:254-259`):** `0` = 1-screen A, `1` = Vertical,
//!         `2` = Horizontal, `3` = 1-screen B (swaps codes `2` and `3`!).
//!       - `TopEmu` adopts the hardware/NESdev/ares table (`0=1A, 1=V, 2=1B, 3=H`)
//!         because two independent hardware-backed sources (`NESdev` + ares)
//!         corroborate it against Mesen2's apparent swap, and records hardware
//!         confirmation in `U-1181`.
//!     - **Submapper `0` (legacy iNES 1.0, `Inferred`):** Select `175` if
//!       `battery || prg_ram_bytes > 0 || prg_nvram_bytes > 0`, otherwise `340`,
//!       tagged `Inferred` (no runtime auto-mutation of board variant mid-run).
//!
//! 15. **Mapper 232 — Camerica `BF9096` Quattro & `Aladdin Deck Enhancer` (`consensus` \[1]\[2]\[5]).**
//!     - Two-level 16 KiB PRG banking inside four `64 KiB` outer blocks (`256 KiB`
//!       PRG-ROM), fixed `8 KiB` CHR-RAM, hardwired H/V mirroring, no PRG-RAM,
//!       no IRQ, **no bus conflicts** (`BF9096.h:14-44`, `camerica-bf909x.cpp:31-59`)
//!       \[1]\[2]\[5]:
//!       - `$8000–$BFFF`: selects 2-bit outer `64 KiB` block `outer`:
//!         - **Submapper `0` (`BF9096` standard Quattro):** `outer = (val >> 3) & $03`
//!           (bits `4..3`).
//!         - **Submapper `1` (`BF9096A` *Aladdin Deck Enhancer* / *Pegasus 4-in-1*):**
//!           outer bits swapped: `outer = ((val >> 4) & $01) | ((val >> 2) & $02)`
//!           (bit `4` -> `outer[0]`, bit `3` -> `outer[1]`).
//!       - `$C000–$FFFF`: selects 2-bit inner `16 KiB` page `inner = val & $03`.
//!       - Mapped banks: `$8000–$BFFF = (outer << 2) | inner`,
//!         `$C000–$FFFF = (outer << 2) | 3` (fixed last 16 KiB of active 64 KiB
//!         block; power-on `outer = 0, inner = 0` -> banks `0` and `3`).
//!
//! 16. **Mapper 148 — Tengen `800008` and Sachen `SA-008-A` (two independent documents \[15]\[16], except where noted; `U-3455`).**
//!     - **Circuit:** one `74LS161` latch on the CPU data bus and no other
//!       register \[16]. No PRG-RAM, no IRQ, no expansion sound: neither
//!       document describes any.
//!     - **Decode:** any CPU write to `$8000–$FFFF` loads the latch \[15]\[16].
//!     - **Data:** bit `3` selects the 32 KiB PRG-ROM bank at `$8000–$FFFF`
//!       (`0..1`, max `64 KiB`); bits `2..0` select the 8 KiB CHR-ROM bank at
//!       PPU `$0000–$1FFF` (`0..7`, max `64 KiB`); bits `7..4` are not
//!       connected \[15]\[16]. The bit layout is that of Mapper `79`; only the
//!       address of the latch differs \[15].
//!     - **Bus conflicts:** the PRG-ROM is not disabled during the write, so
//!       the latch receives the CPU value `AND` the ROM byte under the PRG bank
//!       that was selected before the write \[15]\[16]. `S-NES-BOARD` defines
//!       the `AND` rule. For `SA-008-A` only \[15] states the conflict.
//!     - **Mirroring:** solder pads select horizontal or vertical on `800008`
//!       (`single-source` \[16]). The latch has no mirroring bit, so the header
//!       decides on both boards.
//!     - **Bank wrap:** a bank number above the populated ROM wraps. *Tetris*
//!       has 32 KiB PRG-ROM, so its bit `3` has no effect \[16].
//!     - **`SA-008-A` address mask:** \[15] gives this board the mask `$E000`
//!       in place of `$8000` (`single-source`). Neither the header nor the ROM
//!       sizes tell the boards apart, so both use the wide decode (`U-3455`).
//!     - **Power and reset (model policy):** neither document specifies the
//!       power-on value. Start both banks at zero. An M2-only console reset
//!       leaves the latch alone. The two bank fields in `NESC` v13 preserve
//!       all four outputs, including bits unused by a smaller ROM.
//!
//! 17. **Mapper 185 — `CNROM` with CHR-ROM disable (`single-source` \[17], except where noted; `U-3456`).**
//!     - **Circuit:** the `CNROM` board, whose `74HC161` latch drives two chip
//!       select inputs of the CHR-ROM in place of its two highest address
//!       lines. The enabling level of each input is fixed when the ROM is made.
//!       No PRG-RAM, no IRQ, no expansion sound.
//!     - **Decode:** any CPU write to `$8000–$FFFF` loads the latch.
//!     - **Data:** bits `1..0` are the chip select value (`regs.chr[0]`). Bits
//!       `5..4` reach only two security diodes, which \[17] says need no
//!       emulation. The other bits are not connected.
//!     - **Enable value:** submapper `4`, `5`, `6` or `7` enables the CHR-ROM
//!       for the value `0`, `1`, `2` or `3`. Any other value disables it.
//!       Submapper `0`, and so every iNES 1.0 header, does not state the value:
//!       the loader refuses it and does not guess (`TopEmu policy`).
//!     - **Reads while disabled:** the CHR-ROM does not drive the bus. The PPU
//!       multiplexes the data lines with the low address byte, so that byte
//!       usually comes back, but real results vary. One board pulls `D0` high
//!       with a 10 kΩ resistor, and its program needs a value other than `$00`
//!       at PPU `$0000`. `TopEmu policy`: a read returns the low address byte
//!       with bit `0` set (`U-3456`).
//!     - **Bus conflicts:** always. The latch receives the CPU value `AND` the
//!       PRG-ROM byte.
//!     - **Banking:** none. PRG-ROM is 16 KiB, mirrored, or 32 KiB. CHR-ROM is
//!       8 KiB.
//!     - **Mirroring:** solder pads, so the header decides.
//!     - **Power-on latch:** not documented. The common cold policy applies
//!       (`0`), which enables the CHR-ROM on submapper `4` only.
//!
//! 18. **Mapper 13 — `NES-CPROM` (`consensus`: two documents \[18], except where noted).**
//!     - **Circuit:** one `74HC161` latch, one `74HC08` and one `74HC04`, with
//!       16 KiB of CHR-RAM. No PRG-RAM, no IRQ, no expansion sound.
//!     - **Decode:** any CPU write to `$8000–$FFFF` loads the latch.
//!     - **Data:** bits `1..0` select the 4 KiB CHR-RAM page at PPU
//!       `$1000–$1FFF` (`regs.chr[1]`). PPU `$0000–$0FFF` always shows page
//!       `0` (`regs.chr[0]` stays `0`). Bits `7..2` have no effect.
//!     - **Aliasing:** page `0` can appear in both halves. It is the same
//!       memory, so a write through one half is visible in the other.
//!     - **Bus conflicts:** always, with the `AND` rule of `S-NES-BOARD`.
//!     - **PRG-ROM:** 32 KiB, not banked.
//!     - **Mirroring:** wired on the board. The wiki page gives vertical
//!       (`single-source`). The header decides, and vertical is the default
//!       when a file does not state it.
//!     - **Old headers:** iNES 1.0 and UNIF cannot state the CHR-RAM size. The
//!       loader infers 16 KiB. A NES 2.0 header must state 16 KiB. The UNIF
//!       board name is `*-CPROM`.
//!     - **Power-on:** not documented. The common cold policy applies (latch
//!       `0`, zero-filled CHR-RAM).
//!
//! 19. **Mapper 89 — Sunsoft-2 on the Sunsoft-3 board (two documents \[19], except where noted).**
//!     - **Circuit:** the IC of Mapper `93`, equivalent to one octal latch and
//!       four `OR` gates. The board connects its CHR lines to a CHR-ROM of up
//!       to 128 KiB. No PRG-RAM, no IRQ, no expansion sound.
//!     - **Decode:** any CPU write to `$8000–$FFFF` loads the latch.
//!     - **Data:** bits `6..4` select the 16 KiB PRG-ROM bank at `$8000–$BFFF`
//!       (`regs.prg[0]`). Bits `2..0` drive CHR `A15..A13` and bit `7` drives
//!       CHR `A16`, so the 8 KiB CHR-ROM bank is bit `7` × 8 + bits `2..0`
//!       (`regs.chr[0]`). The mapper page shows only a split field; the bit
//!       order comes from the pinout (`single-source`).
//!     - **Fixed bank:** the `OR` gates force the PRG lines high while CPU
//!       `A14` is high, so `$C000–$FFFF` shows the last 16 KiB.
//!     - **Mirroring:** bit `3` drives CIRAM `A10`: `0` selects the low
//!       nametable page, `1` the high page.
//!     - **Bus conflicts:** always. The ROM byte is the one under the bank that
//!       was selected before the write.
//!     - **Bank wrap:** a bank number above the populated ROM wraps
//!       (`TopEmu policy`).
//!     - **Power-on latch:** not documented. The common cold policy applies
//!       (`0`), which selects the low nametable page.
//!
//! 20. **Mapper 97 — Irem TAM-S1 (two documents and a chip study \[20], except where noted).**
//!     - **Circuit:** one IC. The only known cartridge has 256 KiB PRG-ROM and
//!       8 KiB CHR-RAM. No PRG-RAM, no IRQ, no expansion sound.
//!     - **Decode:** a CPU write to `$8000–$BFFF` loads the latch
//!       (`hw-measured`). A write to `$C000–$FFFF` has no effect.
//!     - **Data:** bits `3..0` select the 16 KiB PRG-ROM bank at `$C000–$FFFF`
//!       (`regs.prg[0]`). Bit `7` selects the mirroring. The mapper page gives
//!       the bank five bits, and the IC has five. The board ties the fifth
//!       input to ground and leaves its output open (`hw-measured`), so bit `4`
//!       has no effect. Bits `6..5` are not connected to the CPU.
//!     - **Fixed bank:** `$8000–$BFFF` shows the last 16 KiB. The IC inverts
//!       CPU `A14` before it forces the PRG lines high.
//!     - **Mirroring:** `0` is horizontal (CIRAM `A10` = PPU `A11`), `1` is
//!       vertical (CIRAM `A10` = PPU `A10`).
//!     - **Bus conflicts:** none. The IC disables the ROM during a write to the
//!       register range (`hw-measured`).
//!     - **Bank wrap:** a bank number above the populated ROM wraps
//!       (`TopEmu policy`).
//!     - **Power-on latch:** not documented. The common cold policy applies
//!       (`0`), which selects bank `0` and horizontal mirroring.
//!
//! 21. **Mappers 37 & 47 — Nintendo MMC3 multicarts (`single-source` \[21] for `37`, two independent documents \[21]\[23] for `47`, except where noted; `U-3462`).**
//!     - **Circuit:** an MMC3 and one `74HC161` latch between the MMC3 and the
//!       ROM address pins. `37` also has a `74HC00`; the page infers its logic
//!       from the traces and from test pads \[21]. PRG-ROM and CHR-ROM are
//!       256 KiB each, and the loader accepts only that size. There is no
//!       PRG-RAM.
//!     - **Outer latch (`$6000–$7FFF`, write only):** the MMC3 PRG-RAM pins
//!       select the latch, so a write counts only while `$A001` bit `7` is `1`
//!       and bit `6` is `0`. Reads return open bus, also when the MMC3 enables
//!       PRG-RAM \[21]. The `47` page states only the write rule, and the same
//!       read rule is used there (`TopEmu policy`, from the same circuit).
//!       `Registers::outer` holds the latch.
//!     - **Mapper `37`, data bits `2..0` (`Q2 Q1 Q0`):** PRG A16 =
//!       (`Q0` AND `Q1`) OR (`Q2` AND MMC3 PRG A16). PRG A17 = CHR A17 = `Q2`
//!       \[21]:
//!
//!       ```text
//!       Value     PRG-ROM window     CHR-ROM window
//!       0, 1, 2   $00000-$0FFFF      $00000-$1FFFF
//!       3         $10000-$1FFFF      $00000-$1FFFF
//!       4, 5, 6   $20000-$3FFFF      $20000-$3FFFF
//!       7         $30000-$3FFFF      $20000-$3FFFF
//!       ```
//!
//!     - **Mapper `47`, data bit `0`:** PRG A17 = CHR A17 = the bit, which
//!       gives two blocks of 128 KiB PRG-ROM and 128 KiB CHR-ROM \[21]\[23].
//!     - The remaining data bits are not connected. The MMC3 outputs that the
//!       latch replaces (PRG A17–A18 and CHR A17) have no effect. The latch
//!       also moves the two MMC3 banks that are fixed, so each block has its
//!       own vectors.
//!     - **`$8000–$FFFF`:** a standard MMC3, with its IRQ and its H/V mirroring
//!       register \[21]. No bus conflicts. The MMC3 revision is not documented;
//!       the Sharp `MMC3B` behaviour of `118` and `119` applies
//!       (`TopEmu policy`, `U-1141`).
//!     - **Reset:** on `37` the lockout chip's reset line clears the latch
//!       \[21]. The reset button of a front-loading console restarts both
//!       lockout chips \[21], so a console reset clears the latch. A console
//!       without a lockout chip would keep it until power-off \[21]. The board
//!       does not know the console, and the cartridge was sold for the
//!       front-loader, so every profile clears it (`TopEmu policy`). On `47`
//!       no document describes the clear input; the latch keeps its value
//!       (`U-3462`).
//!     - **Power-on latch:** `0` on `37`, because the lockout chip holds its
//!       clear input \[21]. On `47` the common cold policy gives `0`.
//!
//! 22. **Mapper 76 — Namcot `3446` (`single-source` \[22]).**
//!     - **Circuit:** a Namco 108 (Mapper `206`) with other CHR wiring. The
//!       chip receives PPU A11 on its A10 input, PPU A12 on its A11 input and
//!       +5 V on its A12 input. Its CHR A10–A15 outputs drive ROM A11–A16, and
//!       PPU A10 drives ROM A10 \[22].
//!     - **Decode:** mask `$E001`. `$8000` bits `2..0` select a register and
//!       `$8001` writes it. Writes to `$A000–$FFFF` have no effect
//!       (`U-1146`).
//!     - **CHR:** `R2`, `R3`, `R4` and `R5` (6 bits) select 2 KiB banks at PPU
//!       `$0000`, `$0800`, `$1000` and `$1800`, max 128 KiB. `R0` and `R1`
//!       exist in the chip but are never output, because its A12 input stays
//!       high.
//!     - **PRG:** `R6` at `$8000` and `R7` at `$A000` (4 bits); the last two
//!       8 KiB banks are fixed at `$C000`, max 128 KiB.
//!     - No IRQ, no PRG-RAM, no bus conflicts \[22]. The page of `76` does not
//!       name a mirroring source; the chip has none, so solder pads decide, as
//!       on `206`. A bank number above the populated ROM wraps. The common cold
//!       policy sets the registers to `0`.
//!
//! 23. **Mapper 95 — Namcot `3425` (`single-source` \[22]).**
//!     - **Circuit:** a Namco 108 board whose CHR A15 output drives CIRAM A10
//!       in place of a mirroring pad \[22]. Registers, decode and PRG layout
//!       are those of item 22.
//!     - **CHR:** `R0` and `R1` select 2 KiB banks at PPU `$0000` and `$0800`
//!       (bit `0` ignored); `R2` to `R5` select 1 KiB banks at `$1000–$1FFF`.
//!     - **Nametables:** the chip keeps decoding PPU A10–A12 during nametable
//!       accesses. Bit `5` of `R0` selects the CIRAM page at `$2000–$27FF` and
//!       bit `5` of `R1` the page at `$2800–$2FFF`, so only one-screen and
//!       horizontal arrangements exist. PPU A12 is high at `$3000–$3EFF`, so
//!       bit `5` of `R2` to `R5` selects the page there: that range is not a
//!       mirror of `$2000–$2EFF` on this board. The page's address formula
//!       covers it \[22].
//!     - **CHR size:** the released board has 32 KiB CHR-ROM. The page allows
//!       64 KiB, where bit `5` is also ROM A15; the loader accepts both.
//!     - No IRQ, no PRG-RAM, no bus conflicts \[22]. The header's mirroring bit
//!       has no effect. The common cold policy sets the registers to `0`,
//!       which selects CIRAM page A everywhere.
//!
//! 24. **Mapper 77 — discrete board with nametables in cartridge RAM (`single-source` \[24], except where noted; `U-3467`).**
//!     - **Circuit:** two `74161` latches, a `74138` decoder and a `74x21` gate.
//!       The board has PRG-ROM, CHR-ROM and 8 KiB of RAM on the PPU bus. No
//!       PRG-RAM, no IRQ, no expansion sound. One released game uses it.
//!     - **Decode:** any CPU write to `$8000–$FFFF` loads both latches.
//!     - **Data:** bits `3..0` select the 32 KiB PRG-ROM bank (`regs.prg[0]`).
//!       Bits `7..4` select the 2 KiB CHR-ROM bank (`regs.chr[0]`).
//!     - **Bus conflicts:** yes. The latch takes the CPU byte `AND` the ROM
//!       byte (`AND` is the model of item 16).
//!     - **PPU map:** the `74138` divides the PPU space into 2 KiB regions.
//!
//!       ```text
//!       $0000-$07FF  CHR-ROM, switched
//!       $0800-$1FFF  cartridge RAM $0800-$1FFF
//!       $2000-$27FF  cartridge RAM $0000-$07FF
//!       $2800-$2FFF  console RAM, 2 KiB
//!       $3000-$3EFF  nothing
//!       ```
//!
//!       The RAM takes PPU `A12..A0`, which gives the bank order on the page.
//!     - **Nametables:** four different pages. The console RAM shows its two
//!       pages at `$2800` and `$2C00`, so CIRAM `A10` is PPU `A10`. The page
//!       implies this: it calls `$0800–$2FFF` 10 KiB of RAM. The mirroring
//!       bits of a header have no effect.
//!     - **Open area:** the page calls `$3000–$3FFF` open bus, so there is no
//!       copy of the nametables there. A read returns the low address byte,
//!       because the PPU multiplexes it with the data (item 17, `U-3467`). The
//!       palette is inside the PPU and does not change.
//!     - **Memory (`TopEmu policy`):** a NES 2.0 header must declare 8 KiB of
//!       CHR-RAM next to the CHR-ROM. iNES 1.0 cannot, so it is inferred. The
//!       latches allow 512 KiB PRG-ROM and 32 KiB CHR-ROM.
//!     - **Bank wrap:** a bank number above the populated ROM wraps
//!       (`TopEmu policy`).
//!     - **Power-on latch:** not documented. The common cold policy applies
//!       (`0`).
//!
//! ## 4. `loader.rs` geometry, submapper, and UNIF validation rules (`TopEmu policy` \[10])
//!
//! Stage 2 implementation (`#848`) extends `crates/top-cart/src/nes/loader.rs`
//! (`validate_mapper`, `default_mirroring`, `default_bus_conflicts`, `unif_board`,
//! `memory_aperture`, `validate_geometry`, `validate_chr`) with the exact rules
//! below:
//!
//! ```text
//! Mapper  Submappers  PRG (min/unit/max KiB)  CHR (unit/max KiB/reqROM)  PRG mem aperture & max   Default mirroring / BC
//! 16      0, 4, 5     32 / 16 / 256           1 / 256 / true             5,0: $6000/$2000 256B*   MapperControlled / false
//!                                                                        4: none                  (sub 0: Inferred)
//! 159     0           32 / 16 / 256           1 / 256 / true             $6000/$2000 128B*        MapperControlled / false
//! 153     0           512 / 16 / 512          8 / 0 / false (8K CRAM)    $6000/$2000 8 KiB        MapperControlled / false
//! 118     0           32 / 8 / 512            1 / 128 / false            $6000/$2000 8 KiB        MapperControlled / false
//! 119     0           32 / 8 / 512            1 / 64 / true (+8K CRAM)   none                     MapperControlled / false
//! 180     0, 1, 2     32 / 16 / 4096          8 / 8 / false              none                     Fixed(H/V) / sub 2=true
//! 78      0, 1, 3     32 / 16 / 128           8 / 128 / true             none                     MapperControlled / true
//! 28      0           32 / 16 / 8192          8 / 32 / false (up to 32K) none                     MapperControlled / false
//! 18      0           32 / 8 / 2048           1 / 256 / false            $6000/$2000 8 KiB        MapperControlled / false
//! 32      0, 1        32 / 8 / 256            1 / 256 / false            $6000/$2000 8 KiB        0:MC; 1:Fixed(1A) / false
//! 33      0           32 / 8 / 512            1 / 512 / true             none                     MapperControlled / false
//! 48      0, 1        32 / 8 / 512            1 / 512 / true             none                     MapperControlled / false
//! 64      0           32 / 8 / 2048           1 / 256 / true             none                     MapperControlled / false
//! 65      0           32 / 8 / 512            1 / 256 / true             none                     MapperControlled / false
//! 68      0, 1        32 / 16 / 256           2 / 512 / false            $6000/$2000 8 KiB        MapperControlled / false
//! 70      0           32 / 16 / 128           8 / 128 / true             none                     Fixed(H/V) / true
//! 152     0           32 / 16 / 128           8 / 128 / true             none                     MapperControlled / true
//! 75      0           32 / 8 / 2048           4 / 128 / false            none                     MapperControlled / false
//! 79      0           32 / 32 / 64            8 / 64 / true              none                     Fixed(H/V) / false
//! 113     0           32 / 32 / 256           8 / 128 / true             none                     MapperControlled / false
//! 148     0           32 / 32 / 64            8 / 64 / true              none                     Fixed(H/V) / true
//! 185     4, 5, 6, 7  16 / 16 / 32            8 / 8 / true               none                     Fixed(H/V) / true
//! 13      0           32 / 32 / 32            8 / 0 / false (16K CRAM)   none                     Fixed(H/V) / true
//! 89      0           32 / 16 / 128           8 / 128 / true             none                     MapperControlled / true
//! 97      0           32 / 16 / 256           8 / 0 / false (8K CRAM)    none                     MapperControlled / false
//! 77      0           32 / 32 / 512           8 / 32 / true (+8K CRAM)   none                     Fixed (hint unused) / true
//! 80      0           32 / 8 / 512            1 / 256 / true             $7F00/$0100 128 B        MapperControlled / false
//! 207     0           32 / 8 / 512            1 / 256 / true             $7F00/$0100 128 B        MapperControlled / false
//! 87      0           16 / 16 / 32            8 / 32 / true              none                     Fixed(H/V) / false
//! 140     0           32 / 32 / 128           8 / 128 / true             none                     Fixed(H/V) / false
//! 88      0           32 / 8 / 128            1 / 128 / true             none                     Fixed(H/V) / false
//! 154     0           32 / 8 / 128            1 / 128 / true             none                     MapperControlled / false
//! 37      0           256 / 256 / 256         256 / 256 / true           none                     MapperControlled / false
//! 47      0           256 / 256 / 256         256 / 256 / true           none                     MapperControlled / false
//! 76      0           32 / 8 / 128            2 / 128 / true             none                     Fixed(H/V) / false
//! 95      0           32 / 8 / 128            1 / 64 / true              none                     MapperControlled / false
//! 93      0           32 / 16 / 128           8 / 0 / false (8K CRAM)    none                     Fixed(H/V) / true(U-1181)
//! 94      0, 1, 2     32 / 16 / 128           8 / 0 / false (8K CRAM)    none                     Fixed(H/V) / sub 2=true
//! 184     0           16 / 16 / 32            4 / 32 / true              none                     Fixed(H/V) / false
//! 210     0, 1, 2     32 / 8 / 512            1 / 256 / true             1: $6000/$2000 2 KiB     1:Fixed(H/V); 2:MC / false
//!                                                                        2: none                  (sub 0: Inferred)
//! 232     0, 1        64 / 64 / 256           8 / 0 / false (8K CRAM)    none                     Fixed(H/V) / false
//! ```
//!
//! (`*` On Mappers `16.5`/`16.0` and `159`, `prg_nvram_bytes` stores serial
//! EEPROM size (`0` or `256` B for `16.5`, `256` B default for `16.0`, `128` B
//! for `159`); volatile `prg_ram_bytes` must be `0`. On `119` (`TQROM`),
//! `validate_chr` MUST allow simultaneous `chr_rom > 0` (`<= 64 KiB`) and
//! `chr_ram_bytes == 8 KiB`, relaxing the current `chr != 0 && memory != 0`
//! exclusion in `crates/top-cart/src/nes/loader.rs:852` specifically for Mapper `119`. On `28`
//! (`Action 53`), `chr_ram_bytes` may be `8`, `16`, or `32 KiB`. On `80`/`207`,
//! legacy iNES 1.0 defaults `128 B` internal RAM (`Inferred`), battery-backed
//! if byte 6 bit 1 is set. On `153`, legacy iNES 1.0 defaults `8 KiB`
//! `prg_nvram_bytes` (`Inferred`).)
//!
//! **UNIF `MAPR` additions for `crates/top-cart/src/nes/loader.rs:688-757`:**
//! `BANDAI-FCG-1`/`BANDAI-FCG-2` -> `16.4`, `BANDAI-LZ93D50` -> `16.5`,
//! `BANDAI-FCG-3` -> `153.0`, `BANDAI-74*161/161/32` -> `70.0`,
//! `BANDAI-74*161/161/32A` -> `152.0`, `IREM-G101` -> `32.0`,
//! `IREM-G101A` -> `32.1`, `IREM-H3001` -> `65.0`, `IREM-IF-12` -> `78.3`,
//! `JALECO-JF-05`..`JF-10` -> `87.0`, `JALECO-JF-11`/`JF-14` -> `140.0`,
//! `JALECO-JF-16` -> `78.1`, `JALECO-JF-23`..`JF-40` -> `18.0`,
//! `TAITO-TC0190` -> `33.0`, `TAITO-TC0690` -> `48.0`, `TAITO-X1-005` -> `80.0`,
//! `TAITO-X1-005A` -> `207.0`, `TENGEN-800032` -> `64.0`, `SUNSOFT-1` -> `184.0`,
//! `SUNSOFT-2` -> `93.0` (when CHR-RAM), `SUNSOFT-4` -> `68.0`,
//! `KONAMI-VRC-1` -> `75.0`, `AVE-NINA-03`/`AVE-NINA-06` -> `79.0`,
//! `NAMCO-3433`/`NAMCO-3443` -> `88.0`, `NAMCO-3453` -> `154.0`,
//! `NAMCO-175` -> `210.1`, `NAMCO-340` -> `210.2`, `HVC-UN1ROM` -> `94.0`,
//! `HVC-UNROMA` -> `180.0`, `CAMERICA-BF9096` -> `232.0`,
//! `CAMERICA-BF9096A` -> `232.1`, `ACTION53` -> `28.0`,
//! `UNL-Sachen-8259A`/`B`/`C`/`D` -> `141.0`/`138.0`/`139.0`/`137.0`,
//! `UNL-Sachen-74LS374N` -> `150.0`,
//! `UNL-8237`/`UNL-8237A` -> `215.0`/`215.1`. (`NES-TKSROM`,
//! `NES-TLSROM`, and `NES-TQROM` are already mapped in
//! `crates/top-cart/src/nes/loader.rs:692-693`.)
//!
//! ## 5. `NESC` savestate fields (append-only `ADR-0029` §7.2 \[12])
//!
//! Every tier-2 board variant adds a tagged variant inside the `NESC` chunk
//! (bumping `NESC` chunk version or behaviour epoch per `AGENTS.md`, updating
//! `schema.lock`, and keeping all existing non-NES identities byte-identical):
//!
//! - **Bandai FCG (`16`, `153`, `159`):** `chr_regs: [u8; 8]`, `prg_page: u8`,
//!   `prg_outer: u8` (`153`), `mirroring: u8`, `ram_enabled: bool` (`153`),
//!   `irq_enabled: bool`, `irq_counter: u16`, `irq_latch: u16`, `irq_asserted: bool`,
//!   optional `eeprom::Serial` (`crates/top-cart/src/eeprom.rs:176-197`) +
//!   keyed `128 B` / `256 B` EEPROM `MemBlock` or `8 KiB` PRG-RAM `MemBlock` +
//!   dirty bitmask \[1]\[12]\[13].
//! - **MMC3 variants (`118`, `119`):** Reuse `MMC3` state (`bank_select`,
//!   `prg_mode`, `chr_mode`, `regs: [u8; 8]`, `mirroring`, `wram_ctl`,
//!   `a12_low_m2`, `irq_latch`, `irq_counter`, `irq_reload`, `irq_enabled`,
//!   `irq_asserted`) plus keyed `8 KiB` PRG-RAM (`118` if present) or `8 KiB`
//!   CHR-RAM (`119`) `MemBlock`.
//! - **Simple discrete latches (`70`, `78`, `79`, `87`, `93`, `94`, `113`,
//!   `140`, `148`, `152`, `180`, `184`, `232`):** Latched `prg_bank: u8`,
//!   `prg_outer: u8` (`232`), `chr_bank: u8` (or `[u8; 2]` for `184`),
//!   `chr_ram_enabled: bool` (`93`), `mirroring: u8` (`78`, `113`, `152`), plus
//!   keyed `8 KiB` CHR-RAM `MemBlock` when present.
//! - **`Action 53` (`28`):** `selected_reg: u8`, `regs: [u8; 4]`,
//!   `mirroring_bit: u8`, plus keyed `8–32 KiB` CHR-RAM `MemBlock`.
//! - **`SS 88006` (`18`):** `prg_banks: [u8; 3]`, `chr_banks: [u8; 8]`,
//!   `mirroring: u8`, `irq_reload: [u8; 4]`, `irq_counter: u16`,
//!   `irq_size: u8`, `irq_enabled: bool`, `irq_asserted: bool`, plus optional
//!   keyed `8 KiB` PRG-RAM `MemBlock`.
//! - **`Irem G-101` (`32`):** `prg_banks: [u8; 2]`, `prg_mode: u8`,
//!   `chr_banks: [u8; 8]`, `mirroring: u8`, plus optional `8 KiB` PRG-RAM.
//! - **`TC0190` / `TC0690` (`33`, `48`):** `prg_banks: [u8; 2]`,
//!   `chr_banks: [u8; 6]`, `mirroring: u8`; `48` adds `a12_low_m2: u64`,
//!   `irq_latch: u8`, `irq_counter: u8`, `irq_reload: bool`, `irq_enabled: bool`,
//!   `irq_delay: u8`, `irq_asserted: bool`.
//! - **`RAMBO-1` (`64`):** `cmd: u8`, `regs: [u8; 16]`, `mirroring: u8`,
//!   `a12_last_dot: u32`, `a12_low_dots: u32`, `irq_cycle_mode: bool`,
//!   `cpu_div4: u8`, `force_clock: bool`, `irq_latch: u8`, `irq_counter: u8`,
//!   `need_reload: bool`, `irq_enabled: bool`, `irq_delay: u8`, `irq_asserted: bool`.
//! - **`Irem H3001` (`65`):** `prg_banks: [u8; 3]`, `chr_banks: [u8; 8]`,
//!   `mirroring: u8`, `irq_reload: u16`, `irq_counter: u16`, `irq_enabled: bool`,
//!   `irq_asserted: bool`.
//! - **`Sunsoft-4` (`68`):** `chr_banks: [u8; 4]`, `nt_regs: [u8; 2]`,
//!   `use_rom_nt: bool`, `mirroring: u8`, `prg_bank: u8`, `prg_ram_enabled: bool`,
//!   `using_ext_rom: bool`, `ext_page: u8`, `licensing_timer: u32`, plus
//!   optional keyed `8 KiB` PRG-RAM `MemBlock`.
//! - **`Konami VRC1` (`75`):** `prg_banks: [u8; 3]`, `chr_banks: [u8; 2]`,
//!   `mirroring: u8`.
//! - **`Taito X1-005` / `X1-005A` (`80`, `207`):** `prg_banks: [u8; 3]`,
//!   `chr_banks: [u8; 6]`, `mirroring: u8`, `nt_bits: [u8; 2]` (`207`),
//!   `ram_permission: u8`, plus keyed `128 B` internal RAM `MemBlock`.
//! - **`Namco 3433`/`3453` (`88`, `154`):** `bank_select: u8`, `regs: [u8; 8]`,
//!   `mirroring: u8` (`154`).
//! - **`Namco 175`/`340` (`210`):** `prg_banks: [u8; 3]`, `chr_banks: [u8; 8]`,
//!   `mirroring: u8` (`340`), `ram_enable: u8` (`175`), plus keyed `2 KiB`
//!   PRG-RAM `MemBlock` (`175`).
//!
//! ## 6. Verification test ROMs (`corpus/testroms/nes.sha256` \[9])
//!
//! Stage 2 (`#848`) verifies the four pinned tier-2 `Holy Mapperel` v0.02
//! families (`holy-mapperel-bin-0.02.7z` SHA-256
//! `70f85671e21f293599baebb662faeb06a4c04e9c9ceb283d96d4197f09e4ce7a`) plus
//! authored per-board unit tests covering EEPROM `X24C01`/`X24C02` line
//! transitions, every IRQ edge, ROM nametables, and `loader.rs` geometry:
//!
//! - **Mapper `118` (`TxSROM`):** `M118_P128K_C64K.nes`
//!   (`a8439589f83ae14c66c53dbfea3b139c6b9dd7f22b44ec24108b0655e0979cfd`,
//!   `corpus/testroms/nes.sha256:12`).
//! - **Mapper `180` (`HVC-UNROM` inverted):** `M180_P128K_CR8K_H.nes`
//!   (`211c02ee86c90992fd89404874fa81c0c6c2091b98e81498275e7981d721521b`,
//!   `corpus/testroms/nes.sha256:15`) and `M180_P128K_H.nes`
//!   (`2ebb89ca58dab86a1898689397224e0ad30fd9d4b2f3c63ea6500ad3b43c489f`,
//!   `corpus/testroms/nes.sha256:16`).
//! - **Mapper `28` (`Action 53`):** `M28_P512K.nes`
//!   (`6b0c4fb33dda383f4fd81320e60b4959415f2cdce92f9c7aebbf071e3dc6ec02`,
//!   `corpus/testroms/nes.sha256:29`) and `M28_P512K_CR32K.nes`
//!   (`d06782c2a893049aad4832e914f0d921e3cd2af8ccf644f51ff76590c6f1ee49`,
//!   `corpus/testroms/nes.sha256:30`).
//! - **Mapper `78.3` (`Holy Diver`):** `M78.3_P128K_C64K.nes`
//!   (`459f50efc839872599091e3b66c48b972716df773342b42f4f6e0cbd94c232f0`,
//!   `corpus/testroms/nes.sha256:43`).
//!
//! # Known unknowns
//!
//! - `U-1148` (`docs/unknowns/U-1148-nes-bandai-fcg-eeprom-and-irq-edges.md`): Bandai FCG `$800D` bit-7 `OE` gating, `X24C01` MSB-first vs LSB-first save layout, `M2` IRQ wrap vs auto-stop, `$6000–$7FFF` open-bus mask, and Mapper `153` outer `PRG A18` muxing.
//! - `U-1149` (`docs/unknowns/U-1149-nes-taito-tc0690-and-rambo1-irq-timing.md`): Taito `TC0690` (`48`) exact `M2` IRQ delay (`6` vs `22`), `$C000` `+1`/ack revisions, and Tengen `RAMBO-1` (`64`) `$C001` reload/prescaler quirk, mode-switch clock, and `K=0` `R0`/`R1` bit-0 masking.
//! - `U-1180` (`docs/unknowns/U-1180-nes-ss88006-and-h3001-irq-and-wram-edges.md`): Jaleco `SS 88006` (`18`) IRQ wrap vs reload and `$9002` WRAM gating, plus Irem `H3001` (`65`) `$9000` PRG mode, `$9001` bit-6 mirroring, and counter stop semantics.
//! - `U-1181` (`docs/unknowns/U-1181-nes-namco-taito-sunsoft-tier2-divergences.md`): `Namco 340` (`210.2`) `$E000` mirroring codes `2`/`3`, `Namco 175` (`210.1`) `$C000` RAM disable, `Sunsoft-4` (`68`) NTB timer duration, `X1-005` (`80`/`207`) bit-0 masking, `Sunsoft-1` (`184`) `H|4` vs `|0x80`, `Sunsoft-2` (`93`) bus conflicts, `Action 53` (`28`) power-on outer bank, and `TxSROM` (`118`) live `$8000.7` mirroring switch.
//! - `U-3455` (`docs/unknowns/U-3455-nes-sachen-sa-008-a-latch-decode.md`): Sachen `SA-008-A` (`148`) latch address decode, `$E000` mask against the whole `$8000–$FFFF` range.
//! - `U-3456` (`docs/unknowns/U-3456-nes-cnrom-disabled-chr-read.md`): value of a pattern-table read while the CHR-ROM of Mapper `185` is disabled.
//! - `U-3462` (`docs/unknowns/U-3462-nes-qj-outer-latch-reset.md`): Nintendo `NES-QJ` (`47`) outer latch, whether a console reset clears it.
//! - `U-3467` (`docs/unknowns/U-3467-nes-mapper-77-open-nametable-area.md`): value of a PPU read at `$3000–$3EFF` on Mapper `77`.
//!
//! # References
//!
//! 1. **Mesen2** (`SourMesen`), <https://github.com/SourMesen/Mesen2>, pinned commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2` (M-NES behavioural reference):
//!    - `Core/NES/MapperFactory.cpp:303-504` (tier-2 mapper dispatch table)
//!    - `Core/NES/Mappers/Bandai/BandaiFcg.h:12-240`, `BaseEeprom24C0X.h:8-69`, `Eeprom24C01.h:9-128`, `Eeprom24C02.h:9-145`, `Bandai74161_7432.h:6-54`
//!    - `Core/NES/Mappers/Nintendo/TxSRom.h:6-42`, `UnRom_94.h:5-24`, `UnRom_180.h:5-22`, `MMC3.h:250-336`, `Core/NES/Mappers/Mmc3Variants/MMC3_ChrRam.h:5-38`, `Core/NES/Mappers/A12Watcher.h:15-55`
//!    - `Core/NES/Mappers/Homebrew/Action53.h:6-92`, `Core/NES/Mappers/Jaleco/JalecoJf16.h:5-31`, `JalecoSs88006.h:7-156`, `JalecoJfxx.h:5-37`, `JalecoJf11_14.h:5-25`
//!    - `Core/NES/Mappers/Irem/IremG101.h:5-77`, `IremH3001.h:7-81`
//!    - `Core/NES/Mappers/Taito/TaitoTc0190.h:5-40`, `TaitoTc0690.h:7-94`, `TaitoX1005.h:5-114`
//!    - `Core/NES/Mappers/Tengen/Rambo1.h:9-178`, `Core/NES/Mappers/Sunsoft/Sunsoft4.h:7-148`, `Sunsoft93.h:5-25`, `Sunsoft184.h:5-25`
//!    - `Core/NES/Mappers/Konami/VRC1.h:5-65`, `Core/NES/Mappers/Unlicensed/Nina03_06.h:5-41`, `Core/NES/Mappers/Namco/Namco108.h:6-29`, `Namco108_88.h:5-20`, `Namco108_154.h:6-14`, `Namco163.h:16-284`, `Core/NES/Mappers/Codemasters/BF9096.h:5-52`
//! 2. **ares** (ares-emulator), <https://github.com/ares-emulator/ares>, pinned commit `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558` (comparison emulator):
//!    - `mia/medium/famicom.cpp:307-768` (iNES/NES 2.0 tier-2 board & submapper routing)
//!    - `ares/component/eeprom/m24c/m24c.cpp:8-205` (`X24C01`/`M24C02` MSB-first I²C state machine)
//!    - `ares/fc/cartridge/board/bandai-fcg.cpp:1-85`, `bandai-lz93d50.cpp:1-139`, `bandai-74161.cpp:1-64`
//!    - `ares/fc/cartridge/board/hvc-txrom.cpp:1-296`, `hvc-uxrom.cpp:1-87`, `jaleco-jf16.cpp:1-66`, `action53.cpp:1-123`
//!    - `ares/fc/cartridge/board/jaleco-jf23.cpp:1-155`, `jaleco-jf05.cpp:1-53`, `jaleco-jf11.cpp:1-70`
//!    - `ares/fc/cartridge/board/irem-g101.cpp:1-89`, `irem-h3001.cpp:1-104`, `taito-tc0190.cpp:1-80`, `taito-tc0690.cpp:1-130`, `taito-x1-005.cpp:1-110`
//!    - `ares/fc/cartridge/board/tengen-80003x.cpp:1-204`, `sunsoft-4.cpp:1-144`, `sunsoft-2.cpp:1-74`, `sunsoft-1.cpp:1-74`
//!    - `ares/fc/cartridge/board/konami-vrc1.cpp:1-93`, `ave-nina-06.cpp:1-64`, `namco-118.cpp:1-132`, `namco-340.cpp:1-108`, `camerica-bf909x.cpp:1-99`
//! 3. **`NESdev` Wiki — NES 2.0 Specification & Submappers**, <https://www.nesdev.org/wiki/NES_2.0> and <https://www.nesdev.org/wiki/NES_2.0_submappers> (submapper definitions for Mappers `016`, `032`, `048`, `068`, `078`, `094`, `180`, `210`, `232`).
//! 4. **`NESdev` Wiki — Bandai FCG Boards**, <https://www.nesdev.org/wiki/Bandai_FCG_board>, <https://www.nesdev.org/wiki/INES_Mapper_016>, <https://www.nesdev.org/wiki/INES_Mapper_153>, and <https://www.nesdev.org/wiki/INES_Mapper_159> (`FCG-1`/`FCG-2` vs `LZ93D50`, `$800D` SCL/SDA/OE wiring, `X24C01`/`X24C02` bit-order note, Mapper `153` outer `PRG A18`).
//! 5. **`NESdev` Wiki — Corpus-Pinned Tier-2 Mappers**, <https://www.nesdev.org/wiki/TxSROM>, <https://www.nesdev.org/wiki/TQROM>, <https://www.nesdev.org/wiki/INES_Mapper_180>, <https://www.nesdev.org/wiki/INES_Mapper_078>, and <https://www.nesdev.org/wiki/Action_53_mapper>.
//! 6. **`NESdev` Wiki — Commercial Licensed Tier-2 Mappers**, <https://www.nesdev.org/wiki/INES_Mapper_018>, <https://www.nesdev.org/wiki/INES_Mapper_032>, <https://www.nesdev.org/wiki/INES_Mapper_033>, <https://www.nesdev.org/wiki/INES_Mapper_048>, <https://www.nesdev.org/wiki/RAMBO-1>, <https://www.nesdev.org/wiki/INES_Mapper_065>, <https://www.nesdev.org/wiki/Sunsoft_4>, <https://www.nesdev.org/wiki/INES_Mapper_070>, <https://www.nesdev.org/wiki/VRC1>, <https://www.nesdev.org/wiki/NINA-03_and_NINA-06>, <https://www.nesdev.org/wiki/INES_Mapper_080>, <https://www.nesdev.org/wiki/INES_Mapper_087>, <https://www.nesdev.org/wiki/INES_Mapper_088>, <https://www.nesdev.org/wiki/INES_Mapper_093>, <https://www.nesdev.org/wiki/INES_Mapper_094>, <https://www.nesdev.org/wiki/INES_Mapper_113>, <https://www.nesdev.org/wiki/INES_Mapper_140>, <https://www.nesdev.org/wiki/INES_Mapper_152>, <https://www.nesdev.org/wiki/INES_Mapper_154>, <https://www.nesdev.org/wiki/INES_Mapper_184>, <https://www.nesdev.org/wiki/INES_Mapper_207>, <https://www.nesdev.org/wiki/INES_Mapper_210>, and <https://www.nesdev.org/wiki/INES_Mapper_232>.
//! 7. **`NESdev` Forums — `TC0690` and `RAMBO-1` Hardware Investigations**, <https://forums.nesdev.org/viewtopic.php?t=12465> (Taito `TC0690` scanline IRQ delay) and `RAMBO-1` decapping/logic-analyzer prescaler studies linked from <https://www.nesdev.org/wiki/RAMBO-1>.
//! 8. **`TopEmu` Clean-Room Policy**, `docs/process/CLEAN-ROOM.md` (research, spec, then code; no copied code; Mesen2 NES reference baseline; confidence levels).
//! 9. **Holy Mapperel v0.02** (Damian Yerrick / pinobatch), <https://github.com/pinobatch/holy-mapperel/releases/tag/v0.02>, pinned digests in `corpus/testroms/nes.sha256:4-46`.
//! 10. **`TopEmu` NES Tier-1 Board Contract & Staged Loader (`S-NES-BOARD`, `#513`)**, `crates/top-cart/src/nes/mod.rs:113-132,317-489,870-965` and `crates/top-cart/src/nes/loader.rs:650-867`.
//! 11. **`TopEmu` NES Compatibility & Static Board Census (`#672`)**, `docs/compatibility/nes.md:11-70`.
//! 12. **`TopEmu` ADR-0029 (NES / Famicom family)**, `docs/adr/0029-nes-family.md:295-360` (closed-enum board seam, staged loader, `NESC` savestate chunk, confirmed-only durable saves).
//! 13. **`TopEmu` Serial I²C EEPROM Specification & Implementation**, `crates/top-cart/src/eeprom.rs:50-95,99-139,176-467` (`Part::X24c01`, `Part::X24c02`, `Serial` I²C state machine and timing model).
//! 14. **Xicor 1990 Data Book**, <https://bitsavers.trailing-edge.com/components/xicor/1990_Xicor_Data_Book.pdf>, `X24C01` and `X24C02` data sheets (MSB-first serial protocol, 4-byte page writes, 5 ms typical write cycle).
//! 15. **`NESdev` Wiki — iNES Mapper 148**, <https://www.nesdev.org/wiki/INES_Mapper_148> (revision `24534`; boards, capacity, latch bits, address masks, bus conflicts).
//! 16. **Kevin Horton — Tengen `800008` board study**, <http://kevtris.org/mappers/tengen/800008.html> (`74LS161` latch, capacity, bus conflicts, mirroring pads, only known cartridge).
//! 17. **`NESdev` Wiki — CNROM**, <https://www.nesdev.org/wiki/CNROM> (revision `24797`; Mapper `185` chip selects, submappers, bus conflicts, disabled reads, security diodes), with <https://www.nesdev.org/wiki/NES_2.0_submappers> (revision `24451`) and <https://www.nesdev.org/wiki/Open_bus_behavior> (revision `23814`; PPU video memory bus).
//! 18. **CPROM:** `NESdev` Wiki, <https://www.nesdev.org/wiki/CPROM> (revision `1200`), and Kevin Horton's board study, <http://kevtris.org/mappers/nes_discrete/NES_CPROM.html>. UNIF board name and CHR-RAM size: <https://www.nesdev.org/wiki/UNIF_to_NES_2.0_Mapping> (revision `24185`).
//! 19. **`NESdev` Wiki — iNES Mapper 089**, <https://www.nesdev.org/wiki/INES_Mapper_089> (revision `24544`; register layout, bus conflicts, fixed bank), and **Sunsoft-2 pinout**, <https://www.nesdev.org/wiki/Sunsoft_2_pinout> (revision `23880`; CHR and PRG address lines, equivalent circuit, board jumpers).
//! 20. **`NESdev` Wiki — iNES Mapper 097**, <https://www.nesdev.org/wiki/INES_Mapper_097> (revision `22478`), **Irem TAM-S1 pinout**, <https://www.nesdev.org/wiki/Irem_TAM-S1_pinout> (revision `6044`), and the chip study by krzysiobal, <https://forums.nesdev.org/viewtopic.php?t=19769> (address decode, ROM enable during writes, data bit wiring, memory sizes).
//! 21. **`NESdev` Wiki — Nintendo MMC3 multicarts**, <https://www.nesdev.org/wiki/INES_Mapper_037> (revision `24657`), <https://www.nesdev.org/wiki/INES_Mapper_047> (revision `4284`), <https://www.nesdev.org/wiki/MMC3> (revision `24445`) and <https://www.nesdev.org/wiki/CIC_lockout_chip> (revision `24095`; reset wiring of the lock and the key).
//! 22. **`NESdev` Wiki — Namco 108 wirings**, <https://www.nesdev.org/wiki/INES_Mapper_076> (revision `21294`), <https://www.nesdev.org/wiki/INES_Mapper_095> (revision `23892`), <https://www.nesdev.org/wiki/INES_Mapper_206> (revision `23830`) and <https://www.nesdev.org/wiki/Namcot_108_family_pinout> (revision `22704`; chip pins on the `3446` and `3425` boards).
//! 23. **Kevin Horton — `NES-QJ` board study**, <http://kevtris.org/mappers/nes_custom/NES_QJ.html> (MMC3, `74HC161`, ROM sizes, latch bit).
//! 24. **`NESdev` Wiki — iNES Mapper 077**, <https://www.nesdev.org/wiki/INES_Mapper_077> (revision `24538`; latch bits, PPU map, bus conflicts, parts).
//!
//! # Provenance
//!
//! - **Stage 1 researcher:** `gemini-4-neon` (issue `#805`, epic `#353` M-NES).
//! - **Clean-room boundary:** This specification was authored from pinned
//!   external reference emulators (Mesen2 `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//!   ares `f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`), public `NESdev` Wiki
//!   hardware documentation, and Xicor `X24C01`/`X24C02` datasheets. Per
//!   `docs/process/CLEAN-ROOM.md`, whoever authored this Stage 1 specification
//!   (`gemini-4-neon`) may also implement Stage 2 (`I-NES-BOARD2`, `#848`).
//!   The implementation is written from this specification and tests, and
//!   copies no reference emulator source.
//! - **Mapper `148` (issue `#2131`):** Written from references 15 and 16 only.
//!   No emulator source was opened for this board.
//! - **Mappers `13`, `89`, `97` and `185` (issue `#2131`):** Written by
//!   `claude-opus-5-6` from references 17–20 only. No emulator source was opened
//!   for these boards.
//! - **Mappers `37`, `47`, `76`, `95` (issue `#2131`):** Written by
//!   `claude-opus-5-6` from references 21 to 23 only. No emulator source was
//!   opened for these boards.
//! - **Mapper `77` (issue `#2131`):** Written by `claude-opus-5-6` from
//!   reference 24 only. No emulator source was opened for this board.
//! - **Vendor source exposure:** Zero original vendor source code was read,
//!   referenced, or quoted.

#![allow(
    clippy::match_same_arms,
    clippy::match_like_matches_macro,
    reason = "each board keeps its own arm, so that two boards never share a line"
)]

use alloc::boxed::Box;
use top_state::{MemBlock, Pod, StateError};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use top_state::{MemClass, MemId};

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use super::mmc3::confirmed;
use super::{
    board::{AudioStrobe, CpuBusOp, CpuReadResult, Mirroring, NesBoardTrait, ciram_index},
    mmc3::{Mmc3State, acknowledge, nvram_changed},
};
use crate::eeprom::{Eeprom, Serial};
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
use crate::eeprom::{Part, Wiring};

mod aa6023;
mod bandai;
mod datach;
pub use datach::DatachState;
mod discrete;
mod education;
mod enhanced_mmc3;
mod event;
mod event2;
mod future_media;
pub(super) mod geometry;
mod huang;
mod ing022;
mod irq;
mod jaleco;
mod jy_company;
pub use jy_company::JyCompanyState;
mod karaoke;
mod latch_boards;
mod licensed;
mod mapper112;
mod mapper165;
mod mapper167;
mod mapper216;
mod mapper519;
mod maxi15;
mod microwire_93c66;
mod mmc3_boards;
mod mmc3_clones;
mod mmc3_extra;
mod mmc3_variants;
mod mmc3_wirings;
mod namco;
mod noraebang;
pub use noraebang::{NORAEBANG_YM2413_ADDR_PORT, NORAEBANG_YM2413_DATA_PORT};
mod oeka;
mod pegasus;
mod qta;
mod racermate;
mod rt01;
mod sachen;
mod simple_latches;
mod small_asics;
mod sunsoft3;
mod t9552;
mod three_d_block;
pub use three_d_block::MCU_ROM_BYTES;
mod txc;
mod unlicensed;
mod vrc3;
mod waixing;
mod waixing_vrc4;
mod wired_boards;
mod x1_017;
mod yoko;

use irq::Irq;
pub use irq::Tier2IrqDebug;

/// Side-effect-free `$6000–$7FFF` aperture status for a Tier-2 cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tier2WramStatus {
    OpenBus,
    FixedRom,
    KaraokeMicrophone,
    Microwire { latch: u8 },
    Ram { offset: usize, writable: bool },
    Eeprom { sda_high: bool },
}

/// Side-effect-free logical nametable quadrant target for a Tier-2 cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tier2NametableTarget {
    CiramPage(u8),
    ChrBank1k(u16),
}

/// Side-effect-free board register, IRQ, and mapping snapshot for a Tier-2 cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tier2DebugSnapshot {
    pub mapper: u16,
    pub submapper: u8,
    pub bus_conflicts: bool,
    pub prg_regs: [u8; 3],
    pub chr_regs: [u8; 8],
    pub select: u8,
    pub outer: u8,
    pub mode: u8,
    pub ram_control: u8,
    pub nametables: [u8; 2],
    pub rom_timer: u32,
    pub wram: Tier2WramStatus,
    pub prg_fixed: [bool; 4],
    pub nametable_targets: [Tier2NametableTarget; 4],
    pub mmc3: Option<Mmc3State>,
    pub irq: Option<Tier2IrqDebug>,
}

const KIB: usize = 1024;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];

/// Shared register storage. Each group decodes its own register select and
/// bank outputs from these latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Registers {
    #[id(1)]
    prg: [u8; 3],
    #[id(2)]
    chr: [u8; 8],
    #[id(3)]
    select: u8,
    #[id(4)]
    outer: u8,
    #[id(5)]
    mode: u8,
    #[id(6)]
    ram_control: u8,
    #[id(7)]
    nametables: [u8; 2],
    #[id(8)]
    mirroring: u8,
    #[id(9)]
    rom_timer: u32,
}

impl Registers {
    const fn cold(mirroring: Mirroring) -> Self {
        Self {
            prg: [0; 3],
            chr: [0; 8],
            select: 0,
            outer: 0,
            mode: 0,
            ram_control: 0,
            nametables: [0; 2],
            mirroring: mirroring as u8,
            rom_timer: 0,
        }
    }
    /// Whether the PRG latch and the first two CHR latches are in range and
    /// every other register is cold.
    fn only_latches(self, prg: u8, chr: [u8; 2]) -> bool {
        self.prg[0] <= prg
            && self.prg[1..] == [0; 2]
            && self.chr[0] <= chr[0]
            && self.chr[1] <= chr[1]
            && self.chr[2..] == [0; 6]
            && self.select == 0
            && self.outer == 0
            && self.mode == 0
            && self.ram_control == 0
            && self.nametables == [0; 2]
            && self.rom_timer == 0
    }
    /// The Jaleco `JF-17` latches: two banks and the four `74161` outputs in `mode`.
    fn strobed_latches(self, prg: u8) -> bool {
        self.mode <= 15 && Self { mode: 0, ..self }.only_latches(prg, [15, 0])
    }
    #[allow(clippy::too_many_lines, reason = "one arm per tier-2 board family")]
    fn valid(self, mapper: u16, submapper: u8) -> bool {
        let bank = self.prg[0];
        let simple = self.rom_timer == 0 && self.nametables == [0; 2];
        match mapper {
            4 | 249 => self.valid_t9552(),
            328 => self.valid_rt01(),
            355 => self.valid_three_d_block(),
            27 | 244 | 285 | 481 | 497 | 521 | 533 | 553 => {
                self.valid_simple_latches(mapper, submapper)
            }
            104 => self.valid_pegasus(),
            117 => self.valid_future_media(),
            164 | 558 => self.valid_microwire_board(mapper),
            168 => self.valid_racermate(),
            208 | 513 => self.valid_mmc3_extra(mapper, submapper),
            257 | 514 | 560 => self.valid_education(mapper),
            96 => self.valid_oeka(),
            90 | 209 | 211 => self == Self::cold(Mirroring::Vertical),
            157 => self.valid_datach(),
            188 => self.valid_karaoke(),
            515 => self.valid_noraebang(),
            547 => self.valid_qta(),
            555 => self.valid_event2(),
            16 | 159 => simple && bank <= 15 && self.outer == 0 && self.ram_control == 0,
            153 => {
                simple
                    && bank <= 15
                    && self.ram_control <= 1
                    && self.outer == u8::from(self.chr.iter().any(|bank| bank & 1 != 0))
            }
            28 => {
                simple
                    && bank <= 15
                    && self.chr[0] <= 3
                    && self.select <= 3
                    && self.mode <= 0x3f
                    && self.ram_control <= 1
            }
            32 => {
                simple
                    && self.prg[..2].iter().all(|&bank| bank <= 31)
                    && matches!(self.mode, 0 | 2)
                    && (submapper == 0 || self.mode == 0)
            }
            33 | 48 => simple && self.prg[..2].iter().all(|&bank| bank <= 63),
            64 => simple && self.select & 0x10 == 0,
            158 | 298 | 542 | 544 => self.valid_wired_board(mapper),
            516 => simple && self.outer <= 15,
            105 => event::registers_valid(&self),
            65 => simple && self.mode == 0,
            68 => {
                bank <= 7
                    && self.outer <= submapper
                    && self.mode <= 1
                    && self.ram_control <= 1
                    && self.nametables.iter().all(|&bank| bank <= 127)
                    && (self.rom_timer == 0
                        || (submapper == 1 && self.rom_timer <= licensed::LICENSING_TICKS))
            }
            67 => self.valid_sunsoft3(),
            70 | 78 | 113 | 152 => simple && bank <= 7 && self.chr[0] <= 15,
            77 => self.only_latches(15, [15, 0]),
            75 => simple && self.chr[..2].iter().all(|&bank| bank <= 31),
            73 => self.only_latches(7, [0, 0]),
            79 | 148 => simple && bank <= 1 && self.chr[0] <= 7,
            36 | 132 | 136 | 147 | 172 | 173 => txc::registers_valid(&self, mapper),
            83 | 264 => yoko::registers_valid(&self),
            38 | 41 | 107 | 133 | 143 | 144 | 145 | 149 | 193 => self.valid_unlicensed(mapper),
            81 | 190 | 228 | 246 => self.valid_unlicensed(mapper),
            13 => self.only_latches(0, [0, 3]),
            126 | 422 | 534 => simple && ing022::registers_valid(&self),
            165 => simple && mapper165::registers_valid(&self),
            167 => simple && mapper167::registers_valid(&self),
            89 => {
                self.only_latches(7, [15, 0])
                    && (self.mirroring == Mirroring::OneScreenLow as u8
                        || self.mirroring == Mirroring::OneScreenHigh as u8)
            }
            97 => {
                self.only_latches(15, [0, 0])
                    && (self.mirroring == Mirroring::Horizontal as u8
                        || self.mirroring == Mirroring::Vertical as u8)
            }
            185 => self.only_latches(0, [3, 0]),
            216 => self.only_latches(1, [7, 0]),
            519 => simple && mapper519::registers_valid(&self),
            80 | 207 => {
                self.rom_timer == 0
                    && self
                        .nametables
                        .iter()
                        .all(|&bank| bank <= u8::from(mapper == 207))
                    && self.prg.iter().all(|&bank| bank <= 63)
                    && self.chr[..2].iter().all(|bank| bank & 1 == 0)
            }
            552 => self.valid_x1_017(),
            137..=139 | 141 | 150 | 243 => self.valid_sachen(),
            162 | 163 | 178 | 551 => self.valid_waixing(mapper, submapper),
            87 => simple && bank == 0 && self.chr[0] <= 3,
            88 | 154 => {
                simple
                    && self.select <= 7
                    && self.prg[..2].iter().all(|&bank| bank <= 15)
                    && self.chr[..6].iter().all(|&bank| bank <= 63)
                    && self.chr[..2].iter().all(|bank| bank & 1 == 0)
            }
            37 => simple && self.outer <= 7,
            47 => simple && self.outer <= 1,
            76 | 95 => simple && self.namco108_reachable(),
            14 | 116 => self.valid_huang(mapper),
            292 => self.valid_bmw(),
            91 if submapper == 1 => {
                self.outer == 0
                    && self.mirroring <= Mirroring::Vertical as u8
                    && self.valid_small_asic(mapper)
            }
            91 | 156 | 518 => self.valid_small_asic(mapper),
            112 => simple && self.valid_mapper112(),
            93 => simple && bank <= 7 && self.chr[0] == 0 && self.ram_control <= 1,
            94 => simple && bank <= 7 && self.chr[0] == 0,
            140 => simple && bank <= 3 && self.chr[0] <= 15,
            72 => self.strobed_latches(7),
            86 => self.only_latches(3, [7, 0]),
            92 => self.strobed_latches(15),
            184 => simple && bank == 0 && self.chr[0] <= 7 && (4..=7).contains(&self.chr[1]),
            210 => {
                simple
                    && self.prg.iter().all(|&bank| bank <= 63)
                    && self.ram_control <= u8::from(submapper == 1)
            }
            232 => simple && bank <= 3 && self.outer <= 3 && self.chr[0] == 0,
            234 => simple && maxi15::registers_valid(&self),
            252 | 253 => waixing_vrc4::registers_valid(&self, mapper),
            _ => simple && self.valid_latch_board(mapper),
        }
    }

    /// Latches of a bare Namco 108: three select bits, four PRG bits, six CHR
    /// bits, and no use of the other fields.
    fn namco108_reachable(self) -> bool {
        self.select <= 7
            && self.prg[..2].iter().all(|&bank| bank <= 15)
            && self.prg[2] == 0
            && self.chr[..2].iter().all(|&bank| bank & !0x3e == 0)
            && self.chr[2..6].iter().all(|&bank| bank <= 63)
            && self.chr[6..] == [0; 2]
            && self.outer == 0
            && self.mode == 0
            && self.ram_control == 0
    }
}

/// Tagged tier-2 cartridge continuation. ROM geometry and EEPROM population
/// are fixed by the mounted cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Tier2State {
    #[id(1)]
    mapper: u16,
    #[id(2)]
    submapper: u8,
    #[id(3)]
    regs: Registers,
    #[id(4)]
    irq: Irq,
    #[id(5)]
    mmc3: Mmc3State,
    #[id(6)]
    serial: Serial,
}

impl Tier2State {
    /// Mounted Tier-2 mapper number stored in this continuation.
    #[must_use]
    pub const fn mapper(&self) -> u16 {
        self.mapper
    }

    pub(super) const fn cold() -> Self {
        Self {
            mapper: 0,
            submapper: 0,
            regs: Registers::cold(Mirroring::Horizontal),
            irq: Irq::cold(),
            mmc3: Mmc3State::cold(Mirroring::Horizontal),
            serial: Serial::cold(),
        }
    }

    pub(super) fn valid_shape(&self) -> bool {
        geometry::profile(self.mapper).is_some_and(|profile| profile.supports(self.submapper))
            && Mirroring::from_u8(self.regs.mirroring).is_some()
            && self.regs.valid(self.mapper, self.submapper)
            && self.irq.valid(self.mapper, self.submapper)
            && (self.mapper != 105 || event::request_valid(&self.regs, self.irq))
            && if matches!(self.mapper, 118 | 119) {
                self.mmc3.valid_tier2() && self.regs == Self::cold().regs
            } else if matches!(self.mapper, 4 | 14 | 116 | 208 | 249 | 292 | 513 | 555) {
                self.mmc3.valid_tier2() && self.mmc3.mirroring != Mirroring::FourScreen as u8
            } else if matches!(self.mapper, 37 | 47 | 516) {
                // The outer latch is the only register outside the MMC3.
                let mut regs = self.regs;
                regs.outer = 0;
                self.mmc3.valid_tier2() && regs == Self::cold().regs
            } else if matches!(self.mapper, 45 | 74 | 114 | 115 | 189 | 192 | 215 | 250) {
                self.valid_mmc3_clone()
            } else if mmc3_variants::handles(self.mapper) {
                self.valid_mmc3_variant()
            } else if matches!(self.mapper, 121 | 195 | 199) {
                self.valid_mmc3_board()
            } else if matches!(self.mapper, 12 | 187 | 191 | 194 | 245) {
                self.valid_mmc3_wiring()
            } else if matches!(self.mapper, 176 | 523) {
                self.valid_8025()
            } else if matches!(self.mapper, 224 | 268) {
                self.valid_aa6023()
            } else if matches!(self.mapper, 126 | 422 | 534) {
                self.mmc3.valid_tier2() && ing022::registers_valid(&self.regs)
            } else if self.mapper == 165 {
                self.mmc3.valid_tier2() && mapper165::registers_valid(&self.regs)
            } else {
                self.mmc3 == Self::cold().mmc3
            }
    }
}

pub(super) struct WiringProfile {
    pub mapper: u16,
    pub submapper: u8,
    pub mirroring: Mirroring,
    pub conflicts: bool,
    pub prg_ram: usize,
    pub extra_prg_ram: usize,
    pub prg_battery: bool,
    pub chr_ram: usize,
    pub chr_nvram: usize,
    pub payload_sha256: [u8; 32],
}

/// Mounted tier-2 cartridge, including parallel and serial memory chips.
pub struct Tier2Board {
    config: WiringProfile,
    state: Tier2State,
    prg: Box<[u8]>,
    chr: Box<[u8]>,
    prg_ram: Option<MemBlock>,
    chr_ram: Option<MemBlock>,
    confirmed_prg: Option<Box<[u8]>>,
    confirmed_chr: Option<Box<[u8]>>,
    eeprom: Option<Eeprom>,
    datach: Option<Box<datach::Datach>>,
    jy: Option<Box<jy_company::JyCompany>>,
    qta: Option<Box<qta::Adapter>>,
    // Program of the 355 microcontroller, which runs outside this crate.
    mcu_rom: Option<Box<[u8; MCU_ROM_BYTES]>>,
    // Second CPU RAM on 164/198, cartridge nametables on 512 or tile shadow on 560.
    auxiliary: Option<Box<MemBlock>>,
}

impl Tier2Board {
    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    fn power_on_state(config: &WiringProfile) -> Tier2State {
        let mut state = Tier2State::cold();
        state.mapper = config.mapper;
        state.submapper = config.submapper;
        let mut regs = Registers::cold(config.mirroring);
        match config.mapper {
            28 => {
                regs.outer = 0xff;
                // Keep the menu at the physical end even for uneven ROM geometry.
                regs.ram_control = 1;
            }
            105 => {
                regs.prg[0] = event::WRAM_DISABLE;
                regs.chr[0] = event::TIMER_RESET;
                regs.select = event::SERIAL_EMPTY;
                regs.mode = event::PRG_MODE_3;
            }
            65 => regs.prg = [0, 1, 0xfe],
            104 => regs.rom_timer = pegasus::POWER_HOLD,
            560 => regs.prg[0] = 1,
            157 => regs.chr[..4].fill(1),
            188 => regs.latch_karaoke(0x30),
            515 => regs.power_noraebang(),
            246 => regs.outer = unlicensed::LAST_BANK_246,
            184 => regs.chr[1] = 4,
            544 => regs.outer = mmc3_boards::WAIXING_POWER_ON,
            14 | 116 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                regs.power_huang(config.mapper);
            }
            4 | 12 | 118 | 119 | 187 | 191 | 194 | 245 | 249 | 292 | 513 | 516 | 555 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                regs = Tier2State::cold().regs;
            }
            208 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                if config.submapper == 0 {
                    regs = Registers::cold(Mirroring::Vertical);
                    regs.power_208();
                } else {
                    regs = Tier2State::cold().regs;
                }
            }
            164 | 558 => regs.power_microwire(config.prg_ram == 512),
            168 => {
                regs.power_racermate();
                state.irq.power_racermate();
            }
            178 if config.submapper == 1 => regs.ram_control = 0x80,
            37 | 47 | 45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 | 224 | 268 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                regs = Tier2State::cold().regs;
                regs.mode = mmc3_clones::cold_mode(config.mapper);
                regs.chr = mmc3_clones::cold_chr(config.mapper);
            }
            176 | 523 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                if config.mapper == 523 {
                    state.regs = regs;
                }
                state.cold_8025();
                regs = state.regs;
            }
            mapper if mmc3_variants::handles(mapper) => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                regs = Registers::cold_variant(config.mirroring, mapper);
            }
            121 | 195 | 199 => {
                state.mmc3 = Mmc3State::cold(config.mirroring);
                regs = Tier2State::cold().regs;
                if config.mapper == 195 {
                    regs.outer = mmc3_boards::WAIXING_POWER_ON;
                }
            }
            _ => {}
        }
        state.regs = regs;
        state
    }

    #[cfg(any(feature = "board-exceptions", feature = "identify"))]
    pub(super) fn new(
        prg: Box<[u8]>,
        chr: Box<[u8]>,
        config: WiringProfile,
        trainer: &[u8],
    ) -> Result<Self, super::loader::LoadError> {
        let state = Self::power_on_state(&config);
        let eeprom = match (config.mapper, config.prg_ram) {
            (16, 256) => Some(Part::X24c02),
            (157 | 159, 128) => Some(Part::X24c01),
            _ => None,
        }
        // The wiring selector belongs to the MD address decoder. Bandai
        // drives the shared serial device's SCL and SDA pins directly.
        .map(|part| Eeprom::new(part, Wiring::Sega, 0, 1790));
        let mut prg_ram = ram_block(1, config.prg_battery, config.prg_ram);
        let erased_eeprom =
            eeprom.is_some() || (matches!(config.mapper, 164 | 558) && config.prg_ram == 512);
        if erased_eeprom && let Some(chip) = &mut prg_ram {
            let _ = chip.fill(0, chip.len(), 0xff);
        }
        if !trainer.is_empty()
            && !prg_ram
                .as_mut()
                .is_some_and(|ram| ram.write(0x1000 % ram.len(), trainer))
        {
            return Err(super::loader::LoadError::Geometry(
                super::loader::GeometryError::Trainer,
            ));
        }
        let chr_total = config.chr_ram + config.chr_nvram;
        let chr_ram = ram_block(2, config.chr_nvram != 0, chr_total);
        let confirmed_prg = confirmed(prg_ram.as_ref(), config.prg_battery);
        let confirmed_chr = (config.chr_nvram != 0)
            .then(|| {
                chr_ram
                    .as_ref()
                    .map(|block| Box::from(&block.bytes()[config.chr_ram..]))
            })
            .flatten();
        Ok(Self {
            auxiliary: match config.mapper {
                164 => ram_block(3, false, config.extra_prg_ram).map(Box::new),
                198 => ram_block(3, false, 4 * KIB).map(Box::new),
                512 => ram_block(4, false, 4 * KIB).map(Box::new),
                560 => ram_block(4, false, KIB).map(Box::new),
                _ => None,
            },
            mcu_rom: None,
            qta: (config.mapper == 547).then(|| Box::new(qta::Adapter::new())),
            datach: (config.mapper == 157).then(datach::Datach::new),
            jy: jy_company::handles(config.mapper).then(|| Box::new(jy_company::JyCompany::new())),
            config,
            state,
            prg,
            chr,
            prg_ram,
            chr_ram,
            confirmed_prg,
            confirmed_chr,
            eeprom,
        })
    }

    /// Set EEPROM programming duration from the mounted console's M2 rate.
    pub fn configure_m2(&mut self, ticks_per_ms: u32) {
        if let Some(unit) = &mut self.datach {
            unit.configure_m2(ticks_per_ms);
        }
        if let Some(chip) = &mut self.eeprom {
            *chip = Eeprom::new(chip.part, chip.wiring, chip.straps, ticks_per_ms);
        }
    }

    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.config.payload_sha256
    }

    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg.len()
    }

    #[must_use]
    pub fn chr_len(&self) -> usize {
        self.chr.len()
    }

    #[must_use]
    pub const fn prg_ram_len(&self) -> usize {
        self.config.prg_ram
            + self.config.extra_prg_ram
            + match self.config.mapper {
                198 => 4 * KIB,
                547 => 8 * KIB,
                _ => 0,
            }
    }

    #[must_use]
    pub const fn battery(&self) -> bool {
        self.config.prg_battery
    }

    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        self.prg_ram.as_ref()
    }

    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.prg_ram.as_mut()
    }

    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        self.chr_ram.as_ref()
    }

    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.chr_ram.as_mut()
    }

    /// Second CPU RAM or adapter memory, separate from the primary save chip.
    #[must_use]
    pub fn extra_prg_ram_block(&self) -> Option<&MemBlock> {
        match self.config.mapper {
            164 | 198 => self.auxiliary.as_deref(),
            547 => self.qta_work(),
            _ => self.datach_memory(),
        }
    }

    pub fn extra_prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        match self.config.mapper {
            164 | 198 => self.auxiliary.as_deref_mut(),
            547 => self.qta_work_mut(),
            _ => self.datach_memory_mut(),
        }
    }

    /// Cartridge nametables on Sachen or the C/E BASIC tile extension RAM.
    #[must_use]
    pub fn nametable_ram(&self) -> Option<&MemBlock> {
        self.auxiliary
            .as_deref()
            .filter(|_| matches!(self.config.mapper, 512 | 560))
    }

    pub fn nametable_ram_mut(&mut self) -> Option<&mut MemBlock> {
        self.auxiliary
            .as_deref_mut()
            .filter(|_| matches!(self.config.mapper, 512 | 560))
    }

    /// Whether a raw RAM write would bypass mapper address decoding or protection.
    #[must_use]
    pub const fn protected_prg_ram(&self) -> bool {
        matches!(self.config.mapper, 4 | 249)
            || self.config.mapper == 105
            || self.config.mapper == 555
            || self.config.mapper == 547
            || self.config.mapper == 552
            || self.config.mapper == 246
            || matches!(self.config.mapper, 74 | 192)
            || self.config.mapper == 195
            || matches!(self.config.mapper, 176 | 523)
            || matches!(self.config.mapper, 191 | 194 | 245)
            || matches!(self.config.mapper, 224 | 268)
            || matches!(
                self.config.mapper,
                16 | 68 | 80 | 90 | 118 | 153 | 157 | 159 | 207 | 209 | 210 | 211
            )
    }

    /// Whether a write to populated parallel RAM is blocked by a protection latch.
    #[must_use]
    pub fn prg_ram_write_blocked(&self, addr: u16) -> bool {
        let start = match self.config.mapper {
            80 | 207 => 0x7f00,
            552 if addr < x1_017::RAM_END => 0x6000,
            68 | 118 | 153 | 210 => 0x6000,
            90 | 209 | 211 => 0x6000,
            4 | 249 => 0x6000,
            74 | 192 => 0x6000,
            195 => 0x6000,
            176 | 523 => 0x6000,
            191 | 194 | 245 => 0x6000,
            224 | 268 => 0x6000,
            105 | 555 => 0x6000,
            _ => return false,
        };
        (start..0x8000).contains(&addr)
            && self.prg_ram.is_some()
            && self.ram_offset(addr, true).is_none()
    }

    #[must_use]
    pub const fn board_identity_bytes(&self) -> [u8; 7] {
        let [lo, hi] = self.config.mapper.to_le_bytes();
        #[allow(
            clippy::cast_lossless,
            reason = "From<bool> for u8 is not const on stable Rust"
        )]
        let (conflicts, prg_battery) = (self.config.conflicts as u8, self.config.prg_battery as u8);
        [
            b'T',
            lo,
            hi,
            self.config.submapper,
            self.config.mirroring as u8,
            conflicts,
            prg_battery,
        ]
    }

    #[must_use]
    pub const fn cold_mirroring(&self) -> Mirroring {
        self.config.mirroring
    }

    #[must_use]
    pub const fn save_state(&self) -> Tier2State {
        self.state
    }

    /// Side-effect-free mapper, register, IRQ, and window snapshot for debugger panels.
    #[must_use]
    pub fn debug_snapshot(&self) -> Tier2DebugSnapshot {
        let regs = self.jy_debug_regs(self.state.regs);
        let mapper = self.config.mapper;
        let wram = if mapper == 542 || self.jy_prg_at_6000() {
            Tier2WramStatus::FixedRom
        } else if let Some(latch) = self.state.microwire() {
            Tier2WramStatus::Microwire { latch }
        } else if matches!(mapper, 188 | 515) {
            Tier2WramStatus::KaraokeMicrophone
        } else if self.eeprom.is_some() || self.datach.is_some() {
            Tier2WramStatus::Eeprom {
                sda_high: self.serial_output(),
            }
        } else if mapper == 164 && self.auxiliary.is_some() {
            Tier2WramStatus::Ram {
                offset: 0,
                writable: true,
            }
        } else if self.has_93c66() {
            Tier2WramStatus::Eeprom {
                sda_high: regs.microwire_do_high(),
            }
        } else {
            let probe_addr = if matches!(mapper, 80 | 207) {
                0x7f00
            } else {
                0x6000
            };
            self.ram_offset(probe_addr, false)
                .map_or(Tier2WramStatus::OpenBus, |offset| Tier2WramStatus::Ram {
                    offset,
                    writable: self.ram_offset(probe_addr, true).is_some(),
                })
        };
        let prg_fixed = self.debug_prg_fixed();
        let nametable_targets = core::array::from_fn(|quad| {
            let addr = 0x2000 + u16::try_from(quad * KIB).unwrap_or(0);
            if self.mirroring() == Mirroring::FourScreen && matches!(mapper, 262 | 512) {
                Tier2NametableTarget::CiramPage(u8::try_from(quad).unwrap_or(0))
            } else if let Some((ram, offset)) = self.nametable_chr_offset(addr) {
                let base = if ram { self.chr.len() } else { 0 };
                let bank = u16::try_from((base + offset) / KIB).unwrap_or(u16::MAX);
                Tier2NametableTarget::ChrBank1k(bank)
            } else {
                let page = u8::try_from(self.nametable_offset(addr) / KIB).unwrap_or(0);
                Tier2NametableTarget::CiramPage(page)
            }
        });
        let mmc3 = (matches!(
            mapper,
            4 | 37
                | 47
                | 118
                | 119
                | 45
                | 74
                | 114
                | 115
                | 126
                | 165
                | 189
                | 192
                | 208
                | 215
                | 249
                | 250
                | 422
                | 513
                | 534
                | 555
        ) || matches!(mapper, 121 | 176 | 195 | 199 | 224 | 268 | 516 | 523)
            || (matches!(mapper, 14 | 116 | 292) && self.state.mmc3_connected())
            || mmc3_variants::handles(mapper)
            || matches!(mapper, 12 | 187 | 191 | 194 | 245))
        .then_some(self.state.mmc3);
        let irq = if jy_company::handles(mapper) {
            self.jy_irq_debug()
        } else {
            irq::has_counter(mapper).then_some(self.state.irq.debug())
        };
        Tier2DebugSnapshot {
            mapper,
            submapper: self.config.submapper,
            bus_conflicts: self.config.conflicts,
            prg_regs: regs.prg,
            chr_regs: regs.chr,
            select: regs.select,
            outer: regs.outer,
            mode: regs.mode,
            ram_control: regs.ram_control,
            nametables: regs.nametables,
            rom_timer: regs.rom_timer,
            wram,
            prg_fixed,
            nametable_targets,
            mmc3,
            irq,
        }
    }

    /// Side-effect-free `A12` filter state `(a12_high, low_edges, clocks_on_rising)`
    /// for `A12`-clocked Tier-2 boards.
    #[must_use]
    pub const fn peek_a12_filter(&self) -> Option<(bool, u8, bool)> {
        match self.config.mapper {
            48 | 64 | 117 | 158 => self.state.irq.a12_filter(self.config.mapper),
            14 | 116 if !self.state.mmc3_connected() => None,
            4 | 14 | 116 | 118 | 119 | 208 | 249 | 292 | 513 | 555 => Some((
                (self.state.mmc3.signals & 1) != 0,
                self.state.mmc3.a12_low_edges,
                self.state.mmc3.a12_low_edges == 3,
            )),
            37 | 47 | 45 | 74 | 114 | 115 | 126 | 165 | 189 | 192 | 215 | 250 | 224 | 268 | 422
            | 534 => Some((
                (self.state.mmc3.signals & 1) != 0,
                self.state.mmc3.a12_low_edges,
                self.state.mmc3.a12_low_edges == 3,
            )),
            12 | 187 | 191 | 194 | 245 => Some((
                (self.state.mmc3.signals & 1) != 0,
                self.state.mmc3.a12_low_edges,
                self.state.mmc3.a12_low_edges == 3,
            )),
            176 | 516 | 523 => Some((
                (self.state.mmc3.signals & 1) != 0,
                self.state.mmc3.a12_low_edges,
                self.state.mmc3.a12_low_edges == 3,
            )),
            121 | 123 | 195 | 198 | 199 | 219 | 262 | 263 | 512 => Some((
                (self.state.mmc3.signals & 1) != 0,
                self.state.mmc3.a12_low_edges,
                self.state.mmc3.a12_low_edges == 3,
            )),
            _ => None,
        }
    }

    fn debug_prg_fixed(&self) -> [bool; 4] {
        let regs = &self.state.regs;
        match self.config.mapper {
            16 | 33 | 48 | 68 | 70 | 78 | 88 | 93 | 94 | 152 | 153 | 154 | 157 | 159 | 168
            | 232 => [false, false, true, true],
            188 | 252 | 253 | 515 => [false, false, true, true],
            298 | 542 => [regs.swaps_prg(), false, !regs.swaps_prg(), true],
            67 => [false, false, true, true],
            28 => {
                if regs.ram_control != 0 {
                    [true, true, true, true]
                } else {
                    match (regs.mode >> 2) & 3 {
                        2 => [true, true, false, false],
                        3 => [false, false, true, true],
                        _ => [false, false, false, false],
                    }
                }
            }
            32 => {
                if regs.mode != 0 {
                    [true, false, false, true]
                } else {
                    [false, false, true, true]
                }
            }
            105 => event::prg_fixed(regs),
            167 => mapper167::prg_fixed(regs),
            73 => [false, false, true, true],
            79 | 113 | 140 | 148 => [false, false, false, false],
            234 => [false, false, false, false],
            137..=139 | 141 | 150 | 243 => [false, false, false, false],
            77 | 96 => [false, false, false, false],
            72 => [false, false, true, true],
            86 => [false, false, false, false],
            92 => [true, true, false, false],
            36 | 132 | 136 | 147 => [false, false, false, false],
            172 | 173 => [true, true, true, true],
            83 | 264 => self.yoko_prg_fixed(),
            90 | 209 | 211 => self.jy_prg_fixed(),
            14 | 116 => self.state.huang_prg_fixed(),
            91 | 156 | 518 => self.small_asic_prg_fixed(),
            38 | 41 | 107 | 133 | 143 | 144 | 145 | 149 | 193 => self.unlicensed_prg_fixed(),
            81 | 190 | 228 | 246 => self.unlicensed_prg_fixed(),
            13 => [true, true, true, true],
            89 => [false, false, true, true],
            97 => [true, true, false, false],
            185 => [true, true, true, true],
            27 | 328 | 355 | 497 | 533 | 553 => [true; 4],
            104 => {
                let locked = regs.outer & 8 != 0;
                [false, false, locked, locked]
            }
            244 | 257 | 481 | 514 | 560 => [false; 4],
            285 => {
                let fixed = self.prg.len() == 128 * KIB && regs.prg[0] & 0x40 == 0;
                [false, false, fixed, fixed]
            }
            521 => [false, false, true, true],
            216 => [false, false, false, false],
            519 => [false, false, false, false],
            87 | 184 => [true, true, true, true],
            4 | 118 | 119 | 165 | 249 | 292 | 513 | 555 => {
                let swap = (self.state.mmc3.select & 0x40) != 0;
                [swap, false, !swap, true]
            }
            164 => {
                let fixed = regs.prg[0] & 0x10 == 0;
                [false, false, fixed, fixed]
            }
            208 | 558 => [false; 4],
            126 | 422 | 534 => {
                if self.state.regs.outer & 3 != 0 {
                    [false, false, false, false]
                } else {
                    let swap = (self.state.mmc3.select & 0x40) != 0;
                    [swap, false, !swap, true]
                }
            }
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.mmc3_clone_prg_fixed(),
            mapper if mmc3_variants::handles(mapper) => self.variant_prg_fixed(),
            121 | 195 | 199 => self.mmc3_board_prg_fixed(),
            176 | 523 => self.prg_fixed_8025(),
            12 | 187 | 191 | 194 | 245 => self.mmc3_wiring_prg_fixed(),
            224 | 268 => self.aa6023_prg_fixed(),
            162 | 163 => [false, false, false, false],
            178 | 551 => {
                let fixed = regs.mode >> 1 == 1;
                [false, false, fixed, fixed]
            }
            37 | 47 | 516 => {
                let swap = (self.state.mmc3.select & 0x40) != 0;
                [swap, false, !swap, true]
            }
            76 => [false, false, true, true],
            95 => [false, false, true, true],
            112 => [false, false, true, true],
            177 | 227 | 240 | 241 | 242 => [false, false, false, false],
            180 => [true, true, false, false],
            _ => [false, false, false, true],
        }
    }

    /// Validate the state for the mounted mapper and populated chips.
    ///
    /// # Errors
    /// Refuses incompatible mapper tags, register values and EEPROM state.
    pub fn validate_state(&self, state: &Tier2State) -> Result<(), StateError> {
        let serial_valid = self.eeprom.map_or_else(
            || state.serial == Serial::cold(),
            |chip| state.serial.valid(chip.part),
        );
        let fixed_mirror = !geometry::mapper_mirroring(self.config.mapper, self.config.submapper)
            || self.config.mirroring == Mirroring::FourScreen;
        if !state.valid_shape()
            || state.mapper != self.config.mapper
            || state.submapper != self.config.submapper
            || !serial_valid
            || (fixed_mirror && state.regs.mirroring != self.config.mirroring as u8)
            || (state.regs.mirroring == Mirroring::FourScreen as u8
                && self.config.mirroring != Mirroring::FourScreen)
            || (state.mapper == 14 && state.mmc3.mirroring != self.config.mirroring as u8)
            || (state.mapper == 208
                && state.submapper == 0
                && state.mmc3.mirroring != self.config.mirroring as u8)
            || (matches!(state.mapper, 164 | 558) && (state.regs.chr[0] != 0) != self.has_93c66())
            || (state.mapper == 118 && state.mmc3.mirroring != self.config.mirroring as u8)
            || (state.mapper == 119 && state.mmc3.mirroring == Mirroring::FourScreen as u8)
            || (matches!(
                state.mapper,
                37 | 47 | 45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 | 224 | 268
            ) && state.mmc3.mirroring == Mirroring::FourScreen as u8)
            || (matches!(state.mapper, 121 | 195 | 199)
                && state.mmc3.mirroring == Mirroring::FourScreen as u8)
            || (matches!(state.mapper, 12 | 187 | 191 | 194 | 245)
                && state.mmc3.mirroring == Mirroring::FourScreen as u8)
            || (matches!(state.mapper, 176 | 516)
                && state.mmc3.mirroring == Mirroring::FourScreen as u8)
            || (state.mapper == 121 && state.regs.outer != 0 && self.prg.len() <= 256 * KIB)
            || (matches!(state.mapper, 95 | 137..=139 | 141 | 150 | 243)
                && state.regs.mirroring != self.config.mirroring as u8)
            || (state.mapper == 68 && state.regs.outer != 0 && self.prg.len() <= 128 * KIB)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Restore the continuation without changing the durable save baseline.
    ///
    /// # Errors
    /// Refuses invalid state before changing any latches.
    pub fn load_state(&mut self, state: &Tier2State) -> Result<(), StateError> {
        self.validate_state(state)?;
        self.state = *state;
        Ok(())
    }

    fn set_mirroring(&mut self, mirroring: Mirroring) {
        if self.config.mirroring != Mirroring::FourScreen {
            self.state.regs.mirroring = mirroring as u8;
        }
    }

    fn ram_offset(&self, addr: u16, write: bool) -> Option<usize> {
        if self.config.mapper == 555 && (0x5000..0x5800).contains(&addr) {
            return Some(8 * KIB + usize::from(addr - 0x5000));
        }
        if self.config.mapper == 199 {
            return self.fs309_ram_offset(addr);
        }
        if matches!(self.config.mapper, 176 | 523) && self.prg_ram.is_some() {
            return self.ram_offset_8025(addr, write);
        }
        if self.prg_ram.is_none() || !(0x6000..0x8000).contains(&addr) {
            return None;
        }
        if matches!(self.config.mapper, 83 | 264) {
            return Some(self.yoko_ram_offset(addr));
        }
        if self.config.mapper == 547 {
            return Some(self.state.regs.qta_ram_offset(addr));
        }
        let control = self.state.regs.ram_control;
        let enabled = match self.config.mapper {
            18 | 32 => true,
            68 | 153 => control != 0,
            105 => self.state.regs.prg[0] & event::WRAM_DISABLE == 0,
            73 => true,
            80 | 207 => addr >= 0x7f00 && control == 0xa3,
            90 | 209 | 211 => !self.jy_prg_at_6000(),
            552 => self.x1_017_ram_enabled(addr),
            126 | 162 | 163 | 167 | 178 | 252 | 253 | 422 | 534 | 551 => true,
            156 | 518 => true,
            177 | 227 | 240 | 241 | 242 => true,
            190 | 198 | 257 | 497 | 512 | 514 | 544 | 560 => true,
            246 => (0x6800..0x7000).contains(&addr),
            118 | 165 | 555 => self.state.mmc3.tier2_ram_enabled(write),
            4 | 249 => self.state.mmc3.tier2_ram_enabled(write),
            558 => !self.has_93c66(),
            74 | 192 => self.state.mmc3.tier2_ram_enabled(write),
            195 => self.state.mmc3.tier2_ram_enabled(write),
            191 | 194 | 245 => self.state.mmc3.tier2_ram_enabled(write),
            // This chip ignores the write-protect bit.
            224 | 268 => self.state.mmc3.tier2_ram_enabled(false),
            210 => !write || control != 0,
            _ => false,
        };
        let bank = match self.config.mapper {
            178 => usize::from(self.state.regs.select),
            177 => usize::from(self.state.regs.outer),
            _ => 0,
        };
        enabled.then(|| (bank * 8 * KIB + usize::from(addr - 0x6000)) % self.config.prg_ram)
    }

    const fn sachen_vram_selected(&self) -> bool {
        self.config.mapper == 512 && self.state.regs.outer == 1
    }

    fn nametable_offset(&self, addr: u16) -> usize {
        if jy_company::handles(self.config.mapper) {
            return self.jy_nametable_offset(addr);
        }
        if let Some(offset) = self.wired_ciram_offset(addr) {
            return offset;
        }
        let page = usize::from((addr >> 10) & 3);
        let bank = match self.config.mapper {
            118 => self.state.mmc3.chr_bank(page) >> 7,
            207 => self.state.regs.nametables[page / 2],
            95 => self.namcot3425_ciram_page(addr),
            137..=139 | 141 | 150 | 243 => self.sachen_ciram_page(addr),
            _ => return ciram_index(addr, self.mirroring()) & 0x07ff,
        };
        usize::from(bank) * KIB + usize::from(addr & 0x03ff)
    }

    /// Whether console RAM answers only at `$2800–$2FFF`. Cartridge RAM then
    /// covers `$2000–$27FF`, and nothing drives `$3000–$3EFF`.
    #[must_use]
    pub const fn splits_nametables(&self) -> bool {
        self.config.mapper == 77
    }

    /// Cartridge memory behind a nametable address: `true` for RAM, and the
    /// offset in that chip.
    fn nametable_chr_offset(&self, addr: u16) -> Option<(bool, usize)> {
        if jy_company::handles(self.config.mapper) {
            return self.jy_nametable_chr_offset(addr);
        }
        if self.splits_nametables() {
            return (addr & 0x0800 == 0).then(|| (true, usize::from(addr & 0x07ff)));
        }
        if self.config.mapper != 68 || self.state.regs.mode == 0 {
            return None;
        }
        let page = self.nametable_offset(addr) / KIB;
        let bank = self.state.regs.nametables[page] | 0x80;
        let len = self.chr.len().max(self.config.chr_ram);
        let offset = (usize::from(bank) * KIB + usize::from(addr & 0x03ff)) % len;
        Some((self.chr.is_empty(), offset))
    }

    fn chr_location(&self, slot: usize) -> Option<(bool, usize)> {
        let regs = &self.state.regs;
        let bank = match self.config.mapper {
            16 | 159 | 18 | 32 | 65 | 117 | 210 => usize::from(regs.chr[slot]),
            33 | 48 => self.tc_chr_bank(slot),
            80 | 207 => paired_chr_bank(regs.chr, slot),
            547 => return Some((true, regs.qta_chr_base(slot))),
            555 => return Some(self.event2_chr_location(slot)),
            27 => usize::from(regs.chr[0]) * 4 + slot % 4,
            497 => regs.logo_chr_bank(slot),
            533 => usize::from(regs.chr[0] & 1) * 8 + slot,
            96 => regs.oeka_chr_bank(slot),
            552 => self.x1_017_chr_bank(slot),
            137..=139 | 141 | 150 | 243 => self.sachen_chr_bank(slot),
            162 | 163 => self.waixing_chr_bank(slot),
            64 | 158 => self.rambo_chr_bank(slot),
            298 | 542 | 544 => regs.vrc_pattern(slot),
            516 => {
                usize::from(regs.outer >> 2) * 128
                    + usize::from(self.state.mmc3.chr_bank(slot) & 127)
            }
            105 | 157 => slot,
            68 => usize::from(regs.chr[slot / 2]) * 2 + slot % 2,
            67 => usize::from(regs.chr[slot / 2]) * 2 + slot % 2,
            75 | 184 => usize::from(regs.chr[slot / 4]) * 4 + slot % 4,
            88 | 154 => paired_chr_bank(regs.chr, slot) | if slot >= 4 { 64 } else { 0 },
            14 | 116 => self.state.huang_chr(slot),
            292 => self.state.bmw_chr(slot),
            118 | 119 | 208 => usize::from(self.state.mmc3.chr_bank(slot)),
            4 | 249 => self.t9552_chr_bank(slot),
            168 => self.racermate_chr_bank(slot),
            513 => usize::from(self.state.mmc3.chr_bank(slot) & 0x1f),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.mmc3_clone_chr_bank(slot),
            mapper if mmc3_variants::handles(mapper) => {
                return Some(self.variant_chr_location(slot));
            }
            121 | 195 | 199 => self.mmc3_board_chr_bank(slot),
            165 => return self.mapper165_chr_location(slot),
            176 | 523 => return self.chr_location_8025(slot),
            12 | 187 | 191 | 194 | 245 => return self.mmc3_wiring_chr(slot),
            224 | 268 => self.aa6023_chr_bank(slot),
            126 | 422 | 534 => self.ing022_chr_bank(slot),
            37 => {
                usize::from(self.state.mmc3.chr_bank(slot) & 0x7f)
                    | (usize::from(regs.outer & 4) << 5)
            }
            47 => {
                usize::from(self.state.mmc3.chr_bank(slot) & 0x7f) | (usize::from(regs.outer) << 7)
            }
            76 => usize::from(regs.chr[2 + slot / 2]) * 2 + slot % 2,
            95 => paired_chr_bank(regs.chr, slot),
            112 => self.mapper112_chr_bank(slot),
            77 if slot >= 2 => return Some((true, slot * KIB)),
            77 => usize::from(regs.chr[0]) * 2 + slot,
            93 if regs.ram_control == 0 => return None,
            173 => self.txc173_chr_bank()? * 8 + slot,
            83 | 264 => self.yoko_chr_bank(slot),
            90 | 209 | 211 => self.jy_chr_bank(slot),
            514 if regs.prg[0] & 0x80 != 0 && regs.select & 1 != 0 => slot | 4,
            91 | 156 | 518 => self.small_asic_chr_bank(slot),
            41 | 190 | 193 | 246 => self.unlicensed_chr_bank(slot),
            13 => usize::from(regs.chr[slot / 4]) * 4 + slot % 4,
            185 if regs.chr[0] + 4 != self.config.submapper => return None,
            185 => slot,
            234 => self.maxi15_chr_bank(slot),
            252 | 253 => return self.waixing_vrc4_chr_location(slot),
            _ => usize::from(regs.chr[0]) * 8 + slot,
        };
        let ram = self.chr.is_empty()
            || (self.config.mapper == 119 && bank & 0x40 != 0)
            || self.mixed_chr_ram(bank)
            || self.waixing_pattern_ram(bank);
        let len = if ram {
            self.config.chr_ram + self.config.chr_nvram
        } else {
            self.chr.len()
        };
        let bank = match self.config.mapper {
            118 => bank & 0x7f,
            119 if ram => bank & 7,
            119 => bank & 0x3f,
            _ => bank,
        };
        (len != 0).then(|| (ram, (bank * KIB) % len))
    }

    /// Resolve the complete byte address for chips with sub-page wiring.
    fn pattern_location(&self, addr: u16) -> Option<(bool, usize)> {
        let regs = &self.state.regs;
        match self.config.mapper {
            164 | 257 => Some((true, regs.pec_chr_offset(addr))),
            560 => regs
                .basic_chr_offset(self.config.submapper, addr)
                .map(|offset| (false, offset)),
            _ => {
                let (ram, base) = self.chr_location(usize::from(addr >> 10))?;
                Some((ram, base + usize::from(addr & 0x03ff)))
            }
        }
    }

    fn read_chr(&self, ram: bool, offset: usize) -> u8 {
        if ram {
            self.chr_ram
                .as_ref()
                .and_then(|chip| chip.get(offset))
                .unwrap_or(0)
        } else {
            self.chr.get(offset).copied().unwrap_or(0)
        }
    }

    /// Smallest pattern-table bank controlled by a single register.
    #[must_use]
    pub const fn chr_bank_size(&self) -> usize {
        match self.config.mapper {
            4 | 16 | 18 | 32 | 33 | 48 | 64 | 65 | 80 | 88 | 90 | 118 | 119 | 126 | 154 | 159
            | 207 | 208 | 209 | 210 | 211 | 249 | 252 | 253 | 422 | 513 | 534 => KIB,
            37 | 47 | 95 => KIB,
            112 => KIB,
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => KIB,
            121 | 123 | 195 | 219 | 262 | 263 | 512 => KIB,
            158 | 176 | 298 | 516 | 542 | 544 => KIB,
            523 => 2 * KIB,
            12 | 187 | 191 | 194 => KIB,
            224 | 268 => KIB,
            76 => 2 * KIB,
            165 => 4 * KIB,
            552 | 555 => KIB,
            162 | 163 | 164 | 168 => 4 * KIB,
            137 => KIB,
            138 | 139 | 141 => 2 * KIB,
            68 => 2 * KIB,
            77 => 2 * KIB,
            67 => 2 * KIB,
            75 | 184 => 4 * KIB,
            83 if self.config.submapper == 1 => 2 * KIB,
            264 => 2 * KIB,
            14 | 116 | 117 | 292 => KIB,
            91 => 2 * KIB,
            156 => KIB,
            257 | 514 | 518 | 547 | 560 => 4 * KIB,
            190 | 193 | 246 => 2 * KIB,
            83 => KIB,
            13 | 27 | 96 | 497 => 4 * KIB,
            _ => 8 * KIB,
        }
    }

    /// Physical CHR page selected by a pattern-table address. RAM pages in
    /// mixed TQROM space follow the ROM pages.
    #[must_use]
    pub fn mapped_chr_page(&self, addr: u16) -> Option<u16> {
        if self.wired_ciram_offset(addr).is_some() {
            return None;
        }
        let (ram, offset) = self.pattern_location(addr & 0x1fff)?;
        let base = if ram { self.chr.len() } else { 0 };
        u16::try_from((base + offset) / KIB).ok()
    }

    /// Read either physical CHR chip using the debugger's combined address space.
    #[must_use]
    pub fn physical_chr_byte(&self, offset: usize) -> Option<u8> {
        if offset < self.chr.len() {
            return self.chr.get(offset).copied();
        }
        self.chr_ram
            .as_ref()?
            .bytes()
            .get(offset - self.chr.len())
            .copied()
    }

    /// Advance the RAMBO-1 A12 filter by one actual PPU dot.
    pub fn tick_ppu_dot(&mut self) {
        if matches!(self.config.mapper, 64 | 158) {
            self.state.irq.tick_dot();
        }
    }

    fn peek_special_cpu(&self, addr: u16) -> Option<CpuReadResult> {
        if let Some(read) = self.jy_peek_cpu(addr) {
            return Some(read);
        }
        if self.config.mapper == 164 && (0x6000..0x8000).contains(&addr) {
            return Some(
                self.auxiliary
                    .as_ref()
                    .and_then(|ram| ram.get(usize::from(addr - 0x6000) % ram.len()))
                    .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven),
            );
        }
        if let Some(value) = self.read_microwire_port(addr) {
            return Some(CpuReadResult::Partial { value, mask: 4 });
        }
        if let Some(value) = self.read_208_protection(addr) {
            return Some(CpuReadResult::Driven(value));
        }
        if self.waixing_ir_sensor(addr) {
            return Some(CpuReadResult::Partial { value: 0, mask: 1 });
        }
        if self.config.mapper == 257 && addr & 0xf700 == 0x5300 {
            return Some(CpuReadResult::Partial { value: 0, mask: 2 });
        }
        if self.config.mapper == 555 && (0x5800..0x6000).contains(&addr) {
            return Some(CpuReadResult::Driven(self.state.regs.event2_status()));
        }
        if self.config.mapper == 547 && matches!(addr, 0xdc00 | 0xdd00) {
            return Some(CpuReadResult::Driven(self.state.regs.qta_translation(addr)));
        }
        if self.config.mapper == 188 && (0x6000..0x8000).contains(&addr) {
            return Some(karaoke::IDLE);
        }
        if self.config.mapper == 515 {
            return noraebang::peek_noraebang_cpu(addr);
        }
        if self.config.mapper == 328 && rt01::weak_cells(addr) {
            return Some(CpuReadResult::Driven(self.state.regs.rt01_weak_byte()));
        }
        if self.config.mapper == 553 && (0x8000..0xc000).contains(&addr) {
            return Some(CpuReadResult::Driven(0x3a));
        }
        None
    }
}

impl NesBoardTrait for Tier2Board {
    fn observe_cpu(&mut self, addr: u16, op: CpuBusOp, data: u8, _m2_cycle: u64) {
        // Higher addresses also reach write_cpu. Internal RAM and I/O do not.
        if self.config.mapper == 292 && addr < 0x4020 && op == CpuBusOp::Write {
            self.state.regs.outer = data;
        }
        if jy_company::handles(self.config.mapper) && op == CpuBusOp::Write {
            self.jy_observe_cpu_write();
        }
    }

    fn write_cpu(&mut self, addr: u16, mut value: u8, m2_cycle: u64) -> Option<AudioStrobe> {
        if self.config.mapper == 164 && (0x6000..0x8000).contains(&addr) {
            if let Some(ram) = &mut self.auxiliary {
                let offset = usize::from(addr - 0x6000) % ram.len();
                let _ = ram.set(offset, value);
            }
            return None;
        }
        if self.config.mapper == 198 && (0x5000..0x6000).contains(&addr) {
            if let Some(ram) = &mut self.auxiliary {
                let _ = ram.set(usize::from(addr & 0x0fff), value);
            }
            return None;
        }
        if let Some(offset) = self.ram_offset(addr, true) {
            if offset >= 8 * KIB
                && let Some(unit) = &mut self.qta
            {
                let _ = unit.work.set(offset - 8 * KIB, value);
            } else if let Some(ram) = &mut self.prg_ram {
                let _ = ram.set(offset, value);
            }
        }
        if self.config.conflicts
            && let Some(offset) = self.prg_rom_offset(addr)
        {
            value &= self.prg[offset];
        }
        match self.config.mapper {
            4 | 249 => self.write_t9552(addr, value),
            16 | 153 | 157 | 159 => self.write_bandai(addr, value, m2_cycle),
            164 | 558 => self.write_microwire_board(addr, value),
            168 => self.write_racermate(addr, value),
            208 | 513 => self.write_mmc3_extra(addr, value),
            18 | 32 | 33 | 48 | 65 | 68 | 75 | 80 | 207 => self.write_licensed(addr, value),
            547 => self.write_qta(addr, value),
            552 => self.write_x1_017(addr, value),
            137..=139 | 141 | 150 | 243 => self.write_sachen(addr, value),
            162 | 163 | 178 | 551 => self.write_waixing(addr, value),
            67 => self.write_sunsoft3(addr, value),
            73 => self.write_vrc3(addr, value),
            64 | 88 | 118 | 119 | 154 | 158 | 210 => self.write_namco_tengen(addr, value),
            105 => self.write_event(addr, value),
            555 => self.write_event2(addr, value),
            36 | 132 | 136 | 147 | 172 | 173 => self.write_txc(addr, value),
            83 | 264 => self.write_yoko(addr, value),
            90 | 209 | 211 => self.write_jy(addr, value),
            14 | 116 => self.state.write_huang(addr, value),
            292 => self.state.write_bmw(addr, value),
            104 => self.state.regs.write_pegasus(addr, value),
            117 => self.write_future_media(addr, value),
            257 | 514 | 560 => self.write_education(addr, value),
            91 if self.config.submapper == 1 => self.write_ej(addr, value),
            91 | 156 | 518 => self.write_small_asic(addr, value),
            38 | 41 | 107 | 133 | 143 | 144 | 145 | 149 | 193 => self.write_unlicensed(addr, value),
            81 | 190 | 228 | 246 => self.write_unlicensed(addr, value),
            72 => self.write_jf17(addr, value),
            86 => self.write_jf13(addr, value),
            92 => self.write_jf17(addr, value),
            37 | 47 => self.write_mmc3_multicart(addr, value),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.write_mmc3_clone(addr, value),
            mapper if mmc3_variants::handles(mapper) => self.write_mmc3_variant(addr, value),
            121 | 195 | 199 => self.write_mmc3_board(addr, value),
            165 => self.write_mapper165(addr, value),
            176 | 523 => self.write_8025(addr, value),
            298 | 542 | 544 => self.write_vrc_variant(addr, value),
            516 => self.write_cocoma(addr, value),
            12 | 187 | 191 | 194 | 245 => self.write_mmc3_wiring(addr, value),
            224 | 268 => self.write_aa6023(addr, value),
            126 | 422 | 534 => self.write_ing022(addr, value),
            76 => self.write_namco_tengen(addr, value),
            112 => self.write_mapper112(addr, value),
            95 => self.write_namco_tengen(addr, value),
            177 | 240 | 241 => self.write_data_latch(addr, value),
            227 | 242 => self.write_address_latch(addr),
            167 => self.write_mapper167(addr, value),
            27 | 244 | 285 | 481 | 497 | 521 | 533 => self.write_simple_latch(addr, value),
            328 | 355 | 553 => {} // RT-01, 3D-BLOCK and the 3013 have no writable latch.
            216 => self.write_mapper216(addr),
            234 => self.latch_maxi15(addr, value),
            252 | 253 => self.write_waixing_vrc4(addr, value),
            515 => return self.write_noraebang(addr, value),
            519 => self.write_mapper519(addr, value),
            _ => self.write_discrete(addr, value),
        }
        None
    }

    fn observe_ppu_addr(&mut self, addr14: u16, m2_cycle: u64) {
        match self.config.mapper {
            96 => self.state.regs.observe_oeka(addr14),
            497 => self.state.regs.observe_logo(addr14),
            157 => self.datach_select(addr14, m2_cycle),
            48 | 64 | 117 | 158 => {
                self.state
                    .irq
                    .observe(self.config.mapper, self.config.submapper, addr14);
            }
            83 | 264 => self.observe_yoko(addr14),
            90 | 209 | 211 => self.jy_observe_ppu_addr(addr14),
            91 if self.config.submapper == 0 => self.state.irq.observe_mapper91(addr14),
            164 | 257 => self.state.regs.observe_pec(addr14),
            514 | 518 => self.observe_dance2000(addr14),
            14 | 116 if !self.state.mmc3_connected() => {}
            4 | 14 | 116 | 118 | 119 | 208 | 249 | 292 | 513 | 555 => self
                .state
                .mmc3
                .observe_a12(super::mmc3::Mmc3Revision::Standard, addr14),
            37 | 47 => self
                .state
                .mmc3
                .observe_a12(super::mmc3::Mmc3Revision::Standard, addr14),
            // The A12 input of the mapper 245 chip is grounded.
            12 | 187 | 191 | 194 => self
                .state
                .mmc3
                .observe_a12(mmc3_wirings::revision(self.config.mapper), addr14),
            176 | 516 | 523 => self
                .state
                .mmc3
                .observe_a12(super::mmc3::Mmc3Revision::Standard, addr14),
            121 | 123 | 195 | 198 | 199 | 219 | 262 | 263 | 512 => self
                .state
                .mmc3
                .observe_a12(super::mmc3::Mmc3Revision::Standard, addr14),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self
                .state
                .mmc3
                .observe_a12(mmc3_clones::revision(self.config.mapper), addr14),
            224 | 268 => self
                .state
                .mmc3
                .observe_a12(super::mmc3::Mmc3Revision::Alternate, addr14),
            126 | 422 | 534 => self.observe_ing022(addr14),
            162 | 163 => self.observe_waixing(addr14),
            165 => self.observe_mapper165(addr14),
            _ => {}
        }
    }

    fn tick_m2(&mut self, m2_cycle: u64) {
        self.state.irq.tick(self.config.mapper);
        match self.config.mapper {
            157 => self.tick_datach(m2_cycle),
            16 | 159 => self.advance_eeprom(m2_cycle),
            91 if self.config.submapper == 1 => self.state.irq.tick_ej(),
            14 | 116 => {
                self.state.regs.rom_timer = self.state.regs.rom_timer.saturating_sub(1);
                if self.state.mmc3_connected() {
                    self.state.mmc3.tick_a12_low();
                }
            }
            68 | 104 => self.state.regs.rom_timer = self.state.regs.rom_timer.saturating_sub(1),
            105 => self.tick_event(),
            555 => self.tick_event2(),
            83 | 264 => self.tick_yoko(),
            90 | 209 | 211 => self.jy_tick_m2(),
            4 | 118 | 119 | 165 | 208 | 249 | 292 | 513 => self.state.mmc3.tick_a12_low(),
            37 | 47 => self.state.mmc3.tick_a12_low(),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.state.mmc3.tick_a12_low(),
            121 | 123 | 195 | 198 | 199 | 219 | 262 | 263 | 512 => self.state.mmc3.tick_a12_low(),
            176 | 516 | 523 => self.state.mmc3.tick_a12_low(),
            12 | 187 | 191 | 194 => self.state.mmc3.tick_a12_low(),
            126 | 224 | 268 | 422 | 534 => self.state.mmc3.tick_a12_low(),
            _ => {}
        }
    }

    fn irq_asserted(&self) -> bool {
        self.state.irq.pending()
            || self.jy_irq_pending()
            || (self.state.mmc3.pending()
                && self.state.mmc3_connected()
                && !self.aa6023_nrom_mode())
    }

    fn reset_m2_only(&mut self) {
        if self.config.mapper == 555 {
            self.state.regs = Tier2State::cold().regs;
            self.state.mmc3 = Mmc3State::cold(self.config.mirroring);
            return;
        }
        if self.config.mapper == 547 {
            // VRC5 retains its M2 counter and bank latches on console reset.
            return;
        }
        // Other boards clear IRQ and licensing clocks but retain EEPROM data.
        self.state.irq = Irq::cold();
        self.jy_reset_irq();
        self.state.mmc3.reset_irq();
        if !matches!(self.config.mapper, 83 | 104 | 252 | 253 | 264) {
            // Yoko RAM, the Pegasus power-on hold and Waixing VRC4 high
            // CHR nibbles survive a console reset.
            self.state.regs.rom_timer = 0;
        }
        if self.config.mapper == 37 {
            // The console restarts the lockout chips, which clear this latch.
            self.state.regs.outer = 0;
        }
        if self.config.mapper == 560 {
            self.state.regs.prg[0] = 1;
        }
        self.reset_mmc3_clone();
        if self.config.mapper == 105 {
            self.state.regs.outer = 0;
        }
        if self.config.mapper == 168 {
            self.state.irq.power_racermate();
        }
        if matches!(self.config.mapper, 164 | 558) {
            self.reset_microwire_board();
        }
        if matches!(self.config.mapper, 162 | 163) {
            self.reset_waixing();
        }
        if matches!(self.config.mapper, 227 | 242) {
            self.reset_address_latch();
        }
        if self.config.mapper == 234 {
            self.reset_maxi15();
        }
        if self.config.mapper == 519 {
            self.reset_mapper519();
        }
        self.reset_unlicensed();
        if matches!(self.config.mapper, 224 | 268) {
            self.reset_aa6023();
        }
        if matches!(self.config.mapper, 126 | 422 | 534) {
            self.reset_ing022();
        }
    }

    fn prg_rom_len(&self) -> usize {
        self.prg.len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg.get(offset).copied()
    }

    fn read_cpu(&mut self, addr: u16, open_bus: u8, _m2_cycle: u64) -> CpuReadResult {
        let read = self.peek_cpu(addr, open_bus);
        if self.config.mapper == 292 {
            self.state.read_bmw(addr);
        }
        if self.config.mapper == 234
            && let CpuReadResult::Driven(value) = read
        {
            self.latch_maxi15(addr, value);
        }
        if self.config.mapper == 328 && rt01::weak_cells(addr) {
            self.state.regs.step_rt01();
        }
        read
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        if self.config.mapper == 547 && matches!(addr, 0xdc00 | 0xdd00) {
            return None;
        }
        let selected = addr >= 0x8000
            || (self.config.mapper == 542 && addr >= 0x6000)
            || (jy_company::handles(self.config.mapper) && addr >= 0x6000 && self.jy_prg_at_6000())
            || (matches!(self.config.mapper, 83 | 264) && self.yoko_low_window(addr));
        selected.then(|| self.prg_offset(addr)).flatten()
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        if (0x6000..0x7000).contains(&addr)
            && let Some(value) = self.state.microwire()
        {
            return CpuReadResult::Partial { value, mask: 1 };
        }
        if let Some(read) = self.peek_special_cpu(addr) {
            return read;
        }
        if let Some(offset) = self.prg_rom_offset(self.mapper519_read_addr(addr)) {
            let rom = self.prg[offset];
            if self.config.mapper == 533 && addr & 0xf000 == 0xe000 {
                return CpuReadResult::Driven((rom & 0xf0) | self.state.regs.chr[0]);
            }
            return CpuReadResult::Driven(rom);
        }
        if matches!(self.config.mapper, 137..=139 | 141 | 150 | 243)
            && let Some(value) = self.sachen_read(addr)
        {
            return CpuReadResult::Partial { value, mask: 7 };
        }
        if let Some(value) = self.kasheng_read_back(addr) {
            return CpuReadResult::Driven(value);
        }
        if matches!(self.config.mapper, 83 | 264)
            && let Some(read) = self.yoko_read(addr)
        {
            return read;
        }
        if self.config.mapper == 262 && addr & 0xc100 == 0x4100 {
            return CpuReadResult::Partial {
                value: 0,
                mask: 0x80,
            };
        }
        if self.config.mapper == 198 && (0x5000..0x6000).contains(&addr) {
            return self
                .auxiliary
                .as_ref()
                .and_then(|ram| ram.get(usize::from(addr & 0x0fff)))
                .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven);
        }
        if let Some(read) = self.mmc3_wiring_read(addr) {
            return read;
        }
        if let Some(value) = self.speech_status(addr) {
            return CpuReadResult::Partial { value, mask: value };
        }
        if let Some(read) = self.unlicensed_read(addr) {
            return read;
        }
        if let Some(read) = self.mapper216_read(addr) {
            return read;
        }
        if let Some(value) = self.waixing_feedback(addr) {
            return CpuReadResult::Partial { value, mask: 4 };
        }
        if self.reads_solder_pads(addr) {
            return CpuReadResult::Partial { value: 0, mask: 7 };
        }
        if (0x6000..0x8000).contains(&addr) && (self.eeprom.is_some() || self.datach.is_some()) {
            return CpuReadResult::Partial {
                value: (u8::from(self.serial_output()) << 4) | self.scanner_output(),
                mask: if self.datach.is_some() { 0x18 } else { 0x10 },
            };
        }
        let byte = self.ram_offset(addr, false).and_then(|offset| {
            if offset >= 8 * KIB
                && let Some(unit) = &self.qta
            {
                unit.work.bytes().get(offset - 8 * KIB)
            } else {
                self.prg_ram.as_ref()?.bytes().get(offset)
            }
        });
        if matches!(self.config.mapper, 36 | 132 | 136 | 147 | 172 | 173) {
            return self.peek_txc(addr);
        }
        // The X1-017 pulls the data bus down, so nothing below ROM floats.
        if byte.is_none() && self.config.mapper == 552 {
            return CpuReadResult::Driven(0);
        }
        byte.map_or(CpuReadResult::OpenBus, |&value| {
            CpuReadResult::Driven(value)
        })
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        if self.config.mapper == 560 {
            self.latch_basic_tile(addr14);
        }
        if jy_company::handles(self.config.mapper) {
            self.jy_on_ppu_read();
            let byte = self.peek_ppu(addr14, ciram);
            self.jy_update_chr_latch(addr14);
            return byte;
        }
        self.peek_ppu(addr14, ciram)
    }

    fn read_background(&mut self, addr14: u16, ciram: &[u8; 2048], m2_cycle: u64) -> u8 {
        if self.config.mapper == 547 {
            self.qta_background(addr14, ciram)
        } else {
            self.read_ppu(addr14, ciram, m2_cycle)
        }
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 >= 0x2000 {
            if addr14 >= 0x3000 && self.splits_nametables() {
                // The bus keeps the low address byte (item 24, `U-3467`).
                return addr14.to_le_bytes()[0];
            }
            if self.sachen_vram_selected()
                && let Some(vram) = &self.auxiliary
            {
                return vram.get(usize::from(addr14 & 0x0fff)).unwrap_or(0);
            }
            return self.nametable_chr_offset(addr14).map_or_else(
                || ciram[self.nametable_offset(addr14)],
                |(ram, offset)| self.read_chr(ram, offset),
            );
        }
        if let Some(offset) = self.wired_ciram_offset(addr14) {
            return ciram[offset];
        }
        let Some((ram, offset)) = self.pattern_location(addr14) else {
            return match self.config.mapper {
                // The bus keeps the low address byte, and a resistor pulls
                // D0 high (item 17, `U-3456`).
                185 => addr14.to_le_bytes()[0] | 1,
                173 => addr14.to_le_bytes()[0],
                _ => 0,
            };
        };
        if ram && self.racermate_chr_blocked(offset) {
            return addr14.to_le_bytes()[0];
        }
        self.read_chr(ram, offset)
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if self.config.mapper == 560
            && addr14 & 0x2400 == 0x2400
            && let Some(shadow) = &mut self.auxiliary
        {
            let _ = shadow.set(usize::from(addr14 & 0x03ff), value);
        }
        if addr14 >= 0x2000 && self.config.mapper == 547 && self.state.regs.ram_control != 0 {
            let index = self.nametable_offset(addr14);
            if let Some(shadow) = self.qtram_mut() {
                let _ = shadow.set(index, value);
            }
            return;
        }
        if addr14 >= 0x2000 && jy_company::handles(self.config.mapper) {
            // J.Y. Company ROM nametables redirect PPU reads only; writes
            // still update the selected CIRAM page.
            ciram[self.nametable_offset(addr14)] = value;
            return;
        }
        if addr14 >= 0x2000
            && self.sachen_vram_selected()
            && let Some(vram) = &mut self.auxiliary
        {
            let _ = vram.set(usize::from(addr14 & 0x0fff), value);
            return;
        }
        let offset = if addr14 >= 0x2000 {
            if addr14 >= 0x3000 && self.splits_nametables() {
                None
            } else if let Some((ram, offset)) = self.nametable_chr_offset(addr14) {
                ram.then_some(offset)
            } else {
                ciram[self.nametable_offset(addr14)] = value;
                None
            }
        } else if let Some(offset) = self.wired_ciram_offset(addr14) {
            ciram[offset] = value;
            None
        } else if matches!(self.config.mapper, 514 | 518) {
            // The automatic CHR-RAM switch applies to reads only.
            Some(usize::from(addr14))
        } else {
            self.pattern_location(addr14)
                .filter(|&(ram, offset)| {
                    ram && !self.chr_ram_locked() && !self.racermate_chr_blocked(offset)
                })
                .map(|(_, offset)| offset)
        };
        if let Some((offset, ram)) = offset.zip(self.chr_ram.as_mut()) {
            let _ = ram.set(offset, value);
        }
        self.observe_waixing_write(addr14);
    }

    fn mirroring(&self) -> Mirroring {
        let raw = match self.config.mapper {
            14 | 116 => self.state.huang_mirroring(),
            4 | 119 | 165 | 249 | 292 | 513 | 555 => self.state.mmc3.mirroring,
            208 if self.config.submapper == 1 => self.state.mmc3.mirroring,
            37 | 47 | 516 => self.state.mmc3.mirroring,
            158 | 544 => return self.wired_mirroring(),
            45 | 74 | 114 | 115 | 189 | 192 | 215 | 250 => self.state.mmc3.mirroring,
            512 if self.sachen_vram_selected() => return Mirroring::FourScreen,
            mapper if mmc3_variants::handles(mapper) => self.state.mmc3.mirroring,
            121 | 195 | 199 => self.state.mmc3.mirroring,
            12 | 187 | 191 | 194 | 245 => self.state.mmc3.mirroring,
            176 => return self.mirroring_8025(),
            126 | 224 | 268 | 422 | 534 => self.state.mmc3.mirroring,
            95 => return self.namcot3425_mirroring(),
            137..=139 | 141 | 150 | 243 => return self.sachen_mirroring(),
            90 | 209 | 211 => return self.jy_mirroring(),
            _ => self.state.regs.mirroring,
        };
        Mirroring::from_u8(raw).unwrap_or(self.config.mirroring)
    }

    fn nvram_dirty(&self) -> bool {
        let chr_dirty = self
            .chr_ram
            .as_ref()
            .zip(self.confirmed_chr.as_deref())
            .is_some_and(|(ram, baseline)| &ram.bytes()[self.config.chr_ram..] != baseline);
        nvram_changed(self.prg_ram.as_ref(), self.confirmed_prg.as_deref())
            || chr_dirty
            || self.datach.as_ref().is_some_and(|unit| unit.dirty())
    }

    fn clear_nvram_dirty(&mut self) {
        acknowledge(self.prg_ram.as_ref(), self.confirmed_prg.as_deref_mut());
        if let (Some(ram), Some(baseline)) =
            (self.chr_ram.as_ref(), self.confirmed_chr.as_deref_mut())
        {
            let durable = &ram.bytes()[self.config.chr_ram..];
            if durable.len() == baseline.len() {
                baseline.copy_from_slice(durable);
            }
        }
        if let Some(unit) = &mut self.datach {
            unit.confirm();
        }
    }
}

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
fn ram_block(key: u8, battery: bool, len: usize) -> Option<MemBlock> {
    (len != 0).then(|| {
        MemBlock::new(
            MemId {
                path: CART_MEM_PATH,
                key,
            },
            if battery {
                MemClass::Durable
            } else {
                MemClass::Volatile
            },
            len,
        )
    })
}

fn paired_chr_bank(regs: [u8; 8], slot: usize) -> usize {
    if slot < 4 {
        usize::from(regs[slot / 2]) + slot % 2
    } else {
        usize::from(regs[slot - 2])
    }
}

const fn hv(horizontal: bool) -> Mirroring {
    if horizontal {
        Mirroring::Horizontal
    } else {
        Mirroring::Vertical
    }
}

const fn one_screen(high: bool) -> Mirroring {
    if high {
        Mirroring::OneScreenHigh
    } else {
        Mirroring::OneScreenLow
    }
}

const fn vh_screen(value: u8) -> Mirroring {
    if value & 2 == 0 {
        hv(value & 1 != 0)
    } else {
        one_screen(value & 1 != 0)
    }
}
