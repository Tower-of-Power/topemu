// SPDX-License-Identifier: MPL-2.0
//! Mega Drive cartridge mapper register decode — Sega standard SSF (315-5779), `EverDrive` extended SSF, `MegaSD`, lock-on/J-Cart, unlicensed and wide-SSF profiles.
//!
//! # Used in
//!
//! Mega Drive / Genesis cartridge boards selecting mappers through the $A130F0–$A130FF /TIME window and ROM-space writes.
//! Board identity and loader selection in `crate::board`; serial EEPROM in `crate::eeprom`; NOR flash in `crate::flash`.
//!
//! # Overview
//!
//! All profiles use 512 KiB banks unless stated. The Sega standard profile is authoritative for the six-bit
//! mapper; the eight-bit wide profile is a bounded compatibility policy, not hardware (single-source).
//!
//! # Register / port map
//!
//!
//!```text
//! CPU window | Odd register byte | Reset bank | Effect
//! `$000000–$07FFFF` | `$A130F1` | 0 | Fixed bank 0. Register controls RAM and protect.
//! `$080000–$0FFFFF` | `$A130F3` | 1 | Bank selector
//! `$100000–$17FFFF` | `$A130F5` | 2 | Bank selector
//! `$180000–$1FFFFF` | `$A130F7` | 3 | Bank selector
//! `$200000–$27FFFF` | `$A130F9` | 4 | Bank selector
//! `$280000–$2FFFFF` | `$A130FB` | 5 | Bank selector
//! `$300000–$37FFFF` | `$A130FD` | 6 | Bank selector
//! `$380000–$3FFFFF` | `$A130FF` | 7 | Bank selector
//!```
//!
//!
//!```text
//! CTRL0 bit | X-series extended SSF (\[17\]) | PRO/CORE public reference (\[18\])
//! 15 | Qualifies the current CTRL0 write. Clear rejects the write. | Same.
//! 14 | 32X mode. Set for 32X software. Exact bus gating undocumented in \[17\]. | HDL captures the bit but its SSF module has no visible consumer.
//! 13 | 1 permits ROM-memory writes (RAM use), 0 protects. | 1 permits writes to both mapped PSRAM and backup RAM with the original byte strobes, 0 protects.
//! 12 | LED on when set. | Red LED on when set.
//! 11 | Unassigned in X-series document. | Drives `#CART`, swapping cartridge and Mega CD windows when set.
//! 10–5 | Unassigned. | Unassigned.
//! 4–0 | Window 0 selector. | Window 0 selector.
//! Word address | Direction | Behaviour
//! `$A130D0/D2` | R/W | High/low 16 bits of unsigned math argument and result.
//! `$A130D4/D6`, `$A130D8/DA` | W | High/low multiplier, high/low divisor. Write argument first, then operand and read result from argument pair. Multiplication/division timing and divide by zero unspecified. Math registers were removed from later OS builds.
//! `$A130E0` | R/W | SD SPI data, low 8 bits or both bytes in 16-bit mode.
//! `$A130E2` | R/W | USB FIFO data on D7–D0. X7 transport observed. Model-specific availability is [U-0163].
//! `$A130E4` | R | D14 SDHC (0 SD), D2 USB readable, D1 USB writable, D0 SPI ready. Other bits not defined by \[17\].
//! `$A130E6` | W | D0 directly drives SD chip select, D1 selects 16-bit SPI, D2 enables automatic read in 16-bit mode.
//! Word slot | Direction / CPU access | Guest effect
//! `$A130D0` | R/W, odd byte `$A130D1` selects the same register | Data port to separate MCU→CPU and CPU→MCU byte FIFOs, 2048 slots with 11-bit pointers. The reference drops address bit 0, so `$A130D0` and `$A130D1` are one register. Writes use the low data byte (D7–D0) and the low write strobe. An even-byte-only write does not assert that strobe. Read consumes inbound data when available.
//! `$A130D2` | R | D15 set means the CPU receive FIFO is empty. D14 set means the MCU receive FIFO is empty. Firmware waits while D15 is set. D10–D0 are CPU receive length. D13–D11 zero.
//! `$A130D4` | R, low-strobe W | Status signature `$55A` in D15–D4. D3 toggles per read. D2 and D1 are the FPGA and MCU busy latches. A write sets only those two latches from D2–D1. Firmware sets a latch and waits until that bit reads clear. D0 is not a written latch: it reads 0 while game mode is on and 1 otherwise.
//! `$A130D6` | R | 16-bit millisecond counter. Reference divides a 50 MHz clock by 50,000 and wraps after 65,536 ms.
//! `$A130D8` | R/W, odd byte `$A130D9` selects the same register | Move the low data byte at the indirect byte address. The reference drops address bit 0, so `$A130D8` and `$A130D9` are one register, and the write uses the low strobe. Increment bits 30–0 after each access. Bit 31 permits an indirect write.
//! `$A130DA` | W, odd byte `$A130DB` selects the same register | Shift four address bytes in, least significant first, from the low data byte on the low strobe. `$A130DA` and `$A130DB` are one register. Memory address spaces include ROM from `$00000000`, SRAM at `$01000000` and backup RAM at `$01080000`.
//! `$A130DC` | W | In-game menu/save-state control strobe.
//! `$A130DE` | R/W | 16-bit general mailbox; CPU strobes determine written lanes.
//! Profile | Modelled decode (\[23\]) and official DEV manual reconciliation (\[25\])
//! ROM write mapper | At `$A130FF`, `$57` (`'W'`) enables writes in the 4 MiB cartridge aperture (no banking mapper; Mega-CD hardware at `$400000`, backup uses 8 KiB CD BRAM). Other values restore ordinary write protection (\[23\], \[25\]).
//!```
//!
//!
//!```text
//! Board | Behaviour | Evidence
//! Sonic & Knuckles lock-on | The 256 KiB patch below is the UPMEM device: the reference model loads it as 256 KiB at combined-image offset `$600000` and mirrors it across `$300000–$3FFFFF` while D0 is set (\[10\]). `$000000–$1FFFFF` selects the 2 MiB base ROM. With D0 clear, `$200000–$3FFFFF` shows the locked cartridge's own upper 2 MiB. A 2 MiB cart such as Sonic 3 wraps, so that window is its ROM. A larger cart does not mirror its header into that window. Forward `$A130F1` writes to the locked cart. With D0 set, `$200000–$2FFFFF` still shows that same locked-cart region and only `$300000–$3FFFFF` becomes the 256 KiB patch, repeated four times. Without a top cart, its undecoded region has no top driver. `crate::lock_on` models the board as a unit with its own cartridge edge. The cited emulator model overlays the patch and does not itself add a physical +2 MiB offset; the image layout has to supply the upper half. A concatenated image should carry a virtual lock-on board description and identify the save device from the upper game. Game Genie and Action Replay are separate lock-on-class devices and have no register map in this spec. | \[26\], \[10\], \[16\]. Empty connector residue, cheat-device maps and reset type are [U-0164].
//! Codemasters J-Cart | Shared TH is bit 0 of the value the write handler receives, for writes to `$380000–$3FFFFF` (canonical word at `$38FFFE`). On a word write and on an odd-byte write that bit is D0. On an even-byte write the handler receives the even byte in the low 8 bits, so bit 0 is D8. On a word read the first extra pad occupies D0–D5, TH is on D6, the second extra pad occupies D8–D13 and D14 is low in GPGX. D7 carries EEPROM SDA where fitted. Odd byte reads the low half and even byte reads the high half. Each set of low six bits follows the normal active-low pad multiplexing for the current TH phase. Model a shared TH transition at one bus effect edge and keep both pad states. EEPROM writes belong to the separate `$300000–$37FFFF` decode. | \[27\], I1, \[6\]. See D6 and [U-0164] for pad/lane/reset questions.
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **Linear cartridges and the Sega standard mapper.**
//!
//! A linear board maps the CPU aperture through wired address bits. ROM ignores
//! writes. A smaller chip mirrors only where the board selects it and leaves
//! higher address bits unwired. A chip wired with all address bits can instead
//! leave holes. For split ROMs, decode each chip select before computing the
//! chip offset (B1, F1, B2, U-0018). Keep ROM and save decoding independently
//! describable.
//!
//! Sega Technical Bulletin #20 describes 64 possible banks of 512 KiB, i.e.
//! 32 MiB of ROM addressing, with eight CPU windows. The documented register
//! field is six bits, D5–D0. The cartridge starts in the first 4 MiB of ROM with
//! write protection clear (\[2\]). This defines the standard board profile. The
//! exact high-bit decode of individual retail boards remains [U-0160].
//!
//!
//!```text
//! CPU window | Odd register byte | Reset bank | Effect
//! `$000000–$07FFFF` | `$A130F1` | 0 | Fixed bank 0. Register controls RAM and protect.
//! `$080000–$0FFFFF` | `$A130F3` | 1 | Bank selector
//! `$100000–$17FFFF` | `$A130F5` | 2 | Bank selector
//! `$180000–$1FFFFF` | `$A130F7` | 3 | Bank selector
//! `$200000–$27FFFF` | `$A130F9` | 4 | Bank selector
//! `$280000–$2FFFFF` | `$A130FB` | 5 | Bank selector
//! `$300000–$37FFFF` | `$A130FD` | 6 | Bank selector
//! `$380000–$3FFFFF` | `$A130FF` | 7 | Bank selector
//!```
//!
//! Use selected bank times `$80000` plus the low 19 address bits. The documented
//! odd-byte control accepts the low byte of an aligned word write in `PicoDrive`
//! and Sega's RAM-board example. An even byte alone selects no standard latch.
//! Sega documents programming, while register readback has no established
//! retail value. Model reads with no register driver for the write-only profile
//! and confirm with [U-0160] (\[1\], \[2\], \[3\]). If a bank latch selects beyond populated
//! ROM, the profile's wired lines and chip selects govern alias or absence.
//! `PicoDrive`'s rejection of such writes and Genesis Plus GX's image-size mask
//! are divergent emulator conventions (\[3\], \[10\], \[15\]).
//!
//!
//! 2. **Extended SSF: Mega `EverDrive` X-series and PRO.**
//!
//! Both published Krikzz profiles use eight switchable 512 KiB windows, with
//! word register `$A130F0 + 2 × window` and banks 0–31 in D4–D0. They use
//! `SEGA SSF` at `$100` as a firmware selection marker. Window 0 is switchable.
//! Registers have no documented readback. Lower 19 CPU address bits pass through
//! to the selected bank. Use WRAM for tests that remap the vector/code window.
//! The X-series overview mentions optional 32 MiB memory, but its published
//! selectors expose only 16 MiB. An extra selection mechanism is unknown (\[17\],
//! \[18\], [U-0163]).
//!
//!
//!```text
//! CTRL0 bit | X-series extended SSF (\[17\]) | PRO/CORE public reference (\[18\])
//! 15 | Qualifies the current CTRL0 write. Clear rejects the write. | Same.
//! 14 | 32X mode. Set for 32X software. Exact bus gating undocumented in \[17\]. | HDL captures the bit but its SSF module has no visible consumer.
//! 13 | 1 permits ROM-memory writes (RAM use), 0 protects. | 1 permits writes to both mapped PSRAM and backup RAM with the original byte strobes, 0 protects.
//! 12 | LED on when set. | Red LED on when set.
//! 11 | Unassigned in X-series document. | Drives `#CART`, swapping cartridge and Mega CD windows when set.
//! 10–5 | Unassigned. | Unassigned.
//! 4–0 | Window 0 selector. | Window 0 selector.
//!```
//!
//! For CTRL1–7 only D4–D0 have meaning and D15 is unnecessary. PRO's public
//! documentation specifies word-only writes. The reference HDL qualifies a
//! CTRL0 update on the low write strobe and on D15. A word write at `$A130F0`
//! with D15 clear is ignored. A word write with D15 set stores D4–D0 as
//! window 0's bank and D14–D11 as the control field. That HDL also drops
//! address bit 0 when it indexes the bank. An odd-byte write at `$A130F1`
//! therefore updates window 0's bank from D4–D0, does not require D15, and
//! does not write the control field. Whether shipping boards match that alias
//! is [U-0163].
//! PRO mapper reset sets identity
//! banks and clears control. The X-series document excludes banks 30 and 31
//! from ordinary use because the OS also uses them, and reserves the upper
//! 256 KiB of bank 31 (`$40000–$7FFFF` within the window) for battery backup.
//! PRO reference logic maps all of bank 31 to backup RAM. A window selecting
//! 31 at `$200000` therefore exposes X-series backup beginning at `$240000`,
//! and PRO backup beginning at `$200000`. The original Mega `EverDrive`'s
//! Extended SSF v2 document (OS v10 onward) uses the same register layout but
//! describes saves as the first 32 KiB of bank 28 copied to SD. Keep that
//! profile separate from the later bank-31 layouts (\[17\]). Confirm installed capacity, mirroring
//! and exact reset behavior by model and firmware (\[17\], \[18\], \[19\], [U-0163]).
//!
//! X-series firmware register map (\[17\]; availability on specific X5 and X7
//! firmware is subject to [U-0163]):
//!
//!
//!```text
//! Word address | Direction | Behaviour
//! `$A130D0/D2` | R/W | High/low 16 bits of unsigned math argument and result.
//! `$A130D4/D6`, `$A130D8/DA` | W | High/low multiplier, high/low divisor. Write argument first, then operand and read result from argument pair. Multiplication/division timing and divide by zero unspecified. Math registers were removed from later OS builds.
//! `$A130E0` | R/W | SD SPI data, low 8 bits or both bytes in 16-bit mode.
//! `$A130E2` | R/W | USB FIFO data on D7–D0. X7 transport observed. Model-specific availability is [U-0163].
//! `$A130E4` | R | D14 SDHC (0 SD), D2 USB readable, D1 USB writable, D0 SPI ready. Other bits not defined by \[17\].
//! `$A130E6` | W | D0 directly drives SD chip select, D1 selects 16-bit SPI, D2 enables automatic read in 16-bit mode.
//!```
//!
//! PRO public reference decodes `$A130D0–$A130DF` through `/TIME` outside
//! system reset. Its base EDIO interface is independent of the SSF banking
//! range. The CPU-side map below follows the reference sample and FPGA
//! (\[20\]). Use emulated time for timer and asynchronous device progress. Sampled
//! status and protocol payloads depend on firmware ([U-0163]).
//!
//!
//!```text
//! Word slot | Direction / CPU access | Guest effect
//! `$A130D0` | R/W, odd byte `$A130D1` selects the same register | Data port to separate MCU→CPU and CPU→MCU byte FIFOs, 2048 slots with 11-bit pointers. The reference drops address bit 0, so `$A130D0` and `$A130D1` are one register. Writes use the low data byte (D7–D0) and the low write strobe. An even-byte-only write does not assert that strobe. Read consumes inbound data when available.
//! `$A130D2` | R | D15 set means the CPU receive FIFO is empty. D14 set means the MCU receive FIFO is empty. Firmware waits while D15 is set. D10–D0 are CPU receive length. D13–D11 zero.
//! `$A130D4` | R, low-strobe W | Status signature `$55A` in D15–D4. D3 toggles per read. D2 and D1 are the FPGA and MCU busy latches. A write sets only those two latches from D2–D1. Firmware sets a latch and waits until that bit reads clear. D0 is not a written latch: it reads 0 while game mode is on and 1 otherwise.
//! `$A130D6` | R | 16-bit millisecond counter. Reference divides a 50 MHz clock by 50,000 and wraps after 65,536 ms.
//! `$A130D8` | R/W, odd byte `$A130D9` selects the same register | Move the low data byte at the indirect byte address. The reference drops address bit 0, so `$A130D8` and `$A130D9` are one register, and the write uses the low strobe. Increment bits 30–0 after each access. Bit 31 permits an indirect write.
//! `$A130DA` | W, odd byte `$A130DB` selects the same register | Shift four address bytes in, least significant first, from the low data byte on the low strobe. `$A130DA` and `$A130DB` are one register. Memory address spaces include ROM from `$00000000`, SRAM at `$01000000` and backup RAM at `$01080000`.
//! `$A130DC` | W | In-game menu/save-state control strobe.
//! `$A130DE` | R/W | 16-bit general mailbox; CPU strobes determine written lanes.
//!```
//!
//! The EDIO reference identifies PRO as `$18` and CORE as `$25` in its device-ID
//! protocol. Firmware transports disk, USB and RTC requests over these FIFOs.
//! An emulated cartridge needs deterministic backing media and scripted or
//! recorded external input for these protocols. The public HDL is a reference
//! build; shipping OS builds and alternate FPGA configurations can differ (\[20\],
//! \[21\]). PRO's published mapper IDs are OS 0, SMD 1, 32X 2, 10M 3, CDB 4,
//! SSF 5, SMS 6, SVP 7, MCD 8, PIE 9, PIE+CD 10, SMD+CD 11, NES 12 and GKO 13.
//! An ID establishes mode selection in that interface, with its runtime decode
//! requiring the corresponding board evidence (\[20\]).
//!
//!
//! 3. **PRO Mega CD modes, `MegaSD` and MD+ transports.**
//!
//! The PRO can boot its built-in Mega CD from a supplied CD BIOS and disc. For
//! Mode 1/SMD+CD, a cartridge game runs with a CD peer. A same-basename ROM/CUE
//! in one directory is the firmware pairing convention. The flash cart also
//! supports BIOS substitution for an external Mega CD and an expansion RAM
//! cartridge. The built-in core conflicts with 32X and an attached physical CD
//! gate array according to the manual. Keep Mode 1 gate-array and disc command
//! behaviour with the Mega CD subsystem. A firmware CD-boot mode is separate
//! from an SSF D11 aperture swap (\[21\]).
//!
//! The public built-in CD reference selects `$A12000–$A12FFF` for external
//! register decode when enabled and `/AS` asserted. Within the selected 4 MiB
//! memory aperture (base zero for CD boot, `$400000` in slave/Mode 1), the
//! lower 2 MiB routes to BIOS or Program RAM by A17 (0 BIOS, 1 Program RAM),
//! with A20–A18 omitted by the select. The upper 2 MiB is Word RAM decode.
//! Individual memory/GA behavior follows the CD core. This states the reference
//! selects, pending validation of what shipping firmware configures (\[22\]).
//!
//! The public PRO `MAP_MCD` external RAM-cart mapper selects the upper aperture.
//! When enabled it returns `$0404` for 128 KiB or `$0505` for 256 KiB in
//! `$400000–$4FFFFF`, maps byte RAM on D7–D0 in `$600000–$6FFFFF`, with high
//! byte zero in word reads, and uses the low strobe and D0 in
//! `$700000–$7FFFFF` to enable writes. At mapper reset writes are disabled.
//! \[32\] upward address the byte array, wrapping at the configured capacity. This
//! is the PRO reference implementation and identifies no physical Sega RAM
//! cart capacity. The public HDL also explicitly acknowledges `$C00022` for
//! this mapper (\[22\]).
//!
//! Terraonion `MegaSD` is an independent FPGA cartridge and CD device.
//! Terraonion's official `MEGA SD DEV MANUAL REV.2` (\[25\]) defines the two
//! explicit header modes below: `SEGA SSF2` (at most 8 MiB) selects the enhanced
//! SSF2 mapper and `SEGA MEGASD` (at most 4 MiB) selects the ROM-write + Mega-CD
//! Mode 1 board; neither string selects the Sega standard mapper (D11; \[10\], \[23\],
//! \[25\]). Full header-detection, address-map, > 4 MiB default, and save analysis
//! (including comparison against Mega `EverDrive` PRO/X7) lives in
//! crates/top-cart/src/board.rs §3.2–§3.3. The table below reconciles
//! the official manual (\[25\]) against the GPGX `MegaSD` driver model (\[23\]).
//!
//!
//!```text
//! Profile | Modelled decode (\[23\]) and official DEV manual reconciliation (\[25\])
//! ROM write mapper | At `$A130FF`, `$57` (`'W'`) enables writes in the 4 MiB cartridge aperture (no banking mapper; Mega-CD hardware at `$400000`, backup uses 8 KiB CD BRAM). Other values restore ordinary write protection (\[23\], \[25\]).
//!```
//!
//! The `MegaSD` MD+ overlay uses the same key (`$CD54` word write to `$03F7FA`) and
//! port addresses as the PRO reference below. Official `MegaSD_DEV_Manual.pdf`
//! Rev. 2 (\[25\]) specifies `$03F7F6 = $4241` (`"BA"`) and `$03F7F8 = $5445`
//! (`"TE"`), which spell `"BATE"` despite a prose typo in \[25\] saying *"RATE"*,
//! matching the `"BATE"` ID observed in \[23\] vs `"RATE"` on Mega `EverDrive` PRO.
//! \[25\] documents commands `$10–$21`, including Firmware 1.04 file/DMA commands
//! `$1C–$21` (with `$1D` transferring into physical ROM space `$000000–$7FFFFF`
//! while 68000 runs from RAM with interrupts disabled); GPGX (\[23\]) implements
//! `$10–$1B`, reads the overlay key back from `$03F7FA`, returns a constant idle
//! command value, and leaves `$1C–$21` unsupported. Retail command latencies,
//! undocumented `MegaSD` firmware > 8 MiB banking, and full flash-cart coverage
//! remain [U-0167] and
//! [U-0018] (\[23\], \[24\], \[25\]).
//!
//! With the PRO MD+ feature selected, the reference overlays part of the
//! cartridge aperture. A word write of `$CD54` to `$03F7FA` enables it; other
//! word values disable it. With the overlay on, `$03F7F6/F8` read
//! `$5241/$5445`, `$03F7FC` reads the response, and `$03F7FE` starts a command
//! on a word write or returns `$FFFF` busy and `$0000` idle on a read.
//! `$03F800–$03FFFF` is the data buffer. A write while a command runs occupies
//! a single pending slot, replacing an earlier pending write. MCU acknowledge
//! advances the slot. Reset disables the overlay and clears busy/pending.
//! This is the reference transport. Command latencies and firmware-wide
//! coverage remain [U-0167] (\[24\]).
//!
//!
//! 4. **Lock-on and J-Cart.**
//!
//!
//!```text
//! Board | Behaviour | Evidence
//! Sonic & Knuckles lock-on | The 256 KiB patch below is the UPMEM device: the reference model loads it as 256 KiB at combined-image offset `$600000` and mirrors it across `$300000–$3FFFFF` while D0 is set (\[10\]). `$000000–$1FFFFF` selects the 2 MiB base ROM. With D0 clear, `$200000–$3FFFFF` shows the locked cartridge's own upper 2 MiB. A 2 MiB cart such as Sonic 3 wraps, so that window is its ROM. A larger cart does not mirror its header into that window. Forward `$A130F1` writes to the locked cart. With D0 set, `$200000–$2FFFFF` still shows that same locked-cart region and only `$300000–$3FFFFF` becomes the 256 KiB patch, repeated four times. Without a top cart, its undecoded region has no top driver. `crate::lock_on` models the board as a unit with its own cartridge edge. The cited emulator model overlays the patch and does not itself add a physical +2 MiB offset; the image layout has to supply the upper half. A concatenated image should carry a virtual lock-on board description and identify the save device from the upper game. Game Genie and Action Replay are separate lock-on-class devices and have no register map in this spec. | \[26\], \[10\], \[16\]. Empty connector residue, cheat-device maps and reset type are [U-0164].
//! Codemasters J-Cart | Shared TH is bit 0 of the value the write handler receives, for writes to `$380000–$3FFFFF` (canonical word at `$38FFFE`). On a word write and on an odd-byte write that bit is D0. On an even-byte write the handler receives the even byte in the low 8 bits, so bit 0 is D8. On a word read the first extra pad occupies D0–D5, TH is on D6, the second extra pad occupies D8–D13 and D14 is low in GPGX. D7 carries EEPROM SDA where fitted. Odd byte reads the low half and even byte reads the high half. Each set of low six bits follows the normal active-low pad multiplexing for the current TH phase. Model a shared TH transition at one bus effect edge and keep both pad states. EEPROM writes belong to the separate `$300000–$37FFFF` decode. | \[27\], I1, \[6\]. See D6 and [U-0164] for pad/lane/reset questions.
//!```
//!
//!
//! 5. **Unlicensed, multicart and custom profiles.**
//!
//! These are reference models, with provenance per row. PCB identities and
//! profiles are independent of header title. The SF-001/002/004 rows are
//! selected by the ROM-type field carrying the `SF` family together with
//! the matching product suffix, which is how the reference loader installs
//! them (\[13\]); a bare `SF` title without that pair selects nothing. The record of unverified protection
//! logic is [U-0017].
//! Blank strobes and behaviour outside a defined decode inherit the bus
//! interface and the underlying selected chip, where present.
//!
//!
//!```text
//! Family | Register effects, mapping and reset | Evidence
//! Realtec, e.g. Funny World & Balloon Boy, Whac-a-Critter, Earth Defense | GPGX builds the boot slice as eight copies of the 8 KiB at file offset `$7E000`, placed after the 4 MiB image, and reset maps that slice across `$000000–$3FFFFF`. The first read of `$100` in that model pulses a CPU-only reset; the source marks that pulse as unconfirmed on hardware. Writes to even `$402000` store a two-bit force mask and `$404000` a two-bit force value for two upper chip address lines. In terms of 64 KiB CPU page number, start with the low three page bits and replace bits 1–2 where the corresponding force-mask bits are set. D0=1 at `$400000` applies and locks the configuration until reset. PicoDrive copies the last 8 KiB of the loaded image into an extra bank and mirrors that bank across the aperture. It treats `$402000` data D4–D0 as a 128 KiB unit span, `$400000` D2–D1 and `$404000` D2–D0 as the high/low pieces of the base in those units, and applies valid changes dynamically. For a nonzero span and a valid base, the model projects repeating spans starting from that base. Behaviour at zero span and out-of-range configurations requires PCB evidence. The pin-forcing and span interpretations require arbitration. | \[11\], \[4\], D3
//! Address-selected X-in-1 | PicoDrive selects a source base of `(A & $3E) × $10000` on a `/TIME` write, ignores the data and projects the remaining ROM from that address into the low aperture. Reset selects base zero. GPGX's 64 KiB board instead rotates 64 pages modulo 64 from the address's low six bits. GPGX's generic handler invokes it for odd writes below `$A13060`. | \[4\], \[12\]
//! Radica read-select | A `/TIME` read selects the bank by address, with a subsequent data read using the new map. In the 64 KiB reference, OR CPU 64 KiB page with A6–\[32\] of the triggering address. The 128 KiB variant ignores \[32\] and maps the lower 2 MiB using the same OR rule with A6–A2. Its upper 2 MiB can be mirrored 8 KiB SRAM (Sensible Soccer Plus). GPGX supplies `$FFFF` on the trigger read. PicoDrive uses an additive 64 KiB source base, returns zero and resets the selector to zero. Actual output drive and reset retention need per-edition evidence. | \[12\], \[4\]
//! 1800-in-1 | A `/TIME` word read chooses a 128 KiB base with selector bits from \[32\], A2, A4 and A5 (highest to lowest). GPGX maps successive source pages starting there and returns `3` as the menu strap. Actual alternatives 0–3 select the menu variant. A5 versus A6 is underdetermined by accessed addresses. | \[12\], [U-0165]
//! Golden Mega 250-in-1 | Write in the `$080000–$08FFFF` decode (observed word at `$089000`), select 256 KiB block number with data bits D0, D7, D6 from highest to lowest, then map successive pages with wrap across the populated 2 MiB image. Other bit assignments fit the observed writes. | \[12\], [U-0165]
//! WD1601 family, observed Canon board | `/TIME` word `$A13002` switches upper physical 2 MiB of ROM to CPU `$000000–$1FFFFF` and repeated 8 KiB backup to upper 2 MiB. GPGX applies on address alone. Other WD1601 flash geometry and command data remain unknown. | \[12\], [U-0165]
//! SF-001 | Low-64-KiB writes at offsets whose bits A11–A8 are `$E`. D7 swaps first 256 KiB to physical byte offset `$380000` and on newer boards overlays odd SRAM at `$3C0000–$3FFFFF`. D5 locks further changes. GPGX uses D6 to disable cartridge read drive, with register writes still possible until locked. Reset clears control and selects linear mapping. | \[13\], \[5\]
//! SF-002 | Same E offset write filter in PicoDrive. D7 selects source `$000000–$1BFFFF` at CPU `$200000–$3BFFFF`, or the linear source when clear. Reset clears D7. | \[13\], \[5\]
//! SF-004 | PicoDrive writes low-64-KiB offsets with bits A11–A8 = D/E/F to separate latches. D register bit 7 gates SRAM. E bit 7 must be set for writes, E bit 6 selects an ascending set of eight 256 KiB windows wrapping modulo eight rather than replicating the same bank. F bits 6–4 select first bank for `$000000–$1FFFFF`. `/TIME` read returns \[39\] high nibble. Reset \[41\]/F=0 and E=`$80`. Other revisions and extra modes need validation. | \[13\], \[5\]
//! Protection-dependent low-ROM paging | In GPGX 32 KiB models, bank bits D5–D0 OR into the first MiB's address bits A20–A15. The alternate 64 KiB model repeats one bank (D3–D0) into the first MiB on a nonzero write. Zero restores default mapping for both. Register address is profile-specific. Map open reads as a decode outcome and only drive constants when evidence identifies board logic. | \[12\], \[14\], U-0017
//! Other custom ROM/save devices | GPGX and PicoDrive track further profiles including Super Mario World 64, Lion King 3, SF-004 variations, T5740 SPI save boards, cartridge flash command and protection register devices. Those entries are a research queue, with board-level evidence needed before assigning exact lanes, masks and transitions for all variants ([U-0165]). | \[14\], \[9\], U-0017
//!```
//!
//!
//! 6. **Pier Solar and Paprium.**
//!
//! **Pier Solar.** `PicoDrive`'s released-board compatibility model uses
//! `$A13001` as a control latch, reset value 1. D1 enables writes to
//! `$A13003/05/07`, which select 512 KiB ROM banks for `$280000`,
//! `$300000` and `$380000`. Aligned word writes use the low byte. A selector
//! has four bits, one for each of the 16 banks of the 8 MiB image (\[44\], \[43\]).
//! The windows start as banks 5, 6 and 7 (\[44\], \[43\]); \[7\] starts them at 0. The low
//! `$000000–$27FFFF` is linear after the boot phase. Software toggles SPI at
//! `$A13009` (D0 data in, D1 clock, D2 active-low hold, D3 active-low chip
//! select) and reads data out through `$A1300B`. The reviewed compatibility
//! device uses a 16-bit address, 64 KiB array and 128-byte write page, MSB
//! first. With chip select low and hold inactive, opcodes `01/02/03/04/05/06`
//! write status, write data, read data, disable writes, read status and
//! enable writes respectively. In that model the rising clock edge shifts
//! in a bit or advances the outgoing bit. Raising chip select resets command
//! framing and releases output high. The array write gate uses status D1.
//! Status D3–D2 protects nothing, the highest 16 KiB, the highest 32 KiB,
//! or the whole array for values 0 through 3. Reads increment through the
//! whole array; writes increment within the 128-byte page. The model updates
//! array bytes during reception. Exact fitted part, chip-select timing and
//! programming latency are [U-0168] (\[7\], \[8\]).
//!
//! The boot model repeats the first 32 KiB of the image and opens the ROM after
//! three byte reads in `$010000–$01FFFF` (\[7\]). \[44\] and the T-5740 board of
//! \[43\] have no such phase: they mirror the same 32 KiB, for byte reads only, at
//! `$018100–$0181FF`. The slice offset 0 is thus `consensus`, and the extent and
//! the end condition are `single-source`. The `PicoDrive` author explicitly identifies
//! this as a substitute for a more involved protection sequence. Physical
//! unlock and reset behavior, the role of D0, and input-decode details remain
//! [U-0017]
//! and [U-0168]. The CD enhancement uses a cartridge plus CD path and does not make
//! the cartridge a standard SSF2 board (\[7\], \[21\], B2).
//!
//! **Paprium.** Public replacement projects expose a guest/coprocessor boundary.
//! In Krikzz's replacement, the first 8 KiB of the cartridge aperture is
//! dual-port RAM, seeded from flash on reset. With the SDRAM overlay on,
//! `$002000–$00FFFF` selects SDRAM through a coprocessor pointer that advances by two bytes
//! on each completed CPU read. Other
//! selected low-aperture addresses use flash. The CPU submits nonzero
//! command words at `$001FEA`, opcode in the high byte. The MCU sets
//! `$001FE4` D2 and `$001FE6` D14 during service, clears both on completion
//! and replaces the command word with its response. The public model includes
//! a `$00AA` → `$00FF` handshake, `81/84` overlay enable/disable,
//! `DB` DMA setup, `DF/E0` save reads/writes and operations for sprite lists,
//! unpacking, audio and `MegaWire`. This describes the compatibility hardware
//! only. The public sources include startup and protection substitutes.
//! Retail command timing, fuller opcode semantics, hidden status/watchdog
//! behavior and hardware revision differences are [U-0169] (\[28\], \[29\]).
//!
//!
//! 7. **Large-ROM mappers: `PicoDrive` behaviour.**
//!
//! **Loading and selection**
//!
//! \[33\] has **no explicit 32 MiB rejection** in its cartridge loader. It allocates
//! resident storage based on the input length, rounded to a power of two and at
//! least 512 KiB alignment for MD, plus execution-protection padding. Allocation
//! failure is reported. Lengths and allocation arithmetic use signed `int` in
//! these paths: this is not an unlimited-size or overflow-safe contract, and no
//! portable maximum file size can be inferred from it. Its mapper's addressable
//! extent is separate from the ability to load bytes. (`ref:
//! PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/cart.c:713-822`,
//! `single-source`.)
//!
//! Configuration matching can select other boards first. The supplied config
//! selects the same SSF2 implementation for a `SEGA SSF` prefix at `$100`
//! (including `SEGA SSF2`) and for an international title beginning
//! `SUPER STREET FIGHTER2 The New Challengers`; the latter disables SRAM.
//! Otherwise, **size > 4 MiB**, with no previously detected cartridge hardware,
//! selects that SSF2 implementation. There is no separate > 32 MiB selection
//! branch or Road Rash-specific mapper in these selection paths. ROM-end header
//! values do not control this size fallback. (`ref:
//! PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/carthw.cfg:116-130`;
//! `pico/cart.c:1070-1105,1149-1150,1292-1328`, `single-source`.)
//!
//! **Registers and bank extent**
//!
//! The following table describes \[33\], **not an extension to Sega's hardware spec**.
//! All rows: `ref: PicoDrive@91a378c503e3ae7fa1966b19b55b18f234b98f60:pico/carthw/carthw.c:15-103`
//! and `pico/memory.c:1163-1189`, `single-source`.
//!
//!
//!```text
//! Access | Effect
//! Odd byte `$A130F3, F5, F7, F9, FB, FD, FF` | Select 512 KiB physical bank for logical slot 1, 2, 3, 4, 5, 6, 7 respectively
//! Logical slot `n` | CPU range `n × $80000` through `(n+1) × $80000 - 1`; physical bank `b` starts at file offset `b × $80000`
//! `$A130F1` byte / `$A130F0` word | Ordinary SRAM control, low data bits D0 mapped and D1 read-only state; does not remap slot 0
//! Other even byte addresses in `$A130F0–FF` | No bank selection; pass through ordinary I/O
//! Word writes at even `$A130F2–FE` | Forward the **whole word value** into the bank-selection path, not explicitly masked to its low byte
//! Reset of mapper bookkeeping on startup | Banks recorded as 0–7; slot 0 remains fixed; initialization of actual memory map is described below
//! Missing physical bank (bank start at or beyond loaded length) | Reject write, retain previous bank and mapping; no modulo wrap and no forced open-bus mapping
//!```
//!
//! For **byte writes**, all eight bank bits participate: banks 0–255 cover
//! 128 MiB of backing storage. In particular bank 64 reaches offset `$02000000`,
//! so > 32 MiB can work without a new mapper selection. Sega's six-bit mask is
//! absent. There is no PRO P/W protection, writable-ROM enable, swappable slot 0,
//! or bank-31 SRAM special meaning in this implementation. (\[33\] carthw.c:35–65,
//! 89–103, `single-source`; capacity arithmetic.)
//!
//! **Do not generalize the 128 MiB figure to word writes.** \[33\] accepts a full word
//! before calculating a 32-bit bank offset, while its retained bank array is
//! only eight bits per slot. A valid bank ≥ 256 can therefore be mapped but its
//! recorded identity is truncated, and save/load replays that truncated identity.
//! The shift also cannot represent arbitrarily large offsets. This is inconsistent
//! implementation behavior, not evidence for a 16-bit hardware mapper or a
//! reliable 32 GiB `PicoDrive` capacity. No synthetic execution verified this path.
//! (\[33\] carthw.c:15–22,27–31,35–79, `single-source`; arithmetic inference.)
//!
//! **Initial map, unmapped space and SRAM caveats**
//!
//! \[33\] initially maps resident ROM linearly from CPU `$000000` to the lesser of
//! its length rounded to the memory-map bank size and `$A00000` (10 MiB).
//! Consequently `$400000–$9FFFFF` can still expose backing ROM independently
//! of the seven switchable slots below `$400000`. It does **not** make a
//! > 32 MiB file linearly addressable on the 24-bit CPU bus. Other device mappings
//!> then occupy their normal ranges. (\[33\] `pico/memory.c:1266-1326`, `single-source`.)
//!
//! **Partial final bank: loader padding is observable**
//!
//! \[33\] accepts a partial final bank: the check is on the bank's **start**, not its
//! end. A successful write maps the entire 512 KiB window, including backing
//! allocation beyond the input. Missing banks retain the old mapping.
//! (\[33\] `pico/carthw/carthw.c:15–22,35–57`, `single-source`.)
//!
//! For an ordinary binary MD input of `len` bytes (not an SMD wrapper), distinguish
//! three extents. \[33\] rounds its reported loaded length to `R = ceil(len / 4) × 4`.
//! It allocates the next power of two covering R, aligned to at least 512 KiB,
//! and adds four more bytes if fewer than four bytes remain after R. This does
//! **not** pad the source file on disk or report the allocation size as ROM size.
//! (\[33\] `pico/cart.c:713–740,744–820`, `single-source`.)
//!
//! On the inspected Linux path, the allocation is anonymous, zero-initialized
//! memory (\[35\] `linux/plat.c:192–228`, `single-source`). Thus the input-to-R gap
//! and the allocation tail start as `$00`, with no `$FF` fill or ROM mirroring.
//! However, insertion writes an execution guard at R: in guest byte order,
//! `$60 $00 $FF $FE`. Those four bytes are observable through a selected partial
//! bank wherever they lie within its window; later padding remains zero. For
//! example, an input ending two bytes before a 512 KiB boundary rounds R to that
//! boundary: the two missing bytes in the last bank are zero, while the guard
//! is outside that bank. The next bank is still rejected because its start is
//! at R. Since R and the bank boundary are both four-byte aligned, the guard
//! either fits in that bank or begins beyond it. This is an emulator
//! crash-protection artifact, not cartridge data or electrical open
//! bus. (\[33\] `pico/cart.c:758–762,797–807,826–835`; carthw.c:15–22,50–57;
//! \[35\] above, `single-source`, address arithmetic inference; no runtime probe.)
//!
//! Addresses genuinely left unmapped use zero below `$400000` and P's simulated
//! floating-bus response above it. This is separate from allocated ROM padding.
//! (\[33\] `pico/memory.c:199–223,1271–1283`, `single-source`.)
//! The project contract in §6 adopts acceptance and zero fill, **deliberately
//! omitting P's injected execution guard and four-byte logical-length rounding**.
//! It does not claim byte-exact `PicoDrive` tail compatibility.
//!
//! \[33\] parses `RA` range/EEPROM declarations and otherwise supplies a default
//! `$200000–$203FFF` save range. SRAM callbacks overlay ROM reads during initial
//! mapping. Their ROM fallback uses the CPU address directly. A subsequent SSF
//! bank write replaces read handlers for its whole slot with direct ROM mapping,
//! including any overlapped SRAM read handler; write handlers are not replaced.
//! Thus SRAM and banking can interact differently depending on access order.
//! This is not a sound model to copy into `top-cart`. Although \[33\] records D1 in
//! its control state, the inspected C SRAM write handlers check mapped status
//! and do not enforce D1. (\[33\] `pico/cart.c:1297-1335`;
//! `pico/memory.c:924-1015,1163-1189,1286-1296`;
//! carthw.c:50–57, `single-source`, C handler scope only.)
//!
//!
//! 8. **Large-ROM mappers: hardware profiles and SSF-FS.**
//!
//! All rows use 512 KiB banks. The hardware models below are **distinct** from
//! P's unmasked fixed-slot-0 implementation. Evidence/confidence applies to the
//! whole row, including SRAM and protection details.
//!
//!
//!```text
//! Profile | Detection and capacity | Registers and protection | Save interaction | Evidence
//! Sega standard SSF / `315-5779` | Physical board; loader policy recognizes `SEGA SSF` or eligible large images; six bits, 64 banks = 32 MiB | Slot 0 fixed; odd `$A130F3–FF` slots 1–7; `$A130F1` SRAM control D0 enable / D1 protect | Ordinary parallel SRAM aperture, not special physical bank 31 | \[42\] / crates/top-cart/src/board.rs §3.1, `official` for hardware; header/size rules are project policy
//! Mega EverDrive PRO Extended-SSF | `SEGA SSF` at `$100`; five bits, 32 banks = 16 MiB addressable memory | Word-only write-only `$A130F0–FE`, slots 0–7; CTRL0 P D15 must be set, W D13 enables memory writes, L D12 LED, C D11 swaps cartridge and CD address spaces | Physical bank 31 is backup RAM (512 KiB); leaves 31 ROM banks, 15.5 MiB | \[37\] lines 1–51, `official`
//! Mega EverDrive X7/X-series v2 | `SEGA SSF`; text says 16 or 32 Mbyte depending on chip, but published register diagram exposes only five bank bits (16 MiB) | Word register layout `$A130F0–FE`; CTRL0 P D15, X D14 32X mode, W D13 write enable, L D12 LED; other slots use D4–D0 | Banks 30–31 reserved by OS; upper 256 KiB of bank 31 battery SRAM | \[38\] Extensions / Mapper control, `official`; unresolved 32 MiB claim U-0535
//! MegaSD Enhanced SSF2 Rev.2 | `SEGA SSF2` at `$100`; four bits, 16 banks = 8 MiB | `$A130F0` byte P D7 and W D5; `$A130F1` slot 0 requires P; odd F3–FD slots 1–6; FF slot 7 plus special-bank D7; F0/F1 may be one word write | FF=`$80`: 16 KiB odd-byte NV-SRAM; FF=`$81`: PCM interface; W required for writes to both | \[41\] pp. 8–9, `official`
//!```
//!
//! `MegaSD`'s separate `SEGA MEGASD` mode is a **4 MiB flat ROM + CD Mode 1**
//! profile; `$A130FF = $57` enables ROM writes and saves use 8 KiB CD backup RAM.
//! It is not the documented solution for a > 32 MiB image. Later undocumented
//! `MegaSD` firmware behavior remains U-0018; Rev.2 cannot establish its capacity.
//! (\[41\] p. 8, `official`; crates/top-cart/src/board.rs §3.2, `unknown` for later behavior.)
//!
//! **SSF-FS is guest software, not a larger resident hardware decoder**
//!
//! \[39\] documents PRO SD-backed logical ROM: banks 0–15 are permanently resident
//! in PSRAM0; higher logical banks are cached in fourteen PSRAM1 banks (7 MiB),
//! with least-recently-used eviction excluding mapped banks. The library detects
//! its environment, falls back to ordinary SSF-style register switching on
//! emulators, and falls back to `$A130F1` bit 0 plus the `$200000` save area there.
//! On `EverDrive` it uses extended bank-31 backup RAM. \[39\] calls logical file size
//! virtually unlimited, but explicitly leaves emulator capacity to the emulator.
//! (\[39\] How it works / Operating modes / Compatibility, `official` library contract.)
//!
//! The library API takes a 16-bit logical bank number. In its standard emulator
//! path, the inspected library emits a **word bank write** to `$A130F0 + 2×slot`,
//! with no six-bit truncation in the library. It probes writable memory in slot 0
//! to choose the save method. This gives concrete software evidence for wider
//! bank values; the API's arithmetic span (65,536 × 512 KiB = 32 GiB) is **not**
//! a claim that `PicoDrive` or any physical cart supports that entire span.
//! (\[40\], `single-source`; \[39\] API, `official` for argument type.)
//!
//! Therefore P's > 32 MiB behavior resembles the **emulator fallback of SSF-FS**,
//! with an unmasked SSF bank index. Real PRO can serve logical files larger than
//! resident memory by running SSF-FS's file/cache protocol. \[33\] does not emulate
//! that protocol merely by accepting a large image. No inspected hardware manual
//! specifies P's exact combination of eight-bit bank writes, fixed slot 0,
//! 10 MiB initial linear decode and retain-old-bank out-of-range behavior.
//! (\[33\] §2, \[37\]/\[38\]/\[41\], \[39\]/\[40\] above, `single-source` comparison;
//! physical equivalence `unknown`, U-0535.)
//!
//!
//! 9. **Large-ROM mappers: Genesis Plus GX comparison.**
//!
//! These are observations of \[36\] at its pinned revision, not corrections to vendor
//! specs. All rows are `single-source` and cite `ref:
//! Genesis-Plus-GX@2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0:` plus the paths below.
//!
//!
//!```text
//! Aspect | \[36\] behavior and divergence from P | Locator
//! File capacity | Compile-time `MAXROMSIZE`; default 10 MiB, common libretro targets 32 MiB, some 16 MiB; Wii 15 MiB. The libretro file loader rejects larger input. This reference does not establish > 32 MiB support | `core/loadrom.h:43-45`; `Makefile.libretro:57,118,134,525`; `Makefile.wii:33`; `libretro/libretro.c:350-360`
//! Bank index | 512 KiB remap masked by rounded image-size mask, rather than P's missing-bank rejection; padded tail is `$FF` | `core/cart_hw/md_cart.c:321-350,1301-1315`
//! `SEGA SSF` | Chooses generic 512 KiB mapper including slot 0; differs from P's fixed slot 0 and ordinary SRAM control at F1 | `core/cart_hw/md_cart.c:546-552,1301-1327`
//! Header ordering | The `SEGA SSF` substring test precedes `SEGA SSF2`; it also matches `SEGA SSF2`, shadowing the subsequent MegaSD branch in this revision. Do not copy this ordering | `core/cart_hw/md_cart.c:546-558`
//! Title exceptions | Demons of Asteborg, Astebros, Daemon Claw, Real Bout Fatal Fury Genesis Lite force default SSF+SRAM handling ahead of the marker match; Super Street Fighter II selects fixed-slot-0 variant by domestic title | `core/cart_hw/md_cart.c:538-575`
//! Default SRAM coexistence | Default TIME handler dispatches addresses above F1 to banks, F0/F1 to Sega SRAM handler; marker path bypasses that split | `core/cart_hw/md_cart.c:2287-2308`; `core/mem68k.c:967-970,1310-1313`
//!```
//!
//! Agreement on bank granularity does not resolve index width, out-of-range
//! policy, slot 0, or SRAM behavior. No `consensus` hardware claim is made from
//! these divergent references. (\[33\]/\[36\] cited above.)
//!
//!
//! 10. **Large-ROM mappers: `BlastEm` comparison.**
//!
//! B's ordinary binary loader starts with a zeroed 512 KiB allocation, doubles
//! with zeroed allocations as required and retains the actual byte count. There
//! is no complete-bank refusal on this path and no execution guard appended
//! there. Before ROM database lookup, non-power-of-two images may have the
//! third quarter copied into the last quarter of the next
//! power-of-two extent (when the input ends at or before the three-quarter
//! point). Thus \[34\] combines zero allocation padding with a specific two-chip
//! mirroring heuristic; it is not an all-`$FF` tail contract. (`ref:
//! BlastEm@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:system.c:267–295`;
//! `romdb.c:1405–1417`, `single-source`.)
//!
//! \[34\] selects its MED-v2 profile for `SEGA SSF`, or the Sega mapper for certain
//! images over 4 MiB whose header end is at most 4 MiB. Bank writes mask against
//! 16 MiB for MED-v2 or the next power-of-two image extent for the Sega mapper,
//! rather than P's missing-bank retention. The marker profile can swap slot 0
//! and has protection semantics. This is a divergence, not independent support
//! for the bounded `SsfWide8` profile. The task explicitly chooses \[33\] as the
//! compatibility reference for §6; \[34\] remains the general MD reference. (`ref:
//! BlastEm@1935a96634f89ff43ee43bcdbeb1d7257c70afdb:romdb.c:261–302`;
//! `sega_mapper.c:329–380`, `single-source`.)
//!
//!
//! 11. **Missing owner-image evidence.**
//!
//! Collect **metadata only**, after normalizing any SMD/interleaved wrapper:
//!
//! - Actual byte length and normalized SHA-1; do not identify by filename.
//! - System field `$100–$10F`, preserving exact bytes and padding: distinguish
//!   `SEGA SSF`, `SEGA SSF2`, `SEGA MEGASD`, and ordinary Sega strings.
//! - Domestic `$120–$14F` and international `$150–$17F` titles; product/revision
//!   `$180–$18D`; header checksum `$18E–$18F` for matching verified metadata.
//! - Big-endian ROM start/end `$1A0–$1A7`; compare inclusive declared extent
//!   with actual size rather than trusting it as an allocation or mapper command.
//! - Save declaration `$1B0–$1BB` (`RA`/`FL`, type/lane, start/end), and any
//!   supplied explicit board manifest or author documentation.
//! - Locally trace bank-port writes: byte vs word, largest bank, slot 0/\[33\]/W
//!   use, ROM-write probe, SRAM access and any `EverDrive` file-I/O activity.
//!   Record address/value observations, not game code or memory dumps.
//!
//! This checklist is a **project investigation procedure**, using the header
//! layout already specified in crates/top-cart/src/lib.rs, not a claim that a
//! header proves physical wiring. Size/marker cannot distinguish the competing
//! contracts above. The owner's exact mapping remains
//! [U-0534].
//! Wider indices, padding/bounds and the X-series capacity contradiction remain
//! [U-0535], extending
//! [U-0018].
//!
//!
//! 12. **`SsfWide8` implementation contract (partial-bank amendment).**
//!
//! This is project compatibility policy, based on `single-source: PicoDrive`
//! observations in §2. An earlier implementation provided the complete-bank subset; this contract accepts partial final banks. It is not a Mega `EverDrive` PRO hardware model.
//!
//! **Extent, reads and bank writes**
//!
//! - Keep `Mapper::Ssf` as Sega's six-bit board. `Mapper::SsfWide8` has a fixed
//!   slot 0 and seven switchable 512 KiB windows in the normal 4 MiB aperture.
//!   Preserve physical bank 31 as ROM. Do not copy P's extra 10 MiB initial map.
//! - Let `len` be the actual normalized image byte length, before any backing
//!   padding, and `bank_size = 512 KiB`. For an otherwise valid nonempty image,
//!   `bank_count = ceil(len / bank_size)` (1–256); the final bank may be partial.
//!   Use checked arithmetic and retain the **unmodified** image length and content
//!   identity. No header-end value, allocation rounding or padding changes them.
//! - For a valid selected bank `b`, physical offset is `b × bank_size + offset`
//!   where `0 <= offset < bank_size`. Below `len`, return the original byte.
//!   At or above `len`, return **driven `$00` on the addressed byte lane** to the
//!   end of that bank. This applies to CPU reads and other cartridge ROM read
//!   consumers. A word read assembles its two bytes with the usual big-endian
//!   lanes; a word crossing EOF can contain one image byte and one zero byte.
//!   SRAM overlays retain their independent priority below.
//! - Zero fill is the explicit project choice derived from P's Linux allocation
//!   padding, with B's initially zeroed allocation as comparison. It is neither
//!   `$FF`, modulo mirroring nor open bus. Do **not** inject P's `$6000FFFE`
//!   execution guard. Do not round the logical length to four bytes. These are
//!   intentional divergences from \[33\], as are the aperture and SRAM rules. Tests
//!   must label the reference basis `single-source` and the guard omission as
//!   project policy; no hardware fill-byte claim is made.
//! - Physical zero padding to `bank_count × bank_size` is optional: checked reads
//!   that synthesize zero are equivalent. Do not rewrite the user's file or hash
//!   padded backing as the input. No power-of-two allocation is required here.
//! - Byte values 0–255 and word values 0–255 select a bank iff `b < bank_count`.
//!   This includes the partial final bank. Missing-bank writes retain the old
//!   selection, with no modulo wrap or open-bus mapping. Any nonzero word high
//!   byte names an absent bank in this bounded profile and retains the mapping.
//!   Slot 0 remains fixed; even-byte non-selection and ordinary F1 save control
//!   remain unchanged. P's bank-start check is the basis (§2); using true `len`
//!   rather than R does not change bank count at 512 KiB boundaries.
//! - Reset selects bank n in slot n when present; for explicit small images,
//!   slots whose initial bank is absent select bank 0. This last fallback is
//!   project policy ensuring every live selection meets the restore invariant.
//!
//! **Selection and refusal contract**
//!
//! Explicit/revision and catalog profiles win. Existing known-board header rules
//! (`T-5740`, `MegaSD`) retain priority and their capacity refusals. Otherwise,
//! **all images over 32 MiB and up to and including 128 MiB auto-select
//! `SsfWide8`**, whether bank-aligned or partial, including `SEGA SSF`.
//! Exactly 32 MiB keeps existing selection. No filename or title exception is
//! used. This adopted automatic policy is not hardware identification
//! and does not resolve U-0534.
//!
//! The board chip says: “Wide SSF mapper, compatibility profile. Not verified on
//! hardware.” The Cartridge board menu offers `ssf-wide8` explicitly. Explicit
//! selection also accepts otherwise valid nonempty images at or below 32 MiB,
//! including partial banks; 32 MiB is an **automatic threshold**, not a minimum
//! capacity for this profile. Such a choice must not produce “more than 32 MiB”
//! or a large-image refusal merely because the image is small or unaligned.
//! Ordinary malformed-image errors remain applicable.
//!
//! For an otherwise unidentified image **over 128 MiB**, introduce a distinct
//! refusal reason `WideSsfCapacityExceeded` (rather than reusing
//! `NeedsBoardProfile(LargeImage)`, whose existing text says “more than 32 MiB”).
//! Use the same capacity reason when an explicit `ssf-wide8` choice exceeds
//! 128 MiB. Its complete player-facing sentence is:
//!
//! > This ROM exceeds the 128 MiB capacity of the Wide SSF compatibility mapper.
//!
//! This reason describes the actual failed bound. Do not offer `ssf-wide8` as a
//! successful remedy for it, truncate the image or compute a wrapped bank count.
//! Known boards and verified explicit profiles retain their own capacity errors;
//! this amendment does not impose a new global cap on unrelated board models.
//!
//! **SRAM and savestates**
//!
//! Compose standard SRAM independently of bank translation. Ordinary F1 save
//! control must not select slot 0 or writable ROM. SRAM enabled/protected
//! behavior and ROM fallback continue through remaps, preserving save geometry
//! and byte lanes. Do not duplicate P's callback-replacement behavior. Keep the
//! separate `EverDrive` and `MegaSD` board types for their own hardware semantics.
//!
//! On 32X, `SsfWide8` is an emulator-only board with `PicoDrive` as its reference.
//! With ADEN=1 and RV=0, 68000 accesses in the native `$200000–$203FFF` window
//! can still reach the cartridge's declared standard odd-lane parallel SRAM
//! while bit 0 of `$A130F1` is set. Word accesses strobe SRAM on the low byte.
//! The high byte floats. The cartridge's declared address bounds and write
//! protection still apply. The adapter's standard ROM window rules apply
//! throughout, including when SRAM is disabled, and all other boards follow the standard 32X address decode in
//! `crates/top-core/src/x32/map.rs`.
//! Confidence: **single-source (`PicoDrive`), emulator-only board**.
//! Ref: `PicoDrive`@`b6c2681fdb3be60febf61cdb935fb628519ba586`
//! `pico/memory.c:924–944,971–991,1286–1297` and
//! `pico/32x/memory.c:2381–2408`, as recorded in the
//! Road Rash research.
//!
//! Serialize all selected banks and save controls; retain checked arithmetic
//! and immutable backing identity. On restore, derive `bank_count` from the
//! current image's original normalized length, not serialized padding or a
//! serialized count. Validate identity, profile, length/capacity and controls as
//! usual, **require slot 0 = 0, and reject every bank index `>= bank_count`**
//! (including indices below 256). Reject invalid state before modifying the live
//! cartridge; do not clamp, mask, modulo-wrap or silently retain live selections.
//! The partial final bank (`bank_count - 1`) is valid. Compare in a type that can
//! represent count 256: bank 255 is valid at 128 MiB. Regenerate zero fill from
//! length after restore; it is not mutable state or extra ROM content.
//!
//! Hardware measurement and owner-image runtime acceptance remain outstanding.
//! Synthetic tests establish this bounded contract, not physical flashcart
//! behavior or exact `PicoDrive` compatibility.
//!
//!
//! # Known unknowns
//!
//! U-0130 through U-0159 are not on this branch (parallel reviews are
//! filing other numbers; the cartridge questions start at U-0160).
//!
//! - [U-0160] — retail 315-5779 latch, strobes, bank misses and /TIME reads.
//! - [U-0163] — `EverDrive` model and firmware map, including the $A130F1 alias.
//! - [U-0164] — lock-on residue, J-Cart lanes, Game Genie and Action Replay.
//! - [U-0165] — Realtec and other unlicensed PCB maps.
//! - [U-0167] — flash-cart command matrix and CD overlay timing.
//! - [U-0168] — Pier Solar SPI part and protection handshake.
//! - [U-0169] — Paprium retail commands and revision map.
//! - [U-0017] — unlicensed protection hardware truth.
//! - [U-0264] — protection-dependent low-ROM paging profiles.
//! - [U-0534] — the owner large-image mapper identity.
//! - [U-0535] — wide-SSF capacity and bounds, including the X-series contradiction.
//!
//! # References
//!
//! 1. Header and external RAM convention, development board word writes | [Sega Genesis Software Manual](https://segaretro.org/images/9/95/GenesisSoftwareManual.pdf), 1991/07/09 reference 229 “Cartridge,” §§1–3 pp. 1–3 and 02/20/92 S-W revision p. 86. Territory extensions: ref: Genesis-Plus-GX@2499cd3:core/loadrom.c:1078–1117 | `official` for the manual fields, `single-source` for latter parser conventions
//!
//! 2. Standard six-bit mapper map, reset, RAM control | [Sega Genesis Technical Bulletin #20](https://segaretro.org/images/2/27/GenesisTechnicalBulletins.pdf), “Regarding the Production of Games over 16 Mbits,” p. 2, “Regarding MEGA DRIVE Bank Switching,” pp. 3–4 | `official`
//!
//! 3. Standard mapper write widths and reset at startup | ref: PicoDrive@91a378c:pico/carthw/carthw.c:15–101 | `single-source`
//!
//! 4. Realtec, multicart and Radica models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:113–300 | `single-source`
//!
//! 5. SF board models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:511–730 | `single-source`
//!
//! 6. J-Cart model | ref: PicoDrive@91a378c:pico/carthw/carthw.c:1170–1207 | `single-source`
//!
//! 7. Pier Solar mapper and protection approximation | ref: PicoDrive@91a378c:pico/carthw/carthw.c:310–498 | `single-source`
//!
//! 8. SPI model and phase behavior | ref: `PicoDrive@91a378c:pico/carthw/eeprom_spi.c:43–359` | `single-source`
//!
//! 9. Further protection models | ref: PicoDrive@91a378c:pico/carthw/carthw.c:747–1166, `pico/carthw.cfg` board inventory | `single-source`
//!
//! 10. Sega mapper and lock-on implementation | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1223–1329, 2287–2314 | `single-source`
//!
//! 11. Realtec reference model | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:999–1026, 1894–1959 | `single-source`
//!
//! 12. Multicarts and address/data-controlled reference mappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1990–2257, 2287–2314 | `single-source`
//!
//! 13. SF family reference mappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:1334–1591 | `single-source`
//!
//! 14. Further protection/SPI/flash models | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:102–265, 1595–1890, 2316–2577 | `single-source`
//!
//! 15. Full-byte selector, identity startup and mapping detection in jgenesis | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:123–217 | `single-source`
//!
//! 16. Header-derived lane ranges and save evidence, lock-on metadata | ref: jgenesis@c00da91:backend/genesis-components/src/cartridge/external.rs:12–112; ref: jgenesis@c00da91:backend/genesis-components/src/cartridge.rs:72–124 | `single-source`
//!
//! 17. X-series Extended SSF and I/O | [Krikzz, extended_ssf-v2.txt](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt), 2014-09-22, lines 4–65; [original Mega EverDrive v1 version](https://krikzz.com/pub/support/mega-everdrive/v1/dev/extended_ssf-v2.txt) | `official`
//!
//! 18. PRO/CORE word spec and SSF reference RTL behaviour | ref: mega-ed-pub@7064f45:extended-ssf.md:1–51; ref: mega-ed-pub@7064f45:fpga/mapper/map_ssf/map_ssf.sv:16–111 | `official`
//!
//! 19. X7 bank 31 and I/O observations | [Robert Hargreaves, Detecting Mega Everdrive Models](https://blog.roberthargreaves.com/2025/02/05/detecting-mega-everdrive-models), hardware idle-status table and SRAM note | `hw-measured` for those X7 idle values, `single-source` for wider series inference
//!
//! 20. PRO/CORE EDIO, addressing, status and FIFO behaviour | ref: mega-ed-pub@7064f45:edio/everdrive.h:13–141; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/base_io.sv:32–139, 146–238, 243–364; ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/everdrive.sv:185–193 | `official`
//!
//! 21. PRO usage, modes, restrictions and ROM suffixes | [Krikzz, Mega EverDrive PRO user manual](https://krikzz.com/pub/support/mega-everdrive/pro-series/mega-ed-pro-manual.pdf), pp. 2–3, 12–13; ref: mega-ed-pub@7064f45:edio/README.md:1–13 | `official`
//!
//! 22. CD external backup mapper and public top-level project selection | ref: mega-ed-pub@7064f45:fpga/mapper/map_mcd/map_mcd.sv:12–50; ref: mega-ed-pub@7064f45:fpga/mapper/lib_bram/ram_cart.sv:21–80; ref: mega-ed-pub@7064f45:fpga/mapper/map_smd_cd/hub.sv:6–25; ref: mega-ed-pub@7064f45:fpga/mapper/lib_mcd/mcd_core.sv:29–67 | `official` for reference design
//!
//! 23. Terraonion `MegaSD` interface evidence | [Terraonion MegaSD product and DEV manual](https://terraonion.com/en/product/megasd/index.html); ref: Genesis-Plus-GX@2499cd3:core/cart_hw/megasd.c:77–101, 150–343, 479–971; ref: Genesis-Plus-GX@2499cd3:core/cart_hw/md_cart.c:537–575 | `official` for product scope, `single-source` for driver behavior
//!
//! 24. PRO MD+ overlay, transport and reset | ref: mega-ed-pub@7064f45:fpga/mapper/lib_base/mdp.sv:161–251 | `official` for reference design
//!
//! 25. Terraonion `MegaSD` DEV manual Rev. 2 | Terraonion, *MEGA SD DEV MANUAL REV.2* (`https://downloads.terraonion.com/public/MegaSD_DEV_Manual.pdf`, 9 pp.; Wayback snapshot `20230314184450`), MD+ commands `$10–$21`, `SEGA MEGASD` Mode 1, `SEGA SSF2` enhanced mapper | `official`
//!
//! 26. Lock-on decode and patch overlay | [Plutiedev, Sonic & Knuckles Lock-on](https://plutiedev.com/lockon); [sanni cartridge reader, MD support](https://github.com/sanni/cartreader/blob/master/Cart_Reader/MD.ino), lock-on path; G2 | `single-source` for full physical forwarding; independent agreement on patch window
//!
//! 27. Pad packing and shared TH | ref: Genesis-Plus-GX@2499cd3:core/input_hw/gamepad.c:290–305; I1 | `single-source`
//!
//! 28. Paprium public replacement map and handshake | ref: mega-ppm@84be6bd:fpga/paprium.sv:74–100; ref: mega-ppm@84be6bd:fpga/sdram_io.sv:35–53; ref: mega-ppm@84be6bd:mcu/mame.h:61–115; ref: mega-ppm@84be6bd:mcu/paprium.c:63–102, 129–232 | `single-source`
//!
//! 29. Public Paprium model limitations and provenance | [Paprium MiSTer project, history and lineage](https://github.com/thekoalakoa/Paprium_MiSTer/blob/main/README.md); W1 reset/boot substitutions | `single-source`
//!
//! 30. CFI NOR parts and layouts, T-5740 SPI EEPROM board | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/flash_cfi.c, `flash_cfi.h`, `md_cart.c` (CFI and T-5740 selection), `eeprom_spi.h` | `single-source`
//!
//! 31. `MegaWiFi` NOR pairing and `$A130C0–$A130CF` window; Realtec word-lane positions cross-check | ref: blastem@1935a96:romdb.c, megawifi.c | `single-source`
//!
//! 32. Linear-board RAM always writable; D1-to-write-enable wiring doubt | ref: ares@1875ec6:ares/md/cartridge/board/linear.cpp, standard.cpp | `single-source`
//!
//! 33. [PicoDrive](https://github.com/notaz/picodrive/tree/91a378c503e3ae7fa1966b19b55b18f234b98f60), commit `91a378c503e3ae7fa1966b19b55b18f234b98f60`, 2026-11-22. Both notaz and irixxxx remote HEADs resolved to this commit during research | `single-source`, implementation observation
//!
//! 34. [BlastEm libretro fork](https://github.com/libretro/blastem/tree/1935a96634f89ff43ee43bcdbeb1d7257c70afdb), commit `1935a96634f89ff43ee43bcdbeb1d7257c70afdb` | `single-source`, independent implementation observation
//!
//! 35. PicoDrive’s pinned [libpicofe submodule](https://github.com/notaz/libpicofe/blob/2e219085fb151870a96ec4c5da26c65c28ad6753/linux/plat.c), commit `2e219085fb151870a96ec4c5da26c65c28ad6753` | `single-source`, Linux allocation path
//!
//! 36. [Genesis Plus GX](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0), commit `2499cd3e3d1d8b7d0130d8b2825adb4cc608b2c0` | `single-source`, independent implementation observation
//!
//! 37. Krikzz, [PRO Extended-SSF specification](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/extended-ssf.md), commit `80708bec1c89813458ec02b6b364363addb8269d`, lines 1–51 | `official`, vendor documentation
//!
//! 38. Krikzz, [X-series Extended-SSF v2](https://krikzz.com/pub/support/mega-everdrive/x3x5x7/dev/extended_ssf-v2.txt), dated 2014-09-22, sections Extensions / Mapper control; inspected 2026-12-09 | `official`, vendor documentation
//!
//! 39. Krikzz, [SSF-FS README](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/ssf-fs/README.md), same commit as K, sections How it works / Operating modes / API / Limitations / Compatibility | `official` for library contract, not silicon measurements
//!
//! 40. Krikzz, `ref: mega-ed-pub@80708bec1c89813458ec02b6b364363addb8269d:ssf-fs/ssf-fs.c:5-13,30-85,153-159,230-237` ([source](https://github.com/krikzz/mega-ed-pub/blob/80708bec1c89813458ec02b6b364363addb8269d/ssf-fs/ssf-fs.c)) | `single-source`, guest library behavior
//!
//! 41. Terraonion, *MEGA SD DEV MANUAL REV.2*, PDF pp. 8–9, [vendor-authored attachment](https://github.com/ekeeke/Genesis-Plus-GX/files/11311641/MegaSD_DEV_Manual.pdf), SHA-1 `232584e40d586cfc4485cd95726a4f42ac3bf947`; same D as megasd-mdplus.md | `official`, vendor documentation
//!
//! 42. Sega *Genesis Technical Bulletin #20*, `315-5779`, source S2 in crates/top-cart/src/board.rs §7 | `official`, existing project hardware baseline (not newly measured here)
//!
//! 43. T-5740 board, boot mirror and bank registers | ref: MAME@43299ee9:src/devices/bus/megadrive/cart/t5740.cpp:47–88, `stm95.cpp`:44–101 | `consensus` with 7 and 44 for the slice offset and the windows
//!
//! 44. T-5740 board, boot mirror and bank registers | ref: Genesis-Plus-GX@6f6d34f4:core/cart_hw/md_cart.c:577–590, 1595–1671 | as 43
//!
//! [U-0017]: archived source
//! [U-0160]: archived source
//! [U-0163]: archived source
//! [U-0164]: archived source
//! [U-0165]: archived source
//! [U-0167]: archived source
//! [U-0168]: archived source
//! [U-0169]: archived source
//! [U-0264]: archived source
//! [U-0534]: archived source
//! [U-0535]: archived source

