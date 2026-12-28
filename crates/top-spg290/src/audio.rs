// SPDX-License-Identifier: MPL-2.0
//! Sunplus SPG290A Sound Processing Unit (SPU): 24 hardware voices, 16-deep
//! software FIFO and SDRAM ring-buffer audio DMA.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386 main board, U7 stereo AV audio output \[2].
//!
//! # Overview
//!
//! The SPU runs from the 27 MHz reference clock (`CLOCK + 0x3C`, active-low
//! reset and stop gates) \[1] pp. 35, 41. Dividing 27 MHz by 96 produces the
//! 281.25 kHz voice frame clock (period 451,584 ticks on the 127.008 GHz
//! board grid) \[1] pp. 144–145. Twenty-four voices decode 8-bit/16-bit PCM,
//! 4-bit IMA ADPCM (via [`top_ima_adpcm::Decoder`], keeping SPU framing and
//! history here) or ADPCM36 blocks from SDRAM through parent-arbitrated
//! aligned word reads ([`SpuRequest`]). Alongside the voices, a software
//! channel mixes direct `WaveInL`/`WaveInR` writes, a 16-deep CPU-fed FIFO
//! with threshold FIQ, or an external 1/2/4/8 KiB SDRAM ring-buffer DMA
//! paced by `27 MHz / (PhaseSoft + 1)` with half-buffer and wrap FIQs \[1]
//! pp. 124–125, 129–130. All registers and mixing paths are integer-only.
//! Official descriptions \[1] unless qualified.
//!
//! # Register / port map
//!
//! Physical word addresses in hex within `0x0805_0000..=0x0805_147F`, plus
//! MIU and clock control registers \[1] pp. 41, 56, 114, 118–146 and SDK
//! constants \[3] (single-source for `0x1474`).
//!
//! ```text
//! 08050000+40n  n=0..15, 08050400+40(n-16) n=16..23  Channel Attribute SRAM
//!   +00 Waddr[15:0]      +04 ADPCM 15, 16M 14, ToneMode 13:12, LoopHi 11:6, WaddrHi 5:0
//!   +08 LoopAddr[15:0]   +0C Pan[6:0] 14:8, ChVol[6:0] 6:0
//!   +10 Env0: ClkSel 15, Target 14:8, Sign 7, Inc 6:0
//!   +14 EnvData: EnvCnt 15:8, EDD 6:0
//!   +18 Env1: RpCnt 15:9, Rpt 8, EnvLoad 7:0
//!   +1C EnvAddrHi: IrqFireAddr 15:7, IrqEn 6, EaddrHi 5:0   +20 Eaddr[15:0]
//!   +24 WDD0[15:0]       +28 RampDownOffset 15:9, Eaoffset 8:0
//!   +2C WDD[15:0]        +34 ADPCM36 15, PointNum 14:10
//! 08050800+40n  n=0..15, 08050C00+40(n-16) n=16..23  Channel Phase SRAM (19-bit)
//!   +00 Phase[18:0]      +04 PhaseAcc[18:0]   +08 TargetPhase[18:0]
//!   +0C RampDownClk 18:16, PhaseTimeStep 15:13, Sign 12, PhaseOffset 11:0
//! 08051000/1400 RW ChEn[15:0]/[23:16]         1004 RW MainVol[6:0]
//! 08051008/1408 RW ChFIQEn                    100C/140C R/W1C ChFIQSts
//! 08051010      RW BeatBaseCnt[10:0]          1014 RW BIE 15, BIS 14, BeatCnt 13:0
//! 08051018..24, 1418..1C RW EnvClk (4 bits/ch)
//! 08051028/1428 RW EnvRampDown                102C/142C R/W1C ChStopSts
//! 08051030/1430 RW ChZeroCrossEn              1034 RW ControlFlags (Saturate 15 W1C,
//!                  SoftCh 12, CompEn 11, NoHigh 10, NoInt 9, EQEn 8,
//!                  VolSel 7:6, FOF 5 W1C, Init 3 W1, MixerSel 1:0)
//! 08051038      RW CompressorCtrl             103C/143C R ChSts (busy)
//! 08051040/1044 RW WaveInL/WaveInR (or FIFO data/threshold when SoftCh=1)
//! 08051048/104C R  WaveOutL/WaveOutR (final mixed 16-bit stereo output)
//! 08051050/1450 RW ChRepeatEn                 1054/1454 RW ChEnvMode (1=auto)
//! 08051058/1458 RW ChToneRelease              105C/145C R/W1C ChEnvIrqSts
//! 08051060/1460 RW ChPitchBendEn              1064 RW PhaseSoft[15:0]
//! 08051068..78  RW AttackRelease, EQ CutOff/Gain  107C RW BankAddr[8:0]
//! 08051080/1084 RW SoftChBaseL/H              1088 RW SoftIrqSts 15 W1C, SoftIrqEn 14,
//!                                                     Stereo 2, SoftChSize 1:0
//! 08051474      RW DacModeCtrl1 (bit 0 ctrl disable, bit 1 output mute) \[3]
//! 08070054      RW MIU SPU buffer start address 23:8 \[1] p. 56
//! 0821003C      RW SPU reset 1 (low resets), clock 0 (high runs) \[1] p. 41
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Stop-flag gating.** Writing 0 to `ChEn[x]` or reaching a natural
//!    channel end (end code, `EDD` reaching zero, or ramp-down completion)
//!    sets `ChStopSts[x]`. While `ChStopSts[x]` is set, enabling `ChEn[x]`
//!    is ignored until software writes 1 to clear `ChStopSts[x]`. Busy
//!    status reads from `ChSts[x]` \[1] pp. 120, 123, 129 (corroborated by
//!    \[4]\[5], where \[5] derives from \[4]).
//! 2. **Voice sample stepping and interpolation.** Each 281.25 kHz frame
//!    adds `Phase[18:0]` to `PhaseAcc[18:0]`. Overflow at `2^19` sets
//!    `ChFIQSts[x]` and steps the sample decoder. When `NoInt` is clear and
//!    `Phase < 0x10000`, linearly interpolate between `WDD0` and `WDD`
//!    using `PhaseAcc` \[1] pp. 120, 124, 144.
//! 3. **Wave formats, `ToneMode`, and loops.** `ToneMode = 00` is software
//!    mode (no automatic SDRAM fetch; `WDD` is CPU-written and overflow
//!    shifts `WDD0 <- WDD`, comparing the prior `WDD0` with `WDD` for
//!    zero-cross envelope updates), `01` is hardware one-shot auto-end on end
//!    code, and `10`/`11` are hardware auto-repeat \[1] pp. 135–137. 8-bit PCM
//!    carries unsigned bytes (`0x80` midpoint, low byte first, `0xFF` end
//!    code); 16-bit PCM carries unsigned words (`0x8000` midpoint, `0xFFFF`
//!    end code). Standard 4-bit ADPCM unpacks four low-nibble-first codes
//!    per word through [`top_ima_adpcm::Decoder`] with `0xFFFF` end code at
//!    a word boundary (`single-source` \[4]\[5], verified bit-identical to
//!    the IMA step table); reaching `0xFFFF` clears `Mode[15]` so
//!    auto-repeat continues as PCM \[1] p. 135. ADPCM36 frames each 8-word
//!    block with a header word (`shift = [3:0]`, signed 6-bit `f0 = [9:4]`,
//!    `single-source` \[4]\[5]): `ToneMode = 10` loops in ADPCM36, while
//!    `ToneMode = 11` clears `Mode[15]` and loops in PCM \[1] pp. 135–137.
//!    `ChToneRelease` lets an auto-repeat channel step past the first end
//!    code into a release tail and stop on the next end code \[1] p. 131.
//! 4. **Beat timer, envelopes, ramp-down, and pitch bend.** The beat
//!    prescaler ticks every 4 voice frames (`384` clocks of 27 MHz,
//!    14.222 us), reloading `BeatBaseCnt[10:0]` and decrementing
//!    `BeatCnt[13:0]`; reaching zero with `BIE = 1` latches `BIS`, and
//!    clearing `BIE` or writing 1 to `BIS` clears the Beat IRQ \[1]
//!    pp. 120–121. Auto-envelope (`ChEnvMode = 1`) ticks every
//!    `(4 << EnvClk.min(11)) * 4` frames, decrements `EnvCnt`, reloads
//!    `EnvLoad`, and steps `EDD` toward `EnvTarget` by `EnvInc`, repeating
//!    `RpCnt` times when `ChRepeatEn` and `Rpt` are set and deferring to a
//!    `WDD` zero crossing when `ChZeroCrossEn` is set (both default
//!    `0x00FF_FFFF`); reaching `Eaoffset == IrqFireAddress` with `IrqEn = 1`
//!    latches `ChEnvIrqSts` \[1] pp. 121–123, 130, 138–142. Fast ramp-down
//!    (`EnvRampDown`) decrements `EDD` by `RampDownOffset` every
//!    `13 * {4, 16, 64, 256, 1024, 4096, 8192} * 4` frames until `EDD = 0`
//!    stops the channel \[1] pp. 122, 146. Pitch bend (`ChPitchBendEn`)
//!    steps `Phase` by `PhaseOffset` toward `TargetPhase` every
//!    `(8 << PhaseTimeStep) * 4` frames \[1] p. 144.
//! 5. **Pan, gain, `VolSel`, and saturation.** Pan follows the piecewise
//!    linear law on \[1] p. 137 (`Pan < 64`: `PanL = 127 * Vol`,
//!    `PanR = 2 * Pan * Vol`; `Pan >= 64`: `PanL = 2 * (127 - Pan) * Vol`,
//!    `PanR = 127 * Vol`). Sum all 24 active voices and divide by the
//!    24-channel `VolSel` denominator (`24, 8, 2, 1` for `00..11`) \[1]
//!    pp. 124, 128. Add the software channel (`WaveInL/R` when `SoftCh = 0`,
//!    or the FIFO output gated by `MixerSel[1]` left / `MixerSel[0]` right
//!    when `SoftCh = 1`), scale by `MainVol / 127`, and clamp once to
//!    signed 16-bit. Overflow latches the sticky W1C `Saturate` flag at
//!    `0x1034[15]` \[1] pp. 115, 124–125, 129.
//! 6. **Audio FIFO and ring-buffer DMA.** Writing `SoftChBaseL/H` or
//!    `MIU + 0x54` arms SDRAM ring-buffer DMA into the 16-deep FIFO from a
//!    `1024 << SoftChSize` byte ring (1/2/4/8 KiB), decoding unsigned 16-bit
//!    mono (`Stereo = 0`) or interleaved stereo L-then-R (`Stereo = 1`) via
//!    `word ^ 0x8000` (official ring geometry \[1] pp. 129–130, `single-source`
//!    unsigned encoding \[2]\[5]\[6]). Consuming frames at
//!    `27 MHz / (PhaseSoft + 1)` raises `SoftIrqSts` (SPU FIQ, source 0,
//!    vector 63) on exact half-buffer and wrap boundaries. Without DMA armed,
//!    `SoftCh = 1` runs the 16-deep CPU-fed FIFO (`WaveInL` pushes with
//!    overflow latching `FOF`, `WaveInR` sets the low-water threshold) \[1]
//!    pp. 124, 129.
//! 7. **Interrupt routing.** Active-high level outputs feed peripheral
//!    sources 0 (`SPU FIQ`, vector 63: `ChFIQEn & ChFIQSts` or `SoftIrqEn &
//!    SoftIrqSts`), 1 (`SPU BeatIRQ`, vector 62: `BIE & BIS`), and 2
//!    (`SPU EnvelopIRQ`, vector 61: `ChEnvIrqSts != 0`) \[1] pp. 169–170.
//!
//! # Known unknowns
//!
//! No ledger range allocated. Q7 \[2] tracks physical audio verification:
//! - **`SoftCh` clock basis and `PhaseSoft = 0`.** \[1] pp. 35, 129 and \[5]
//!   specify 27 MHz for `PhaseSoft`, whereas \[6] (`single-source`) uses
//!   54 MHz (yielding 44,117.65 Hz at divisor 1223). This model follows the
//!   official 27 MHz register guide until measured on hardware, and treats
//!   `PhaseSoft = 0` as stopped so uninitialized reset state stays quiet.
//! - **ADPCM36 predictor and `PointNum`.** The first-order 6-bit filter
//!   scaling and fixed 8-word block size follow MAME `SPG2xx` and \[5]
//!   (`single-source`); `PointNum` is retained for readback but first-frame
//!   short-block truncation and loop predictor carry-over need silicon traces.
//! - **MIU vs `SoftChBase` precedence, disarm, and SPU reset.** When
//!   `SoftChBaseL/H` has been written, its low 24 bits form the SDRAM ring
//!   base; otherwise `MIU + 0x54` supplies the base. Writing `Init = 1` while
//!   `SoftCh = 0` or asserting SPU reset (`CLOCK + 0x3C` bit 1 low) disarms
//!   DMA and returns `SoftCh = 1` to CPU-fed FIFO mode while preserving
//!   `MIU + 0x54` (owned by the MIU block). Rising `SoftCh` (`0 -> 1`) or
//!   writing `Init = 1` resets FIFO and DMA ring cursors.
//! - **Direct/FIFO sample encoding, compressor, and 4-band EQ.** Direct
//!   `WaveInL/R` and CPU-pushed manual FIFO samples are treated as signed
//!   16-bit PCM (silent at reset value 0, per \[5]), while SDRAM audio DMA
//!   words are unsigned 16-bit (`^ 0x8000`); whether hardware shares one
//!   encoding across both paths is unverified. Compressor and 4-band EQ
//!   registers are stored for readback without modifying the digital mix.
//! - **FIFO underflow, bus stalls, and bus faults.** An empty FIFO holds its
//!   last latched frame without synthetic analogue decay; if a voice's phase
//!   accumulator overflows again while a previous SDRAM fetch is still
//!   pending, the pending step coalesces rather than queuing multiple words;
//!   a bus fault on a voice read stops that channel cleanly, and a bus fault
//!   on audio DMA halts further DMA fetches and half/wrap IRQs (without
//!   switching back to CPU FIFO mode) until DMA is restarted.
//!
//! # References
//!
//! 1. Sunplus [SPG290 Register Guide v1.0](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290A_REGISTER_GUIDE_V1.0.pdf),
//!    15 Dec 2005, PDF pages 35, 41, 56, 112–148, 169–170.
//! 2. `docs/research/hyperscan/README.md:253–270,461` and
//!    `docs/research/hyperscan/plan.md:40–47,91–126,282`.
//! 3. [S+core SDK](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd),
//!    `include/score7_registers.h:125–134,807` and
//!    `include/score7_constants.h:975–997`.
//! 4. [MAME](https://github.com/mamedev/mame/tree/72764c31cd48f12e82bc86fbd8f92a33972a5dbd),
//!    `src/devices/machine/spg2xx_audio.cpp:900–1390`.
//! 5. [Flick](https://github.com/vs-sr-dev/flick/tree/6e357336fb2c4ab1ab62abad62b3114466bf0393),
//!    `src/spu.c:7–28,118–260`.
//! 6. [`HyperScanEmu`](https://github.com/AloysHF/HyperScanEmu/tree/107eec31cd4abd5b24dac30bc9b8387755fdff90),
//!    `docs/Hardware.md:94–145`.

