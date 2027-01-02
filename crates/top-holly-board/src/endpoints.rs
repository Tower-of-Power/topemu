// SPDX-License-Identifier: MPL-2.0
//! # Static board endpoint contract and synthetic test adapter
//!
//! ## Overview
//!
//! [`BoardEndpoints`] separates board-specific peripherals (boot ROM/flash,
//! backup SRAM/flash, G1 cartridge/drive registers and DMA unit source, Maple
//! bus bridge/ports, G2 expansion/cabinet I/O, external audio injection, SH-4
//! GPIO pin sense and board-local deadlines) from the shared SH-4 / Holly /
//! `PowerVR2` / AICA runner (`docs/research/atomiswave/plan.md` §2.3 R2,
//! `docs/research/naomi/plan.md` §2).
//!
//! Every method is statically dispatched through generic type parameters — no
//! trait objects (`dyn`) enter the core board loop.
//!
//! [`SyntheticEndpoints`] provides a deterministic, programmable test adapter
//! with boot memory, backup RAM/SRAM, G1 registers, a stallable [`SyntheticG1`]
//! DMA stream, a raw/controller [`SyntheticMaple`] responder and optional G2
//! RAM so standalone board tests can exercise Dreamcast, Atomiswave and NAOMI
//! profiles without external media.
//!
//! ## Behaviour and quirks
//!
//! 1. **Side-effect-free peek.** `peek_boot`, `peek_backup`, `peek_g1_reg` and
//!    `peek_g2` take `&self` and must never mutate flash FSMs, PIO auto-advance
//!    latches, serial EEPROM shifters or coin counters (`atomiswave/plan.md`
//!    §2.3 R2, `naomi/plan.md` §5 M1).
//! 2. **G1 readiness vs. commit.** [`BoardEndpoints::g1`] /
//!    [`BoardEndpoints::g1_mut`] expose a `top_holly::bus_dma::G1Endpoint`
//!    directly so Holly's `g1_readiness_with` and `g1_step_with` enforce
//!    pending retries, protection checks and once-only post-commit advancement.
//! 3. **Raw Maple and standard controllers.** [`SyntheticMaple`] supports
//!    scripted raw replies (such as NAOMI MIE vendor command `0x86` with
//!    delayed or multi-chunk replies) as well as synchronous
//!    `top_maple::Controller` responders when no script is queued.
//!
//! ## References
//!
//! - \[1] `docs/research/atomiswave/plan.md` §2.3 R2.
//! - \[2] `docs/research/naomi/plan.md` §§2.1, 2.3, 5 M1.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use top_holly::bus_dma::{Channel, G1Endpoint, G1Fault, G1Readiness, Move, UNIT_BYTES};
use top_holly::maple::{MapleEndpoint, MapleReplyPoll, Pattern, RawHeader};
use top_maple::Controller;
use top_maple::device::Device;
use top_maple::frame::{Address, Command, MAX_PAYLOAD_WORDS};

/// Static board-specific peripheral adapter supplied to [`crate::HollyBoard`].
pub trait BoardEndpoints {
    /// G1 DMA unit endpoint (GD-ROM drive, Atomiswave ROM board, NAOMI cart/DIMM).
    type G1: G1Endpoint;
    /// Maple bus endpoint (Dreamcast controllers, Atomiswave JAMMA I/O, NAOMI MIE).
    type Maple: MapleEndpoint;

    /// Reads `width` bytes (`1`, `2` or `4`) from the boot ROM / flash window
    /// at byte `offset` from `0x0000_0000`, returned in the low bytes of the
    /// little-endian word.
    fn read_boot(&mut self, offset: u32, width: u8, now: u64) -> u32;

    /// Writes `width` bytes (`1`, `2` or `4`) to the boot ROM / flash window
    /// at byte `offset` from `0x0000_0000`.
    fn write_boot(&mut self, offset: u32, width: u8, value: u32, now: u64);

    /// Side-effect-free peek of `width` bytes from the boot window.
    fn peek_boot(&self, offset: u32, width: u8) -> u32;