use top_state::pod_struct;

use crate::{Beat, Board, Mapper, SaveGate};

pub(crate) const WINDOW: u32 = 0x8_0000;
pub(crate) const APERTURE: u32 = 8 * WINDOW;

#[derive(Clone, Copy)]
pub(crate) struct Latches {
    banks: [u8; 8],
    pub control: u8,
    d: u8,
    e: u8,
    f: u8,
    select: u8,
    locked: bool,
    pub flash_bank: bool,
    pub th: bool,
    pub pad_one: [u8; 2],
    pub pad_two: [u8; 2],
}

pod_struct!(Latches { 1 => banks: [u8; 8], 2 => control: u8, 3 => d: u8, 4 => e: u8,
    5 => f: u8, 6 => select: u8, 7 => locked: bool, 8 => flash_bank: bool,
    9 => th: bool, 10 => pad_one: [u8; 2], 11 => pad_two: [u8; 2] });

impl Latches {
    pub(crate) const fn reset() -> Self {
        Self {
            banks: [0, 1, 2, 3, 4, 5, 6, 7],
            control: 0,
            d: 0,
            e: 0x80,
            f: 0,
            select: 0,
            locked: false,
            flash_bank: false,
            th: true,
            pad_one: [0x3f; 2],
            pad_two: [0x3f; 2],
        }
    }