use top_ima_adpcm::Decoder as ImaDecoder;

use super::Spg290;

pub const SPU: u32 = 0x0805_0000;
pub const SPU_CLOCK_HZ: u64 = 27_000_000;
pub const SPU_FRAME_DIVIDER: u32 = 96;
pub const CHANNELS: usize = 24;

const PHASE_OVERFLOW: u32 = 0x0008_0000;
const INTERP_LIMIT: u32 = 0x0001_0000;
const FIFO_CAPACITY: usize = 16;

const CTRL_SATURATE: u32 = 1 << 15;
const CTRL_SOFT_CH: u32 = 1 << 12;
const CTRL_NO_INT: u32 = 1 << 9;
const CTRL_FOF: u32 = 1 << 5;
const CTRL_INIT: u32 = 1 << 3;
const CTRL_STORED_MASK: u32 = 0x1fc3;

const SOFT_IRQ_STS: u32 = 1 << 15;
const SOFT_IRQ_EN: u32 = 1 << 14;
const SOFT_STEREO: u32 = 1 << 2;
const SOFT_STORED_MASK: u32 = 0x4007;

const BEAT_IRQ_EN: u32 = 1 << 15;
const BEAT_IRQ_STS: u32 = 1 << 14;
const BEAT_CNT_MASK: u32 = 0x3fff;

const MODE_ADPCM: u16 = 1 << 15;
const MODE_16BIT: u16 = 1 << 14;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SpuTarget {
    Dma,
    Voice(u8),
    Envelope(u8),
}

/// One physical aligned 32-bit SDRAM read issued by the SPU voice engine or
/// audio DMA. Carry the whole token with the bus grant so a cancelled beat
/// cannot retire against a later voice start or DMA restart at the same address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpuRequest {
    pub address: u32,
    pub(crate) target: SpuTarget,
    pub(crate) sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Voice {
    pub(crate) waddr: u32,
    pub(crate) loop_addr: u32,
    pub(crate) mode: u16,
    pub(crate) pan: u8,
    pub(crate) volume: u8,
    pub(crate) env0: u16,
    pub(crate) env_cnt: u8,
    pub(crate) edd: u8,
    pub(crate) env1: u16,
    pub(crate) env_addr_hi: u16,
    pub(crate) env_addr_lo: u16,
    pub(crate) wdd0: u16,
    pub(crate) ramp_down_offset: u8,
    pub(crate) ea_offset: u16,
    pub(crate) wdd: u16,
    pub(crate) adpcm_sel: u16,

    pub(crate) phase: u32,
    pub(crate) phase_acc: u32,
    pub(crate) target_phase: u32,
    pub(crate) phase_ctrl: u32,

    // Runtime voice decode state (bit-packed flags avoid excessive bools).
    pub(crate) flags: u8,
    pub(crate) cur_waddr: u32,
    pub(crate) sample_shift: u8,
    pub(crate) word_cache_addr: u32,
    pub(crate) word_cache_data: u32,
    pub(crate) adpcm: ImaDecoder,
    pub(crate) a36_header: u16,
    pub(crate) a36_remaining: u8,
    pub(crate) a36_prev: i16,

    pub(crate) env_frame: u32,
    pub(crate) ramp_frame: u32,
    pub(crate) pitch_frame: u32,
    pub(crate) env_fetch_step: u8,
    pub(crate) env_pending_word0: u16,
    pub(crate) sequence: u64,
}

