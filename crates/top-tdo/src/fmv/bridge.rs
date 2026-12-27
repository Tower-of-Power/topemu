// SPDX-License-Identifier: MPL-2.0
//! Standalone Woody register window, ROM port and indirect CL450 bridge.
//! See parent module notes 5–9.

use top_cl450::{Host, HostError};

use super::{AudioPath, VideoInput};

/// Maximum cartridge ROM size addressed through `ADDRREG` and `ROMREG` (2 MiB, note 7).
pub const MAX_ROM_BYTES: usize = 2 * 1024 * 1024;

const FMVID_OFFSET: u32 = 0x00;
const SYSBITS_OFFSET: u32 = 0x04;
const ADDRESS_OFFSET: u32 = 0x08;
const ROM_OFFSET: u32 = 0x0c;
const CONTROL_SET_OFFSET: u32 = 0x10;
const CONTROL_CLEAR_OFFSET: u32 = 0x14;
const VIDEO_OFFSET: u32 = 0x1c;
const SIZE_OFFSET: u32 = 0x20;
const VID1_OFFSET: u32 = 0x24;
const VID2_OFFSET: u32 = 0x28;
const LFSR_OFFSET: u32 = 0x2c;
const STATUS_OFFSET: u32 = 0x30;
const DITHER1_OFFSET: u32 = 0x34;
const DITHER2_OFFSET: u32 = 0x38;

const WOODY_ID_MASK: u32 = 0xff00_0000;
const WOODY_ID_VALUE: u32 = 0x0300_0000;
const NO_ROM_BIT: u32 = 1 << 23;
const VSYNC_ENABLE_BIT: u32 = 1;
const VSYNC_STATUS_BIT: u32 = 1;
const FMV_RESET_BIT: u32 = 1 << 1;
const AUDIO_RESET_BIT: u32 = 1 << 2;
const AUDIO_DMA_OUT_BIT: u32 = 1 << 4;
const AUDIO_DMA_IN_BIT: u32 = 1 << 5;
const GPIO0_DIR_BIT: u32 = 1 << 14;
const GPIO0_BIT: u32 = 1 << 17;

const CL450_REGISTER_BANK: u32 = 1 << 10;
const CL450_REGISTER_WORD_MASK: u32 = 0x7f;

/// Model diagnostics for accesses to the standalone Woody register window.
/// None of these values is a 3DO bus response or CLIO abort.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeError {
    /// Unaligned, out-of-window, wrong-direction or unmodelled register access.
    UnsupportedAccess,
    /// Indirect CL450 host register error forwarded from `VIDREG`.
    Host(HostError),
}

/// Standalone Woody FMV bridge register window (`0x0340_C000..=0x0340_C038`).
///
/// Models identity (`FMVID`), reserved status (`UNC_SYSBITS`), cartridge ROM
/// reads (`ADDRREG`/`ROMREG`), `FMVCNTL` set/clear, indirect CL450 host
/// accesses (`ADDRREG`/`VIDREG`), audio DMA/reset/`GPIO0` interrupt helpers,
/// geometry/dither/`LFSRREG` latches and Woody's vertical sync interrupt
/// status (`FMVSTAT`).
/// Indirect audio registers (`AUDREG`), CL450 DRAM accesses, DMA request
/// thresholds and remaining `FMVCNTL` hardware side effects remain unmodelled
/// (U-3740, U-3742, U-3743, U-3744, U-3754).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Woody {
    fmvid: u32,
    address: u32,
    control: u32,
    size: u32,
    vid1: u32,
    vid2: u32,
    lfsr: u32,
    vsync_pending: bool,
    audio_reset_pending: bool,
    audio_irq_clear_pulse: bool,
    dither1: u32,
    dither2: u32,
}

impl Woody {
    /// Construct a bridge with the supplied `FMVID` identity word and initial
    /// `FMVCNTL` value (note 6, U-3743). Returns `None` unless bits `31:24`
    /// carry the Woody prefix `0x03`.
    #[must_use]
    pub const fn new(fmvid: u32, control: u32) -> Option<Self> {
        if fmvid & WOODY_ID_MASK != WOODY_ID_VALUE {
            return None;
        }
        Some(Self {
            fmvid,
            address: 0,
            control: control & !(AUDIO_RESET_BIT | FMV_RESET_BIT),
            size: 0,
            vid1: 0,
            vid2: 0,
            lfsr: 0,
            vsync_pending: false,
            audio_reset_pending: false,
            audio_irq_clear_pulse: false,
            dither1: 0,
            dither2: 0,
        })
    }

    /// Effective `FMVCNTL` register value.
    #[must_use]
    pub const fn control(&self) -> u32 {
        self.control
    }

    /// Start a RAM-to-UNCLE video transfer using the current `FMVCNTL` bits
    /// and a sign-extended MADAM length register (notes 1–4). Leaves
    /// `FMVCNTL` unchanged (U-3752).
    #[must_use]
    pub fn start_video_input(&self, input: &mut VideoInput, dma_length: u32) -> Option<u32> {
        input.start(self.control, dma_length)
    }

