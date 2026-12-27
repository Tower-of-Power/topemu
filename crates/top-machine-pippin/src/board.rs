// SPDX-License-Identifier: MPL-2.0
//! The units behind the processor and the routing of each access.

use top_disc::{LidAction, MediaFault};
use top_pippin::{
    clock::ClockGenerator,
    dma::{Channel, Direction, Progress},
    interrupt::InterruptController,
    map::{DmaChannel, Interrupt, Region, Unit, VIDEO_INTERRUPT},
    memory::Memory,
    video::{Pins, Unmodelled, VideoController},
};
use top_ppc::{Access, Bus, BusFault, Size};
use top_scc8530::{CHANNEL_A, CHANNEL_B};

use crate::{
    beam::Beam,
    desktop::Desktop,
    disc::{Disc, TrayError},
    flash::Storage,
    observe::{History, Trace, Transfer},
    output::Picture,
    reach::{Master, Reach, Refusal, reach},
    serial::Serial,
    sound::Sound,
};

/// The interrupt source of each DMA channel.
const SOURCES: [Interrupt; 11] = [
    Interrupt::DmaScsi,
    Interrupt::DmaFloppy,
    Interrupt::DmaEthernetTransmit,
    Interrupt::DmaEthernetReceive,
    Interrupt::DmaSerialATransmit,
    Interrupt::DmaSerialAReceive,
    Interrupt::DmaSerialBTransmit,
    Interrupt::DmaSerialBReceive,
    Interrupt::DmaAudioOut,
    Interrupt::DmaAudioIn,
    Interrupt::DmaScsiFast,
];
/// Number of DMA channels.
pub(crate) const CHANNELS: usize = SOURCES.len();
/// The channel of the SCSI controller with the drive.
const DISC_CHANNEL: usize = DmaChannel::ScsiFast as usize;
/// Each channel of the serial controller with its output and input channel and
/// its interrupt.
const SERIAL: [(usize, DmaChannel, DmaChannel, Interrupt); 2] = [
    (
        CHANNEL_A,
        DmaChannel::SerialATransmit,
        DmaChannel::SerialAReceive,
        Interrupt::SerialA,
    ),
    (
        CHANNEL_B,
        DmaChannel::SerialBTransmit,
        DmaChannel::SerialBReceive,
        Interrupt::SerialB,
    ),
];
/// The channels of the audio codec.
const SOUND_OUT: usize = DmaChannel::AudioOut as usize;
const SOUND_IN: usize = DmaChannel::AudioIn as usize;

/// Everything on the board but the processor.
pub struct Board {
    pub(crate) memory: Memory,
    pub(crate) interrupts: InterruptController,
    /// Events awaiting publication at the next retained cut.
    pub(crate) history: History,
    pub(crate) channels: [Channel; CHANNELS],
    pub(crate) video: VideoController,
    pub(crate) generator: ClockGenerator,
    pub(crate) beam: Beam,
    pub(crate) picture: Picture,
    pub(crate) desktop: Desktop,
    pub(crate) disc: Disc,
    pub(crate) sound: Sound,
    pub(crate) flash: Storage,
    pub(crate) serial: Serial,
    /// Tick up to which the raster has run: the start of the present part.
    pub(crate) now: u64,
    /// The access that stops the run, until the machine takes it.
    pub(crate) refusal: Option<Refusal>,
    /// The host could not read the disc. What the board did since then has no
    /// meaning, and it stays until a state is loaded.
    pub(crate) fault: Option<MediaFault>,
    /// Stores by a channel inside an access of the processor, which cannot
    /// see them until its part ends: address and bytes.
    pub(crate) stored: [Option<(u32, u32)>; 2],
}

/// The bus as a DMA channel sees it. `stored` hears of each store to memory.
struct ChannelBus<'a, F, T> {
    memory: &'a mut Memory,
    refusal: &'a mut Option<Refusal>,
    channel: u8,
    stored: F,
    trace: &'a mut T,
}

