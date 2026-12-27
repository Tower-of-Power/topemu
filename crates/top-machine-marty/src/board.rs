// SPDX-License-Identifier: MPL-2.0
//! The devices of the board, their time, and the cycles of the processor.
//!
//! # Rules
//!
//! 1. **Own time.** A device runs when something can see or change it: a cycle
//!    that reaches it runs it to the tick of the cycle first. A cycle on main
//!    memory runs nothing but what is due.
//! 2. **Wake.** [`Board::wake`] is a tick before which no interrupt line changes
//!    by itself. Nothing passes it: at the wake all devices run, their lines go
//!    to the interrupt controllers, and the next wake is found. So a line that
//!    falls and rises between two cycles is an edge there too.
//! 3. **Ties.** Devices with an event at the same tick run in the order of
//!    `Board::run`, ADR-0055 section 4, tie revision 1.
//! 4. **Lines.** After a cycle at a device with an interrupt line or a DMA
//!    request, the lines are driven again at once.
//! 5. **Word cycle at a port.** It is two byte cycles at the same tick, the low
//!    port first. The port after `FFFFh` is `0000h`, `single-source
//!    (Geartowns)`.
//! 6. **Bus.** The DMA controller makes its units between the cycles of the
//!    processor. If both want the bus at the same tick, the controller has it.
//!    A cycle that comes during a unit starts at its end, and is then the next
//!    owner of the bus. ADR-0055 section 4; the times are in
//!    [`top_marty::bus`].
//! 7. **Sprites.** A cycle of the processor in sprite memory or linear video
//!    memory holds the sprite engine back, one of the DMA controller does not.

use top_marty::Model;
use top_marty::bus::{Bus, Place};
use top_marty::card::CardSlot;
use top_marty::cd::Cd;
use top_marty::dma::{Devices, Dma, Source};
use top_marty::enhance::{CdSpeed, Enhancements};
use top_marty::floppy::Floppy;
use top_marty::fm::Fm;
use top_marty::interrupt::{Interrupts, Line};
use top_marty::keyboard::KeyboardPort;
use top_marty::map::{Location, RamSize, Region};
use top_marty::memory::{Battery, Memory, Roms, Windows};
use top_marty::mixer::Mixer;
use top_marty::pad::{PadPorts, Unit};
use top_marty::pcm::Pcm;
use top_marty::port::{self, Device};
use top_marty::rtc::{self, Rtc};
use top_marty::sound;
use top_marty::system::{ResetCause, SERIAL_ROM_SIZE, System};
use top_marty::timers::{self, ChannelTimers, IntervalTimer};
use top_marty::video::crtc::Raster;
use top_marty::video::output::Colour;
use top_marty::video::{access, field};
use top_state::StateError;
use top_state::file::PowerOn;
use top_upd71071::{Step, Transfer};

use crate::disk::Disk;
use crate::processor::Access;
use crate::step::{self, Answer};
use crate::video::Video;

/// Takes the picture and the sound of a run.
pub trait Sink {
    /// Whether the picture must be made. It changes nothing in the machine.
    fn wants_picture(&self) -> bool {
        true
    }

    /// Part of a line of the picture: its place, the clock in the line at which
    /// it starts, and a colour for each clock. The strips of a field come in
    /// their order and do not overlap. A place that no strip of a field gives is
    /// blank.
    fn strip(&mut self, raster: Raster, clock: u32, colours: &[Colour]);

    /// The picture of a field is complete. The next one starts at this tick,
    /// which is the next one.
    fn field(&mut self, time: u64);

    /// A pair of samples, left and right, with the tick of its end.
    fn sound(&mut self, time: u64, pair: [i16; 2]);
}

/// Takes nothing.
impl Sink for () {
    fn wants_picture(&self) -> bool {
        false
    }

    fn strip(&mut self, _: Raster, _: u32, _: &[Colour]) {}

    fn field(&mut self, _: u64) {}

    fn sound(&mut self, _: u64, _: [i16; 2]) {}
}

