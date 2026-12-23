// SPDX-License-Identifier: MPL-2.0
//! MADAM audio DMA stack channels (`0x0400..=0x04CC` EI 0..=12, `0x0500..=0x053C` EO 0..=3).
//!
//! 1. Each channel owns four stack words: `CurAddr`, `CurLen`, `NextAddr`, and `NextLen`.
//!    Addresses are 22-bit word-aligned (`bits 23:2`), and lengths store `byte_count - 4`
//!    with bit 31 marking exhaustion (`0xFFFF_FFFC`).
//! 2. Writing `CurAddr` clears `NextAddr`, and writing `CurLen` clears `NextLen`.
//! 3. Bursts transfer up to 3 words (12 bytes = 6 samples) at 2 B-ticks per word, followed
//!    by a 14-B-tick inter-burst gap. PBUS channel 8 holds higher priority than CLIO audio
//!    requests, and both beat a fresh ARM60 request while respecting in-flight grants and
//!    locked `SWP` pairs.
//!
//! References: MADAM spec notes 12–13 (`lib.rs:481–517`), DSPP spec notes 11–13
//! (`top-dspp/src/lib.rs:380–425`), ADR-0026 steps 3, 4, and 6.

use crate::{
    Madam,
    state::{COLD_PBUS_LEN, MadamState},
};

/// Sentinel channel value when no CLIO audio DMA burst is active.
pub const AUDIO_DMA_IDLE: u8 = 0xFF;
/// Maximum 32-bit words (6 samples) per CLIO audio DMA burst.
pub const AUDIO_BURST_WORDS: u8 = 3;
/// Inter-burst gap in 25 MHz B-ticks enforced after a completed audio burst.
pub const AUDIO_INTER_BURST_B_TICKS: u64 = 14;
/// Number of RAM-to-DSPP input DMA channels (`CRC 0..=12`).
pub const EI_CHANNEL_COUNT: u8 = 13;
/// Number of DSPP-to-RAM output DMA channels (`CRC 16..=19`).
pub const EO_CHANNEL_COUNT: u8 = 4;
/// Base CRC index of the DSPP-to-RAM output channels.
pub const EO_CRC_BASE: u8 = 16;

const ADDR_MASK: u32 = 0x00FF_FFFC;
const LEN_MASK: u32 = !3;
const SIGN: u32 = 1 << 31;

/// Transfer direction of a committed CLIO audio DMA beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDmaDirection {
    /// EI channel: physical RAM word read and pushed into a DSPP input FIFO.
    RamToDspp,
    /// EO channel: two samples popped from a DSPP output FIFO and written to RAM.
    DsppToRam,
}

/// One committed 32-bit (2-sample) CLIO audio DMA word transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioDmaBeat {
    /// CRC channel index (`0..=12` for EI, `16..=19` for EO).
    pub crc: u8,
    /// Zero-based index within the direction (`0..=12` for EI, `0..=3` for EO).
    pub channel: u8,
    /// Transfer direction (`RamToDspp` for EI, `DsppToRam` for EO).
    pub direction: AudioDmaDirection,
    /// Physical word-aligned RAM address transferred by this beat.
    pub address: u32,
    /// Current length reached zero on this beat (`EOL`).
    pub eol: bool,
    /// `EOL` occurred with `NextAddr == 0` (no reload; `EOD`).
    pub eod: bool,
    /// Final beat of the current burst (triggers the 14-B-tick inter-burst gap).
    pub burst_complete: bool,
}

/// Reports whether `crc` selects one of the 13 EI (`0..=12`) or 4 EO (`16..=19`) channels.
#[must_use]
pub const fn is_audio_crc(crc: u8) -> bool {
    crc < EI_CHANNEL_COUNT || (crc >= EO_CRC_BASE && crc < EO_CRC_BASE + EO_CHANNEL_COUNT)
}

#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
const fn dma_base_index(crc: u8) -> usize {
    4 * (crc as usize)
}

impl MadamState {
    /// Active audio DMA CRC channel (`0..=12`, `16..=19`), or [`AUDIO_DMA_IDLE`].
    #[must_use]
    pub const fn audio_channel(&self) -> u8 {
        self.audio_channel
    }

    /// Remaining 32-bit word beats in the active audio DMA burst (`0..=3`).
    #[must_use]
    pub const fn audio_beats_left(&self) -> u8 {
        self.audio_beats_left
    }

