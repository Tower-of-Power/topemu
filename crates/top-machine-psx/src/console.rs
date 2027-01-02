// SPDX-License-Identifier: MPL-2.0
//! The parts that only a console has: the CD drive, the front panel, the
//! second serial port and the empty expansion connectors (crate notes 11 and
//! 16 to 20).

use alloc::{boxed::Box, vec::Vec};

use top_disc::{CdMedia, DiscSet, Frame, Lid, LidAction, LidError, MediaFault};
use top_psx::{
    CommonBoard, ConsoleProfile, ConsoleRegion, Device, DigitalPad, Endpoint, Expansion2,
    FrontSockets, GpuGeneration, MemoryCard, MemoryProfile, ParallelPort, SerialPort,
    SerialTransceiver, VideoStandard,
    board::SOUND_ID,
    card::CardMemory,
    clock::Board as Model,
    endpoint::{Lines, Place, Window, bytes, lane},
};
use top_psx_cdc::{Area, Cdc, Controller, Identity, Loaded, SectorMemory};
use top_psx_gpu::Generation;
use top_r3000::Width;
use top_state::MemId;
use top_time::{PsxTimebase, PsxTimingProfile, Time};

use crate::debug::{CdEvent, mode2};

/// The board of a console.
pub type Board = CommonBoard<Console>;

/// Clocks before the drive reads a frame from which on the host fetches it
/// (crate note 18). No part of a step and no stretch is this long.
pub(crate) const FETCH_AHEAD: u32 = 0x1_0000;

/// Names of the memories in the saved state (ADR-0053 §3). They follow those
/// of the common board.
const SECTOR_ID: MemId = MemId {
    path: [4, 0, 0, 0],
    key: 1,
};
const CARD_IDS: [MemId; 2] = [
    MemId {
        path: [5, 1, 2, 0],
        key: 1,
    },
    MemId {
        path: [5, 2, 2, 0],
        key: 1,
    },
];
const _: () = assert!(MemId::ordered(&[
    SOUND_ID,
    SECTOR_ID,
    CARD_IDS[0],
    CARD_IDS[1]
]));

/// The disc frame the host read last. It is not part of the state.
struct Near {
    disc: u8,
    number: u32,
    frame: Box<Frame>,
}

/// The devices of a console outside the common board.
pub struct Console {
    /// Which CD controller the console has.
    identity: Identity,
    pub(crate) cdc: Cdc,
    /// Transient output, drained after each part of an observed step.
    pub(crate) cd_events: Option<Vec<CdEvent>>,
    pub(crate) drive: Controller,
    /// The sector memory of the CD controller.
    pub(crate) sectors: SectorMemory,
    /// The discs of this launch, and the one under the lid.
    pub(crate) discs: DiscSet,
    pub(crate) lid: Lid,
    near: Option<Near>,
    /// The frame that the drive may read in the present part of a step.
    offered: Option<u32>,
    pub(crate) front: FrontSockets,
    /// The contents of the two cards, zeros in an empty slot.
    pub(crate) card_memory: [CardMemory; 2],
    /// Which card is in each slot (crate note 17). Zeros in an empty one.
    pub(crate) card_units: [[u8; 32]; 2],
    /// The reset button is down.
    pub(crate) reset_held: bool,
    pub(crate) serial: SerialPort,
    /// Full SIO1 transceiver attached only when running under [`crate::LinkedPsx`].
    pub(crate) serial_link: Option<SerialTransceiver>,
    pub(crate) expansion2: Expansion2,
}

/// The CD controller of a console (crate note 11).
pub(crate) const fn identity(profile: &ConsoleProfile) -> Identity {
    let japanese = matches!(profile.region, ConsoleRegion::Japan | ConsoleRegion::Asia);
    let version = match profile.board {
        Model::Pu7 | Model::Pu8Early => [0x94, 0x09, 0x19, 0xc0],
        Model::Pu8Late => [0x95, 0x07, 0x24, 0xc1],
        Model::Pu18 if japanese => [0x96, 0x09, 0x12, 0xc2],
        Model::Pu18 => [0x97, 0x01, 0x10, 0xc2],
        Model::Pu20 => [0x97, 0x08, 0x14, 0xc2],
        Model::Pu22 => [0x98, 0x06, 0x10, 0xc3],
        Model::Pu23 | Model::Pm41 => [0x99, 0x02, 0x01, 0xc3],
    };
    let area = match (profile.board, profile.region) {
        (Model::Pu7 | Model::Pu8Early, _) => Area::Unnamed,
        (_, ConsoleRegion::Japan | ConsoleRegion::Asia) => Area::Japan,
        (_, ConsoleRegion::NorthAmerica) => Area::NorthAmerica,
        (_, ConsoleRegion::Europe) => Area::Europe,
    };
    Identity { version, area }
}