    /// The boot window is plain memory now: a read gives what
    /// [`Self::peek_boot`] gives and changes nothing, whatever the time, until
    /// the next write to the window or a restored state. A flash says so only in
    /// read-array mode, with no command begun and no operation in progress.
    fn boot_reads_array(&self) -> bool {
        false
    }

    /// Reads `width` bytes (`1`, `2` or `4`) from the backup flash / battery
    /// SRAM window at byte `offset` from `0x0020_0000`.
    fn read_backup(&mut self, offset: u32, width: u8, now: u64) -> u32;

    /// Writes `width` bytes (`1`, `2` or `4`) to the backup flash / battery
    /// SRAM window at byte `offset` from `0x0020_0000`.
    fn write_backup(&mut self, offset: u32, width: u8, value: u32, now: u64);

    /// Side-effect-free peek of `width` bytes from the backup window.
    fn peek_backup(&self, offset: u32, width: u8) -> u32;

    /// Reads `width` bytes (`1`, `2` or `4`) from the G1 device register window
    /// at byte `offset` from `0x005F_7000`.
    fn read_g1_reg(&mut self, offset: u32, width: u8, now: u64) -> u32;

    /// Writes `width` bytes (`1`, `2` or `4`) to the G1 device register window
    /// at byte `offset` from `0x005F_7000`.
    fn write_g1_reg(&mut self, offset: u32, width: u8, value: u32, now: u64);

    /// Side-effect-free peek of `width` bytes from the G1 device register window.
    fn peek_g1_reg(&self, offset: u32, width: u8) -> u32;

    /// Shared reference to the G1 DMA unit endpoint (side-effect-free polling).
    fn g1(&self) -> &Self::G1;

    /// Mutable reference to the G1 DMA unit endpoint (post-commit advancement).
    fn g1_mut(&mut self) -> &mut Self::G1;

    /// Shared reference to the Maple bus endpoint.
    fn maple(&self) -> &Self::Maple;

    /// Mutable reference to the Maple bus endpoint.
    fn maple_mut(&mut self) -> &mut Self::Maple;

    /// Reads `width` bytes from a G2 modem/cabinet (`0x0060_0000..=0x0060_07FF`)
    /// or expansion (`0x0100_0000..`, `0x1400_0000..`) physical address.
    ///
    /// Returning `None` indicates an unpopulated address; Holly raises
    /// `error::G2_CPU_ACCESS_TIME_OUT` and returns all ones.
    fn read_g2(&mut self, physical: u32, width: u8, now: u64) -> Option<u32> {
        let _ = (physical, width, now);
        None
    }

    /// Writes `width` bytes to a G2 modem/cabinet or expansion address.
    ///
    /// Returning `false` indicates an unpopulated address; Holly raises
    /// `error::G2_CPU_ACCESS_TIME_OUT`.
    fn write_g2(&mut self, physical: u32, width: u8, value: u32, now: u64) -> bool {
        let _ = (physical, width, value, now);
        false
    }

    /// Side-effect-free peek of a G2 modem/cabinet or expansion address.
    fn peek_g2(&self, physical: u32, width: u8) -> Option<u32> {
        let _ = (physical, width);
        None
    }

    /// Services a 32-byte device-to-memory G2 external DMA burst.
    ///
    /// Returning `false` triggers Holly's G2 DMA timeout error and `0xFF` fill.
    fn g2_dma_read(
        &mut self,
        channel: Channel,
        physical: u32,
        out: &mut [u8; UNIT_BYTES],
        now: u64,
    ) -> bool {
        let _ = (channel, physical, out, now);
        false
    }

    /// Whether a memory-to-device G2 external DMA burst at `physical` is
    /// accepted before Holly reads the source burst.
    fn g2_accepts_dma_write(&self, channel: Channel, physical: u32) -> bool {
        let _ = (channel, physical);
        false
    }

