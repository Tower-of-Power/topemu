// SPDX-License-Identifier: MPL-2.0
//! Master System and Game Gear system bus — export SMS2 (315-5237 I/O, 315-5246 VDP), twin-ASIC GG (315-5378A system control, 315-5377 VDP), SMS1, Japanese SMS, Mark III, PAL and Brazilian regional variants.
//!
//! # Used in
//!
//! Two first profiles: export NTSC SMS2 (two-button pad, Pause, mono PSG, FM absent; first fetch PC $0000 with memory control $AB) and native export NTSC Game Gear (local pad and Start, disconnected EXT, stereo headphones and mono speaker; memory control $A8). Both use the ordered direct-boot preset below and the cartridge rules in `crates/top-cart/src/sms/mod.rs`. The system routes port strobes and pin transitions. The VDP companion in `crates/top-vdp/src/sms/mod.rs` owns register effects, counters, raster and IRQ. The YM2413 companion in `crates/top-ym2413/src/lib.rs` owns FM synthesis and chip timing. This module defines bus and audio routing; confidence labels describe evidence for hardware, and demo policy specifies an emulator decision that two implementations must reproduce.
//!
//! # Physical units
//!
//! | Physical unit or connector | Implementation | Needs the kernel? |
//! | --- | --- | --- |
//! | Master System I/II (NTSC/PAL), Japanese SMS, Mark III boards | `top_sms::board`, `SmsMachine`, `bus`, `top_sms::{io, audio}` | Assembly and scheduled bus only |
//! | Game Gear board | `top_sms::board`, `SmsMachine`, `bus`, `top_sms::{io::GgIo, audio}` | Assembly and scheduled bus only |
//! | SG-1000, SG-1000 II and SC-3000 boards | `top_sms::board`, `SmsMachine`, `bus`, `top_sms::{io::ScIo, audio}`, `top_vdp::ti` | Assembly and scheduled bus only |
//! | Onboard SMS/GG boot ROM | `top_sms::bios::SmsBios` | No |
//! | Cartridge and cartridge slot, Sega Card and card slot | `top_cart::sms`; native slot decode in `bus` | Media no; scheduled slot decode yes |
//! | Card Catcher and Dahjee RAM adaptors | `top_cart::sms` models linear card media and Dahjee A/B RAM geometry | No |
//! | Controller ports, captive SG/GG controls and two-button pad | `top_sms::io`; pad pins in `top_io` | No |
//! | Light Phaser, Paddle Control and Sports Pad | `top_sms::io::{PeripheralState, Device}` | No |
//! | SegaScope 3-D glasses and card-slot adaptor / built-in shutter jack | `top_sms::io::ShutterEye`, latch dispatch in `bus` | Eye type no; scheduled latch dispatch yes |
//! | SC-3000 keyboard, 8255A, cassette and printer pins | `top_sms::io::{ScIo, ScContact}` models the keyboard and unconnected pins | No |
//! | SG keyboard expansion, external Rapid Fire and Terebi Oekaki tablet | Documented in `bus`, `top_sms::io` and `top_cart::sms` respectively | No implemented units |
//! | Enhanced PSG (optional software model) | `top_sms::enhanced_psg` | No |
//! | Built-in Japanese SMS FM and Mark III expansion connector | `top_sms::audio`, `top_audio::sms`, `bus`; external FM Sound Unit documented only | Audio/FM device no; scheduled decode yes |
//! | Game Gear EXT ports and Gear-to-Gear cable | `top_sms::{io::GgIo, link}`, `bus::LinkPort` | Cable and endpoint no; scheduled dispatch yes |
//! | Two Game Gears connected by Gear-to-Gear | `pair::GgPair` plus pair file wiring in `file` | Yes |
//! | Power Base Converter and its slot | `crate::md::pbc` uses the SMS memory strobe and Pause helpers | MD assembly yes; SMS helpers no |
//!
//! # Overview
//!
//! Detail by submodule: CPU windows, memory-control bits and the per-model port decode in `crates/top-core/src/sms/bus.rs`; pad/control pins, GG $00–$06 and EXT/serial ports and the peripheral interface in `crates/top-sms/src/io.rs`; BIOS catalogue and user-BIOS paging in `crates/top-sms/src/bios.rs`; PSG/FM sound integration in `crates/top-sms/src/audio.rs`; linked GG cable/UART revision 1 in `crates/top-sms/src/link.rs`; cartridge identification, the Sega header and mapper boards in `crates/top-cart/src/sms/mod.rs`, `crates/top-cart/src/sms/header.rs` and `crates/top-cart/src/sms/mapper.rs`. The SG-1000/SC-3000 profiles are documented in the SG/SC section at the end of this header. Numbered citations refer to the references at the end of this header.
//!
//! # Register / port map
//!
//! ```text
//! Address | What responds | Evidence
//! $0000–$3FFF | Media slot 0. The Sega mapper fixes its first 1 KiB at ROM offset zero. Codemasters and 4-Pak can switch that part too. Nemesis has a different fixed start (§2.3). | \[5], “ROM mapping” and board sections (single-source)
//! $4000–$7FFF, $8000–$BFFF | Media slots 1 and 2. A cartridge can select ROM or provide RAM or a serial interface in its own window (§2.3). | \[1] §2, \[5] (consensus for slot boundaries)
//! $C000–$DFFF, $E000–$FFFF | The same 8 KiB of enabled console WRAM appears twice. Only writes at $FFFC–$FFFF also strobe the selected Sega mapper. Writes at the $DFFC–$DFFF aliases reach enabled RAM only. Reads and writes with multiple devices selected follow §2.3. | \[1] §2, \[5] “Registers” (consensus for mirror and strobe addresses)
//! $0000–$03FF on a GG with BIOS | BIOS when enabled, otherwise cartridge. $0400–$BFFF stays on cartridge in both cases. | \[1] §4, lines 294–300 (single-source)
//! ```
//!
//! Memory control ($3E, write): a zero enables each implemented function. Bits 7–2 denote expansion, cartridge, card, internal WRAM, BIOS and controller I/O respectively. Bits 1 and 0 have no reported effect in `MacDonald`'s tests. The cold latch is unresolved in [U-0441] (single-source for revision-specific observations). Effective bits by model are in `crates/top-core/src/sms/bus.rs`.
//!
//! Shared port quadrants (low eight address bits): $40–$7F writes PSG, even reads live V and odd reads latched H; $80–$BF even reads/writes VDP data, odd reads status and writes control. Per-model decode is in `crates/top-core/src/sms/bus.rs`.
//!
//! # Behaviour and quirks
//!
//! ## Clocks, region and console controls
//!
//! Profile | Timing reference | Z80 / pixel clocks | Lines per ordinary frame
//! NTSC SMS2, SMS1, Japanese SMS, PBC | Demo scheduler 53,693,175 Hz | Divide by 15 / 10 = 3,579,545 / 5,369,317.5 Hz | 262
//! Twin-ASIC GG | Same demo scheduler. MAME uses 32,215,905 Hz divided by 9 / 6 for the same rates | Sega specifies 3.579545 MHz CPU | 262, native 160 × 144 LCD
//! PAL SMS | 53,203,424 Hz nominal timebase. MAME uses 53,203,425 Hz and suggests rounding in its core accounts for the adjustment | Divide by 15 / 10 | 313
//! Brazilian PAL-M (Tec Toy Master System and Master System II) | 10,726,834 Hz nominal, MAME uses 10,726,833 for timing | Divide by 3 / 2 | 262
//! PAL-N (Tec Toy Master System II and Master System III Compact configurations) | 10,746,168 Hz | Divide by 3 / 2 | 313
//!
//! These are scheduler ratios or named configuration values. Actual crystals vary. With the NTSC demo timebase, VDP input is /5, a PSG generator visit /240 and the optional FM sample rate /1080. Each ordinary line spans 342 dots or 228 Z80 clocks. \[12], `crates/top-vdp/src/sms/mod.rs` “Raster, counters and interrupts” (single-source for nominal SMS timing), \[3] pp. 9, 33 (official for GG), `ref: mame@14a711c:src/mame/sega/sms.cpp:252-265,748-761,821-836,963-984,1272-1277` (single-source for board configurations).
//!
//! **Region and TV detection.** Use TH output readback for SMS nationality (§1.3). Native GG supplies region and TV bits in $00. To identify TV timing, count physical lines between successive frame boundaries, or use the discontinuity for the *current* height. In 192-line mode the NTSC V sequence is $00–$DA then $D5–$FF. A single sample greater than $DA is therefore inconclusive. The `companion V-counter table` (`crates/top-vdp/src/sms/mod.rs`) covers PAL, extended modes and the unresolved NTSC 240 case. \[2] §11 (hw-measured on switched SMS2), \[3] pp. 33–34 (official for GG).
//!
//! **Pause.** Sega describes one NMI per press. The `Z80 NMI contract` (`crates/top-z80/src/engine.rs` §7.2) specifies acceptance at an eligible instruction boundary, saving the return PC, clearing IFF1 and vectoring to $0066. **SMS2 demo policy:** latch a pending NMI at the scheduler tick of a released-to-pressed input transition. Process timestamped input in recorded order *before* CPU interrupt acceptance at that tick. A release re-arms without cancelling an already pending NMI. A held press cannot retrigger. A press and release wholly between `VBlanks` still requests service. This follows the button-level description. MAME instead samples Pause at `VBlank` end and also samples GG Start there in SMS mode. Use its `VBlank` sample provisionally for GG SMS mode. Native GG Start is always a polled $00 bit 7 and never causes an NMI. \[4] “NMI”, \[3] “System control port” (official for button functions), `ref: mame@14a711c:src/devices/video/315_5124.cpp:538-564`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:148-178`, [U-0455] (unknown for physical sampling).
//!
//! **Reset.** The export SMS1 Reset button is a polled active-low $DD bit 4. SMS2, Mark III, Japanese SMS, GG and PBC lack that SMS button. GG $DD bit 4 is a fixed high read bit. For MD host Reset after cartridge entry, see the `PBC warm-reset policy` (`crates/top-core/src/md/pbc.rs`). The physical reset domains remain unresolved. \[13], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-495`, [U-0448] (single-source for button wiring).
//! **Region and TV detection.** Use TH output readback for SMS nationality (§1.3). Native GG supplies region and TV bits in $00. To identify TV timing, count physical lines between successive frame boundaries, or use the discontinuity for the *current* height. In 192-line mode the NTSC V sequence is $00–$DA then $D5–$FF. A single sample greater than $DA is therefore inconclusive. The `companion V-counter table` (`crates/top-vdp/src/sms/mod.rs`) covers PAL, extended modes and the unresolved NTSC 240 case. \[2] §11 (hw-measured on switched SMS2), \[3] pp. 33–34 (official for GG).
//!
//! **Pause.** Sega describes one NMI per press. The `Z80 NMI contract` (`crates/top-z80/src/engine.rs` §7.2) specifies acceptance at an eligible instruction boundary, saving the return PC, clearing IFF1 and vectoring to $0066. **SMS2 demo policy:** latch a pending NMI at the scheduler tick of a released-to-pressed input transition. Process timestamped input in recorded order *before* CPU interrupt acceptance at that tick. A release re-arms without cancelling an already pending NMI. A held press cannot retrigger. A press and release wholly between `VBlanks` still requests service. This follows the button-level description. MAME instead samples Pause at `VBlank` end and also samples GG Start there in SMS mode. Use its `VBlank` sample provisionally for GG SMS mode. Native GG Start is always a polled $00 bit 7 and never causes an NMI. \[4] “NMI”, \[3] “System control port” (official for button functions), `ref: mame@14a711c:src/devices/video/315_5124.cpp:538-564`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:148-178`, [U-0455] (unknown for physical sampling).
//!
//! **Reset.** The export SMS1 Reset button is a polled active-low $DD bit 4. SMS2, Mark III, Japanese SMS, GG and PBC lack that SMS button. GG $DD bit 4 is a fixed high read bit. For MD host Reset after cartridge entry, see the `PBC warm-reset policy` (`crates/top-core/src/md/pbc.rs`). The physical reset domains remain unresolved. \[13], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-495`, [U-0448] (single-source for button wiring).
//! **Pause.** Sega describes one NMI per press. The `Z80 NMI contract` (`crates/top-z80/src/engine.rs` §7.2) specifies acceptance at an eligible instruction boundary, saving the return PC, clearing IFF1 and vectoring to $0066. **SMS2 demo policy:** latch a pending NMI at the scheduler tick of a released-to-pressed input transition. Process timestamped input in recorded order *before* CPU interrupt acceptance at that tick. A release re-arms without cancelling an already pending NMI. A held press cannot retrigger. A press and release wholly between `VBlanks` still requests service. This follows the button-level description. MAME instead samples Pause at `VBlank` end and also samples GG Start there in SMS mode. Use its `VBlank` sample provisionally for GG SMS mode. Native GG Start is always a polled $00 bit 7 and never causes an NMI. \[4] “NMI”, \[3] “System control port” (official for button functions), `ref: mame@14a711c:src/devices/video/315_5124.cpp:538-564`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:148-178`, [U-0455] (unknown for physical sampling).
//!
//! **Reset.** The export SMS1 Reset button is a polled active-low $DD bit 4. SMS2, Mark III, Japanese SMS, GG and PBC lack that SMS button. GG $DD bit 4 is a fixed high read bit. For MD host Reset after cartridge entry, see the `PBC warm-reset policy` (`crates/top-core/src/md/pbc.rs`). The physical reset domains remain unresolved. \[13], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-495`, [U-0448] (single-source for button wiring).
//! **Reset.** The export SMS1 Reset button is a polled active-low $DD bit 4. SMS2, Mark III, Japanese SMS, GG and PBC lack that SMS button. GG $DD bit 4 is a fixed high read bit. For MD host Reset after cartridge entry, see the `PBC warm-reset policy` (`crates/top-core/src/md/pbc.rs`). The physical reset domains remain unresolved. \[13], `ref: mame@14a711c:src/mame/sega/sms_m.cpp:458-495`, [U-0448] (single-source for button wiring).
//! #### 3.2 Direct boot through the first fetch
//!
//! **Demo policy for both NTSC profiles.** With no supplied BIOS, perform the following once at cold start, before any emulated instruction, I/O strobe, input sampling or raster advance. Cartridge selection and any supplied battery save are inputs to this preset.
//!
//! 1. Select the board (§2.1). On Sega set control to $00, page latches to 0/1/2 and active and pending shifts to zero. Set the latches internally: no CPU writes to $FFFC–$FFFF occur. Linear needs no mapper state.
//! 2. Fill all 8 KiB of internal WRAM with $F0. Set $3E to **$AB on SMS2**, **$A8 on GG**. Then store **$AB at WRAM $C000** on both. Its $E000 alias reads $AB. The memory backing $DFFC–$DFFF and $FFFC–$FFFF still reads $F0. The shadow gives software a cartridge/WRAM/I/O-enabled value to restore after probing. \[1] §4 reports $AB at SMS2 cartridge entry and $A8 on a Majesco GG. The latter is a precedent on a different board. The $F0 fill extends GPGX's choice on Japanese machines to both demos so cold RAM tests are reproducible. `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:342-347`, [U-0441], [U-0447].
//! 3. Set AF to $FFFF, SP to $DFF0. Set PC, BC, DE, HL, IX, IY, all four alternate pairs (including AF′), I, R and WZ to zero. Clear both IFFs, IM, HALT, EI delay, Q, P and pending interrupt state. Choose the zero-fill variant of the `shared Z80 power-on contract` (`crates/top-z80/src/state.rs` §1.2), with the explicit SP override. Sega recommends $DFF0 to GG software, GPGX installs it on direct boot, and MAME's proposed ASIC mechanism is conjectural. A normal CPU reset preserves general registers and SP. Cold silicon and actual BIOS hand-offs are separate observations. \[3], “Hardware precautions”, `ref: Genesis-Plus-GX@2499cd3:core/genesis.c:378-385`, `ref: mame@14a711c:src/mame/sega/sms_m.cpp:974-985`, [U-0447].
//! 4. Apply **SMS2 software-start** or **GG power-switch** from `VDP power-on` (`crates/top-vdp/src/sms/mod.rs`). For SMS2 use Sega's software-start values for R0–RA (SMS manual p. 18). For GG clear R0–R9 including the indeterminate registers and seed RA with $01. The GG manual p. 24 says “1” without giving a byte-wide reset pattern (official wording). $01 is the explicit demo seed. For both, clear VRAM, CRAM, address, access code, read buffer, pending colour byte, H latch and status. Expect the first command byte. Set the running line counter from RA, clear pending IRQs and start at raster line zero, dot zero in the companion's line numbering. All unspecified transient latches and clock phases start clear. The choice of initial raster phase and cold-memory fill remains a project convention. `VDP cold-state ledger` (`docs/unknowns/U-0403-sms-vdp-cold-power.md`).
//! 5. Begin with all controls released, Pause armed and $3F at $FF (all inputs). Set PSG tone periods, counters, outputs, noise control, divider phase and latched register to zero, noise shift register to $8000 and all four attenuations to 15. GG routes all channels to both headphone sides ($06 = $FF). Seed GG parallel output latch $7F, direction/control $FF, TX data $00, RX data $FF and serial control/status $00. Disconnected PC inputs are high, unused parallel bit 7 reads zero. On profiles with FM installed, initialize audio control to $00. Both demos have FM absent and use the read rules in §6.2. [U-0444], [U-0449], [U-0458].
//! 6. Release the Z80 for its first opcode fetch at cartridge $0000. The values above describe the instant **before** that fetch increments R or advances any component.
//! ### 8. Test expectations
//!
//! **Project-policy checks** can use generated inputs. They require no commercial media.
//!
//! | Exercise | Expected result |
//! |---|---|
//! | Direct boot both profiles | Before first fetch check both CPU register sets, mapper pages, WRAM $C000/$E000 and the four unmodified WRAM aliases against §3.2. |
//! | Load a raw 16 KiB image with 512 additional bytes | Linear. The tail remains readable beginning at $4000, the first absent byte reads $FF. Apparent bank-write instructions elsewhere do not change selection. |
//! | Disable cart, write $FFFF, then enable cart on SMS2 | Enabled WRAM records the write, slot 2 keeps its page. Repeat with cart enabled and WRAM disabled: the mapper now changes while WRAM keeps the previous value. |
//! | Select upper SRAM while WRAM is enabled | Seed distinct bytes in each first. The read returns WRAM, the next store updates both. A control write disabling upper SRAM still stores into the previously selected RAMs. |
//! | Toggle TH low/high via $3F with no peripheral | Capture H at the rising transition. Later $7F reads stay fixed while $7E advances. A held-low external TR does not override configured high TR output readback on SMS2. |
//! | Press/release Pause entirely between `VBlanks` | SMS2 receives one NMI. Native GG Start only changes $00 bit 7. |
//! | Disable stereo routes and probe $F2 | Native GG reads $FF at $06 after writing zero, headphones are muted and mono speaker mix is unaffected. On SMS2, press Up with I/O enabled: $F2 bit 0 goes low, then reads high with I/O disabled. |
//!
//! External diagnostics provide **single-source** expectations unless an exact version, board and result have a published run. ZEXALL-SMS exercises CPU results, including the 16-bit arithmetic groups in the [pinned subtests](https://github.com/maxim-zhao/zexall-sms/blob/8bfcd2ca594fa95c8dd7be33da64043b706e5480/source/zexall.sms.asm#L620-L670). `FluBBa`'s [VDP mirror tests](https://github.com/FluBBaOfWard/SmsVdpTest/blob/490c00b38c83012dee5a7a582097f080c210a3e7/README.md#L115-L122) distinguish the data, control and counter ports. sverx's [system information screen](https://github.com/sverx/SMSTestSuite/blob/985bc04fef6f3dc3c3450fbc84242676f241d316/main.c#L1543-L1574) reports machine capabilities and is an interactive diagnostic. [SMSmemtest](https://github.com/sverx/SMSmemtest), the [GG PSG tool](https://www.smspower.org/Homebrew/SN76489TestRom-GG) and [YM2413 tool](https://www.smspower.org/Homebrew/YM2413TestRom-SMS) support manual memory and audio comparisons.
//!
//! # Known unknowns
//!
//! - [U-0290] — Discrete SN76489 vs SN76489A: noise output stage and input divider
//! - [U-0403] — Cold VDP state before startup software
//! - [U-0440] — Unclaimed port reads and $3F readback
//! - [U-0441] — Memory-control reset and slot arbitration
//! - [U-0442] — Power Base Converter slot selection and cartridge entry
//! - [U-0443] — Game Gear status, stereo reads and control mirrors
//! - [U-0444] — Game Gear EXT timing and NMI
//! - [U-0445] — Japanese SMS C-Sync counter timing
//! - [U-0446] — Janggun reversal and multicart bus contracts
//! - [U-0447] — Cold WRAM and BIOS-less CPU state
//! - [U-0448] — Warm reset domains and cartridge state
//! - [U-0449] — FM presence, $F2 readback and mute routing
//! - [U-0450] — TH capture and Light Phaser propagation
//! - [U-0451] — Sega Paddle Control clock and export polling
//! - [U-0452] — US and Japanese Sports Pad timing
//! - [U-0453] — 3D shutter and Rapid Fire timing
//! - [U-0454] — TH and TR output readback
//! - [U-0455] — Pause NMI sampling
//! - [U-0456] — Sega paging-chip reset, shift and RAM contention
//! - [U-0457] — Codemasters decode and SRAM enable
//! - [U-0458] — SMS and Game Gear PSG power-on state
//! - [U-0459] — Game Gear serial EEPROM enable and readback
//!
//! # References
//!
//! 1. CM: <https://www.smspower.org/uploads/Development/smstech-20021112.txt>
//! 2. CM VDP: <https://www.smspower.org/uploads/Development/msvdp-20021112.txt>
//! 3. GG: <https://www.smspower.org/Development/GGOfficialDocs>
//! 4. SMS: <https://www.smspower.org/Development/SMSOfficialDocs>
//! 5. Mappers: <https://www.smspower.org/Development/Mappers>
//! 6. Paging chips: <https://www.smspower.org/Development/SMSPagingChips>
//! 7. Port 3E: <https://www.smspower.org/Development/Port3E>
//! 8. Peripheral ports: <https://www.smspower.org/Development/PeripheralPorts>
//! 9. ROM header: <https://www.smspower.org/Development/ROMHeader>
//! 10. BIOS catalogue: <https://www.smspower.org/Development/BIOSes>
//! 11. PBC investigation: <https://www.smspower.org/forums/14084-PowerBaseConverterInfo>
//! 12. Clock rates: <https://www.smspower.org/Development/ClockRate>
//! 13. Reset button: <https://www.smspower.org/Development/ResetButton>
//! 14. GG port map: <https://www.smspower.org/Development/IOPortMapGG>
//! 15. link cable: <https://www.smspower.org/Development/GearToGearCable>
//! 16. Audio control: <https://www.smspower.org/Development/AudioControlPort>
//! 17. FM detection: <https://www.smspower.org/Development/FMChipDetection>
//! 18. Paddle: <https://www.smspower.org/Development/Paddle>
//! 19. 3D glasses: <https://www.smspower.org/Development/3DGlasses>
//!
//!
//! [U-0290]: archived source
//! [U-0403]: archived source
//! [U-0440]: archived source
//! [U-0441]: archived source
//! [U-0442]: archived source
//! [U-0443]: archived source
//! [U-0444]: archived source
//! [U-0445]: archived source
//! [U-0446]: archived source
//! [U-0447]: archived source
//! [U-0448]: archived source
//! [U-0449]: archived source
//! [U-0450]: archived source
//! [U-0451]: archived source
//! [U-0452]: archived source
//! [U-0453]: archived source
//! [U-0454]: archived source
//! [U-0455]: archived source
//! [U-0456]: archived source
//! [U-0457]: archived source
//! [U-0458]: archived source
//! [U-0459]: archived source
//!
//! SG-1000, SG-1000 II and SC-3000 (S-SG-SYS). I/O decode detail is in `crates/top-core/src/sms/bus.rs`, pads/PPI/keyboard/tape in `crates/top-sms/src/io.rs`, program media and headerless resolution in `crates/top-cart/src/sms/mod.rs`, discrete sound in `crates/top-sms/src/audio.rs`, and the discrete TI VDP in `crates/top-vdp/src/ti.rs`. Citations refer to the numbered references at the end of this section.
//!
//! ## Boards, clocks and address space
//!
//! Board | CPU, video and sound clocks | Memory visible to the Z80 | Evidence
//! NTSC SG-1000 and early SG-1000 II | 10.738635 MHz at the discrete VDP, pixel clock ÷2, CPU and SN76489AN at ÷3 (3.579545 MHz). Original P1 joystick is captive, II has detachable pads. | Cartridge selects $0000–BFFF. 1 KiB work RAM at $C000–C3FF repeats every $400 to $FFFF. 16 KiB VRAM uses the VDP ports. | \[6], \[3] lines 225–241, 487–501, \[14] §3.6 (`single-source` for board model, `official` for VDP divider).
//! Later SG-1000 II | Board 171-5168 uses a TMS9118. Board 171-5185 carries the Yamaha 315-5066 combining sound and video. 171-5141 is the discrete TMS9918 board. | Select the board revision explicitly when comparing output or timing. | \[6] photographs (`hw-measured` for part identification), [U-0520] for behavioural equivalence.
//! SC-3000 / H | NTSC as above. PAL has a 10.738635 MHz TMS9929-family VDP and a **separate 3.58 MHz ceramic oscillator** for the CPU. The PSG follows the CPU clock. Track the PAL clocks independently. | $0000–BFFF cartridge. 2 KiB at $C000–C7FF repeats every $800 through $FFFF unless the cartridge disables it. 16 KiB VRAM. | \[1] §§1, 2-8, 4-1–4-5, figs. 3-1/2 (`official`), \[2] §§2–3 for mirrors and RAM-disable strap (`hw-measured` on SC-3000H). \[3] lines 589–600 (`single-source` for shared PAL CPU/PSG oscillator).
//! PAL SG-1000 | Grandstand New Zealand units reportedly use a 9929. The SC oscillator pair above is verified for the computer. | Use the SG work-RAM geometry. | \[7] (`single-source`), [U-0520] for Grandstand clock sourcing and II regional coverage.
//!
//! On CPU reset start at PC $0000, interrupt enables clear and IM 0. The installed SG/SC program cartridge supplies the reset fetch. SC BASIC is itself a cartridge. No firmware overlay is required for a game or for BASIC. Pause on the SG consoles and the SC key labelled RESET request Z80 NMI ($0066 on the falling edge). Holding the contact low cannot repeatedly trigger NMI without release. The VDP drives maskable INT separately. \[16] “RESET”, “Nonmaskable Interrupt”, \[1] §§2-8, 4-3, \[8], \[2] §5, \[3] lines 322–346, 415–417, 487–501 (`official` for CPU, SC map and VDP wiring, `single-source` for SG contact wiring).
//! During a maskable interrupt acknowledge (/M1 and /IORQ active), the SG/SC profile supplies $FF. In IM 0 the Z80 executes this byte as RST $38 and vectors to $0038. The opcode semantics are documented in \[16] “Interrupt Mode 0” and “RST” (`official`). The bus byte is a project choice pending a board capture ([U-0528], `unknown`).
//! Cold WRAM/VRAM bytes and PSG latch, tone phase and volume lack a board-wide measured preset. On one SC-3000H a cold start produced a tone and a short power cycle retained audible programming. Initialize undefined state reproducibly as project policy, record the preset, and leave all device state intact on Pause/NMI except the CPU's normal NMI response. VDP reset is specified in `S-SG-VDP` (`crates/top-vdp/src/ti.rs`). \[2] §4 (`hw-measured` for audible observation), [U-0524] (`unknown` for register contents).
//! Test expectations below and in `S-SG-VDP` (`crates/top-vdp/src/ti.rs`) are `single-source` unless the exact result has a named-hardware log. The SG-1000 II work-RAM run is the sole such acceptance item. Resolver assertions exercise project policy.
//!
//! | Acceptance stimulus | Observable and authority |
//! |---|---|
//! | Public [Soggy-1000 RAM tester](https://github.com/barbeque/sg1000/tree/master/software/ramtest) | Detect the first repeated work-RAM address starting at $C000. A published [SG-1000 II run](https://www.leadedsolder.com/2022/09/13/sg1000-ii-did-not-need-repair.html) shows $C400 and identifies the fitted 315-5066. `hw-measured` for that console. |
//! | Public [SN76489 TestRom, SG build](https://www.smspower.org/Homebrew/SN76489TestRom-SG) | Select notes/noise on NTSC and PAL. Compare period, noise repetition and attenuation on captures from identified discrete boards. Published program is a `single-source` stimulus. No exact SG sample log found in that listing. |
//! | Synthetic RAM and I/O probe | Write distinct sentinels at $C000, $C400, $C800 and paired expansion addresses. Check alias group for each board. On SC, write $92 to $DF, select row 6 and hold Shift: B3 low. Switch to 7, press P2 left: B0 low. NMI handler runs once per press. Expected results are `single-source` pending a run log. |
//! | Resolver fixture | Feed identical 32 KiB synthetic bytes as .sg, .sc and anonymous. Expect distinct profiles or retry as specified. On both defaults verify $8000 ignores writes and reads $FF. Check $C000 aliases $C400 on SG and $C800 on SC. Select each SC BASIC override in turn. Probe $8000 and $8800 for the stated RAM extents and write distinct bytes at $C000/$C800 to distinguish III B from III A. Exercise the partial-page and 5 MiB cases above. Project policy. |
//!
//! ## References (SG/SC system)
//!
//! 1. Service: <https://manuals.plus/m/4b9d3d135ea75460aa97ebe3b9a98b7b377636a762f8f276589c4dc070de717d.pdf>
//! 2. SC notes: <https://github.com/franckverrot/EmulationResources/blob/master/consoles/sms-gg/Sega%20SC-3000%20hardware%20notes.txt>
//! 3. SG driver: <https://github.com/mamedev/mame/blob/14a711c3e117/src/mame/sega/sg1000.cpp>
//! 4. Cart driver: <https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sega8/rom.cpp>
//! 5. keyboard model: <https://github.com/mamedev/mame/blob/14a711c3e117/src/devices/bus/sg1000_exp/sk1100.cpp>
//! 6. Board survey: <https://consolemods.org/wiki/SG-1000:SG-1000_Model_Differences>
//! 7. Video survey: <https://consolemods.org/wiki/SG-1000:Video_Output_Notes>
//! 8. Pause wiring: <https://www.leadedsolder.com/2022/05/20/sg1000-clone-v1.html>
//! 9. pad schematic: <https://nicole.express/2023/neo-geo-eat-your-heart-out.html>
//! 10. Sega accessories: <https://www.sega.jp/history/hard/sg1000/devices.html>
//! 11. Dahjee board: <https://www.msx.org/wiki/DahJee/Jumbo_8kB_RAM_Adapter>
//! 12. 40K boards: <https://www.smspower.org/forums/18196-SG100040KMapping>
//! 13. Board identification: <https://www.smspower.org/forums/18914-LorettaNoShouzou>
//! 14. TI: <https://peacockmedia.software/tms/TMS9918datasheet.pdf>
//! 15. TI PSG: <https://map.grauw.nl/resources/sound/texas_instruments_sn76489an.pdf>
//! 16. Zilog: <https://www.zilog.com/docs/z80/um0080.pdf>
//! 17. Intel 8255A: <https://bitsavers.trailing-edge.com/components/intel>/_`dataBooks/1979_Intel_Peripheral_Design_Handbook.pdf#page=60`
//!
//! [U-0520]: archived source
//! [U-0524]: archived source
//! [U-0528]: archived source

