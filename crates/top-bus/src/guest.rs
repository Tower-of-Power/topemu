// SPDX-License-Identifier: MPL-2.0
//! Guest diagnostics: potential hardware compatibility problems in a program.
//!
//! A diagnostic describes the guest program, not the emulator. It is derived
//! from bus activity the machine performs anyway, so collecting it never
//! changes emulation state or timing, and it is never part of a saved state.

/// One diagnostic rule. Each kind is reported at most once per machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum GuestDiagnosticKind {
    /// The 68000 fetched an instruction from the 32X high cartridge window
    /// ($880000–$9FFFFF) while RV=1 unmapped it (32X system spec,
    /// "RV and the live cartridge bus"; R4 pp. 15–16, 75).
    X32RvWindowFetch = 0,
    /// With ADEN=1 and RV=0, the 68000 fetched an instruction from
    /// $000100–$3FFFFF, where the 32X cartridge does not respond (32X system
    /// spec, address decode table; R4 pp. 15–16, `official`). Data accesses
    /// are not reported: a probe whose result is unused is not a fault.
    X32LowRomWithoutRv = 1,
    /// The MD VDP DMA read a cartridge address that the adapter's current
    /// RV state leaves unmapped: $000100–$3FFFFF with RV=0, or the high
    /// windows with RV=1 (32X system spec, "RV and the live cartridge bus").
    X32DmaSourceUnmapped = 2,
    /// The 68000 acknowledged an interrupt while RV=1. The vector page jumps
    /// into the $880200 slot table, which RV=1 unmaps; Sega requires masking
    /// interrupts until RV returns to 0 (R4 pp. 15–16, 75, TB #9).
    X32InterruptWhileRv = 3,
    /// A 68000-to-VDP DMA starts at this source address and fetches past
    /// the last word of its 128 KiB page. Only the low 16 source-word bits
    /// advance, so the next word comes from the same page's start, even for
    /// CRAM (MD VDP spec, DMA and other hazards, `hw-measured`).
    MdDmaSourceWrap = 4,
    /// A 68000 data cycle, or a VDP DMA source read on the same main bus, to
    /// Z80 RAM or YM2612 is denied. The board requires both a bus grant and
    /// released RESET (MD bus and Z80 specs, arbitration, `official`
    /// protocol, `consensus` RESET baseline, U-0097).
    MdSoundBusDenied = 5,
    /// An export TMSS board blocks a cartridge's VDP access at cold boot.
    /// The signature sequence is `official`; regional gating is
    /// `single-source` die-derived (MD bus and TMSS boot ROM specs).
    MdTmssVdpLocked = 6,
    /// The VDP rejects a VRAM copy command with CD5 set and CD4 clear
    /// (MD VDP spec, Copy, `official` command, `hw-measured` CD4 requirement,
    /// U-0300 for the lock-up question).
    MdVramCopyWithoutCd4 = 7,
    /// An Atari 2600 field whose line count is neither 262 nor 312, or
    /// differs from the previous field's (TIA spec §3 and the frame cut,
    /// ADR-0020). `address` is the line count, [`GuestDetail::FieldLines`]
    /// names the previous one and the standard.
    A2600FieldLines = 8,
    /// A VSYNC pulse that did not last three lines (TIA spec §3).
    /// `address` is the length in lines, `cause` the write that raised VSYNC.
    A2600VsyncLength = 9,
    /// The program used a bit that a TIA read leaves undriven (D5–D0 retain
    /// the previous bus byte, TIA spec §9) to decide a branch, to feed a
    /// consumed flag or to build a stored value. `address` is the consuming
    /// instruction, `cause` the TIA read that produced the bits.
    A2600UndrivenBits = 10,
    /// A read of RIOT or cartridge RAM before the program wrote that byte
    /// since power-on (RIOT spec, RAM; ADR-0020 power and seed rules).
    /// `address` is the 13-bit bus address, `cause` the reading instruction.
    A2600UninitialisedRam = 11,
    /// A cartridge bank switched by a dummy or an indexed access rather than
    /// by an access the program asked for (cartridge spec, hotspots).
    /// `address` is the 13-bit bus address, `cause` the accessing instruction.
    A2600DummyBankSwitch = 12,
    /// The 6507 executed a KIL/JAM opcode and halts (6507 spec). `address`
    /// is the opcode's address.
    A2600Jam = 13,
    /// A push or JSR took the stack pointer from $80 below it, where the next
    /// push lands in the TIA mirror at $0100–$017F (RIOT spec, RAM; 6507
    /// spec, stack). `address` is the pushing instruction.
    A2600StackOverflow = 14,
    /// A read of INTIM in the cycle where the counter wraps, which returns
    /// $FF and keeps the timer flag (RIOT spec behaviour 7). `address` is the
    /// reading instruction.
    A2600TimerWrapRead = 15,
    /// A write to HMP0, HMP1, HMM0, HMM1 or HMBL within 24 CPU cycles of an
    /// HMOVE strobe (TIA spec §6). `address` is the writing instruction,
    /// [`GuestDetail::Register`] the register and `cause` the HMOVE strobe.
    A2600HmoveRace = 16,
    /// A Game Boy CPU write to VRAM while the PPU holds the VRAM bus in mode 3
    /// (ADR-0025 §3, #838).
    GbVramWriteInMode3 = 17,
    /// A Game Boy CPU write to OAM while the PPU holds OAM in mode 2 or 3
    /// (ADR-0025 §3, #838).
    GbOamWriteInLockedMode = 18,
    /// LCDC bit 7 cleared while the PPU is outside `VBlank` (ADR-0025 §4, #838).
    GbLcdOffOutsideVblank = 19,
    /// A Game Boy CPU access collided with a bus owned by active DMA, per
    /// hardware model arbitration (ADR-0025 §3, #838).
    GbDmaBusConflict = 20,
    /// A 16-bit IDU INC/DEC or read/write triggered monochrome DMG OAM
    /// corruption in mode 2 (ADR-0025 §3, #838).
    GbOamCorruption = 21,
    /// Execution triggered the SM83 HALT bug (IME=0 with IE & IF != 0) under
    /// conditions that change program meaning (#838).
    GbHaltBug = 22,
    /// Cartridge SRAM accessed while the mapper's RAM enable gate was closed
    /// (#838).
    GbSramDisabledAccess = 23,
    /// Cartridge SRAM left enabled past active save operations (#838).
    GbSramLeftEnabled = 24,
    /// CGB speed-switch STOP attempted without the required KEY1/IE/JOYP setup
    /// (#838).
    GbInvalidSpeedSwitch = 25,
    /// STOP instruction executed on monochrome DMG hardware (#838).
    GbStopOnDmg = 26,
    /// CGB palette data port (BGPD/OBPD) accessed while locked in mode 3
    /// (ADR-0025 §3, #838).
    GbCgbPaletteInMode3 = 27,
    /// The SM83 fetched `$FF` (`RST $38`) from an unmapped or open bus (#838).
    GbOpenBusRst38 = 28,
    /// The SM83 executed an unimplemented/illegal opcode that locks up the CPU
    /// (#838).
    GbIllegalOpcode = 29,
    /// WRAM or HRAM read before the program wrote that byte after power-on
    /// (ADR-0025 §6, #838).
    GbUninitialisedRam = 30,
    /// Cartridge ROM or RAM bank selected beyond the header's declared size
    /// (#838).
    GbBankOutOfRange = 31,
    /// Cartridge header checksum at `$014D` fails official boot ROM validation
    /// (ADR-0025 §6.1, #838).
    GbBadHeaderChecksum = 32,
    /// A VRAM data-port write was inhibited outside force blank and `VBlank`.
    SnesVramBlocked = 33,
    /// A high-phase CGRAM write committed the pair at the PPU-selected address.
    SnesCgramRedirect = 34,
    /// A contended OAM write landed in the PPU-selected high-table byte.
    SnesOamRedirect = 35,
    /// An A/B-bus transfer tried to use WRAM on both sides via WMDATA.
    SnesWramDmaConflict = 36,
    /// The selected SNES board exhibited a DMA/HDMA stepping erratum.
    SnesDmaRevision = 37,
    /// A manual serial-port read occurred during auto-joypad polling.
    SnesManualJoyRead = 38,
    /// A guest read observed volatile storage before initialisation.
    SnesUninitialised = 39,
    /// A physical DSP echo write overlapped previously fetched SPC700 code.
    SnesEchoCodeOverlap = 40,
    /// CPUSLEEP is active with no IRQ sources enabled and Suzy idle.
    LynxSleepDeadlock = 41,
    /// A Suzy pixel write leaves its declared physical draw buffer.
    LynxDrawBufferOverrun = 42,
    /// An observed Microwire command violates framing, write protection, or busy.
    LynxEepromProtocol = 43,
    /// An executed stack push or pull wraps the page-one stack pointer.
    LynxStackWrap = 44,
    /// The CPU reads a Suzy math result register while SPRSYS.7 is set.
    LynxMathResultBusy = 45,
    /// A Suzy sprite run revisits an SCB or begins its 1,025th entry.
    LynxScbChain = 46,
    /// A consumed physical DRAM byte is read before initialisation.
    LynxUninitialisedRam = 47,
    /// Mikey raises the `ComLynx` receive overrun latch after losing a byte.
    LynxUartOverrun = 48,
    /// A write to PPUADDR or PPUDATA on an active rendering line.
    NesPpuWriteWhileRendering = 49,
    /// A write ignored by the post-reset PPU warm-up gate.
    NesPpuWriteDuringWarmUp = 50,
    /// A consumed byte of internal NES WRAM read before its first guest write.
    NesUninitialisedRam = 51,
    /// An RP2A03 serial controller poll without an observed repeat consensus.
    NesDmcControllerRead = 52,
    /// An unstable undocumented NMOS opcode fetched for execution.
    NesUnstableOpcode = 53,
    /// A PPUCTRL write enables NMI while the `VBlank` flag is already set.
    NesNmiEnabledInVblank = 54,
    /// An enabled MMC3 IRQ with the 8×8 sprite/background pattern tables reversed.
    NesMmc3InvertedPatternTables = 55,
    /// A visible frame ends after a repeated sprite-zero wait loop saw no hit.
    NesSpriteZeroMiss = 56,
    /// A write rejected by the mapper gate on a battery-backed cartridge.
    NesBatteryRamWriteBlocked = 57,
    /// A CCB fetch or one of its live pointers addresses unfitted RAM.
    TdoCelRange = 58,
    /// An ARM60 word LDR or SWP rotates an unaligned read.
    TdoUnalignedWord = 59,
    /// An ARM60 store targets a read-only ROM aperture.
    TdoRomWrite = 60,
    /// A SPORT operation conflicts with active serial clocks.
    TdoSportSerial = 61,
    /// A SPORT operation exceeds declared VRAM.
    TdoSportRange = 62,
    /// A DSPP input FIFO underruns.
    TdoDsppUnderrun = 63,
    /// A DSPP output FIFO overruns.
    TdoDsppOverrun = 64,
    /// An ARM60 byte store targets a word-only hardware window.
    TdoByteMmio = 65,
    /// An unprivileged ARM60 access targets hardware.
    TdoUserMmio = 66,
    /// An ARM60 store rewrites a live PBUS DMA descriptor.
    TdoPbusRewrite = 67,
    /// An ARM60 transfer reaches an unclaimed board address.
    TdoBadDecode = 68,
    /// A MARIA object was cut short by the DMA budget.
    A7800MariaObjectTruncated = 69,
    /// A MARIA display list exceeded its bound before termination.
    A7800MariaListOverrun = 70,
    /// A MARIA display list or list-list fetch reached unfitted RAM or ROM.
    A7800MariaFetchUnmapped = 71,
    /// MARIA CTRL changed the mode or effective DMA enable outside VBLANK.
    A7800ModeChangeDuringDma = 72,
    /// A DLI arrived while an earlier DLI was pending or active.
    A7800DliOverlap = 73,
    /// An identifiable write attempted to change locked INPTCTRL.
    A7800LockedInptctrlWrite = 74,
    /// The BIOS selected Atari 2600 fallback.
    A7800BiosFallback = 75,
    /// Cartridge header fields conflict with verified catalogue evidence.
    A7800HeaderCatalogueConflict = 76,
    /// Volatile RAM was read before the first guest write.
    A7800UninitialisedRam = 77,
    /// A dummy or indexed cartridge access switched banks.
    A7800DummyBankSwitch = 78,
    /// Sally executed a JAM opcode.
    A7800SallyJam = 79,
    /// A configured POKEY remains in INIT while audio is driven.
    A7800PokeyHeldInInit = 80,
    /// The V810 entered fatal HALT on a synchronous exception with NP set
    /// (V810 spec, §3, Exceptions, IRQ, and HALT).
    PcfxFatalException = 81,
    /// ANTIC display list wrapped within its 1 KiB page.
    A5200ListWrap = 82,
    /// ANTIC screen data wrapped within its 4 KiB page.
    A5200ScreenWrap = 83,
    /// An ANTIC base register was written with ignored bits set.
    A5200BaseBits = 84,
    /// A DLI edge arrived while an earlier DLI was still active.
    A5200DliOverlap = 85,
    /// A VBI handler remained active at the next field.
    A5200VbiOverrun = 86,
    /// An interrupt used an unwritten BIOS RAM vector.
    A5200UnwrittenVector = 87,
    /// Repeated POKEY interrupts left a pending source unacknowledged.
    A5200IrqStorm = 88,
    /// Guest code read a POT register during its own conversion.
    A5200EarlyPot = 89,
    /// CPU execution read volatile RAM before its first write.
    A5200UninitialisedRam = 90,
    /// More than one page of stack entries was outstanding.
    A5200StackOverflow = 91,
    /// SALLY fetched a JAM opcode.
    A5200Jam = 92,
    /// An indexed store or dummy write changed the mapped cartridge bank.
    A5200HotspotWrite = 93,
    /// An OAM byte write was ignored.
    GbaOamByteWrite = 94,
    /// An OBJ VRAM byte write was ignored.
    GbaObjVramByteWrite = 95,
    /// A BG VRAM byte was driven onto both halfword lanes.
    GbaBgVramByteWrite = 96,
    /// A palette byte was driven onto both halfword lanes.
    GbaPaletteByteWrite = 97,
    /// A wide SRAM access reached the byte-wide bus.
    GbaWideSram = 98,
    /// A CPU data read received the protected BIOS latch.
    GbaProtectedBiosRead = 99,
    /// A DMA read from BIOS returned the DMA latch.
    GbaDmaBiosRead = 100,
    /// An EEPROM command burst does not fit the wired chip.
    GbaEepromDmaLength = 101,
    /// A configured save chip has no SDK identification marker.
    GbaMissingSaveMarker = 102,
    /// Guest code consumed WRAM before writing it.
    GbaUninitialisedRam = 103,
    /// An ARM word transfer used a misaligned address.
    GbaMisalignedWord = 104,
    /// A timer equality loop saw its target with prefetch and skipped it without.
    GbaPrefetchSensitiveWait = 105,
    /// An external JRISC stream issued a taken branch.
    JagExternalBranch = 106,
    /// A branch occupied the delay slot of a taken branch.
    JagSlotBranch = 107,
    /// MOVEI or MOVE PC occupied a taken delay slot.
    JagSlotMove = 108,
    /// Single-step issued MOVEI from an external stream.
    JagStepMovei = 109,
    /// A JRISC operand used a misaligned address.
    JagOperandAlignment = 110,
    /// An indexed store read a pending result.
    JagIndexedStore = 111,
    /// A write-only instruction targeted a pending external load result.
    JagLoadOverwrite = 112,
    /// A DSP long store reached DRAM with DMAEN set.
    JagDspDmaStore = 113,
    /// A blitter programming write landed during an active operation.
    JagActiveBlitterWrite = 114,
    /// An active bitmap header was misaligned.
    JagObjectAlignment = 115,
    /// An object pass terminated without STOP.
    JagObjectNoStop = 116,
    /// A complete EEPROM programming command was write-protected.
    JagEepromProtected = 117,
    /// An S-CPU arithmetic register was used while a multiply or divide ran.
    SnesMathBusy = 118,
    /// An SNES DMA channel used an A-bus address that the DMA cannot reach.
    SnesDmaForbidden = 119,
    /// OAMADDR, OAMDATA or OAM DMA written on a line with rendering active.
    NesOamWriteWhileRendering = 120,
    /// Rendering turned off while the PPU evaluated sprites.
    NesRenderingOffInEvaluation = 121,
    /// The TMP95C061 watchdog ran out because the program did not restart it.
    NgpWatchdogExpired = 122,
    /// The V810 read or wrote an address that no device of the PC-FX answers
    /// (PC-FX board spec, memory and I/O maps).
    PcfxUnansweredAccess = 123,
}

