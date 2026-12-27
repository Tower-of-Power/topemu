// SPDX-License-Identifier: MPL-2.0
//! Host memory and program service events. See crate notes 1–3, 5–9 and 12–16.

use top_mpeg1::{Frame, PictureAction, PictureInfo, Reference, Skip, Step, Video};

use crate::{Decision, PacketTiming, ReferenceClock};

const NEW_COMMAND: u8 = 0x56;
const ADDRESS: u8 = 0x88;
const DATA: u8 = 0x8c;
const CONTROL: u8 = 0x90;
const INTERRUPT_INACTIVE: u16 = 1 << 7;
const WORDS: usize = 16;
const READY: usize = WORDS - 1;
const MASK_ARGUMENT: usize = 1;
const COMMAND_WORDS: usize = 5;
const EVENT_BITS: u16 = 0x0f7f;

/// Apply the sequence part of [`Opcode::Reset`] at the program execution
/// event (crate note 8). Input disposal, queue and pin effects are outside
/// this operation. The same defaults apply at startup and sequence end.
pub fn reset_sequence(video: &mut Video) {
    // MPEG-1 picture rate code 5 is exactly 30 pictures per second.
    let installed = video.begin_sequence(352, 240, 5);
    debug_assert!(installed);
}

/// Commands of the standard program \[2] table 11-2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opcode {
    Scan,
    SingleStep,
    DisplayStill,
    Play,
    Pause,
    SetThreshold,
    SetInterruptMask,
    SetVideoFormat,
    SlowMotion,
    SetColorMode,
    SetBlank,
    SetWindow,
    SetBorder,
    NewPacket,
    Reset,
    InquireBufferFullness,
    FlushBitstream,
    AccessScr,
}

impl Opcode {
    fn decode(word: u16) -> Result<Self, HostError> {
        Ok(match word {
            0x000a => Self::Scan,
            0x000b => Self::SingleStep,
            0x000c => Self::DisplayStill,
            0x000d => Self::Play,
            0x000e => Self::Pause,
            0x0103 => Self::SetThreshold,
            0x0104 => Self::SetInterruptMask,
            0x0105 => Self::SetVideoFormat,
            0x0109 => Self::SlowMotion,
            0x0111 => Self::SetColorMode,
            0x030f => Self::SetBlank,
            0x0406 => Self::SetWindow,
            0x0407 => Self::SetBorder,
            0x0408 => Self::NewPacket,
            0x8000 => Self::Reset,
            0x8001 => Self::InquireBufferFullness,
            0x8102 => Self::FlushBitstream,
            0x8312 => Self::AccessScr,
            _ => return Err(HostError::UnknownOpcode(word)),
        })
    }
}

/// Snapshot at acceptance. Word zero holds the code. Only the argument
/// words defined for that command have meaning to its handler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub opcode: Opcode,
    pub words: [u16; WORDS],
}

/// Result of taking a command from host memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acceptance {
    Immediate(Command),
    Queued,
}

/// Program state or event at which the caller attempts queued service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Idle,
    Paused,
    Decoding,
    PictureDecoded,
}

/// Model diagnostics only. None of these values is a guest register value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostError {
    UnsupportedAccess,
    NotReady,
    Busy,
    NoCommand,
    UnknownOpcode(u16),
    QueueFull,
    PacketStampsFull,
    PacketOffsetOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Starting,
    Ready,
    Pending,
}

/// Host port of a loaded program. `N` is the available queue storage.
/// No queue depth or status word is assumed for a particular cartridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host<const N: usize> {
    memory: [u16; WORDS],
    address: usize,
    phase: Phase,
    queue: [Option<Command>; N],
    status: usize,
    interrupt_mask: u16,
    events: u16,
    interrupt: bool,
    display_ready: bool,
}

impl<const N: usize> Host<N> {
    /// Start with the supplied host memory, interrupt status index and
    /// initial event enables (U-3751). Returns `None` if the index is
    /// outside host memory or overlaps the opcode and four argument
    /// words used by the program (U-3748, note 13).
    #[must_use]
    pub fn after_load(memory: [u16; WORDS], status_word: u16, interrupt_mask: u16) -> Option<Self> {
        let status = usize::from(status_word);
        if !(COMMAND_WORDS..WORDS).contains(&status) {
            return None;
        }
        Some(Self {
            memory,
            address: WORDS, // Require an explicit selection before data access.
            phase: Phase::Starting,
            queue: [None; N],
            status,
            interrupt_mask: interrupt_mask & EVENT_BITS,
            events: 0,
            interrupt: false,
            display_ready: false,
        })
    }