/// What the console gets when it is switched on.
pub struct Launch {
    /// Total fitted main memory. Fixed for this launch and its power cycles.
    pub ram: RamSize,
    /// The firmware identifies the board. It stays fitted over power cycles.
    pub roms: Roms,
    /// The serial identification ROM.
    /// [`blank_serial_rom`](top_marty::system::blank_serial_rom) replaces a
    /// missing one.
    pub serial_rom: [u8; SERIAL_ROM_SIZE],
    /// What the battery kept of the settings and the backup memory.
    pub battery: Battery,
    /// The clock chip.
    pub clock: rtc::Start,
    /// The floppy in its drive.
    pub floppy: Option<Disk>,
    /// The units in the pad ports.
    pub units: [Unit; 2],
    /// What the memories hold.
    pub power: PowerOn,
    /// Opt-in hardware enhancements (defaulting to stock console hardware).
    pub enhancements: Enhancements,
}

impl Launch {
    /// Check the fitted devices before opening any persistence units.
    ///
    /// # Errors
    /// The car board has no drive and only the documented on-board RAM.
    pub fn check_devices(
        model: Model,
        ram: RamSize,
        floppy: Option<&Disk>,
    ) -> Result<(), StateError> {
        if !model.has_floppy() && floppy.is_some() {
            return Err(StateError::IncompatibleOption(
                "Car Marty has no floppy drive",
            ));
        }
        if model == Model::Car && ram != RamSize::Standard {
            return Err(StateError::IncompatibleOption(
                "Car Marty requires 2 MiB RAM",
            ));
        }
        Ok(())
    }
}

/// The controller and the place for the disk exist together, even when empty.
pub(crate) struct Drive {
    pub(crate) controller: Floppy,
    pub(crate) disk: Disk,
}

impl Drive {
    fn new(floppy: Option<Disk>) -> Self {
        let mut controller = Floppy::POWER_ON;
        if let Some(disk) = &floppy {
            disk.insert_into(&mut controller);
        }
        Self {
            controller,
            disk: floppy.unwrap_or_else(Disk::none),
        }
    }
}

/// The board. The CD drive and the card slot are empty, and no keyboard is
/// plugged in.
pub struct Board {
    /// Tick of the last [`Self::run`].
    now: u64,
    /// No device changes an interrupt line or a request by itself before this
    /// tick. It follows from the devices, and is not state.
    wake: u64,
    /// Construction-bound opt-in enhancements (outside saved scalars).
    pub(crate) enhancements: Enhancements,
    pub(crate) bus: Bus,
    pub(crate) memory: Memory,
    pub(crate) system: System,
    pub(crate) interrupts: Interrupts,
    pub(crate) channels: ChannelTimers,
    pub(crate) interval: IntervalTimer,
    pub(crate) dma: Dma,
    pub(crate) video: Video,
    pub(crate) mixer: Mixer,
    pub(crate) fm: Fm,
    pub(crate) pcm: Pcm,
    pub(crate) cd: Cd,
    pub(crate) drive: Option<Drive>,
    pub(crate) pads: PadPorts,
    pub(crate) keyboard: KeyboardPort,
    pub(crate) card: CardSlot,
    pub(crate) rtc: Rtc,
}

impl Board {
    /// The board at power-on, tick 0.
    ///
    /// # Errors
    /// Rejects media or a RAM card the board cannot take.
    pub fn new(launch: Launch) -> Result<Self, StateError> {
        let model = launch.roms.model();
        Launch::check_devices(model, launch.ram, launch.floppy.as_ref())?;
        let enhancements = launch.enhancements;
        let mut board = Self {
            now: 0,
            wake: 0,
            enhancements,
            bus: Bus::POWER_ON,
            memory: Memory::with_ram(launch.roms, launch.power, launch.ram),
            system: System::new(launch.serial_rom),
            interrupts: Interrupts::new(),
            channels: ChannelTimers::new(),
            interval: IntervalTimer::POWER_ON,
            dma: Dma::POWER_ON,
            video: Video::new(launch.power, enhancements.sprite_limit_off),
            mixer: Mixer::new(),
            fm: Fm::new(),
            pcm: Pcm::new(),
            cd: Cd::new(),
            drive: model.has_floppy().then(|| Drive::new(launch.floppy)),
            pads: PadPorts::new(launch.units),
            keyboard: KeyboardPort::POWER_ON,
            card: CardSlot::POWER_ON,
            rtc: Rtc::new(launch.clock),
        };
        board.memory.put_back(&launch.battery);
        board.drive_lines(0);
        board.find_wake(0);
        Ok(board)
    }