    pub(crate) const fn for_board(mapper: Mapper) -> Self {
        let mut latches = Self::reset();
        if matches!(mapper, Mapper::PierSolar { .. }) {
            latches.control = 1;
            latches.select = 3;
        }
        latches
    }

    pub(crate) fn for_image(mapper: Mapper, bank_count: usize) -> Self {
        let mut latches = Self::for_board(mapper);
        if mapper == Mapper::SsfWide8 {
            for bank in &mut latches.banks {
                if usize::from(*bank) >= bank_count {
                    *bank = 0;
                }
            }
        }
        latches
    }

    /// The latches after a console reset. The game ports' pads stay held.
    pub(crate) fn after_reset(self, mapper: Mapper, bank_count: usize) -> Self {
        Self {
            pad_one: self.pad_one,
            pad_two: self.pad_two,
            select: match mapper {
                Mapper::Codemasters2In1 { .. } => self.select ^ 1,
                _ => Self::for_board(mapper).select,
            },
            ..Self::for_image(mapper, bank_count)
        }
    }

    pub(crate) fn valid_wide(self, bank_count: usize) -> bool {
        self.banks[0] == 0
            && self
                .banks
                .into_iter()
                .all(|bank| usize::from(bank) < bank_count)
    }

    pub(crate) fn valid(self, mapper: Mapper) -> bool {
        let max = match mapper {
            Mapper::Ssf => 63,
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro => 31,
            Mapper::MegaSdSsf2 | Mapper::PierSolar { .. } => 15,
            Mapper::SsfWide8 => u8::MAX,
            _ => 7,
        };
        (mapper != Mapper::SsfWide8 || self.banks[0] == 0)
            && self.banks.into_iter().all(|bank| bank <= max)
            && [self.pad_one, self.pad_two]
                .into_iter()
                .flatten()
                .all(|pad| pad <= 0x3f)
            && match mapper {
                Mapper::Xband => crate::xband_asic::State::valid_raw(self.control, self.select),
                Mapper::RealtecPins => self.d <= 3 && self.f <= 3,
                Mapper::RealtecSpan => self.d <= 31 && self.f <= 7 && self.control <= 3,
                Mapper::Multicart1800 { .. } => self.select <= 15,
                Mapper::Golden250 => self.select <= 7,
                Mapper::Radica64 | Mapper::MulticartRotate => self.select <= 63,
                Mapper::Radica128 => self.select <= 31,
                Mapper::PierSolar { .. } => self.select <= 3,
                Mapper::Codemasters2In1 { .. } => self.select <= 1,
                Mapper::CdBackup(_) => self.control <= 1,
                _ => true,
            }
    }