#[cfg(test)]
mod audio_tests;
pub(crate) mod bus;
#[cfg(test)]
mod debugger_tests;
use top_sms::enhanced_psg;
mod file;
pub use file::{GgPairFileTools, SmsFileTools};
pub use top_sms::bios::SmsBios;
pub(crate) use top_sms::io;
pub use top_vdp::sms::Revision as SmsVdpRevision;
mod pair;
pub use pair::{
    GgPair, GgPairBoard, GgPairMachine, GgPairManifest, GgPairSeatIdentity, GgPairSessionIdentity,
    GgSeat,
};
pub use top_sms::link::{
    GG_LINK_DELAY_MD_TICKS, GG_LINK_MODEL_REVISION, GgLinkOptions, GgRxErrorClear,
};
#[cfg(test)]
mod sg_tests;
#[cfg(test)]
mod tests;

use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};

use sha2::{Digest, Sha256};
use top_bus::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_bus::{Filter, Receiving, RecordPhase, Transaction};
use top_bus::{Master, Observer};
use top_cart::sms::{self as cart, BatterySave, Cartridge, Latches, PayloadIdentity};
use top_state::{
    Get, MachineIdentity, MemBlock, MemClass, MemId, PageImportError, Pod, Put, Slot, StateError,
    Stateful, Synced, pod_struct,
};
use top_time::{DomainId, DomainTimebase, Epoch, Time};
use top_vdp::sms::{self as video, Vdp, VideoSample, VideoSignal};
use top_vdp::ti::{self, TiPart, TiVdp};
use top_vdp::{HackId, VideoHacks};
use top_z80::{Registers, Z80, Z80State};