    /// Fitted board, independent of the current bank latches.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.memory.roms().model()
    }

    /// Launch-bound enhancements active on this board.
    #[must_use]
    pub const fn enhancements(&self) -> Enhancements {
        self.enhancements
    }

    pub(crate) fn floppy(&self) -> Option<&Floppy> {
        self.drive.as_ref().map(|drive| &drive.controller)
    }

    fn advance_drive(&mut self, now: u64) {
        if let Some(drive) = &mut self.drive {
            drive.controller.advance(now, &mut drive.disk.place);
        }
    }

    /// The devices came from a state that was saved after a run through `now`:
    /// find what follows from them.
    pub(crate) fn resume(&mut self, now: u64) {
        self.now = now;
        self.video.find_line_end(now);
        self.find_wake(now);
    }

    /// The memories and their map.
    #[must_use]
    pub const fn memory(&self) -> &Memory {
        &self.memory
    }

    /// The clock chip.
    #[must_use]
    pub const fn rtc(&self) -> &Rtc {
        &self.rtc
    }

    /// The pad ports.
    pub const fn pads_mut(&mut self) -> &mut PadPorts {
        &mut self.pads
    }

    /// Whether software switched the console off.
    #[must_use]
    pub const fn power_off(&self) -> bool {
        self.system.power_off()
    }

    /// A tick after the last cycle or boundary, before which the processor sees
    /// no new interrupt.
    #[must_use]
    pub fn wake(&self) -> u64 {
        let unit = self.bus.next_unit();
        unit.map_or(self.wake, |unit| unit.min(self.wake))
    }

    /// The processor shut down. The board resets it at the next boundary.
    pub const fn shut_down(&mut self) {
        self.system.request_reset(ResetCause::Shutdown);
    }

    /// Whether the processor must be reset now, at a boundary. Clears the
    /// request.
    pub fn take_reset(&mut self) -> bool {
        let reset = self.system.take_reset(&mut self.memory);
        if reset {
            self.video.planes.processor_reset();
        }
        reset
    }

    /// Level of the interrupt input of the processor at a boundary.
    pub fn interrupt(&mut self, now: u64, sink: &mut impl Sink) -> bool {
        self.catch_up(now, sink);
        self.interrupts.request()
    }

    /// Run every device through the last tick of a run.
    pub fn finish(&mut self, now: u64, sink: &mut impl Sink) {
        self.catch_up(now, sink);
        self.run(now, sink);
        self.rtc.advance(now);
    }

    /// Pass every wake until `now`, and make every DMA unit.
    fn catch_up(&mut self, now: u64, sink: &mut impl Sink) {
        loop {
            let wake = self.wake();
            if wake > now {
                return;
            }
            self.run(wake, sink);
            self.find_wake(wake);
            // The devices come first at the same tick, and can end the request.
            if self.bus.next_unit() == Some(wake) {
                self.transfer(wake);
            }
        }
    }

    /// Make a DMA unit. Every device is at `now`.
    fn transfer(&mut self, now: u64) {
        let transfer = match self.step_dma() {
            Step::Transfer(transfer) => Some(transfer),
            // The console has no second controller: a cascade moves nothing.
            Step::Cascade { .. } | Step::Unsupported { .. } | Step::Idle => None,
        };
        let ended = |unit: &Transfer| unit.terminal_count && unit.channel == Source::Cd.channel();
        if transfer.is_some_and(|unit| ended(&unit)) {
            self.cd
                .dma_terminal_count_with_speed(self.enhancements.cd_speed);
        }
        self.drive_requests();
        let kept = self.dma.bus_request();
        if !kept {
            // The controller looks at the requests again after a release.
            self.step_dma();
        }
        self.bus.unit(now, kept);
        self.settle(now);
    }

    fn step_dma(&mut self) -> Step {
        let mut windows = VideoAndCard {
            video: &mut self.video,
            pcm: &mut self.pcm,
            card: &self.card,
        };
        let mut drives = Drives {
            cd: &mut self.cd,
            cd_speed: self.enhancements.cd_speed,
            floppy: self.drive.as_mut().map(|drive| &mut drive.controller),
        };
        self.dma.step(&mut self.memory, &mut windows, &mut drives)
    }

    /// Run every device with an interrupt line to `now`, which is not behind
    /// [`Self::wake`]. The order is that of the events at one tick.
    fn run(&mut self, now: u64, sink: &mut impl Sink) {
        if now > self.now && field::next_field(self.now) == Some(now) {
            self.video.start_field(now, self.memory.sprite_ram(), sink);
            self.interrupts.raise_vertical();
        } else {
            self.run_video(now, sink);
        }
        self.interval.advance(now);
        self.run_sound(now, sink);
        self.advance_drive(now);
        self.keyboard.advance(now);
        self.now = now;
        self.drive_lines(now);
    }

    fn run_video(&mut self, now: u64, sink: &mut impl Sink) {
        self.video.run(now, self.memory.sprite_ram(), sink);
    }

    /// Run the timer channels, the sound chips and the CD controller, which the
    /// mixer hears.
    fn run_sound(&mut self, now: u64, sink: &mut impl Sink) {
        let cd_speed = self.enhancements.cd_speed;
        let Self {
            channels,
            fm,
            pcm,
            cd,
            ..
        } = self;
        self.mixer.advance(
            now,
            |until, sources| {
                channels.play(until, |time, level| sources.buzzer(time, level));
                fm.advance(until, |time, sample| sources.fm(time, sample));
                pcm.advance(until, |time, sample| sources.pcm(time, sample));
                while let Some(event) = cd.next_event().filter(|event| *event < until) {
                    cd.sound(event, |time, level| sources.cd(time, level));
                    run_cd(cd, event, cd_speed);
                }
                cd.sound(until, |time, level| sources.cd(time, level));
                run_cd(cd, until, cd_speed);
            },
            |time, pair| sink.sound(time, pair),
        );
        // A write can put an event at its own tick.
        run_cd(cd, now, cd_speed);
    }

    /// Drive the interrupt lines and the DMA requests with the levels of the
    /// devices.
    fn drive_lines(&mut self, now: u64) {
        let floppy_irq = self.floppy().is_some_and(Floppy::interrupt);
        let interrupts = &mut self.interrupts;
        interrupts.set_timers(&self.channels, &self.interval);
        interrupts.set_line(Line::Keyboard, self.keyboard.interrupt());
        interrupts.set_line(Line::Floppy, floppy_irq);
        interrupts.set_line(Line::Cd, self.cd.interrupt());
        interrupts.set_line(Line::Sound, sound::interrupt(&self.fm, &self.pcm));
        self.drive_requests();
        self.bus.set_request(self.dma.bus_request(), now);
    }

    fn drive_requests(&mut self) {
        if let Some(drive) = &self.drive {
            self.dma
                .set_request(Source::Floppy, drive.controller.dma_request());
        } else {
            self.dma.disconnect_floppy();
        }
        self.dma.set_request(Source::Cd, self.cd.dma_request());
    }

    /// Find the next wake, at `now` or later. It is at `now` only if a write put
    /// an event there.
    fn find_wake(&mut self, now: u64) {
        let events = [
            Video::next_end(self.now),
            field::next_field(self.now),
            self.channels.next_event(),
            self.interval.next_event(),
            self.fm.next_event(),
            self.pcm.next_event(),
            self.cd.next_event(),
            self.floppy().and_then(Floppy::next_event),
            self.keyboard.next_event(),
        ];
        let next = events.into_iter().flatten().min();
        self.wake = next.map_or(u64::MAX, |next| next.max(now));
    }

    /// A cycle reached a device with an interrupt line at `now`.
    fn settle(&mut self, now: u64) {
        self.drive_lines(now);
        self.find_wake(now);
    }

    /// Take the bus for a cycle of the processor. Returns the clocks that the
    /// board adds.
    fn length(&mut self, access: Access, now: u64) -> u32 {
        let memory = |address| Place::Memory(self.memory.decode(address), address);
        let (place, word, write) = match access {
            Access::Read { address, word, .. } => (memory(address), word, false),
            Access::Write { address, word, .. } => (memory(address), word, true),
            Access::PortIn { port, word } => (Place::Port(port as u16), word, false),
            Access::PortOut { port, word, .. } => (Place::Port(port as u16), word, true),
            Access::Acknowledge { .. } => (Place::Acknowledge, false, false),
            Access::Hold { .. } => return 0,
        };
        self.bus.cycle_with_clock(
            place,
            word,
            write,
            now,
            self.enhancements.cpu_clock.period(),
        )
    }

    fn read_port(&mut self, port: u16, now: u64, sink: &mut impl Sink) -> u8 {
        self.catch_up(now, sink);
        let device = port::decode_for(self.model(), port);
        self.run_owner(device, now, sink);
        let value = match device {
            Device::PicMaster | Device::PicSlave => return self.interrupts.read(port),
            Device::FreeRunCounter => return timers::free_run(port, now),
            Device::Wait => return timers::WAIT_READ,
            Device::Rtc => return self.rtc.read(port),
            // The console has one resolution, quirk 91.
            Device::Resolution => return 0xfe,
            Device::Video | Device::Sprite | Device::Palette => {
                return self.video.read_port(port, now);
            }
            Device::IcCard => return self.card.read_port(port, None),
            Device::Pad => return self.pads.read(port),
            Device::VideoInterrupt if port == 0x05c8 => return self.memory.take_text_written(),
            Device::VideoInterrupt => return 0xff,
            Device::TextRegisters => {
                return self.read_text_register(port::text_register(port), now, sink);
            }
            Device::TimerLow | Device::TimerHigh | Device::TimerControl => self.channels.read(port),
            Device::IntervalTimer => self.interval.read(port),
            Device::Dma => self.dma.read(port),
            Device::Floppy => self
                .drive
                .as_mut()
                .map_or(0xff, |drive| drive.controller.read(port)),
            Device::Cd => self.cd.read_with_speed(port, self.enhancements.cd_speed),
            Device::Sound => match port {
                0x04d8..=0x04de => self.fm.read(port),
                0x04e9 => sound::cause(&self.fm, &self.pcm),
                0x04ea | 0x04eb | 0x04f0..=0x04f8 => self.pcm.read(port),
                _ => self.mixer.read(port),
            },
            Device::Keyboard => self.keyboard.read(port, now),
            Device::Reset
            | Device::Capability
            | Device::MachineId
            | Device::SerialId
            | Device::Mapping
            | Device::Latch
            | Device::Expansion
            | Device::SettingsRam
            | Device::Open => {
                return self.system.read(port, now, &self.memory).unwrap_or(0xff);
            }
        };
        self.settle(now);
        value
    }

    fn write_port(&mut self, port: u16, value: u8, now: u64, sink: &mut impl Sink) {
        self.catch_up(now, sink);
        let device = port::decode_for(self.model(), port);
        self.run_owner(device, now, sink);
        match device {
            Device::PicMaster | Device::PicSlave | Device::VideoInterrupt => {
                self.interrupts.write(port, value);
            }
            Device::Rtc => self.rtc.write(port, value),
            Device::Video | Device::Sprite | Device::Palette => {
                self.video.write_port(port, value, now, sink);
            }
            Device::IcCard => self.card.write_port(port, value),
            Device::Pad => self.pads.write(port, value, now),
            Device::TextRegisters => {
                self.write_text_register(port::text_register(port), value, now, sink);
            }
            Device::TimerLow | Device::TimerHigh | Device::TimerControl => {
                self.channels.write(port, value);
                self.settle(now);
            }
            Device::IntervalTimer => {
                self.interval.write(port, value, now);
                self.settle(now);
            }
            Device::Dma => {
                self.dma.write(port, value);
                self.settle(now);
            }
            Device::Floppy => {
                if let Some(drive) = &mut self.drive {
                    drive.controller.write(port, value);
                    self.settle(now);
                }
            }
            Device::Cd => {
                self.cd.write(port, value);
                self.settle(now);
            }
            Device::Sound => {
                match port {
                    0x04d8..=0x04de => self.fm.write(port, value),
                    0x04ea | 0x04eb | 0x04f0..=0x04f8 => self.pcm.write(port, value),
                    _ => self.mixer.write(port, value),
                }
                self.settle(now);
            }
            Device::Keyboard => {
                self.keyboard.write(port, value, now);
                self.settle(now);
            }
            // The wait is that of the bus.
            Device::Wait | Device::Resolution | Device::FreeRunCounter => {}
            Device::Reset
            | Device::Capability
            | Device::MachineId
            | Device::SerialId
            | Device::Mapping
            | Device::Latch
            | Device::Expansion
            | Device::SettingsRam
            | Device::Open => {
                self.system.write(port, value, &mut self.memory);
            }
        }
    }

    /// Run the owner of a port to a cycle there. The keyboard controller takes
    /// the time with the cycle.
    fn run_owner(&mut self, device: Device, now: u64, sink: &mut impl Sink) {
        match device {
            Device::Video | Device::Sprite | Device::Palette => self.run_video(now, sink),
            Device::TimerLow
            | Device::TimerHigh
            | Device::TimerControl
            | Device::Cd
            | Device::Sound => self.run_sound(now, sink),
            Device::IntervalTimer => self.interval.advance(now),
            Device::Floppy => self.advance_drive(now),
            Device::Rtc => self.rtc.advance(now),
            _ => {}
        }
    }

    /// Read the FM-R register at an offset from `CFF80h`.
    fn read_text_register(&mut self, offset: u16, now: u64, sink: &mut impl Sink) -> u8 {
        let readback = self.video.output.readback();
        match offset {
            0x14..=0x17 | 0x19 | 0x1c..=0x1e => self.memory.read_font_register(offset, readback),
            0x18 => {
                self.run_sound(now, sink);
                self.channels.read(timers::BUZZER_SWITCH)
            }
            // Quirk 91.
            0x20 => 0,
            _ => self.video.planes.read_register(offset, now, readback),
        }
    }

    /// Write the FM-R register at an offset from `CFF80h`.
    fn write_text_register(&mut self, offset: u16, value: u8, now: u64, sink: &mut impl Sink) {
        match offset {
            0x14..=0x17 | 0x19 | 0x1c..=0x1e => {
                let readback = self.video.output.readback();
                self.memory.write_font_register(offset, value, readback);
            }
            0x18 => {
                self.run_sound(now, sink);
                self.channels.write(timers::BUZZER_SWITCH, value);
            }
            _ => {
                self.run_video(now, sink);
                self.video.write_register(offset, value, now, sink);
            }
        }
    }

    /// The place that a memory cycle reaches, with its device at `now`.
    fn reach(&mut self, address: u32, write: bool, now: u64, sink: &mut impl Sink) -> Location {
        let location = self.memory.decode(address);
        match location.region {
            Region::VramPlanes
            | Region::VramTwoLayers
            | Region::VramOneLayer
            | Region::SpriteRam => {
                self.catch_up(now, sink);
                self.run_video(now, sink);
                self.video.sprites.processor_cycle_with_limit(
                    location.region,
                    write,
                    self.enhancements.sprite_limit_off,
                );
            }
            Region::WaveRam => {
                self.catch_up(now, sink);
                self.run_sound(now, sink);
            }
            Region::TextRegisters => self.catch_up(now, sink),
            _ => {}
        }
        location
    }

    fn read_memory(&mut self, address: u32, word: bool, now: u64, sink: &mut impl Sink) -> u16 {
        let location = self.reach(address, false, now, sink);
        if location.region == Region::TextRegisters {
            let offset = location.offset as u16;
            let low = self.read_text_register(offset, now, sink);
            let high = if word {
                self.read_text_register(offset | 1, now, sink)
            } else {
                0
            };
            return u16::from_le_bytes([low, high]);
        }
        let mut windows = VideoAndCard {
            video: &mut self.video,
            pcm: &mut self.pcm,
            card: &self.card,
        };
        self.memory.read(address, word, &mut windows)
    }

    fn write_memory(
        &mut self,
        address: u32,
        value: u16,
        word: bool,
        now: u64,
        sink: &mut impl Sink,
    ) {
        let location = self.reach(address, true, now, sink);
        if location.region == Region::TextRegisters {
            let offset = location.offset as u16;
            let [low, high] = value.to_le_bytes();
            self.write_text_register(offset, low, now, sink);
            if word {
                self.write_text_register(offset | 1, high, now, sink);
            }
            return;
        }
        let mut windows = VideoAndCard {
            video: &mut self.video,
            pcm: &mut self.pcm,
            card: &self.card,
        };
        self.memory.write(address, value, word, &mut windows);
    }
}

