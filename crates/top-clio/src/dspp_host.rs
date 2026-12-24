// SPDX-License-Identifier: MPL-2.0
//! Board-side DSPP, audio DMA, `AUDOUT`, and `ExpCtl` host helpers (`CLIO` §§1, 4–5).

use crate::{
    Clio,
    xbus::{ARMCTL, ARMCTLRQ, DMAACT},
};

/// `DMAREQEN` / `BADBITS` bit mask covering all 13 EI (`0..=12`) and 4 EO (`16..=19`) channels.
pub const AUDIO_DMA_MASK: u32 = 0x000F_1FFF;
/// `INT0` bit 11 (`DSPPINT`), raised when DSPP writes EO `0x3EE`.
pub const INT0_DSPP: u32 = 1 << 11;
/// Base bit in `INT0` for `DDRINT0..3` (DSPP-to-RAM EO channels `0..=3`, bits `12..=15`).
pub const INT0_EO_BASE: u32 = 12;
/// Base bit in `INT0` for `DRDINT0..12` (RAM-to-DSPP EI channels `0..=12`, bits `16..=28`).
pub const INT0_EI_BASE: u32 = 16;
/// `AUDOUT` (`0x0024`) bit 31: digital I2S audio output enable.
pub const AUDOUT_ENABLE: u32 = 1 << 31;
/// Stock retail `AUDOUT` `XACLK` divider (`4 * (5 + 1) * (15 + 1) = 384`, 44,100 Hz).
pub const STOCK_AUDOUT_DIVIDER: u32 = 384;
/// `DSPPGW` (`0x17FC`) bit 0: DSPP run gate (`GW`).
pub const DSPPGW_RUN: u32 = 1 << 0;
/// `DSPPGW` (`0x17FC`) bit 1: DSPP single-step (`GW-step`).
pub const DSPPGW_STEP: u32 = 1 << 1;
/// `DSPPGW` (`0x17FC`) bit 2: DSPP sleep indicator (read-only).
pub const DSPPGW_SLEEP: u32 = 1 << 2;
/// `DSPPGW` (`0x17FC`) bit 3: DSPP reset control.
pub const DSPPGW_RESET: u32 = 1 << 3;
/// `DSPPGW` (`0x17FC`) bit 4: DSPP overrun / error latch.
pub const DSPPGW_ERROR: u32 = 1 << 4;

/// Board-supplied DSPP host view synchronized into CLIO's register latches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DsppHostMirror {
    /// Mailbox status nibble in bits `19:16` and 16-bit data in bits `15:0`.
    pub semaphore: u32,
    /// Current 16-bit white-noise PRNG output (`0x17F0`).
    pub noise: u16,
    /// Current 10-bit DSPP program counter (`0x17F4`).
    pub pc: u16,
    /// Most recently fetched DSPP instruction word (`0x17F8`).
    pub nr: u16,
    /// Whether DSPP fetch is halted at `SLEEP` (`DSPPGW` bit 2).
    pub sleeping: bool,
    /// Whether the DSPP run gate is open (`DSPPGW` bit 0).
    pub running: bool,
    /// Latched DSPP-to-ARM interrupt word (`0x39DC[31:16]` / `0x3FB8`).
    pub interrupt_word: u16,
    /// Active `DSPPRLD` counter reload (`0x39DC[15:0]` / `0x3FBC`).
    pub reload: u16,
    /// Sticky EI underflow (`12:0`) and EO overflow (`19:16`) bits in `BADBITS` positions.
    pub fifo_errors: u32,
}

impl Clio {
    /// Reports whether `ExpCtl` bit 10 (`DMAACT`) is asserted.
    #[must_use]
    pub const fn dma_active(&self) -> bool {
        self.exp_ctl() & DMAACT != 0
    }

    /// Reports whether `ExpCtl` bit 7 (`ARMCTL`) is asserted.
    #[must_use]
    pub const fn arm_ctl(&self) -> bool {
        self.state.exp_ctl & ARMCTL != 0
    }

    /// Updates `ExpCtl` bit 10 (`DMAACT`) for board-owned XBUS DMA progress.
    pub fn set_dma_active(&mut self, active: bool) {
        if active {
            self.state.exp_ctl |= DMAACT;
        } else {
            self.state.exp_ctl &= !DMAACT;
        }
    }

    /// Updates `ExpCtl` bit 7 (`ARMCTL`) for XBUS host ownership transitions.
    pub fn set_arm_ctl(&mut self, owned: bool) {
        if owned {
            self.state.exp_ctl = (self.state.exp_ctl | ARMCTL) & !ARMCTLRQ;
        } else {
            self.state.exp_ctl &= !ARMCTL;
        }
    }

    /// Current `DMAREQEN` (`0x0304`/`0x0308`) enable mask.
    #[must_use]
    pub const fn dma_req_en(&self) -> u32 {
        self.state.dma_req_en
    }

    /// Enabled audio DMA channels in CRC bit order (`12:0` EI, `19:16` EO).
    #[must_use]
    pub const fn audio_dma_enables(&self) -> u32 {
        self.state.dma_req_en & AUDIO_DMA_MASK
    }

    /// Current `SetMode`/`ClrMode` (`0x0050`/`0x0054`) DMA interrupt mode word.
    #[must_use]
    pub const fn dma_mode(&self) -> u32 {
        self.state.dma_mode
    }

    /// Reports whether EI channel `channel` (`0..=12`) uses `EOL` (`mode = 1`)
    /// rather than `EOD + empty FIFO` (`mode = 0`) for `DRDINT`.
    #[allow(clippy::cast_lossless, reason = "const fn integer widening")]
    #[must_use]
    pub const fn ei_dma_eol_mode(&self, channel: u8) -> bool {
        channel < 13 && (self.state.dma_mode & (1 << (INT0_EI_BASE + channel as u32))) != 0
    }

