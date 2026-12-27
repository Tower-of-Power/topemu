// SPDX-License-Identifier: MPL-2.0
//! Sunplus SPG290A CD servo 8051 bridge, CDDSP framing and ring-buffer CD DMA.
//!
//! # Used in
//!
//! Mattel `HyperScan` K4386 main board, U7 integrated CD servo/DSP and BA5901
//! motor driver interface \[2].
//!
//! # Overview
//!
//! The CD block runs under `CLOCK + 0x44` (`P_CDS_CONF`, active-low reset bit 1
//! and active-low stop bit 0) \[1] p. 41 and raises peripheral interrupt source 3
//! (CPU vector 60) \[1] p. 169. Software talks to the servo controller through
//! an 8051-style four-register bridge (`+0x00..=+0x0C`), configures CDDSP framing
//! and seek targets at `+0x40..=+0x54`, and programs a circular SDRAM write
//! buffer at `+0x60..=+0x78` \[1] pp. 288–293. All SDRAM writes are exposed to
//! the parent arbiter as aligned 32-bit [`CdRequest`] beats with explicit byte
//! lane masks; the chip owns no disc media or drive mechanism directly.
//! Register definitions are `official` \[1] unless qualified.
//!
//! # Register / port map
//!
//! Physical word addresses in hex within `0x0806_0000..=0x0806_0080`, plus MIU
//! and clock control registers \[1] pp. 41, 288–293, \[3] p. 209, \[4] line 816.
//!
//! ```text
//! 08060000  RW P_IF51_CONFIG   M/N/P/Q 8051 bridge cycles [7:0] (official [1] p. 288)
//! 08060004  RW P_IF51_ADDR     16-bit servo address, low 12 bits used (official [1] p. 289)
//! 08060008  RW P_IF51_DATA     8-bit servo data [7:0] (official [1] p. 289)
//! 0806000C  RW P_IF51_CONTROL  W: 0=write 1=read; R: busy/ready [0] (official [1] p. 289;
//!                              read polarity 0=ready follows single-source [5][6], Q5)
//! 08060040  RW P_CDDSP_CONFIG  SYNC 15, DATASWAP 14, DESCRAMBLE 13, FRMSIZE 12:11,
//!                              SPECIALCRC 10, DATASIZE 9:7, C2PO 6, LRCKMODE 5,
//!                              LRCK 4, DELAY 3, JUSTIFY 2, LSB/MSB 1, BCLK 0 [1] pp. 289–291
//! 08060044  RW P_CDDSP_CONTROL SECTOR_COUNT 15:8, LRCKEDGE 6, FREERUN 5, RECEIVE 4,
//!                              SEEK 3, PAUSE 2, STOP 1, RESET 0 [1] p. 291
//! 08060048  RW P_CDDSP_SEEK_MM BCD minute [7:0] [1] p. 291
//! 0806004C  RW P_CDDSP_SEEK_SS BCD second [7:0] [1] pp. 291–292
//! 08060050  RW P_CDDSP_SEEK_FF BCD frame  [7:0] [1] p. 292
//! 08060054  R/W1C P_CDDSP_STATUS  SEEK_LOST 9, SEEK_FOUND 8, OVERFLOW 7,
//!                                 BERR 3:2, LAST_ERR 1, CRC_ERR 0 [1] p. 292
//! 08060060  RW P_CD_BUF_BTM_ADDR  Ring bottom address [31:0] [1] p. 292
//! 08060064  RW P_CD_BUF_TOP_ADDR  Ring inclusive top address [31:0] [1] p. 292
//! 08060068  RW P_CD_WRITE_PTR     Current DMA write pointer [31:0] [1] pp. 292–293
//! 0806006C  RW P_CD_FRAME_SIZE    Programmed bytes per frame [15:0] [1] p. 293
//! 08060070  RW P_CD_FRAME_CNT     Remaining DMA frame countdown [15:0] [1] p. 293
//! 08060074  RW P_CD_IRQEN         Interrupt mask (1=masked) [3:0] (official semantics [1] p. 293;
//!                                 offset and bit layout provisional, Q5)
//! 08060078  R  P_CD_IRQSTS        Read-to-clear interrupt status [3:0] (official semantics [1]
//!                                 p. 293, [3] p. 210; offset and bit layout provisional, Q5)
//! 08060080  RW auxiliary control  Retained read/write word (single-source [7], Q5)
//! 08070058  RW P_CD_START_ADR     MIU CD buffer start address [23:8] ([3] p. 209, [4])
//! 08210044  RW P_CDS_CONF         CD servo reset 1 (low resets), clock 0 (high runs) [1] p. 41
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **8051 servo bridge and DSP memory.** Writing `P_IF51_CONTROL` executes a
//!    servo write (`0`) or read (`1`) at `P_IF51_ADDR` (`official` \[1] p. 289).
//!    When `P_IF51_CONFIG` is non-zero, the transaction stays busy (`bit 0 = 1`)
//!    for `M + N + P + Q` 27 MHz reference clocks (`M` in 1..=4, `N` and `P` in
//!    2/4/6/8, `Q` in 2/4/8/16 per \[1] pp. 288–289) before dropping to `0`.
//!    Servo commands (`single-source` \[5]\[6], where \[6] derives from \[5]):
//!    `0x013` relative skip using signed direction bit 4 and 16-bit magnitude
//!    from `0x19A`/`0x29A`; `0x020` speed `1 << (data & 3)` (1x/2x/4x/8x);
//!    `0x030` disc ID probe (`8` for calibration write `0x13`, `100` for
//!    present CD-ROM, `0` when absent or lid open); `0x032` DSP version
//!    `0x0102`; `0x079`/`0x07B`/`0x082`/`0x41F` servo readiness; `0x07C`/`0x07D`
//!    16-bit reply; `0x083` deterministic LFSR status/noise; `0x307` frame-found
//!    flag (clear on write); `0x340..=0x34B` synchronized 12-byte Q subchannel
//!    and `0x34C` Q-ready bit 6 (`0x40`); `0x500..=0x509` and `0x505` (cmd `2`
//!    write / `3` read) 24-bit DSP program RAM with `0x506` ready (`0x04`).
//! 2. **CDDSP framing, sync and EDC.** In CD-ROM mode (`P_CDDSP_CONFIG` bit 15
//!    `SYNC = 0`), incoming data frames are checked for the 12-byte ECMA-130
//!    sync pattern (`00 FF*10 00`) and Mode 1 EDC (polynomial `0xD801_8001` over
//!    bytes `0..2064`) \[1] pp. 290–292. Missing sync flags `CRC_ERR | LAST_ERR`
//!    and `IRQ_ERROR` without staging bogus bytes; a Mode 1 EDC mismatch flags
//!    `CRC_ERR | LAST_ERR` and `IRQ_ERROR` unless `SPECIALCRC` (bit 10) is set
//!    and the stored EDC field is all zero (`official` \[1] p. 290). In CD-DA
//!    mode (`SYNC = 1`), sync and EDC checks are bypassed and raw audio frames
//!    stream directly.
//! 3. **Programmed frame size, extra bytes and ring wrap.** Each staged frame
//!    writes `P_CD_FRAME_SIZE` bytes (capped at `2448`; in CD-DA mode `0`
//!    defaults to `2352`, `single-source` \[5]). Official \[1] p. 293 specifies
//!    `2368` bytes (`2352` main-channel bytes plus `16` extra tail bytes).
//!    Trailing bytes beyond `2352` copy the explicit `extra` tail supplied with
//!    the sector arrival (all zeros by default; Q subcode is never inferred into
//!    those bytes). Beats pack contiguous bytes into aligned 32-bit SDRAM writes
//!    with exact byte lane masks, advancing `P_CD_WRITE_PTR` progressively and
//!    wrapping to `P_CD_BUF_BTM_ADDR` immediately after passing inclusive
//!    `P_CD_BUF_TOP_ADDR` \[1] pp. 292–293.
//! 4. **Q and data synchronization.** Each [`SectorArrival`] latches its Q
//!    subchannel (`0x340..=0x34B`, `0x34C` bit 6) as the head advances,
//!    synchronizing Q readback with the sector presented to CDDSP. Invalid or
//!    absent Q clears `0x34C`. Lead-in arrivals carry TOC Q and only raise
//!    `CRC_ERR | LAST_ERR | IRQ_ERROR` if CDDSP is actively streaming there.
//! 5. **Count IRQ, masking and read-to-clear status.** When `P_CD_FRAME_CNT`
//!    is programmed to `N > 0`, completing each frame's final SDRAM beat
//!    decrements the counter and asserts `IRQ_DMA_DONE` (`P_CD_IRQSTS` bit 0)
//!    only when the count reaches zero (`official` \[1] p. 293). When
//!    `P_CD_FRAME_CNT` was never armed (`0`), each delivered frame asserts
//!    `IRQ_DMA_DONE` (`single-source` \[5]\[6]). `P_CD_IRQEN` masks bits set to
//!    `1` while keeping them latched in `P_CD_IRQSTS`; a bus read
//!    ([`Spg290::read_bus`]) of `P_CD_IRQSTS` returns the latched flags and
//!    clears them atomically, whereas passive [`Spg290::read`] has no side
//!    effect (`official` \[1] p. 293, \[3] p. 210).
//! 6. **Control transitions, overflow and lid-open.** `RESET` (bit 0) clears
//!    CDDSP/DMA state and status; `STOP` (bit 1) aborts immediately and cancels
//!    any held bus grant via the request sequence token; `PAUSE` (bit 2) finishes
//!    any in-flight sector transfer and pauses at the sector boundary \[1]
//!    p. 291. A new sector arriving before the prior sector finishes DMA sets
//!    `OVERFLOW` (`+0x54` bit 7) and `IRQ_ERROR` without clobbering the active
//!    transfer. Opening the lid (`lid_open: false -> true`) clears Q/frame
//!    latches, cancels any active seek or DMA, sets `SEEK_LOST` (when seeking)
//!    and raises `IRQ_LID_OPEN | IRQ_ERROR` whenever a seek, stream or staged
//!    DMA transfer was active.
//!
//! # Known unknowns
//!
//! No ledger range allocated. Q5 \[2] tracks physical optical/servo
//! verification; the following provisional model choices remain unverified:
//! - **`P_IF51_CONTROL` read polarity.** \[1] p. 289 states `1` means finished,
//!   whereas \[5]\[6]\[7] return `0` when ready so retail firmware polling loops
//!   terminate. This model follows `0 = ready, 1 = busy` (`single-source`).
//! - **`P_CD_IRQEN` and `P_CD_IRQSTS` offsets and bit layout.** \[1] p. 293 and
//!   \[3] p. 210 define the mask polarity (`1` = masked) and read-to-clear
//!   semantics without printing hex offsets or bit positions. Offsets `+0x74`
//!   and `+0x78` and bit assignments `[3:0]` (`DMA_DONE`, `SEEK_FOUND`,
//!   `ERROR`, `LID_OPEN`) are `unknown` (provisional).
//! - **Extra 16 bytes in a 2368-byte frame.** \[1] p. 293 specifies `2368`
//!   bytes per frame while \[5] writes zero-filled bytes past `2352` for data
//!   and `2352` bytes for CD-DA. Hardware tail contents (header/status/padding)
//!   are `unknown`; this model defaults the 16 tail bytes to zero.
//! - **`DATASWAP` (`P_CDDSP_CONFIG` bit 14), `P_CD_START_ADR` (`MIU + 0x58`)
//!   and ring boundary edge cases.** \[1] p. 290 describes big-endian DSP
//!   output converted to 32-bit little-endian in SDRAM, and \[3] p. 209
//!   describes MIU adding `P_CD_START_ADR` to a local offset whereas \[1]
//!   p. 292 places full kernel addresses in `BTM_ADDR`/`TOP_ADDR`/`WRITE_PTR`.
//!   This model retains `MIU + 0x58` for readback, translates `WRITE_PTR`
//!   kernel aliases via `& 0x1FFF_FFFF`, writes raw sector byte order into
//!   little-endian 32-bit SDRAM words, wraps `write_ptr > top` to `btm`, and
//!   leaves unprogrammed `(0, 0)` or `write_ptr < btm` bounds unverified.
//! - **Servo command set, `+0x80`, legal speeds and retry policy.** Internal
//!   8051 servo registers (`0x013..=0x509`) and auxiliary `+0x80` come from
//!   `single-source` \[5]\[6]\[7]; actual settle timing, speed limits and
//!   firmware retry paths remain unverified.
//!
//! # References
//!
//! 1. Sunplus [SPG290 Register Guide v1.0](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290A_REGISTER_GUIDE_V1.0.pdf),
//!    15 Dec 2005, PDF pp. 41, 54, 169, 288–293.
//! 2. `docs/research/hyperscan/README.md:274–308,459` and
//!    `docs/research/hyperscan/plan.md:68,91–102,283`.
//! 3. Sunplus [SPG290 Programming Guide v0.5](https://github.com/ppcasm/score-sdk/blob/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7/SPG290_PROGRAMMING_GUIDE_V0.5.pdf),
//!    Oct 2005, PDF pp. 209–210.
//! 4. [S+core SDK](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd),
//!    `include/score7_registers.h:780,816`.
//! 5. [MAME](https://github.com/mamedev/mame/tree/72764c31cd48f12e82bc86fbd8f92a33972a5dbd),
//!    `src/devices/machine/spg290_cdservo.cpp:97–142,145–231,249–334`.
//! 6. [Flick](https://github.com/vs-sr-dev/flick/tree/6e357336fb2c4ab1ab62abad62b3114466bf0393),
//!    `src/cdservo.c:47–102,213–351` (MAME-derived).
//! 7. [`HyperScanEmu`](https://github.com/AloysHF/HyperScanEmu/tree/107eec31cd4abd5b24dac30bc9b8387755fdff90),
//!    `docs/Hardware.md:41–43,69–74`.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use super::Spg290;