    pub(crate) const fn xband_asic(self) -> crate::xband_asic::State {
        crate::xband_asic::State::from_raw_lossy(self.control, self.select)
    }

    pub(crate) fn set_xband_asic(&mut self, asic: crate::xband_asic::State) {
        let (control, select) = asic.to_raw();
        self.control = control;
        self.select = select;
    }

    pub(crate) fn select_xband_game(&mut self, beat: Beat) {
        if beat.addr == 0x3b_fe02 && beat.low() {
            let mut asic = self.xband_asic();
            asic.select_game_on_zero(beat.low_byte());
            self.set_xband_asic(asic);
        }
    }

    pub(crate) const fn xband_game_selected(self) -> bool {
        self.xband_asic().is_game_selected()
    }

    pub(crate) const fn megasd_pcm(self) -> bool {
        self.select == 0x81
    }

    pub(crate) fn sf_readback(self) -> u8 {
        self.f & 0xf0
    }

    pub(crate) fn swapped(self, mapper: Mapper) -> bool {
        matches!(mapper, Mapper::EverDrivePro) && self.control & 8 != 0
    }

    pub(crate) fn writable_rom(self, mapper: Mapper) -> bool {
        match mapper {
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro => {
                self.control & 0x20 != 0
            }
            Mapper::MegaSdSsf2 => self.control & 0xa0 == 0xa0,
            Mapper::MegaSdWritable => self.control == 0x57,
            _ => false,
        }
    }