    /// The loaded program finished initialization at this guest event.
    pub fn program_ready(&mut self) {
        if self.phase == Phase::Starting {
            self.memory[READY] = 0;
            self.phase = Phase::Ready;
        }
    }

    /// Read a host register at its byte offset, without advancing the port.
    ///
    /// # Errors
    /// Returns `UnsupportedAccess` for an unmodelled read or unselected word.
    pub fn read(&self, offset: u8) -> Result<u16, HostError> {
        match offset {
            NEW_COMMAND => Ok(u16::from(self.phase == Phase::Pending)),
            CONTROL if self.interrupt => Ok(0),
            CONTROL => Ok(INTERRUPT_INACTIVE),
            DATA => self
                .memory
                .get(self.address)
                .copied()
                .ok_or(HostError::UnsupportedAccess),
            _ => Err(HostError::UnsupportedAccess),
        }
    }

    /// Write one register. Select a new address after writing word 15.
    ///
    /// # Errors
    /// Reports an unsupported access, premature submission or an outstanding
    /// request. The program owns the command words until it takes them.
    pub fn write(&mut self, offset: u8, value: u16) -> Result<(), HostError> {
        match offset {
            ADDRESS if usize::from(value) < WORDS => self.address = usize::from(value),
            DATA if self.address < WORDS => {
                if self.phase == Phase::Pending && self.address != self.status {
                    return Err(HostError::Busy);
                }
                self.memory[self.address] = value;
                self.address += 1;
            }
            NEW_COMMAND if value & 1 != 0 => match self.phase {
                Phase::Starting => return Err(HostError::NotReady),
                Phase::Ready => self.phase = Phase::Pending,
                Phase::Pending => return Err(HostError::Busy),
            },
            // Portfolio releases the pin while the status word is still
            // occupied. Publication waits for both acknowledgements.
            CONTROL if value & INTERRUPT_INACTIVE != 0 => self.interrupt = false,
            _ => return Err(HostError::UnsupportedAccess),
        }
        Ok(())
    }

    /// Take the host request at a program service event. Immediate commands
    /// are delivered directly even when every queue entry is occupied.
    ///
    /// # Errors
    /// If there is no request, the opcode is unknown or the queue lacks
    /// space, the request bit and queue stay as they were.
    pub fn accept(&mut self) -> Result<Acceptance, HostError> {
        if self.phase != Phase::Pending {
            return Err(HostError::NoCommand);
        }
        let command = Command {
            opcode: Opcode::decode(self.memory[0])?,
            words: self.memory,
        };
        let delivery = if command.words[0] & 0x8000 != 0 {
            Acceptance::Immediate(command)
        } else {
            let slot = self
                .queue
                .iter_mut()
                .find(|slot| slot.is_none())
                .ok_or(HostError::QueueFull)?;
            *slot = Some(command);
            Acceptance::Queued
        };
        self.phase = Phase::Ready;
        Ok(delivery)
    }

    /// Deliver the oldest queued command at an eligible service point.
    /// This executes [`Opcode::SetInterruptMask`] from the queued snapshot
    /// (note 12). Other command effects remain with the caller. Use
    /// [`Self::dispatch_with_packets`] for Portfolio packet timing.
    pub fn dispatch(&mut self, service: Service) -> Option<Command> {
        let command = self.next_command(service)?;
        Some(self.finish_dispatch(command))
    }

    /// Like [`Self::dispatch`], also applying [`Opcode::NewPacket`] to the
    /// timeline used by [`Self::decode_with_packets`] (notes 13–14).
    /// Dispatch before decoding the packet's bytes. For a nonempty packet
    /// with a valid PTS, `decode_target` maps that PTS to a target in
    /// reference counts. The mapping is program-specific (U-3750).
    ///
    /// # Errors
    /// On [`HostError::PacketStampsFull`] or [`HostError::PacketOffsetOverflow`]
    /// the queue and timeline stay unchanged and the selector is not called.
    pub fn dispatch_with_packets<const S: usize>(
        &mut self,
        service: Service,
        timing: &mut PacketTiming<S>,
        decode_target: impl FnOnce(u32) -> u64,
    ) -> Result<Option<Command>, HostError> {
        let Some(command) = self.next_command(service) else {
            return Ok(None);
        };
        if command.opcode == Opcode::NewPacket {
            timing.register_command(&command, decode_target)?;
        }
        Ok(Some(self.finish_dispatch(command)))
    }