const VF_ACTIVE: u8 = 1 << 0;
const VF_NEEDS_WORD: u8 = 1 << 1;
const VF_STEP_PENDING: u8 = 1 << 2;
const VF_CACHE_VALID: u8 = 1 << 3;
const VF_TONE_RELEASING: u8 = 1 << 4;
const VF_ENV_NEEDS_WORD: u8 = 1 << 5;
const VF_ENV_ZC_WAIT: u8 = 1 << 6;
const VF_LOOPED_THIS_STEP: u8 = 1 << 7;

impl Default for Voice {
    fn default() -> Self {
        Self {
            waddr: 0,
            loop_addr: 0,
            mode: 0,
            pan: 0,
            volume: 0,
            env0: 0,
            env_cnt: 0,
            edd: 0,
            env1: 0,
            env_addr_hi: 0,
            env_addr_lo: 0,
            wdd0: 0x8000,
            ramp_down_offset: 0,
            ea_offset: 0,
            wdd: 0x8000,
            adpcm_sel: 0,
            phase: 0,
            phase_acc: 0,
            target_phase: 0,
            phase_ctrl: 0,
            flags: 0,
            cur_waddr: 0,
            sample_shift: 0,
            word_cache_addr: 0,
            word_cache_data: 0,
            adpcm: ImaDecoder::default(),
            a36_header: 0,
            a36_remaining: 0,
            a36_prev: 0,
            env_frame: 0,
            ramp_frame: 0,
            pitch_frame: 0,
            env_fetch_step: 0,
            env_pending_word0: 0,
            sequence: 0,
        }
    }
}

impl Voice {
    const fn active(&self) -> bool {
        self.flags & VF_ACTIVE != 0
    }

    const fn tone_mode(&self) -> u16 {
        (self.mode >> 12) & 3
    }

    const fn is_adpcm(&self) -> bool {
        self.mode & MODE_ADPCM != 0
    }

    const fn is_adpcm36(&self) -> bool {
        self.is_adpcm() && self.adpcm_sel & 0x8000 != 0
    }

    const fn is_16bit(&self) -> bool {
        self.mode & MODE_16BIT != 0
    }

    fn eaddr_base(&self) -> u32 {
        (u32::from(self.env_addr_hi & 0x3f) << 16) | u32::from(self.env_addr_lo)
    }

    fn byte_addr(bank: u16, word_addr: u32) -> u32 {
        ((u32::from(bank) << 22) | (word_addr & 0x003f_ffff)) << 1
    }

    fn read_cached_word(&self, byte_addr: u32) -> Option<u16> {
        let aligned = byte_addr & !3;
        if self.flags & VF_CACHE_VALID != 0 && self.word_cache_addr == aligned {
            let [b0, b1, b2, b3] = self.word_cache_data.to_le_bytes();
            let half = if byte_addr & 2 == 0 {
                u16::from_le_bytes([b0, b1])
            } else {
                u16::from_le_bytes([b2, b3])
            };
            Some(half)
        } else {
            None
        }
    }

    fn start(&mut self, seq: u64) {
        self.cur_waddr = self.waddr;
        self.sample_shift = 0;
        self.adpcm = ImaDecoder::default();
        self.a36_header = 0;
        self.a36_remaining = 0;
        self.a36_prev = 0;
        self.env_frame = 0;
        self.ramp_frame = 0;
        self.pitch_frame = 0;
        self.env_fetch_step = 0;
        self.env_cnt = u8::try_from(self.env1 & 0xff).unwrap_or(0);
        self.flags = VF_ACTIVE;
        if self.tone_mode() != 0 {
            self.flags |= VF_NEEDS_WORD;
        }
        self.sequence = seq;
    }

    fn stop(&mut self, seq: u64) {
        self.flags = 0;
        self.sequence = seq;
    }

    fn read_attr(&self, reg: u32) -> Option<u32> {
        let val = match reg {
            0x00 => self.waddr & 0xffff,
            0x04 => {
                u32::from(self.mode & 0xf000)
                    | (((self.loop_addr >> 16) & 0x3f) << 6)
                    | ((self.waddr >> 16) & 0x3f)
            }
            0x08 => self.loop_addr & 0xffff,
            0x0c => (u32::from(self.pan) << 8) | u32::from(self.volume),
            0x10 => u32::from(self.env0),
            0x14 => (u32::from(self.env_cnt) << 8) | u32::from(self.edd),
            0x18 => u32::from(self.env1),
            0x1c => u32::from(self.env_addr_hi),
            0x20 => u32::from(self.env_addr_lo),
            0x24 => u32::from(self.wdd0),
            0x28 => (u32::from(self.ramp_down_offset) << 9) | u32::from(self.ea_offset),
            0x2c => u32::from(self.wdd),
            0x34 => u32::from(self.adpcm_sel),
            _ => return None,
        };
        Some(val)
    }

    fn write_attr(&mut self, reg: u32, value: u32) -> bool {
        let low = low16(value);
        match reg {
            0x00 => self.waddr = (self.waddr & 0x003f_0000) | u32::from(low),
            0x04 => {
                self.mode = low;
                self.waddr = (self.waddr & 0xffff) | ((value & 0x3f) << 16);
                self.loop_addr = (self.loop_addr & 0xffff) | (((value >> 6) & 0x3f) << 16);
            }
            0x08 => self.loop_addr = (self.loop_addr & 0x003f_0000) | u32::from(low),
            0x0c => {
                self.volume = u8::try_from(value & 0x7f).unwrap_or(0);
                self.pan = u8::try_from((value >> 8) & 0x7f).unwrap_or(0);
            }
            0x10 => self.env0 = low,
            0x14 => {
                self.edd = u8::try_from(value & 0x7f).unwrap_or(0);
                self.env_cnt = u8::try_from((value >> 8) & 0xff).unwrap_or(0);
            }
            0x18 => self.env1 = low,
            0x1c => self.env_addr_hi = low,
            0x20 => self.env_addr_lo = low,
            0x24 => self.wdd0 = low,
            0x28 => {
                self.ea_offset = low & 0x01ff;
                self.ramp_down_offset = u8::try_from((value >> 9) & 0x7f).unwrap_or(0);
            }
            0x2c => self.wdd = low,
            0x34 => self.adpcm_sel = low & 0xfc00,
            _ => return false,
        }
        true
    }

    fn read_phase(&self, reg: u32) -> Option<u32> {
        Some(match reg {
            0x00 => self.phase,
            0x04 => self.phase_acc,
            0x08 => self.target_phase,
            0x0c => self.phase_ctrl,
            _ => return None,
        })
    }

    fn write_phase(&mut self, reg: u32, value: u32) -> bool {
        match reg {
            0x00 => self.phase = value & 0x0007_ffff,
            0x04 => self.phase_acc = value & 0x0007_ffff,
            0x08 => self.target_phase = value & 0x0007_ffff,
            0x0c => self.phase_ctrl = value & 0x0007_ffff,
            _ => return false,
        }
        true
    }