use crate::{
    Composition, Exec, Execution, Resource, ResourceTable, Rewind, RunOutcome, SubmitError, System,
    TableKind,
};

use crate::exec::{
    DebugHistory, Hit, IssuedAccess, MAX_MASTERS, MasterActivity, Pass, RunMark, flatten,
    match_announced, site_order, take_ties,
};

use self::bus::{SmsBus, Target};
use top_audio::sms::Fm;
use top_sms::audio::{Audio, AudioScalars};
use top_sms::board::CPU;
#[cfg(test)]
use top_sms::board::Z;
pub use top_sms::board::{DOT_PERIOD, FIELD_TICKS, LINE_TICKS, PsgBoot, SmsBoard, VideoBoot};
use top_sms::enhanced_psg::EnhancedPsg;
pub use top_sms::io::{
    Device as SmsDevice, ScContact, ShutterEye, SmsInput, SmsPort, SmsPortInput,
};
use top_sms::io::{HostChange, HostChangeState, InputKind, Io, ScIo, SgInputKind};

const HOST_CAPACITY: u16 = 64;
const HOST_SLOTS: usize = HOST_CAPACITY as usize;
pub use top_vdp::sms::vertical_blank;
pub use top_vdp::sms::{DOT_TICKS, DOTS_PER_LINE, LINES_PER_FIELD, SOURCE_WIDTH, VideoAperture};

