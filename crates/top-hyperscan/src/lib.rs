// SPDX-License-Identifier: MPL-2.0
//! Mattel `HyperScan` K4386 main board, Sunplus SPG290A.
//!
//! # Used in
//!
//! North American console, sixth main-board design, U7 processor, U1
//! parallel program device and U5/U6 SDRAM. Board wiring is official
//! for the drawing \[1]. The fitted ROM geometry remains unknown.
//!
//! # Overview
//!
//! A 27 MHz reference supplies the video PLL. A separate slow reference
//! feeds the watchdog and optionally the timers. The board connects
//! [`Score7`] to [`Spg290`], borrowed memory sockets, one optical [`CdDrive`]
//! backed by `top-disc` [`DiscSet`], and one competing DMA request. Outputs
//! include TV samples, canonical 48 kHz stereo audio pairs (mixing SPU and
//! 44.1 kHz CD-DA), bus transactions and CPU boundaries. See
//! [`top_spg290::video`] for the encoder registers, [`top_spg290::audio`] for
//! the SPU, and [`top_spg290::cd`] for the CD servo and CD DMA.
//! [`HyperScan::advance`] and [`HyperScan::advance_with_disc`] stop at each
//! edge, audio boundary, optical drive boundary, or earlier cut (\[2], \[4]).
//! Capture the board and RAM at the same tick, and keep the same read-only
//! sockets and [`DiscSet`].
//!
//! # Register / port map
//!
//! Physical byte addresses in hex. Official ranges \[2] pp. 53–55, \[3]
//! pp. 20–22. Fitted SDRAM size from \[1] and \[5].
//!
//! ```text
//! 00000000..00FFFFFF RW two x16 SDRAM devices, four byte enables
//! 08010000/08030000  RW PPU layers, local RAM and TV timing
//! 08050000           RW SPU voices, 16-deep FIFO and audio DMA
//! 08060000           RW CD servo 8051 bridge, CDDSP and ring-buffer CD DMA
//! 08070000/08090000  RW MIU and buffer control
//! 080A0000           RW peripheral interrupt controller
//! 08160000..08165FFF RW timers 0..5      08170000 RW watchdog
//! 08200000           RW GPIO             08210000 RW clock control
//! 0B000000..0B007FFF R  optional internal ROM
//! 1E000000..1EFFFFFF R  external program window
//! 1F000000..1FFFFFFF R  boot select, parallel program device
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Reset at virtual 9F000000 selects parallel offset zero. Decode
//!    each ROM within its fitted extent. Boot selection follows the board
//!    survey (single-source \[5]). The CPU owns the uncached and cached
//!    aliases, including instruction visibility after DMA. \[2] pp. 53–54.
//! 2. A grant holds ownership through all extra wait edges. Complete
//!    one word on the following eligible AHB edge, merging only selected
//!    lanes. Reject holes, undersized sockets and ROM writes before any
//!    effect. TV wins a fresh tie (official \[2] p. 58). When picture,
//!    audio or CD transfers are active, rotate DMA, PPU, SPU, CD and CPU in
//!    that provisional order. Retain the initial DMA preference for an
//!    isolated DMA/CPU tie \[4].
//! 3. Admit pin changes before a tick. Advance clocks and device levels,
//!    complete granted transfers and sample IRQ at an instruction boundary.
//!    A CPU reset cancels CPU ownership. System reset also clears pending
//!    DMA, leaving external SDRAM intact (provisional \[4]).
//! 4. Each TV beat supplies two little-endian lanes from SDRAM. A store
//!    or read retiring on the sampling edge misses that latch. A late
//!    read still retires on the bus. The TV clock runs through waits.
//! 5. PPU reads and paired stores use the same SDRAM grants. A cancelled
//!    producer cannot commit a held store. DMA can also address the two
//!    on-chip palettes, using the CPU lane masks (provisional Q2/Q6).
//!    See [`top_spg290::video::layers`] for the pixel and latch rules.
//! 6. SPU voice and audio DMA reads use the same SDRAM grants via
//!    [`top_spg290::audio::SpuRequest`]. An exact integer box resampler
//!    integrates the stereo SPU + CD-DA output held at the start of each grid
//!    tick over half-open intervals of [`AUDIO_PERIOD`] ticks (48 kHz canonical
//!    stereo pairs, closing before any tied edge change) so arbitrary
//!    simulation cuts and checkpoints produce identical samples.
//! 7. CD DMA writes use the same parent-arbitrated SDRAM grants via
//!    [`top_spg290::cd::CdRequest`] (zero chip-to-chip edges). CPU/bus reads
//!    from `0x0806_0078` (`P_CD_IRQSTS`) use [`Spg290::read_bus`] to apply
//!    hardware read-to-clear atomically on retirement. Mechanical lid actions
//!    and sector reads compose `top-disc` [`DiscSet`] and [`Lid`]; host
//!    [`MediaFault`] failures propagate directly from
//!    [`HyperScan::advance_with_disc`] and [`HyperScan::tick_with_disc`].
//!
//! # Known unknowns
//!
//! No ledger range allocated. Questions in \[5] apply here. Q1 covers
//! CPU latency, Q2 fitted mirrors, SDRAM refresh, arbitration and local
//! memory, Q3 clock straps and same-edge ordering, Q4 chip selects and
//! aliases. Do not wrap small sockets or infer an internal boot path.
//! Q5 covers optical spin-up, seek duration, extra 16-byte DMA tail contents,
//! IRQ register offsets and CD-DA analogue mixing. Q6 covers TV fetch deadlines,
//! pointer sampling and contention with the picture producer. Q7 covers SPU DAC clock basis, analogue output
//! filtering (the 48 kHz integer box filter here is a deterministic digital
//! projection rather than a measured analogue stage), and SPU/CPU bus
//! pacing. The DMA port accepts individual physical beats.
//! No real firmware boot has been established.
//!
//! # References
//!
//! 1. [Main board drawings](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd/documentation/hyperscan/schematics),
//!    25 July 2006, sheets 2–3, 5–7, surveyed in \[5].
//! 2. Sunplus, *SPG290 Register Guide* v1.0, pp. 35–37, 49–50, 53–55, 58.
//! 3. Sunplus, *SPG290 Programming Guide* v0.5, pp. 20–22.
//!    [Manuals](https://github.com/ppcasm/score-sdk/tree/c382097edc0888a44f22c3116db9c153142a31cd/documentation/score7).
//! 4. `docs/research/hyperscan/plan.md:85–126,135–146`.
//! 5. `docs/research/hyperscan/README.md:36–58,91–149,155–165,195–203,218–244,460`.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod cd;
pub mod state;