    pub(crate) fn save_gate(self, board: Board, gate: SaveGate) -> (bool, bool) {
        match gate {
            SaveGate::Always => (true, true),
            SaveGate::Standard { protect_wired } => (
                self.control & 1 != 0,
                !protect_wired || self.control & 2 == 0,
            ),
            SaveGate::Mapper => match board.mapper {
                Mapper::Sf001 => (self.control & 0x80 != 0, true),
                Mapper::Sf004 => (self.d & 0x80 != 0, self.e & 0x80 != 0),
                Mapper::Wd1601 => (self.select != 0, true),
                Mapper::EverDrivePro
                | Mapper::EverDriveX
                | Mapper::EverDriveV2
                | Mapper::MegaSdSsf2 => (true, self.writable_rom(board.mapper)),
                _ => (false, false),
            },
        }
    }

    pub(crate) fn banked_save(self, board: Mapper, addr: u32) -> Option<u32> {
        let bank = self.banks[(addr / WINDOW) as usize];
        let offset = addr % WINDOW;
        match board {
            Mapper::EverDrivePro if bank == 31 => Some(offset),
            Mapper::EverDriveX if bank == 31 => offset.checked_sub(WINDOW / 2),
            Mapper::EverDriveV2 if bank == 28 && offset < 0x8000 => Some(offset),
            Mapper::MegaSdSsf2 if addr / WINDOW == 7 && self.select == 0x80 => Some(offset),
            _ => None,
        }
    }