impl<F, T> ChannelBus<'_, F, T> {
    /// No device answers a channel: whether one can is not known.
    fn select(&mut self, address: u32, size: Size, write: bool) -> Result<Region, BusFault> {
        let region = self.memory.region(address, size);
        let Region::Device(unit, _) = region else {
            return Ok(region);
        };
        let master = Master::Channel(self.channel);
        self.refusal
            .get_or_insert(access(unit, address, size, write, master));
        Err(BusFault)
    }
}

impl<F: FnMut(u32, u32), T: Trace> Bus for ChannelBus<'_, F, T> {
    fn read(&mut self, address: u32, size: Size, kind: Access) -> Result<u64, BusFault> {
        let region = self.select(address, size, false)?;
        let result = self.memory.read(address, size, kind);
        self.trace.push(
            Master::Channel(self.channel),
            address,
            region,
            size,
            Transfer::read(kind, result),
        );
        result
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let region = self.select(address, size, true)?;
        (self.stored)(address, size.bytes());
        let result = self.memory.write(address, size, value);
        self.trace.push(
            Master::Channel(self.channel),
            address,
            region,
            size,
            Transfer::write(size, value, result),
        );
        result
    }
}

const fn access(unit: Unit, address: u32, size: Size, write: bool, master: Master) -> Refusal {
    Refusal::Access {
        unit,
        address,
        size,
        write,
        master,
    }
}

/// The channel and the register that an offset in the I/O controller
/// selects.
fn channel_register(offset: u32) -> Option<(usize, u32)> {
    let inside = offset.checked_sub(DmaChannel::Scsi.registers())?;
    let channel = (inside >> 8) as usize;
    (channel < CHANNELS).then_some((channel, inside & 0xFF))
}

/// `size` bytes at `offset` of the little-endian registers that `read` gives
/// by the offset of their word. `None` when no register is there.
fn lanes(offset: u32, size: Size, read: impl FnOnce(u32) -> Option<u32>) -> Option<u64> {
    let first = (offset & 3) as usize;
    let bytes = read(offset & !3)?.to_le_bytes();
    let lanes = bytes.get(first..first + size.bytes() as usize)?;
    let value = lanes.iter();
    Some(value.fold(0, |value, &byte| value << 8 | u64::from(byte)))
}

impl Board {
    pub(crate) fn new(memory: Memory, disc: Disc) -> Self {
        let mut board = Self {
            memory,
            interrupts: InterruptController::new(),
            history: History::default(),
            channels: [const { Channel::new() }; CHANNELS],
            video: VideoController::new(),
            generator: ClockGenerator::new(),
            beam: Beam::new(),
            picture: Picture::default(),
            desktop: Desktop::new(),
            disc,
            sound: Sound::new(),
            flash: Storage::new(),
            serial: Serial::new(),
            now: 0,
            refusal: None,
            fault: None,
            stored: [None; 2],
        };
        board.drive_disc_lines();
        board.drive_serial_lines(0);
        board
    }

    /// The memories and the host bridge.
    #[must_use]
    pub const fn memory(&self) -> &Memory {
        &self.memory
    }

    #[must_use]
    pub const fn interrupts(&self) -> &InterruptController {
        &self.interrupts
    }

    /// The DMA channels by number.
    #[must_use]
    pub const fn channels(&self) -> &[Channel; CHANNELS] {
        &self.channels
    }

    /// The video controller and its colour table.
    #[must_use]
    pub const fn video(&self) -> &VideoController {
        &self.video
    }

    /// Pixel rate in Hz as a numerator and denominator.
    #[must_use]
    pub const fn pixel_clock(&self) -> (u64, u64) {
        let clock = self.generator.clock();
        (clock.hertz, clock.divider)
    }