pub use cd::{
    CD_SECTOR_1X_TICKS, CDDA_SAMPLE_TICKS, CdDrive, DrivePhase, SEEK_BASE_TICKS, SEEK_MAX_TICKS,
    SPIN_UP_TICKS,
};
pub use state::{BoardState, CDDA_BYTES, DriveState};
pub use top_disc::{DiscSet, Lid, LidAction, LidError, MediaFault};

use top_score7::{Boundary, Bus, Kind, Reply, Request, Score7};
use top_spg290::audio::SpuRequest;
use top_spg290::cd::CdRequest;
use top_spg290::video::{PPU, PpuRequest, VideoEvent};
use top_spg290::{Edges, Reset, Spg290, TICKS_PER_SECOND};

/// Canonical host audio output rate in Hz (`plan.md` §3).
pub const AUDIO_RATE_HZ: u64 = 48_000;
/// Exact grid ticks per canonical 48 kHz stereo pair (`2_646_000`).
pub const AUDIO_PERIOD: u64 = TICKS_PER_SECOND / AUDIO_RATE_HZ;
const _: () = assert!(TICKS_PER_SECOND % AUDIO_RATE_HZ == 0);

#[cfg(test)]
mod tests;

/// Word-addressed volatile SDRAM backing for [`HyperScan`].
pub trait Ram {
    /// Read one aligned 32-bit little-endian word at byte `offset`.
    fn read_word(&self, offset: usize) -> Option<u32>;
    /// Write one aligned 32-bit little-endian word at byte `offset`.
    fn write_word(&mut self, offset: usize, word: u32) -> bool;
}