/// The time grid of a console.
pub(crate) const fn timebase(profile: &ConsoleProfile) -> PsxTimebase {
    PsxTimebase::new(match (profile.video, profile.board) {
        (VideoStandard::Ntsc, _) => PsxTimingProfile::Ntsc,
        (VideoStandard::Pal, Model::Pm41) => PsxTimingProfile::PsonePal,
        (VideoStandard::Pal, _) => PsxTimingProfile::Pal,
    })
}

/// The graphics chip of a console.
pub(crate) const fn generation(profile: &ConsoleProfile) -> Generation {
    match profile.gpu {
        GpuGeneration::Early => Generation::Early,
        GpuGeneration::Later => Generation::Later,
    }
}

/// The board of a console with the first of the discs in its drive.
pub(crate) fn board(profile: &ConsoleProfile, firmware: Box<[u8]>, discs: DiscSet) -> Board {
    let first = discs.disc(0).map(|_| 0);
    let lid = Lid::from_parts(&discs, false, first).unwrap_or_default();
    let console = Console::new(identity(profile), discs, lid);
    CommonBoard::new(timebase(profile), generation(profile), firmware, console)
}

/// Another console with the same firmware and discs, just switched on
/// (crate note 20).
pub(crate) fn switched_on(old: &Board, profile: &ConsoleProfile) -> Board {
    let console = old.endpoint.switched_on(identity(profile));
    let open = console.lid.is_open();
    let firmware = old.firmware().into();
    let mut board = CommonBoard::new(timebase(profile), generation(profile), firmware, console);
    if open {
        board.sync_interrupts();
    }
    board
}

/// A controller that finds the lid and the disc as they are.
fn controller(identity: Identity, lid: Lid) -> Controller {
    let turning = !lid.is_open() && lid.disc().is_some();
    let mut drive = Controller::new(identity, turning);
    if lid.is_open() {
        drive.set_lid(true, false);
    }
    drive
}

impl Console {
    fn new(identity: Identity, discs: DiscSet, lid: Lid) -> Self {
        Self {
            identity,
            cdc: Cdc::new(),
            cd_events: None,
            drive: controller(identity, lid),
            sectors: SectorMemory::new(SECTOR_ID),
            discs,
            lid,
            near: None,
            offered: None,
            front: FrontSockets::new(),
            card_memory: CARD_IDS.map(CardMemory::new),
            card_units: [[0; 32]; 2],
            reset_held: false,
            serial: SerialPort::new(),
            serial_link: None,
            expansion2: Expansion2::new(false),
        }
    }

    /// The same parts just switched on. What is plugged in stays plugged in,
    /// the lid stays as it is, and the player's fingers stay on the buttons.
    fn switched_on(&self, identity: Identity) -> Self {
        let mut console = Self::new(identity, self.discs.clone(), self.lid);
        for (port, pad) in self.front.pads().into_iter().enumerate() {
            let fresh = pad.map(|held| {
                let mut pad = DigitalPad::new();
                pad.set_buttons(held.buttons());
                pad
            });
            console.front.set_pad(port, fresh);
        }
        for (slot, card) in self.front.cards().into_iter().enumerate() {
            let contents = self.card_memory[slot].bytes().first_chunk();
            if let (Some(_), Some(contents)) = (card, contents) {
                console.front.set_card(slot, Some(MemoryCard::new()));
                console.card_memory[slot].replace(contents);
                console.card_units[slot] = self.card_units[slot];
            }
        }
        console.reset_held = self.reset_held;
        if console.lid.is_open() {
            console.step_drive(0, 0);
        }
        console
    }

    /// Data sector in the drive pipeline (0 newest, 1 previous).
    pub(crate) fn cd_sector(&self, age: usize) -> Option<&[u8; mode2::SECTOR_BYTES]> {
        self.drive.state().1.buffered_data(&self.sectors, age)
    }