    /// Effect edge of the currently granted CLIO audio DMA beat, if any.
    #[must_use]
    pub const fn audio_effect(&self) -> Option<u64> {
        self.audio_effect
    }

    /// Earliest reference tick at which a new audio DMA burst may start.
    #[must_use]
    pub const fn audio_gap_until(&self) -> u64 {
        self.audio_gap_until
    }

    /// Effect edge of whichever DMA master (PBUS ch 8, CLIO audio, or CEL)
    /// currently holds the physical RAM port.
    #[must_use]
    pub const fn active_dma_effect(&self) -> Option<u64> {
        if let Some(effect) = self.pbus_effect {
            Some(effect)
        } else if let Some(effect) = self.audio_effect {
            Some(effect)
        } else {
            self.cel_effect
        }
    }

    /// Reports whether audio channel `crc` currently has a negative `CurLen` (`DMANFW`).
    ///
    /// # Panics
    /// Never panics; [`is_audio_crc`] bounds `dma_base_index(crc) + 1` within `dma_stack`.
    #[must_use]
    pub const fn audio_cur_len_negative(&self, crc: u8) -> bool {
        is_audio_crc(crc) && (self.dma_stack[dma_base_index(crc) + 1] & SIGN) != 0
    }

    #[must_use]
    pub(crate) const fn valid_audio_dma(&self) -> bool {
        let mut crc = 0u8;
        while crc < EO_CRC_BASE + EO_CHANNEL_COUNT {
            if is_audio_crc(crc) {
                let base = dma_base_index(crc);
                let cur_addr = self.dma_stack[base];
                let cur_len = self.dma_stack[base + 1];
                let next_addr = self.dma_stack[base + 2];
                let next_len = self.dma_stack[base + 3];
                if ((cur_addr | next_addr) & !ADDR_MASK) != 0
                    || ((cur_len | next_len) & !LEN_MASK) != 0
                {
                    return false;
                }
            }
            crc += 1;
        }
        if self.audio_gap_until == u64::MAX {
            return false;
        }
        if self.audio_channel == AUDIO_DMA_IDLE {
            self.audio_beats_left == 0 && self.audio_effect.is_none()
        } else if is_audio_crc(self.audio_channel) {
            self.audio_beats_left >= 1
                && self.audio_beats_left <= AUDIO_BURST_WORDS
                && match self.audio_effect {
                    Some(effect) => effect != u64::MAX && self.pbus_effect.is_none(),
                    None => self.pbus_effect.is_some(),
                }
        } else {
            false
        }
    }
}

impl Madam {
    pub(crate) fn write_audio_dma_word(&mut self, offset: u32, value: u32) {
        let word_index = ((offset - 0x0400) / 4) as usize;
        let slot = word_index & 3;
        match slot {
            0 => {
                // CurAddr write clears NextAddr.
                self.state.dma_stack[word_index] = value & ADDR_MASK;
                self.state.dma_stack[word_index + 2] = 0;
            }
            1 => {
                // CurLen write clears NextLen.
                self.state.dma_stack[word_index] = value & LEN_MASK;
                self.state.dma_stack[word_index + 2] = 0;
            }
            2 => {
                self.state.dma_stack[word_index] = value & ADDR_MASK;
            }
            _ => {
                self.state.dma_stack[word_index] = value & LEN_MASK;
            }
        }
        if self.state.audio_channel != AUDIO_DMA_IDLE
            && self.state.audio_effect.is_none()
            && self.state.audio_cur_len_negative(self.state.audio_channel)
        {
            self.state.audio_channel = AUDIO_DMA_IDLE;
            self.state.audio_beats_left = 0;
        }
    }

    /// Starts a new CLIO audio DMA burst on channel `crc` (`0..=12` or `16..=19`)
    /// for `burst_words` (`1..=3`) beats, granting the first beat with effect edge `effect`.
    #[must_use]
    pub fn grant_audio_dma(&mut self, crc: u8, burst_words: u8, effect: u64) -> bool {
        if is_audio_crc(crc)
            && (1..=AUDIO_BURST_WORDS).contains(&burst_words)
            && effect != u64::MAX
            && self.state.active_dma_effect().is_none()
            && self.state.audio_channel == AUDIO_DMA_IDLE
            && !self.state.audio_cur_len_negative(crc)
        {
            self.state.audio_channel = crc;
            self.state.audio_beats_left = burst_words;
            self.state.audio_effect = Some(effect);
            true
        } else {
            false
        }
    }