impl Ram for &mut [u8] {
    fn read_word(&self, offset: usize) -> Option<u32> {
        let word = self.get(offset..offset + 4)?;
        Some(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
    }

    fn write_word(&mut self, offset: usize, word: u32) -> bool {
        let Some(dst) = self.get_mut(offset..offset + 4) else {
            return false;
        };
        dst.copy_from_slice(&word.to_le_bytes());
        true
    }
}

/// Caller-owned sockets backed by a generic [`Ram`] implementation (such as a
/// dirty-tracked memory block).
pub struct Sockets<'a, R: Ram> {
    pub ram: R,
    pub parallel: &'a [u8],
    pub internal: &'a [u8],
}

/// Caller-owned sockets. Empty or short buffers leave the remaining
/// addresses undecoded. RAM is supplied in physical byte order.
pub struct Memory<'a> {
    pub ram: &'a mut [u8],
    pub parallel: &'a [u8],
    pub internal: &'a [u8],
}

#[cfg(test)]
impl Memory<'_> {
    fn respond(&mut self, soc: &mut Spg290, request: Request) -> Reply {
        let mut sockets = Sockets {
            ram: &mut *self.ram,
            parallel: self.parallel,
            internal: self.internal,
        };
        sockets.respond(soc, request)
    }
}

fn read(bytes: &[u8], offset: usize) -> Reply {
    let Some(word) = bytes.get(offset..offset + 4) else {
        return Reply::Error;
    };
    Reply::Ready(u32::from_le_bytes([word[0], word[1], word[2], word[3]]))
}