pub use top_sms::TICK_RATE;

const WRAM_ID: MemId = MemId {
    path: [0; 4],
    key: 1,
};

#[derive(Clone, Copy)]
struct BlockPaths {
    board: [u8; 4],
    vdp: [u8; 4],
}

#[derive(Clone, Copy)]
struct BoardDeadline {
    at: u64,
    video_due: bool,
}

const STANDALONE_PATHS: BlockPaths = BlockPaths {
    board: WRAM_ID.path,
    vdp: *b"SVDP",
};

const BEHAVIOUR_EPOCH: u32 = 15;
const ENHANCED_PSG_EPOCH: u32 = BEHAVIOUR_EPOCH + 1;
const SG_BEHAVIOUR_EPOCH: u32 = 17;
// Preserve the historical Enhanced PSG and SG/SC epoch assignments.
const _: () = assert!(BEHAVIOUR_EPOCH == 15 && ENHANCED_PSG_EPOCH < SG_BEHAVIOUR_EPOCH);
const SG_COLD_PRESET: &[u8] = b"SG/SC discrete cold v1";
/// Evidence for the SC board bus's strict-mode stop.
pub const SC_BUS_READ_EVIDENCE: &str = "SC-3000 I/O read requires HACK-0017 (U-0521)";

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"SMS/GG VDP / SESSION1")
    });

const TIMEBASE: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

pub struct Sms;

/// Retained native VDP output workspace. Samples are borrowed by the sink
/// during the run, then the allocation is reused at the next cut.
pub struct SmsOutput {
    samples: Vec<VideoSample>,
    pcm: Vec<[i16; 2]>,
    first: Option<(u16, u16, u64)>,
}

impl Default for SmsOutput {
    /// Reserve capture for one native field.
    fn default() -> Self {
        Self::for_board(SmsBoard::Sms2ExportNtsc)
    }
}

impl SmsOutput {
    #[must_use]
    pub fn for_board(board: SmsBoard) -> Self {
        Self {
            samples: Vec::with_capacity(
                usize::from(board.lines_per_field())
                    * usize::from(if board.is_discrete_ti() {
                        ti::PICTURE_DOTS
                    } else {
                        SOURCE_WIDTH
                    }),
            ),
            // One ordinary field at 48 kHz occupies fewer than 1,000 frames.
            pcm: Vec::with_capacity(1_000),
            first: None,
        }
    }

    /// Physical raster row, source column and tick of the first sample.
    #[must_use]
    pub const fn first(&self) -> Option<(u16, u16, u64)> {
        self.first
    }
    fn start_capture(&mut self, board: &mut SmsMachine) {
        board.video_output = Some(core::mem::take(&mut self.samples));
        board.audio.output = Some(core::mem::take(&mut self.pcm));
    }

    fn finish_video(
        &mut self,
        video: &mut impl FrameSink,
        (start, end, origin): (u64, u64, u64),
        period: u32,
    ) {
        let first = self
            .samples
            .partition_point(|sample| origin + sample.tick < start);
        let last = self
            .samples
            .partition_point(|sample| origin + sample.tick < end);
        let captured = &self.samples[first..last];
        self.first = captured
            .first()
            .map(|sample| (sample.line, sample.x, origin + sample.tick));
        let mut codes = [PixelCode(0); ti::PICTURE_DOTS as usize];
        for line in captured.chunk_by(|a, b| a.line == b.line && a.x + 1 == b.x) {
            for (dst, sample) in codes.iter_mut().zip(line) {
                *dst = pixel_code(sample.signal);
            }
            video.span(
                Span {
                    raster: line[0].line,
                    start: origin + line[0].tick,
                    period: u64::from(period),
                },
                &codes[..line.len()],
            );
        }
        self.samples.clear();
    }
}

fn publish_sms_pcm(pcm: &mut Vec<[i16; 2]>, audio: &mut impl AudioSink, first: u64, end: u64) {
    // Restore clears discarded provisional output before retained replay.
    let elapsed = end.saturating_sub(first);
    let count = usize::try_from(elapsed)
        .unwrap_or(usize::MAX)
        .min(pcm.len());
    if count != 0 {
        audio.push(PcmBatch {
            first,
            rate: top_audio::RATE,
            frames: &pcm[..count],
        });
    }
    pcm.clear();
}

/// Preserve each VDP's native source code on the family video interface.
#[must_use]
pub fn pixel_code(signal: VideoSignal) -> PixelCode {
    use top_vdp::ti::TiOutput;
    let ti = |output, index| {
        let part = match output {
            TiOutput::Composite => PixelCode::TI_COMPOSITE,
            TiOutput::Component => PixelCode::TI_COMPONENT,
        };
        part | u32::from(index)
    };
    // Preserve border and sync observations in the family source flags.
    PixelCode(match signal {
        VideoSignal::Active(colour) => u32::from(colour),
        VideoSignal::Border(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveRgb444(colour) => u32::from(colour),
        VideoSignal::BorderRgb444(colour) => (1 << 19) | u32::from(colour),
        VideoSignal::ActiveTi(output, index) => ti(output, index),
        VideoSignal::BorderTi(output, index) => (1 << 19) | ti(output, index),
        VideoSignal::Blank => 1 << 18,
        VideoSignal::Sync => (1 << 18) | (1 << 20),
    })
}

#[allow(clippy::large_enum_variant)] // Keep each chip inline with its existing RAM ownership.
enum BoardVideo {
    Sega(Vdp),
    Ti(TiVdp),
}

impl BoardVideo {
    fn sega(&self) -> Option<&Vdp> {
        match self {
            Self::Sega(vdp) => Some(vdp),
            Self::Ti(_) => None,
        }
    }

    fn sega_mut(&mut self) -> &mut Vdp {
        match self {
            Self::Sega(vdp) => vdp,
            Self::Ti(_) => unreachable!("a Sega-only operation reached the TI VDP"),
        }
    }
}

type BoardConfig = (SmsBoard, cart::Board, bool, Option<ti::Config>);

pub struct SmsMachine {
    cpu: Z80,
    cartridge: Cartridge,
    bios: Option<SmsBios>,
    config: BoardConfig,
    wram: MemBlock,
    bus: BusState,
    vdp: BoardVideo,
    sc: Option<ScIo>,
    audio: Audio,
    video_output: Option<Vec<VideoSample>>,
}

#[derive(Clone, Copy)]
struct BaseScalars {
    cpu: Z80State,
    bus: BusState,
    mapper: Latches,
    vdp: video::Scalars,
    audio: AudioScalars,
    fm: Option<Fm>,
}

pod_struct!(BaseScalars {
    1 => cpu: Z80State, 2 => bus: BusState, 3 => mapper: Latches, 4 => vdp: video::Scalars,
    5 => audio: AudioScalars, 6 => fm: Option<Fm>,
});

#[derive(Clone, Copy)]
pub struct SmsScalars {
    base: BaseScalars,
    enhanced: Option<EnhancedPsg>,
    ti: Option<ti::Scalars>,
    sc: Option<ScIo>,
}

#[derive(Clone, Copy)]
struct SgScalars {
    cpu: Z80State,
    bus: SgBusState,
    mapper: Latches,
    audio: AudioScalars,
    ti: ti::Scalars,
    sc: Option<ScIo>,
}

pod_struct!(SgScalars {
    1 => cpu: Z80State, 2 => bus: SgBusState, 3 => mapper: Latches,
    4 => audio: AudioScalars, 5 => ti: ti::Scalars, 6 => sc: Option<ScIo>,
});

const SG_STATE_TAG: [u8; 4] = *b"SGSC";

impl SmsScalars {
    fn sg(&self) -> Option<SgScalars> {
        Some(SgScalars {
            cpu: self.base.cpu,
            bus: self.base.bus.into(),
            mapper: self.base.mapper,
            audio: self.base.audio,
            ti: self.ti?,
            sc: self.sc,
        })
    }

    fn set_sg(&mut self, s: &SgScalars) {
        self.base.cpu = s.cpu;
        self.base.bus = s.bus.into();
        self.base.mapper = s.mapper;
        self.base.audio = s.audio;
        self.ti = Some(s.ti);
        self.sc = s.sc;
    }
}

// The always-present scalar block keeps its original wire format. The
// enhancement is a separate, configuration-selected block in both formats.
impl Pod for SmsScalars {
    const WIRE_LEN: usize = BaseScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.base.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.base.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        BaseScalars::describe(w);
    }
}

#[derive(Clone, Copy)]
struct BusScalars<I, H> {
    io: I,
    irq: Receiving<0>,
    transaction: Transaction,
    host: [Option<H>; HOST_SLOTS],
    reset_at: u64,
}

pod_struct!([I: top_state::Pod, H: top_state::Pod + Default] BusScalars<I, H> {
    1 => io: I, 3 => irq: Receiving<0>, 4 => transaction: Transaction,
    5 => host: [Option<H>; HOST_SLOTS], 6 => reset_at: u64,
});

type BusState = BusScalars<Io, HostChange>;
type SgBusState = BusScalars<Io, HostChangeState<SgInputKind>>;

impl<I, H> BusScalars<I, H> {
    fn map_host<T>(self, f: impl Fn(H) -> T) -> BusScalars<I, T> {
        BusScalars {
            io: self.io,
            irq: self.irq,
            transaction: self.transaction,
            host: self.host.map(|change| change.map(&f)),
            reset_at: self.reset_at,
        }
    }
}

impl From<BusState> for SgBusState {
    fn from(state: BusState) -> Self {
        state.map_host(|c| HostChangeState {
            at: c.at,
            value: c.value,
            kind: SgInputKind(c.kind),
        })
    }
}

impl From<SgBusState> for BusState {
    fn from(state: SgBusState) -> Self {
        state.map_host(|c| HostChangeState {
            at: c.at,
            value: c.value,
            kind: c.kind.0,
        })
    }
}

