// SPDX-License-Identifier: MPL-2.0
//! 3DO Control Port (PBUS), battery-backed SRAM (NVRAM), Kanji ROM, and FMV cartridge survey —
//! MADAM / CLIO / Anvil I/O subsystems, KYO pad gate array, BA6162F / 32 KiB SRAM, and
//! Woody / C-Cube CL450 / TI TMS320AV110 / LSI L64111 expansion hardware.
//!
//! # Used in
//!
//! All Opera-class 3DO Interactive Multiplayer consoles and arcade boards:
//!
//! - **Panasonic FZ-1** (NTSC-U, PAL-E, NTSC-J `FZ-1J`) — discrete MADAM + CLIO
//!   (Red/Green revisions), 32 KiB battery-backed SRAM, DE-9 Control Port, 68-pin AV I/O
//!   FMV expansion slot; `FZ-1J` adds a 1 MiB Kanji mask ROM bank-switched via CLIO `ADBIO`.
//! - **Panasonic FZ-10** (NTSC-U, PAL-E, NTSC-J `FZ-10J` / `FZ-10JA`) — later units
//!   integrate MADAM + CLIO into the Anvil ASIC; `FZ-10JA` carries a 1 MiB Kanji ROM
//!   accessible via Anvil Big Trace space (`0x0380_0000`) when enabled in MADAM's feature
//!   register (`0x0330_0044`).
//! - **`GoldStar` GDO-101M / GDO-202M / GDO-203** — Anvil or discrete MADAM/CLIO with
//!   32 KiB SRAM (`GM76C256ALLFW70`), Control Port, and `GoldStar` Digital Video Module
//!   (FMV) slot.
//! - **Sanyo TRY IMP-21J** (NTSC-J) — Preen MADAM/CLIO, Control Port, 32 KiB SRAM, and
//!   Japanese Kanji ROM.
//! - **American Laser Games 3DO arcade systems** (*Mad Dog II*, *Crime Patrol*,
//!   *Shootout at Old Tucson*, *Orbatak*) — Opera board paired with arcade PBUS light guns
//!   or mouse-protocol trackballs plus an extended arcade-button pod (`0xC0`).
//!
//! Cross-reference firmware hashes and console profiles with S-3DO-SYS (#433) and
//! P-3DO-FW (#427).
//!
//! # Overview
//!
//! This specification covers four peripheral and storage subsystems exposed on the 3DO
//! system bus outside the core CPU, graphics/CEL engine, DSP, and CD-ROM drive:
//!
//! 1. **Control Port (PBUS / Player Bus):** A single 9-pin D-sub (DE-9) synchronous serial
//!    daisy-chain bus driven by a dedicated MADAM DMA engine (`0x0330_0570..0x0330_057F`,
//!    enabled via `MCTL` bit 15, completing on CLIO `INT1` bit 0). Each field during
//!    vertical blanking, MADAM holds `PBCLK` high for a slow framing pulse (~1 ms) to latch
//!    every daisy-chained peripheral's shift register and then shifts bidirectional serial
//!    data (`PBDO` out, `PBDI` in) in 32-bit word transfers. The cable also routes buffered
//!    stereo analog audio from the console DAC to controller headphone amplifiers, switched
//!    by outgoing PBUS control bits (`official` \[3]\[4], `official (vendor source)` \[5]).
//! 2. **Battery-backed SRAM (NVRAM):** 32 KiB of 8-bit static RAM backed by a 3 V lithium
//!    cell (`CR2354` + `BA6162F` supervisor on FZ-1). Mapped on MADAM's Slow Bus at
//!    `0x0314_0000..0x0317_FFFF` (128 KiB base plus 128 KiB mirror) with a **4-byte CPU
//!    word stride** per SRAM byte (`bits 7:0` valid; upper 24 bits read as zero and ignore
//!    writes). Portfolio OS formats NVRAM as a flat, big-endian, doubly-linked block
//!    filesystem (`LinkedMemDisk`, structure version 2) rooted at an Opera `DiscLabel`
//!    header (`official` \[3], `consensus` \[1]\[2]\[5]).
//! 3. **Kanji ROM:** Optional 1 MiB mask ROM fitted to Japanese consoles (`FZ-1J`,
//!    `FZ-10JA`, Sanyo `IMP-21J`) containing Shift-JIS `JFNT` bitmap fonts mounted by
//!    Portfolio OS as `ram` unit 5. Green-chipset boards bank-switch it onto the main ROM
//!    aperture (`0x0300_0000`) through CLIO `ADBIO` bit 2; Anvil-chipset boards map it in
//!    Big Trace space (`0x0380_0000`) gated by MADAM `AnvilFeature` bit 5
//!    (`official (vendor source)` \[5]; emulators \[1]\[2] model the `ADBIO` path only).
//! 4. **FMV Cartridge (survey only, post-demo #903):** Optional hardware MPEG-1 Video CD
//!    and full-motion-video expansion module connected to the 68-pin AV I/O port. A bridge
//!    ASIC codenamed **Woody** (Uncle bus protocol) exposes registers at
//!    `0x0340_C000..0x0340_C038`, an indirect boot/microcode ROM, and four dedicated MADAM
//!    DMA channels bridging RAM to a **C-Cube CL450** MPEG-1 video decoder and either a
//!    **TI TMS320AV110** or **LSI L64111** MPEG-1 audio decoder (`official` \[3],
//!    `official (vendor source)` \[5]).
//!
//! ## Provenance and clean-room separation
//!
//! This specification was authored from reference emulator source (Opera libretro pinned
//! at `ad9d717a44076282f059830ddf52f716bbd844d2` with all legacy per-game hacks disabled
//! and absent; MAME pinned at `043dda967f580d5d926124c2f866b9e5ce46f663`), official period
//! documentation (Panasonic FZ-1 Technical Guide and schematics, Patent WO 94/10636 A1,
//! 3dodev.com hardware references), and period vendor OS source (`trapexit/portfolio_os`
//! pinned at `bee7b0c8e4287083c73cb5497b658880c9e7af8e`). Because the research author
//! inspected reference emulator source and period vendor source under
//! `docs/process/CLEAN-ROOM.md`, **the author of this specification will NOT implement
//! this component**. Implementation must work exclusively from this specification and
//! independent tests.
//!
//! # Register / port map
//!
//! ## 1. MADAM / CLIO Control Port (PBUS) DMA registers
//!
//! ```text
//! Address        Chip   Name        Access  Bit fields / function
//! 0x0330_0008    MADAM  MCTL        R/W     Bit 15 = PLAYXEN (1: arm/active PBUS DMA;
//!                                           cleared by hardware on DMA completion)
//! 0x0330_0570    MADAM  PBUS_DST    R/W     Destination RAM address for incoming PBUS
//!                                           words (word-aligned, increments by 4)
//! 0x0330_0574    MADAM  PBUS_LEN    R/W     Transfer length in bytes minus 4 (e.g. 196
//!                                           for 200-byte frame); decrements by 4 per
//!                                           word; idle/done sentinel is 0xFFFF_FFFC (-4)
//! 0x0330_0578    MADAM  PBUS_SRC    R/W     Source RAM address for outgoing PBUS words
//!                                           (word-aligned, increments by 4; Opera treats
//!                                           as progress counter only — see §2)
//! 0x0330_057C    MADAM  PBUS_REF    R/W     Subchannel 3 (DRAM refresh register slot)
//! 0x0340_0040    CLIO   INT0_SET    R/W1S   Bit 31 = secondary IRQ summary (INT1 pending)
//! 0x0340_0060/64 CLIO   INT1_S/C    R/W     Bit 0 = INT1_PLYINT (PBUS DMA complete FIQ)
//! 0x0340_0068/6C CLIO   INT1_EN_S/C R/W     Bit 0 = enable INT1_PLYINT
//! ```
//!
//! ## 2. Control Port DE-9 physical connector pinout (console side)
//!
//! Verified against Panasonic FZ-1 Technical Guide §4-4-3/§4-4-4 and FZ-1 Main Schematic
//! Sheet 2 (`CN900` / `CN901` / `CN540`) \[3]\[7]:
//!
//! ```text
//! Pin  Signal   Dir (Console)  Electrical / function
//! 1    PBRAG    Out (GND)      Right-channel analog audio ground (tied to system GND)
//! 2    PBVCC    Out (+5 V)     +5 V supply (tied to pin 5 on CN900 via LC900)
//! 3    PBRA     Out (Analog)   Right-channel line-level audio (100 ohm series R904)
//! 4    PBLA     Out (Analog)   Left-channel line-level audio (100 ohm series R903)
//! 5    PBVCC    Out (+5 V)     +5 V supply (250 mA max budget across entire chain)
//! 6    PBDO     Out (TTL)      Serial data out from MADAM to daisy chain (150 ohm R544)
//! 7    PBCLK    Out (TTL)      Serial shift clock + slow VBlank Load pulse (56 ohm R543)
//! 8    PBLAG    Out (GND)      Left-channel analog audio ground (tied to system GND)
//! 9    PBDI     In  (TTL)      Serial data in from chain (150 kohm pull-up R555 to +5 V)
//! ```
//!
//! ## 3. PBUS DMA frame layout (incoming and outgoing RAM buffers)
//!
//! ```text
//! Incoming RAM buffer (at PBUS_DST, up to 200 B in Portfolio OS / 256 B in Opera):
//! +0x00..+0x03   Leading 32-bit "sludge" word (stale shift-register unload; skipped)
//! +0x04..+0x04+N Concatenated device reply packets, Pod 1 first through Pod K,
//!                MSB-first within each byte, byte-aligned per device
//! +0x04+N..end   0xFF end-of-chain pull-up bytes (from R555 when no pod drives PBDI),
//!                padded to 32-bit word boundary
//!
//! Outgoing RAM buffer (at PBUS_SRC, same byte length as incoming transfer):
//! Packed from the END of the active transfer window backward toward word 0 (LSB-to-MSB
//! within each 32-bit word), so Pod 1's output bits are clocked last and sit latched in
//! Pod 1's output register when the next slow Load pulse fires. Portfolio OS maintains a
//! parallel XOR flip-bit buffer to alternate fields (e.g. stereoscopic 3D glasses).
//! ```
//!
//! ## 4. PBUS device ID classes and framing rules
//!
//! ```text
//! Byte 0 pattern   Device class / ID                 Input bits   Output bits  Notes
//! 100x_xxxx (0x80) Standard Control Pad              16 (2 B)     2            5 buttons in byte 0
//! 101x_xxxx (0xA0) Extended Control Pad              16 (2 B)     4            5 buttons in byte 0
//! 110x_xxxx (0xC0) Super-Extended ("Silly") Pad      24 (3 B)     8            Orbatak arcade btns
//! 0xFE             Splitter Arm-1 End-of-Chain       8  (1 B)     2            "Air" sentinel
//! 0xFF             End of Chain (bus idle pull-up)   8  (1 B)     2            Terminates scan
//! 0x41             Stereoscopic 3D Glasses           8  (1 B)     4            Output-driven shutters
//! 0x42             Absolute X/Y Gun                  32 (4 B)     8            Smart gun class
//! 0x44..0x47       GameSaver (off/read/write/rsv)    8..16        8..16        Memory pod
//! 0x49             Mouse / Orbatak Trackball         32 (4 B)     2            4 btns + 2x10b delta
//! 0x4A             Air Mouse                         40 (5 B)     2            Fixed table
//! 0x4B             Keyboard (fixed ID)               24 (3 B)     16           Fixed table
//! 0x4C             Analog Joystick (legacy fixed ID) 32 (4 B)     2            Fixed table
//! 0x4D             Light Gun (GameGun / ALG)         40 (5 B)     8            20b timer + 5b hits
//! 0x4E             Graphics Tablet                   48 (6 B)     8            Fixed table
//! 0x4F             Steering Wheel                    40 (5 B)     8            Fixed table
//! 0x50             Diagnostics Controller            24 (3 B)     16           Fixed table
//! 0x51             Barcode Reader                    16 (2 B)     8            Fixed table
//! 0x52..0x54       IR / Dual-Port / Inertial         40 (5 B)     32           Fixed table
//! 0x56, 0x57       Control Port Splitter (1, 2)      32 (4 B)     32           2-arm branch hub
//! 0x58..0x7F       ROM-capable fixed-size pods       16..40       8..32        Bit 2 = hasROM
//! 0x00..0x3F       Self-describing extended pods:    variable     variable     See header below
//!                  0x01=Flightstick, 0x02=Keyboard,
//!                  0x03=IR Receiver, 0x05=Touch
//!
//! Extended header (byte 0 in 0x00..0x3F; if 0x00, next byte is high 8 bits of 16-bit ID):
//!   Header byte H = [ R(7) | JJJ(6:4) | KKKK(3:0) ]
//!     R    : 1 if pod carries downloadable driver ROM
//!     JJJ  : if < 7, inBits = (JJJ + 1) * 8;
//!            if == 7, next byte E gives inBits = (E + 1) * 8
//!     KKKK : if < 15, outBits = (KKKK + 1) * 2;
//!            if == 15, next byte F gives outBits = (F + 1) * 8
//! ```
//!
//! ## 5. Peripheral packet bit layouts (active-high: `1` = pressed)
//!
//! ```text
//! Standard 3DO Control Pad (ID 0x80 / 0xA0, 2 bytes in, 2 or 4 bits out):
//!   Byte 0: [ 7:1 | 6:0 | 5:0/1 | 4:Down | 3:Up | 2:Right | 1:Left | 0:A ]
//!   Byte 1: [ 7:B | 6:C | 5:P   | 4:X    | 3:RT | 2:LT    | 1:0    | 0:0 ]
//!   Out (2b): 00=Mute, 01=Right-to-Both, 10=Left-to-Both, 11=Stereo (HC4066 audio switch)
//!
//! Super-Extended / Arcade Button Pad (ID 0xC0, 3 bytes in, 8 bits out):
//!   Byte 0: [ 7:1 | 6:1 | 5:0   | 4:Down | 3:Up | 2:Right | 1:Left | 0:A ]
//!   Byte 1: [ 7:B | 6:C | 5:P   | 4:X    | 3:RT | 2:LT    | 1:0    | 0:0 ]
//!   Byte 2 (Orbatak): [ 7:0 | 6:0 | 5:Coin1 | 4:Coin2 | 3:0 | 2:Start2 | 1:Start1 | 0:Svc ]
//!
//! Mouse / Orbatak Trackball (ID 0x49, 4 bytes in, 2 bits out):
//!   Byte 0: 0x49 (device ID)
//!   Byte 1: [ 7:Left | 6:Middle | 5:Right | 4:Shift | 3:0 = Y_delta[9:6] ]
//!   Byte 2: [ 7:2 = Y_delta[5:0]                    | 1:0 = X_delta[9:8] ]
//!   Byte 3: [ 7:0 = X_delta[7:0]                                         ]
//!   (Y_delta and X_delta are signed 10-bit two's-complement, -512..+511; Y precedes X!)
//!
//! Light Gun — GameGun / ALG Arcade Gun (ID 0x4D, 5 bytes in, 8 bits out):
//!   Byte 0: 0x4D (device ID)
//!   Byte 1: [ 7:Trigger | 6:Service* | 5:Coin* | 4:Start* | 3:Option/Holster* |
//!             2:0       | 1:0        | 0:Counter[19] ]   (*arcade/retail sharing)
//!   Byte 2: [ 7:0 = Counter[18:11] ]
//!   Byte 3: [ 7:0 = Counter[10:3]  ]
//!   Byte 4: [ 7:5 = Counter[2:0]   | 4:0 = LinePulseCount (0..31; 0 = off-screen/no hit) ]
//!   Out (8b): [ 7:LED1 | 6:LED2 | 5:0 = unused ]
//!
//! Analog Flightstick — CH Products Flightstick Pro (ID 0x01, 9 bytes in, 24 bits out):
//!   Byte 0: 0x01 (device ID = Analog Joystick)
//!   Byte 1: 0x7B (R=0, JJJ=7 -> ext len follows, KKKK=11 -> 24 bits out)
//!   Byte 2: 0x08 (extended JJJ=8 -> (8+1)*8 = 72 bits = 9 bytes in)
//!   Byte 3: [ 7:0 = X[9:2] ]                        (unsigned 10-bit 0..1023, center 512)
//!   Byte 4: [ 7:6 = X[1:0] | 5:0 = Y[9:4] ]         (unsigned 10-bit 0..1023, center 512)
//!   Byte 5: [ 7:4 = Y[3:0] | 3:0 = Z[9:6] ]         (unsigned 10-bit throttle 0..1023)
//!   Byte 6: [ 7:2 = Z[5:0] | 1:Cap4Way(1) | 0:CapTurbulence(0) ]
//!   Byte 7: [ 7:Fire | 6:A | 5:B | 4:C | 3:HatUp | 2:HatDown | 1:HatRight | 0:HatLeft ]
//!   Byte 8: [ 7:P    | 6:X | 5:LT| 4:RT| 3:0 = 0 (unused) ]
//! ```
//!
//! ## 6. NVRAM CPU bus map and `LinkedMem` filesystem layout
//!
//! ```text
//! CPU Address            Size      Access  Mapping
//! 0x0314_0000..0x0315_FFFF  128 KiB  R/W   32 KiB SRAM at 4-byte word stride (bits 7:0);
//!                                          logical_byte = ((addr - 0x0314_0000) >> 2) & 0x7FFF
//! 0x0316_0000..0x0317_FFFF  128 KiB  R/W   Mirror of 0x0314_0000..0x0315_FFFF
//!
//! LinkedMemDisk logical byte layout (32,768 bytes, big-endian multi-byte fields):
//! Offset         Size   Structure / field
//! 0x0000..0x0083 132 B  DiscLabel:
//!                         +0x00 (1 B)  record_type = 0x01
//!                         +0x01 (5 B)  sync_bytes  = "ZZZZZ" (0x5A * 5)
//!                         +0x06 (1 B)  structure_version = 0x02 (LinkedMem)
//!                         +0x07 (1 B)  volume_flags = 0x00
//!                         +0x08 (32 B) volume_commentary (ASCII, NUL-padded)
//!                         +0x28 (32 B) volume_identifier (ASCII, "nvram\0...")
//!                         +0x48 (4 B)  volume_unique_id  = 0xFFFF_FFFF (-1)
//!                         +0x4C (4 B)  volume_block_size = 1
//!                         +0x50 (4 B)  volume_block_count = 32768 (0x0000_8000)
//!                         +0x54 (4 B)  root_unique_id    = 0xFFFF_FFFE (-2)
//!                         +0x58 (4 B)  root_dir_block_count = 0
//!                         +0x5C (4 B)  root_dir_block_size  = 1
//!                         +0x60 (4 B)  root_dir_last_avatar_index = 0
//!                         +0x64 (32 B) root_dir_avatar_list[0..7] ([0] = 0x0000_0084)
//! 0x0084..0x0097  20 B  Anchor LinkedMemBlock:
//!                         +0x00 (4 B)  fingerprint       = 0x855A_02B6
//!                         +0x04 (4 B)  flink_offset      = first entry (0x0098 if empty)
//!                         +0x08 (4 B)  blink_offset      = last entry  (0x0098 if empty)
//!                         +0x0C (4 B)  block_count       = 20 (0x14)
//!                         +0x10 (4 B)  header_block_count = 20 (0x14)
//! 0x0098..0x7FFF 32616B Doubly-linked ring of Free and File nodes:
//!                         Free node (20 B header):
//!                           fingerprint = 0x7AA5_65BD, header_block_count = 20
//!                         File node (LinkedMemFileEntry, 64 B header):
//!                           +0x00..0x13 LinkedMemBlock (fingerprint = 0xBE4F_32A6,
//!                                       header_block_count = 64, block_count = 64 + alloc)
//!                           +0x14 (4 B) byte_count (logical EOF <= block_count - 64)
//!                           +0x18 (4 B) unique_id
//!                           +0x1C (4 B) file_type (4-byte tag)
//!                           +0x20 (32B) file_name (NUL-terminated ASCII, case-insensitive)
//!                           +0x40..     contiguous file data payload
//! ```
//!
//! ## 7. Kanji ROM CPU access registers and apertures
//!
//! ```text
//! Chipset / Model      Address / Reg   Access  Mechanism
//! Green (FZ-1J, TRY?)  0x0340_0084     R/W     CLIO ADBIO: bit 6 (0x40) = bit-2 output
//!                                              enable; bit 2 (0x04) = 0 selects BIOS ROM1,
//!                                              1 selects Kanji ROM2 at 0x0300_0000..0x030F_FFFF
//! Anvil (FZ-10JA)      0x0330_0044     R/W     MADAM AnvilFeature: bit 5 (0x20) enables
//!                                              added ROM in Big Trace window
//!                      0x0380_0000     R       1 MiB Kanji ROM direct window (Anvil)
//! Opera alias (note)   0x0600_0000     R       Opera mirrors active ROM1/ROM2 here (see §10)
//! ```
//!
//! ## 8. FMV cartridge survey — Woody / Uncle register and DMA map (post-demo #903)
//!
//! ```text
//! Address        Block   Name            Access  Role (survey)
//! 0x0340_C000    Woody   FMVID/UNC_ID    R       [31:24]=0x03 (Woody), [23]=NOROM,
//!                                                [22:16]=type, [15:12]=rev, [0]=audio vendor
//!                                                (0=LSI L64111, 1=TI TMS320AV110)
//! 0x0340_C004    Woody   UNC_SYSBITS     R/W     Software revision / reserved (reads 0)
//! 0x0340_C008    Woody   ADDRREG         W       Indirect address for ROM, CL450, or AV110
//! 0x0340_C00C    Woody   ROMREG          R       Read byte from on-cartridge FMV ROM (<=2 MiB)
//! 0x0340_C010/14 Woody   FMVCNTL_S/C     R/W     Set/Clear: C13(25), skip halfwords(24:21),
//!                                                SBOF(20), GPIO(19:14), NAD(13), REX(12),
//!                                                SIZE(11), RESAMPLE(10), FMT24/16(9:8),
//!                                                VDMA_IN/OUT(7:6), ADMA_IN/OUT(5:4),
//!                                                resets(3:1), IRQ_EN(0)
//! 0x0340_C018    Woody   AUDREG          R/W     Indirect audio decoder register (low 8 bits)
//! 0x0340_C01C    Woody   VIDREG          R/W     Indirect CL450 register / low DRAM port
//! 0x0340_C020    Woody   SIZEREG         R/W     Decoded picture width[31:16] / height[15:0]
//! 0x0340_C024/28 Woody   VID1/VID2       R/W     Sync/border geometry (PPHSYNC, borders, widths)
//! 0x0340_C02C    Woody   LFSRREG         R/W     LFSR / ROM address sideband
//! 0x0340_C030    Woody   FMVSTAT         R/W     Bit 0 = Woody interrupt status/clear
//! 0x0340_C034/38 Woody   DITHER1/2       R/W     16-bit RGB dither matrices
//! 0x0330_04D0    MADAM   RAMtoUNCLE      R/W     Video bitstream DMA (RAM -> CL450)
//! 0x0330_0550    MADAM   UNCLEtoRAM      R/W     Decoded video DMA   (CL450 -> RAM)
//! 0x0330_04E0    MADAM   RAMtoEXTERNAL   R/W     Audio bitstream DMA (RAM -> AV110/L64111)
//! 0x0330_0560    MADAM   EXTERNALtoRAM   R/W     Decoded PCM DMA     (AV110/L64111 -> RAM)
//! 0x0340_0304/08 CLIO    DMA_EN_S/C      W       Bits 13/29 (Uncle in/out), 14/30 (Ext in/out)
//! 0x0340_0060..6C CLIO   INT1            R/W     Bit 2=PDINT (Woody IRQ), 4/5=Uncle DMA,
//!                                                6/7=External DMA
//! ```
//!
//! # Behaviour and quirks
//!
//! ## 1. PBUS daisy-chain topology, serial clocking, and framing
//!
//! 1. **Physical chain and pull-up:** Every 3DO console exposes a single DE-9 Control Port.
//!    Peripherals connect end-to-end in a daisy chain, with each device carrying both a
//!    captive upstream cable and a downstream pass-through socket (`official` \[3] pp. 1-4,
//!    4-9..4-10). Note an internal wording discrepancy in the Panasonic FZ-1 Technical
//!    Guide: page 1-4 states the controller cable terminates in a 9-pin D-sub **male** plug
//!    and the daisy-chain socket is **female**, whereas §4-4-3 (p. 4-10) reverses those
//!    genders; retail consoles carry a female DE-9 socket matching page 1-4. On the FZ-1
//!    mainboard (`CN540`), `PBDIN` is pulled up to `+5 V` through `R555` (150 kohm) so an
//!    unterminated tail shifts `1` bits (`0xFF` bytes) into MADAM (`official` \[7]).
//! 2. **Clock-framed load pulse (no dedicated CS pin):** PBUS uses three digital lines
//!    (`PBCLK`, `PBDO`, `PBDI`) without a separate chip-select wire. Before shifting a
//!    frame, MADAM holds `PBCLK` high for a slow interval (~1000 us on FZ-1). Inside each
//!    controller, an open-drain inverter and RC network integrate the long high pulse to
//!    assert `Load`, which simultaneously latches live switch inputs into the pod's output
//!    shift register and commits the previously shifted outgoing control bits (such as the
//!    2-bit headphone audio switch). During fast shifting (~12.7 us period on FZ-1), the
//!    high phase is too short to charge the RC capacitor so `Load` stays deasserted
//!    (`official` \[3] pp. 3-6..3-7).
//! 3. **Shift edges and bit order:** In shipping hardware (FZ-1 `KYO` pad gate array and
//!    Portfolio OS), data out of a pod (`PBDI` toward console and `XPBDO` downstream)
//!    updates on the **falling edge** of `PBCLK`, and data into a pod (`PBDO` and `XPBDI`)
//!    is sampled on the **rising edge** (`official` \[3] pp. 3-6..3-7). Bytes arrive
//!    **MSB-first** with **active-high** button polarity (`1` = pressed) (`consensus`
//!    \[1]\[2]\[5]\[6]).
//! 4. **Patent WO 94/10636 A1 vs shipping silicon divergence:** The 1992 patent \[4]
//!    described an early prototype protocol with 2 clock cycles per scanline (448 bits/field
//!    across 224 active lines after a 16-line sync window), LSB-first shifting, 8-bit
//!    active-low joysticks, and all-zero end-of-chain termination. Shipping MADAM +
//!    Portfolio OS hardware differs in every one of those details: fast ~12.7 us clock,
//!    MSB-first bytes, active-high buttons, 16-bit base pads (`0x80`), and `0xFF` pull-up
//!    termination (`official` \[3]\[4], `official (vendor source)` \[5]). Emulation MUST
//!    follow shipping hardware, never the 1992 patent's bit layout.
//!
//! ## 2. MADAM PBUS DMA mechanics, sludge word, and polling cadence
//!
//! 1. **Single shared 32-bit shift register and leading sludge word:** MADAM implements
//!    PBUS with one bidirectional 32-bit shift register serviced by DMA channel 8
//!    (`0x0330_0570..0x0330_057F`). Each word service writes the shift register to
//!    `PBUS_DST` (`0x0330_0570`) and reloads it from `PBUS_SRC` (`0x0330_0578`). Because
//!    the first service unloads stale register contents before 32 serial bits have arrived
//!    from `PBDI`, the first 32-bit word written to `PBUS_DST` is always garbage
//!    ("sludge"), and Portfolio OS sets `PBUS_LEN = cpDMASize - 4` and begins parsing Pod 1
//!    at byte offset `+4` of the receive buffer (`official (vendor source)` \[5]
//!    `ControlPort.c:170-177`, `EventBroker.c:1609,1630`; `consensus` \[1]\[2]\[5]).
//! 2. **`VBlank` setup and completion interrupt:** Portfolio OS's `ControlPort` driver hooks
//!    `VBlank` (`INT_V1`), aborts setup if `(VCNT & 0xFF) > 20` (too late in blanking),
//!    writes `PBUS_DST`, `PBUS_SRC`, `PBUS_LEN`, and sets `MCTL` bit 15 (`PLAYXEN`). When
//!    `PBUS_LEN` decrements past zero (sign bit set, sentinel `0xFFFF_FFFC`), MADAM clears
//!    `PLAYXEN` and asserts CLIO `INT1` bit 0 (`INT1_PLYINT`). Titles built against
//!    Portfolio OS < 1.3 (e.g. *Who Shot Johnny Rock*) consume the receive buffer on the
//!    *following* `VBlank` rather than immediately on `INT1_PLYINT` (`official (vendor
//!    source)` \[5] `ControlPort.c:195-210,367-395`).
//! 3. **Short frames and debounce:** Portfolio OS allocates a **200-byte** (50-word)
//!    Control Port DMA buffer. Once the bus is stable and every online pod sets
//!    `POD_ShortFramesOK`, Event Broker dynamically shrinks `cpDMASize` to
//!    `align4(max(inBytes, outBytes) + 12) + 4` (minimum > 8, maximum 200) to reduce
//!    polling latency; any bus change, login/logout (10-frame debounce), or pod veto
//!    reverts to the full 200-byte transfer (`official (vendor source)` \[5]
//!    `EventBroker.c:2100-2120`).
//! 4. **Outgoing command stream and field flip-bits:** Outgoing bits are packed from the
//!    high end of the active DMA window backward toward offset 0 so that Pod 1's bits are
//!    shifted last and remain in Pod 1's register when `Load` pulses. Portfolio OS also
//!    XORs the outgoing buffer with a flip-bit mask on every field (tracking `VCNT` bit 11)
//!    so stereoscopic 3D glasses alternate eyes even if Event Broker slips a field
//!    (`official (vendor source)` \[5] `ControlPort.c:250-290`, `EventBroker.c:1255-1285,
//!    2124-2156`).
//! 5. **Reference divergences (contract follows Opera \[1] for baseline, with outgoing
//!    buffer support recommended for completeness; see U-1070):**
//!    - **Opera \[1]** (`opera_madam.c:1431-1487`) completes the entire PBUS DMA
//!      synchronously on the `MCTL` write setting `PLAYXEN`, writes `0xFFFF_FFFF` for the
//!      sludge word, copies words from its 256-byte staging buffer, fills any excess length
//!      with `0xFFFF_FFFF`, writes `0xFFFF_FFFC` to `0x0330_0574`, clears `PLAYXEN`, and
//!      fires `INT1` bit 0. It ignores outgoing data at `0x0330_0578` (incrementing it only
//!      as a byte counter).
//!    - **MAME \[2]** (`3do_madam.cpp:477-527`) paces DMA words on a 2-clock MADAM timer
//!      and clears `PLAYXEN` / raises `INT1` bit 0 when bit 31 of `PBUS_LEN` sets, but
//!      injects only 3 fixed words (12 bytes) by overwriting `PBUS_SRC + 4..12` and copying
//!      `PBUS_SRC` to `PBUS_DST`.
//!    - Neither emulator yet models the real ~1 ms Load + serial bit-shift wall time or
//!      decodes outgoing commands; `U-1070` tracks exact hardware bit-clock timing because
//!      1600 bits at 12.7 us/bit (20.3 ms) would exceed a 16.67 ms NTSC field.
//!
//! ## 3. Eight-pad limit versus mixed-device chains and byte budgets
//!
//! 1. **Why 8 pads is the documented limit:** The FZ-1 Technical Guide (§4-4-2, p. 4-9)
//!    documents "Max. 8 Control Pads Connectable" \[3], and Opera exposes `LR_INPUT_MAX_DEVICES = 8`
//!    \[1] (`lr_input.h:8`). That limit is **electrical and ergonomic** (250 mA `+5 V`
//!    chain budget in Patent WO 94/10636 A1 p. 19 \[4], cable capacitance across eight
//!    3.5 m cords, and analog headphone-bus loading), **not** a PBUS protocol cap.
//! 2. **Protocol byte budget:** Portfolio OS's 200-byte Control Port DMA buffer provides
//!    **196 bytes** of incoming payload after the 4-byte sludge word (195 bytes before the
//!    `0xFF` terminator), and Opera's staging buffer holds 256 bytes (`opera_pbus.c:6`).
//!    Event Broker allocates 8-bit pod IDs (`1..255`). Eight standard pads consume only
//!    `8 * 2 = 16` bytes in and `16` bits (2 bytes) out.
//! 3. **Mixed-device budgets:** Devices may be freely chained in any order (subject to
//!    splitter restrictions: a second splitter cannot sit on arm 1 of an upstream splitter
//!    \[5] `SplitterDriver.c:139`). Typical mixed chains fit well inside the 196-byte
//!    Portfolio payload ceiling:
//!    - 8 standard pads (`0x80`): 16 B in, 2 B out.
//!    - 2 light guns (`0x4D`) + 1 pad (`0x80`): `2 * 5 + 2 = 12` B in, 18 bits out.
//!    - 4 flightsticks (`0x01`) + 4 pads (`0x80`): `4 * 9 + 4 * 2 = 44` B in, 104 bits out.
//!    - 8 flightsticks (`0x01`): `8 * 9 = 72` B in, 192 bits (24 B) out.
//!    - Orbatak arcade configuration: 1 super-extended pad (`0xC0`, 3 B) + 2 trackballs
//!      (`0x49`, 8 B) = 11 B in (Opera appends `0xC0` last; MAME places `0xC0` first — both
//!      parse identically because Event Broker classifies pods by generic type).
//!    - See `U-1071` for physical power/capacitance degradation and hot-plug edge cases.
//!
//! ## 4. Standard 3DO Control Pad (`0x80` / `0xA0`) and audio passthrough
//!
//! 1. **Bit encoding and button mapping:** The top 3 bits of byte 0 (`& 0xE0`) identify the
//!    pad class (`0x80` basic, 2 bits out; `0xA0` extended, 4 bits out; `0xC0`
//!    super-extended, 3 bytes in / 8 bits out). All 11 standard buttons are active-high
//!    (`1` = pressed): Down, Up, Right, Left, A in byte 0 bits `4:0`; B, C, P (Play/Pause /
//!    Start), X (Stop / Select), RT (Right Trigger), LT (Left Trigger) in byte 1 bits `7:2`;
//!    byte 1 bits `1:0` are zero (`consensus` \[1]\[2]\[5]\[6]). Note that RT (`bit 3`)
//!    precedes LT (`bit 2`) in the stream.
//! 2. **Headphone audio passthrough:** Analog Left/Right audio (`PBLA`/`PBRA`) passes
//!    through every pad in parallel. Each FZ-1 pad routes the pair through an `HC4066` quad
//!    analog switch controlled by the pad's 2-bit outgoing shift register into a local
//!    headphone amplifier with a volume thumbwheel and 3.5 mm jack (`official` \[3] p. 3-6).
//!    Portfolio OS initializes every pad to `0b11` (Stereo); `0b00` mutes, `0b01` routes
//!    Right-to-Both, and `0b10` routes Left-to-Both (`official (vendor source)` \[5]
//!    `event.h:725-728`, `ControlPadDriver.c:116,229`). See `U-1076`.
//!
//! ## 5. Mouse (`0x49`) and Trackball (`0x49`)
//!
//! 1. **Packet layout and signed 10-bit deltas:** Device ID `0x49` returns 4 bytes (32 bits
//!    in, 2 bits out): byte 1 bits `7:4` hold Left, Middle, Right, Shift buttons
//!    (active-high), followed by a **10-bit signed two's-complement Y delta** (`-512..+511`)
//!    spanning byte 1 bits `3:0` and byte 2 bits `7:2`, then a **10-bit signed
//!    two's-complement X delta** (`-512..+511`) spanning byte 2 bits `1:0` and byte 3 bits
//!    `7:0` (`consensus` \[1] `opera_pbus.c:218-226`, \[2] `3do.cpp:240-269`, \[5]
//!    `MouseDriver.c:135-148`).
//! 2. **Documentation erratum recorded:** Both Opera's `pbus.txt:115-120` and the
//!    3dodev.com PBUS wiki \[6] list "10bit x delta" before "10bit y delta" in prose;
//!    Portfolio's `MouseDriver.c:140-147` and Opera's own `opera_pbus.c:220-226` prove that
//!    **Y delta precedes X delta** in the wire stream.
//! 3. **Accumulation and trackball polarity:** Portfolio's `MouseDriver` accumulates signed
//!    per-field deltas into running `HorizPosition` / `VertPosition` counters and disables
//!    duplicate-frame filtering (`POD_FilteringOK` clear) because deltas are relative.
//!    Orbatak's arcade trackballs share ID `0x49` with button bits zeroed; MAME notes that
//!    retail mouse axis signs may be reversed relative to Orbatak's trackballs (`3do.cpp:261`;
//!    tracked in `U-1073`). Hardware saturation vs wrap-around beyond `-512..+511` is also
//!    unmeasured (`U-1073`).
//!
//! ## 6. Light Gun (`0x4D` — `GameGun` / ALG Arcade Gun) and comparison with U-0014
//!
//! 1. **Autonomous scan-time counter architecture:** Unlike console-latched light guns, the
//!    3DO Light Gun (`0x4D`, 5 bytes in / 8 bits out) does **not** return `(X, Y)` screen
//!    coordinates and does **not** latch a console VDP H/V counter. Instead, the gun houses
//!    an internal 20-bit timer reset at the start of each video field by the PBUS `VBlank`
//!    framing pulse (`PBCLK`). When the CRT scan beam sweeps across the photodiode's field
//!    of view, the gun captures the 20-bit elapsed counter value (top-center of hit) and
//!    increments a 5-bit `LinePulseCount` (`0..31`) counting successive horizontal lines on
//!    which light was detected (`official (vendor source)` \[5] `event.h:205-225`,
//!    `LightGunRom.c:130-137`, `lightgun.c:30-75`).
//! 2. **SDK counter conversion constants (~20 MHz implied timer):** Portfolio's SDK light-gun
//!    library (`lightgun.c`, `lightgun.h`) converts the 20-bit counter using:
//!    - **NTSC (320 px):** `XSCANTIME = 1030`, `YSCANTIME = 12707` (1270.7 ticks/line
//!      over 63.555 us implies a ~20.0 MHz gun counter clock), `TIMEOFFSET = -12835`.
//!    - **PAL (388 px):** `XSCANTIME = 1051`, `YSCANTIME = 12796` (1279.6 ticks/line over
//!      64.0 us likewise implies ~20.0 MHz), `TIMEOFFSET = -58995`.
//!    - Forward synthesis: `counter = (y * YSCANTIME + (x * XSCANTIME * 10) / WIDTH) / 10 - TIMEOFFSET`
//!      masked to 20 bits (`0x000F_FFFF`). Adding a Control Port splitter shifts the `VBlank`
//!      reset point by a constant offset compensated by in-game calibration (`lightgun.c:60-66`).
//! 3. **Buttons, LEDs, and reload / off-screen signaling:** Byte 1 bit 7 is Trigger; bits
//!    `6:3` serve as Service, Coin, Start, and Holster on ALG arcade cabinets, with bit 3
//!    serving as the Option/Calibration button on the retail `GameGun`. Outgoing bits `7:6`
//!    control up to two gun LEDs (`0x80`, `0x40`). On trigger pull, games flash the screen
//!    (e.g., ramping CLUT to bright blue/white) across multiple fields; a `LinePulseCount`
//!    of `0` indicates no CRT hit (off-screen reload).
//! 4. **Reference divergences:**
//!    - **Opera \[1]** (`opera_pbus.c:115-136,230-303`) always synthesizes counters using
//!      the **NTSC** SDK constants (even in PAL mode), sets `LinePulseCount = 31` (`0x1F`)
//!      for on-screen aim, and forces `counter = 0, hit_count = 0, trigger = 1` for retail
//!      reload (because some titles inspect `counter == 0` instead of `LinePulseCount == 0`).
//!      For arcade holster, Opera sets `hit_count = 0` but computes `counter = 12835`
//!      (from `x=0, y=0`).
//!    - **MAME \[2]** (`3do.cpp:275-303,653-672`) uses an empirical offset of `4947`,
//!      `in_y = (raw_y * 240 / 2048) * 1271`, `in_x = raw_x / 2`, and `line_trigger = 1`
//!      (clearing to `0` when `counter <= 5970 || counter >= 308716`). For 2-player ALG
//!      arcade titles (*Crime Patrol*, *Mad Dog II*, *Shootout at Old Tucson*), MAME emits
//!      **Player 2 before Player 1** in the PBUS stream; Opera's `pbus.txt:154-156` notes
//!      a corresponding ordering quirk where a single gun instance registers as Player 2.
//! 5. **Explicit comparison with Mega Drive light guns (`docs/unknowns/U-0014-md-light-gun-latch-timing.md`):**
//!    - On **Mega Drive (`U-0014`, Menacer and Konami Justifier)**, the gun contains no
//!      raster counter: the photodiode drives a pulse onto the controller port's `TH` line,
//!      which feeds the VDP's `/HL` input to latch the **console VDP's own H/V counter**
//!      (and optionally trigger external IRQ `IE2`), requiring sub-scanline beam-hit
//!      injection, `/HL` transport-delay / pulse-width modeling, and stateful/level-gated
//!      `TL`/`TR` acquisition control.
//!    - On **3DO (`U-1072`)**, MADAM and CLIO have **no `/HL` counter-latch pin and no
//!      optical external interrupt**. Optical timing lives entirely inside the gun pod,
//!      decoupled from MADAM's raster pipeline except for the `VBlank` `PBCLK` reset and the
//!      luminance of the displayed CRT frame at the aim point. Emulation therefore computes
//!      a 20-bit elapsed-time counter and 5-bit `LinePulseCount` delivered once per field
//!      in the PBUS DMA reply, avoiding per-dot VDP interrupt latches — while retaining
//!      analogous hardware-lab unknowns (`U-1072`) for real crystal tolerance, `PBCLK`
//!      reset edge, photodiode luminance threshold, and `LinePulseCount` falloff.
//!
//! ## 7. Analog Flightstick (`0x01 0x7B 0x08`)
//!
//! 1. **Self-describing extended header:** The CH Products Flightstick Pro uses extended
//!    device ID `0x01` followed by length descriptor `0x7B` (`R=0`, `JJJ=7` -> read
//!    extended length byte, `KKKK=11` -> `(11 + 1) * 2 = 24` bits out) and extended length
//!    byte `0x08` (`(8 + 1) * 8 = 72` bits = 9 bytes in) (`official (vendor source)` \[5]
//!    `EventBroker.c:1665-1682`; `consensus` \[1]\[5]).
//! 2. **10-bit unsigned axes and capability bits:** Bytes `3..6` pack three **10-bit
//!    unsigned** axes (`0..1023`, neutral center `512`): horizontal `X`, vertical `Y`, and
//!    throttle/depth `Z`. The low 2 bits of byte 6 report capabilities: bit 1 (`0x02`) =
//!    4-way hat switch (`Stick4Way`), bit 0 (`0x01`) = turbulence/feedback
//!    (`StickTurbulence`). Note that the 3dodev.com PBUS wiki \[6] erroneously lists the
//!    axes as "8-bit + 2-bit unused"; both Portfolio's `StickDriver.c:124-131` and Opera's
//!    `opera_pbus.c:170-192` pack and unpack full 10-bit values.
//! 3. **Button ordering and deadband:** Bytes `7..8` encode 12 active-high buttons: Fire,
//!    A, B, C, Hat Up, Hat Down, Hat Right, Hat Left, P, X, LT, RT. Note that both
//!    **Up/Down** and **LT/RT** appear in the opposite order compared to the standard
//!    Control Pad (`0x80`). Portfolio's `StickDriver` suppresses `StickMoved` events unless
//!    an axis changes by more than `FUZZ_VAL = 1` count (`StickDriver.c:155`). See
//!    `U-1073` for electrical center calibration and 24-bit output semantics.
//!
//! ## 8. Arcade sticks and multi-button fighting pads
//!
//! 1. **Standard retail arcade sticks and 6-button pads:** Retail digital arcade sticks
//!    (e.g. Hori Fighting Stick 3DO) and 6-button fighting pads (e.g. Capcom's 6-button
//!    pad) expose the standard 11-input 3DO button set (D-pad + A, B, C, L, R, P, X — with
//!    L/R shoulder buttons duplicated onto face buttons on 6-button layouts) and identify
//!    over PBUS using the **standard Control Pad ID (`0x80`)** (`single-source` \[6],
//!    `official (vendor source)` \[5] `event.h:790-810`).
//! 2. **Super-extended arcade button pod (`0xC0`):** The `0xC0` ("silly" super-extended
//!    control pad) format extends the standard 2-byte pad with a third input byte (24 bits
//!    in, 8 bits out). Portfolio's `ControlPadDriver` packs all 21 payload bits left-justified
//!    into `ControlPadEventData`. American Laser Games' *Orbatak* arcade cabinet uses `0xC0`
//!    with bytes `0..1` zeroed (except ID `0xC0`) and byte 2 carrying Coin 1 (bit 5),
//!    Coin 2 (bit 4), Start 2 (bit 2), Start 1 (bit 1), and Service (bit 0) (`consensus`
//!    \[1]\[2]\[5]). See `U-1073`.
//!
//! ## 9. NVRAM (32 KiB battery-backed SRAM) and `LinkedMem` filesystem
//!
//! 1. **Bus mapping and word-stride quirk:** The 32 KiB SRAM sits on MADAM's 8-bit Slow Bus
//!    and is decoded across `0x0314_0000..0x0317_FFFF` (128 KiB base at `0x0314_0000`
//!    mirrored at `0x0316_0000`). Only the lowest byte (bits `7:0`) of each 32-bit word is
//!    wired to SRAM: logical byte `n` (`0..32767`) maps to 32-bit word address
//!    `0x0314_0000 + (n << 2)`. Writes to bits `31:8` have no effect, and 32-bit reads
//!    return `0` in bits `31:8` (`official` \[3] p. 3-3).
//! 2. **Byte accesses and Slow Bus aborts:** Portfolio's `ramdevice.c:366-408,476-508`
//!    always accesses NVRAM with 32-bit word loads/stores wrapped in a Data Abort handler
//!    retrying `ABT_ROMF` (Slow Bus contention). On big-endian ARM60, bits `7:0` of a
//!    32-bit word occupy byte offset `+3`. Both Opera (`opera_arm.c:2140-2188`) and MAME
//!    (`3do.cpp:161`, `.umask32(0x000000ff)`) accept byte accesses at `addr & 3 == 3`;
//!    Opera returns `0xBADACCE5` for byte reads at lanes `0..2`. Real silicon behavior for
//!    8-bit accesses to lanes `0..2` (including whether MADAM raises `ABT_BITE`) is tracked
//!    in `U-1074`.
//! 3. **`LinkedMem` filesystem contract (for desktop manager #796 and debugger browser #895):**
//!    Portfolio OS formats NVRAM as a flat `LinkedMemDisk` (`structure_version = 2`,
//!    block size = 1 byte, big-endian integers):
//!    - A valid volume has `record_type == 1`, `sync_bytes == "ZZZZZ"` (`0x5A` × 5), and
//!      `structure_version == 2` at offset `0x0000` (`DiscLabel`, 132 bytes).
//!    - `root_dir_avatar_list[0]` points to the Anchor block (normally `0x0084`, 20 bytes,
//!      fingerprint `0x855A_02B6`).
//!    - Following `flink_offset` walks a circular doubly-linked ring of `Free`
//!      (`0x7AA5_65BD`, 20-byte header) and `File` (`0xBE4F_32A6`, 64-byte header) blocks
//!      until returning to the Anchor offset. Every block's `block_count` includes its own
//!      header (`20` or `64` bytes); file payload begins at `block_offset + 64` and has
//!      logical length `byte_count <= block_count - 64`.
//!    - Filenames are 32-byte NUL-terminated ASCII, matched case-insensitively. When
//!      allocating from a free block, Portfolio leaves a trailing free block only if the
//!      remainder is at least `LINKED_MEM_SLACK = 32` bytes (`LinkedMemFileSystem.c` \[5]).
//!    - Adjacent free blocks are coalesced on delete. No subdirectories exist.
//! 4. **Power-on and freshly formatted contents (divergence):**
//!    - A freshly formatted 32 KiB NVRAM contains the 132-byte `DiscLabel` (`0x0000..0x0083`,
//!      volume identifier `"nvram"`), the 20-byte Anchor block (`0x0084..0x0097`,
//!      `flink = blink = 0x0098`), and one 20-byte Free block header (`0x0098..0x00AB`,
//!      `flink = blink = 0x0084`, `block_count = 32616`, yielding 32,596 usable bytes for
//!      file headers + data).
//!    - **Opera \[1]** (`opera_nvram.c:42-81`, `opera_lr_nvram.c:395-407`) pre-formats an
//!      uninitialized NVRAM image with commentary `"opera formatted"` and zeroes the body,
//!      noting that not all games auto-format corrupt NVRAM.
//!    - **MAME \[2]** (`3do.cpp:573,597`) initializes unbacked NVRAM to `0xFF`, leaving
//!      formatting to the BIOS / Storage Manager.
//!    - **`TopEmu` contract:** Persist the raw 32 KiB logical NVRAM byte image across
//!      sessions. On fresh creation (no saved image), initialize a valid empty `LinkedMem`
//!      volume (matching Opera \[1] so titles that assume formatted NVRAM succeed immediately),
//!      while allowing the desktop NVRAM manager (#796) and debugger (#895) to inspect,
//!      export, import, delete, defragment, or re-format entries directly via the
//!      `LinkedMem` structures above.
//!
//! ## 10. Kanji ROM models, CPU access paths, and font layout
//!
//! 1. **Models carrying Kanji ROM (cross-reference #433 and #427):**
//!    - **Panasonic FZ-1 (J)** (Green chipset): 1 MiB Kanji ROM (`panafz1j-kanji.bin`,
//!      SHA-1 `884515605ee243577ab20767ef8c1a7368e4e407`; also trimmed 933,636-byte dump
//!      `panafz1-kanji.bin`, SHA-1 `acd39a8fee1b9d2950d5ab447846c11fb31af63e`).
//!    - **Panasonic FZ-10 (J) ANVIL** (Anvil chipset): 1 MiB Kanji ROM
//!      (`panafz10ja-anvil-kanji.bin`, SHA-1 `2e857b957803d0331fd229328df01f3ffab69eee`).
//!    - **Sanyo TRY IMP-21J** (NTSC-J): carries a Japanese Kanji ROM; MAME marks its
//!      entry `BAD_DUMP` and substitutes `panafz1j-kanji.bin` pending a verified native
//!      dump (`3do.cpp:778`; see `U-1075`).
//!    - Non-Japanese consoles (FZ-1 US/EU, FZ-10 US/EU, `GoldStar` GDO-101M, ALG arcade)
//!      have no Kanji ROM populated (`consensus` \[1]\[2]).
//! 2. **Two distinct CPU access paths (Green vs Anvil):**
//!    - **Green / pre-Anvil (`FZ-1J`):** Kanji ROM (`ROM2`, 1 MiB) shares the main BIOS
//!      window `0x0300_0000..0x030F_FFFF`. Software selects it by writing CLIO `ADBIO`
//!      (`0x0340_0084`) with bit 6 (`0x40`, output direction enable for bit 2) and bit 2
//!      (`0x04`, `ADBIO_OTHERROM`) set; clearing bit 2 restores main BIOS (`ROM1`). Reads
//!      use big-endian 32-bit Slow Bus word accesses (4 × 8-bit cycles per word, subject to
//!      `ABT_ROMF` contention retries) (`official (vendor source)` \[5] `clio.h:350-367`,
//!      `ramdevice.c:220-232,315-360`; `consensus` \[1]\[2]\[5]).
//!    - **Anvil (`FZ-10JA`):** Portfolio's `ramdevice.c:76,220-232,337` and `madam.h:290`
//!      document that on Anvil boards, the Kanji ROM maps directly into Big Trace space at
//!      **`0x0380_0000..0x038F_FFFF`** (1 MiB) and is gated by MADAM `AnvilFeature`
//!      (`0x0330_0044`) bit 5 (`0x20`, `MADAM_AddedROM`) (`official (vendor source)` \[5]).
//! 3. **Reference divergences:** Both Opera (`opera_clio.c:139`, `opera_arm.c:2102-2110`)
//!    and MAME (`3do.cpp:159,179,526`, `3do_clio.cpp:451,465`) implement **only** the
//!    CLIO `ADBIO` bit-2 bank-switch at `0x0300_0000`; Opera additionally aliases the
//!    currently selected `ROM1`/`ROM2` bank at `0x0600_0000` (labeled "ANVIL ROM") instead
//!    of decoding `0x0380_0000` via `AnvilFeature` bit 5. `TopEmu` should implement the
//!    `ADBIO` switch on Green profiles (matching Opera/MAME consensus) and verify the
//!    Anvil `0x0380_0000` vs `0x0600_0000` decode in `U-1075`.
//! 4. **Font format and Shift-JIS layout:** Portfolio OS exposes the Kanji ROM as `ram`
//!    device unit 5 (`DEVUNIT_KANJIROM`, block size 1, read-only), holding an OperaFS/ROMFS
//!    image of `JFNT`-chunked bitmap fonts (magic `'JFNT'`, 1-bpp or 4-bpp antialiased
//!    gray, half-width Hankaku and full-width Zenkaku tables). Full-width glyphs are
//!    indexed by Shift-JIS (JIS X 0208 Level 1: 3,760 characters across lead bytes
//!    `0x81..0x9F`; Level 2: `0x989F..0xEAFC`) (`official (vendor source)` \[5]
//!    `ktextbox.h:16-19`, `ktextbox.c:94-171,1337-1385`).
//!
//! ## 11. FMV cartridge survey (post-demo #903)
//!
//! 1. **Hardware variants:**
//!    - **Panasonic FZ-FV1** (and `FZ-FV1A`): external MPEG-1 Video CD adapter for the
//!      FZ-1 68-pin rear AV expansion slot (uses external power supply `FZ-AA103`).
//!    - **Panasonic FZ-FV10**: compact FMV cartridge for the FZ-10.
//!    - **`GoldStar` Digital Video Module (`GDO-101M` DVM / `GPA-511M`)**: `GoldStar`'s
//!      cartridge for the GDO-101M.
//!    - **Panasonic N-1005 "Robo" 3DO**: FZ-1-based kiosk with built-in VCD adapter and
//!      5-disc changer (`3do.cpp:111`).
//!    - *Part-number note:* Secondary notes occasionally write `FZ-EM1` when referring to
//!      the Panasonic FMV cartridge; Panasonic's retail FMV adapter is **`FZ-FV1`** (while
//!      `FZ-EM256` is the 256 KiB External Memory Unit).
//! 2. **Physical interface and bridge architecture:** The 68-pin FMV connector (FZ-1
//!    Technical Guide §4-5, pp. 4-11..4-12 \[3]) exposes a 32-bit data bus (`D[31:0]`),
//!    address pins (`A[5:2]`, `A14`, `A15`), CLIO control codes (`CLC[2:0]`, `CREADY-`),
//!    25 MHz clock (`X25M`), interrupt (`UNCINT-` -> CLIO `INT1` bit 2 `INT1_PDINT`), and
//!    four DMA handshake pairs (`UNCREQW/R`, `UNCACKW/R`, `EXTREQW/R`, `EXTACKW/R`).
//!    Inside the cartridge, the **Woody** bridge ASIC (mapped at `0x0340_C000..0x0340_C038`)
//!    connects MADAM's four expansion DMA channels (`RAMtoUNCLE` / `UNCLEtoRAM` for video;
//!    `RAMtoEXTERNAL` / `EXTERNALtoRAM` for audio) to:
//!    - **MPEG-1 Video Decoder:** C-Cube **CL450** (40 MHz clock in the Hollywood reference
//!      design, indirect register/DRAM access via Woody `ADDRREG` + `VIDREG`, 256-byte
//!      video read FIFO / 16-byte write FIFO, 16-bit dithered or 24-bit RGB output with
//!      optional NTSC/PAL resampling).
//!    - **MPEG-1 Audio Decoder:** either **TI TMS320AV110** (`FMVID` bit 0 = 1) or **LSI
//!      Logic L64111** (`FMVID` bit 0 = 0), 20 MHz clock, indirect register access via
//!      Woody `ADDRREG` + `AUDREG` (low 8 bits), 16-byte input/output FIFOs streaming
//!      decoded PCM back to RAM/DSPP (`official (vendor source)` \[5] `Woody.h`, `Woody.c`,
//!      `Hollywood.h`, `CL450.h`, `AV110.h`, `FMVVideoDriver.c`, `FMVAudioDriver.c`).
//! 3. **Presence detection and boot integration:**
//!    - **Low-level hardware probe:** Portfolio's `ramdevice.c:242-270` and `Woody.c:175-196`
//!      install a Data Abort trap catching `ABT_CLIOT` (CLIO bus timeout on an empty slot)
//!      and read `0x0340_C000` (`FMVID` / `unc_IdRevBits`). A non-aborting read with
//!      `(fmvid & 0xFF00_0000) == 0x0300_0000` identifies Woody; bit 23 (`0x0080_0000`,
//!      `UNC_NOROM`) clear indicates a bootable on-cartridge ROM (up to 2 MiB, read
//!      byte-by-byte via `0x0340_C008` / `0x0340_C00C`).
//!    - **DIPIR & OS detection:** When an Uncle ROM is present, DIPIR (`fmvdev.c` /
//!      `fmvdipir.c`) authenticates the cartridge OS update, loads CL450 microcode, and
//!      installs the `FMVVideo` and `FMVAudio` Portfolio devices. Games detect FMV support
//!      at runtime by probing/opening those Portfolio devices rather than poking Woody
//!      registers directly.
//!    - **Reference emulator status:** Opera \[1] does not emulate Woody/FMV. MAME \[2]
//!      (`3do.cpp:167,345`, `3do_m.cpp:217-229`) maps a minimal 4-word stub at
//!      `0x0340_C000..0x0340_C00F` returning `0x0380_0000` (`UNC_NOROM` set, no ROM) and
//!      `0` on ROM readback. Full FMV specification and implementation are deferred to
//!      post-demo issue #903 (`U-1077`).
//!
//! ## 12. Summary of reference divergences
//!
//! | Topic | Opera \[1] (reference) | MAME \[2] | Official / Vendor \[3]\[5] |
//! |---|---|---|---|
//! | PBUS DMA timing | Instant on `MCTL.PLAYXEN` write | 2 MADAM clocks/word timer | ~1 ms Load + serial `PBCLK` (~12.7 us/bit) |
//! | PBUS outgoing (`0x0578`) | Ignored (used as progress counter) | Overwritten with fake inputs, copied to DST | Active serial output stream (audio, LEDs, glasses, splitter) |
//! | PBUS buffer cap | 256 B staging | 12 B (3 words) hardcoded stub | 200 B Portfolio buffer (4 B sludge + 196 B stream) |
//! | Light gun PAL / reload | NTSC constants only; retail reload forces `counter=0` | Approximate offset `4947`; P2 before P1 for ALG | Separate NTSC/PAL SDK constants; `LinePulseCount == 0` no-hit |
//! | NVRAM uninitialized | Auto-formats `LinkedMem` (`"opera formatted"`) | `0xFF`-filled (`DEFAULT_ALL_1`) | Battery-backed SRAM; BIOS/tool formats `LinkedMem` |
//! | Kanji ROM on Anvil | `ADBIO` bit 2 only; mirrors active ROM at `0x0600_0000` | `ADBIO` bit 2 at `0x0300_0000` only | `0x0380_0000` gated by MADAM `0x0330_0044` bit 5 |
//! | FMV slot (`0x0340_C000`) | Unmapped (`0xBADACCE5` / no Woody) | Stub returns `0x0380_0000` (`UNC_NOROM`) | Empty slot aborts (`ABT_CLIOT`); Woody returns `0x03xx_xxxx` |
//!
//! # Known unknowns
//!
//! - U-1070 — PBUS DMA serial timing, `PBCLK` bit period vs 200-byte frame, and outgoing latency.
//! - U-1071 — PBUS hot-plug mid-shift behavior, pull-up noise, and mixed-chain power limits.
//! - U-1072 — 3DO Light Gun oscillator rate, `PBCLK` reset edge, luminance threshold, and PAL constants (compare U-0014).
//! - U-1073 — Analog Flightstick calibration/output bits, Mouse overflow/axis sign, and 6-button/arcade IDs.
//! - U-1074 — NVRAM Slow Bus byte-lane aborts (`ABT_BITE`/`ABT_ROMF`), wait states, and factory format bytes.
//! - U-1075 — Kanji ROM Anvil `0x0380_0000` decode, `ADBIO` input readback, unpopulated `ROM2`, and Sanyo TRY dump.
//! - U-1076 — Control Port `HC4066` audio passthrough truth table and multi-pad attenuation.
//! - U-1077 — FMV cartridge (Woody/CL450/AV110/L64111) absent-slot timeout, variant IDs, and DMA thresholds (#903).
//!
//! # References
//!
//! 1. Libretro contributors, [Opera libretro](https://github.com/libretro/opera-libretro/tree/ad9d717a44076282f059830ddf52f716bbd844d2)
//!    (pinned `ad9d717a44076282f059830ddf52f716bbd844d2`; no per-game hack switches exposed).
//!    `libopera/opera_pbus.h:1-109`, `libopera/opera_pbus.c:1-347`, `libopera/pbus.txt:1-250`,
//!    `lr_input.h:1-20`, `lr_input.c:1-328`, `libopera/opera_madam.c:412-415,1035-1038,1431-1487`,
//!    `libopera/opera_arm.c:2055-2190`, `libopera/opera_clio.c:135-140,515-525`,
//!    `libopera/opera_nvram.c:1-81`, `opera_lr_nvram.c:360-408`,
//!    `libopera/discdata.h:1-95`, `libopera/linkedmemblock.h:1-27`,
//!    `libopera/opera_mem.h:35-48`, `libopera/opera_bios.c:160-200`.
//! 2. MAME contributors, [MAME `3do` driver](https://github.com/mamedev/mame/tree/043dda967f580d5d926124c2f866b9e5ce46f663)
//!    (pinned `043dda967f580d5d926124c2f866b9e5ce46f663`).
//!    `src/mame/misc/3do.cpp:85-135,155-345,465-475,525-530,570-675,680-810`,
//!    `src/mame/misc/3do_m.cpp:74-76,217-229`,
//!    `src/mame/misc/3do_madam.h:78-145`, `src/mame/misc/3do_madam.cpp:395-415,455-530`,
//!    `src/mame/misc/3do_clio.cpp:448-482`.
//! 3. Matsushita Electric Industrial Co. / The 3DO Company,
//!    *Panasonic 3DO Interactive Multiplayer FZ-1 Technical Guide* (Order No. CPD9310013G0,
//!    1992–1993), archived at [3dodev.com](https://3dodev.com/documentation/manuals_and_schematics):
//!    §1-1 Specifications (pp. 1-2..1-4), §3-1-4 Slow Bus (p. 3-3), §3-1-6 Controller Bus &
//!    §3-1-7 FMV Cartridge Interface (p. 3-4), §3-2 Controller / Control Pad (pp. 3-6..3-7),
//!    §4-4 Controller Bus Specification (pp. 4-9..4-10), §4-5 FMV Cartridge Connector
//!    (pp. 4-11..4-12).
//! 4. The 3DO Company (R. J. Mical, D. Needle et al.), *Player Bus Apparatus and Method*,
//!    PCT International Publication [WO 94/10636 A1](https://3dodev.com/_media/documentation/patents/wo09410636a1_-_player_bus_apparatus_and_method.pdf)
//!    (filed 1992, published 1994), pp. 13-24 (early prototype PBUS architecture and
//!    electrical power budget).
//! 5. The 3DO Company, *Portfolio OS* period vendor source (archived at
//!    `trapexit/portfolio_os` commit `bee7b0c8e4287083c73cb5497b658880c9e7af8e`; research
//!    exposure only, per `docs/process/CLEAN-ROOM.md`):
//!    `src/app/oper/ControlPort.c:165-415`, `src/input/EventBroker.c:360-410,1250-1290,1575-2160`,
//!    `src/input/includes/event.h:165-260,690-830`, `src/input/includes/poddriver.h:30-143`,
//!    `src/input/ControlPadDriver.c:100-266`, `src/input/MouseDriver.c:115-270`,
//!    `src/input/StickDriver.c:105-275`, `src/input/LightGunRom.c:110-265`,
//!    `src/input/SplitterDriver.c:80-210`, `src/examples/EventBroker/LightGun/lightgun.c:30-260,480-503`,
//!    `src/app/oper/ramdevice.c:50-560`, `src/filesystem/includes/discdata.h:15-95`,
//!    `src/filesystem/includes/filesystem.h:220-265`, `src/filesystem/format.c:80-185`,
//!    `src/filesystem/LinkedMemFileSystem.c:1-350`,
//!    `src/examples/Fonts/Kanji_FontViewer/ktextbox.h:16-100`, `ktextbox.c:90-175,1335-1385`,
//!    `src/includes/madam.h:110-130,285-300,590-645`, `src/kernel/includes/clio.h:95-125,215-225,310-395`,
//!    `src/drivers/fmv/Woody.h:37-185`, `Woody.c:55-285`, `Hollywood.h:1-18`,
//!    `CL450.h:50-140`, `FMVDriver.c:185-355`, `FMVVideoDriver.c:150-220,490-670`,
//!    `FMVAudioDriver.c:300-315,635-660,885-900`, `src/dipir/fmvdev.c:20-145`,
//!    `src/dipir/fmvdipir.c:140-298`.
//! 6. 3dodev.com hardware wiki:
//!    [PBUS](https://3dodev.com/documentation/hardware/opera/pbus),
//!    [Memory Mappings](https://3dodev.com/documentation/hardware/opera/memory_mappings),
//!    [MADAM](https://3dodev.com/documentation/hardware/opera/madam),
//!    [CLIO](https://3dodev.com/documentation/hardware/opera/clio).
//! 7. Matsushita Electric Industrial Co., *Panasonic FZ-1 Main Schematic Diagram (Sheet 2 of 2)*,
//!    archived at [3dodev.com](https://3dodev.com/_media/documentation/schematics/panasonic_fz-1_-_schematic_2_of_2.png)
//!    (`CN540`, `R542`–`R544`, `R555`, `CN901`, `CN900` Controller Port PCB).
//! 8. `TopEmu` Mega Drive light-gun ledger entry
//!    `docs/unknowns/U-0014-md-light-gun-latch-timing.md`, Epic #422, and sibling issues
//!    #427, #433, #448, #796, #895, #903.
