// SPDX-License-Identifier: MPL-2.0
//! Portable `Pod` state snapshot and validation for the SPG290A
//! system-on-chip (`SPG2` v1, registered in `schemas/shared.lock`). Large internal RAMs (PPU
//! palettes/sprites/tables, active PPU line scratch, 8051 CD DSP RAM, and
//! active CD staged DMA frame) live in four separate memory blocks while all
//! registers, clocks, fractional phases, SPU voices, FIFO and continuations
//! live in [`Snapshot`].

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use top_ima_adpcm::Decoder as ImaDecoder;
use top_state::{Pod, StateError};

use crate::audio::{Audio, CHANNELS, Fifo, SPU_FRAME_DIVIDER, SpuRequest, SpuTarget, Voice};
use crate::cd::{
    Cd, CdRequest, DriveStatus, MAX_FRAME_BYTES, PendingBridge, ServoCommand, StagedFrame,
    StreamState,
};
use crate::timer::{Timer, Watchdog};
use crate::video::layers::{
    Attribute, Format, Frame, Latches, Layers, Order, PpuRequest, Screen, Source, Span, Transfer,
};
use crate::video::{
    Buffer, Buffers, Field, Interrupts as VideoIrq, Parity, Ppu, Raster, Reader, Tv, Video,
};
use crate::{Interrupts, Pins, Reset, Spg290, TICKS_PER_SECOND};

/// PPU internal RAM block size: descriptors (4 KiB) + palette (4 KiB) +
/// movement (2 KiB) + scale (2 KiB).
pub const PPU_RAM_BYTES: usize = (512 * 2 + 1024 + 512 + 512) * 4;
/// PPU mid-frame scratch block size: latched sprite descriptors (4 KiB) +
/// 640-pixel RGB565 line buffer (2,560 B).
pub const PPU_FRAME_BYTES: usize = (512 * 2 + 640) * 4;
/// CD servo 8051 DSP program RAM block size: 65,536 × 32-bit LE words
/// (24-bit values; zero means absent).
pub const CD_DSP_RAM_BYTES: usize = 65_536 * 4;
/// CD DMA staged frame block size (`MAX_FRAME_BYTES = 2,448`).
pub const CD_STAGED_BYTES: usize = MAX_FRAME_BYTES;

/// `Pod` encoding of [`PpuRequest`] for board arbiter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct PpuRequestState {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub data: Option<u32>,
    #[id(3)]
    pub sequence: u64,
}

#[allow(clippy::derivable_impls)]
impl Default for PpuRequestState {
    fn default() -> Self {
        Self {
            address: 0,
            data: None,
            sequence: 0,
        }
    }
}

impl PpuRequestState {
    #[must_use]
    pub const fn from_request(req: PpuRequest) -> Self {
        Self {
            address: req.address,
            data: req.data,
            sequence: req.sequence,
        }
    }

    #[must_use]
    pub const fn to_request(self) -> PpuRequest {
        PpuRequest {
            address: self.address,
            data: self.data,
            sequence: self.sequence,
        }
    }
}

/// `Pod` encoding of [`SpuRequest`] for board arbiter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct SpuRequestState {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub target_tag: u8,
    #[id(3)]
    pub channel: u8,
    #[id(4)]
    pub sequence: u64,
}

#[allow(clippy::derivable_impls)]
impl Default for SpuRequestState {
    fn default() -> Self {
        Self {
            address: 0,
            target_tag: 0,
            channel: 0,
            sequence: 0,
        }
    }
}

impl SpuRequestState {
    #[must_use]
    pub const fn from_request(req: SpuRequest) -> Self {
        let (target_tag, channel) = match req.target {
            SpuTarget::Dma => (0, 0),
            SpuTarget::Voice(ch) => (1, ch),
            SpuTarget::Envelope(ch) => (2, ch),
        };
        Self {
            address: req.address,
            target_tag,
            channel,
            sequence: req.sequence,
        }
    }

    /// # Errors
    /// Rejects unknown targets or out-of-range voice channels.
    pub const fn to_request(self) -> Result<SpuRequest, StateError> {
        let target = match self.target_tag {
            0 if self.channel == 0 => SpuTarget::Dma,
            1 if self.channel < 24 => SpuTarget::Voice(self.channel),
            2 if self.channel < 24 => SpuTarget::Envelope(self.channel),
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(SpuRequest {
            address: self.address,
            target,
            sequence: self.sequence,
        })
    }
}

/// `Pod` encoding of [`CdRequest`] for board arbiter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct CdRequestState {
    #[id(1)]
    pub address: u32,
    #[id(2)]
    pub data: u32,
    #[id(3)]
    pub mask: u32,
    #[id(4)]
    pub sequence: u64,
}

#[allow(clippy::derivable_impls)]
impl Default for CdRequestState {
    fn default() -> Self {
        Self {
            address: 0,
            data: 0,
            mask: 0,
            sequence: 0,
        }
    }
}

impl CdRequestState {
    #[must_use]
    pub const fn from_request(req: CdRequest) -> Self {
        Self {
            address: req.address,
            data: req.data,
            mask: req.mask,
            sequence: req.sequence,
        }
    }