    /// Passive Taos readback, including the live tray and blanking pins.
    #[must_use]
    pub fn video_register(&self, offset: u32, size: Size) -> Option<u32> {
        let pins = Pins {
            blank: self.beam.in_vertical_blank(),
            tray_open: self.disc.tray().is_open(),
        };
        self.video.read(offset, size, pins)
    }

    /// The position of the raster.
    #[must_use]
    pub const fn beam(&self) -> &Beam {
        &self.beam
    }

    /// The VIA and the Cuda.
    #[must_use]
    pub const fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// The SCSI controller and the CD-ROM drive.
    #[must_use]
    pub const fn disc(&self) -> &Disc {
        &self.disc
    }

    /// The flash storage.
    #[must_use]
    pub const fn flash(&self) -> &Storage {
        &self.flash
    }

    /// The serial controller.
    #[must_use]
    pub const fn serial(&self) -> &Serial {
        &self.serial
    }

    /// The audio codec.
    #[must_use]
    pub const fn sound(&self) -> &Sound {
        &self.sound
    }

    /// Runs the devices to tick `now` and the edges on it. All but the
    /// raster stop at their last change; [`Self::settle`] brings them to the
    /// tick.
    ///
    /// The disc has no line to the others but through the interrupt
    /// controller and its channel, which come after all of them, so its
    /// changes need no order with theirs. The same is true of the serial
    /// controller, the codec, which runs on its own ([`Sound::run`]) with the
    /// output of the drive at each step, and the flash storage, which only the
    /// processor sees.
    ///
    /// The codec must run ([`Sound::run`]) before the next of its steps comes,
    /// which is far longer than a part of a step of the processor.
    pub(crate) fn run_devices(&mut self, now: u64) {
        loop {
            // On one tick the drive comes first.
            match (self.disc.due(now), self.sound.disc_due(now)) {
                (Some(due), step) if step.is_none_or(|step| due <= step) => self.run_disc(due),
                (_, Some(step)) => self.take_disc_sound(step),
                _ => break,
            }
            if self.fault.is_some() {
                return;
            }
        }
        while let Some(due) = self.serial.due(now) {
            self.run_serial(due);
        }
        while let Some(due) = self.desktop.due(now) {
            self.run_raster(due);
            self.run_desktop(due);
        }
        self.run_raster(now);
        self.flash.run(now);
    }

    /// Runs every device but the codec to tick `now`, with nothing left
    /// behind it.
    pub(crate) fn settle(&mut self, now: u64) {
        self.run_devices(now);
        self.run_disc(now);
        self.run_serial(now);
        self.run_desktop(now);
    }

    fn drive_interrupt(&mut self, now: u64, source: Interrupt, active: bool) {
        let before = self.interrupts;
        self.interrupts.drive(source, active);
        if self.interrupts != before {
            self.history.level(now, source as u8, active);
        }
    }

    /// Runs the serial controller to a tick with no change of its own before
    /// it.
    fn run_serial(&mut self, now: u64) {
        self.serial.run(now);
        self.drive_serial_lines(now);
    }

    fn drive_serial_lines(&mut self, now: u64) {
        for (channel, output, _, interrupt) in SERIAL {
            self.drive_interrupt(now, interrupt, self.serial.interrupt(channel));
            self.serial
                .drive_status(channel, &mut self.channels[output as usize]);
        }
    }

    /// An access of the processor to the serial controller, at the start of the
    /// present part. The chip has eight data lines.
    fn serial_read(&mut self, unit: Unit, offset: u32, size: Size) -> Option<u8> {
        if size != Size::Byte {
            return None;
        }
        self.run_serial(self.now);
        let value = self.serial.read(unit, offset);
        self.drive_serial_lines(self.now);
        value
    }

    fn serial_write(&mut self, unit: Unit, offset: u32, size: Size, value: u8) -> bool {
        if size != Size::Byte {
            return false;
        }
        self.run_serial(self.now);
        let done = self.serial.write(unit, offset, value);
        self.drive_serial_lines(self.now);
        done
    }