    /// Pending response at the tick `now`, including one caused by opening the
    /// lid.
    pub(crate) fn cd_response(&self, now: u64) -> Option<CdEvent> {
        self.cdc
            .pending()
            .then(|| CdEvent::Interrupt(Time::psx(now), self.cdc.snapshot()))
    }

    /// The disc in the drive.
    fn disc(&self) -> Option<(u8, &CdMedia)> {
        let position = self.lid.disc()?;
        Some((position, self.discs.disc(position)?))
    }

    /// One thing the user does to the drive.
    pub(crate) fn move_lid(&mut self, action: LidAction, now: u64) -> Result<(), LidError> {
        self.lid.apply(&self.discs, action)?;
        self.drive
            .set_lid(self.lid.is_open(), self.lid.disc().is_some());
        self.step_drive(0, now);
        Ok(())
    }

    /// Reads the frame that the drive comes to in the next part of a step, if
    /// there is one. On an error nothing in the machine has changed.
    pub(crate) fn fetch(&mut self) -> Result<(), MediaFault> {
        let Some((disc, media)) = self.disc() else {
            return Ok(());
        };
        let due = self.drive.due(media);
        let Some((number, _)) = due.filter(|&(_, clocks)| clocks < FETCH_AHEAD) else {
            return Ok(());
        };
        let near = self.near.as_ref();
        if near.is_none_or(|near| (near.disc, near.number) != (disc, number)) {
            let mut frame = Box::new(Frame::default());
            media.read_normalized(number, &mut frame)?;
            self.near = Some(Near {
                disc,
                number,
                frame,
            });
        }
        self.offered = Some(number);
        Ok(())
    }

    /// Ends a part of a step. What the drive may read depends on the state
    /// alone, not on what the host has read before.
    pub(crate) const fn end_part(&mut self) {
        self.offered = None;
    }

    /// Lets time pass in the CD controller.
    fn step_drive(&mut self, clocks: u32, now: u64) {
        let near = self.near.as_ref();
        let disc = self
            .lid
            .disc()
            .and_then(|position| self.discs.disc(position));
        let disc = disc.map(|media| Loaded {
            media,
            frame: near
                .filter(|near| self.offered == Some(near.number))
                .map(|near| (near.number, &*near.frame)),
        });
        // Only the sub-CPU can consume a command during step(). A pending
        // response blocks both acceptance and delivery until a host write.
        let observe = self.cd_events.is_some() && !self.cdc.pending();
        let waiting = if observe {
            self.cdc.waiting_command()
        } else {
            None
        };
        self.drive
            .step(clocks, &mut self.cdc, &mut self.sectors, disc);
        if observe {
            if let Some(request) = waiting
                && self.cdc.waiting_command().is_none()
            {
                let event = CdEvent::Command(Time::psx(now), request);
                if let Some(events) = &mut self.cd_events {
                    events.push(event);
                }
            }
            if let Some(event) = self.cd_response(now)
                && let Some(events) = &mut self.cd_events
            {
                events.push(event);
            }
        }
    }

    fn read_serial(&mut self, offset: u32) -> u32 {
        let word = if let Some(link) = &mut self.serial_link {
            match offset & 0xe {
                0x0 | 0x2 => link.read_data(),
                0x4 | 0x6 => link.read_status(),
                0x8 => u32::from(link.read_mode()),
                0xa => u32::from(link.read_control()),
                0xe => u32::from(link.read_baud()),
                _ => 0,
            }
        } else {
            match offset & 0xe {
                0x0 | 0x2 => self.serial.read_data(),
                0x4 | 0x6 => self.serial.read_status(),
                0x8 => u32::from(self.serial.read_mode()),
                0xa => u32::from(self.serial.read_control()),
                0xe => u32::from(self.serial.read_baud()),
                _ => 0,
            }
        };
        lane(word, if offset & 8 == 0 { offset } else { offset & 1 })
    }

    fn write_serial(&mut self, offset: u32, width: Width, value: u32) {
        if let Some(link) = &mut self.serial_link {
            match offset & 0xe {
                0x0 => link.write_data(value as u8),
                0x8 => {
                    link.write_mode(value as u16);
                    if width == Width::Word {
                        link.write_control((value >> 16) as u16);
                    }
                }
                0xa => link.write_control(value as u16),
                0xe => link.write_baud(value as u16),
                _ => {}
            }
        } else {
            match offset & 0xe {
                0x0 => self.serial.write_data(value as u8),
                0x8 => {
                    self.serial.write_mode(value as u16);
                    if width == Width::Word {
                        self.serial.write_control((value >> 16) as u16);
                    }
                }
                0xa => self.serial.write_control(value as u16),
                0xe => self.serial.write_baud(value as u16),
                _ => {}
            }
        }
    }
}