const _: () = assert!((GuestDiagnosticKind::PcfxUnansweredAccess as u32) < u128::BITS);

impl GuestDiagnosticKind {
    /// Whether this rule belongs to the Jaguar detector set.
    #[must_use]
    pub const fn is_jag(self) -> bool {
        matches!(self as u8, 106..=117)
    }

    /// Whether this rule belongs to the Game Boy Advance detector set.
    #[must_use]
    pub const fn is_gba(self) -> bool {
        matches!(self as u8, 94..=105)
    }

    /// Whether this rule belongs to the Atari 5200 detector set.
    #[must_use]
    pub const fn is_a5200(self) -> bool {
        matches!(self as u8, 82..=93)
    }

    /// Whether the rule reports hardware context that can be used deliberately.
    #[must_use]
    pub const fn is_a5200_observation(self) -> bool {
        matches!(
            self,
            Self::A5200ListWrap | Self::A5200ScreenWrap | Self::A5200BaseBits
        )
    }

    /// Whether this rule belongs to the Atari 7800 detector set.
    #[must_use]
    pub const fn is_a7800(self) -> bool {
        matches!(self as u8, 69..=80)
    }

    /// Whether this rule applies to the Atari Lynx family.
    #[must_use]
    pub const fn is_lynx(self) -> bool {
        matches!(
            self,
            Self::LynxSleepDeadlock
                | Self::LynxDrawBufferOverrun
                | Self::LynxEepromProtocol
                | Self::LynxStackWrap
                | Self::LynxMathResultBusy
                | Self::LynxScbChain
                | Self::LynxUninitialisedRam
                | Self::LynxUartOverrun
        )
    }