    /// True while a write-1 `RESETAUDIO` (`FMVCNTL` bit 2) or `RESETFMV` (bit 1)
    /// strobe is awaiting [`Self::sync_audio_reset`] (note 12, U-3743, U-3754).
    #[must_use]
    pub const fn audio_reset_pending(&self) -> bool {
        self.audio_reset_pending
    }

    /// Apply and consume a pending `RESETAUDIO` or `RESETFMV` write-1 strobe on
    /// `audio` at a caller-scheduled reset event (note 12, U-3754). Also clears
    /// any unconsumed `GPIO0` interrupt-acknowledge pulse. Only resets `audio`;
    /// video components (`VideoInput`, `top-cl450::Host`) are reset separately.
    /// Returns `true` if `audio` was reset.
    #[must_use]
    pub fn sync_audio_reset(&mut self, audio: &mut AudioPath) -> bool {
        if !self.audio_reset_pending {
            return false;
        }
        self.audio_reset_pending = false;
        self.audio_irq_clear_pulse = false;
        audio.reset();
        true
    }

    /// Start a `RAMtoEXTERNAL` coded audio transfer using the current
    /// `FMVCNTL` bits and a sign-extended MADAM length register (note 10).
    /// Portfolio programs MADAM before setting bit 5 (`ADMA_IN`); invoke this
    /// once `ADMA_IN` is enabled. Returns `None` while a reset strobe is
    /// pending or if the transfer is rejected. Leaves `FMVCNTL` unchanged
    /// (U-3754).
    #[must_use]
    pub fn start_audio_input(&self, audio: &mut AudioPath, dma_length: u32) -> Option<u32> {
        if self.audio_reset_pending {
            return None;
        }
        audio.start_input(self.control, dma_length)
    }

    /// Offer one 32-bit RAM word to `audio` when `FMVCNTL` bit 5 (`ADMA_IN`)
    /// is enabled and no audio reset strobe is pending (note 10).
    #[must_use]
    pub fn push_audio_word(&self, audio: &mut AudioPath, word: [u8; 4]) -> bool {
        if self.audio_reset_pending || self.control & AUDIO_DMA_IN_BIT == 0 {
            return false;
        }
        audio.push_coded_word(word)
    }

    /// Start an `EXTERNALtoRAM` PCM output transfer using the current
    /// `FMVCNTL` bits and a sign-extended MADAM length register (note 11).
    /// Portfolio programs MADAM before setting bit 4 (`ADMA_OUT`); invoke this
    /// once `ADMA_OUT` is enabled. Returns `None` while a reset strobe is
    /// pending or if the transfer is rejected.
    #[must_use]
    pub fn start_audio_output(&self, audio: &mut AudioPath, dma_length: u32) -> Option<u32> {
        if self.audio_reset_pending {
            return None;
        }
        audio.start_output(self.control, dma_length)
    }

    /// Pop one 32-bit big-endian stereo PCM word from `audio` when `FMVCNTL`
    /// bit 4 (`ADMA_OUT`) is enabled and no audio reset strobe is pending
    /// (note 11). Clearing bit 4 pauses an in-progress output transfer without
    /// triggering output underflow.
    #[must_use]
    pub fn pop_audio_word(&self, audio: &mut AudioPath) -> Option<[u8; 4]> {
        if self.audio_reset_pending || self.control & AUDIO_DMA_OUT_BIT == 0 {
            return None;
        }
        audio.pop_pcm_word()
    }

    /// Consume a pending Portfolio `GPIO0` audio-interrupt clear pulse (bit 17
    /// cleared while bits 17 and 14 were both set) and release `audio`'s
    /// peripheral interrupt latch (note 12, U-3754). Returns `true` if a
    /// pulse was consumed.
    #[must_use]
    pub fn acknowledge_audio_interrupt(&mut self, audio: &mut AudioPath) -> bool {
        if !self.audio_irq_clear_pulse {
            return false;
        }
        self.audio_irq_clear_pulse = false;
        audio.acknowledge_interrupt();
        true
    }

    /// Effective peripheral interrupt level combining Woody's enabled vertical
    /// sync status, the CL450 interrupt pin and the audio peripheral interrupt
    /// latch (notes 5, 9 and 12).
    #[must_use]
    pub const fn interrupt_asserted_with_audio<const N: usize>(
        &self,
        host: &Host<N>,
        audio: &AudioPath,
    ) -> bool {
        self.interrupt_asserted(host) || audio.interrupt_asserted()
    }

    /// Latch Woody's vertical sync interrupt status in `FMVSTAT` bit 0 at a
    /// caller-scheduled display event (note 9).
    pub fn signal_vsync_interrupt(&mut self) {
        self.vsync_pending = true;
    }

    /// True while Woody's own vertical sync interrupt is pending and enabled
    /// by `FMVCNTL` bit 0 (note 9).
    #[must_use]
    pub const fn vsync_interrupt_asserted(&self) -> bool {
        self.vsync_pending && (self.control & VSYNC_ENABLE_BIT != 0)
    }