    pub(crate) fn rom_index(self, mapper: Mapper, addr: u32, len: usize) -> Option<u32> {
        let page = addr >> 16;
        let physical = match mapper {
            Mapper::Xband => return (addr < 0x8_0000).then_some(addr),
            Mapper::LockOnUnit { patch } => {
                return crate::lock_on::rom_index(patch, self.control, addr);
            }
            Mapper::Codemasters2In1 { split } => {
                return crate::reset_pair::rom_index(split, self.select != 0, addr);
            }
            Mapper::PierSolar { boot_offset } if self.select != 0 => {
                return boot_offset.checked_add(addr & 0x7fff);
            }
            Mapper::PierSolar { .. } if addr >= 5 * WINDOW => {
                u32::from(self.banks[(addr / WINDOW) as usize]) * WINDOW + addr % WINDOW
            }
            Mapper::Ssf
            | Mapper::SsfWide8
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::MegaSdSsf2 => {
                if mapper == Mapper::MegaSdSsf2 && addr / WINDOW == 7 && self.select == 0x81 {
                    return None;
                }
                u32::from(self.banks[(addr / WINDOW) as usize]) * WINDOW + addr % WINDOW
            }
            Mapper::LockOn {
                top_present,
                top_mask,
            } => {
                return match addr {
                    0..=0x1f_ffff => Some(addr),
                    0x30_0000..=0x3f_ffff if self.control & 1 != 0 => {
                        Some(0x60_0000 | (addr & 0x3_ffff))
                    }
                    _ if top_present => Some(0x20_0000 + (addr & top_mask)),
                    _ => None,
                };
            }
            Mapper::RealtecPins if self.locked => {
                let mask = u32::from(self.d) << 1;
                let page = ((page & 7) & !mask) | (u32::from(self.f) << 1 & mask);
                (page << 16) | (addr & 0xffff)
            }
            Mapper::RealtecPins => 0x7e000 | (addr & 0x1fff),
            Mapper::RealtecSpan => {
                let base = (u32::from(self.control) * 8 + u32::from(self.f)) * 0x2_0000;
                let span = u32::from(self.d) * 0x2_0000;
                if span == 0 || (base + span) as usize > len {
                    return u32::try_from(len.checked_sub(0x2000)? + (addr & 0x1fff) as usize).ok();
                }
                base + addr % span
            }
            Mapper::MulticartBase => (u32::from(self.select) << 16) + addr,
            Mapper::MulticartRotate => {
                (((page + u32::from(self.select)) & 63) << 16) | (addr & 0xffff)
            }
            Mapper::Radica64 => addr | (u32::from(self.select) << 16),
            Mapper::Radica128 if addr < 0x20_0000 => addr | (u32::from(self.select) << 17),
            Mapper::Multicart1800 { .. } => (u32::from(self.select) << 17) + addr,
            Mapper::Golden250 => ((u32::from(self.select) << 18) + addr) & 0x1f_ffff,
            Mapper::Wd1601 if self.select != 0 && addr < 0x20_0000 => addr + 0x20_0000,
            Mapper::Sf001 if self.control & 0x80 != 0 && addr < 0x4_0000 => addr + 0x38_0000,
            Mapper::Sf002 if self.control & 0x80 != 0 && (0x20_0000..0x3c_0000).contains(&addr) => {
                addr - 0x20_0000
            }
            Mapper::Sf004 if addr < 0x20_0000 => {
                let bank = u32::from(self.f >> 4 & 7);
                let ascending = if self.e & 0x40 != 0 { addr >> 18 } else { 0 };
                (((bank + ascending) & 7) << 18) | (addr & 0x3_ffff)
            }
            _ => addr,
        };
        Some(physical)
    }