    /// Whether this rule applies to the stand-alone Mega Drive.
    #[must_use]
    pub const fn is_md(self) -> bool {
        matches!(
            self,
            Self::MdDmaSourceWrap
                | Self::MdSoundBusDenied
                | Self::MdTmssVdpLocked
                | Self::MdVramCopyWithoutCd4
        )
    }

    /// Whether this rule applies to the Atari 2600.
    #[must_use]
    pub const fn is_a2600(self) -> bool {
        matches!(
            self,
            Self::A2600FieldLines
                | Self::A2600VsyncLength
                | Self::A2600UndrivenBits
                | Self::A2600UninitialisedRam
                | Self::A2600DummyBankSwitch
                | Self::A2600Jam
                | Self::A2600StackOverflow
                | Self::A2600TimerWrapRead
                | Self::A2600HmoveRace
        )
    }

    /// Whether this rule applies to the Game Boy family.
    #[must_use]
    pub const fn is_gb(self) -> bool {
        matches!(
            self,
            Self::GbVramWriteInMode3
                | Self::GbOamWriteInLockedMode
                | Self::GbLcdOffOutsideVblank
                | Self::GbDmaBusConflict
                | Self::GbOamCorruption
                | Self::GbHaltBug
                | Self::GbSramDisabledAccess
                | Self::GbSramLeftEnabled
                | Self::GbInvalidSpeedSwitch
                | Self::GbStopOnDmg
                | Self::GbCgbPaletteInMode3
                | Self::GbOpenBusRst38
                | Self::GbIllegalOpcode
                | Self::GbUninitialisedRam
                | Self::GbBankOutOfRange
                | Self::GbBadHeaderChecksum
        )
    }