impl Stateful for SmsMachine {
    type Scalars = SmsScalars;
    type Config = BoardConfig;
    const CHUNK: [u8; 4] = *b"SMS ";
    const VERSION: u16 = 13;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut SmsScalars) {
        self.cpu.save_scalars(&mut out.base.cpu);
        out.base.bus = self.bus;
        out.base.mapper = self.cartridge.latches();
        match &self.vdp {
            BoardVideo::Sega(vdp) => out.base.vdp = vdp.scalars(),
            BoardVideo::Ti(vdp) => out.ti = Some(vdp.scalars()),
        }
        out.sc = self.sc;
        out.base.audio = self.audio.scalars();
        out.base.fm = self.audio.fm;
        out.enhanced = self.audio.enhanced.as_deref().copied();
    }

    fn load_scalars(&mut self, src: &SmsScalars) {
        self.cpu.load_scalars(&src.base.cpu);
        self.bus = src.base.bus;
        self.cartridge.load_latches(src.base.mapper);
        match &mut self.vdp {
            BoardVideo::Sega(vdp) => vdp.load_scalars(&src.base.vdp),
            BoardVideo::Ti(vdp) => vdp.load_scalars(&src.ti.expect("validated TI state")),
        }
        self.sc = src.sc;
        self.audio.load_scalars(&src.base.audio);
        self.audio.fm = src.base.fm;
        if let (Some(target), Some(saved)) = (&mut self.audio.enhanced, &src.enhanced) {
            **target = *saved;
        }
        if let Some(output) = &mut self.video_output {
            output.clear();
        }
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        if self.config.3.is_some() {
            w.put(&SG_STATE_TAG);
            1u16.put(w);
            SgScalars::describe(w);
            return;
        }
        Self::describe_instances(w);
        if self.config.2 {
            w.put(&enhanced_psg::TAG);
            enhanced_psg::VERSION.put(w);
            EnhancedPsg::describe(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        if self.config.3.is_some() {
            SgScalars::WIRE_LEN
        } else {
            Self::Scalars::WIRE_LEN + usize::from(self.config.2) * EnhancedPsg::WIRE_LEN
        }
    }

    fn put_positional<W: Put>(&self, scalars: &SmsScalars, w: &mut W) {
        if let Some(sg) = scalars.sg() {
            sg.put(w);
            return;
        }
        scalars.put(w);
        if let Some(effects) = &scalars.enhanced {
            effects.put(w);
        }
    }

    fn get_positional<R: Get>(
        &self,
        scalars: &mut SmsScalars,
        r: &mut R,
    ) -> Result<(), StateError> {
        if let Some(mut sg) = scalars.sg() {
            sg.get(r)?;
            scalars.set_sg(&sg);
            return Ok(());
        }
        scalars.get(r)?;
        scalars.enhanced = self.config.2.then_some(EnhancedPsg::RESET);
        if let Some(effects) = &mut scalars.enhanced {
            effects.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &SmsScalars, mut f: F) {
        s.instances(STANDALONE_PATHS.board, &mut f);
    }

    fn validate(
        s: &SmsScalars,
        (board, cart, enhanced, ti): &Self::Config,
    ) -> Result<(), StateError> {
        if s.enhanced.is_some() != *enhanced
            || s.enhanced.as_ref().is_some_and(|effects| {
                !effects.valid()
                    || !s
                        .base
                        .audio
                        .valid_evaluation(effects.due, *board, s.base.bus.reset_at)
            })
        {
            return Err(StateError::InvalidScalar);
        }
        let irq = match (s.ti, ti) {
            (Some(video), Some(config)) => {
                TiVdp::validate(&video, config)?;
                if s.sc.is_some() != board.is_sc()
                    || s.sc
                        .is_some_and(|io| !io.valid(config.hacks.used(HackId::ScBusRead)))
                {
                    return Err(StateError::InvalidScalar);
                }
                video.irq_asserted()
            }
            (None, None) if s.sc.is_none() => {
                Vdp::validate(&s.base.vdp, &board.vdp_config())?;
                s.base.vdp.irq_asserted()
            }
            _ => return Err(StateError::InvalidScalar),
        };
        let s = &s.base;
        Z80::validate(&s.cpu, &board.cpu_config())?;
        Z80::validate_transaction(&s.cpu, &s.bus.transaction, 0)?;
        s.audio.validate(*board, s.bus.reset_at, *enhanced)?;
        let record = &s.bus.transaction;
        if s.fm.is_some() != board.has_fm()
            || s.fm
                .as_ref()
                .is_some_and(|fm| !fm.valid(s.audio.at(), s.bus.reset_at))
            || !record.is_valid()
            || !s.mapper.valid_for(*cart)
            || !s.bus.io.valid(*board)
            || s.bus.irq.changed_at.domain != DomainId::Md
            || !s.bus.irq.direct_valid(&board.irq_receiver(), 1)
            || (s.bus.irq.level != 0) != irq
            || !(record.phase() == RecordPhase::Idle
                || record.phase() == RecordPhase::Granted && Target::valid(*board, record))
        {
            return Err(StateError::InvalidScalar);
        }
        let mut previous = Some(0);
        for change in s.bus.host {
            if let Some(change) = change {
                if !change.valid(*board) || previous.is_none_or(|at| change.at < at) {
                    return Err(StateError::InvalidScalar);
                }
            }
            previous = change.map(|change| change.at);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if !self.wram.is_empty() {
            f(&self.wram);
        }
        if let Some(sram) = self.cartridge.sram() {
            f(sram);
        }
        match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.blocks(f),
            BoardVideo::Ti(vdp) => vdp.blocks(f),
        }
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if !self.wram.is_empty() {
            f(&mut self.wram);
        }
        if let Some(sram) = self.cartridge.sram_mut() {
            f(sram);
        }
        match &mut self.vdp {
            BoardVideo::Sega(vdp) => vdp.blocks_mut(f),
            BoardVideo::Ti(vdp) => vdp.blocks_mut(f),
        }
    }
}

impl Composition for Sms {
    type Machine = SmsMachine;

    fn reference_bounds(m: &SmsMachine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && from.edge <= target.edge
            && m.config.0.valid_cut(target.edge))
        .then_some((from.edge, target.edge))
    }

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(m: &SmsMachine) -> SmsScalars {
        SmsScalars {
            base: BaseScalars {
                cpu: *m.cpu.state(),
                bus: m.bus,
                mapper: m.cartridge.latches(),
                vdp: m
                    .vdp
                    .sega()
                    .map_or_else(video::Scalars::default, Vdp::scalars),
                audio: m.audio.scalars(),
                fm: m.audio.fm,
            },
            enhanced: m.audio.enhanced.as_deref().copied(),
            ti: if let BoardVideo::Ti(vdp) = &m.vdp {
                Some(vdp.scalars())
            } else {
                None
            },
            sc: m.sc,
        }
    }

    fn device_can_stop(machine: &SmsMachine) -> bool {
        machine.config.3.is_some()
    }

    fn run_interval<X: Exec>(
        m: &mut SmsMachine,
        exec: &mut Execution<'_, X>,
        from: u64,
        _: Time,
    ) -> Result<(), (Time, crate::RunFault)> {
        m.advance(exec, from)
            .map_err(|(at, why)| (at, crate::RunFault::UnknownHardware(why)))
    }

    fn run<X: Exec>(m: &mut SmsMachine, exec: &mut Execution<'_, X>, from: u64) {
        m.advance(exec, from)
            .expect("use the fallible SMS-family interval for strict execution");
    }
}

impl SmsScalars {
    fn instances(&self, path: [u8; 4], f: &mut impl FnMut([u8; 4], [u8; 4], u64)) {
        if let Some(sg) = self.sg() {
            f(
                path,
                SG_STATE_TAG,
                top_state::scalar_hash(path, SG_STATE_TAG, &sg),
            );
            return;
        }
        let tag = SmsMachine::CHUNK;
        f(path, tag, top_state::scalar_hash(path, tag, &self.base));
        if let Some(effects) = &self.enhanced {
            let tag = enhanced_psg::TAG;
            f(path, tag, top_state::scalar_hash(path, tag, effects));
        }
    }
}

impl BusState {
    fn input_slots_remaining(&self) -> usize {
        self.host.iter().filter(|event| event.is_none()).count()
    }

    fn submit(
        &mut self,
        board: SmsBoard,
        at: Time,
        cut: Time,
        change: HostChange,
    ) -> Result<(), SubmitError> {
        if at.domain != DomainId::Md || !change.valid(board) {
            return Err(SubmitError::Invalid);
        }
        if at.edge < cut.edge {
            return Err(SubmitError::Past);
        }
        if matches!(change.kind, InputKind::WarmReset) && at != cut {
            return Err(SubmitError::Invalid);
        }
        let free = self
            .host
            .iter()
            .position(Option::is_none)
            .ok_or(SubmitError::Full)?;
        let pos = self.host[..free]
            .partition_point(|entry| entry.is_some_and(|entry| entry.at <= at.edge));
        self.host[pos..=free].rotate_right(1);
        self.host[pos] = Some(change);
        Ok(())
    }

    fn power_on(board: SmsBoard, at: u64) -> Self {
        Self {
            io: Io::power_on(board),
            irq: Receiving::new(0, Time::md(at), Filter::Direct),
            transaction: Transaction::default(),
            host: [None; HOST_SLOTS],
            reset_at: at,
        }
    }
}

impl SmsMachine {
    fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
    ) -> Result<(), (Time, &'static str)> {
        loop {
            let next = self.next_deadline();
            if next.at >= exec.target {
                break;
            }
            debug_assert!(next.at >= from);
            self.step::<_, CPU>(next, exec, None)?;
        }
        self.finish_cut(from, exec.target);
        Ok(())
    }

    fn power_on(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        paths: BlockPaths,
    ) -> Result<Self, StateError> {
        Self::power_on_with_hacks(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            paths,
            board.default_hacks(),
        )
    }

    #[allow(clippy::too_many_arguments)] // The board constructor validates all boot attachments together.
    fn power_on_with_hacks(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        paths: BlockPaths,
        hacks: VideoHacks,
    ) -> Result<Self, StateError> {
        let discrete = board.is_discrete_ti();
        if discrete && (bios.is_some() || enhanced_psg)
            || bios.as_ref().is_some_and(|bios| bios.board() != board)
        {
            return Err(StateError::Identity);
        }
        let identity = PayloadIdentity {
            bytes: u64::try_from(payload.len()).map_err(|_| StateError::Layout)?,
            sha256: Sha256::digest(&payload).into(),
        };
        let system = board.cartridge_system();
        let wiring = if discrete {
            cart::select_sg_board(
                identity,
                None,
                wiring.map(cart::BoardRequest::Supported),
                cart::sg_board_exceptions(system),
            )
            .map_err(|_| StateError::Identity)?
            .board
        } else {
            wiring.unwrap_or_else(|| cart::Board::for_payload(identity.bytes))
        };
        let ti = discrete.then(|| ti::Config {
            hacks: VideoHacks::TI_DEFAULT
                .with(
                    HackId::TiVdpAccessPhase,
                    hacks.used(HackId::TiVdpAccessPhase),
                )
                .with(
                    HackId::ScBusRead,
                    board.is_sc() && hacks.used(HackId::ScBusRead),
                ),
            ..board.ti_config()
        });
        let cartridge = Cartridge::new(
            payload,
            identity,
            system,
            wiring,
            save,
            MemId {
                path: paths.board,
                key: 2,
            },
        )
        .map_err(|error| match error {
            cart::CartError::SaveKey | cart::CartError::Wiring => StateError::Identity,
            cart::CartError::PayloadLength | cart::CartError::SaveLength => StateError::Layout,
        })?;
        let mut machine = Self {
            cpu: Z80::new(board.cpu_config(), Registers::power_on(), 0),
            cartridge,
            bios,
            config: (board, wiring, enhanced_psg, ti),
            wram: MemBlock::new(
                MemId {
                    path: paths.board,
                    ..WRAM_ID
                },
                MemClass::Volatile,
                board.wram_bytes(wiring),
            ),
            bus: BusState::power_on(board, 0),
            vdp: match ti {
                Some(config) => BoardVideo::Ti(TiVdp::new(config)),
                None => BoardVideo::Sega(Vdp::with_block_path(board.vdp_config(), paths.vdp)),
            },
            sc: board.is_sc().then_some(ScIo::COLD),
            audio: Audio::power_on(board, enhanced_psg),
            video_output: None,
        };
        machine.apply_boot_preset(0);
        Ok(machine)
    }

    #[inline]
    fn next_deadline(&self) -> BoardDeadline {
        let video = self.video_deadline();
        let at = self
            .cpu
            .now()
            .min(self.bus.host[0].map_or(u64::MAX, |change| change.at))
            .min(self.bus.transaction.pending_effect().unwrap_or(u64::MAX))
            .min(video);
        BoardDeadline {
            at,
            video_due: at == video,
        }
    }

    fn video_deadline(&self) -> u64 {
        self.bus.reset_at.saturating_add(match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.next_deadline(),
            BoardVideo::Ti(vdp) => vdp.next_event(),
        })
    }

    #[inline]
    fn step<X: Exec, const MASTER: u8>(
        &mut self,
        next: BoardDeadline,
        exec: &mut Execution<'_, X>,
        link: Option<bus::LinkPort<'_>>,
    ) -> Result<(), (Time, &'static str)> {
        let BoardDeadline { at, mut video_due } = next;
        if self.bus.host[0].is_some_and(|change| change.at == at) {
            debug_assert!(
                link.is_none(),
                "pair pre-applies host input and shared reset"
            );
            self.apply_host::<_, MASTER>(at, exec);
            // A host reset can replace the deadline chosen before input.
            video_due = self.video_deadline() == at;
        }
        let due_effect = self.bus.transaction.pending_effect() == Some(at);
        if due_effect
            && self
                .config
                .3
                .is_some_and(|config| !config.hacks.used(HackId::ScBusRead))
            && self.config.0.is_sc()
            && bus::sc_read_requires_hack(self.bus.transaction.req())
        {
            return Err((Time::md(at), SC_BUS_READ_EVIDENCE));
        }
        if due_effect && self.bus.transaction.req().kind.is_write() {
            self.apply_sound_write(at);
        }
        // Resolve the target against the video update, then drive the
        // settled level once. Line::sample at this tick sees the old INT.
        let mut bus = SmsBus::<_, MASTER>::new(
            (self.config.0, self.bios.as_ref()),
            &mut self.cartridge,
            &mut self.wram,
            &mut self.bus,
            &mut self.vdp,
            exec,
            at,
        );
        bus.link = link;
        bus.sc = self.sc.as_mut();
        if video_due {
            bus.advance_video(self.video_output.as_mut())?;
        }
        if due_effect {
            bus.apply_effect()?;
        }
        bus.settle_irq();
        if self.cpu.now() == at {
            bus.run_cpu(&mut self.cpu);
        }
        Ok(())
    }

    fn finish_cut(&mut self, from: u64, target: u64) {
        // A cut leaves events at its tick due, including input and PCM edges.
        if from < target {
            self.audio.advance_through(
                target - 1,
                self.bus.io.psg_routes(self.config.0),
                self.bus.io.fm_enabled(),
                self.bus.reset_at,
            );
        }
    }

    fn apply_boot_preset(&mut self, at: u64) {
        let board = self.config.0;
        let routes = self.bus.io.psg_routes(board);
        let fm_on = self.bus.io.fm_enabled();
        if (board.has_fm() || self.config.2 || board.is_discrete_ti()) && at > self.bus.reset_at {
            self.audio
                .advance_through(at - 1, routes, fm_on, self.bus.reset_at);
        }
        self.audio.reset(board, routes, fm_on, at);
        self.cartridge.reset();
        let firmware = self.bios.is_some();
        let cold = firmware || board.is_discrete_ti();
        if !self.wram.is_empty() {
            assert!(
                self.wram
                    .fill(0, self.wram.len(), if cold { 0 } else { 0xf0 })
            );
            if !cold {
                assert!(self.wram.set(0, 0xab));
            }
        }
        self.cpu = Z80::new(
            board.cpu_config(),
            Registers {
                sp: if cold { 0xffff } else { 0xdff0 },
                ..Registers::power_on()
            },
            at,
        );
        let pending = self.bus.host;
        self.bus = BusState::power_on(board, at);
        self.bus.host = pending;
        if let BoardVideo::Ti(vdp) = &mut self.vdp {
            vdp.cold_reset();
            self.sc = board.is_sc().then_some(ScIo::COLD);
        } else if firmware {
            self.bus.io.memory_control = if board.is_gg() { 0xa0 } else { 0xe0 };
            self.vdp.sega_mut().firmware_reset();
        } else {
            self.vdp.sega_mut().warm_reset();
        }
    }

    fn apply_sound_write(&mut self, at: u64) {
        let record = &self.bus.transaction;
        let psg = record.target() == Target::Psg as u16
            || self.config.0.is_sc() && bus::sc_psg_write(record.req());
        let stereo =
            record.target() == Target::Handheld as u16 && record.req().addr.to_le_bytes()[0] == 6;
        let fm_write = record.target() == Target::FmData as u16;
        let fm_route = record.target() == Target::FmControl as u16;
        if psg || stereo || fm_write || fm_route {
            self.audio.advance_through(
                at,
                self.bus.io.psg_routes(self.config.0),
                self.bus.io.fm_enabled(),
                self.bus.reset_at,
            );
        }
        if psg {
            self.audio.psg.write(record.req().data.to_le_bytes()[0]);
        }
        if fm_write {
            self.audio.fm.as_mut().expect("FM board").write(
                record.req().addr.to_le_bytes()[0],
                record.req().data.to_le_bytes()[0],
            );
        }
        // SmsBus commits the stereo and FM routing latches after integration.
    }

    fn apply_host<X: Exec, const MASTER: u8>(&mut self, at: u64, exec: &mut Execution<'_, X>) {
        use top_bus::{Apply, Class, CycleStatus, Event, SourceId};
        let mut order = 0;
        while let Some(change) = self.bus.host[0].filter(|change| change.at == at) {
            self.bus.host.rotate_left(1);
            self.bus.host[HOST_SLOTS - 1] = None;
            match change.kind {
                InputKind::WarmReset => self.apply_boot_preset(at),
                InputKind::DebugColourSms
                | InputKind::DebugColourGg
                | InputKind::DebugColourGgUpper => {
                    let value = u16::try_from(change.value).expect("validated colour input");
                    let (index, word) = match change.kind {
                        InputKind::DebugColourSms => (value >> 6, value & 0x3f),
                        InputKind::DebugColourGg => (value >> 12, value & 0xfff),
                        _ => (16 + (value >> 12), value & 0xfff),
                    };
                    self.vdp
                        .sega_mut()
                        .debug_set_colour(index.to_le_bytes()[0], word);
                }
                InputKind::ScContact => self
                    .sc
                    .as_mut()
                    .expect("SC input")
                    .set_contact(change.value.to_le_bytes()[0]),
                _ => self.bus.io.input(self.config.0, change),
            }
            if X::OBSERVED {
                let port = change.kind as u8;
                let mut payload = [0; 16];
                payload[..4].copy_from_slice(&change.value.to_le_bytes());
                exec.event(
                    MASTER,
                    &Event::HostInput {
                        port,
                        payload,
                        at,
                        order,
                    },
                );
                exec.apply(
                    bus::resource::<MASTER>(bus::HOST_RESOURCE),
                    &Apply {
                        source: SourceId::Host,
                        class: Class::Change,
                        at: Time::md(at),
                        order,
                        addr: u32::from(port),
                        written: change.value,
                        sampled: 0,
                        status: CycleStatus::Ok,
                    },
                );
            }
            order += 1;
        }
    }
}