    /// Grants the next beat of an in-progress audio DMA burst (after an earlier
    /// beat committed or after a higher-priority PBUS beat released the RAM port).
    #[must_use]
    pub fn grant_audio_continuation(&mut self, effect: u64) -> bool {
        if is_audio_crc(self.state.audio_channel)
            && self.state.audio_beats_left > 0
            && effect != u64::MAX
            && self.state.active_dma_effect().is_none()
            && !self.state.audio_cur_len_negative(self.state.audio_channel)
        {
            self.state.audio_effect = Some(effect);
            true
        } else {
            false
        }
    }

    /// Ends an active audio burst early (for example if the channel was disabled
    /// or its FIFO reached capacity between beats) and starts the inter-burst gap.
    pub fn finish_audio_burst(&mut self, gap_until: u64) {
        self.state.audio_channel = AUDIO_DMA_IDLE;
        self.state.audio_beats_left = 0;
        self.state.audio_effect = None;
        self.state.audio_gap_until = gap_until.min(u64::MAX - 1);
    }

    /// Commits the held CLIO audio DMA beat at its effect edge `at`, advancing
    /// `CurAddr`/`CurLen`, handling `NextAddr`/`NextLen` reload on `EOL`, and
    /// arming the 14-B-tick inter-burst gap when the burst completes.
    ///
    /// # Panics
    /// Never panics; validated active audio channels always index within `dma_stack`.
    #[must_use]
    pub fn commit_audio_dma(&mut self, at: u64, bus_period: u64) -> Option<AudioDmaBeat> {
        if self.state.audio_effect != Some(at) {
            return None;
        }
        let crc = self.state.audio_channel;
        self.state.audio_effect = None;
        let mut beat = self.advance_audio_channel(crc);

        self.state.audio_beats_left -= 1;
        let burst_complete = self.state.audio_beats_left == 0 || beat.eod;
        if burst_complete {
            self.state.audio_channel = AUDIO_DMA_IDLE;
            self.state.audio_beats_left = 0;
            let gap = AUDIO_INTER_BURST_B_TICKS.saturating_mul(bus_period);
            self.state.audio_gap_until = at.saturating_add(gap).min(u64::MAX - 1);
        }
        beat.burst_complete = burst_complete;
        Some(beat)
    }

    /// Takes the next word of channel `crc` without a bus cycle, for a
    /// schedule that serves the FIFOs while the DSPP program runs. `None` if
    /// the channel's length is negative.
    #[must_use]
    pub fn take_audio_word(&mut self, crc: u8) -> Option<AudioDmaBeat> {
        (is_audio_crc(crc) && !self.state.audio_cur_len_negative(crc))
            .then(|| self.advance_audio_channel(crc))
    }

    /// Moves channel `crc` on by one word: address and length, and the reload
    /// from the next buffer at the end of this one.
    fn advance_audio_channel(&mut self, crc: u8) -> AudioDmaBeat {
        let base = dma_base_index(crc);
        let cur_addr = self.state.dma_stack[base];
        let cur_len = self.state.dma_stack[base + 1];
        let next_addr = self.state.dma_stack[base + 2];
        let next_len = self.state.dma_stack[base + 3];

        let eol = cur_len == 0;
        let eod = eol && next_addr == 0;

        if eol {
            if next_addr != 0 {
                self.state.dma_stack[base] = next_addr;
                self.state.dma_stack[base + 1] = next_len;
            } else {
                self.state.dma_stack[base] = cur_addr.wrapping_add(4) & ADDR_MASK;
                self.state.dma_stack[base + 1] = COLD_PBUS_LEN;
            }
        } else {
            self.state.dma_stack[base] = cur_addr.wrapping_add(4) & ADDR_MASK;
            self.state.dma_stack[base + 1] = cur_len.wrapping_sub(4);
        }

        let (direction, channel) = if crc >= EO_CRC_BASE {
            (AudioDmaDirection::DsppToRam, crc - EO_CRC_BASE)
        } else {
            (AudioDmaDirection::RamToDspp, crc)
        };
        AudioDmaBeat {
            crc,
            channel,
            direction,
            address: cur_addr,
            eol,
            eod,
            burst_complete: true,
        }
    }
}