    /// Whether this rule applies to the SNES family.
    #[must_use]
    pub const fn is_snes(self) -> bool {
        matches!(
            self,
            Self::SnesVramBlocked
                | Self::SnesCgramRedirect
                | Self::SnesOamRedirect
                | Self::SnesWramDmaConflict
                | Self::SnesDmaRevision
                | Self::SnesManualJoyRead
                | Self::SnesUninitialised
                | Self::SnesEchoCodeOverlap
                | Self::SnesMathBusy
                | Self::SnesDmaForbidden
        )
    }

    /// Whether this rule applies to the NES family.
    #[must_use]
    pub const fn is_nes(self) -> bool {
        matches!(
            self,
            Self::NesPpuWriteWhileRendering
                | Self::NesPpuWriteDuringWarmUp
                | Self::NesUninitialisedRam
                | Self::NesDmcControllerRead
                | Self::NesUnstableOpcode
                | Self::NesNmiEnabledInVblank
                | Self::NesMmc3InvertedPatternTables
                | Self::NesSpriteZeroMiss
                | Self::NesBatteryRamWriteBlocked
                | Self::NesOamWriteWhileRendering
                | Self::NesRenderingOffInEvaluation
        )
    }

    /// Whether this rule applies to the PC-FX.
    #[must_use]
    pub const fn is_pcfx(self) -> bool {
        matches!(self, Self::PcfxFatalException | Self::PcfxUnansweredAccess)
    }