/// Run the CD controller without a disc.
fn run_cd(cd: &mut Cd, now: u64, speed: CdSpeed) {
    let read = cd.advance_with_speed(now, None, speed);
    debug_assert!(read.is_ok(), "a read without a disc");
}

/// The devices that show memory of their own, at the time of the cycle.
struct VideoAndCard<'a> {
    video: &'a mut Video,
    pcm: &'a mut Pcm,
    card: &'a CardSlot,
}

impl Windows for VideoAndCard<'_> {
    fn read(&mut self, location: Location, word: bool) -> u16 {
        let vram = &self.video.vram;
        match location.region {
            Region::VramPlanes => self.video.planes.read(vram, location.offset, word),
            Region::IcCard => self.card.read(location.offset, word, None),
            Region::WaveRam => self.pcm.read_wave(location.offset as u16).into(),
            _ => access::locate(location).map_or(0xffff, |place| access::read(vram, place, word)),
        }
    }

    fn write(&mut self, location: Location, value: u16, word: bool) {
        let vram = &mut self.video.vram;
        match location.region {
            Region::VramPlanes => self.video.planes.write(vram, location.offset, value, word),
            Region::IcCard => self.card.write(location.offset, value, word, None),
            Region::WaveRam => self
                .pcm
                .write_wave(location.offset as u16, value.to_le_bytes()[0]),
            _ => {
                if let Some(place) = access::locate(location) {
                    self.video.mask.write(vram, place, value, word);
                }
            }
        }
    }
}