/// Physical base address of the SPG290A CD servo/DSP/DMA block (`0x0806_0000`).
pub const CD: u32 = 0x0806_0000;

/// Raw bytes in a standard CD-ROM / CD-DA main-channel frame.
pub const RAW_SECTOR_BYTES: usize = 2352;
/// Official SPG290A CD DMA frame size including 16 trailing bytes (`0x0940`, \[1] p. 293).
pub const DEFAULT_DMA_FRAME_BYTES: usize = 2368;
/// Maximum bytes accepted per programmed CD DMA frame (`2352 + 96`).
pub const MAX_FRAME_BYTES: usize = 2448;

/// `P_CDDSP_CONFIG` (`+0x40`) bit masks.
pub const CFG_SPECIAL_CRC: u32 = 1 << 10;
pub const CFG_DESCRAMBLE_RAW: u32 = 1 << 13;
pub const CFG_DATA_SWAP: u32 = 1 << 14;
pub const CFG_NO_SYNC_CDDA: u32 = 1 << 15;

/// `P_CDDSP_CONTROL` (`+0x44`) bit masks.
pub const CTRL_RESET: u32 = 1 << 0;
pub const CTRL_STOP: u32 = 1 << 1;
pub const CTRL_PAUSE: u32 = 1 << 2;
pub const CTRL_SEEK: u32 = 1 << 3;
pub const CTRL_RECEIVE: u32 = 1 << 4;
pub const CTRL_FREERUN: u32 = 1 << 5;