    /// Whether this rule applies to the Neo Geo Pocket family.
    #[must_use]
    pub const fn is_ngp(self) -> bool {
        matches!(self, Self::NgpWatchdogExpired)
    }

    /// Whether this rule applies to the 3DO family.
    #[must_use]
    pub const fn is_tdo(self) -> bool {
        matches!(
            self,
            Self::TdoCelRange
                | Self::TdoUnalignedWord
                | Self::TdoRomWrite
                | Self::TdoSportSerial
                | Self::TdoSportRange
                | Self::TdoDsppUnderrun
                | Self::TdoDsppOverrun
                | Self::TdoByteMmio
                | Self::TdoUserMmio
                | Self::TdoPbusRewrite
                | Self::TdoBadDecode
        )
    }

    /// Stable identifier for logs and settings.
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "The append-only diagnostic identifiers use one exhaustive mapping."
    )]
    pub const fn id(self) -> &'static str {
        match self {
            Self::X32RvWindowFetch => "x32-rv-window-fetch",
            Self::X32LowRomWithoutRv => "x32-low-rom-without-rv",
            Self::X32DmaSourceUnmapped => "x32-dma-source-unmapped",
            Self::X32InterruptWhileRv => "x32-interrupt-while-rv",
            Self::MdDmaSourceWrap => "md-dma-source-wrap",
            Self::MdSoundBusDenied => "md-sound-bus-denied",
            Self::MdTmssVdpLocked => "md-tmss-vdp-locked",
            Self::MdVramCopyWithoutCd4 => "md-vram-copy-without-cd4",
            Self::A2600FieldLines => "a2600-field-lines",
            Self::A2600VsyncLength => "a2600-vsync-length",
            Self::A2600UndrivenBits => "a2600-undriven-bits",
            Self::A2600UninitialisedRam => "a2600-uninitialised-ram",
            Self::A2600DummyBankSwitch => "a2600-dummy-bank-switch",
            Self::A2600Jam => "a2600-jam",
            Self::A2600StackOverflow => "a2600-stack-overflow",
            Self::A2600TimerWrapRead => "a2600-timer-wrap-read",
            Self::A2600HmoveRace => "a2600-hmove-race",
            Self::GbVramWriteInMode3 => "gb-vram-write-in-mode-3",
            Self::GbOamWriteInLockedMode => "gb-oam-write-in-locked-mode",
            Self::GbLcdOffOutsideVblank => "gb-lcd-off-outside-vblank",
            Self::GbDmaBusConflict => "gb-dma-bus-conflict",
            Self::GbOamCorruption => "gb-oam-corruption",
            Self::GbHaltBug => "gb-halt-bug",
            Self::GbSramDisabledAccess => "gb-sram-disabled-access",
            Self::GbSramLeftEnabled => "gb-sram-left-enabled",
            Self::GbInvalidSpeedSwitch => "gb-invalid-speed-switch",
            Self::GbStopOnDmg => "gb-stop-on-dmg",
            Self::GbCgbPaletteInMode3 => "gb-cgb-palette-in-mode-3",
            Self::GbOpenBusRst38 => "gb-open-bus-rst-38",
            Self::GbIllegalOpcode => "gb-illegal-opcode",
            Self::GbUninitialisedRam => "gb-uninitialised-ram",
            Self::GbBankOutOfRange => "gb-bank-out-of-range",
            Self::GbBadHeaderChecksum => "gb-bad-header-checksum",
            Self::SnesVramBlocked => "snes-vram-blocked",
            Self::SnesCgramRedirect => "snes-cgram-redirect",
            Self::SnesOamRedirect => "snes-oam-redirect",
            Self::SnesWramDmaConflict => "snes-wram-dma-conflict",
            Self::SnesDmaRevision => "snes-dma-revision",
            Self::SnesManualJoyRead => "snes-manual-joy-read",
            Self::SnesUninitialised => "snes-uninitialised",
            Self::SnesEchoCodeOverlap => "snes-echo-code-overlap",
            Self::LynxSleepDeadlock => "lynx-sleep-deadlock",
            Self::LynxDrawBufferOverrun => "lynx-draw-buffer-overrun",
            Self::LynxEepromProtocol => "lynx-eeprom-protocol",
            Self::LynxStackWrap => "lynx-stack-wrap",
            Self::LynxMathResultBusy => "lynx-math-result-busy",
            Self::LynxScbChain => "lynx-scb-chain",
            Self::LynxUninitialisedRam => "lynx-uninitialised-ram",
            Self::LynxUartOverrun => "lynx-uart-overrun",
            Self::NesPpuWriteWhileRendering => "nes-ppu-write-while-rendering",
            Self::NesPpuWriteDuringWarmUp => "nes-ppu-write-during-warm-up",
            Self::NesUninitialisedRam => "nes-uninitialised-ram",
            Self::NesDmcControllerRead => "nes-dmc-controller-read",
            Self::NesUnstableOpcode => "nes-unstable-opcode",
            Self::NesNmiEnabledInVblank => "nes-nmi-enabled-in-vblank",
            Self::NesMmc3InvertedPatternTables => "nes-mmc3-inverted-pattern-tables",
            Self::NesSpriteZeroMiss => "nes-sprite-zero-miss",
            Self::NesBatteryRamWriteBlocked => "nes-battery-ram-write-blocked",
            Self::TdoCelRange => "tdo-cel-range",
            Self::TdoUnalignedWord => "tdo-unaligned-word",
            Self::TdoRomWrite => "tdo-rom-write",
            Self::TdoSportSerial => "tdo-sport-serial",
            Self::TdoSportRange => "tdo-sport-range",
            Self::TdoDsppUnderrun => "tdo-dspp-underrun",
            Self::TdoDsppOverrun => "tdo-dspp-overrun",
            Self::TdoByteMmio => "tdo-byte-mmio",
            Self::TdoUserMmio => "tdo-user-mmio",
            Self::TdoPbusRewrite => "tdo-pbus-rewrite",
            Self::TdoBadDecode => "tdo-bad-decode",
            Self::A7800MariaObjectTruncated => "a7800-maria-object-truncated",
            Self::A7800MariaListOverrun => "a7800-maria-list-overrun",
            Self::A7800MariaFetchUnmapped => "a7800-maria-fetch-unmapped",
            Self::A7800ModeChangeDuringDma => "a7800-mode-change-during-dma",
            Self::A7800DliOverlap => "a7800-dli-overlap",
            Self::A7800LockedInptctrlWrite => "a7800-locked-inptctrl-write",
            Self::A7800BiosFallback => "a7800-bios-fallback",
            Self::A7800HeaderCatalogueConflict => "a7800-header-catalogue-conflict",
            Self::A7800UninitialisedRam => "a7800-uninitialised-ram",
            Self::A7800DummyBankSwitch => "a7800-dummy-bank-switch",
            Self::A7800SallyJam => "a7800-sally-jam",
            Self::A7800PokeyHeldInInit => "a7800-pokey-held-in-init",
            Self::PcfxFatalException => "pcfx-fatal-exception",
            Self::A5200ListWrap => "a5200-list-wrap",
            Self::A5200ScreenWrap => "a5200-screen-wrap",
            Self::A5200BaseBits => "a5200-base-bits",
            Self::A5200DliOverlap => "a5200-dli-overlap",
            Self::A5200VbiOverrun => "a5200-vbi-overrun",
            Self::A5200UnwrittenVector => "a5200-unwritten-vector",
            Self::A5200IrqStorm => "a5200-irq-storm",
            Self::A5200EarlyPot => "a5200-early-pot",
            Self::A5200UninitialisedRam => "a5200-uninitialised-ram",
            Self::A5200StackOverflow => "a5200-stack-overflow",
            Self::A5200Jam => "a5200-jam",
            Self::A5200HotspotWrite => "a5200-hotspot-write",
            Self::GbaOamByteWrite => "gba-oam-byte-write",
            Self::GbaObjVramByteWrite => "gba-obj-vram-byte-write",
            Self::GbaBgVramByteWrite => "gba-bg-vram-byte-write",
            Self::GbaPaletteByteWrite => "gba-palette-byte-write",
            Self::GbaWideSram => "gba-wide-sram",
            Self::GbaProtectedBiosRead => "gba-protected-bios-read",
            Self::GbaDmaBiosRead => "gba-dma-bios-read",
            Self::GbaEepromDmaLength => "gba-eeprom-dma-length",
            Self::GbaMissingSaveMarker => "gba-missing-save-marker",
            Self::GbaUninitialisedRam => "gba-uninitialised-ram",
            Self::GbaMisalignedWord => "gba-misaligned-word",
            Self::GbaPrefetchSensitiveWait => "gba-prefetch-sensitive-wait",
            Self::JagExternalBranch => "jag-external-branch",
            Self::JagSlotBranch => "jag-slot-branch",
            Self::JagSlotMove => "jag-slot-move",
            Self::JagStepMovei => "jag-step-movei",
            Self::JagOperandAlignment => "jag-operand-alignment",
            Self::JagIndexedStore => "jag-indexed-store",
            Self::JagLoadOverwrite => "jag-load-overwrite",
            Self::JagDspDmaStore => "jag-dsp-dma-store",
            Self::JagActiveBlitterWrite => "jag-active-blitter-write",
            Self::JagObjectAlignment => "jag-object-alignment",
            Self::JagObjectNoStop => "jag-object-no-stop",
            Self::JagEepromProtected => "jag-eeprom-protected",
            Self::SnesMathBusy => "snes-math-busy",
            Self::SnesDmaForbidden => "snes-dma-forbidden",
            Self::NesOamWriteWhileRendering => "nes-oam-write-while-rendering",
            Self::NesRenderingOffInEvaluation => "nes-rendering-off-in-evaluation",
            Self::NgpWatchdogExpired => "ngp-watchdog-expired",
            Self::PcfxUnansweredAccess => "pcfx-unanswered-access",
        }
    }

    pub(crate) const fn bit(self) -> u128 {
        1u128 << (self as u8)
    }
}