    /// Runs the SCSI controller and the drive to a tick with no change of
    /// theirs before it.
    fn run_disc(&mut self, now: u64) {
        if let Err(fault) = self.disc.run(now) {
            self.fault.get_or_insert(fault);
        }
        self.drive_disc_lines();
    }

    fn take_disc_sound(&mut self, step: u64) {
        match self.disc.sound(step) {
            Ok(sample) => {
                self.sound.hear_disc(sample);
                self.drive_disc_lines();
            }
            Err(fault) => {
                self.fault.get_or_insert(fault);
            }
        }
    }

    /// The user at the tray ([`Disc::move_tray`]).
    pub(crate) fn move_tray(&mut self, action: LidAction) -> Result<(), TrayError> {
        let done = self.disc.move_tray(action);
        self.drive_disc_lines();
        done
    }

    fn drive_disc_lines(&mut self) {
        self.drive_interrupt(
            self.disc.at,
            Interrupt::ScsiFast,
            self.disc.controller().interrupt(),
        );
        self.disc.drive_status(&mut self.channels[DISC_CHANNEL]);
    }

    /// An access of the processor to the SCSI controller, at the start of the
    /// present part. The chip has eight data lines.
    fn disc_read(&mut self, offset: u32, size: Size) -> Option<u8> {
        if size != Size::Byte {
            return None;
        }
        self.run_disc(self.now);
        let value = self.disc.read(offset);
        self.drive_disc_lines();
        value
    }

    fn disc_write(&mut self, offset: u32, size: Size, value: u8) -> bool {
        if size != Size::Byte {
            return false;
        }
        self.run_disc(self.now);
        let done = self.disc.write(offset, value);
        self.drive_disc_lines();
        done
    }

    /// Runs the VIA and the Cuda to a tick with no change of theirs before
    /// it. The raster is there.
    fn run_desktop(&mut self, now: u64) {
        self.desktop.run(now, &mut self.generator, &mut self.beam);
        self.drive_via_line(now);
    }

    fn drive_via_line(&mut self, now: u64) {
        self.drive_interrupt(now, Interrupt::Via, self.desktop.via.interrupt());
    }

    /// An access of the processor to the VIA, at the start of the present
    /// part. The chip has eight data lines.
    fn via_read(&mut self, offset: u32, size: Size) -> Option<u8> {
        if size != Size::Byte {
            return None;
        }
        self.run_desktop(self.now);
        let value = self.desktop.read(offset);
        self.drive_via_line(self.now);
        Some(value)
    }

    fn via_write(&mut self, offset: u32, size: Size, value: u8) -> bool {
        if size != Size::Byte {
            return false;
        }
        self.run_desktop(self.now);
        self.desktop.write(offset, value);
        self.drive_via_line(self.now);
        true
    }

    /// Runs the raster to tick `now` and the edges on it.
    fn run_raster(&mut self, now: u64) {
        self.now = now;
        while self.beam.line_ends_by(now) {
            self.picture
                .read(&self.beam, &self.video, self.memory.frame_buffer().bytes());
            let blank = self.beam.in_vertical_blank();
            self.beam.next_line(self.generator.clock());
            if self.beam.in_vertical_blank() && !blank {
                self.video.enter_blank();
                self.drive_video_line(self.beam.line_ticks().0);
            }
        }
    }

    fn drive_video_line(&mut self, now: u64) {
        self.drive_interrupt(now, VIDEO_INTERRUPT, self.video.interrupt());
    }

    fn write_video(&mut self, address: u32, offset: u32, size: Size, value: u32) {
        match self.video.write(offset, size, value) {
            Ok(false) => self.drive_video_line(self.now),
            Ok(true) => {
                let timing = self.video.timing();
                if self.beam.program(self.now, timing, self.generator.clock()) {
                    self.picture.restart(self.now);
                }
            }
            Err(Unmodelled::Register) => {
                let master = Master::Processor;
                self.refusal = Some(access(Unit::Video, address, size, true, master));
            }
            Err(reason) => self.refusal = Some(Refusal::Picture { address, reason }),
        }
    }