/// `P_CDDSP_STATUS` (`+0x54`) W1C status bits.
pub const STS_CRC_ERR: u32 = 1 << 0;
pub const STS_LAST_ERR: u32 = 1 << 1;
pub const STS_OVERFLOW: u32 = 1 << 7;
pub const STS_SEEK_FOUND: u32 = 1 << 8;
pub const STS_SEEK_LOST: u32 = 1 << 9;
const STS_MASK: u32 = STS_CRC_ERR | STS_LAST_ERR | STS_OVERFLOW | STS_SEEK_FOUND | STS_SEEK_LOST;

/// `P_CD_IRQEN` (`+0x74`, 1=masked) and `P_CD_IRQSTS` (`+0x78`, read-to-clear) bits.
pub const IRQ_DMA_DONE: u32 = 1 << 0;
pub const IRQ_SEEK_FOUND: u32 = 1 << 1;
pub const IRQ_ERROR: u32 = 1 << 2;
pub const IRQ_LID_OPEN: u32 = 1 << 3;
const IRQ_MASK: u32 = IRQ_DMA_DONE | IRQ_SEEK_FOUND | IRQ_ERROR | IRQ_LID_OPEN;

const MODE1_SYNC: [u8; 12] = [
    0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00,
];

const COMMAND_QUEUE_CAP: usize = 8;

/// One physical aligned 32-bit SDRAM write issued by CD DMA.
/// Carry the whole token with the bus grant so a reset, `STOP`, lid-open
/// abort, or pointer reprogram cannot commit a stale write into SDRAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CdRequest {
    pub address: u32,
    pub data: u32,
    pub mask: u32,
    pub(crate) sequence: u64,
}

/// Mechanical drive state pins observed by the SPG290A servo bridge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DriveStatus {
    /// Lid open (motor halted, no focus or subcode).
    LidOpen,
    /// Lid closed with no disc seated.
    #[default]
    NoDisc,
    /// Lid closed with a disc spinning up or acquiring focus.
    SpinningUp,
    /// Lid closed with a disc actively seeking.
    Seeking,
    /// Lid closed with a disc focused and ready.
    Ready,
}

impl DriveStatus {
    const fn is_lid_open(self) -> bool {
        matches!(self, Self::LidOpen)
    }

    const fn has_disc(self) -> bool {
        matches!(self, Self::SpinningUp | Self::Seeking | Self::Ready)
    }
}

/// Commands emitted by the SPG290A servo/CDDSP toward the board's optical drive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServoCommand {
    /// Select drive speed multiplier (`1`, `2`, `4`, or `8`).
    SetSpeed(u8),
    /// Relative optical head skip by signed sector delta.
    Skip(i32),
    /// Seek to absolute 75 Hz frame (including the 150-frame MSF bias).
    Seek(u32),
    /// Pause streaming at the next sector boundary.
    Pause,
    /// Stop reading immediately.
    Stop,
    /// Stream continuously from the current optical head position.
    Receive,
}