    /// # Errors
    /// Rejects zero sequence numbers.
    pub const fn to_request(self) -> Result<CdRequest, StateError> {
        if self.sequence == 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(CdRequest {
            address: self.address,
            data: self.data,
            mask: self.mask,
            sequence: self.sequence,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct TimerState {
    #[id(1)]
    ctrl: u32,
    #[id(2)]
    mode: u32,
    #[id(3)]
    preload: u32,
    #[id(4)]
    compare: u32,
    #[id(5)]
    count: u32,
    #[id(6)]
    pin: bool,
    #[id(7)]
    out: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct WatchdogState {
    #[id(1)]
    enabled: bool,
    #[id(2)]
    period: u32,
    #[id(3)]
    count: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct PinsState {
    #[id(1)]
    tft: [u32; 4],
    #[id(2)]
    tft_input: u32,
    #[id(3)]
    csi: u32,
    #[id(4)]
    pull: u32,
    #[id(5)]
    input: u32,
    #[id(6)]
    edges: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct InterruptsState {
    #[id(1)]
    external: u64,
    #[id(2)]
    group: u32,
    #[id(3)]
    ranks: [u32; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BufferState {
    #[id(1)]
    slot: u32,
    #[id(2)]
    base: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct FieldState {
    #[id(1)]
    mode: u32,
    #[id(2)]
    fade: u32,
    #[id(3)]
    parity: u8,
    #[id(4)]
    buffer: Option<BufferState>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct RasterState {
    #[id(1)]
    clock: u32,
    #[id(2)]
    line: u32,
    #[id(3)]
    clocks: u32,
    #[id(4)]
    last: u32,
    #[id(5)]
    divider: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct VideoIrqState {
    #[id(1)]
    enable: u32,
    #[id(2)]
    flags: u32,
    #[id(3)]
    x: u32,
    #[id(4)]
    y: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct SpanState {
    #[id(1)]
    x: u32,
    #[id(2)]
    end: u32,
    #[id(3)]
    skip: u32,
    #[id(4)]
    gain: u32,
    #[id(5)]
    scroll: u32,
    #[id(6)]
    wrap: u32,
    #[id(7)]
    y: u32,
    #[id(8)]
    attr: u32,
    #[id(9)]
    format_tag: u8,
    #[id(10)]
    format_bits: u8,
    #[id(11)]
    blend: Option<u32>,
    #[id(12)]
    base: u32,
    #[id(13)]
    source_is_sprite: bool,
    #[id(14)]
    source_word: u32,
    #[id(15)]
    bitmap: bool,
    #[id(16)]
    wallpaper: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct LatchWord {
    #[id(1)]
    addr: u32,
    #[id(2)]
    value: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct FrameState {
    #[id(1)]
    target: BufferState,
    #[id(2)]
    width: u32,
    #[id(3)]
    height: u32,
    #[id(4)]
    line: u32,
    #[id(5)]
    planes: [Option<SpanState>; 3],
    #[id(6)]
    sprite_base: u32,
    #[id(7)]
    centred: bool,
    #[id(8)]
    slots: u16,
    #[id(9)]
    cursor: u16,
    #[id(10)]
    key: u32,
    #[id(11)]
    subtract: bool,
    #[id(12)]
    span: Option<SpanState>,
    #[id(13)]
    latch_table: Option<LatchWord>,
    #[id(14)]
    latch_pattern: [Option<LatchWord>; 2],
    #[id(15)]
    output: u32,
    #[id(16)]
    pending_tag: u8,
    #[id(17)]
    pending_addr: u32,
    #[id(18)]
    pending_value: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct VideoState {
    #[id(1)]
    ppu_ports: [u32; 53],
    #[id(2)]
    ppu_frame: Option<FrameState>,
    #[id(3)]
    ppu_mode: u32,
    #[id(4)]
    ppu_bases: [u32; 3],
    #[id(5)]
    ppu_extra: u32,
    #[id(6)]
    ppu_irq: VideoIrqState,
    #[id(7)]
    ppu_raster: Option<RasterState>,
    #[id(8)]
    sequence: u64,
    #[id(9)]
    tv_mode: u32,
    #[id(10)]
    tv_fade: u32,
    #[id(11)]
    tv_irq: VideoIrqState,
    #[id(12)]
    tv_active_field: Option<FieldState>,
    #[id(13)]
    tv_active_raster: Option<RasterState>,
    #[id(14)]
    tv_reader_request: Option<u32>,
    #[id(15)]
    tv_reader_next: Option<u32>,
    #[id(16)]
    tv_reader_pair: Option<u32>,
    #[id(17)]
    buf_bases: [u32; 3],
    #[id(18)]
    buf_text: [u32; 3],
    #[id(19)]
    buf_routing: u32,
    #[id(20)]
    buf_p2t: u32,
    #[id(21)]
    buf_producer: u32,
    #[id(22)]
    buf_display: u32,
    #[id(23)]
    buf_ready: bool,
    #[id(24)]
    buf_frames: u32,
    #[id(25)]
    buf_fields: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct VoiceState {
    #[id(1)]
    waddr: u32,
    #[id(2)]
    loop_addr: u32,
    #[id(3)]
    mode: u16,
    #[id(4)]
    pan: u8,
    #[id(5)]
    volume: u8,
    #[id(6)]
    env0: u16,
    #[id(7)]
    env_cnt: u8,
    #[id(8)]
    edd: u8,
    #[id(9)]
    env1: u16,
    #[id(10)]
    env_addr_hi: u16,
    #[id(11)]
    env_addr_lo: u16,
    #[id(12)]
    wdd0: u16,
    #[id(13)]
    ramp_down_offset: u8,
    #[id(14)]
    ea_offset: u16,
    #[id(15)]
    wdd: u16,
    #[id(16)]
    adpcm_sel: u16,
    #[id(17)]
    phase: u32,
    #[id(18)]
    phase_acc: u32,
    #[id(19)]
    target_phase: u32,
    #[id(20)]
    phase_ctrl: u32,
    #[id(21)]
    flags: u8,
    #[id(22)]
    cur_waddr: u32,
    #[id(23)]
    sample_shift: u8,
    #[id(24)]
    word_cache_addr: u32,
    #[id(25)]
    word_cache_data: u32,
    #[id(26)]
    adpcm_sample: i16,
    #[id(27)]
    adpcm_index: u8,
    #[id(28)]
    a36_header: u16,
    #[id(29)]
    a36_remaining: u8,
    #[id(30)]
    a36_prev: i16,
    #[id(31)]
    env_frame: u32,
    #[id(32)]
    ramp_frame: u32,
    #[id(33)]
    pitch_frame: u32,
    #[id(34)]
    env_fetch_step: u8,
    #[id(35)]
    env_pending_word0: u16,
    #[id(36)]
    sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct AudioState {
    #[id(1)]
    voices: [VoiceState; CHANNELS],
    #[id(2)]
    ch_enable: u32,
    #[id(3)]
    main_vol: u8,
    #[id(4)]
    ch_fiq_en: u32,
    #[id(5)]
    ch_fiq_sts: u32,
    #[id(6)]
    beat_base_cnt: u16,
    #[id(7)]
    beat_base_cur: u16,
    #[id(8)]
    beat_ctrl: u16,
    #[id(9)]
    beat_subframe: u8,
    #[id(10)]
    env_clk: [u16; 6],
    #[id(11)]
    env_ramp_down: u32,
    #[id(12)]
    ch_stop: u32,
    #[id(13)]
    ch_zero_cross: u32,
    #[id(14)]
    ctrl_flags: u32,
    #[id(15)]
    compressor_ctrl: u16,
    #[id(16)]
    wave_in_l: u16,
    #[id(17)]
    wave_in_r: u16,
    #[id(18)]
    wave_out: [i16; 2],
    #[id(19)]
    ch_repeat_en: u32,
    #[id(20)]
    ch_env_mode: u32,
    #[id(21)]
    ch_tone_release: u32,
    #[id(22)]
    ch_env_irq_sts: u32,
    #[id(23)]
    ch_pitch_bend: u32,
    #[id(24)]
    phase_soft: u16,
    #[id(25)]
    attack_release: u16,
    #[id(26)]
    eq_cutoff: [u16; 2],
    #[id(27)]
    eq_gain: [u16; 2],
    #[id(28)]
    bank_addr: u16,
    #[id(29)]
    soft_base_lo: u16,
    #[id(30)]
    soft_base_hi: u16,
    #[id(31)]
    soft_ctrl: u32,
    #[id(32)]
    dac_mode_ctrl1: u8,
    #[id(33)]
    miu_base: u32,
    #[id(34)]
    frame_div: u32,
    #[id(35)]
    soft_div: u32,
    #[id(36)]
    fifo_entries: [[i16; 2]; 16],
    #[id(37)]
    fifo_head: u8,
    #[id(38)]
    fifo_len: u8,
    #[id(39)]
    fifo_threshold: u8,
    #[id(40)]
    soft_held: [i16; 2],
    #[id(41)]
    dma_state: u8,
    #[id(42)]
    dma_offset: u32,
    #[id(43)]
    consumed_bytes: u32,
    #[id(44)]
    dma_pending_left: i16,
    #[id(45)]
    dma_sequence: u64,
    #[id(46)]
    next_seq: u64,
    #[id(47)]
    next_voice_fetch: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BridgeState {
    #[id(1)]
    is_read: bool,
    #[id(2)]
    addr: u16,
    #[id(3)]
    data: u8,
    #[id(4)]
    remaining_clocks: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct ServoCommandState {
    #[id(1)]
    tag: u8,
    #[id(2)]
    arg: i32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct StagedMeta {
    #[id(1)]
    len: u16,
    #[id(2)]
    cursor: u16,
    #[id(3)]
    sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct CdState {
    #[id(1)]
    if51_config: u8,
    #[id(2)]
    if51_addr: u16,
    #[id(3)]
    if51_data: u8,
    #[id(4)]
    pending_bridge: Option<BridgeState>,
    #[id(5)]
    speed: u8,
    #[id(6)]
    skip_count: u16,
    #[id(7)]
    dsp_reply: u16,
    #[id(8)]
    dsp_regs: [u8; 10],
    #[id(9)]
    lfsr: u32,
    #[id(10)]
    q_subchannel: [u8; 12],
    #[id(11)]
    flags: u8,
    #[id(12)]
    dsp_config: u32,
    #[id(13)]
    dsp_control: u32,
    #[id(14)]
    seek_mm: u8,
    #[id(15)]
    seek_ss: u8,
    #[id(16)]
    seek_ff: u8,
    #[id(17)]
    dsp_status: u32,
    #[id(18)]
    buf_btm: u32,
    #[id(19)]
    buf_top: u32,
    #[id(20)]
    write_ptr: u32,
    #[id(21)]
    frame_size: u16,
    #[id(22)]
    frame_cnt: u16,
    #[id(23)]
    irq_mask: u32,
    #[id(24)]
    irq_sts: u32,
    #[id(25)]
    aux_ctrl: u32,
    #[id(26)]
    miu_base: u32,
    #[id(27)]
    drive: u8,
    #[id(28)]
    stream_tag: u8,
    #[id(29)]
    stream_target: u32,
    #[id(30)]
    batch_remaining: Option<u8>,
    #[id(31)]
    staged: Option<StagedMeta>,
    #[id(32)]
    dma_seq: u64,
    #[id(33)]
    commands: [Option<ServoCommandState>; 8],
    #[id(34)]
    cmd_head: u8,
    #[id(35)]
    cmd_len: u8,
}

/// Complete scalar state of [`Spg290`], paired with its four internal memory
/// blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Snapshot {
    #[id(1)]
    clocks: [u32; 59],
    #[id(2)]
    cpu_phase: u64,
    #[id(3)]
    pclk_phase: u64,
    #[id(4)]
    slow_phase: u64,
    #[id(5)]
    ahb_count: u32,
    #[id(6)]
    timer_count: u32,
    #[id(7)]
    timers: [TimerState; 6],
    #[id(8)]
    watchdog: WatchdogState,
    #[id(9)]
    reset: u8,
    #[id(10)]
    pins: PinsState,
    #[id(11)]
    interrupts: InterruptsState,
    #[id(12)]
    video: VideoState,
    #[id(13)]
    audio: AudioState,
    #[id(14)]
    cd: CdState,
}

#[allow(clippy::derivable_impls)]
impl Default for BufferState {
    fn default() -> Self {
        Self { slot: 0, base: 0 }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for FieldState {
    fn default() -> Self {
        Self {
            mode: 0,
            fade: 0,
            parity: 0,
            buffer: None,
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for RasterState {
    fn default() -> Self {
        Self {
            clock: 0,
            line: 0,
            clocks: 0,
            last: 0,
            divider: 0,
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for SpanState {
    fn default() -> Self {
        Self {
            x: 0,
            end: 0,
            skip: 0,
            gain: 0,
            scroll: 0,
            wrap: 0,
            y: 0,
            attr: 0,
            format_tag: 0,
            format_bits: 0,
            blend: None,
            base: 0,
            source_is_sprite: false,
            source_word: 0,
            bitmap: false,
            wallpaper: false,
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for LatchWord {
    fn default() -> Self {
        Self { addr: 0, value: 0 }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for FrameState {
    fn default() -> Self {
        Self {
            target: BufferState::default(),
            width: 0,
            height: 0,
            line: 0,
            planes: [None; 3],
            sprite_base: 0,
            centred: false,
            slots: 0,
            cursor: 0,
            key: 0,
            subtract: false,
            span: None,
            latch_table: None,
            latch_pattern: [None; 2],
            output: 0,
            pending_tag: 0,
            pending_addr: 0,
            pending_value: 0,
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for BridgeState {
    fn default() -> Self {
        Self {
            is_read: false,
            addr: 0,
            data: 0,
            remaining_clocks: 0,
        }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for ServoCommandState {
    fn default() -> Self {
        Self { tag: 0, arg: 0 }
    }
}

#[allow(clippy::derivable_impls)]
impl Default for StagedMeta {
    fn default() -> Self {
        Self {
            len: 0,
            cursor: 0,
            sequence: 0,
        }
    }
}

impl Snapshot {
    /// Drive status latched in the CD block of this snapshot.
    ///
    /// # Errors
    /// Rejects unknown drive status encodings.
    pub const fn cd_drive_status(&self) -> Result<DriveStatus, StateError> {
        decode_drive_status(self.cd.drive)
    }
}

const fn encode_parity(parity: Parity) -> u8 {
    match parity {
        Parity::Progressive => 0,
        Parity::Even => 1,
        Parity::Odd => 2,
    }
}

const fn decode_parity(raw: u8) -> Result<Parity, StateError> {
    match raw {
        0 => Ok(Parity::Progressive),
        1 => Ok(Parity::Even),
        2 => Ok(Parity::Odd),
        _ => Err(StateError::InvalidScalar),
    }
}

const fn encode_drive_status(status: DriveStatus) -> u8 {
    match status {
        DriveStatus::LidOpen => 0,
        DriveStatus::NoDisc => 1,
        DriveStatus::SpinningUp => 2,
        DriveStatus::Seeking => 3,
        DriveStatus::Ready => 4,
    }
}

const fn decode_drive_status(raw: u8) -> Result<DriveStatus, StateError> {
    match raw {
        0 => Ok(DriveStatus::LidOpen),
        1 => Ok(DriveStatus::NoDisc),
        2 => Ok(DriveStatus::SpinningUp),
        3 => Ok(DriveStatus::Seeking),
        4 => Ok(DriveStatus::Ready),
        _ => Err(StateError::InvalidScalar),
    }
}

fn encode_span(s: Span) -> SpanState {
    let (format_tag, format_bits) = match s.format {
        Format::Indexed(bits) => (0, u8::try_from(bits).unwrap_or(0)),
        Format::Rgb555 => (1, 0),
        Format::Rgb565 => (2, 0),
    };
    let (source_is_sprite, source_word, bitmap, wallpaper) = match s.source {
        Source::Text {
            table,
            bitmap,
            wallpaper,
        } => (false, table, bitmap, wallpaper),
        Source::Sprite(id) => (true, id, false, false),
    };
    SpanState {
        x: s.x,
        end: s.end,
        skip: s.skip,
        gain: s.gain,
        scroll: s.scroll,
        wrap: s.wrap,
        y: s.y,
        attr: s.attr.0,
        format_tag,
        format_bits,
        blend: s.blend,
        base: s.base,
        source_is_sprite,
        source_word,
        bitmap,
        wallpaper,
    }
}

fn decode_span(s: SpanState) -> Result<Span, StateError> {
    if s.x > s.end
        || s.end > 640
        || s.skip > 2_048
        || s.scroll > 2_047
        || !matches!(s.wrap, 511 | 1023)
        || s.y >= 512
        || s.blend.is_some_and(|level| level > 63)
    {
        return Err(StateError::InvalidScalar);
    }
    if s.source_is_sprite {
        if s.gain != 128 || s.source_word > 0xffff {
            return Err(StateError::InvalidScalar);
        }
    } else if !(1..=511).contains(&s.gain) {
        return Err(StateError::InvalidScalar);
    }
    let format = match s.format_tag {
        0 if matches!(s.format_bits, 2 | 4 | 6 | 8) => Format::Indexed(u32::from(s.format_bits)),
        1 if s.format_bits == 0 => Format::Rgb555,
        2 if s.format_bits == 0 => Format::Rgb565,
        _ => return Err(StateError::InvalidScalar),
    };
    let source = if s.source_is_sprite {
        Source::Sprite(s.source_word)
    } else {
        Source::Text {
            table: s.source_word,
            bitmap: s.bitmap,
            wallpaper: s.wallpaper,
        }
    };
    Ok(Span {
        x: s.x,
        end: s.end,
        skip: s.skip,
        gain: s.gain,
        scroll: s.scroll,
        wrap: s.wrap,
        y: s.y,
        attr: Attribute(s.attr),
        format,
        blend: s.blend,
        base: s.base,
        source,
    })
}

fn encode_raster(r: Raster) -> RasterState {
    RasterState {
        clock: r.clock,
        line: r.line,
        clocks: r.clocks,
        last: r.last,
        divider: r.divider,
    }
}

fn decode_raster(s: RasterState) -> Result<Raster, StateError> {
    if !matches!(s.clocks, 1716 | 1728)
        || s.clock >= s.clocks
        || !matches!(s.divider, 2 | 4)
        || s.line > s.last
        || (s.line == s.last && s.clock >= s.clocks / 2)
        || s.last > 2048
    {
        return Err(StateError::InvalidScalar);
    }
    Ok(Raster {
        clock: s.clock,
        line: s.line,
        clocks: s.clocks,
        last: s.last,
        divider: s.divider,
    })
}

fn encode_video(v: &Video) -> VideoState {
    let ppu_frame = v.ppu.frame.as_ref().map(|f| {
        let (pending_tag, pending_addr, pending_value) = match f.pending {
            Transfer::Table(a) => (0, a, 0),
            Transfer::Pattern(a) => (1, a, 0),
            Transfer::Store(a, val) => (2, a, val),
            Transfer::Invalid => (3, 0, 0),
        };
        FrameState {
            target: BufferState {
                slot: f.target.slot,
                base: f.target.base,
            },
            width: f.screen.width,
            height: f.screen.height,
            line: f.screen.line,
            planes: f.order.planes.map(|p| p.map(encode_span)),
            sprite_base: f.order.sprite_base,
            centred: f.order.centred,
            slots: u16::try_from(f.order.slots).unwrap_or(3),
            cursor: u16::try_from(f.order.cursor).unwrap_or(0),
            key: f.order.key,
            subtract: f.order.subtract,
            span: f.span.map(encode_span),
            latch_table: f
                .latches
                .table
                .map(|(addr, value)| LatchWord { addr, value }),
            latch_pattern: f
                .latches
                .pattern
                .map(|p| p.map(|(addr, value)| LatchWord { addr, value })),
            output: f.output,
            pending_tag,
            pending_addr,
            pending_value,
        }
    });
    let (tv_active_field, tv_active_raster) = match v.tv.active {
        Some((field, raster)) => (
            Some(FieldState {
                mode: field.mode,
                fade: field.fade,
                parity: encode_parity(field.parity),
                buffer: field.buffer.map(|b| BufferState {
                    slot: b.slot,
                    base: b.base,
                }),
            }),
            Some(encode_raster(raster)),
        ),
        None => (None, None),
    };
    VideoState {
        ppu_ports: v.ppu.layers.ports,
        ppu_frame,
        ppu_mode: v.ppu.mode,
        ppu_bases: v.ppu.bases,
        ppu_extra: v.ppu.extra,
        ppu_irq: VideoIrqState {
            enable: v.ppu.irq.enable,
            flags: v.ppu.irq.flags,
            x: v.ppu.irq.x,
            y: v.ppu.irq.y,
        },
        ppu_raster: v.ppu.raster.map(encode_raster),
        sequence: v.sequence,
        tv_mode: v.tv.mode,
        tv_fade: v.tv.fade,
        tv_irq: VideoIrqState {
            enable: v.tv.irq.enable,
            flags: v.tv.irq.flags,
            x: v.tv.irq.x,
            y: v.tv.irq.y,
        },
        tv_active_field,
        tv_active_raster,
        tv_reader_request: v.tv.reader.request,
        tv_reader_next: v.tv.reader.next,
        tv_reader_pair: v.tv.reader.pair,
        buf_bases: v.buffers.bases,
        buf_text: v.buffers.text,
        buf_routing: v.buffers.routing,
        buf_p2t: v.buffers.p2t,
        buf_producer: v.buffers.producer,
        buf_display: v.buffers.display,
        buf_ready: v.buffers.ready,
        buf_frames: v.buffers.frames,
        buf_fields: v.buffers.fields,
    }
}

fn validate_video(s: &VideoState) -> Result<(), StateError> {
    if s.tv_active_field.is_some() != s.tv_active_raster.is_some()
        || !Layers::ports_valid(&s.ppu_ports)
        || s.ppu_mode & !0x1003 != 0
        || s.ppu_extra > 1023
        || s.ppu_irq.enable > 7
        || s.ppu_irq.flags > 7
        || s.ppu_irq.x > 1023
        || s.ppu_irq.y > 1023
        || s.tv_mode & !0x1fcf != 0
        || s.tv_fade > 255
        || s.tv_irq.enable > 7
        || s.tv_irq.flags > 7
        || s.tv_irq.x > 1023
        || s.tv_irq.y > 1023
        || s.buf_text.iter().any(|&t| t > 3)
        || s.buf_routing & !0xf0 != 0
        || s.buf_p2t > 7
        || s.buf_frames > 15
        || s.buf_fields > 255
        || s.buf_producer > 3
        || s.buf_display > 3
        || s.buf_bases.iter().any(|&base| base & !0x00ff_ff00 != 0)
    {
        return Err(StateError::InvalidScalar);
    }
    if let (Some(f), Some(r)) = (s.tv_active_field, s.tv_active_raster) {
        if f.mode & !0x1fcf != 0 || f.fade > 255 {
            return Err(StateError::InvalidScalar);
        }
        let _ = decode_parity(f.parity)?;
        let _ = decode_raster(r)?;
        if let Some(buf) = f.buffer
            && (buf.slot > 3 || buf.base & !0x00ff_ff00 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
    }
    if let Some(r) = s.ppu_raster {
        let _ = decode_raster(r)?;
    }
    if let Some(f) = &s.ppu_frame {
        if f.target.slot > 3
            || !matches!(f.width, 320 | 640)
            || !matches!(f.height, 240 | 480)
            || f.line >= f.height
            || f.output >= f.width
            || f.output + 1 >= 640
            || f.output & 1 != 0
            || !(3..=515).contains(&f.slots)
            || usize::from(f.cursor) > usize::from(f.slots) * 4
            || f.pending_tag >= 3
        {
            return Err(StateError::InvalidScalar);
        }
        for plane in f.planes.into_iter().flatten() {
            let _ = decode_span(plane)?;
        }
        if let Some(span) = f.span {
            let _ = decode_span(span)?;
        }
    }
    Ok(())
}

fn read_u32_le(bytes: &[u8], offset: &mut usize) -> u32 {
    let word = u32::from_le_bytes([
        bytes[*offset],
        bytes[*offset + 1],
        bytes[*offset + 2],
        bytes[*offset + 3],
    ]);
    *offset += 4;
    word
}

fn write_u32_le(out: &mut [u8], offset: &mut usize, word: u32) {
    out[*offset..*offset + 4].copy_from_slice(&word.to_le_bytes());
    *offset += 4;
}

fn decode_layers(ports: [u32; 53], ppu_ram: &[u8; PPU_RAM_BYTES]) -> Layers {
    let mut off = 0;
    let mut descriptors = [[0_u32; 2]; 512];
    for slot in &mut descriptors {
        slot[0] = read_u32_le(ppu_ram, &mut off) & 0x03ff_ffff;
        slot[1] = read_u32_le(ppu_ram, &mut off);
    }
    let mut palette = [0_u32; 1024];
    for entry in &mut palette {
        *entry = read_u32_le(ppu_ram, &mut off) & 0xffff;
    }
    let mut movement = [0_u32; 512];
    for entry in &mut movement {
        *entry = read_u32_le(ppu_ram, &mut off) & 0x3ff;
    }
    let mut scale = [0_u32; 512];
    for entry in &mut scale {
        *entry = read_u32_le(ppu_ram, &mut off) & 0x1ff;
    }
    Layers {
        ports,
        descriptors,
        palette,
        movement,
        scale,
    }
}

fn decode_frame(
    f: &FrameState,
    ppu_frame_ram: &[u8; PPU_FRAME_BYTES],
) -> Result<Frame, StateError> {
    let mut foff = 0;
    let mut sprites = [[0_u32; 2]; 512];
    for slot in &mut sprites {
        slot[0] = read_u32_le(ppu_frame_ram, &mut foff) & 0x03ff_ffff;
        slot[1] = read_u32_le(ppu_frame_ram, &mut foff);
    }
    let mut line = [0_u32; 640];
    for px in &mut line {
        *px = read_u32_le(ppu_frame_ram, &mut foff) & 0xffff;
    }
    let planes = [
        f.planes[0].map(decode_span).transpose()?,
        f.planes[1].map(decode_span).transpose()?,
        f.planes[2].map(decode_span).transpose()?,
    ];
    let pending = match f.pending_tag {
        0 => Transfer::Table(f.pending_addr),
        1 => Transfer::Pattern(f.pending_addr),
        2 => Transfer::Store(f.pending_addr, f.pending_value),
        _ => Transfer::Invalid,
    };
    Ok(Frame {
        target: Buffer {
            slot: f.target.slot,
            base: f.target.base,
        },
        screen: Screen {
            width: f.width,
            height: f.height,
            line: f.line,
        },
        order: Order {
            planes,
            sprites,
            sprite_base: f.sprite_base,
            centred: f.centred,
            slots: usize::from(f.slots),
            cursor: usize::from(f.cursor),
            key: f.key,
            subtract: f.subtract,
        },
        span: f.span.map(decode_span).transpose()?,
        latches: Latches {
            table: f.latch_table.map(|w| (w.addr, w.value)),
            pattern: f.latch_pattern.map(|p| p.map(|w| (w.addr, w.value))),
        },
        line,
        output: f.output,
        pending,
    })
}

fn decode_video(
    s: &VideoState,
    ppu_ram: &[u8; PPU_RAM_BYTES],
    ppu_frame_ram: &[u8; PPU_FRAME_BYTES],
) -> Result<Video, StateError> {
    validate_video(s)?;
    let layers = decode_layers(s.ppu_ports, ppu_ram);
    let frame = s
        .ppu_frame
        .as_ref()
        .map(|f| decode_frame(f, ppu_frame_ram))
        .transpose()?;
    let active = match (s.tv_active_field, s.tv_active_raster) {
        (Some(f), Some(r)) => Some((
            Field {
                mode: f.mode,
                fade: f.fade,
                parity: decode_parity(f.parity)?,
                buffer: f.buffer.map(|b| Buffer {
                    slot: b.slot,
                    base: b.base,
                }),
            },
            decode_raster(r)?,
        )),
        _ => None,
    };
    Ok(Video {
        ppu: Ppu {
            layers,
            frame,
            mode: s.ppu_mode,
            bases: s.ppu_bases,
            extra: s.ppu_extra,
            irq: VideoIrq {
                enable: s.ppu_irq.enable,
                flags: s.ppu_irq.flags,
                x: s.ppu_irq.x,
                y: s.ppu_irq.y,
            },
            raster: s.ppu_raster.map(decode_raster).transpose()?,
        },
        sequence: s.sequence,
        tv: Tv {
            mode: s.tv_mode,
            fade: s.tv_fade,
            irq: VideoIrq {
                enable: s.tv_irq.enable,
                flags: s.tv_irq.flags,
                x: s.tv_irq.x,
                y: s.tv_irq.y,
            },
            active,
            reader: Reader {
                request: s.tv_reader_request,
                next: s.tv_reader_next,
                pair: s.tv_reader_pair,
            },
        },
        buffers: Buffers {
            bases: s.buf_bases,
            text: s.buf_text,
            routing: s.buf_routing,
            p2t: s.buf_p2t,
            producer: s.buf_producer,
            display: s.buf_display,
            ready: s.buf_ready,
            frames: s.buf_frames,
            fields: s.buf_fields,
        },
    })
}

fn encode_audio(a: &Audio) -> AudioState {
    let voices = core::array::from_fn(|i| {
        let v = &a.voices[i];
        VoiceState {
            waddr: v.waddr,
            loop_addr: v.loop_addr,
            mode: v.mode,
            pan: v.pan,
            volume: v.volume,
            env0: v.env0,
            env_cnt: v.env_cnt,
            edd: v.edd,
            env1: v.env1,
            env_addr_hi: v.env_addr_hi,
            env_addr_lo: v.env_addr_lo,
            wdd0: v.wdd0,
            ramp_down_offset: v.ramp_down_offset,
            ea_offset: v.ea_offset,
            wdd: v.wdd,
            adpcm_sel: v.adpcm_sel,
            phase: v.phase,
            phase_acc: v.phase_acc,
            target_phase: v.target_phase,
            phase_ctrl: v.phase_ctrl,
            flags: v.flags,
            cur_waddr: v.cur_waddr,
            sample_shift: v.sample_shift,
            word_cache_addr: v.word_cache_addr,
            word_cache_data: v.word_cache_data,
            adpcm_sample: v.adpcm.sample(),
            adpcm_index: v.adpcm.index(),
            a36_header: v.a36_header,
            a36_remaining: v.a36_remaining,
            a36_prev: v.a36_prev,
            env_frame: v.env_frame,
            ramp_frame: v.ramp_frame,
            pitch_frame: v.pitch_frame,
            env_fetch_step: v.env_fetch_step,
            env_pending_word0: v.env_pending_word0,
            sequence: v.sequence,
        }
    });
    AudioState {
        voices,
        ch_enable: a.ch_enable,
        main_vol: a.main_vol,
        ch_fiq_en: a.ch_fiq_en,
        ch_fiq_sts: a.ch_fiq_sts,
        beat_base_cnt: a.beat_base_cnt,
        beat_base_cur: a.beat_base_cur,
        beat_ctrl: a.beat_ctrl,
        beat_subframe: a.beat_subframe,
        env_clk: a.env_clk,
        env_ramp_down: a.env_ramp_down,
        ch_stop: a.ch_stop,
        ch_zero_cross: a.ch_zero_cross,
        ctrl_flags: a.ctrl_flags,
        compressor_ctrl: a.compressor_ctrl,
        wave_in_l: a.wave_in_l,
        wave_in_r: a.wave_in_r,
        wave_out: a.wave_out,
        ch_repeat_en: a.ch_repeat_en,
        ch_env_mode: a.ch_env_mode,
        ch_tone_release: a.ch_tone_release,
        ch_env_irq_sts: a.ch_env_irq_sts,
        ch_pitch_bend: a.ch_pitch_bend,
        phase_soft: a.phase_soft,
        attack_release: a.attack_release,
        eq_cutoff: a.eq_cutoff,
        eq_gain: a.eq_gain,
        bank_addr: a.bank_addr,
        soft_base_lo: a.soft_base_lo,
        soft_base_hi: a.soft_base_hi,
        soft_ctrl: a.soft_ctrl,
        dac_mode_ctrl1: a.dac_mode_ctrl1,
        miu_base: a.miu_base,
        frame_div: a.frame_div,
        soft_div: a.soft_div,
        fifo_entries: a.fifo.entries,
        fifo_head: a.fifo.head,
        fifo_len: a.fifo.len,
        fifo_threshold: a.fifo_threshold,
        soft_held: a.soft_held,
        dma_state: a.dma_state,
        dma_offset: a.dma_offset,
        consumed_bytes: a.consumed_bytes,
        dma_pending_left: a.dma_pending_left,
        dma_sequence: a.dma_sequence,
        next_seq: a.next_seq,
        next_voice_fetch: a.next_voice_fetch,
    }
}

fn validate_audio(s: &AudioState) -> Result<(), StateError> {
    let ring = 1024_u32 << (s.soft_ctrl & 3);
    if s.fifo_head >= 16
        || s.fifo_len > 16
        || usize::from(s.next_voice_fetch) >= CHANNELS
        || s.frame_div >= SPU_FRAME_DIVIDER
        || s.soft_div > u32::from(u16::MAX)
        || s.beat_subframe >= 4
        || s.dma_offset >= ring
        || s.consumed_bytes >= ring
        || s.main_vol > 127
    {
        return Err(StateError::InvalidScalar);
    }
    for v in &s.voices {
        if v.pan > 127
            || v.volume > 127
            || v.edd > 127
            || v.phase > 0x0007_ffff
            || v.phase_acc >= 0x0008_0000
            || v.target_phase > 0x0007_ffff
            || v.phase_ctrl > 0x0007_ffff
            || v.pitch_frame > (1 << 20)
            || v.ramp_frame > (1 << 20)
            || v.env_frame > (1 << 20)
            || !matches!(v.sample_shift, 0 | 4 | 8 | 12)
            || v.env_fetch_step > 1
            || v.a36_remaining > 8
            || ImaDecoder::new(v.adpcm_sample, v.adpcm_index).is_none()
        {
            return Err(StateError::InvalidScalar);
        }
    }
    Ok(())
}

fn decode_audio(s: &AudioState) -> Result<Audio, StateError> {
    validate_audio(s)?;
    let mut voices = [Voice::default(); CHANNELS];
    for (dst, v) in voices.iter_mut().zip(s.voices.iter()) {
        *dst = Voice {
            waddr: v.waddr,
            loop_addr: v.loop_addr,
            mode: v.mode,
            pan: v.pan,
            volume: v.volume,
            env0: v.env0,
            env_cnt: v.env_cnt,
            edd: v.edd,
            env1: v.env1,
            env_addr_hi: v.env_addr_hi,
            env_addr_lo: v.env_addr_lo,
            wdd0: v.wdd0,
            ramp_down_offset: v.ramp_down_offset,
            ea_offset: v.ea_offset,
            wdd: v.wdd,
            adpcm_sel: v.adpcm_sel,
            phase: v.phase,
            phase_acc: v.phase_acc,
            target_phase: v.target_phase,
            phase_ctrl: v.phase_ctrl,
            flags: v.flags,
            cur_waddr: v.cur_waddr,
            sample_shift: v.sample_shift,
            word_cache_addr: v.word_cache_addr,
            word_cache_data: v.word_cache_data,
            adpcm: ImaDecoder::new(v.adpcm_sample, v.adpcm_index)
                .ok_or(StateError::InvalidScalar)?,
            a36_header: v.a36_header,
            a36_remaining: v.a36_remaining,
            a36_prev: v.a36_prev,
            env_frame: v.env_frame,
            ramp_frame: v.ramp_frame,
            pitch_frame: v.pitch_frame,
            env_fetch_step: v.env_fetch_step,
            env_pending_word0: v.env_pending_word0,
            sequence: v.sequence,
        };
    }
    Ok(Audio {
        voices,
        ch_enable: s.ch_enable,
        main_vol: s.main_vol,
        ch_fiq_en: s.ch_fiq_en,
        ch_fiq_sts: s.ch_fiq_sts,
        beat_base_cnt: s.beat_base_cnt,
        beat_base_cur: s.beat_base_cur,
        beat_ctrl: s.beat_ctrl,
        beat_subframe: s.beat_subframe,
        env_clk: s.env_clk,
        env_ramp_down: s.env_ramp_down,
        ch_stop: s.ch_stop,
        ch_zero_cross: s.ch_zero_cross,
        ctrl_flags: s.ctrl_flags,
        compressor_ctrl: s.compressor_ctrl,
        wave_in_l: s.wave_in_l,
        wave_in_r: s.wave_in_r,
        wave_out: s.wave_out,
        ch_repeat_en: s.ch_repeat_en,
        ch_env_mode: s.ch_env_mode,
        ch_tone_release: s.ch_tone_release,
        ch_env_irq_sts: s.ch_env_irq_sts,
        ch_pitch_bend: s.ch_pitch_bend,
        phase_soft: s.phase_soft,
        attack_release: s.attack_release,
        eq_cutoff: s.eq_cutoff,
        eq_gain: s.eq_gain,
        bank_addr: s.bank_addr,
        soft_base_lo: s.soft_base_lo,
        soft_base_hi: s.soft_base_hi,
        soft_ctrl: s.soft_ctrl,
        dac_mode_ctrl1: s.dac_mode_ctrl1,
        miu_base: s.miu_base,
        frame_div: s.frame_div,
        soft_div: s.soft_div,
        fifo: Fifo {
            entries: s.fifo_entries,
            head: s.fifo_head,
            len: s.fifo_len,
        },
        fifo_threshold: s.fifo_threshold,
        soft_held: s.soft_held,
        dma_state: s.dma_state,
        dma_offset: s.dma_offset,
        consumed_bytes: s.consumed_bytes,
        dma_pending_left: s.dma_pending_left,
        dma_sequence: s.dma_sequence,
        next_seq: s.next_seq,
        next_voice_fetch: s.next_voice_fetch,
    })
}

fn encode_cmd(cmd: ServoCommand) -> ServoCommandState {
    match cmd {
        ServoCommand::SetSpeed(sp) => ServoCommandState {
            tag: 0,
            arg: i32::from(sp),
        },
        ServoCommand::Skip(delta) => ServoCommandState { tag: 1, arg: delta },
        ServoCommand::Seek(target) => ServoCommandState {
            tag: 2,
            arg: i32::from_le_bytes(target.to_le_bytes()),
        },
        ServoCommand::Pause => ServoCommandState { tag: 3, arg: 0 },
        ServoCommand::Stop => ServoCommandState { tag: 4, arg: 0 },
        ServoCommand::Receive => ServoCommandState { tag: 5, arg: 0 },
    }
}

fn decode_cmd(s: ServoCommandState) -> Result<ServoCommand, StateError> {
    match s.tag {
        0 => {
            let sp = u8::try_from(s.arg).map_err(|_| StateError::InvalidScalar)?;
            if !matches!(sp, 1 | 2 | 4 | 8) {
                return Err(StateError::InvalidScalar);
            }
            Ok(ServoCommand::SetSpeed(sp))
        }
        1 => Ok(ServoCommand::Skip(s.arg)),
        2 => Ok(ServoCommand::Seek(u32::from_le_bytes(s.arg.to_le_bytes()))),
        3 if s.arg == 0 => Ok(ServoCommand::Pause),
        4 if s.arg == 0 => Ok(ServoCommand::Stop),
        5 if s.arg == 0 => Ok(ServoCommand::Receive),
        _ => Err(StateError::InvalidScalar),
    }
}

fn encode_cd(c: &Cd) -> CdState {
    let (stream_tag, stream_target) = match c.stream {
        StreamState::Idle => (0, 0),
        StreamState::Seeking { target } => (1, target),
        StreamState::Streaming => (2, 0),
        StreamState::PausePending => (3, 0),
        StreamState::Paused => (4, 0),
    };
    CdState {
        if51_config: c.if51_config,
        if51_addr: c.if51_addr,
        if51_data: c.if51_data,
        pending_bridge: c.pending_bridge.map(|b| BridgeState {
            is_read: b.is_read,
            addr: b.addr,
            data: b.data,
            remaining_clocks: b.remaining_clocks,
        }),
        speed: c.speed,
        skip_count: c.skip_count,
        dsp_reply: c.dsp_reply,
        dsp_regs: c.dsp_regs,
        lfsr: c.lfsr,
        q_subchannel: c.q_subchannel,
        flags: c.flags,
        dsp_config: c.dsp_config,
        dsp_control: c.dsp_control,
        seek_mm: c.seek_mm,
        seek_ss: c.seek_ss,
        seek_ff: c.seek_ff,
        dsp_status: c.dsp_status,
        buf_btm: c.buf_btm,
        buf_top: c.buf_top,
        write_ptr: c.write_ptr,
        frame_size: c.frame_size,
        frame_cnt: c.frame_cnt,
        irq_mask: c.irq_mask,
        irq_sts: c.irq_sts,
        aux_ctrl: c.aux_ctrl,
        miu_base: c.miu_base,
        drive: encode_drive_status(c.drive),
        stream_tag,
        stream_target,
        batch_remaining: c.batch_remaining,
        staged: c.staged.as_ref().map(|f| StagedMeta {
            len: u16::try_from(f.bytes.len()).unwrap_or(0),
            cursor: u16::try_from(f.cursor).unwrap_or(0),
            sequence: f.sequence,
        }),
        dma_seq: c.dma_seq,
        commands: c.commands.map(|cmd| cmd.map(encode_cmd)),
        cmd_head: c.cmd_head,
        cmd_len: c.cmd_len,
    }
}

fn validate_cd(s: &CdState) -> Result<(), StateError> {
    if !matches!(s.speed, 1 | 2 | 4 | 8)
        || decode_drive_status(s.drive).is_err()
        || s.stream_tag > 4
        || s.cmd_head >= 8
        || s.cmd_len > 8
        || s.dma_seq == 0
        || s.pending_bridge.is_some_and(|b| b.remaining_clocks == 0)
    {
        return Err(StateError::InvalidScalar);
    }
    if let Some(st) = s.staged
        && (st.len == 0
            || usize::from(st.len) > MAX_FRAME_BYTES
            || st.cursor >= st.len
            || st.sequence == 0)
    {
        return Err(StateError::InvalidScalar);
    }
    for (slot, cmd) in s.commands.iter().enumerate() {
        let active = (0..usize::from(s.cmd_len)).any(|k| (usize::from(s.cmd_head) + k) % 8 == slot);
        if cmd.is_some() != active {
            return Err(StateError::InvalidScalar);
        }
        if let Some(c) = cmd {
            let _ = decode_cmd(*c)?;
        }
    }
    Ok(())
}

fn decode_cd(
    s: &CdState,
    cd_dsp_ram: &[u8; CD_DSP_RAM_BYTES],
    cd_staged: &[u8; CD_STAGED_BYTES],
) -> Result<Cd, StateError> {
    validate_cd(s)?;
    let mut dsp_memory = BTreeMap::new();
    for addr in 0..65_536_usize {
        let off = addr * 4;
        let word = u32::from_le_bytes([
            cd_dsp_ram[off],
            cd_dsp_ram[off + 1],
            cd_dsp_ram[off + 2],
            cd_dsp_ram[off + 3],
        ]) & 0x00ff_ffff;
        if word != 0 {
            dsp_memory.insert(u16::try_from(addr).unwrap_or(0), word);
        }
    }
    let staged = s.staged.map(|st| StagedFrame {
        bytes: Vec::from(&cd_staged[..usize::from(st.len)]),
        cursor: usize::from(st.cursor),
        sequence: st.sequence,
    });
    let mut commands = [None; 8];
    for (dst, src) in commands.iter_mut().zip(s.commands.iter()) {
        if let Some(c) = src {
            *dst = Some(decode_cmd(*c)?);
        }
    }
    let stream = match s.stream_tag {
        0 => StreamState::Idle,
        1 => StreamState::Seeking {
            target: s.stream_target,
        },
        2 => StreamState::Streaming,
        3 => StreamState::PausePending,
        4 => StreamState::Paused,
        _ => return Err(StateError::InvalidScalar),
    };
    Ok(Cd {
        if51_config: s.if51_config,
        if51_addr: s.if51_addr,
        if51_data: s.if51_data,
        pending_bridge: s.pending_bridge.map(|b| PendingBridge {
            is_read: b.is_read,
            addr: b.addr,
            data: b.data,
            remaining_clocks: b.remaining_clocks,
        }),
        speed: s.speed,
        skip_count: s.skip_count,
        dsp_reply: s.dsp_reply,
        dsp_regs: s.dsp_regs,
        dsp_memory,
        lfsr: s.lfsr,
        q_subchannel: s.q_subchannel,
        flags: s.flags,
        dsp_config: s.dsp_config,
        dsp_control: s.dsp_control,
        seek_mm: s.seek_mm,
        seek_ss: s.seek_ss,
        seek_ff: s.seek_ff,
        dsp_status: s.dsp_status,
        buf_btm: s.buf_btm,
        buf_top: s.buf_top,
        write_ptr: s.write_ptr,
        frame_size: s.frame_size,
        frame_cnt: s.frame_cnt,
        irq_mask: s.irq_mask,
        irq_sts: s.irq_sts,
        aux_ctrl: s.aux_ctrl,
        miu_base: s.miu_base,
        drive: decode_drive_status(s.drive)?,
        stream,
        batch_remaining: s.batch_remaining,
        staged,
        dma_seq: s.dma_seq,
        commands,
        cmd_head: s.cmd_head,
        cmd_len: s.cmd_len,
    })
}

impl Spg290 {
    /// Capture all SPG290A scalar state (excluding the four internal RAM
    /// blocks).
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            clocks: self.clocks,
            cpu_phase: self.cpu_phase,
            pclk_phase: self.pclk_phase,
            slow_phase: self.slow_phase,
            ahb_count: self.ahb_count,
            timer_count: self.timer_count,
            timers: self.timers.map(|t| TimerState {
                ctrl: t.ctrl,
                mode: t.mode,
                preload: t.preload,
                compare: t.compare,
                count: t.count,
                pin: t.pin,
                out: t.out,
            }),
            watchdog: WatchdogState {
                enabled: self.watchdog.enabled,
                period: self.watchdog.period,
                count: self.watchdog.count,
            },
            reset: match self.reset {
                Reset::None => 0,
                Reset::Cpu => 1,
                Reset::System => 2,
            },
            pins: PinsState {
                tft: self.pins.tft,
                tft_input: self.pins.tft_input,
                csi: self.pins.csi,
                pull: self.pins.pull,
                input: self.pins.input,
                edges: self.pins.edges,
            },
            interrupts: InterruptsState {
                external: self.interrupts.external,
                group: self.interrupts.group,
                ranks: self.interrupts.ranks,
            },
            video: encode_video(&self.video),
            audio: encode_audio(&self.audio),
            cd: encode_cd(&self.cd),
        }
    }

    /// Export PPU internal RAM (descriptors, palettes, movement and scale
    /// tables) in little-endian word order.
    pub fn write_ppu_ram(&self, out: &mut [u8; PPU_RAM_BYTES]) {
        let layers = &self.video.ppu.layers;
        let mut off = 0;
        for slot in &layers.descriptors {
            write_u32_le(out, &mut off, slot[0]);
            write_u32_le(out, &mut off, slot[1]);
        }
        for &word in &layers.palette {
            write_u32_le(out, &mut off, word);
        }
        for &word in &layers.movement {
            write_u32_le(out, &mut off, word);
        }
        for &word in &layers.scale {
            write_u32_le(out, &mut off, word);
        }
    }

    /// Export active PPU mid-frame scratch (latched sprite descriptors and line
    /// buffer), or all zeros when no PPU render is active.
    pub fn write_ppu_frame_ram(&self, out: &mut [u8; PPU_FRAME_BYTES]) {
        let Some(frame) = &self.video.ppu.frame else {
            out.fill(0);
            return;
        };
        let mut off = 0;
        for slot in &frame.order.sprites {
            write_u32_le(out, &mut off, slot[0]);
            write_u32_le(out, &mut off, slot[1]);
        }
        for &px in &frame.line {
            write_u32_le(out, &mut off, px);
        }
    }

    /// Whether the CD servo 8051 DSP program RAM is completely zero.
    #[must_use]
    pub fn cd_dsp_is_empty(&self) -> bool {
        self.cd.dsp_memory.is_empty()
    }

    /// Export one 4 KiB page (`page` in `0..64`) of CD servo 8051 DSP program
    /// RAM (1,024 little-endian 32-bit words).
    pub fn write_cd_dsp_page(&self, page: usize, out: &mut [u8; 4096]) {
        out.fill(0);
        if page >= 64 || self.cd.dsp_memory.is_empty() {
            return;
        }
        let start = u16::try_from(page * 1024).unwrap_or(u16::MAX);
        let end = start.saturating_add(1023);
        for (&addr, &word) in self.cd.dsp_memory.range(start..=end) {
            let off = usize::from(addr - start) * 4;
            out[off..off + 4].copy_from_slice(&(word & 0x00ff_ffff).to_le_bytes());
        }
    }

    /// Export active CD DMA staged frame bytes, zero-padded to [`CD_STAGED_BYTES`].
    pub fn write_cd_staged_ram(&self, out: &mut [u8; CD_STAGED_BYTES]) {
        out.fill(0);
        if let Some(staged) = &self.cd.staged {
            let len = staged.bytes.len().min(CD_STAGED_BYTES);
            out[..len].copy_from_slice(&staged.bytes[..len]);
        }
    }

    /// Validate a [`Snapshot`] without requiring the four RAM blocks.
    ///
    /// # Errors
    /// Rejects out-of-range phases, invalid enums, inconsistent video/audio/CD
    /// continuations or corrupted queue indices.
    pub fn validate_snapshot(s: &Snapshot) -> Result<(), StateError> {
        if s.cpu_phase >= TICKS_PER_SECOND
            || s.pclk_phase >= TICKS_PER_SECOND
            || s.slow_phase >= TICKS_PER_SECOND
            || s.ahb_count > 3
            || s.timer_count > 255
            || s.timers
                .iter()
                .any(|t| t.count > 0xffff || t.preload > 0xffff || t.compare > 0xffff)
            || s.reset > 2
            || s.interrupts.external >= (1_u64 << 40)
        {
            return Err(StateError::InvalidScalar);
        }
        validate_video(&s.video)?;
        validate_audio(&s.audio)?;
        validate_cd(&s.cd)?;
        Ok(())
    }

    /// Reconstruct a live [`Spg290`] from a validated [`Snapshot`] and its four
    /// internal memory blocks.
    ///
    /// # Errors
    /// Rejects any scalar that fails [`Self::validate_snapshot`] or a block
    /// slice whose length does not match its constant size.
    pub fn from_snapshot(
        s: &Snapshot,
        ppu_ram: &[u8],
        ppu_frame_ram: &[u8],
        cd_dsp_ram: &[u8],
        cd_staged: &[u8],
    ) -> Result<Self, StateError> {
        let ppu_ram: &[u8; PPU_RAM_BYTES] = ppu_ram.try_into().map_err(|_| StateError::Layout)?;
        let ppu_frame_ram: &[u8; PPU_FRAME_BYTES] =
            ppu_frame_ram.try_into().map_err(|_| StateError::Layout)?;
        let cd_dsp_ram: &[u8; CD_DSP_RAM_BYTES] =
            cd_dsp_ram.try_into().map_err(|_| StateError::Layout)?;
        let cd_staged: &[u8; CD_STAGED_BYTES] =
            cd_staged.try_into().map_err(|_| StateError::Layout)?;
        Self::validate_snapshot(s)?;
        let reset = match s.reset {
            0 => Reset::None,
            1 => Reset::Cpu,
            2 => Reset::System,
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(Self {
            clocks: s.clocks,
            cpu_phase: s.cpu_phase,
            pclk_phase: s.pclk_phase,
            slow_phase: s.slow_phase,
            ahb_count: s.ahb_count,
            timer_count: s.timer_count,
            timers: s.timers.map(|t| Timer {
                ctrl: t.ctrl,
                mode: t.mode,
                preload: t.preload,
                compare: t.compare,
                count: t.count,
                pin: t.pin,
                out: t.out,
            }),
            watchdog: Watchdog {
                enabled: s.watchdog.enabled,
                period: s.watchdog.period,
                count: s.watchdog.count,
            },
            reset,
            pins: Pins {
                tft: s.pins.tft,
                tft_input: s.pins.tft_input,
                csi: s.pins.csi,
                pull: s.pins.pull,
                input: s.pins.input,
                edges: s.pins.edges,
            },
            interrupts: Interrupts {
                external: s.interrupts.external,
                group: s.interrupts.group,
                ranks: s.interrupts.ranks,
            },
            video: decode_video(&s.video, ppu_ram, ppu_frame_ram)?,
            audio: decode_audio(&s.audio)?,
            cd: decode_cd(&s.cd, cd_dsp_ram, cd_staged)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_frame_state() -> FrameState {
        FrameState {
            target: BufferState { slot: 0, base: 0 },
            width: 640,
            height: 240,
            line: 0,
            planes: [None; 3],
            sprite_base: 0,
            centred: false,
            slots: 3,
            cursor: 12,
            key: 0,
            subtract: false,
            span: None,
            latch_table: None,
            latch_pattern: [None; 2],
            output: 0,
            pending_tag: 0,
            pending_addr: 0,
            pending_value: 0,
        }
    }

    fn span_with(skip: u32, blend: Option<u32>) -> SpanState {
        SpanState {
            x: 0,
            end: 64,
            skip,
            gain: 128,
            scroll: 0,
            wrap: 511,
            y: 0,
            attr: 0,
            format_tag: 0,
            format_bits: 4,
            blend,
            base: 0,
            source_is_sprite: false,
            source_word: 0,
            bitmap: false,
            wallpaper: false,
        }
    }

    #[test]
    fn hostile_spg290_scalars_are_rejected() {
        let base = Spg290::default().snapshot();
        assert!(Spg290::validate_snapshot(&base).is_ok());

        let cases: [fn(&mut Snapshot); 23] = [
            |s| s.ahb_count = 4,
            |s| s.timer_count = 256,
            |s| s.timers[0].count = 0x1_0000,
            |s| s.audio.beat_subframe = 4,
            |s| s.audio.consumed_bytes = 1024,
            |s| s.audio.soft_div = 0x1_0000,
            |s| s.audio.voices[0].sample_shift = 2,
            |s| s.audio.voices[0].env_fetch_step = 2,
            |s| s.audio.voices[0].a36_remaining = 9,
            |s| s.audio.voices[0].phase_acc = 0x0008_0000,
            |s| s.audio.voices[0].pitch_frame = u32::MAX,
            |s| s.video.buf_frames = 16,
            |s| s.video.buf_fields = 256,
            |s| s.video.buf_bases[0] = 0xffff_ff00,
            |s| {
                // B1': unmasked ppu_ports[2] >= 0x200 would index sprites[512].
                s.video.ppu_ports[1] = 1;
                s.video.ppu_ports[2] = 0x200;
            },
            |s| s.video.ppu_extra = u32::MAX,
            |s| {
                let mut frame = valid_frame_state();
                frame.span = Some(span_with(u32::MAX, None));
                s.video.ppu_frame = Some(frame);
            },
            |s| {
                let mut frame = valid_frame_state();
                frame.span = Some(span_with(0, Some(64)));
                s.video.ppu_frame = Some(frame);
            },
            |s| {
                let mut frame = valid_frame_state();
                frame.pending_tag = 3;
                s.video.ppu_frame = Some(frame);
            },
            |s| {
                s.video.ppu_raster = Some(RasterState {
                    clock: 858,
                    line: 262,
                    clocks: 1716,
                    last: 262,
                    divider: 4,
                });
            },
            |s| {
                s.cd.staged = Some(StagedMeta {
                    len: 2048,
                    cursor: 2048,
                    sequence: 1,
                });
            },
            |s| {
                s.video.tv_active_field = Some(FieldState {
                    mode: 0x1100,
                    fade: 0,
                    parity: 0,
                    buffer: Some(BufferState {
                        slot: 0,
                        base: 0xffff_ff00,
                    }),
                });
                s.video.tv_active_raster = Some(RasterState {
                    clock: 0,
                    line: 0,
                    clocks: 1716,
                    last: 262,
                    divider: 4,
                });
            },
            |s| {
                // B2: output == width == 640 must be rejected so Frame::store cannot OOB.
                let mut frame = valid_frame_state();
                frame.output = 640;
                s.video.ppu_frame = Some(frame);
            },
        ];
        for mutate in cases {
            let mut bad = base;
            mutate(&mut bad);
            assert_eq!(
                Spg290::validate_snapshot(&bad),
                Err(StateError::InvalidScalar)
            );
        }
    }

    #[test]
    fn edge_valid_spg290_state_runs_without_panic() {
        let mut edge = Spg290::default().snapshot();
        edge.video.ppu_mode = 0x1000;
        edge.video.ppu_ports[1] = 1;
        edge.video.ppu_ports[2] = 0x1ff;
        let mut frame = valid_frame_state();
        frame.output = 638;
        edge.video.ppu_frame = Some(frame);
        edge.ahb_count = 3;
        edge.timer_count = 255;
        edge.timers[0].count = 0xffff;
        edge.audio.beat_subframe = 3;
        edge.audio.consumed_bytes = 1020;
        edge.audio.soft_div = 0xffff;
        edge.audio.voices[0].sample_shift = 12;
        edge.audio.voices[0].phase = 0x0007_ffff;
        edge.audio.voices[0].phase_acc = 0x0007_ffff;
        assert!(Spg290::validate_snapshot(&edge).is_ok());

        let ppu_ram = alloc::vec![0_u8; PPU_RAM_BYTES];
        let ppu_frame = alloc::vec![0_u8; PPU_FRAME_BYTES];
        let cd_dsp = alloc::vec![0_u8; CD_DSP_RAM_BYTES];
        let cd_staged = alloc::vec![0_u8; CD_STAGED_BYTES];
        let mut soc =
            Spg290::from_snapshot(&edge, &ppu_ram, &ppu_frame, &cd_dsp, &cd_staged).unwrap();
        for _ in 0..10_000 {
            let _ = soc.tick();
            if let Some(req) = soc.ppu_request() {
                soc.ppu_reply(req, Some(0));
            }
        }
    }
}
