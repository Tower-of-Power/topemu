// SPDX-License-Identifier: MPL-2.0
//! The devices of the board, their time, and the cycles of the processor.
//!
//! # Rules
//!
//! 1. **Own time.** A device runs when something can see or change it: a cycle
//!    that reaches it runs it to the tick of the cycle first. A cycle on main
//!    memory runs nothing.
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

use top_marty::card::CardSlot;
use top_marty::cd::Cd;
use top_marty::dma::{Dma, Source};
use top_marty::floppy::Floppy;
use top_marty::fm::Fm;
use top_marty::interrupt::{Interrupts, Line};
use top_marty::keyboard::KeyboardPort;
use top_marty::map::{Location, Region, decode};
use top_marty::memory::{Memory, Roms, Windows};
use top_marty::mixer::Mixer;
use top_marty::pad::{PadPorts, Unit};
use top_marty::pcm::Pcm;
use top_marty::port::{self, Device};
use top_marty::rtc::{Rtc, Time};
use top_marty::system::{ResetCause, SERIAL_ROM_SIZE, System};
use top_marty::timers::{self, ChannelTimers, IntervalTimer};
use top_marty::video::output::Colour;
use top_marty::video::{access, field};
use top_marty::{clock, sound};

use crate::processor::Access;
use crate::step::{self, Answer};
use crate::video::Video;

/// Takes the picture and the sound of a run.
pub trait Sink {
    /// Part of a line of the picture: the line, the clock in the line at which
    /// it starts, and a colour for each clock. The strips of a field do not
    /// overlap. A place that no strip of a field gives is black.
    fn strip(&mut self, line: u32, clock: u32, colours: &[Colour]);

    /// The picture of a field is complete. The next one starts at this tick.
    fn field(&mut self, time: u64);

    /// A pair of samples, left and right, with the tick of its end.
    fn sound(&mut self, time: u64, pair: [i16; 2]);
}

/// What the console gets when it is switched on.
pub struct Launch {
    /// The firmware.
    pub roms: Roms,
    /// The serial identification ROM.
    /// [`blank_serial_rom`](top_marty::system::blank_serial_rom) replaces a
    /// missing one.
    pub serial_rom: [u8; SERIAL_ROM_SIZE],
    /// Date and time of the clock chip.
    pub time: Time,
    /// The units in the pad ports.
    pub units: [Unit; 2],
}

/// The board. The drives and the card slot are empty, and no keyboard is
/// plugged in.
pub struct Board {
    /// Tick of the last [`Self::run`].
    now: u64,
    /// No interrupt line changes by itself before this tick. It follows from the
    /// devices, and is not state.
    wake: u64,
    memory: Memory,
    system: System,
    interrupts: Interrupts,
    channels: ChannelTimers,
    interval: IntervalTimer,
    dma: Dma,
    video: Video,
    mixer: Mixer,
    fm: Fm,
    pcm: Pcm,
    cd: Cd,
    floppy: Floppy,
    pads: PadPorts,
    keyboard: KeyboardPort,
    card: CardSlot,
    rtc: Rtc,
}

impl Board {
    /// The board at power-on, tick 0.
    #[must_use]
    pub fn new(launch: Launch) -> Self {
        let mut rtc = Rtc::new();
        rtc.set_time(launch.time);
        let mut board = Self {
            now: 0,
            wake: 0,
            memory: Memory::new(launch.roms),
            system: System::new(launch.serial_rom),
            interrupts: Interrupts::new(),
            channels: ChannelTimers::new(),
            interval: IntervalTimer::POWER_ON,
            dma: Dma::POWER_ON,
            video: Video::new(),
            mixer: Mixer::new(),
            fm: Fm::new(),
            pcm: Pcm::new(),
            cd: Cd::new(),
            floppy: Floppy::POWER_ON,
            pads: PadPorts::new(launch.units),
            keyboard: KeyboardPort::POWER_ON,
            card: CardSlot::POWER_ON,
            rtc,
        };
        board.drive_lines();
        board.find_wake(0);
        board
    }