    /// Crate note 9.
    pub(crate) fn reset(&mut self) {
        self.video = VideoController::new();
        self.generator = ClockGenerator::new();
        if self.beam.program(self.now, None, self.generator.clock()) {
            self.picture.restart(self.now);
        }
        self.desktop.reset();
        self.memory.bridge = top_pippin::bridge::HostBridge::new();
        self.interrupts = InterruptController::new();
        for channel in &mut self.channels {
            channel.reset();
        }
        self.sound.reset();
        self.disc.reset();
        self.drive_disc_lines();
        self.serial.reset();
        self.drive_serial_lines(self.now);
        self.history.reset();
    }

    /// Lets every channel do one step, in the order of their numbers.
    /// `stored` hears of each store.
    pub(crate) fn serve_channels(
        &mut self,
        trace: &mut impl Trace,
        mut stored: impl FnMut(u32, u32),
    ) {
        let (mut moved, mut sent) = (false, false);
        for (number, &source) in SOURCES.iter().enumerate() {
            let channel = &mut self.channels[number];
            let mut bus = ChannelBus {
                memory: &mut self.memory,
                refusal: &mut self.refusal,
                channel: number as u8,
                stored: &mut stored,
                trace,
            };
            match channel.step(&mut bus) {
                Progress::Ran { interrupt: true } => {
                    self.drive_interrupt(self.now, source, true);
                }
                Progress::Transfer(direction) if number == DISC_CHANNEL => {
                    match self.disc.transfer(self.now, direction, channel, &mut bus) {
                        Ok(done) => moved = done,
                        Err(fault) => {
                            self.fault.get_or_insert(fault);
                        }
                    }
                }
                Progress::Transfer(Direction::ToDevice) if number == SOUND_OUT => {
                    self.sound.fill(channel, &mut bus);
                }
                Progress::Transfer(Direction::ToMemory) if number == SOUND_IN => {
                    self.sound.drain(channel, &mut bus);
                }
                Progress::Transfer(direction) => {
                    let serial = SERIAL.iter().find(|(_, output, input, _)| {
                        let own = match direction {
                            Direction::ToDevice => *output,
                            Direction::ToMemory => *input,
                        };
                        number == own as usize
                    });
                    if let Some(&(line, ..)) = serial {
                        sent |= self
                            .serial
                            .transfer(self.now, line, direction, channel, &mut bus);
                    }
                }
                _ => {}
            }
        }
        if moved {
            self.drive_disc_lines();
        }
        if sent {
            self.drive_serial_lines(self.now);
        }
    }

    /// The little-endian register at the word `offset` of the I/O
    /// controller.
    fn io_register(&self, offset: u32) -> Option<u32> {
        match channel_register(offset) {
            Some((channel, register)) => self.channels[channel].read(register),
            None => self.interrupts.read(offset),
        }
    }

    /// Writes a whole register. Returns `false` when there is none.
    fn io_write(&mut self, offset: u32, size: Size, value: u64, trace: &mut impl Trace) -> bool {
        if size != Size::Word || offset & 3 != 0 {
            return false;
        }
        let value = (value as u32).swap_bytes();
        let Some((number, register)) = channel_register(offset) else {
            let before = self.interrupts;
            let written = self.interrupts.write(offset, value);
            if written {
                self.history
                    .write(self.now, offset, value, &before, &self.interrupts);
            }
            return written;
        };
        let stored = &mut self.stored;
        let mut bus = ChannelBus {
            memory: &mut self.memory,
            refusal: &mut self.refusal,
            channel: number as u8,
            trace,
            stored: |address, bytes| {
                // A register write stores a status and a count at most.
                if let Some(free) = stored.iter_mut().find(|entry| entry.is_none()) {
                    *free = Some((address, bytes));
                }
            },
        };
        let requests = self.channels[number].write(&mut bus, register, value);
        if requests == Some(true) {
            self.drive_interrupt(self.now, SOURCES[number], true);
        }
        requests.is_some()
    }