impl<R: Ram> Sockets<'_, R> {
    fn respond(&mut self, soc: &mut Spg290, request: Request) -> Reply {
        let address = request.physical();
        let write = request.kind == Kind::Store;
        match address {
            0..=0x00ff_ffff => {
                let offset = address as usize;
                let Some(old) = self.ram.read_word(offset) else {
                    return Reply::Error;
                };
                if write {
                    if self.ram.write_word(offset, request.merge(old)) {
                        Reply::Ready(0)
                    } else {
                        Reply::Error
                    }
                } else {
                    Reply::Ready(old)
                }
            }
            0x0800_0000..=0x0824_ffff => {
                if write {
                    if soc.write(address, request.data, request.mask) {
                        Reply::Ready(0)
                    } else {
                        Reply::Error
                    }
                } else {
                    soc.read_bus(address).map_or(Reply::Error, Reply::Ready)
                }
            }
            0x0b00_0000..=0x0b00_7fff if !write => read(self.internal, (address & 0x7fff) as usize),
            0x1e00_0000..=0x1fff_ffff if !write => {
                read(self.parallel, (address & 0x00ff_ffff) as usize)
            }
            _ => Reply::Error,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Master {
    Cpu,
    Dma,
    Ppu,
    Spu,
    Cd,
    Tv,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Beat {
    pub master: Master,
    pub request: Request,
    pub reply: Reply,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub beat: Option<Beat>,
    pub boundary: Option<Boundary>,
    pub reset: Reset,
    pub video: Option<VideoEvent>,
    pub audio: Option<(u64, [i16; 2])>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct StereoResampler {
    pub(crate) index: u64,
    pub(crate) at: u64,
    pub(crate) sum: [i64; 2],
    pub(crate) held: [i16; 2],
}

impl StereoResampler {
    const fn deadline(self) -> u64 {
        self.index.saturating_add(1).saturating_mul(AUDIO_PERIOD)
    }

    fn hold(&mut self, pair: [i16; 2]) {
        self.held = pair;
    }

    fn advance(&mut self, to: u64) {
        let delta = i64::try_from(to.saturating_sub(self.at)).unwrap_or(0);
        self.sum[0] += i64::from(self.held[0]) * delta;
        self.sum[1] += i64::from(self.held[1]) * delta;
        self.at = to;
    }

    fn close(&mut self) -> (u64, [i16; 2]) {
        debug_assert_eq!(self.at, self.deadline());
        let period = i64::try_from(AUDIO_PERIOD).unwrap_or(1);
        let sample = self.sum.map(|area| {
            let mean = area / period;
            i16::try_from(mean).unwrap_or(if mean < 0 { i16::MIN } else { i16::MAX })
        });
        let index = self.index;
        self.index += 1;
        self.sum = [0; 2];
        (index, sample)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Grant {
    pub(crate) master: Master,
    pub(crate) request: Request,
    pub(crate) waits: u8,
    pub(crate) picture: Option<PpuRequest>,
    pub(crate) audio: Option<SpuRequest>,
    pub(crate) cd: Option<CdRequest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Arbiter {
    pub(crate) extra_waits: u8,
    pub(crate) held: Option<Grant>,
    pub(crate) queued: Option<Request>,
    pub(crate) next: usize,
}

impl Arbiter {
    fn arbitrate(&mut self, soc: &Spg290, cpu: Option<Request>) {
        let picture = soc.ppu_request();
        let audio = soc.spu_request();
        let cd = soc.cd_request();
        let read_or_write = |address, data: Option<u32>| Request {
            address,
            kind: if data.is_some() {
                Kind::Store
            } else {
                Kind::Load
            },
            mask: u32::MAX,
            data: data.unwrap_or_default(),
        };
        let (master, request) = if let Some(address) = soc.tv_request() {
            (Master::Tv, read_or_write(address, None))
        } else {
            let candidates = [
                self.queued.map(|req| (Master::Dma, req)),
                picture.map(|req| (Master::Ppu, read_or_write(req.address, req.data))),
                audio.map(|req| (Master::Spu, read_or_write(req.address, None))),
                cd.map(|req| {
                    (
                        Master::Cd,
                        Request {
                            address: req.address,
                            kind: Kind::Store,
                            mask: req.mask,
                            data: req.data,
                        },
                    )
                }),
                cpu.map(|req| (Master::Cpu, req)),
            ];
            let first = if picture.is_some() || audio.is_some() || cd.is_some() {
                self.next
            } else {
                0
            };
            let Some((index, grant)) =
                (first..first + 5).find_map(|i| candidates[i % 5].map(|grant| (i, grant)))
            else {
                return;
            };
            if grant.0 == Master::Dma {
                self.queued = None;
            }
            self.next = (index + 1) % 5;
            grant
        };
        self.held = Some(Grant {
            master,
            request,
            waits: self.extra_waits,
            picture: if master == Master::Ppu { picture } else { None },
            audio: if master == Master::Spu { audio } else { None },
            cd: if master == Master::Cd { cd } else { None },
        });
    }

    fn complete<R: Ram>(&mut self, soc: &mut Spg290, memory: &mut Sockets<'_, R>) -> Option<Beat> {
        let grant = self.held.as_mut()?;
        if let Some(picture) = grant.picture {
            if !soc.ppu_owns(picture) {
                self.held = None;
                return None;
            }
            soc.ppu_request()?;
        }
        if let Some(audio) = grant.audio {
            if !soc.spu_owns(audio) {
                self.held = None;
                return None;
            }
            soc.spu_request()?;
        }
        if let Some(cd) = grant.cd {
            if !soc.cd_owns(cd) {
                self.held = None;
                return None;
            }
            soc.cd_request()?;
        }
        if grant.request.physical() < 0x0100_0000 && !soc.memory_enabled() {
            return None;
        }
        if grant.waits > 0 {
            grant.waits -= 1;
            return None;
        }
        let Grant {
            master,
            request,
            picture,
            audio,
            cd,
            ..
        } = self.held.take()?;
        let reply = if matches!(master, Master::Ppu | Master::Spu | Master::Cd)
            && request.address >= 0x0100_0000
        {
            Reply::Error
        } else {
            memory.respond(soc, request)
        };
        let word = match reply {
            Reply::Ready(value) => Some(value),
            Reply::Error | Reply::Wait => None,
        };
        if let Some(picture) = picture {
            soc.ppu_reply(picture, word);
        } else if let Some(audio) = audio {
            soc.spu_reply(audio, word);
        } else if let Some(cd) = cd {
            soc.cd_reply(cd, word.is_some());
        } else if master == Master::Tv {
            soc.tv_reply(request.address, word);
        }
        Some(Beat {
            master,
            request,
            reply,
        })
    }
}

struct Port {
    pending: Option<Request>,
    completed: Option<Beat>,
}

impl Bus for Port {
    fn transfer(&mut self, request: Request) -> Reply {
        if let Some(beat) = self.completed {
            if beat.master == Master::Cpu && beat.request == request {
                return beat.reply;
            }
        } else {
            self.pending = Some(request);
        }
        Reply::Wait
    }
}

const fn mix_stereo(spu: [i16; 2], cdda: [i16; 2]) -> [i16; 2] {
    [
        spu[0].saturating_add(cdda[0]),
        spu[1].saturating_add(cdda[1]),
    ]
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HyperScan {
    cpu: Score7,
    pub soc: Spg290,
    arbiter: Arbiter,
    cd: CdDrive,
    now: u64,
    audio: StereoResampler,
}

impl HyperScan {
    #[must_use]
    pub fn cpu(&self) -> &Score7 {
        &self.cpu
    }

    #[must_use]
    pub const fn lid(&self) -> Lid {
        self.cd.lid()
    }

    #[must_use]
    pub const fn cd_drive(&self) -> &CdDrive {
        &self.cd
    }

    /// Apply a user lid action (`Open`, `Insert`, `Remove`, `Close`) against
    /// the host [`DiscSet`].
    ///
    /// # Errors
    /// Propagates [`LidError`] if changing discs while closed or addressing an
    /// absent disc index.
    pub fn move_lid(&mut self, discs: &DiscSet, action: LidAction) -> Result<(), LidError> {
        self.cd.move_lid(&mut self.soc, discs, action)?;
        self.audio
            .hold(mix_stereo(self.soc.audio_output(), self.cd.audio_output()));
        Ok(())
    }

    /// Elapsed grid ticks since construction.
    #[must_use]
    pub const fn now(&self) -> u64 {
        self.now
    }

    /// Zero-based index of the next canonical 48 kHz stereo pair.
    #[must_use]
    pub const fn audio_position(&self) -> u64 {
        self.audio.index
    }

    /// Whether the AHB bus arbiter currently holds an in-flight grant.
    #[must_use]
    pub const fn has_active_grant(&self) -> bool {
        self.arbiter.held.is_some()
    }

    /// The new delay applies only to subsequent grants.
    pub fn set_waits(&mut self, edges: u8) {
        self.arbiter.extra_waits = edges;
    }

    /// Offer a physical SDRAM or PPU palette beat. Reject other targets,
    /// instruction fetches and a full queue.
    pub fn queue_dma(&mut self, request: Request) -> bool {
        if self.arbiter.queued.is_some()
            || (request.address >= 0x0100_0000
                && !(PPU + 0x1000..PPU + 0x2000).contains(&request.address))
            || request.kind == Kind::Fetch
        {
            return false;
        }
        self.arbiter.queued = Some(request);
        true
    }

    /// Discard the result only when no trace, audio sample, or DMA response is required.
    #[must_use]
    pub fn tick(&mut self, memory: &mut Memory<'_>) -> Event {
        let mut sockets = Sockets {
            ram: &mut *memory.ram,
            parallel: memory.parallel,
            internal: memory.internal,
        };
        self.tick_with_ram(&mut sockets, None).unwrap_or_default()
    }

    /// Advance one grid tick with an attached host [`DiscSet`].
    ///
    /// # Errors
    /// Propagates a fatal host [`MediaFault`] when the frame source fails to
    /// supply a sector; on error the caller must treat the step as faulted
    /// rather than resuming from partial state.
    pub fn tick_with_disc(
        &mut self,
        memory: &mut Memory<'_>,
        discs: &DiscSet,
    ) -> Result<Event, MediaFault> {
        let mut sockets = Sockets {
            ram: &mut *memory.ram,
            parallel: memory.parallel,
            internal: memory.internal,
        };
        self.tick_with_ram(&mut sockets, Some(discs))
    }

    /// Advance one grid tick against a generic [`Ram`] backing and optional
    /// [`DiscSet`].
    ///
    /// # Errors
    /// Propagates a fatal host [`MediaFault`] when the frame source fails to
    /// supply a sector.
    pub fn tick_with_ram<R: Ram>(
        &mut self,
        sockets: &mut Sockets<'_, R>,
        discs: Option<&DiscSet>,
    ) -> Result<Event, MediaFault> {
        self.cd.drain_commands(&mut self.soc, discs);
        self.audio
            .hold(mix_stereo(self.soc.audio_output(), self.cd.audio_output()));
        let edges = self.soc.tick();
        self.now += 1;
        self.finish(sockets, discs, 1, edges)
    }

    /// Run to the next clock edge, canonical 48 kHz audio boundary, or caller
    /// cut, whichever comes first. Report ticks consumed so the caller can
    /// retain the remaining budget.
    #[must_use]
    pub fn advance(&mut self, memory: &mut Memory<'_>, limit: u64) -> (u64, Event) {
        let mut sockets = Sockets {
            ram: &mut *memory.ram,
            parallel: memory.parallel,
            internal: memory.internal,
        };
        self.advance_with_ram(&mut sockets, None, limit)
            .unwrap_or_default()
    }

    /// Run to the next clock edge, canonical 48 kHz audio boundary, optical
    /// drive event, or caller cut, whichever comes first.
    ///
    /// # Errors
    /// Propagates a fatal host [`MediaFault`] when the frame source fails to
    /// supply a sector; on error the caller must treat the step as faulted
    /// rather than resuming from partial state.
    pub fn advance_with_disc(
        &mut self,
        memory: &mut Memory<'_>,
        discs: &DiscSet,
        limit: u64,
    ) -> Result<(u64, Event), MediaFault> {
        let mut sockets = Sockets {
            ram: &mut *memory.ram,
            parallel: memory.parallel,
            internal: memory.internal,
        };
        self.advance_with_ram(&mut sockets, Some(discs), limit)
    }

    /// Run to the next clock edge, canonical 48 kHz audio boundary, optical
    /// drive event, or caller cut against a generic [`Ram`] backing.
    ///
    /// # Errors
    /// Propagates a fatal host [`MediaFault`] when the frame source fails to
    /// supply a sector.
    pub fn advance_with_ram<R: Ram>(
        &mut self,
        sockets: &mut Sockets<'_, R>,
        discs: Option<&DiscSet>,
        limit: u64,
    ) -> Result<(u64, Event), MediaFault> {
        if limit == 0 {
            return Ok((0, Event::default()));
        }
        self.cd.drain_commands(&mut self.soc, discs);
        self.audio
            .hold(mix_stereo(self.soc.audio_output(), self.cd.audio_output()));
        let deadline = self.audio.deadline();
        let budget = limit
            .min(deadline.saturating_sub(self.now))
            .min(self.cd.next_deadline());
        let (elapsed, edges) = self.soc.advance(budget);
        self.now += elapsed;
        let event = self.finish(sockets, discs, elapsed, edges)?;
        Ok((elapsed, event))
    }

    fn finish<R: Ram>(
        &mut self,
        sockets: &mut Sockets<'_, R>,
        discs: Option<&DiscSet>,
        elapsed: u64,
        edges: Edges,
    ) -> Result<Event, MediaFault> {
        let deadline = self.audio.deadline();
        self.audio.advance(self.now);
        let audio = if self.now == deadline {
            Some(self.audio.close())
        } else {
            None
        };
        let mut event = self.service(sockets, edges);
        if edges.reset == Reset::System {
            self.cd.on_system_reset(&mut self.soc);
        } else {
            self.cd.step(&mut self.soc, discs, elapsed)?;
        }
        event.audio = audio;
        self.audio
            .hold(mix_stereo(self.soc.audio_output(), self.cd.audio_output()));
        Ok(event)
    }

    fn service<R: Ram>(&mut self, sockets: &mut Sockets<'_, R>, edges: Edges) -> Event {
        let mut event = Event {
            reset: edges.reset,
            video: edges.video,
            ..Event::default()
        };
        if edges.reset != Reset::None {
            self.cpu.reset();
            if edges.reset == Reset::System {
                self.arbiter.queued = None;
                self.arbiter.next = 0;
                self.arbiter.held = None;
            } else if self
                .arbiter
                .held
                .is_some_and(|grant| grant.master == Master::Cpu)
            {
                self.arbiter.held = None;
            }
        }
        let available = edges.ahb && self.arbiter.held.is_none();
        if edges.ahb && !available {
            event.beat = self.arbiter.complete(&mut self.soc, sockets);
        }
        if edges.cpu {
            let mut port = Port {
                pending: None,
                completed: event.beat,
            };
            event.boundary = self.cpu.clock(&mut port, self.soc.vector());
            if available {
                self.arbiter.arbitrate(&self.soc, port.pending);
            }
        }
        event
    }
}