    /// The memories and their map.
    #[must_use]
    pub const fn memory(&self) -> &Memory {
        &self.memory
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
    pub const fn wake(&self) -> u64 {
        self.wake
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

    /// Pass every wake until `now`.
    fn catch_up(&mut self, now: u64, sink: &mut impl Sink) {
        while self.wake <= now {
            let wake = self.wake;
            self.run(wake, sink);
            self.find_wake(wake);
        }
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
        self.floppy.advance(now, None);
        self.keyboard.advance(now);
        self.now = now;
        self.drive_lines();
    }

    fn run_video(&mut self, now: u64, sink: &mut impl Sink) {
        self.video.run(now, self.memory.sprite_ram(), sink);
    }

    /// Run the timer channels, the sound chips and the CD controller, which the
    /// mixer hears.
    fn run_sound(&mut self, now: u64, sink: &mut impl Sink) {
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
                    run_cd(cd, event);
                }
                cd.sound(until, |time, level| sources.cd(time, level));
                run_cd(cd, until);
            },
            |time, pair| sink.sound(time, pair),
        );
        // A write can put an event at its own tick.
        run_cd(cd, now);
    }

    /// Drive the interrupt lines and the DMA requests with the levels of the
    /// devices.
    fn drive_lines(&mut self) {
        let interrupts = &mut self.interrupts;
        interrupts.set_timers(&self.channels, &self.interval);
        interrupts.set_line(Line::Keyboard, self.keyboard.interrupt());
        interrupts.set_line(Line::Floppy, self.floppy.interrupt());
        interrupts.set_line(Line::Cd, self.cd.interrupt());
        interrupts.set_line(Line::Sound, sound::interrupt(&self.fm, &self.pcm));
        self.dma
            .set_request(Source::Floppy, self.floppy.dma_request());
        self.dma.set_request(Source::Cd, self.cd.dma_request());
    }

    /// Find the next wake, at `now` or later. It is at `now` only if a write put
    /// an event there.
    fn find_wake(&mut self, now: u64) {
        let events = [
            field::next_field(self.now),
            self.channels.next_event(),
            self.interval.next_event(),
            self.fm.next_event(),
            self.pcm.next_event(),
            self.cd.next_event(),
            self.floppy.next_event(),
            self.keyboard.next_event(),
        ];
        let next = events.into_iter().flatten().min();
        self.wake = next.map_or(u64::MAX, |next| next.max(now));
    }

    /// A cycle reached a device with an interrupt line at `now`.
    fn settle(&mut self, now: u64) {
        self.drive_lines();
        self.find_wake(now);
    }

    fn read_port(&mut self, port: u16, now: u64, sink: &mut impl Sink) -> u8 {
        self.catch_up(now, sink);
        let device = port::decode(port);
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
            Device::Floppy => self.floppy.read(port),
            Device::Cd => self.cd.read(port),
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

    /// Returns the clocks that the board adds.
    fn write_port(&mut self, port: u16, value: u8, now: u64, sink: &mut impl Sink) -> u32 {
        self.catch_up(now, sink);
        let device = port::decode(port);
        self.run_owner(device, now, sink);
        match device {
            Device::Wait => return (timers::WAIT_HOLD / clock::CPU) as u32,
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
                self.floppy.write(port, value);
                self.settle(now);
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
            Device::Resolution | Device::FreeRunCounter => {}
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
        0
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
            Device::Floppy => self.floppy.advance(now, None),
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
    fn reach(&mut self, address: u32, now: u64, sink: &mut impl Sink) -> Location {
        let location = decode(address, self.memory.latches.switches);
        match location.region {
            Region::VramPlanes
            | Region::VramTwoLayers
            | Region::VramOneLayer
            | Region::SpriteRam => {
                self.catch_up(now, sink);
                self.run_video(now, sink);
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
        let location = self.reach(address, now, sink);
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
        let location = self.reach(address, now, sink);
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
fn run_cd(cd: &mut Cd, now: u64) {
    let read = cd.advance(now, None);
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

/// The board as the processor sees it, with the taker of what it makes.
pub struct Cycles<'a, S> {
    pub board: &'a mut Board,
    pub sink: &'a mut S,
}

impl<S: Sink> step::Board<Access> for Cycles<'_, S> {
    fn call(&mut self, access: Access, at: u64) -> Answer {
        let Self { board, sink } = self;
        let sink = &mut **sink;
        let (value, wait) = match access {
            Access::Read { address, word, .. } => (board.read_memory(address, word, at, sink), 0),
            Access::Write {
                address,
                value,
                word,
                ..
            } => {
                board.write_memory(address, value, word, at, sink);
                (0, 0)
            }
            Access::PortIn { port, word } => {
                let low = board.read_port(port as u16, at, sink);
                let high = if word {
                    board.read_port((port as u16).wrapping_add(1), at, sink)
                } else {
                    0
                };
                (u16::from_le_bytes([low, high]), 0)
            }
            Access::PortOut { port, value, word } => {
                let [low, high] = value.to_le_bytes();
                let mut wait = board.write_port(port as u16, low, at, sink);
                if word {
                    wait += board.write_port((port as u16).wrapping_add(1), high, at, sink);
                }
                (0, wait)
            }
            // The other bus owners come with their own ticket.
            Access::Hold { .. } => (0, 0),
            Access::Acknowledge { second } => {
                board.catch_up(at, sink);
                let vector = if second {
                    board.interrupts.second_acknowledge()
                } else {
                    board.interrupts.first_acknowledge();
                    0
                };
                (vector.into(), 0)
            }
        };
        Answer { value, wait }
    }
}

#[cfg(test)]
pub(crate) mod tests;