    fn next_command(&self, service: Service) -> Option<Command> {
        if service == Service::Decoding {
            return None;
        }
        *self.queue.first()?
    }

    fn finish_dispatch(&mut self, command: Command) -> Command {
        self.queue[0] = None;
        self.queue.rotate_left(1);
        if command.opcode == Opcode::SetInterruptMask {
            self.interrupt_mask = command.words[MASK_ARGUMENT] & EVENT_BITS;
        }
        command
    }

    /// Run one decoder event and accumulate its enabled interrupt source.
    /// The caller supplies the nearest reference in display order for
    /// B picture recovery. Only a successful [`Step::Picture`] is a
    /// [`Service::PictureDecoded`] opportunity.
    /// Call [`Self::present`] at the display event before the next decode.
    /// Command dispatch and interrupt publication remain separate events.
    #[must_use]
    pub fn decode(&mut self, video: &mut Video, nearest: Reference) -> Step {
        self.decode_with(video, nearest, |_| PictureAction::Decode)
    }

    /// Like [`Self::decode`], with the synchronization rule in notes 5 and 9.
    /// Look up the picture's target in reference counts by its start offset,
    /// including any extrapolation. Return `None` before synchronization.
    /// On [`Step::Deferred`], repeat the previous picture for one picture
    /// time and retry with the same target and an advanced guest clock.
    /// A late B yields [`Skip::DiscardedB`]. Neither is a decode completion.
    #[must_use]
    pub fn decode_timed(
        &mut self,
        video: &mut Video,
        nearest: Reference,
        clock: &ReferenceClock,
        target: impl FnOnce(&PictureInfo) -> Option<u64>,
    ) -> Step {
        self.decode_with(video, nearest, |info| {
            match clock.decision(target(info), info.kind) {
                Decision::Decode => PictureAction::Decode,
                Decision::Repeat => PictureAction::Defer,
                Decision::Skip => PictureAction::SkipB,
            }
        })
    }

    fn decode_with(
        &mut self,
        video: &mut Video,
        nearest: Reference,
        select: impl FnOnce(&PictureInfo) -> PictureAction,
    ) -> Step {
        // A rejected size also leaves the decoder without a format, but
        // that stream has already consumed a header. Do not reinterpret it.
        if video.stream_offset() == 0 && video.sequence().is_none() {
            reset_sequence(video);
        }
        let step = video.step_or_hold_with(nearest, select);
        self.display_ready = matches!(step, Step::Picture { shows: true, .. } | Step::Flush);
        let event = match step {
            Step::Skipped {
                reason: Skip::DamagedPicture(_),
                ..
            } => 1,
            Step::End => {
                reset_sequence(video);
                1 << 5
            }
            Step::Picture { .. } => 1 << 6,
            Step::Sequence => 1 << 9,
            Step::Flush | Step::NeedInput | Step::Deferred { .. } | Step::Skipped { .. } => 0,
        };
        self.signal(event);
        step
    }

    /// Take the next frame in display order at a guest display event and
    /// signal a new picture under the current mask (note 15). Pass the
    /// same [`Video`] used for decoding. Each decode step offers at most
    /// one frame, valid until the next step. A held picture remains
    /// readable through [`Video::shown`] without signalling another event.
    #[must_use]
    pub fn present<'a>(&mut self, video: &'a Video) -> Option<Frame<'a>> {
        if !core::mem::take(&mut self.display_ready) {
            return None;
        }
        let frame = video.shown()?;
        self.signal(1 << 1);
        Some(frame)
    }

    /// Sample raw event sources against the current mask. Later changes
    /// to the mask leave this batch intact until publication (note 12).
    pub fn signal(&mut self, sources: u16) {
        self.events |= sources & self.interrupt_mask;
    }

    /// Program service point for publishing a batch. Further reports wait
    /// for the host to clear the word and release the pin.
    pub fn publish_interrupt(&mut self) {
        if self.phase != Phase::Starting
            && !self.interrupt
            && self.memory[self.status] == 0
            && self.events != 0
        {
            self.memory[self.status] = core::mem::take(&mut self.events);
            self.interrupt = true;
        }
    }

    /// True while the interrupt pin is driven low.
    #[must_use]
    pub const fn interrupt_asserted(&self) -> bool {
        self.interrupt
    }
}