/// The processor that performed the offending access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GuestCpu {
    M68000,
    Z80,
    /// The MD VDP's 68000-bus DMA.
    VdpDma,
    M6507,
    Sm83,
    M65SC02,
    W65C816 = 6,
    Spc700 = 7,
    Rp2a03 = 8,
    Rp2a07 = 9,
    Arm60 = 10,
    MadamCel = 11,
    Dspp = 12,
    Arm7Tdmi = 13,
    Sally = 14,
    V810 = 15,
    MariaDma = 16,
    JagGpu = 17,
    JagDsp = 18,
    JagOp = 19,
    JagBlitter = 20,
    Tlcs900h = 21,
}

impl GuestCpu {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::M68000 => "68000",
            Self::Z80 => "Z80",
            Self::VdpDma => "VDP DMA",
            Self::M6507 => "6507",
            Self::Sm83 => "SM83",
            Self::M65SC02 => "65SC02",
            Self::W65C816 => "W65C816",
            Self::Spc700 => "SPC700",
            Self::Rp2a03 => "RP2A03",
            Self::Rp2a07 => "RP2A07",
            Self::Arm60 => "ARM60",
            Self::MadamCel => "MADAM CEL",
            Self::Dspp => "DSPP",
            Self::Arm7Tdmi => "ARM7TDMI",
            Self::Sally => "SALLY",
            Self::V810 => "V810",
            Self::MariaDma => "MARIA DMA",
            Self::JagGpu => "Jaguar GPU",
            Self::JagDsp => "Jaguar DSP",
            Self::JagOp => "Jaguar Object Processor",
            Self::JagBlitter => "Jaguar Blitter",
            Self::Tlcs900h => "TLCS-900/H",
        }
    }
}