/// Guest-visible optical sector or seek fault delivered to CDDSP.
/// Host media I/O or container failures must use `top_disc::MediaFault` instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorError {
    /// Unreadable or damaged sector on the disc surface.
    Unreadable,
    /// Requested target lies outside disc bounds or seek lost track.
    SeekLost,
    /// Drive lid opened during seek or stream.
    LidOpen,
}

/// One sector arrival from the optical mechanism (or a synthetic test fixture).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SectorArrival {
    /// Absolute 75 Hz frame (including the 150-frame MSF bias), or `None` in lead-in.
    pub frame: Option<u32>,
    /// Whether the disc track at this frame is CD-DA audio.
    pub audio: bool,
    /// Validated 12-byte Q subchannel for this frame, or `None` when absent/invalid CRC.
    pub subq: Option<[u8; 12]>,
    /// Raw 2,352-byte main channel, or a guest-visible read/seek error.
    pub data: Result<[u8; RAW_SECTOR_BYTES], SectorError>,
    /// Optional 16 trailing bytes for 2,368-byte frames (defaults to zeros; Q5 unknown).
    pub extra: [u8; 16],
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum StreamState {
    #[default]
    Idle,
    Seeking {
        target: u32,
    },
    Streaming,
    PausePending,
    Paused,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StagedFrame {
    pub(crate) bytes: Vec<u8>,
    pub(crate) cursor: usize,
    pub(crate) sequence: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PendingBridge {
    pub(crate) is_read: bool,
    pub(crate) addr: u16,
    pub(crate) data: u8,
    pub(crate) remaining_clocks: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Cd {
    // 8051 bridge registers (+0x00..=+0x0C)
    pub(crate) if51_config: u8,
    pub(crate) if51_addr: u16,
    pub(crate) if51_data: u8,
    pub(crate) pending_bridge: Option<PendingBridge>,

    // Servo internal registers and DSP program memory
    pub(crate) speed: u8,
    pub(crate) skip_count: u16,
    pub(crate) dsp_reply: u16,
    pub(crate) dsp_regs: [u8; 10],
    pub(crate) dsp_memory: BTreeMap<u16, u32>,
    pub(crate) lfsr: u32,
    pub(crate) q_subchannel: [u8; 12],
    pub(crate) flags: u8,

    // CDDSP registers (+0x40..=+0x54)
    pub(crate) dsp_config: u32,
    pub(crate) dsp_control: u32,
    pub(crate) seek_mm: u8,
    pub(crate) seek_ss: u8,
    pub(crate) seek_ff: u8,
    pub(crate) dsp_status: u32,

    // CD DMA registers (+0x60..=+0x80) and MIU base
    pub(crate) buf_btm: u32,
    pub(crate) buf_top: u32,
    pub(crate) write_ptr: u32,
    pub(crate) frame_size: u16,
    pub(crate) frame_cnt: u16,
    pub(crate) irq_mask: u32,
    pub(crate) irq_sts: u32,
    pub(crate) aux_ctrl: u32,
    pub(crate) miu_base: u32,

    // Runtime state
    pub(crate) drive: DriveStatus,
    pub(crate) stream: StreamState,
    pub(crate) batch_remaining: Option<u8>,
    pub(crate) staged: Option<StagedFrame>,
    pub(crate) dma_seq: u64,
    pub(crate) commands: [Option<ServoCommand>; COMMAND_QUEUE_CAP],
    pub(crate) cmd_head: u8,
    pub(crate) cmd_len: u8,
}

const FLAG_Q_READY: u8 = 1 << 0;
const FLAG_FRAME_FOUND: u8 = 1 << 1;
const FLAG_CNT_ARMED: u8 = 1 << 2;

impl Default for Cd {
    fn default() -> Self {
        Self {
            if51_config: 0,
            if51_addr: 0,
            if51_data: 0,
            pending_bridge: None,
            speed: 1,
            skip_count: 0,
            dsp_reply: 0,
            dsp_regs: [0; 10],
            dsp_memory: BTreeMap::new(),
            lfsr: 0x2905_2006,
            q_subchannel: [0; 12],
            flags: 0,
            dsp_config: 0,
            dsp_control: 0,
            seek_mm: 0,
            seek_ss: 0,
            seek_ff: 0,
            dsp_status: 0,
            buf_btm: 0,
            buf_top: 0,
            write_ptr: 0,
            frame_size: 0,
            frame_cnt: 0,
            irq_mask: 0,
            irq_sts: 0,
            aux_ctrl: 0,
            miu_base: 0,
            drive: DriveStatus::default(),
            stream: StreamState::Idle,
            batch_remaining: None,
            staged: None,
            dma_seq: 1,
            commands: [None; COMMAND_QUEUE_CAP],
            cmd_head: 0,
            cmd_len: 0,
        }
    }
}

fn physical_addr(addr: u32) -> u32 {
    if (0x8000_0000..=0xbfff_ffff).contains(&addr) {
        addr & 0x1fff_ffff
    } else {
        addr
    }
}

fn low8(value: u32) -> u8 {
    value.to_le_bytes()[0]
}

fn low16(value: u32) -> u16 {
    let [lo, hi, ..] = value.to_le_bytes();
    u16::from_le_bytes([lo, hi])
}

/// Decode packed BCD `MM:SS:FF` into an absolute 75 Hz frame, rejecting
/// non-BCD nibbles, seconds >= 60, or frames >= 75.
#[must_use]
pub fn decode_bcd_msf(mm: u8, ss: u8, ff: u8) -> Option<u32> {
    let digit = |byte: u8| {
        let hi = byte >> 4;
        let lo = byte & 0x0f;
        (hi < 10 && lo < 10).then(|| u32::from(hi) * 10 + u32::from(lo))
    };
    let m = digit(mm)?;
    let s = digit(ss)?;
    let f = digit(ff)?;
    (s < 60 && f < 75).then_some((m * 60 + s) * 75 + f)
}

/// Mode 1 ECMA-130 EDC (polynomial `0xD801_8001` reflected) over bytes `0..2064`.
fn mode1_edc(bytes: &[u8]) -> u32 {
    let mut crc = 0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xd801_8001 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    crc
}

fn bridge_clocks(config: u8) -> u8 {
    if config == 0 {
        return 0;
    }
    let m = ((config >> 6) & 3) + 1;
    let n = (((config >> 4) & 3) + 1) * 2;
    let p = (((config >> 2) & 3) + 1) * 2;
    let q = match config & 3 {
        0 => 2,
        1 => 4,
        2 => 8,
        _ => 16,
    };
    m + n + p + q
}

impl Cd {
    fn bump_dma_seq(&mut self) -> u64 {
        self.dma_seq = self.dma_seq.wrapping_add(1).max(1);
        self.dma_seq
    }

    pub(super) const fn drive_status(&self) -> DriveStatus {
        self.drive
    }

    pub(super) fn restore_drive_status(&mut self, status: DriveStatus) {
        self.drive = status;
    }

    pub(super) fn reset(&mut self) {
        let miu = self.miu_base;
        let drive = self.drive;
        let next_seq = self.dma_seq.wrapping_add(1).max(1);
        *self = Self {
            miu_base: miu,
            drive,
            dma_seq: next_seq,
            ..Self::default()
        };
        self.push_command(ServoCommand::Stop);
        self.push_command(ServoCommand::SetSpeed(1));
    }

    pub(super) const fn miu_base(&self) -> u32 {
        self.miu_base
    }

    pub(super) fn set_miu_base(&mut self, value: u32) {
        self.miu_base = value & 0x00ff_ff00;
    }

    pub(super) const fn irq_asserted(&self) -> bool {
        (self.irq_sts & !self.irq_mask) & IRQ_MASK != 0
    }

    pub(super) const fn speed(&self) -> u8 {
        self.speed
    }

    pub(super) const fn is_cdda_mode(&self) -> bool {
        self.dsp_config & CFG_NO_SYNC_CDDA != 0
    }

    pub(super) fn cdda_streaming(&self) -> bool {
        self.is_cdda_mode()
            && matches!(
                self.stream,
                StreamState::Streaming | StreamState::PausePending
            )
    }

    fn push_command(&mut self, cmd: ServoCommand) {
        let cap = COMMAND_QUEUE_CAP;
        if usize::from(self.cmd_len) == cap {
            self.cmd_head = u8::try_from((usize::from(self.cmd_head) + 1) % cap).unwrap_or(0);
            self.cmd_len -= 1;
        }
        let tail = (usize::from(self.cmd_head) + usize::from(self.cmd_len)) % cap;
        self.commands[tail] = Some(cmd);
        self.cmd_len += 1;
    }

    pub(super) fn take_command(&mut self) -> Option<ServoCommand> {
        if self.cmd_len == 0 {
            return None;
        }
        let head = usize::from(self.cmd_head);
        let cmd = self.commands[head].take();
        self.cmd_head = u8::try_from((head + 1) % COMMAND_QUEUE_CAP).unwrap_or(0);
        self.cmd_len -= 1;
        cmd
    }

    pub(super) fn clock_27m(&mut self) {
        let Some(mut pending) = self.pending_bridge else {
            return;
        };
        if pending.remaining_clocks > 1 {
            pending.remaining_clocks -= 1;
            self.pending_bridge = Some(pending);
            return;
        }
        self.pending_bridge = None;
        self.execute_bridge(pending.is_read, pending.addr, pending.data);
    }

    fn step_lfsr(&mut self) -> u8 {
        let mut x = self.lfsr;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.lfsr = if x == 0 { 0x2905_2006 } else { x };
        self.lfsr.to_le_bytes()[0]
    }

    fn execute_bridge(&mut self, is_read: bool, addr: u16, data: u8) {
        if is_read {
            self.if51_data = self.servo_read(addr & 0x0fff);
        } else {
            self.servo_write(addr & 0x0fff, data);
        }
    }

    fn servo_read(&mut self, addr: u16) -> u8 {
        match addr {
            0x079 => match self.drive {
                DriveStatus::LidOpen => 0x00,
                DriveStatus::NoDisc => 0x01,
                DriveStatus::SpinningUp | DriveStatus::Seeking => 0x61,
                DriveStatus::Ready => 0xe3,
            },
            0x07b => {
                if self.drive.has_disc() {
                    0x06
                } else {
                    0x00
                }
            }
            0x07c => self.dsp_reply.to_be_bytes()[0],
            0x07d => self.dsp_reply.to_be_bytes()[1],
            0x082 => {
                if self.drive.is_lid_open() {
                    0x00
                } else {
                    0x04
                }
            }
            0x083 => self.step_lfsr(),
            0x307 => u8::from(self.flags & FLAG_FRAME_FOUND != 0),
            0x340..=0x34b => self.q_subchannel[usize::from(addr - 0x340)],
            0x34c => {
                if !self.drive.is_lid_open() && self.flags & FLAG_Q_READY != 0 {
                    0x40
                } else {
                    0x00
                }
            }
            0x41f => 0xff,
            0x506 => 0x04,
            0x500..=0x509 => self.dsp_regs[usize::from(addr - 0x500)],
            _ => 0x00,
        }
    }

    fn servo_write(&mut self, addr: u16, data: u8) {
        match addr {
            0x013 => {
                if data & 0x01 != 0 {
                    let magnitude = i32::from(self.skip_count);
                    let delta = if data & 0x10 != 0 {
                        -magnitude
                    } else {
                        magnitude
                    };
                    self.push_command(ServoCommand::Skip(delta));
                }
            }
            0x020 => {
                let speed = 1_u8 << (data & 0x03);
                if speed != self.speed {
                    self.speed = speed;
                    self.push_command(ServoCommand::SetSpeed(speed));
                }
            }
            0x030 => {
                if data == 0x13 {
                    self.dsp_reply = 8;
                } else if self.drive.has_disc() {
                    self.dsp_reply = 100;
                } else {
                    self.dsp_reply = 0;
                }
            }
            0x032 => self.dsp_reply = 0x0102,
            0x19a => self.skip_count = (self.skip_count & 0x00ff) | (u16::from(data) << 8),
            0x29a => self.skip_count = (self.skip_count & 0xff00) | u16::from(data),
            0x307 => self.flags &= !FLAG_FRAME_FOUND,
            0x505 => {
                let dsp_addr = u16::from_be_bytes([self.dsp_regs[0], self.dsp_regs[1]]);
                match data & 0x0f {
                    0x02 => {
                        let word = (u32::from(self.dsp_regs[2]) << 16)
                            | (u32::from(self.dsp_regs[3]) << 8)
                            | u32::from(self.dsp_regs[4]);
                        if word == 0 {
                            self.dsp_memory.remove(&dsp_addr);
                        } else {
                            self.dsp_memory.insert(dsp_addr, word);
                        }
                    }
                    0x03 => {
                        let word = self.dsp_memory.get(&dsp_addr).copied().unwrap_or(0);
                        let [b0, b1, b2, _] = word.to_le_bytes();
                        self.dsp_regs[7] = b2;
                        self.dsp_regs[8] = b1;
                        self.dsp_regs[9] = b0;
                    }
                    _ => {}
                }
            }
            0x500..=0x509 => self.dsp_regs[usize::from(addr - 0x500)] = data,
            _ => {}
        }
    }

    pub(super) fn set_drive_status(&mut self, status: DriveStatus) {
        let opened = !self.drive.is_lid_open() && status.is_lid_open();
        self.drive = status;
        if opened {
            self.flags &= !(FLAG_Q_READY | FLAG_FRAME_FOUND);
            self.q_subchannel = [0; 12];
            let was_seeking = matches!(self.stream, StreamState::Seeking { .. });
            let was_active = !matches!(self.stream, StreamState::Idle) || self.staged.is_some();
            if was_seeking {
                self.dsp_status |= STS_SEEK_LOST;
            }
            if was_active {
                self.irq_sts |= IRQ_LID_OPEN | IRQ_ERROR;
            }
            self.stream = StreamState::Idle;
            self.batch_remaining = None;
            self.staged = None;
            let _ = self.bump_dma_seq();
        }
    }

    pub(super) fn deliver_sector(&mut self, arrival: &SectorArrival) {
        if self.drive.is_lid_open() {
            return;
        }
        if let Some(subq) = arrival.subq {
            self.q_subchannel = subq;
            self.flags |= FLAG_Q_READY;
        } else {
            self.flags &= !FLAG_Q_READY;
        }

        match self.stream {
            StreamState::Idle | StreamState::Paused | StreamState::PausePending => {}
            StreamState::Seeking { target } => match arrival.data {
                Err(SectorError::LidOpen) => {
                    self.dsp_status |= STS_SEEK_LOST;
                    self.irq_sts |= IRQ_LID_OPEN | IRQ_ERROR;
                    self.stream = StreamState::Idle;
                    self.batch_remaining = None;
                }
                Err(SectorError::SeekLost | SectorError::Unreadable) => {
                    self.dsp_status |= STS_SEEK_LOST;
                    self.irq_sts |= IRQ_ERROR;
                    self.stream = StreamState::Idle;
                    self.batch_remaining = None;
                }
                Ok(ref raw) => {
                    if arrival.frame != Some(target) {
                        return;
                    }
                    self.dsp_status |= STS_SEEK_FOUND;
                    self.irq_sts |= IRQ_SEEK_FOUND;
                    self.stream = StreamState::Streaming;
                    self.stage_received_frame(raw, &arrival.extra);
                }
            },
            StreamState::Streaming => match arrival.data {
                Err(SectorError::LidOpen) => {
                    self.irq_sts |= IRQ_LID_OPEN | IRQ_ERROR;
                    self.stream = StreamState::Idle;
                    self.batch_remaining = None;
                    self.staged = None;
                    let _ = self.bump_dma_seq();
                }
                Err(SectorError::SeekLost) => {
                    self.dsp_status |= STS_SEEK_LOST;
                    self.irq_sts |= IRQ_ERROR;
                    self.stream = StreamState::Idle;
                    self.batch_remaining = None;
                }
                Err(SectorError::Unreadable) => {
                    self.dsp_status |= STS_CRC_ERR | STS_LAST_ERR;
                    self.irq_sts |= IRQ_ERROR;
                }
                Ok(ref raw) => {
                    self.stage_received_frame(raw, &arrival.extra);
                }
            },
        }
    }

    fn stage_received_frame(&mut self, raw: &[u8; RAW_SECTOR_BYTES], extra: &[u8; 16]) {
        if self.staged.is_some() {
            self.dsp_status |= STS_OVERFLOW;
            self.irq_sts |= IRQ_ERROR;
            return;
        }

        if self.is_cdda_mode() {
            self.dsp_status &= !STS_LAST_ERR;
        } else {
            if raw[..12] != MODE1_SYNC {
                self.dsp_status |= STS_CRC_ERR | STS_LAST_ERR;
                self.irq_sts |= IRQ_ERROR;
                return;
            }
            if raw[15] == 1 {
                let stored = u32::from_le_bytes([raw[2064], raw[2065], raw[2066], raw[2067]]);
                let exempt_zero = stored == 0 && self.dsp_config & CFG_SPECIAL_CRC != 0;
                if !exempt_zero && stored != mode1_edc(&raw[..2064]) {
                    self.dsp_status |= STS_CRC_ERR | STS_LAST_ERR;
                    self.irq_sts |= IRQ_ERROR;
                } else {
                    self.dsp_status &= !STS_LAST_ERR;
                }
            } else {
                self.dsp_status &= !STS_LAST_ERR;
            }
        }

        let target_len = if self.frame_size == 0 {
            if self.is_cdda_mode() {
                RAW_SECTOR_BYTES
            } else {
                0
            }
        } else {
            usize::from(self.frame_size).min(MAX_FRAME_BYTES)
        };

        if target_len == 0 {
            self.complete_frame_delivery();
            return;
        }

        if self.buf_top < self.buf_btm {
            self.dsp_status |= STS_LAST_ERR;
            self.irq_sts |= IRQ_ERROR;
            return;
        }

        let mut bytes = vec![0_u8; target_len];
        let main_copy = target_len.min(RAW_SECTOR_BYTES);
        bytes[..main_copy].copy_from_slice(&raw[..main_copy]);
        if target_len > RAW_SECTOR_BYTES {
            let extra_len = (target_len - RAW_SECTOR_BYTES).min(extra.len());
            bytes[RAW_SECTOR_BYTES..RAW_SECTOR_BYTES + extra_len]
                .copy_from_slice(&extra[..extra_len]);
        }

        let seq = self.bump_dma_seq();
        self.staged = Some(StagedFrame {
            bytes,
            cursor: 0,
            sequence: seq,
        });
    }

    fn next_beat(&self) -> Option<(CdRequest, usize, u32)> {
        let frame = self.staged.as_ref()?;
        let remaining = frame.bytes.len().checked_sub(frame.cursor)?;
        if remaining == 0 || self.buf_top < self.buf_btm {
            return None;
        }
        let ptr = if self.write_ptr > self.buf_top {
            self.buf_btm
        } else {
            self.write_ptr
        };
        let aligned = ptr & !3;
        let lane0 = usize::try_from(ptr & 3).ok()?;
        let max_word = 4 - lane0;
        let room_to_top = u64::from(self.buf_top) - u64::from(ptr) + 1;
        let max_ring = usize::try_from(room_to_top.min(4)).ok()?;
        let count = max_word.min(max_ring).min(remaining);

        let mut data = 0_u32;
        let mut mask = 0_u32;
        for i in 0..count {
            let shift = (lane0 + i) * 8;
            data |= u32::from(frame.bytes[frame.cursor + i]) << shift;
            mask |= 0xff_u32 << shift;
        }

        let next_ptr =
            if u64::from(ptr) + u64::try_from(count).unwrap_or(0) > u64::from(self.buf_top) {
                self.buf_btm
            } else {
                ptr.wrapping_add(u32::try_from(count).unwrap_or(0))
            };

        Some((
            CdRequest {
                address: physical_addr(aligned),
                data,
                mask,
                sequence: frame.sequence,
            },
            count,
            next_ptr,
        ))
    }

    pub(super) fn pending_request(&self) -> Option<CdRequest> {
        self.next_beat().map(|(req, _, _)| req)
    }

    pub(super) fn owns(&self, request: CdRequest) -> bool {
        self.staged
            .as_ref()
            .is_some_and(|frame| frame.sequence == request.sequence)
    }

    pub(super) fn reply(&mut self, request: CdRequest, ok: bool) {
        if !self.owns(request) {
            return;
        }
        if !ok {
            self.staged = None;
            let _ = self.bump_dma_seq();
            self.dsp_status |= STS_LAST_ERR;
            self.irq_sts |= IRQ_ERROR;
            self.stream = StreamState::Idle;
            self.batch_remaining = None;
            return;
        }
        let Some((expected, count, next_ptr)) = self.next_beat() else {
            return;
        };
        if expected != request {
            return;
        }
        self.write_ptr = next_ptr;
        let finished = if let Some(frame) = self.staged.as_mut() {
            frame.cursor += count;
            frame.cursor >= frame.bytes.len()
        } else {
            false
        };
        if finished {
            self.staged = None;
            self.complete_frame_delivery();
        }
    }

    fn complete_frame_delivery(&mut self) {
        self.flags |= FLAG_FRAME_FOUND;
        if self.frame_cnt > 0 {
            self.frame_cnt -= 1;
            if self.frame_cnt == 0 {
                self.irq_sts |= IRQ_DMA_DONE;
            }
        } else if self.flags & FLAG_CNT_ARMED == 0 {
            self.irq_sts |= IRQ_DMA_DONE;
        }

        if let Some(rem) = self.batch_remaining.as_mut() {
            *rem = rem.saturating_sub(1);
            if *rem == 0 {
                self.batch_remaining = None;
                self.stream = StreamState::Idle;
                self.push_command(ServoCommand::Pause);
                return;
            }
        }

        if self.stream == StreamState::PausePending {
            self.stream = StreamState::Paused;
            self.push_command(ServoCommand::Pause);
        }
    }

    pub(super) fn read(&self, offset: u32) -> Option<u32> {
        Some(match offset {
            0x00 => u32::from(self.if51_config),
            0x04 => u32::from(self.if51_addr),
            0x08 => u32::from(self.if51_data),
            0x0c => u32::from(self.pending_bridge.is_some()),
            0x40 => self.dsp_config,
            0x44 => self.dsp_control,
            0x48 => u32::from(self.seek_mm),
            0x4c => u32::from(self.seek_ss),
            0x50 => u32::from(self.seek_ff),
            0x54 => self.dsp_status,
            0x60 => self.buf_btm,
            0x64 => self.buf_top,
            0x68 => self.write_ptr,
            0x6c => u32::from(self.frame_size),
            0x70 => u32::from(self.frame_cnt),
            0x74 => self.irq_mask,
            0x78 => self.irq_sts,
            0x80 => self.aux_ctrl,
            _ => return None,
        })
    }

    pub(super) fn read_bus(&mut self, offset: u32) -> Option<u32> {
        if offset == 0x78 {
            let value = self.irq_sts;
            self.irq_sts = 0;
            return Some(value);
        }
        self.read(offset)
    }

    pub(super) fn write(&mut self, offset: u32, value: u32, driven: u32, mask: u32) -> bool {
        match offset {
            0x00 => self.if51_config = low8(value),
            0x04 => self.if51_addr = low16(value),
            0x08 => self.if51_data = low8(value),
            0x0c => {
                if low8(mask) == 0 {
                    return true;
                }
                let is_read = value & 1 != 0;
                let clocks = bridge_clocks(self.if51_config);
                if clocks == 0 {
                    self.pending_bridge = None;
                    self.execute_bridge(is_read, self.if51_addr, self.if51_data);
                } else {
                    self.pending_bridge = Some(PendingBridge {
                        is_read,
                        addr: self.if51_addr,
                        data: self.if51_data,
                        remaining_clocks: clocks,
                    });
                }
            }
            0x40 => self.dsp_config = value & 0xffff,
            0x44 => self.write_dsp_control(value),
            0x48 => self.seek_mm = low8(value),
            0x4c => self.seek_ss = low8(value),
            0x50 => self.seek_ff = low8(value),
            0x54 => self.dsp_status &= !(driven & STS_MASK),
            0x60 => {
                self.buf_btm = value;
                if self.staged.is_some() {
                    let _ = self.bump_dma_seq();
                    self.staged = None;
                }
            }
            0x64 => {
                self.buf_top = value;
                if self.staged.is_some() {
                    let _ = self.bump_dma_seq();
                    self.staged = None;
                }
            }
            0x68 => {
                self.write_ptr = value;
                if self.staged.is_some() {
                    let _ = self.bump_dma_seq();
                    self.staged = None;
                }
            }
            0x6c => self.frame_size = low16(value),
            0x70 => {
                self.frame_cnt = low16(value);
                if self.frame_cnt > 0 {
                    self.flags |= FLAG_CNT_ARMED;
                } else {
                    self.flags &= !FLAG_CNT_ARMED;
                }
            }
            0x74 => self.irq_mask = value & IRQ_MASK,
            0x80 => self.aux_ctrl = value,
            _ => return false,
        }
        true
    }

    fn write_dsp_control(&mut self, value: u32) {
        self.dsp_control = value & 0xff7f;
        let sector_count = u8::try_from((value >> 8) & 0xff).unwrap_or(0);
        if value & CTRL_RESET != 0 {
            self.stream = StreamState::Idle;
            self.batch_remaining = None;
            self.staged = None;
            self.dsp_status = 0;
            self.irq_sts = 0;
            self.flags &= !FLAG_FRAME_FOUND;
            let _ = self.bump_dma_seq();
            self.push_command(ServoCommand::Stop);
            return;
        }
        if value & CTRL_STOP != 0 {
            self.stream = StreamState::Idle;
            self.batch_remaining = None;
            self.staged = None;
            let _ = self.bump_dma_seq();
            self.push_command(ServoCommand::Stop);
            return;
        }
        if value & CTRL_PAUSE != 0 {
            if self.staged.is_some() {
                self.stream = StreamState::PausePending;
            } else if !matches!(self.stream, StreamState::Idle) {
                self.stream = StreamState::Paused;
                self.push_command(ServoCommand::Pause);
            }
            return;
        }

        self.batch_remaining = (sector_count > 0).then_some(sector_count);
        if value & CTRL_SEEK != 0 {
            if self.drive.is_lid_open() {
                self.dsp_status |= STS_SEEK_LOST;
                self.irq_sts |= IRQ_LID_OPEN | IRQ_ERROR;
                self.stream = StreamState::Idle;
                self.batch_remaining = None;
                return;
            }
            let Some(target) = decode_bcd_msf(self.seek_mm, self.seek_ss, self.seek_ff) else {
                self.dsp_status |= STS_SEEK_LOST;
                self.irq_sts |= IRQ_ERROR;
                self.stream = StreamState::Idle;
                self.batch_remaining = None;
                return;
            };
            self.dsp_status &= !(STS_SEEK_FOUND | STS_SEEK_LOST);
            if self.staged.is_some() {
                self.staged = None;
                let _ = self.bump_dma_seq();
            }
            self.stream = StreamState::Seeking { target };
            self.push_command(ServoCommand::Seek(target));
        } else if value & (CTRL_RECEIVE | CTRL_FREERUN) != 0 {
            if self.drive.is_lid_open() {
                self.irq_sts |= IRQ_LID_OPEN | IRQ_ERROR;
                self.stream = StreamState::Idle;
                self.batch_remaining = None;
                return;
            }
            self.stream = StreamState::Streaming;
            self.push_command(ServoCommand::Receive);
        } else if matches!(self.stream, StreamState::Paused | StreamState::PausePending) {
            self.stream = StreamState::Streaming;
            self.push_command(ServoCommand::Receive);
        }
    }
}

impl Spg290 {
    /// Next physical aligned 32-bit SDRAM write requested by CD DMA.
    /// A gated CD clock or disabled memory hides requests without cancelling a
    /// held grant.
    #[must_use]
    pub fn cd_request(&self) -> Option<CdRequest> {
        if self.clocks[0x44 / 4] == 3 && self.memory_enabled() {
            self.cd.pending_request()
        } else {
            None
        }
    }

    /// Validate a held CD DMA bus grant before committing its write, including
    /// across CD reset, `STOP`, lid-open abort, or ring pointer reprogramming.
    /// A full `Reset::System` resets the entire chip (including sequence
    /// numbering) and callers must discard held grants on `Reset::System`.
    #[must_use]
    pub fn cd_owns(&self, request: CdRequest) -> bool {
        self.clocks[0x44 / 4] & 2 != 0 && self.cd.owns(request)
    }

    /// Retire one CD DMA SDRAM write beat (`ok = true` on ready, `false` on
    /// bus error). Stale or gated replies are ignored.
    pub fn cd_reply(&mut self, request: CdRequest, ok: bool) {
        if self.clocks[0x44 / 4] == 3 && self.memory_enabled() {
            self.cd.reply(request, ok);
        }
    }

    /// Update the mechanical drive pins visible to the CD servo bridge.
    /// Transitioning `lid_open` from `false` to `true` aborts active seeks and
    /// in-flight CD DMA immediately.
    pub fn set_cd_drive_status(&mut self, status: DriveStatus) {
        self.cd.set_drive_status(status);
    }

    /// Pop the next pending servo/drive command emitted by register writes.
    #[must_use]
    pub fn take_cd_command(&mut self) -> Option<ServoCommand> {
        self.cd.take_command()
    }

    /// Deliver one synchronized optical sector arrival (Q subchannel and main
    /// channel or guest-visible error) into the SPG290A CDDSP.
    pub fn deliver_cd_sector(&mut self, arrival: &SectorArrival) {
        if self.clocks[0x44 / 4] == 3 {
            self.cd.deliver_sector(arrival);
        }
    }

    /// Whether CDDSP is actively streaming in CD-DA mode (`SYNC = 1`).
    #[must_use]
    pub fn cd_cdda_streaming(&self) -> bool {
        self.clocks[0x44 / 4] == 3 && self.cd.cdda_streaming()
    }

    /// Current programmed optical speed multiplier (`1`, `2`, `4`, or `8`).
    #[must_use]
    pub fn cd_speed(&self) -> u8 {
        self.cd.speed()
    }
}