/// The CD controller's register for byte `index` of an access ([`top_psx::board`], note 3).
const fn disc_port(at: Place, index: u32) -> u8 {
    ((at.offset + if at.steps { index } else { 0 }) & 3) as u8
}

/// The bytes of an access, from the one at the address up.
fn gather(width: Width, mut byte: impl FnMut(u32) -> u8) -> u32 {
    (0..bytes(width)).fold(0, |word, index| {
        word | u32::from(byte(index)) << (index * 8)
    })
}

impl Endpoint for Console {
    const MEMORIES: MemoryProfile = MemoryProfile::RETAIL;

    fn wait(&self) -> Option<u32> {
        [self.drive.wait(&self.cdc), self.front.wait()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Clocks until [`Console::fetch`] has to look at the disc again.
    fn media_wait(&self) -> Option<u32> {
        let (_, media) = self.disc()?;
        match self.drive.due(media)?.1 {
            0 => Some(0),
            near if near < FETCH_AHEAD => None,
            far => Some(far - FETCH_AHEAD + 1),
        }
    }

    fn step(&mut self, clocks: u32, now: u64) -> Option<bool> {
        self.step_drive(clocks, now);
        self.front.step(clocks)
    }

    fn disc_sample(&mut self) -> [i16; 2] {
        self.drive.sample(&mut self.cdc, &self.sectors)
    }

    fn reset(&mut self, now: u64) {
        self.cdc = Cdc::new();
        self.drive = controller(self.identity, self.lid);
        self.front.set_lines(FrontSockets::new().lines());
        self.serial = SerialPort::new();
        if let Some(link) = &mut self.serial_link {
            link.reset();
        }
        self.expansion2 = Expansion2::new(false);
        self.step_drive(0, now);
    }

    fn lines(&self) -> Lines {
        let serial = self
            .serial_link
            .as_ref()
            .map_or_else(|| self.serial.interrupt(), SerialTransceiver::interrupt);
        Lines {
            disc: self.cdc.interrupt(),
            serial,
            expansion: false,
        }
    }

    /// Nothing is in the expansion connector.
    fn dma_request(&self, device: Device) -> bool {
        device == Device::Cdrom && self.cdc.transferring()
    }

    fn dma_take(&mut self, device: Device) -> u32 {
        if device == Device::Cdrom {
            u32::from_le_bytes([0; 4].map(|_: u8| self.cdc.read_data(&self.sectors)))
        } else {
            0
        }
    }

    fn read(&mut self, at: Place) -> u32 {
        match at.window {
            Window::Cdrom => gather(at.width, |index| {
                self.cdc.read(disc_port(at, index), &self.sectors)
            }),
            Window::Serial1 => self.read_serial(at.offset),
            Window::Expansion1 => gather(at.width, |index| {
                ParallelPort::Empty.read(at.offset + index)
            }),
            Window::Expansion2 => gather(at.width, |index| self.expansion2.read(at.offset + index)),
            Window::Expansion3 => u32::MAX,
        }
    }

    fn write(&mut self, at: Place, value: u32, now: u64) {
        let bytes = (0..bytes(at.width)).map(|index| (index, (value >> (index * 8)) as u8));
        match at.window {
            Window::Cdrom => {
                for (index, byte) in bytes {
                    self.cdc.write(disc_port(at, index), byte);
                }
                // The controller may take a command or go on with a response.
                self.step_drive(0, now);
            }
            Window::Serial1 => self.write_serial(at.offset, at.width, value),
            Window::Expansion2 => {
                for (index, byte) in bytes {
                    // Retail consoles have no debug serial chip to send to.
                    let _ = self.expansion2.write(at.offset + index, byte);
                }
            }
            Window::Expansion1 | Window::Expansion3 => {}
        }
    }

    fn select(&mut self, port: Option<u8>) -> Option<bool> {
        self.front.select(port).then_some(false)
    }

    fn byte_ends(&mut self, sent: u8) -> u8 {
        self.front.exchange(sent, &mut self.card_memory)
    }
}