/// The bus operation of the offending access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestAccess {
    Fetch,
    Read,
    Write,
    /// A synchronous CPU exception.
    Exception,
}

/// The earlier write that set up the failure, such as the RV=1 write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestCause {
    /// Start address of the instruction that performed the write, when the
    /// CPU could report it.
    pub pc: Option<u32>,
    /// Register address written.
    pub address: u32,
    /// Value written, in the low bytes.
    pub value: u32,
    /// Machine tick of the write's effect.
    pub at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestDiagnostic {
    pub kind: GuestDiagnosticKind,
    pub cpu: GuestCpu,
    pub access: GuestAccess,
    /// Address of the offending access. A DMA source-wrap diagnostic names
    /// the programmed start address.
    pub address: u32,
    /// Machine tick of the offending access.
    pub at: u64,
    pub cause: Option<GuestCause>,
    pub detail: GuestDetail,
}

/// What a collector of [`GbaGuestFact`]s still needs from memory accesses
/// that the board completes without a bus transfer record.
///
/// The board marks CPU writes in `written`. An access that raises a fact
/// takes the full bus path, which reports it like any other. The default
/// needs nothing.
#[derive(Debug, Default)]
pub struct GbaMemoryWatch<'a> {
    /// One bit for each byte of EWRAM, then of IWRAM: written since power-on.
    /// `None` when reads of unwritten memory are no longer of interest.
    pub written: Option<&'a mut [u8]>,
    pub misaligned_word: bool,
    pub protected_bios: bool,
}

/// Retained-only GBA evidence destined for the debugger's host collector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaGuestFact {
    Diagnostic(GuestDiagnostic),
    /// An applied WRAM beat. The offset includes the physical bank, so CPU
    /// aliases and DMA share the same initialization history.
    Wram {
        offset: usize,
        diagnostic: GuestDiagnostic,
    },
    TimerPoll {
        diagnostic: GuestDiagnostic,
        target: u16,
        control: u16,
        prefetch: bool,
    },
}

/// SNES engine that generated a physical access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnesFaultSource {
    Cpu,
    Mdma(u8),
    Hdma(u8),
}

impl core::fmt::Display for SnesFaultSource {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Cpu => out.write_str("S-CPU"),
            Self::Mdma(channel) => write!(out, "MDMA channel {channel}"),
            Self::Hdma(channel) => write!(out, "HDMA channel {channel}"),
        }
    }
}

/// Reason a Microwire transaction was rejected or cut short.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LynxEepromViolation {
    CommandAborted,
    WriteAborted,
    WriteProtected,
    BusyStart,
}

/// Evidence captured from the Lynx bus and device state at the diagnostic edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxEvidence {
    Sleep,
    Draw {
        base: u16,
        collision: bool,
        value: u8,
    },
    Eeprom {
        reason: LynxEepromViolation,
        remaining: u8,
    },
    Stack {
        before: u8,
        after: u8,
    },
    Math {
        status: u8,
        remaining: u16,
        value: u8,
    },
    Scb {
        first: u16,
        count: u16,
        repeated: bool,
    },
    Ram {
        source: LynxRamReader,
        value: u8,
    },
    Uart {
        status: u8,
    },
}

/// Bus master that consumed an unwritten DRAM byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LynxRamReader {
    Cpu,
    Suzy,
    Lcd,
}