    /// Services a 32-byte memory-to-device G2 external DMA burst.
    fn g2_dma_write(
        &mut self,
        channel: Channel,
        physical: u32,
        data: &[u8; UNIT_BYTES],
        now: u64,
    ) -> bool {
        let _ = (channel, physical, data, now);
        false
    }

    /// Current level of the G1 external interrupt line (`SB_ISTEXT` bit 0).
    /// Tracked independently of `SB_ISTNRM` bit 14 (`G1_DMA_DONE`).
    fn g1_external_irq(&self) -> bool {
        false
    }

    /// Current level of the G2 modem interrupt line (`SB_ISTEXT` bit 2).
    fn g2_modem_irq(&self) -> bool {
        false
    }

    /// Current level of the G2 expansion interrupt line (`SB_ISTEXT` bit 3).
    fn g2_expansion_irq(&self) -> bool {
        false
    }

    /// External stereo audio sample mixed into AICA at 44.1 kHz (CD-DA on
    /// Dreamcast / GD-ROM; silence `[0, 0]` on Atomiswave / NAOMI cartridges).
    fn external_audio_sample(&mut self, now: u64) -> [i16; 2] {
        let _ = now;
        [0, 0]
    }

    /// Computes observed SH-4 general-purpose port pin levels (`PDTRA`/`PDTRB`)
    /// given the processor's output enables and driven levels.
    fn port_levels(&self, outputs: u32, levels: u32) -> u32 {
        let _ = outputs;
        levels
    }

    /// Earliest board-local event deadline in the board's tick domain, if any.
    ///
    /// The interrupt lines of the endpoints change at such a deadline or in an
    /// access, and at no other time.
    fn next_event_at(&self) -> Option<u64> {
        None
    }

    /// Advances board-local peripherals to emulated tick `now`.
    fn step_to(&mut self, now: u64) {
        let _ = now;
    }

    /// Resets board-local peripherals on system reset.
    fn reset(&mut self) {}
}

/// Synthetic G1 DMA endpoint for standalone board testing.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SyntheticG1 {
    /// Device-to-memory source stream.
    pub stream: Vec<u8>,
    /// Current read cursor inside `stream`.
    pub cursor: usize,
    /// Bytes received by memory-to-device DMA transfers.
    pub written: Vec<u8>,
    /// Whether memory-to-device G1 DMA is allowed.
    pub allow_writes: bool,
    /// Optional tick before which `readiness` returns `Pending`.
    pub stall_until: Option<u64>,
    /// Current emulated tick (updated by [`BoardEndpoints::step_to`]).
    pub now: u64,
    /// Transfer duration reported in `G1Readiness::Ready` / `End`.
    pub transfer_ticks: u64,
    /// Optional forced fault returned before any transfer commit.
    pub forced_fault: Option<G1Fault>,
    /// Number of times `commit_unit` has been invoked.
    pub commit_calls: u32,
    /// Level of the G1 external interrupt line (`SB_ISTEXT` bit 0).
    pub external_irq: bool,
}

impl SyntheticG1 {
    /// Creates a read-only G1 endpoint backed by `stream` with per-unit tick
    /// cost `transfer_ticks`.
    #[must_use]
    pub fn new(stream: Vec<u8>, transfer_ticks: u64) -> Self {
        Self {
            stream,
            cursor: 0,
            written: Vec::new(),
            allow_writes: false,
            stall_until: None,
            now: 0,
            transfer_ticks,
            forced_fault: None,
            commit_calls: 0,
            external_irq: false,
        }
    }

    /// Remaining unread bytes in `stream`.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.stream.len().saturating_sub(self.cursor)
    }

    /// Resets the read cursor and commit counter without discarding `stream`.
    pub fn rewind(&mut self) {
        self.cursor = 0;
        self.written.clear();
        self.commit_calls = 0;
        self.external_irq = false;
    }
}