    pub(crate) fn write(&mut self, board: Mapper, beat: Beat) {
        if beat.time_port() {
            self.write_time(board, beat);
            return;
        }
        let value = beat.handler_byte();
        match board {
            Mapper::RealtecPins | Mapper::RealtecSpan if beat.high() => {
                let value = beat.high_byte();
                if matches!(board, Mapper::RealtecPins) {
                    if !self.locked {
                        match beat.addr {
                            0x40_0000 => self.locked = value & 1 != 0,
                            0x40_2000 => self.d = value & 3,
                            0x40_4000 => self.f = value & 3,
                            _ => {}
                        }
                    }
                } else {
                    match beat.addr {
                        0x40_0000 => self.control = value >> 1 & 3,
                        0x40_2000 => self.d = value & 31,
                        0x40_4000 => self.f = value & 7,
                        _ => {}
                    }
                }
            }
            Mapper::Xband if beat.addr == 0x3b_fe02 && beat.low() => {
                let mut asic = self.xband_asic();
                asic.write_map_control(beat.low_byte());
                self.set_xband_asic(asic);
            }
            Mapper::Golden250 if (0x8_0000..0x9_0000).contains(&beat.addr) => {
                self.select = ((value & 1) << 2) | (value >> 6 & 3);
            }
            Mapper::Sf001 if beat.addr < 0x1_0000 && beat.addr & 0xf00 == 0xe00 && !self.locked => {
                self.control = value;
                self.locked = value & 0x20 != 0;
            }
            Mapper::Sf002 if beat.addr < 0x1_0000 && beat.addr & 0xf00 == 0xe00 => {
                self.control = value;
            }
            Mapper::Sf004 if beat.addr < 0x1_0000 => match beat.addr & 0xf00 {
                0xd00 => self.d = value,
                0xe00 => self.e = value,
                0xf00 if self.e & 0x80 != 0 => self.f = value,
                _ => {}
            },
            _ => {}
        }
    }