/// Additional facts captured at the offending bus cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GuestDetail {
    #[default]
    None,
    /// This sound access was denied while Z80 RESET was asserted.
    SoundResetAsserted,
    /// The observed Atari 5200 instruction, value and physical raster position.
    A5200 {
        pc: Option<u16>,
        value: u8,
        frame: u64,
        line: u16,
        slot: u8,
    },
    /// ARM instruction and committed bus evidence from the GBA.
    Gba {
        pc: Option<u32>,
        value: u32,
        width: u8,
        dma: Option<u8>,
    },
    /// ECR cause of a fatal V810 exception.
    PcfxFatal { code: u16 },
    /// The instruction of a PC-FX access that no device answered, and whether
    /// `address` is an I/O port.
    PcfxUnanswered { pc: Option<u32>, io: bool },
    /// Atari Lynx observation and the instruction responsible, when available.
    Lynx {
        pc: Option<u16>,
        evidence: LynxEvidence,
    },
    /// An Atari 2600 field of `lines` lines after one of `previous`
    /// (zero when none). `pal` tells a 50 Hz console, where an odd count
    /// also loses the colour.
    FieldLines {
        lines: u16,
        previous: u16,
        pal: bool,
    },
    /// The TIA register (0 to 63) that a write named.
    Register(u8),
    /// The bank switch came from a dummy cycle of the instruction.
    DummyCycle,
    /// The bank switch came from an indexed access.
    IndexedCycle,
    /// Physical byte offset and raster position at a SNES PPU write.
    SnesPpu {
        source: SnesFaultSource,
        v: u16,
        h: u16,
        h_clock: u16,
        requested: u32,
        actual: Option<u32>,
    },
    /// A SNES DMA access, or a revision-specific failure on a named board.
    SnesDma {
        source: SnesFaultSource,
        reverse: bool,
        board: Option<&'static str>,
    },
    /// A volatile memory byte or register used before initialisation.
    SnesStorage {
        memory: &'static str,
        source: SnesFaultSource,
    },
    /// The S-CPU multiply or divide that still had `remaining` CPU cycles to run.
    SnesMath { dividing: bool, remaining: u8 },
    /// The CCB containing a CEL pointer or a partially fetched descriptor.
    TdoCcb { ccb: u32 },
    /// ARM60 instruction address when known, and the bus or result value.
    TdoArm { pc: Option<u32>, value: u32 },
    /// Address of the Jaguar instruction, when known.
    Jag { pc: Option<u32> },
    /// The Neo Geo Pocket instruction that was running, and whether the watchdog also
    /// reset the console.
    Ngp { pc: Option<u32>, reset: bool },
    /// NES bus evidence at the original access, including for delayed rules.
    Nes {
        pc: Option<u16>,
        value: u8,
        line: u16,
        dot: u16,
        mapper: Option<&'static str>,
    },
    /// Atari 7800 evidence from committed board and CPU edges.
    A7800 {
        pc: Option<u16>,
        evidence: A7800Evidence,
    },
}

/// Facts retained for Atari 7800 guest observations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A7800Evidence {
    DmaBudget {
        request_dot: u64,
        charged_dots: u16,
    },
    DmaPointer {
        dll: bool,
        value: u8,
    },
    Ctrl {
        old: u8,
        value: u8,
        dma_changed: bool,
    },
    Dli {
        prior_pending: bool,
    },
    Inptctrl {
        old: u8,
        value: u8,
    },
    Fallback {
        value: u8,
    },
    Header {
        conflicts: u8,
    },
    Ram {
        value: u8,
    },
    Bank {
        old: u8,
        new: u8,
        dummy: bool,
    },
    Jam {
        opcode: u8,
    },
    Pokey {
        chip: usize,
        audc: u8,
    },
}

/// A passive, once-per-kind collector. It holds no emulation state.
#[derive(Clone, Debug, Default)]
pub struct GuestLatch {
    disabled: bool,
    fired: u128,
}

impl GuestLatch {
    /// Turning collection off stops new diagnostics. Emulation is unaffected.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.disabled = !enabled;
    }

    #[must_use]
    pub const fn enabled(&self) -> bool {
        !self.disabled
    }

    /// Whether a diagnostic of this kind should still be produced.
    #[must_use]
    pub const fn wants(&self, kind: GuestDiagnosticKind) -> bool {
        !self.disabled && self.fired & kind.bit() == 0
    }

    /// Record that this kind has fired. Returns false if it already had.
    pub fn fire(&mut self, kind: GuestDiagnosticKind) -> bool {
        if !self.wants(kind) {
            return false;
        }
        self.fired |= kind.bit();
        true
    }

    /// Undo `fire` for an observation from execution that was discarded.
    pub fn release(&mut self, kind: GuestDiagnosticKind) {
        self.fired &= !kind.bit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gb_diagnostic_kinds_have_unique_ids_and_non_overlapping_latch_bits() {
        use GuestDiagnosticKind as Kind;
        let gb = [
            Kind::GbVramWriteInMode3,
            Kind::GbOamWriteInLockedMode,
            Kind::GbLcdOffOutsideVblank,
            Kind::GbDmaBusConflict,
            Kind::GbOamCorruption,
            Kind::GbHaltBug,
            Kind::GbSramDisabledAccess,
            Kind::GbSramLeftEnabled,
            Kind::GbInvalidSpeedSwitch,
            Kind::GbStopOnDmg,
            Kind::GbCgbPaletteInMode3,
            Kind::GbOpenBusRst38,
            Kind::GbIllegalOpcode,
            Kind::GbUninitialisedRam,
            Kind::GbBankOutOfRange,
            Kind::GbBadHeaderChecksum,
        ];
        let mut latch = GuestLatch::default();
        let mut seen = 0u128;
        for (offset, kind) in gb.into_iter().enumerate() {
            assert_eq!(usize::from(kind as u8), 17 + offset);
            assert!(kind.is_gb());
            assert!(!kind.is_md());
            assert!(!kind.is_a2600());
            assert!(kind.id().starts_with("gb-"));
            let bit = kind.bit();
            assert_ne!(bit, 0);
            assert_eq!(seen & bit, 0);
            seen |= bit;
            assert!(latch.fire(kind));
            assert!(!latch.fire(kind));
            latch.release(kind);
            assert!(latch.wants(kind));
            assert!(latch.fire(kind));
        }
        assert_eq!(GuestCpu::Sm83.name(), "SM83");
    }

    #[test]
    fn lynx_guest_cpu_appends_the_65sc02() {
        assert_eq!(GuestCpu::M65SC02 as u8, 5);
        assert_eq!(GuestCpu::M65SC02.name(), "65SC02");
    }

    #[test]
    fn tdo_guest_cpu_appends_the_arm60() {
        assert_eq!(GuestCpu::Arm60 as u8, 10);
        assert_eq!(GuestCpu::Arm60.name(), "ARM60");
    }
}