    fn sample_pair(&self, no_interp: bool) -> [i64; 2] {
        const SCALE: i64 = 127 * 127 * 127;
        if !self.active() || self.edd == 0 || self.volume == 0 {
            return [0, 0];
        }
        let cur = i64::from(u16_to_signed(self.wdd));
        let sample = if !no_interp && self.phase < INTERP_LIMIT {
            let prev = i64::from(u16_to_signed(self.wdd0));
            prev + (((cur - prev) * i64::from(self.phase_acc)) >> 19)
        } else {
            cur
        };
        let vol = i64::from(self.volume);
        let pan = i64::from(self.pan);
        let (pan_l, pan_r) = if pan < 64 {
            (127 * vol, pan * 2 * vol)
        } else {
            ((127 - pan) * 2 * vol, 127 * vol)
        };
        let env = i64::from(self.edd);
        [
            (sample * env * pan_l) / SCALE,
            (sample * env * pan_r) / SCALE,
        ]
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Fifo {
    pub(crate) entries: [[i16; 2]; FIFO_CAPACITY],
    pub(crate) head: u8,
    pub(crate) len: u8,
}

impl Fifo {
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    const fn len(&self) -> usize {
        self.len as usize
    }

    const fn free(&self) -> usize {
        FIFO_CAPACITY - (self.len as usize)
    }

    fn push(&mut self, frame: [i16; 2]) -> bool {
        if usize::from(self.len) >= FIFO_CAPACITY {
            return false;
        }
        let tail = (usize::from(self.head) + usize::from(self.len)) % FIFO_CAPACITY;
        self.entries[tail] = frame;
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<[i16; 2]> {
        if self.len == 0 {
            return None;
        }
        let frame = self.entries[usize::from(self.head)];
        self.head = u8::try_from((usize::from(self.head) + 1) % FIFO_CAPACITY).unwrap_or(0);
        self.len -= 1;
        Some(frame)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Audio {
    pub(crate) voices: [Voice; CHANNELS],
    pub(crate) ch_enable: u32,
    pub(crate) main_vol: u8,
    pub(crate) ch_fiq_en: u32,
    pub(crate) ch_fiq_sts: u32,
    pub(crate) beat_base_cnt: u16,
    pub(crate) beat_base_cur: u16,
    pub(crate) beat_ctrl: u16,
    pub(crate) beat_subframe: u8,
    pub(crate) env_clk: [u16; 6],
    pub(crate) env_ramp_down: u32,
    pub(crate) ch_stop: u32,
    pub(crate) ch_zero_cross: u32,
    pub(crate) ctrl_flags: u32,
    pub(crate) compressor_ctrl: u16,
    pub(crate) wave_in_l: u16,
    pub(crate) wave_in_r: u16,
    pub(crate) wave_out: [i16; 2],
    pub(crate) ch_repeat_en: u32,
    pub(crate) ch_env_mode: u32,
    pub(crate) ch_tone_release: u32,
    pub(crate) ch_env_irq_sts: u32,
    pub(crate) ch_pitch_bend: u32,
    pub(crate) phase_soft: u16,
    pub(crate) attack_release: u16,
    pub(crate) eq_cutoff: [u16; 2],
    pub(crate) eq_gain: [u16; 2],
    pub(crate) bank_addr: u16,
    pub(crate) soft_base_lo: u16,
    pub(crate) soft_base_hi: u16,
    pub(crate) soft_ctrl: u32,
    pub(crate) dac_mode_ctrl1: u8,
    pub(crate) miu_base: u32,

    // Clocking, FIFO, DMA and arbitration state.
    pub(crate) frame_div: u32,
    pub(crate) soft_div: u32,
    pub(crate) fifo: Fifo,
    pub(crate) fifo_threshold: u8,
    pub(crate) soft_held: [i16; 2],
    pub(crate) dma_state: u8,
    pub(crate) dma_offset: u32,
    pub(crate) consumed_bytes: u32,
    pub(crate) dma_pending_left: i16,
    pub(crate) dma_sequence: u64,
    pub(crate) next_seq: u64,
    pub(crate) next_voice_fetch: u8,
}

const DMA_CONFIGURED: u8 = 1 << 0;
const DMA_BASE_WRITTEN: u8 = 1 << 1;
const DMA_HAS_LEFT: u8 = 1 << 2;
const DMA_FAULTED: u8 = 1 << 3;

impl Default for Audio {
    fn default() -> Self {
        Self {
            voices: [Voice::default(); CHANNELS],
            ch_enable: 0,
            main_vol: 0,
            ch_fiq_en: 0,
            ch_fiq_sts: 0,
            beat_base_cnt: 0,
            beat_base_cur: 0,
            beat_ctrl: 0,
            beat_subframe: 0,
            env_clk: [0; 6],
            env_ramp_down: 0,
            ch_stop: 0,
            ch_zero_cross: 0x00ff_ffff,
            ctrl_flags: 0,
            compressor_ctrl: 0,
            wave_in_l: 0,
            wave_in_r: 0,
            wave_out: [0, 0],
            ch_repeat_en: 0x00ff_ffff,
            ch_env_mode: 0,
            ch_tone_release: 0,
            ch_env_irq_sts: 0,
            ch_pitch_bend: 0,
            phase_soft: 0,
            attack_release: 0,
            eq_cutoff: [0; 2],
            eq_gain: [0; 2],
            bank_addr: 0,
            soft_base_lo: 0,
            soft_base_hi: 0,
            soft_ctrl: 0,
            dac_mode_ctrl1: 0,
            miu_base: 0,
            frame_div: 0,
            soft_div: 0,
            fifo: Fifo::default(),
            fifo_threshold: 0,
            soft_held: [0, 0],
            dma_state: 0,
            dma_offset: 0,
            consumed_bytes: 0,
            dma_pending_left: 0,
            dma_sequence: 0,
            next_seq: 1,
            next_voice_fetch: 0,
        }
    }
}

fn low16(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

fn u16_to_signed(word: u16) -> i16 {
    i16::from_le_bytes((word ^ 0x8000).to_le_bytes())
}

fn signed_to_u16(sample: i16) -> u16 {
    u16::from_le_bytes(sample.to_le_bytes()) ^ 0x8000
}

fn raw_i16(word: u16) -> i16 {
    i16::from_le_bytes(word.to_le_bytes())
}

fn raw_u16(sample: i16) -> u16 {
    u16::from_le_bytes(sample.to_le_bytes())
}

fn clamp_i16(value: i64) -> (i16, bool) {
    if let Ok(clamped) = i16::try_from(value) {
        (clamped, false)
    } else if value < 0 {
        (i16::MIN, true)
    } else {
        (i16::MAX, true)
    }
}

fn decode_adpcm36_nibble(header: u16, prev: i16, nibble: u8) -> i16 {
    let shift = u32::from(header & 0x0f);
    let raw_filter = i32::from((header >> 4) & 0x3f);
    let f0 = if raw_filter & 0x20 != 0 {
        raw_filter - 0x40
    } else {
        raw_filter
    };
    let shifted_raw = raw_i16(u16::from(nibble & 0x0f) << 12) >> shift;
    let predicted = (i32::from(prev) * f0 + 32) >> 12;
    let sum = i64::from(shifted_raw) + i64::from(predicted);
    clamp_i16(sum).0
}

fn env_interval_frames(code: u16) -> u32 {
    let shift = u32::from(code.min(11));
    (4_u32 << shift) * 4
}

fn rampdown_interval_frames(code: u32) -> u32 {
    let steps = match code & 7 {
        0 => 4,
        1 => 16,
        2 => 64,
        3 => 256,
        4 => 1024,
        5 => 4096,
        _ => 8192,
    };
    13 * steps * 4
}

impl Audio {
    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    pub(super) fn reset(&mut self) {
        let miu = self.miu_base;
        let next_seq = self.next_seq.wrapping_add(1);
        *self = Self {
            miu_base: miu,
            dma_sequence: next_seq,
            next_seq: next_seq.wrapping_add(1),
            ..Self::default()
        };
    }

    pub(super) const fn miu_base(&self) -> u32 {
        self.miu_base
    }

    pub(super) fn set_miu_base(&mut self, value: u32) {
        self.miu_base = value & 0x00ff_ff00;
        self.dma_state |= DMA_CONFIGURED;
        self.restart_dma();
    }

    const fn dac_disabled(&self) -> bool {
        self.dac_mode_ctrl1 & 1 != 0
    }

    const fn output_muted(&self) -> bool {
        self.dac_mode_ctrl1 & 2 != 0
    }

    pub(super) fn output(&self) -> [i16; 2] {
        if self.output_muted() {
            [0, 0]
        } else {
            self.wave_out
        }
    }

    pub(super) fn pending(&self) -> u64 {
        let ch_fiq = self.ch_fiq_en & self.ch_fiq_sts != 0;
        let soft_fiq =
            self.soft_ctrl & (SOFT_IRQ_EN | SOFT_IRQ_STS) == (SOFT_IRQ_EN | SOFT_IRQ_STS);
        let beat_irq = u32::from(self.beat_ctrl) & (BEAT_IRQ_EN | BEAT_IRQ_STS)
            == (BEAT_IRQ_EN | BEAT_IRQ_STS);
        let env_irq = self.ch_env_irq_sts != 0;
        u64::from(ch_fiq || soft_fiq) | (u64::from(beat_irq) << 1) | (u64::from(env_irq) << 2)
    }

    const fn dma_ring_bytes(&self) -> u32 {
        1024_u32 << (self.soft_ctrl & 3)
    }

    const fn dma_stereo(&self) -> bool {
        self.soft_ctrl & SOFT_STEREO != 0
    }

    const fn dma_active(&self) -> bool {
        !self.dac_disabled()
            && self.ctrl_flags & CTRL_SOFT_CH != 0
            && self.dma_state & DMA_CONFIGURED != 0
            && self.dma_state & DMA_FAULTED == 0
            && self.phase_soft > 0
    }

    fn dma_base(&self) -> u32 {
        if self.dma_state & DMA_BASE_WRITTEN != 0 {
            ((u32::from(self.soft_base_hi) << 16) | u32::from(self.soft_base_lo)) & 0x00ff_fffe
        } else {
            self.miu_base
        }
    }

    fn restart_dma(&mut self) {
        self.fifo.clear();
        self.dma_offset = 0;
        self.consumed_bytes = 0;
        self.soft_div = 0;
        self.dma_state &= !(DMA_HAS_LEFT | DMA_FAULTED);
        self.dma_pending_left = 0;
        self.dma_sequence = self.alloc_seq();
    }

    fn dma_needs_beat(&self) -> bool {
        if !self.dma_active() {
            return false;
        }
        let byte_addr = self.dma_base().wrapping_add(self.dma_offset);
        let aligned_pair = byte_addr & 2 == 0 && self.dma_offset + 4 <= self.dma_ring_bytes();
        let needed_slots = if !self.dma_stereo() && aligned_pair {
            2
        } else {
            1
        };
        self.fifo.free() >= needed_slots
    }

    fn dma_request(&self) -> Option<SpuRequest> {
        if !self.dma_needs_beat() {
            return None;
        }
        let address = self.dma_base().wrapping_add(self.dma_offset) & !3;
        Some(SpuRequest {
            address,
            target: SpuTarget::Dma,
            sequence: self.dma_sequence,
        })
    }

    fn voice_request(&self, ch: usize) -> Option<SpuRequest> {
        let voice = &self.voices[ch];
        if !voice.active() {
            return None;
        }
        let ch_u8 = u8::try_from(ch).unwrap_or(0);
        if voice.flags & VF_NEEDS_WORD != 0 {
            let address = Voice::byte_addr(self.bank_addr, voice.cur_waddr) & !3;
            return Some(SpuRequest {
                address,
                target: SpuTarget::Voice(ch_u8),
                sequence: voice.sequence,
            });
        }
        if voice.flags & VF_ENV_NEEDS_WORD != 0 {
            let word_addr = voice
                .eaddr_base()
                .wrapping_add(u32::from(voice.ea_offset))
                .wrapping_add(u32::from(voice.env_fetch_step));
            let address = Voice::byte_addr(self.bank_addr, word_addr) & !3;
            return Some(SpuRequest {
                address,
                target: SpuTarget::Envelope(ch_u8),
                sequence: voice.sequence,
            });
        }
        None
    }

    pub(super) fn pending_request(&self) -> Option<SpuRequest> {
        if self.dac_disabled() {
            return None;
        }
        if let Some(req) = self.dma_request() {
            return Some(req);
        }
        let start = usize::from(self.next_voice_fetch) % CHANNELS;
        for offset in 0..CHANNELS {
            let ch = (start + offset) % CHANNELS;
            if let Some(req) = self.voice_request(ch) {
                return Some(req);
            }
        }
        None
    }

    pub(super) fn owns(&self, request: SpuRequest) -> bool {
        if self.dac_disabled() {
            return false;
        }
        match request.target {
            SpuTarget::Dma => self.dma_request() == Some(request),
            SpuTarget::Voice(ch) | SpuTarget::Envelope(ch) => {
                usize::from(ch) < CHANNELS && self.voice_request(usize::from(ch)) == Some(request)
            }
        }
    }

    pub(super) fn reply(&mut self, request: SpuRequest, value: Option<u32>) {
        if !self.owns(request) {
            return;
        }
        match request.target {
            SpuTarget::Dma => self.accept_dma_word(value),
            SpuTarget::Voice(ch) => {
                let index = usize::from(ch);
                self.next_voice_fetch = u8::try_from((index + 1) % CHANNELS).unwrap_or(0);
                self.accept_voice_word(index, request.address, value);
            }
            SpuTarget::Envelope(ch) => {
                let index = usize::from(ch);
                self.next_voice_fetch = u8::try_from((index + 1) % CHANNELS).unwrap_or(0);
                self.accept_envelope_word(index, request.address, value);
            }
        }
    }

    fn accept_dma_word(&mut self, value: Option<u32>) {
        self.dma_sequence = self.alloc_seq();
        let Some(word) = value else {
            // Halt further DMA fetches on a bus error without re-enabling CPU FIFO mode.
            self.dma_state |= DMA_FAULTED;
            return;
        };
        let [b0, b1, b2, b3] = word.to_le_bytes();
        let lo = u16_to_signed(u16::from_le_bytes([b0, b1]));
        let hi = u16_to_signed(u16::from_le_bytes([b2, b3]));
        let ring = self.dma_ring_bytes();
        let byte_addr = self.dma_base().wrapping_add(self.dma_offset);
        let aligned_pair = byte_addr & 2 == 0 && self.dma_offset + 4 <= ring;

        if self.dma_stereo() {
            if byte_addr & 2 == 0 {
                if self.dma_state & DMA_HAS_LEFT != 0 {
                    let left = self.dma_pending_left;
                    let _ = self.fifo.push([left, lo]);
                    if aligned_pair {
                        self.dma_pending_left = hi;
                        self.dma_offset = (self.dma_offset + 4) % ring;
                    } else {
                        self.dma_state &= !DMA_HAS_LEFT;
                        self.dma_offset = (self.dma_offset + 2) % ring;
                    }
                } else if aligned_pair {
                    let _ = self.fifo.push([lo, hi]);
                    self.dma_offset = (self.dma_offset + 4) % ring;
                } else {
                    self.dma_pending_left = lo;
                    self.dma_state |= DMA_HAS_LEFT;
                    self.dma_offset = (self.dma_offset + 2) % ring;
                }
            } else {
                if self.dma_state & DMA_HAS_LEFT != 0 {
                    let left = self.dma_pending_left;
                    let _ = self.fifo.push([left, hi]);
                    self.dma_state &= !DMA_HAS_LEFT;
                } else {
                    self.dma_pending_left = hi;
                    self.dma_state |= DMA_HAS_LEFT;
                }
                self.dma_offset = (self.dma_offset + 2) % ring;
            }
        } else if aligned_pair {
            let _ = self.fifo.push([lo, lo]);
            let _ = self.fifo.push([hi, hi]);
            self.dma_offset = (self.dma_offset + 4) % ring;
        } else {
            let sample = if byte_addr & 2 == 0 { lo } else { hi };
            let _ = self.fifo.push([sample, sample]);
            self.dma_offset = (self.dma_offset + 2) % ring;
        }
    }

    fn accept_voice_word(&mut self, ch: usize, aligned_addr: u32, value: Option<u32>) {
        let Some(word) = value else {
            self.stop_channel(ch);
            self.update_mix();
            return;
        };
        let seq = self.alloc_seq();
        let voice = &mut self.voices[ch];
        voice.word_cache_addr = aligned_addr;
        voice.word_cache_data = word;
        voice.flags = (voice.flags | VF_CACHE_VALID) & !VF_NEEDS_WORD;
        voice.sequence = seq;
        if voice.flags & VF_STEP_PENDING != 0 {
            voice.flags &= !VF_STEP_PENDING;
            self.step_voice_sample(ch);
            self.update_mix();
        }
    }

    fn accept_envelope_word(&mut self, ch: usize, aligned_addr: u32, value: Option<u32>) {
        let Some(word) = value else {
            self.stop_channel(ch);
            self.update_mix();
            return;
        };
        let seq = self.alloc_seq();
        let voice = &mut self.voices[ch];
        let word_addr = voice
            .eaddr_base()
            .wrapping_add(u32::from(voice.ea_offset))
            .wrapping_add(u32::from(voice.env_fetch_step));
        let byte_addr = Voice::byte_addr(self.bank_addr, word_addr);
        if byte_addr & !3 != aligned_addr {
            return;
        }
        let [b0, b1, b2, b3] = word.to_le_bytes();
        let half = if byte_addr & 2 == 0 {
            u16::from_le_bytes([b0, b1])
        } else {
            u16::from_le_bytes([b2, b3])
        };
        voice.sequence = seq;
        if voice.env_fetch_step == 0 {
            voice.env_pending_word0 = half;
            voice.env_fetch_step = 1;
            // If the second envelope word lives in the same 32-bit word, consume it immediately.
            if byte_addr & 2 == 0 {
                let second = u16::from_le_bytes([b2, b3]);
                voice.env0 = voice.env_pending_word0;
                voice.env1 = second;
                voice.env_cnt = u8::try_from(second & 0xff).unwrap_or(0);
                voice.ea_offset = voice.ea_offset.wrapping_add(2) & 0x01ff;
                voice.env_fetch_step = 0;
                voice.flags &= !VF_ENV_NEEDS_WORD;
                self.check_envelope_irq(ch);
            }
        } else {
            voice.env0 = voice.env_pending_word0;
            voice.env1 = half;
            voice.env_cnt = u8::try_from(half & 0xff).unwrap_or(0);
            voice.ea_offset = voice.ea_offset.wrapping_add(2) & 0x01ff;
            voice.env_fetch_step = 0;
            voice.flags &= !VF_ENV_NEEDS_WORD;
            self.check_envelope_irq(ch);
        }
    }

    fn check_envelope_irq(&mut self, ch: usize) {
        let voice = &self.voices[ch];
        if voice.env_addr_hi & 0x0040 != 0 {
            let fire = (voice.env_addr_hi >> 7) & 0x01ff;
            if voice.ea_offset == fire {
                self.ch_env_irq_sts |= 1_u32 << ch;
            }
        }
    }

    fn stop_channel(&mut self, ch: usize) {
        let bit = 1_u32 << ch;
        let seq = self.alloc_seq();
        self.voices[ch].stop(seq);
        self.ch_enable &= !bit;
        self.ch_stop |= bit;
        self.ch_tone_release &= !bit;
        self.env_ramp_down &= !bit;
    }

    pub(super) fn clock_27m(&mut self) {
        if self.dac_disabled() {
            return;
        }
        let mut dirty = false;

        if self.ctrl_flags & CTRL_SOFT_CH != 0 && self.phase_soft > 0 {
            self.soft_div += 1;
            if self.soft_div > u32::from(self.phase_soft) {
                self.soft_div = 0;
                self.tick_soft_channel();
                dirty = true;
            }
        }

        self.frame_div += 1;
        if self.frame_div >= SPU_FRAME_DIVIDER {
            self.frame_div = 0;
            self.tick_voice_frame();
            dirty = true;
        }

        if dirty {
            self.update_mix();
        }
    }

    fn tick_soft_channel(&mut self) {
        if let Some(frame) = self.fifo.pop() {
            self.soft_held = frame;
        }
        if self.dma_state & DMA_CONFIGURED != 0 {
            if self.dma_state & DMA_FAULTED != 0 {
                return;
            }
            let stride = if self.dma_stereo() { 4 } else { 2 };
            let ring = self.dma_ring_bytes();
            let half = ring / 2;
            self.consumed_bytes += stride;
            if self.consumed_bytes == half {
                self.soft_ctrl |= SOFT_IRQ_STS;
            } else if self.consumed_bytes >= ring {
                self.consumed_bytes = 0;
                self.soft_ctrl |= SOFT_IRQ_STS;
            }
        } else if self.fifo.len() < usize::from(self.fifo_threshold) {
            self.soft_ctrl |= SOFT_IRQ_STS;
        }
    }

    fn tick_voice_frame(&mut self) {
        self.beat_subframe += 1;
        if self.beat_subframe >= 4 {
            self.beat_subframe = 0;
            self.tick_beat();
        }

        for ch in 0..CHANNELS {
            if !self.voices[ch].active() {
                continue;
            }
            self.tick_voice_pitch(ch);
            self.tick_voice_envelope(ch);
            if !self.voices[ch].active() {
                continue;
            }
            let voice = &mut self.voices[ch];
            if voice.phase == 0 {
                continue;
            }
            let next = voice.phase_acc + voice.phase;
            if next >= PHASE_OVERFLOW {
                voice.phase_acc = next - PHASE_OVERFLOW;
                voice.flags &= !VF_LOOPED_THIS_STEP;
                self.ch_fiq_sts |= 1_u32 << ch;
                self.step_voice_sample(ch);
            } else {
                voice.phase_acc = next;
            }
        }
    }

    fn tick_beat(&mut self) {
        if self.beat_base_cur > 0 {
            self.beat_base_cur -= 1;
        }
        if self.beat_base_cur == 0 && self.beat_base_cnt != 0 {
            self.beat_base_cur = self.beat_base_cnt;
            let count = u32::from(self.beat_ctrl) & BEAT_CNT_MASK;
            if count > 0 {
                let next = count - 1;
                self.beat_ctrl = low16((u32::from(self.beat_ctrl) & !BEAT_CNT_MASK) | next);
                if next == 0 && u32::from(self.beat_ctrl) & BEAT_IRQ_EN != 0 {
                    self.beat_ctrl |= low16(BEAT_IRQ_STS);
                }
            }
        }
    }

    fn tick_voice_pitch(&mut self, ch: usize) {
        if self.ch_pitch_bend & (1_u32 << ch) == 0 {
            return;
        }
        let voice = &mut self.voices[ch];
        let step_code = (voice.phase_ctrl >> 13) & 7;
        let interval = (8_u32 << step_code) * 4;
        voice.pitch_frame += 1;
        if voice.pitch_frame < interval {
            return;
        }
        voice.pitch_frame = 0;
        let offset = voice.phase_ctrl & 0x0fff;
        if voice.phase_ctrl & (1 << 12) == 0 {
            if voice.phase < voice.target_phase {
                voice.phase = voice.phase.saturating_add(offset).min(voice.target_phase);
            }
        } else if voice.phase > voice.target_phase {
            voice.phase = voice.phase.saturating_sub(offset).max(voice.target_phase);
        }
    }

    fn env_clk_code(&self, ch: usize) -> u16 {
        let word = self.env_clk[ch / 4];
        (word >> ((ch % 4) * 4)) & 0x0f
    }

    fn tick_voice_envelope(&mut self, ch: usize) {
        let bit = 1_u32 << ch;
        if self.env_ramp_down & bit != 0 {
            let interval = rampdown_interval_frames(self.voices[ch].phase_ctrl >> 16);
            let voice = &mut self.voices[ch];
            voice.ramp_frame += 1;
            if voice.ramp_frame < interval {
                return;
            }
            voice.ramp_frame = 0;
            let next = voice.edd.saturating_sub(voice.ramp_down_offset);
            voice.edd = next;
            if next == 0 {
                self.stop_channel(ch);
            }
            return;
        }
        if self.ch_env_mode & bit == 0 {
            return;
        }
        let interval = env_interval_frames(self.env_clk_code(ch));
        let voice = &mut self.voices[ch];
        voice.env_frame += 1;
        if voice.env_frame < interval {
            return;
        }
        voice.env_frame = 0;
        if voice.env_cnt > 0 {
            voice.env_cnt -= 1;
            return;
        }
        voice.env_cnt = u8::try_from(voice.env1 & 0xff).unwrap_or(0);
        if self.ch_zero_cross & bit != 0 {
            voice.flags |= VF_ENV_ZC_WAIT;
        } else {
            self.apply_envelope_step(ch);
        }
    }

    fn apply_envelope_step(&mut self, ch: usize) {
        let voice = &mut self.voices[ch];
        voice.flags &= !VF_ENV_ZC_WAIT;
        let target = u8::try_from((voice.env0 >> 8) & 0x7f).unwrap_or(0);
        let inc = u8::try_from(voice.env0 & 0x7f).unwrap_or(0);
        let negative = voice.env0 & 0x0080 != 0;
        let next = if negative {
            voice.edd.saturating_sub(inc).max(target)
        } else {
            voice.edd.saturating_add(inc).min(target)
        };
        voice.edd = next;
        if negative && next == 0 {
            self.stop_channel(ch);
            return;
        }
        if next == target {
            if self.ch_repeat_en & (1_u32 << ch) != 0 && voice.env1 & 0x0100 != 0 {
                let rp = (voice.env1 >> 9) & 0x7f;
                if rp > 0 {
                    voice.env1 = (voice.env1 & 0x01ff) | ((rp - 1) << 9);
                    return;
                }
            }
            let seq = self.alloc_seq();
            let voice = &mut self.voices[ch];
            voice.env_fetch_step = 0;
            voice.flags |= VF_ENV_NEEDS_WORD;
            voice.sequence = seq;
        }
    }

    fn step_voice_sample(&mut self, ch: usize) {
        let tone_mode = self.voices[ch].tone_mode();
        let prev_wdd = if tone_mode == 0 {
            let voice = &mut self.voices[ch];
            let prev = voice.wdd0;
            voice.wdd0 = voice.wdd;
            prev
        } else {
            let byte_addr = Voice::byte_addr(self.bank_addr, self.voices[ch].cur_waddr);
            let Some(word) = self.voices[ch].read_cached_word(byte_addr) else {
                let voice = &mut self.voices[ch];
                voice.flags |= VF_NEEDS_WORD | VF_STEP_PENDING;
                return;
            };

            let prev = self.voices[ch].wdd;
            if self.voices[ch].is_adpcm36() {
                self.step_adpcm36(ch, word);
            } else if self.voices[ch].is_adpcm() {
                self.step_ima_adpcm(ch, word);
            } else if self.voices[ch].is_16bit() {
                self.step_pcm16(ch, word);
            } else {
                self.step_pcm8(ch, word);
            }
            prev
        };

        if self.voices[ch].active() && self.voices[ch].flags & VF_ENV_ZC_WAIT != 0 {
            let prev_sign = prev_wdd >= 0x8000;
            let cur_sign = self.voices[ch].wdd >= 0x8000;
            if prev_sign != cur_sign || self.voices[ch].wdd == 0x8000 {
                self.apply_envelope_step(ch);
            }
        }
    }

    fn advance_voice_word(&mut self, ch: usize) {
        let next_waddr = self.voices[ch].cur_waddr.wrapping_add(1) & 0x003f_ffff;
        self.voices[ch].cur_waddr = next_waddr;
        let next_byte = Voice::byte_addr(self.bank_addr, next_waddr);
        if self.voices[ch].read_cached_word(next_byte).is_none() {
            let seq = self.alloc_seq();
            let voice = &mut self.voices[ch];
            voice.flags |= VF_NEEDS_WORD;
            voice.sequence = seq;
        }
    }

    fn handle_end_code(&mut self, ch: usize, keep_adpcm: bool) {
        let bit = 1_u32 << ch;
        let tone_mode = self.voices[ch].tone_mode();
        let releasing = self.voices[ch].flags & VF_TONE_RELEASING != 0;
        let already_looped = self.voices[ch].flags & VF_LOOPED_THIS_STEP != 0;

        if tone_mode == 1 || releasing || already_looped {
            if self.voices[ch].is_adpcm() {
                self.voices[ch].mode &= !MODE_ADPCM;
            }
            self.stop_channel(ch);
            return;
        }

        self.voices[ch].flags |= VF_LOOPED_THIS_STEP;

        if self.ch_tone_release & bit != 0 {
            let word_end_code = self.voices[ch].is_adpcm() || self.voices[ch].is_16bit();
            self.voices[ch].flags |= VF_TONE_RELEASING;
            if self.voices[ch].is_adpcm() && !keep_adpcm {
                self.voices[ch].mode &= !MODE_ADPCM;
            }
            if word_end_code {
                self.voices[ch].sample_shift = 0;
                self.voices[ch].a36_remaining = 0;
                self.advance_voice_word(ch);
            } else if self.voices[ch].sample_shift == 0 {
                self.voices[ch].sample_shift = 8;
            } else {
                self.voices[ch].sample_shift = 0;
                self.advance_voice_word(ch);
            }
            self.step_voice_sample(ch);
            return;
        }

        let voice = &mut self.voices[ch];
        if voice.is_adpcm() && !keep_adpcm {
            voice.mode &= !MODE_ADPCM;
        }
        voice.cur_waddr = voice.loop_addr;
        voice.sample_shift = 0;
        voice.a36_remaining = 0;
        let loop_byte = Voice::byte_addr(self.bank_addr, self.voices[ch].cur_waddr);
        if self.voices[ch].read_cached_word(loop_byte).is_some() {
            self.step_voice_sample(ch);
        } else {
            let seq = self.alloc_seq();
            let voice = &mut self.voices[ch];
            voice.flags |= VF_NEEDS_WORD | VF_STEP_PENDING;
            voice.sequence = seq;
        }
    }

    fn step_pcm8(&mut self, ch: usize, word: u16) {
        let [lo, hi] = word.to_le_bytes();
        let byte = if self.voices[ch].sample_shift == 0 {
            lo
        } else {
            hi
        };
        if byte == 0xff {
            self.handle_end_code(ch, false);
            return;
        }
        let voice = &mut self.voices[ch];
        voice.flags &= !VF_LOOPED_THIS_STEP;
        voice.wdd0 = voice.wdd;
        voice.wdd = u16::from(byte) << 8;
        if voice.sample_shift == 0 {
            voice.sample_shift = 8;
        } else {
            voice.sample_shift = 0;
            self.advance_voice_word(ch);
        }
    }

    fn step_pcm16(&mut self, ch: usize, word: u16) {
        if word == 0xffff {
            self.handle_end_code(ch, false);
            return;
        }
        let voice = &mut self.voices[ch];
        voice.flags &= !VF_LOOPED_THIS_STEP;
        voice.wdd0 = voice.wdd;
        voice.wdd = word;
        self.advance_voice_word(ch);
    }

    fn step_ima_adpcm(&mut self, ch: usize, word: u16) {
        if self.voices[ch].sample_shift == 0 && word == 0xffff {
            self.handle_end_code(ch, false);
            return;
        }
        let voice = &mut self.voices[ch];
        voice.flags &= !VF_LOOPED_THIS_STEP;
        let nibble = u8::try_from((word >> voice.sample_shift) & 0x0f).unwrap_or(0);
        let decoded = voice.adpcm.decode(nibble);
        voice.wdd0 = voice.wdd;
        voice.wdd = signed_to_u16(decoded);
        voice.sample_shift += 4;
        if voice.sample_shift >= 16 {
            voice.sample_shift = 0;
            self.advance_voice_word(ch);
        }
    }

    fn step_adpcm36(&mut self, ch: usize, mut word: u16) {
        let keep_adpcm = self.voices[ch].tone_mode() == 2;
        if self.voices[ch].sample_shift == 0 && self.voices[ch].a36_remaining == 0 {
            if word == 0xffff {
                self.handle_end_code(ch, keep_adpcm);
                return;
            }
            self.voices[ch].a36_header = word;
            self.voices[ch].a36_remaining = 8;
            self.advance_voice_word(ch);
            let next_byte = Voice::byte_addr(self.bank_addr, self.voices[ch].cur_waddr);
            let Some(next_word) = self.voices[ch].read_cached_word(next_byte) else {
                self.voices[ch].flags |= VF_NEEDS_WORD | VF_STEP_PENDING;
                return;
            };
            word = next_word;
        }
        if self.voices[ch].sample_shift == 0 && word == 0xffff {
            self.handle_end_code(ch, keep_adpcm);
            return;
        }
        let voice = &mut self.voices[ch];
        voice.flags &= !VF_LOOPED_THIS_STEP;
        let nibble = u8::try_from((word >> voice.sample_shift) & 0x0f).unwrap_or(0);
        let decoded = decode_adpcm36_nibble(voice.a36_header, voice.a36_prev, nibble);
        voice.a36_prev = decoded;
        voice.wdd0 = voice.wdd;
        voice.wdd = signed_to_u16(decoded);
        voice.sample_shift += 4;
        if voice.sample_shift >= 16 {
            voice.sample_shift = 0;
            voice.a36_remaining = voice.a36_remaining.saturating_sub(1);
            self.advance_voice_word(ch);
        }
    }

    fn update_mix(&mut self) {
        let no_interp = self.ctrl_flags & CTRL_NO_INT != 0;
        let mut voices_l = 0_i64;
        let mut voices_r = 0_i64;
        for voice in &self.voices {
            let [l, r] = voice.sample_pair(no_interp);
            voices_l += l;
            voices_r += r;
        }
        let vol_sel = usize::try_from((self.ctrl_flags >> 6) & 3).unwrap_or(0);
        let vol_div = [24_i64, 8, 2, 1][vol_sel];
        let mut sum_l = voices_l / vol_div;
        let mut sum_r = voices_r / vol_div;

        if self.ctrl_flags & CTRL_SOFT_CH == 0 {
            sum_l += i64::from(raw_i16(self.wave_in_l));
            sum_r += i64::from(raw_i16(self.wave_in_r));
        } else {
            if self.ctrl_flags & 2 != 0 {
                sum_l += i64::from(self.soft_held[0]);
            }
            if self.ctrl_flags & 1 != 0 {
                sum_r += i64::from(self.soft_held[1]);
            }
        }

        let main = i64::from(self.main_vol);
        let pre_l = sum_l * main / 127;
        let pre_r = sum_r * main / 127;
        let (out_l, sat_l) = clamp_i16(pre_l);
        let (out_r, sat_r) = clamp_i16(pre_r);
        if sat_l || sat_r {
            self.ctrl_flags |= CTRL_SATURATE;
        }
        self.wave_out = [out_l, out_r];
    }

    fn busy_mask(&self) -> u32 {
        let mut mask = 0_u32;
        for (ch, voice) in self.voices.iter().enumerate() {
            if voice.active() {
                mask |= 1_u32 << ch;
            }
        }
        mask
    }

    pub(super) fn read(&self, offset: u32) -> Option<u32> {
        if offset < 0x0600 {
            let ch = usize::try_from(offset / 0x40).ok()?;
            return self.voices[ch].read_attr(offset & 0x3c);
        }
        if (0x0800..0x0e00).contains(&offset) {
            let ch = usize::try_from((offset - 0x0800) / 0x40).ok()?;
            return self.voices[ch].read_phase((offset - 0x0800) & 0x3c);
        }
        Some(match offset {
            0x1000 => self.ch_enable & 0xffff,
            0x1400 => (self.ch_enable >> 16) & 0xff,
            0x1004 => u32::from(self.main_vol),
            0x1008 => self.ch_fiq_en & 0xffff,
            0x1408 => (self.ch_fiq_en >> 16) & 0xff,
            0x100c => self.ch_fiq_sts & 0xffff,
            0x140c => (self.ch_fiq_sts >> 16) & 0xff,
            0x1010 => u32::from(self.beat_base_cnt),
            0x1014 => u32::from(self.beat_ctrl),
            0x1018..=0x1024 => {
                u32::from(self.env_clk[usize::try_from((offset - 0x1018) / 4).ok()?])
            }
            0x1418 | 0x141c => {
                u32::from(self.env_clk[4 + usize::try_from((offset - 0x1418) / 4).ok()?])
            }
            0x1028 => self.env_ramp_down & 0xffff,
            0x1428 => (self.env_ramp_down >> 16) & 0xff,
            0x102c => self.ch_stop & 0xffff,
            0x142c => (self.ch_stop >> 16) & 0xff,
            0x1030 => self.ch_zero_cross & 0xffff,
            0x1430 => (self.ch_zero_cross >> 16) & 0xff,
            0x1034 => self.ctrl_flags,
            0x1038 => u32::from(self.compressor_ctrl),
            0x103c => self.busy_mask() & 0xffff,
            0x143c => (self.busy_mask() >> 16) & 0xff,
            0x1040 => u32::from(self.wave_in_l),
            0x1044 => u32::from(self.wave_in_r),
            0x1048 => u32::from(raw_u16(self.wave_out[0])),
            0x104c => u32::from(raw_u16(self.wave_out[1])),
            0x1050 => self.ch_repeat_en & 0xffff,
            0x1450 => (self.ch_repeat_en >> 16) & 0xff,
            0x1054 => self.ch_env_mode & 0xffff,
            0x1454 => (self.ch_env_mode >> 16) & 0xff,
            0x1058 => self.ch_tone_release & 0xffff,
            0x1458 => (self.ch_tone_release >> 16) & 0xff,
            0x105c => self.ch_env_irq_sts & 0xffff,
            0x145c => (self.ch_env_irq_sts >> 16) & 0xff,
            0x1060 => self.ch_pitch_bend & 0xffff,
            0x1460 => (self.ch_pitch_bend >> 16) & 0xff,
            0x1064 => u32::from(self.phase_soft),
            0x1068 => u32::from(self.attack_release),
            0x106c => u32::from(self.eq_cutoff[0]),
            0x1070 => u32::from(self.eq_cutoff[1]),
            0x1074 => u32::from(self.eq_gain[0]),
            0x1078 => u32::from(self.eq_gain[1]),
            0x107c => u32::from(self.bank_addr),
            0x1080 => u32::from(self.soft_base_lo),
            0x1084 => u32::from(self.soft_base_hi),
            0x1088 => self.soft_ctrl,
            0x1474 => u32::from(self.dac_mode_ctrl1),
            _ => return None,
        })
    }

    pub(super) fn write(&mut self, offset: u32, value: u32, driven: u32) -> bool {
        if offset < 0x0600 {
            let Ok(ch) = usize::try_from(offset / 0x40) else {
                return false;
            };
            if !self.voices[ch].write_attr(offset & 0x3c, value) {
                return false;
            }
            self.update_mix();
            return true;
        }
        if (0x0800..0x0e00).contains(&offset) {
            let Ok(ch) = usize::try_from((offset - 0x0800) / 0x40) else {
                return false;
            };
            return self.voices[ch].write_phase((offset - 0x0800) & 0x3c, value);
        }
        match offset {
            0x1000 => self.write_ch_enable(0, value & 0xffff),
            0x1400 => self.write_ch_enable(16, value & 0xff),
            0x1004 => self.main_vol = u8::try_from(value & 0x7f).unwrap_or(0),
            0x1008 => self.ch_fiq_en = (self.ch_fiq_en & 0x00ff_0000) | (value & 0xffff),
            0x1408 => self.ch_fiq_en = (self.ch_fiq_en & 0xffff) | ((value & 0xff) << 16),
            0x100c => self.ch_fiq_sts &= !(driven & 0xffff),
            0x140c => self.ch_fiq_sts &= !((driven & 0xff) << 16),
            0x1010 => {
                self.beat_base_cnt = low16(value & 0x07ff);
                self.beat_base_cur = self.beat_base_cnt;
            }
            0x1014 => self.write_beat_ctrl(value, driven),
            0x1018..=0x1024 => {
                let idx = usize::try_from((offset - 0x1018) / 4).unwrap_or(0);
                self.env_clk[idx] = low16(value);
            }
            0x1418 | 0x141c => {
                let idx = 4 + usize::try_from((offset - 0x1418) / 4).unwrap_or(0);
                self.env_clk[idx] = low16(value);
            }
            0x1028 => self.env_ramp_down = (self.env_ramp_down & 0x00ff_0000) | (value & 0xffff),
            0x1428 => self.env_ramp_down = (self.env_ramp_down & 0xffff) | ((value & 0xff) << 16),
            0x102c => self.ch_stop &= !(driven & 0xffff),
            0x142c => self.ch_stop &= !((driven & 0xff) << 16),
            0x1030 => self.ch_zero_cross = (self.ch_zero_cross & 0x00ff_0000) | (value & 0xffff),
            0x1430 => self.ch_zero_cross = (self.ch_zero_cross & 0xffff) | ((value & 0xff) << 16),
            0x1034 => self.write_ctrl_flags(value, driven),
            0x1038 => self.compressor_ctrl = low16(value),
            0x1040 => self.write_wave_in_l(value),
            0x1044 => self.write_wave_in_r(value),
            0x1050 => self.ch_repeat_en = (self.ch_repeat_en & 0x00ff_0000) | (value & 0xffff),
            0x1450 => self.ch_repeat_en = (self.ch_repeat_en & 0xffff) | ((value & 0xff) << 16),
            0x1054 => self.ch_env_mode = (self.ch_env_mode & 0x00ff_0000) | (value & 0xffff),
            0x1454 => self.ch_env_mode = (self.ch_env_mode & 0xffff) | ((value & 0xff) << 16),
            0x1058 => {
                self.ch_tone_release = (self.ch_tone_release & 0x00ff_0000) | (value & 0xffff);
            }
            0x1458 => {
                self.ch_tone_release = (self.ch_tone_release & 0xffff) | ((value & 0xff) << 16);
            }
            0x105c => self.ch_env_irq_sts &= !(driven & 0xffff),
            0x145c => self.ch_env_irq_sts &= !((driven & 0xff) << 16),
            0x1060 => self.ch_pitch_bend = (self.ch_pitch_bend & 0x00ff_0000) | (value & 0xffff),
            0x1460 => self.ch_pitch_bend = (self.ch_pitch_bend & 0xffff) | ((value & 0xff) << 16),
            0x1064 => self.phase_soft = low16(value),
            0x1068 => self.attack_release = low16(value),
            0x106c => self.eq_cutoff[0] = low16(value & 0x7f7f),
            0x1070 => self.eq_cutoff[1] = low16(value & 0x7f7f),
            0x1074 => self.eq_gain[0] = low16(value & 0x7f7f),
            0x1078 => self.eq_gain[1] = low16(value & 0x7f7f),
            0x107c => self.bank_addr = low16(value & 0x01ff),
            0x1080 => {
                self.soft_base_lo = low16(value);
                self.dma_state |= DMA_CONFIGURED | DMA_BASE_WRITTEN;
                self.restart_dma();
            }
            0x1084 => {
                self.soft_base_hi = low16(value);
                self.dma_state |= DMA_CONFIGURED | DMA_BASE_WRITTEN;
                self.restart_dma();
            }
            0x1088 => self.write_soft_ctrl(value, driven),
            0x1474 => self.dac_mode_ctrl1 = u8::try_from(value & 3).unwrap_or(0),
            _ => return false,
        }
        self.update_mix();
        true
    }

    fn write_ch_enable(&mut self, base: usize, bits: u32) {
        let count = if base == 0 { 16 } else { 8 };
        for i in 0..count {
            let ch = base + i;
            let mask = 1_u32 << ch;
            let was = self.ch_enable & mask != 0;
            let now = bits & (1_u32 << i) != 0;
            if !was && now {
                if self.ch_stop & mask == 0 {
                    let seq = self.alloc_seq();
                    self.ch_enable |= mask;
                    self.voices[ch].start(seq);
                }
            } else if was && !now {
                self.stop_channel(ch);
            }
        }
    }

    fn write_beat_ctrl(&mut self, value: u32, driven: u32) {
        let mut status = u32::from(self.beat_ctrl) & BEAT_IRQ_STS;
        if driven & BEAT_IRQ_STS != 0 || value & BEAT_IRQ_EN == 0 {
            status = 0;
        }
        self.beat_ctrl = low16((value & (BEAT_IRQ_EN | BEAT_CNT_MASK)) | status);
    }

    fn write_ctrl_flags(&mut self, value: u32, driven: u32) {
        let old_soft = self.ctrl_flags & CTRL_SOFT_CH != 0;
        let sticky = (self.ctrl_flags & (CTRL_SATURATE | CTRL_FOF)) & !driven;
        self.ctrl_flags = (value & CTRL_STORED_MASK) | sticky;
        let new_soft = self.ctrl_flags & CTRL_SOFT_CH != 0;
        if driven & CTRL_INIT != 0 || (!old_soft && new_soft) {
            self.restart_dma();
            self.soft_held = [0, 0];
            if !new_soft {
                self.dma_state &= !DMA_CONFIGURED;
            }
        }
    }

    fn write_wave_in_l(&mut self, value: u32) {
        let word = low16(value);
        self.wave_in_l = word;
        if self.ctrl_flags & CTRL_SOFT_CH != 0 && self.dma_state & DMA_CONFIGURED == 0 {
            let sample = raw_i16(word);
            if !self.fifo.push([sample, sample]) {
                self.ctrl_flags |= CTRL_FOF;
            }
        }
    }

    fn write_wave_in_r(&mut self, value: u32) {
        let word = low16(value);
        self.wave_in_r = word;
        if self.ctrl_flags & CTRL_SOFT_CH != 0 && self.dma_state & DMA_CONFIGURED == 0 {
            self.fifo_threshold = u8::try_from((value & 0x1f).min(16)).unwrap_or(16);
        }
    }

    fn write_soft_ctrl(&mut self, value: u32, driven: u32) {
        let old_geom = self.soft_ctrl & 7;
        let status = (self.soft_ctrl & SOFT_IRQ_STS) & !driven;
        self.soft_ctrl = (value & SOFT_STORED_MASK) | status;
        if self.soft_ctrl & 7 != old_geom {
            self.restart_dma();
        }
    }
}

impl Spg290 {
    /// Current stereo DAC output pair `[left, right]` after mixing, volume
    /// scaling, saturation, and output mute gating.
    #[must_use]
    pub fn audio_output(&self) -> [i16; 2] {
        self.audio.output()
    }

    /// Next physical aligned SDRAM read requested by SPU audio DMA or an
    /// active voice. A gated clock or disabled memory hides requests without
    /// cancelling a held transfer.
    #[must_use]
    pub fn spu_request(&self) -> Option<SpuRequest> {
        if self.clocks[0x3c / 4] == 3 && self.memory_enabled() {
            self.audio.pending_request()
        } else {
            None
        }
    }

    /// Validate a held SPU bus transfer before committing its reply, including
    /// across SPU reset, channel stop, or DMA restart. A full `Reset::System`
    /// resets the entire chip (including sequence numbering) and callers must
    /// discard held grants on `Reset::System`.
    #[must_use]
    pub fn spu_owns(&self, request: SpuRequest) -> bool {
        self.clocks[0x3c / 4] & 2 != 0 && self.audio.owns(request)
    }

    /// Deliver one completed SDRAM word read (or `None` on a bus error) to the
    /// SPU. Stale or gated replies are ignored.
    pub fn spu_reply(&mut self, request: SpuRequest, value: Option<u32>) {
        if self.clocks[0x3c / 4] == 3 && self.memory_enabled() {
            self.audio.reply(request, value);
        }
    }
}