/// Configuration to record in movie headers and exchange in netplay handshakes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SmsSessionIdentity {
    /// Revision of X-SMS-DEGA, absent when off.
    pub enhanced_psg: Option<u16>,
    pub discrete: Option<SgSessionIdentity>,
    pub fingerprint: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
}

/// Explicit identity of a directly constructed SG/SC machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SgSessionIdentity {
    pub board: SmsBoard,
    pub payload: PayloadIdentity,
    pub wiring: cart::Board,
    pub silicon: TiPart,
    pub tick_rate: u64,
    pub vdp_input_ticks: NonZeroU32,
    pub cpu_psg_input_ticks: NonZeroU32,
    pub cold_preset: &'static [u8],
    pub hacks: VideoHacks,
}

impl SmsSessionIdentity {
    /// Check recorded or peer configuration before execution.
    ///
    /// # Errors
    /// Names the first incompatible part of the configuration.
    pub fn check(self, other: Self) -> Result<(), &'static str> {
        if self.enhanced_psg != other.enhanced_psg
            || self
                .enhanced_psg
                .is_some_and(|revision| revision != enhanced_psg::REVISION)
        {
            Err("Enhanced PSG")
        } else if self.behaviour_epoch != other.behaviour_epoch {
            Err("behaviour epoch")
        } else if self.schema != other.schema {
            Err("Positional schema")
        } else if self.fingerprint != other.fingerprint || self.discrete != other.discrete {
            Err("machine configuration")
        } else {
            Ok(())
        }
    }
}

fn z80_continuation_digest() -> u64 {
    top_z80::ENTRIES.iter().fold(0, |seed, entry| {
        top_state::xxh64(
            top_state::xxh64(seed, &entry.id.to_le_bytes()),
            &entry.continuation.to_le_bytes(),
        )
    })
}

impl System<Sms> {
    /// Direct boot a raw cartridge using the demo's default board.
    ///
    /// # Errors
    /// Returns an error if the cartridge or machine layout cannot be built.
    pub fn sms_direct_boot(
        board: SmsBoard,
        payload: Box<[u8]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_cartridge(board, payload, None, None, instance)
    }

    /// Direct boot an extracted cartridge with optional explicit wiring and
    /// matching physical battery SRAM.
    ///
    /// # Errors
    /// Returns an error if the save or machine layout does not match.
    ///
    pub fn sms_boot_cartridge(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_with_firmware(board, payload, wiring, save, None, instance)
    }