    /// Bounded compatibility policy from crates/top-cart/src/mapper.rs §6; single-source.
    /// Kept on the TIME write path so plain ROM reads pay no new size check.
    pub(crate) fn write_wide(&mut self, beat: Beat, bank_count: usize) {
        let port = beat.addr.to_le_bytes()[0];
        if port < 0xf0 || !beat.low() {
            return;
        }
        let window = usize::from((port & 15) >> 1);
        if window == 0 {
            self.control = beat.low_byte() & 3;
        } else if (!beat.word() || beat.high_byte() == 0)
            && usize::from(beat.low_byte()) < bank_count
        {
            self.banks[window] = beat.low_byte();
        }
    }

    fn write_time(&mut self, mapper: Mapper, beat: Beat) {
        let value = beat.low_byte();
        let port = beat.addr.to_le_bytes()[0];
        let window = usize::from((port & 15) >> 1);
        match mapper {
            Mapper::PierSolar { .. } if port == 0 && beat.low() => self.control = value,
            Mapper::PierSolar { .. }
                if matches!(port, 2 | 4 | 6) && beat.low() && self.control & 2 != 0 =>
            {
                self.banks[4 + window] = value & 15;
            }
            Mapper::MulticartBase => self.select = port & 0x3e,
            Mapper::MulticartRotate if port < 0x60 && beat.low() => self.select = (port | 1) & 63,
            Mapper::Wd1601 if port == 2 && beat.word() => self.select = 1,
            Mapper::MegaSdSsf2 if port == 0xf0 && beat.high() => {
                self.control = beat.handler_byte() & 0xa0;
                self.banks[0] = 0;
            }
            Mapper::MegaSdSsf2 if port >= 0xf0 && beat.low() => {
                if window != 0 || self.control & 0x80 != 0 {
                    self.banks[window] = value & 15;
                }
                if window == 7 {
                    self.select = value;
                }
            }
            Mapper::MegaSdWritable if port == 0xfe && beat.low() => self.control = value,
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro
                if port >= 0xf0 && beat.low() =>
            {
                if beat.word() {
                    if window != 0 || beat.data & 0x8000 != 0 {
                        self.banks[window] = value & 31;
                        if window == 0 {
                            self.control = beat.high_byte() & 0x78;
                        }
                    }
                } else if mapper == Mapper::EverDrivePro {
                    self.banks[window] = value & 31;
                }
            }
            Mapper::Linear | Mapper::LockOn { .. } | Mapper::LockOnUnit { .. } | Mapper::Ssf
                if port == 0xf0 && beat.low() =>
            {
                self.control = value & 3;
            }
            Mapper::Ssf if port > 0xf0 && beat.low() => self.banks[window] = value & 63,
            _ => {}
        }
    }

    pub(crate) fn read_effect(&mut self, board: Mapper, beat: Beat) {
        if !beat.word() && pier_read_select(board, beat.addr) {
            self.select = self.select.saturating_sub(1);
        }
        if !beat.time_port() {
            return;
        }
        match board {
            Mapper::Radica64 => self.select = ((beat.addr >> 1) & 63).to_le_bytes()[0],
            Mapper::Radica128 => self.select = ((beat.addr >> 2) & 31).to_le_bytes()[0],
            Mapper::Multicart1800 { .. } if beat.word() => {
                let a = beat.addr.to_le_bytes()[0];
                self.select = ((a & 2) << 2) | (a & 4) | ((a & 16) >> 3) | ((a & 32) >> 5);
            }
            _ => {}
        }
    }
}

pub(crate) fn pier_read_select(board: Mapper, addr: u32) -> bool {
    matches!(board, Mapper::PierSolar { .. }) && (0x1_0000..0x2_0000).contains(&addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pier_solar_control_latch_resets_to_one() {
        let reset = Latches::for_board(Mapper::PierSolar { boot_offset: 0 });
        assert_eq!(reset.control, 1);
    }
}