impl G1Endpoint for SyntheticG1 {
    fn readiness(&self, request: Move) -> G1Readiness {
        if let Some(fault) = self.forced_fault {
            return G1Readiness::Error(fault);
        }
        if !request.to_memory && !self.allow_writes {
            return G1Readiness::Error(G1Fault::UnsupportedDirection);
        }
        if let Some(retry_at) = self.stall_until.filter(|&retry_at| self.now < retry_at) {
            return G1Readiness::Pending {
                retry_at: Some(retry_at),
            };
        }
        if !request.to_memory {
            return G1Readiness::Ready {
                transfer_ticks: self.transfer_ticks,
            };
        }
        let rem = self.remaining();
        if rem >= UNIT_BYTES {
            G1Readiness::Ready {
                transfer_ticks: self.transfer_ticks,
            }
        } else {
            G1Readiness::End {
                valid_bytes: u8::try_from(rem).unwrap_or(0),
                transfer_ticks: self.transfer_ticks,
            }
        }
    }

    fn peek_unit(&self, request: Move, out: &mut [u8; UNIT_BYTES]) -> u8 {
        if !request.to_memory {
            return 0;
        }
        let available = self.remaining().min(UNIT_BYTES);
        out[..available].copy_from_slice(&self.stream[self.cursor..self.cursor + available]);
        out[available..].fill(0);
        u8::try_from(available).unwrap_or(0)
    }

    fn commit_unit(&mut self, request: Move, data: &[u8; UNIT_BYTES], valid_bytes: u8) {
        self.commit_calls = self.commit_calls.saturating_add(1);
        let len = usize::from(valid_bytes).min(UNIT_BYTES);
        if request.to_memory {
            self.cursor = self.cursor.saturating_add(len).min(self.stream.len());
        } else {
            self.written.extend_from_slice(&data[..len]);
        }
    }
}

/// One scripted response step for [`SyntheticMaple`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MapleScriptStep {
    /// Stay pending until tick `ready_at`.
    PendingUntil(u64),
    /// Return a reply chunk (`is_final = false` keeps continuation open across
    /// buffer boundaries).
    Chunk { words: Vec<u32>, is_final: bool },
    /// Declare silence until the host `SB_MSYS` timeout expires.
    Silent,
    /// Report a wire parity error (`PARITY_ERROR`).
    ParityError,
}

/// Synthetic Maple bus endpoint supporting both scripted raw vendor frames
/// (e.g. NAOMI MIE command `0x86`) and standard [`Controller`] devices.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SyntheticMaple {
    /// Raw transmitted frames recorded as `(port, words)`.
    pub submitted: Vec<(u8, Vec<u32>)>,
    /// Non-frame line patterns recorded as `(port, pattern)`.
    pub patterns: Vec<(u8, Pattern)>,
    /// Timed-out frames recorded as `(port, tick)`.
    pub timeouts: Vec<(u8, u64)>,
    /// Optional standard controllers mounted on ports `0..=3`.
    pub controllers: [Option<Controller>; 4],
    scripts: VecDeque<VecDeque<MapleScriptStep>>,
    active: VecDeque<MapleScriptStep>,
}

impl SyntheticMaple {
    /// Queues a scripted sequence of steps to answer the next submitted frame.
    pub fn push_script(&mut self, steps: Vec<MapleScriptStep>) {
        self.scripts.push_back(VecDeque::from(steps));
    }

    /// Mounts a standard `top-maple` controller on `port` (`0..=3`).
    pub fn mount_controller(&mut self, port: usize, controller: Controller) {
        if let Some(slot) = self.controllers.get_mut(port) {
            *slot = Some(controller);
        }
    }

    fn answer_from_controller(&mut self, port: u8, words: &[u32]) {
        let Some(&header_word) = words.first() else {
            return;
        };
        let header = RawHeader::from_word(header_word);
        let recipient = Address(header.recipient);
        if !recipient.is_main() || recipient.port() != port {
            return;
        }
        let Some(Some(controller)) = self.controllers.get_mut(usize::from(port)) else {
            return;
        };
        let declared = usize::from(header.payload_words).min(words.len().saturating_sub(1));
        let mut out = [0u32; MAX_PAYLOAD_WORDS];
        let reply = controller.request(header.command, &words[1..=declared], &mut out);
        if reply.command == Command::NoResponse {
            self.active.push_back(MapleScriptStep::Silent);
            return;
        }
        let reply_header = header.reply(reply.command as u8, reply.words);
        let mut frame = Vec::with_capacity(1 + usize::from(reply.words));
        frame.push(reply_header.to_word());
        frame.extend_from_slice(&out[..usize::from(reply.words)]);
        self.active.push_back(MapleScriptStep::Chunk {
            words: frame,
            is_final: true,
        });
    }
}