    /// Boot with the selected board's optional firmware.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_with_firmware(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Self::sms_boot_configured(board, payload, wiring, save, bios, false, instance)
    }

    /// Boot with the selected board, firmware and Enhanced PSG setting.
    ///
    /// # Errors
    /// Rejects incompatible firmware, battery SRAM or machine layout.
    pub fn sms_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        bios: Option<SmsBios>,
        enhanced_psg: bool,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        let machine = SmsMachine::power_on(
            board,
            payload,
            wiring,
            save,
            bios,
            enhanced_psg,
            STANDALONE_PATHS,
        )?;
        Self::sync_board(machine, instance)
    }

    /// Construct a discrete SG/SC profile with explicitly selected hypotheses.
    /// The ordinary direct-boot entry point selects the registered defaults.
    ///
    /// # Errors
    /// Rejects Sega VDP boards and incompatible cartridge wiring or battery saves.
    pub fn sg_boot_configured(
        board: SmsBoard,
        payload: Box<[u8]>,
        wiring: Option<cart::Board>,
        save: Option<BatterySave<'_>>,
        hacks: VideoHacks,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        if !board.is_discrete_ti() {
            return Err(StateError::Identity);
        }
        let machine = SmsMachine::power_on_with_hacks(
            board,
            payload,
            wiring,
            save,
            None,
            false,
            STANDALONE_PATHS,
            hacks,
        )?;
        Self::sync_board(machine, instance)
    }

    fn sync_board(machine: SmsMachine, instance: NonZeroU64) -> Result<Self, StateError> {
        let board = machine.config.0;
        let enhanced_psg = machine.config.2;
        let identity = machine.cartridge.identity();
        let wiring = machine.config.1;
        let mut digest = Sha256::new();
        if let Some(ti) = machine.config.3 {
            digest.update(SG_COLD_PRESET);
            digest.update([board as u8, board.psg_config().variant as u8, ti.part as u8]);
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(ti.input_ticks.get().to_le_bytes());
            digest.update(board.cpu_config().period.get().to_le_bytes());
            digest.update(ti.hacks.bits().to_le_bytes());
        } else {
            digest.update(b"SMS/GG VDP / SESSION1");
            digest.update([
                board as u8,
                board.psg_config().variant as u8,
                board.vdp_revision() as u8,
            ]);
        }
        if board.is_pal() {
            digest.update(board.ticks_per_second().to_le_bytes());
            digest.update(board.field_ticks().to_le_bytes());
        }
        if board.has_fm() {
            digest.update(b"YM2413 FM Sound Unit v1");
        }
        digest.update(wiring.identity_bytes());
        digest.update(identity.bytes.to_le_bytes());
        digest.update(identity.sha256);
        if let Some(bios) = &machine.bios {
            digest.update(bios.sha256());
        }
        if enhanced_psg {
            digest.update(enhanced_psg::IDENTITY);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);

        Synced::new(
            machine,
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: if board.is_discrete_ti() {
                    SG_BEHAVIOUR_EPOCH
                } else if enhanced_psg {
                    ENHANCED_PSG_EPOCH
                } else {
                    BEHAVIOUR_EPOCH
                },
                tables: TABLE.fingerprint(),
                continuations: &[z80_continuation_digest()],
                host_event_capacity: HOST_CAPACITY,
            },
        )
        .map(Self::new)
    }

    /// Effective cold-boot enhancement identity and ordinary compatibility fields.
    #[must_use]
    pub const fn sms_session_identity(&self) -> SmsSessionIdentity {
        let machine = &self.machine.sys;
        SmsSessionIdentity {
            discrete: if let Some(ti) = machine.config.3 {
                Some(SgSessionIdentity {
                    board: machine.config.0,
                    payload: machine.cartridge.identity(),
                    wiring: machine.config.1,
                    silicon: ti.part,
                    tick_rate: machine.config.0.ticks_per_second(),
                    vdp_input_ticks: ti.input_ticks,
                    cpu_psg_input_ticks: machine.config.0.cpu_config().period,
                    cold_preset: SG_COLD_PRESET,
                    hacks: ti.hacks,
                })
            } else {
                None
            },
            enhanced_psg: if self.machine.sys.config.2 {
                Some(enhanced_psg::REVISION)
            } else {
                None
            },
            fingerprint: self.machine.identity_fingerprint(),
            behaviour_epoch: self.machine.behaviour_epoch(),
            schema: self.machine.schema_digest(),
        }
    }

    /// SHA-256 of the firmware selected at load, if booting with firmware.
    #[must_use]
    pub fn sms_bios_hash(&self) -> Option<[u8; 32]> {
        self.machine.sys.bios.as_ref().map(SmsBios::sha256)
    }

    /// Raster origin for the next run. A reset already accepted at the
    /// current cut starts a new field there.
    #[must_use]
    pub fn sms_field_origin(&self) -> u64 {
        let bus = &self.machine.sys.bus;
        let at = self.cut().edge;
        if bus
            .host
            .iter()
            .flatten()
            .take_while(|change| change.at == at)
            .any(|change| matches!(change.kind, InputKind::WarmReset))
        {
            at
        } else {
            bus.reset_at
        }
    }

    #[must_use]
    pub const fn sms_board(&self) -> SmsBoard {
        self.machine.sys.config.0
    }

    /// Native Game Gear LCD region in source pixels for presentation.
    #[must_use]
    pub fn sms_lcd_aperture(&self) -> Option<video::VideoAperture> {
        self.machine.sys.vdp.sega().and_then(Vdp::lcd_aperture)
    }

    #[must_use]
    pub const fn sms_cpu(&self) -> &Z80State {
        self.machine.sys.cpu.state()
    }

    #[must_use]
    pub fn sms_wram(&self) -> &[u8] {
        self.machine.sys.wram.bytes()
    }

    /// Import one physical work RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or an invalid page or page length.
    pub fn sms_import_wram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        self.machine
            .import_page(self.machine.sys.wram.id(), page, bytes)
    }

    /// Install the session's enabled cheat patches on the cartridge
    /// ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        self.machine.sys.cartridge.set_cheats(patches.clone());
        top_cheats::Support::FULL
    }

    /// Apply one field of cheat RAM writes at the current cut. Z80
    /// addresses `0xC000..0x10000` reach work RAM (mirrored in its
    /// physical size); writes elsewhere change nothing. Returns true
    /// when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        struct Region<'a> {
            bytes: &'a mut [u8],
        }
        impl top_cheats::Memory for Region<'_> {
            fn write_byte(&mut self, address: u32, value: u8) {
                if (0xC000..=0xFFFF).contains(&address) && !self.bytes.is_empty() {
                    let index = (address - 0xC000) as usize % self.bytes.len();
                    self.bytes[index] = value;
                }
            }

            fn write_word(&mut self, address: u32, bytes: [u8; 2]) {
                // Whole word or nothing: a word at 0xFFFF must not
                // wrap its second byte to the start of work RAM. The
                // high byte stays in the mirrored window only when
                // both bytes are below 0x10000.
                if !(0xC000..0xFFFF).contains(&address) || self.bytes.len() < 2 {
                    return;
                }
                self.write_byte(address, bytes[0]);
                self.write_byte(address + 1, bytes[1]);
            }
        }
        if patches.ram_is_empty() {
            return false;
        }
        let current = self.sms_wram();
        let mut copy = current.to_vec();
        top_cheats::apply_ram(
            top_cheats::System::MasterSystem,
            patches,
            &mut Region { bytes: &mut copy },
        );
        let pages: alloc::vec::Vec<(usize, alloc::vec::Vec<u8>)> = copy
            .chunks(top_state::PAGE)
            .zip(current.chunks(top_state::PAGE))
            .enumerate()
            .filter(|(_, (new, old))| new != old)
            .map(|(page, (new, _))| (page, new.to_vec()))
            .collect();
        let mut changed = false;
        for (page, bytes) in pages {
            changed |= self.sms_import_wram(page, &bytes).unwrap_or(false);
        }
        changed
    }

    /// Import one physical battery RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing SRAM, or an invalid page or page length.
    pub fn sms_import_sram(&mut self, page: usize, bytes: &[u8]) -> Result<bool, PageImportError> {
        if self.sms_battery_save().is_none() {
            return Err(PageImportError::MissingBlock);
        }
        self.sms_import_cart_ram(page, bytes)
    }

    /// Import a physical cartridge RAM page at the current cut.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing RAM, or an invalid page or page length.
    pub fn sms_import_cart_ram(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<bool, PageImportError> {
        let sram = self
            .machine
            .sys
            .cartridge
            .sram()
            .ok_or(PageImportError::MissingBlock)?;
        self.machine.import_page(sram.id(), page, bytes)
    }

    /// Attached peripheral after all changes already admitted at this cut.
    #[must_use]
    pub fn sms_port_device(&self, port: SmsPort) -> SmsDevice {
        let bus = &self.machine.sys.bus;
        bus.host
            .iter()
            .flatten()
            .take_while(|event| event.at <= self.cut().edge)
            .filter_map(|event| event.kind.peripheral())
            .filter_map(|(index, device)| (index == port as usize).then_some(device))
            .last()
            .unwrap_or_else(|| bus.io.port_device(port))
    }

    /// Current knob position, centered if a paddle has yet to send input.
    #[must_use]
    pub fn sms_paddle_position(&self, port: SmsPort) -> u8 {
        self.machine.sys.bus.io.paddle_position(port)
    }

    /// Most recent `SegaScope` shutter selection, if the program has written one.
    #[must_use]
    pub const fn sms_shutter_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.shutter
    }

    /// Shutter selection at the first pixel of the last started field.
    #[must_use]
    pub const fn sms_picture_eye(&self) -> Option<ShutterEye> {
        self.machine.sys.bus.io.picture_eye
    }

    #[must_use]
    pub fn sms_video_aperture(&self) -> Option<VideoAperture> {
        if self.sms_board().is_gg() {
            self.sms_lcd_aperture()
        } else {
            Some(VideoAperture {
                x: 0,
                y: 0,
                width: if self.sms_board().is_discrete_ti() {
                    ti::PICTURE_DOTS
                } else {
                    SOURCE_WIDTH
                },
                height: self
                    .machine
                    .sys
                    .vdp
                    .sega()
                    .map_or(ti::ACTIVE_LINES, Vdp::height),
            })
        }
    }

    #[must_use]
    pub fn sms_save_bytes(&self) -> &[u8] {
        self.sms_battery_save().map_or(&[], |save| save.bytes)
    }

    /// Current physical battery bytes and the key used to reopen them.
    #[must_use]
    pub fn sms_battery_save(&self) -> Option<BatterySave<'_>> {
        self.machine.sys.cartridge.battery_save()
    }

    /// Physical cartridge RAM, including volatile BASIC/expansion memory.
    #[must_use]
    pub fn sms_cart_ram(&self) -> &[u8] {
        self.machine
            .sys
            .cartridge
            .sram()
            .map_or(&[], MemBlock::bytes)
    }

    #[must_use]
    pub fn sms_fired_hacks(&self) -> VideoHacks {
        let m = &self.machine.sys;
        let video = if let BoardVideo::Ti(vdp) = &m.vdp {
            vdp.fired_hacks()
        } else {
            VideoHacks::STRICT
        };
        video.with(HackId::ScBusRead, m.sc.is_some_and(|io| io.bus_read_fired))
    }

    #[must_use]
    pub const fn sms_memory_control(&self) -> u8 {
        self.machine.sys.bus.io.memory_control
    }

    /// Index of the first PCM frame at or after the machine cut.
    #[must_use]
    pub const fn sms_audio_position(&self) -> u64 {
        self.machine.sys.audio.mixer.index()
    }

    /// Current unmasked mono PSG level, in thousandths of one channel's
    /// full-scale level. GG's built-in speaker uses this mix. This is an
    /// instantaneous reading. The 48 kHz host stream carries the headphone pair.
    #[must_use]
    pub fn sms_psg_mono_level(&self) -> i32 {
        self.machine.sys.audio.mono_level()
    }

    /// Run an exclusive interval and publish its canonical PCM on the
    /// power-on anchored 48 kHz grid. Native GG delivers the headphone pair.
    pub fn run_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_pcm(&mut Vec::new(), audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    /// Capture the native VDP and PCM streams from the retained part of an
    /// exclusive interval. The reusable output workspace never enters state.
    pub fn run_with_sms_output<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        self.capture_sms_output(output, video, audio, |system| {
            system.run_until(exec, target, recovery)
        })
    }

    fn capture_sms_output<R>(
        &mut self,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let start = self.cut().edge;
        let origin = self.sms_field_origin();
        self.machine.sys.video_output = Some(core::mem::take(&mut output.samples));
        let outcome = self.capture_pcm(&mut output.pcm, audio, run);
        output.samples = self.machine.sys.video_output.take().unwrap_or_default();
        let end = self.cut().edge;
        output.finish_video(video, (start, end, origin), self.sms_board().dot_period());
        outcome
    }

    fn capture_pcm<R>(
        &mut self,
        pcm: &mut Vec<[i16; 2]>,
        audio: &mut impl AudioSink,
        run: impl FnOnce(&mut Self) -> RunOutcome<R>,
    ) -> RunOutcome<R> {
        let first = self.sms_audio_position();
        self.machine.sys.audio.output = Some(core::mem::take(pcm));
        let outcome = run(self);
        *pcm = self.machine.sys.audio.output.take().unwrap_or_default();
        publish_sms_pcm(pcm, audio, first, self.sms_audio_position());
        outcome
    }

    /// Diff a frame-boundary keyboard sample against the admitted SC levels.
    /// The queue stores physical edges in contact ID order, followed by RESET.
    ///
    /// # Errors
    /// Rejects other boards, unwired contacts or insufficient queue space.
    pub fn sample_sc_keyboard(&mut self, rows: [u16; 7], reset: bool) -> Result<(), SubmitError> {
        let at = self.cut();
        let sys = &self.machine.sys;
        let mut io = sys.sc.ok_or(SubmitError::Invalid)?;
        if rows
            .iter()
            .zip(ScContact::WIRED)
            .any(|(&held, wired)| held & !wired != 0)
        {
            return Err(SubmitError::Invalid);
        }

        // Include edges already queued at this cut, for instance during a
        // controller change or immediately after restoring a saved queue.
        // SC RESET drives the NMI input shared with the consoles' Pause
        // switch. The separate CPU reset latch belongs to SMS1.
        let mut was_reset = sys.bus.io.pause.level != 0;
        for change in sys
            .bus
            .host
            .iter()
            .map_while(Option::as_ref)
            .take_while(|c| c.at == at.edge)
        {
            match change.kind {
                InputKind::ScContact => io.set_contact(change.value.to_le_bytes()[0]),
                InputKind::Reset => was_reset = change.value != 0,
                InputKind::WarmReset => {
                    io = ScIo::COLD;
                    was_reset = false;
                }
                _ => {}
            }
        }
        let changed = core::array::from_fn::<_, 7, _>(|row| io.contacts[row] ^ rows[row]);
        let count = changed
            .iter()
            .map(|mask| mask.count_ones() as usize)
            .sum::<usize>()
            + usize::from(was_reset != reset);
        if count > self.sms_input_slots_remaining() {
            return Err(SubmitError::Full);
        }
        for (row, mask) in (0u8..).zip(changed) {
            for bit in 0..12 {
                if mask & (1 << bit) != 0
                    && let Some(contact) = ScContact::new(row, bit)
                {
                    self.submit_input(
                        at,
                        SmsInput::ScContact {
                            contact,
                            pressed: rows[usize::from(row)] & (1 << bit) != 0,
                        },
                    )?;
                }
            }
        }
        if was_reset != reset {
            self.submit_input(at, SmsInput::Reset(reset))?;
        }
        Ok(())
    }

    /// Number of timestamped host changes that can be admitted immediately.
    #[must_use]
    pub fn sms_input_slots_remaining(&self) -> usize {
        self.machine.sys.bus.input_slots_remaining()
    }

    /// Queue a change in MD reference ticks. Same-tick changes apply in
    /// acceptance order before the CPU samples its inputs.
    ///
    /// # Errors
    /// Rejects a past tick, an unsupported input/time, or a full queue.
    pub fn submit_input(&mut self, at: Time, input: SmsInput) -> Result<(), SubmitError> {
        let change = if let SmsInput::DebugColour { index, word } = input {
            let gg = self.sms_board().is_gg();
            if index >= 32 || word > if gg { 0xfff } else { 0x3f } {
                return Err(SubmitError::Invalid);
            }
            let (kind, value) = if gg {
                let kind = if index < 16 {
                    InputKind::DebugColourGg
                } else {
                    InputKind::DebugColourGgUpper
                };
                (kind, u16::from(index & 15) << 12 | word)
            } else {
                (InputKind::DebugColourSms, u16::from(index) << 6 | word)
            };
            HostChange {
                at: at.edge,
                kind,
                value: u32::from(value),
            }
        } else {
            HostChange::new(at.edge, input)
        };
        let (board, cut) = (self.sms_board(), self.cut());
        self.machine.sys.bus.submit(board, at, cut, change)?;
        if matches!(input, SmsInput::WarmReset) {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        // An NMI transition admitted at the cut can suppress a pending
        // instruction start. A later input or a CRAM edit cannot replace it.
        if at == self.cut()
            && !self.sms_board().is_gg()
            && (matches!(
                change.kind,
                InputKind::Pause | InputKind::PadAWithConsole | InputKind::PadAWithReset
            ) || board.is_sc() && matches!(change.kind, InputKind::Reset))
        {
            self.debug_admissions = self.debug_admissions.wrapping_add(1);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub enum SmsDebugMemory {
    Rom,
    Wram,
    Vram,
    Cram,
    Sram,
}

impl System<Sms> {
    #[must_use]
    pub fn sms_debug_memory(&self, storage: SmsDebugMemory) -> &[u8] {
        let m = &self.machine.sys;
        match storage {
            SmsDebugMemory::Rom => m.cartridge.payload(),
            SmsDebugMemory::Wram => m.wram.bytes(),
            SmsDebugMemory::Vram => match &m.vdp {
                BoardVideo::Sega(vdp) => vdp.vram(),
                BoardVideo::Ti(vdp) => vdp.vram(),
            },
            SmsDebugMemory::Cram => m.vdp.sega().map_or(&[], super::Vdp::cram),
            SmsDebugMemory::Sram => self.sms_cart_ram(),
        }
    }

    #[must_use]
    pub fn sms_debug_byte(&self, address: u16) -> u8 {
        let m = &self.machine.sys;
        if address >= 0xc000 && !m.wram.is_empty() && m.bus.io.memory_control & 0x10 == 0 {
            m.wram.bytes()[usize::from(address) & (m.wram.len() - 1)]
        } else {
            bus::read_media(
                m.config.0,
                m.bios.as_ref(),
                &m.cartridge,
                &m.bus.io,
                address,
            )
        }
    }

    #[must_use]
    pub fn sms_debug_registers(&self) -> top_z80::Registers {
        self.machine.sys.cpu.state().regs
    }

    #[must_use]
    pub fn sms_debug_pc(&self) -> Option<u16> {
        let owed = self.receipts.epoch == self.debug_epoch && self.receipts.boundaries[0].is_some();
        self.machine.sys.cpu.debug_location(owed)
    }

    /// # Panics
    /// The Sega debugger is only available on the Sega VDP boards.
    #[must_use]
    pub fn sms_debug_vdp(&self) -> video::Debug<'_> {
        self.machine
            .sys
            .vdp
            .sega()
            .expect("Sega VDP debugger")
            .debug()
    }

    pub fn sms_discard_debug_edits(&mut self) {
        let host = &mut self.machine.sys.bus.host;
        let mut count = 0;
        for i in 0..host.len() {
            if let Some(change) = host[i].take()
                && !matches!(
                    change.kind,
                    InputKind::DebugColourSms
                        | InputKind::DebugColourGg
                        | InputKind::DebugColourGgUpper
                )
            {
                host[count] = Some(change);
                count += 1;
            }
        }
    }

    /// Run to a debugger cut and publish only its retained AV interval.
    #[allow(clippy::too_many_arguments)] // AV and both recovery workspaces are lent for the call.
    pub fn run_sms_stoppable<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.sms_board().is_discrete_ti() {
            return RunOutcome::InvalidPolicy;
        }
        self.capture_sms_output(output, video, audio, |system| {
            system.sms_stop(exec, target, recovery, ceiling)
        })
    }

    #[allow(clippy::too_many_lines)] // Keep the anchor, pass decision and journal commit in one transaction.
    fn sms_stop<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Sms::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| ceiling.check(&self.machine))
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(exec);
        let mut announced = match_announced(exec, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new(exec, horizon, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        Sms::run(&mut self.machine.sys, &mut run, from.edge);
        let cut = Time::md(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new(run.exec, cut.edge, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            Sms::run(&mut self.machine.sys, &mut retained, from.edge);
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let exec = run.exec;
        self.machine.set_cut(cut);
        if let Err(error) = self.sms_equal_cut(exec, ceiling, cut, irq, &mut ties) {
            entry.restore(exec);
            return match top_state::load(&mut self.machine, recovery) {
                Ok(()) => RunOutcome::StateError(error),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        self.receipts.retain(&boundaries, irq, cut);
        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.resume.clear();
        }
        let tx = &self.machine.sys.bus.transaction;
        let mut stops = flatten(ties, |hit| {
            if hit.at.edge.checked_add(1) != Some(cut.edge) {
                return None;
            }
            let req = tx.req();
            let access =
                (tx.phase() != RecordPhase::Idle && req.request == hit.at).then(|| IssuedAccess {
                    address: req.addr,
                    kind: req.kind,
                    pending: tx.pending_effect().is_some(),
                });
            Some(MasterActivity {
                access,
                address_registers: Vec::new(),
                exception_vector: None,
                interrupt_accepted: irq[0] == Some(hit.at),
            })
        });
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
    fn sms_equal_cut<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        ceiling: &mut Slot<SmsMachine>,
        cut: Time,
        irq: [Option<Time>; MAX_MASTERS],
        ties: &mut Vec<Hit<Vec<crate::RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.machine.sys.cpu.now() != cut.edge || cut.edge == u64::MAX {
            return Ok(());
        }
        // Check the exclusive endpoint without appending provisional AV.
        self.save(ceiling)?;
        let video = self.machine.sys.video_output.take();
        let audio = self.machine.sys.audio.output.take();
        let mark = RunMark::take(exec);
        self.machine.begin_provisional();
        let mut instant = Execution::new(exec, cut.edge + 1, &TABLE);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.irq_at = irq;
        instant.with_matches();
        Sms::run(&mut self.machine.sys, &mut instant, cut.edge);
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(instant.exec);
        let result = top_state::load(&mut self.machine, ceiling);
        self.machine.sys.video_output = video;
        self.machine.sys.audio.output = audio;
        result
    }
}