    /// Effective peripheral interrupt level combining Woody's enabled vertical
    /// sync status and the CL450 interrupt pin (notes 5 and 9).
    #[must_use]
    pub const fn interrupt_asserted<const N: usize>(&self, host: &Host<N>) -> bool {
        self.vsync_interrupt_asserted() || host.interrupt_asserted()
    }

    /// Read one 32-bit Woody register at byte `offset` from `0x0340_C000`.
    ///
    /// # Errors
    /// Returns [`BridgeError::UnsupportedAccess`] for write-only, unmodelled,
    /// unaligned or out-of-window offsets (including `ADDRREG`, `AUDREG`,
    /// `0x3c` and any `>= 0x40` alias, U-3740), or for `VIDREG` reads whose
    /// `ADDRREG` does not select a CL450 register. Forwards CL450 host errors
    /// as [`BridgeError::Host`].
    pub fn read_word<const N: usize>(
        &self,
        offset: u32,
        host: &Host<N>,
        rom: &[u8],
    ) -> Result<u32, BridgeError> {
        match offset {
            FMVID_OFFSET => Ok(self.fmvid),
            SYSBITS_OFFSET => Ok(0),
            ROM_OFFSET => Ok(self.read_rom(rom)),
            CONTROL_SET_OFFSET | CONTROL_CLEAR_OFFSET => Ok(self.control),
            VIDEO_OFFSET => {
                let register = self.cl450_register_offset()?;
                host.read(register)
                    .map(u32::from)
                    .map_err(BridgeError::Host)
            }
            SIZE_OFFSET => Ok(self.size),
            VID1_OFFSET => Ok(self.vid1),
            VID2_OFFSET => Ok(self.vid2),
            LFSR_OFFSET => Ok(self.lfsr),
            STATUS_OFFSET => Ok(u32::from(self.vsync_pending)),
            DITHER1_OFFSET => Ok(self.dither1),
            DITHER2_OFFSET => Ok(self.dither2),
            _ => Err(BridgeError::UnsupportedAccess),
        }
    }

    /// Write one 32-bit Woody register at byte `offset` from `0x0340_C000`.
    ///
    /// # Errors
    /// Returns [`BridgeError::UnsupportedAccess`] for read-only, unmodelled,
    /// unaligned or out-of-window offsets (including `FMVID`, `ROMREG`,
    /// `AUDREG`, `0x3c` and any `>= 0x40` alias, U-3740), or for `VIDREG`
    /// writes whose `ADDRREG` does not select a CL450 register. Forwards
    /// CL450 host errors as [`BridgeError::Host`].
    pub fn write_word<const N: usize>(
        &mut self,
        offset: u32,
        value: u32,
        host: &mut Host<N>,
    ) -> Result<(), BridgeError> {
        match offset {
            SYSBITS_OFFSET => {}
            ADDRESS_OFFSET => self.address = value,
            CONTROL_SET_OFFSET => {
                if value & (AUDIO_RESET_BIT | FMV_RESET_BIT) != 0 {
                    self.audio_reset_pending = true;
                    self.audio_irq_clear_pulse = false;
                }
                self.control |= value & !(AUDIO_RESET_BIT | FMV_RESET_BIT);
            }
            CONTROL_CLEAR_OFFSET => {
                if (self.control & (GPIO0_DIR_BIT | GPIO0_BIT) == (GPIO0_DIR_BIT | GPIO0_BIT))
                    && (value & GPIO0_BIT != 0)
                {
                    self.audio_irq_clear_pulse = true;
                }
                self.control &= !value;
            }
            VIDEO_OFFSET => {
                let register = self.cl450_register_offset()?;
                let [lo, hi, ..] = value.to_le_bytes();
                host.write(register, u16::from_le_bytes([lo, hi]))
                    .map_err(BridgeError::Host)?;
            }
            SIZE_OFFSET => self.size = value,
            VID1_OFFSET => self.vid1 = value,
            VID2_OFFSET => self.vid2 = value,
            LFSR_OFFSET => self.lfsr = value,
            STATUS_OFFSET => {
                if value & VSYNC_STATUS_BIT != 0 {
                    self.vsync_pending = false;
                }
            }
            DITHER1_OFFSET => self.dither1 = value,
            DITHER2_OFFSET => self.dither2 = value,
            _ => return Err(BridgeError::UnsupportedAccess),
        }
        Ok(())
    }

    fn read_rom(&self, rom: &[u8]) -> u32 {
        if self.fmvid & NO_ROM_BIT != 0 {
            return 0;
        }
        let byte = usize::try_from(self.address)
            .ok()
            .filter(|&addr| addr < MAX_ROM_BYTES)
            .and_then(|addr| rom.get(addr).copied())
            .unwrap_or(0);
        u32::from(byte)
    }

    fn cl450_register_offset(&self) -> Result<u8, BridgeError> {
        if self.address & !CL450_REGISTER_WORD_MASK != CL450_REGISTER_BANK {
            return Err(BridgeError::UnsupportedAccess);
        }
        u8::try_from((self.address & CL450_REGISTER_WORD_MASK) << 1)
            .map_err(|_| BridgeError::UnsupportedAccess)
    }
}