impl MapleEndpoint for SyntheticMaple {
    fn submit_frame(&mut self, port: u8, words: &[u32], _now: u64) {
        self.submitted.push((port, words.to_vec()));
        if let Some(script) = self.scripts.pop_front() {
            self.active = script;
        } else {
            self.active.clear();
            self.answer_from_controller(port, words);
        }
    }

    fn poll_reply(&mut self, _port: u8, now: u64, out: &mut [u32]) -> MapleReplyPoll {
        loop {
            match self.active.front() {
                None => return MapleReplyPoll::Silent,
                Some(&MapleScriptStep::PendingUntil(ready_at)) => {
                    if now < ready_at {
                        return MapleReplyPoll::Pending {
                            retry_at: Some(ready_at),
                        };
                    }
                    self.active.pop_front();
                }
                Some(MapleScriptStep::Silent) => {
                    self.active.pop_front();
                    return MapleReplyPoll::Silent;
                }
                Some(MapleScriptStep::ParityError) => {
                    self.active.pop_front();
                    return MapleReplyPoll::ParityError;
                }
                Some(MapleScriptStep::Chunk { .. }) => {
                    let Some(MapleScriptStep::Chunk { words, is_final }) = self.active.pop_front()
                    else {
                        unreachable!();
                    };
                    let count = words.len().min(out.len());
                    out[..count].copy_from_slice(&words[..count]);
                    return MapleReplyPoll::Chunk {
                        words: count,
                        is_final,
                    };
                }
            }
        }
    }

    fn line_pattern(&mut self, port: u8, pattern: Pattern, _now: u64) {
        self.patterns.push((port, pattern));
    }

    fn on_timeout(&mut self, port: u8, now: u64) {
        self.timeouts.push((port, now));
    }
}

/// Synthetic G2 external device backing (modem / cabinet I/O / expansion).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SyntheticG2 {
    /// Byte-addressed backing keyed by canonical folded physical address.
    pub memory: BTreeMap<u32, u8>,
    /// Whether G2 accesses succeed instead of raising a G2 timeout.
    pub enabled: bool,
    /// G2 modem external interrupt level (`SB_ISTEXT` bit 2).
    pub modem_irq: bool,
    /// G2 expansion external interrupt level (`SB_ISTEXT` bit 3).
    pub expansion_irq: bool,
}

/// Complete synthetic [`BoardEndpoints`] implementation for standalone tests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyntheticEndpoints {
    /// Programmable boot ROM / boot flash backing.
    pub boot: Vec<u8>,
    /// Whether writes to the boot window mutate `boot`.
    pub boot_writable: bool,
    /// Backup SRAM / flash backing.
    pub backup: Vec<u8>,
    /// Simple 32-bit backing for G1 device registers (`0x005F_7000..=0x005F_70FF`).
    pub g1_regs: [u32; 64],
    /// G1 DMA unit endpoint.
    pub g1: SyntheticG1,
    /// Maple bus endpoint.
    pub maple: SyntheticMaple,
    /// Optional G2 external device endpoint.
    pub g2: SyntheticG2,
    /// Constant external stereo audio sample injected at 44.1 kHz.
    pub external_audio: [i16; 2],
    /// Current emulated tick.
    pub now: u64,
}