    /// Disables a single DMA requester channel (`0..32`) in `DMAREQEN`.
    pub fn disable_dma_channel(&mut self, channel: u8) {
        self.state.dma_req_en &= !(1 << u32::from(channel & 31));
    }

    /// Latches `INT0` bit 11 (`DSPPINT`).
    pub fn raise_dspp_irq(&mut self) {
        self.raise_int0(INT0_DSPP);
    }

    /// Latches `INT0` bit `16 + channel` (`DRDINT0..12`) for an EI channel.
    pub fn raise_ei_dma_irq(&mut self, channel: u8) {
        if channel < 13 {
            self.raise_int0(1 << (INT0_EI_BASE + u32::from(channel)));
        }
    }

    /// Latches `INT0` bit `12 + channel` (`DDRINT0..3`) for an EO channel.
    pub fn raise_eo_dma_irq(&mut self, channel: u8) {
        if channel < 4 {
            self.raise_int0(1 << (INT0_EO_BASE + u32::from(channel)));
        }
    }

    /// Current `BADBITS` (`0x0058`) error status word.
    #[must_use]
    pub const fn badbits(&self) -> u32 {
        self.state.badbits
    }

    /// Synchronizes EI underflow (`12:0`) and EO overflow (`19:16`) bits in
    /// `BADBITS` while preserving `PRIV`/`DMANFW` latches (`27:20`).
    pub fn sync_dspp_fifo_errors(&mut self, fifo_errors: u32) {
        self.state.badbits =
            (self.state.badbits & !AUDIO_DMA_MASK) | (fifo_errors & AUDIO_DMA_MASK);
    }

    /// Passive read of `AUDIN` (`0x0020`).
    #[must_use]
    pub const fn audin(&self) -> u32 {
        self.state.audin
    }

    /// Passive read of `AUDOUT` (`0x0024`).
    #[must_use]
    pub const fn audout(&self) -> u32 {
        self.state.audout
    }

    /// Reports whether `AUDOUT` bit 31 (digital I2S output enable) is set.
    #[must_use]
    pub const fn audout_enabled(&self) -> bool {
        self.state.audout & AUDOUT_ENABLE != 0
    }

    /// Returns the `XACLK` ticks per full stereo `AUDWS` period derived from
    /// `AUDOUT`: `4 * (BITCLKR + 1) * (WRDREL + 1)` (crate header, quirk 16).
    ///
    /// The retail boot word `0xC005_0F0F` (`BITCLKR = 5`, `WRDREL = 15`)
    /// yields `384` (`16,934,400 / 384 = 44,100 Hz`).
    #[must_use]
    pub const fn audout_xaclk_divider(&self) -> u32 {
        let bitclkr = (self.state.audout >> 16) & 0x0F;
        let wrdrel = self.state.audout & 0xFF;
        4 * (bitclkr + 1) * (wrdrel + 1)
    }

    /// Latched `DSPPRLD` reload value (`0x39DC[15:0]` / `0x3FBC`).
    #[must_use]
    pub const fn dspp_reload(&self) -> u16 {
        self.state.dspp_reload
    }

    /// Current `DSPPGW` (`0x17FC`) control/status word.
    #[must_use]
    pub const fn dspp_gw(&self) -> u32 {
        self.state.dspp_gw
    }

    /// Reports whether the DSPP run gate (`DSPPGW` bit 0) is open.
    #[must_use]
    pub const fn dspp_running(&self) -> bool {
        self.state.dspp_gw & DSPPGW_RUN != 0
    }

    /// Current `DSPPDMA` (`0x17E0`) N-stack write address.
    #[must_use]
    pub const fn dspp_dma_addr(&self) -> u32 {
        self.state.dspp_dma
    }

    /// Latches `DSPPGW` bit 4 (`Error`) on a DSPP frame overrun.
    pub fn latch_dspp_error(&mut self) {
        self.state.dspp_gw |= DSPPGW_ERROR;
    }

    /// Mirrors the noise word after X25M edges that did not issue or restart the DSPP.
    pub fn sync_dspp_noise(&mut self, noise: u16) {
        self.state.noise = noise;
    }

    /// Synchronizes the live EI (`0x0380..=0x03B0`) and EO (`0x03C0..=0x03CC`)
    /// FIFO status bytes from the board-owned DSPP core.
    pub fn sync_dspp_fifos(&mut self, ei: [u8; 13], eo: [u8; 4]) {
        self.state.ei_fifo_stat = ei;
        self.state.eo_fifo_stat = eo;
    }

    /// The EI and EO FIFO status bytes that the host reads.
    #[must_use]
    pub const fn dspp_fifos(&self) -> ([u8; 13], [u8; 4]) {
        (self.state.ei_fifo_stat, self.state.eo_fifo_stat)
    }

    /// Synchronizes CLIO's host-visible DSPP latches from the board-owned DSPP
    /// core. The FIFO status bytes have [`Self::sync_dspp_fifos`].
    pub fn sync_dspp_host(&mut self, mirror: &DsppHostMirror) {
        self.state.semaphore = mirror.semaphore;
        self.state.noise = mirror.noise;
        self.state.dspp_pc = mirror.pc;
        self.state.dspp_nr = mirror.nr;
        self.state.dspp_int = mirror.interrupt_word;
        self.state.dspp_reload = mirror.reload;
        self.sync_dspp_fifo_errors(mirror.fifo_errors);
        self.state.dspp_gw = (self.state.dspp_gw & !(DSPPGW_SLEEP | DSPPGW_RUN))
            | if mirror.sleeping { DSPPGW_SLEEP } else { 0 }
            | if mirror.running { DSPPGW_RUN } else { 0 };
    }
}