/// The data sides of the drives.
struct Drives<'a> {
    cd: &'a mut Cd,
    cd_speed: CdSpeed,
    floppy: Option<&'a mut Floppy>,
}

impl Devices for Drives<'_> {
    fn read(&mut self, source: Source, word: bool) -> u16 {
        match source {
            Source::Cd => self.cd.dma_read_with_speed(word, self.cd_speed),
            Source::Floppy => self.floppy.as_deref_mut().map_or(0xffff, Floppy::dma_read),
        }
    }

    fn write(&mut self, source: Source, value: u16, _: bool) {
        match source {
            // It takes no data.
            Source::Cd => {}
            Source::Floppy => {
                if let Some(floppy) = &mut self.floppy {
                    floppy.dma_write(value);
                }
            }
        }
    }
}

/// The board as the processor sees it, with the taker of what it makes.
pub struct Cycles<'a, S> {
    pub board: &'a mut Board,
    pub sink: &'a mut S,
}

impl<S: Sink> step::Board<Access> for Cycles<'_, S> {
    fn grant(&mut self, access: Access, at: u64, target: u64) -> Option<u64> {
        let Self { board, sink } = self;
        board.catch_up(at, *sink);
        if matches!(access, Access::Hold { .. }) {
            return Some(at);
        }
        // While the controller keeps the bus, its next unit is before the
        // target or ends the search.
        let cpu_clock = board.enhancements.cpu_clock.period();
        loop {
            if let Some(granted) = board.bus.free_from_clock(at, cpu_clock) {
                return Some(granted).filter(|granted| *granted < target);
            }
            let unit = board.bus.next_unit().filter(|unit| *unit < target)?;
            board.catch_up(unit, *sink);
        }
    }

    fn call(&mut self, access: Access, at: u64) -> Answer {
        let Self { board, sink } = self;
        let sink = &mut **sink;
        // The bus is taken until the end of the cycle.
        let wait = board.length(access, at);
        let value = match access {
            Access::Read { address, word, .. } => board.read_memory(address, word, at, sink),
            Access::Write {
                address,
                value,
                word,
                ..
            } => {
                board.write_memory(address, value, word, at, sink);
                0
            }
            Access::PortIn { port, word } => {
                let low = board.read_port(port as u16, at, sink);
                let high = if word {
                    board.read_port((port as u16).wrapping_add(1), at, sink)
                } else {
                    0
                };
                u16::from_le_bytes([low, high])
            }
            Access::PortOut { port, value, word } => {
                let [low, high] = value.to_le_bytes();
                board.write_port(port as u16, low, at, sink);
                if word {
                    board.write_port((port as u16).wrapping_add(1), high, at, sink);
                }
                0
            }
            Access::Hold { allowed } => {
                board.bus.set_hold(allowed, at);
                0
            }
            Access::Acknowledge { second } => {
                board.catch_up(at, sink);
                if second {
                    board.interrupts.second_acknowledge().into()
                } else {
                    board.interrupts.first_acknowledge();
                    0
                }
            }
        };
        Answer { value, wait }
    }
}

#[cfg(test)]
pub(crate) mod tests;