impl Default for SyntheticEndpoints {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl SyntheticEndpoints {
    /// Creates synthetic endpoints with `boot_len` bytes of erased (`0xFF`) boot
    /// memory and `backup_len` bytes of zeroed backup SRAM.
    #[must_use]
    pub fn new(boot_len: usize, backup_len: usize) -> Self {
        Self {
            boot: vec![0xFF; boot_len],
            boot_writable: false,
            backup: vec![0x00; backup_len],
            g1_regs: [0; 64],
            g1: SyntheticG1::default(),
            maple: SyntheticMaple::default(),
            g2: SyntheticG2::default(),
            external_audio: [0, 0],
            now: 0,
        }
    }

    /// Writes `bytes` into boot storage starting at `offset`, extending if
    /// necessary.
    pub fn load_boot_bytes(&mut self, offset: usize, bytes: &[u8]) {
        let end = offset.saturating_add(bytes.len());
        if self.boot.len() < end {
            self.boot.resize(end, 0xFF);
        }
        self.boot[offset..end].copy_from_slice(bytes);
    }

    /// Writes little-endian 16-bit SH-4 instruction words into boot storage at
    /// `offset`.
    pub fn load_boot_u16(&mut self, offset: usize, words: &[u16]) {
        let mut bytes = Vec::with_capacity(words.len() * 2);
        for &word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        self.load_boot_bytes(offset, &bytes);
    }

    /// Writes little-endian 32-bit literal pool words into boot storage at
    /// `offset`.
    pub fn load_boot_u32(&mut self, offset: usize, words: &[u32]) {
        let mut bytes = Vec::with_capacity(words.len() * 4);
        for &word in words {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        self.load_boot_bytes(offset, &bytes);
    }
}

fn read_le_slice(mem: &[u8], offset: u32, width: u8, missing: u8) -> u32 {
    let mut bytes = [0u8; 4];
    let len = usize::from(width.min(4));
    let base = offset as usize;
    for (i, slot) in bytes[..len].iter_mut().enumerate() {
        *slot = mem.get(base.wrapping_add(i)).copied().unwrap_or(missing);
    }
    u32::from_le_bytes(bytes)
}

fn write_le_slice(mem: &mut [u8], offset: u32, width: u8, value: u32) {
    let bytes = value.to_le_bytes();
    let len = usize::from(width.min(4));
    let base = offset as usize;
    for (i, &byte) in bytes[..len].iter().enumerate() {
        if let Some(slot) = mem.get_mut(base.wrapping_add(i)) {
            *slot = byte;
        }
    }
}

impl BoardEndpoints for SyntheticEndpoints {
    type G1 = SyntheticG1;
    type Maple = SyntheticMaple;

    fn read_boot(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        self.peek_boot(offset, width)
    }

    fn write_boot(&mut self, offset: u32, width: u8, value: u32, _now: u64) {
        if self.boot_writable {
            write_le_slice(&mut self.boot, offset, width, value);
        }
    }

    fn peek_boot(&self, offset: u32, width: u8) -> u32 {
        read_le_slice(&self.boot, offset, width, 0xFF)
    }

    fn boot_reads_array(&self) -> bool {
        true
    }

    fn read_backup(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        self.peek_backup(offset, width)
    }

    fn write_backup(&mut self, offset: u32, width: u8, value: u32, _now: u64) {
        write_le_slice(&mut self.backup, offset, width, value);
    }

    fn peek_backup(&self, offset: u32, width: u8) -> u32 {
        read_le_slice(&self.backup, offset, width, 0xFF)
    }

    fn read_g1_reg(&mut self, offset: u32, width: u8, _now: u64) -> u32 {
        self.peek_g1_reg(offset, width)
    }

    fn write_g1_reg(&mut self, offset: u32, width: u8, value: u32, _now: u64) {
        let index = ((offset & 0xFC) >> 2) as usize;
        if index < self.g1_regs.len() {
            let mut word = self.g1_regs[index].to_le_bytes();
            let src = value.to_le_bytes();
            let lane = (offset & 3) as usize;
            let len = usize::from(width.min(4));
            for i in 0..len {
                if lane + i < 4 {
                    word[lane + i] = src[i];
                }
            }
            self.g1_regs[index] = u32::from_le_bytes(word);
        }
    }