    fn read_at(
        &mut self,
        region: Region,
        address: u32,
        size: Size,
        kind: Access,
    ) -> Result<u64, BusFault> {
        let Region::Device(unit, offset) = region else {
            return self.memory.read(address, size, kind);
        };
        let value = match reach(unit) {
            Reach::Bridge => return self.memory.read(address, size, kind),
            Reach::IoController => lanes(offset, size, |word| self.io_register(word)),
            Reach::Sound => lanes(offset, size, |word| self.sound.read(word)),
            Reach::Video => self.video_register(offset, size).map(u64::from),
            Reach::ColourTable => self.video.read_colour(offset, size).map(u64::from),
            Reach::Via => self.via_read(offset, size).map(u64::from),
            Reach::Disc => self.disc_read(offset, size).map(u64::from),
            Reach::Serial => self.serial_read(unit, offset, size).map(u64::from),
            Reach::Flash => Some(self.flash.read(offset, size)),
            Reach::Refused(_) => None,
        };
        Ok(value.unwrap_or_else(|| {
            self.refusal = Some(access(unit, address, size, false, Master::Processor));
            0
        }))
    }

    fn write_at(
        &mut self,
        region: Region,
        address: u32,
        size: Size,
        value: u64,
        trace: &mut impl Trace,
    ) -> Result<(), BusFault> {
        let Region::Device(unit, offset) = region else {
            return self.memory.write(address, size, value);
        };
        let done = match reach(unit) {
            Reach::Bridge => return self.memory.write(address, size, value),
            Reach::IoController => self.io_write(offset, size, value, trace),
            Reach::Sound => {
                size == Size::Word && self.sound.write(offset, (value as u32).swap_bytes())
            }
            Reach::Video => {
                self.write_video(address, offset, size, value as u32);
                return Ok(());
            }
            Reach::ColourTable => self.video.write_colour(offset, size, value as u32),
            Reach::Via => self.via_write(offset, size, value as u8),
            Reach::Disc => self.disc_write(offset, size, value as u8),
            Reach::Serial => self.serial_write(unit, offset, size, value as u8),
            Reach::Flash => {
                self.flash.write(self.now, offset, size, value);
                true
            }
            Reach::Refused(_) => false,
        };
        if !done {
            self.refusal = Some(access(unit, address, size, true, Master::Processor));
        }
        Ok(())
    }
}

/// Borrow the board for a processor part. Capture the decode before a
/// configuration write can move the I/O block.
pub(crate) struct ProcessorBus<'a, T> {
    pub board: &'a mut Board,
    pub trace: &'a mut T,
}

impl<T: Trace> Bus for ProcessorBus<'_, T> {
    fn read(&mut self, address: u32, size: Size, kind: Access) -> Result<u64, BusFault> {
        let region = self.board.memory.region(address, size);
        let result = self.board.read_at(region, address, size, kind);
        self.trace.push(
            Master::Processor,
            address,
            region,
            size,
            Transfer::read(kind, result),
        );
        result
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let region = self.board.memory.region(address, size);
        let result = self
            .board
            .write_at(region, address, size, value, self.trace);
        self.trace.push(
            Master::Processor,
            address,
            region,
            size,
            Transfer::write(size, value, result),
        );
        result
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, size: Size, kind: Access) -> Result<u64, BusFault> {
        self.read_at(self.memory.region(address, size), address, size, kind)
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        self.write_at(
            self.memory.region(address, size),
            address,
            size,
            value,
            &mut (),
        )
    }
}