    fn peek_g1_reg(&self, offset: u32, width: u8) -> u32 {
        let index = ((offset & 0xFC) >> 2) as usize;
        let word = self.g1_regs.get(index).copied().unwrap_or(0).to_le_bytes();
        let lane = (offset & 3) as usize;
        let len = usize::from(width.min(4));
        let mut out = [0u8; 4];
        for i in 0..len {
            if lane + i < 4 {
                out[i] = word[lane + i];
            }
        }
        u32::from_le_bytes(out)
    }

    fn g1(&self) -> &Self::G1 {
        &self.g1
    }

    fn g1_mut(&mut self) -> &mut Self::G1 {
        &mut self.g1
    }

    fn maple(&self) -> &Self::Maple {
        &self.maple
    }

    fn maple_mut(&mut self) -> &mut Self::Maple {
        &mut self.maple
    }

    fn read_g2(&mut self, physical: u32, width: u8, _now: u64) -> Option<u32> {
        self.peek_g2(physical, width)
    }

    fn write_g2(&mut self, physical: u32, width: u8, value: u32, _now: u64) -> bool {
        if !self.g2.enabled {
            return false;
        }
        let bytes = value.to_le_bytes();
        let len = usize::from(width.min(4));
        for (i, &byte) in bytes[..len].iter().enumerate() {
            let off = u32::try_from(i).unwrap_or(0);
            self.g2.memory.insert(physical.wrapping_add(off), byte);
        }
        true
    }

    fn peek_g2(&self, physical: u32, width: u8) -> Option<u32> {
        if !self.g2.enabled {
            return None;
        }
        let mut bytes = [0u8; 4];
        let len = usize::from(width.min(4));
        for (i, slot) in bytes[..len].iter_mut().enumerate() {
            let off = u32::try_from(i).unwrap_or(0);
            *slot = self
                .g2
                .memory
                .get(&physical.wrapping_add(off))
                .copied()
                .unwrap_or(0);
        }
        Some(u32::from_le_bytes(bytes))
    }

    fn g2_dma_read(
        &mut self,
        _channel: Channel,
        physical: u32,
        out: &mut [u8; UNIT_BYTES],
        _now: u64,
    ) -> bool {
        if !self.g2.enabled {
            return false;
        }
        for (i, slot) in out.iter_mut().enumerate() {
            let off = u32::try_from(i).unwrap_or(0);
            *slot = self
                .g2
                .memory
                .get(&physical.wrapping_add(off))
                .copied()
                .unwrap_or(0);
        }
        true
    }

    fn g2_accepts_dma_write(&self, _channel: Channel, _physical: u32) -> bool {
        self.g2.enabled
    }

    fn g2_dma_write(
        &mut self,
        _channel: Channel,
        physical: u32,
        data: &[u8; UNIT_BYTES],
        _now: u64,
    ) -> bool {
        if !self.g2.enabled {
            return false;
        }
        for (i, &byte) in data.iter().enumerate() {
            let off = u32::try_from(i).unwrap_or(0);
            self.g2.memory.insert(physical.wrapping_add(off), byte);
        }
        true
    }

    fn g1_external_irq(&self) -> bool {
        self.g1.external_irq
    }

    fn g2_modem_irq(&self) -> bool {
        self.g2.modem_irq
    }

    fn g2_expansion_irq(&self) -> bool {
        self.g2.expansion_irq
    }

    fn external_audio_sample(&mut self, _now: u64) -> [i16; 2] {
        self.external_audio
    }

    fn next_event_at(&self) -> Option<u64> {
        self.g1.stall_until.filter(|&tick| tick > self.now)
    }

    fn step_to(&mut self, now: u64) {
        self.now = now;
        self.g1.now = now;
    }

    fn reset(&mut self) {
        self.g1_regs = [0; 64];
        self.g1.rewind();
        self.g2.modem_irq = false;
        self.g2.expansion_irq = false;
    }
}
