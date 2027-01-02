// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor, the console around it, and who goes next.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::vec;
use core::{array, fmt};

use top_aica::clock::Clock;
use top_bus::av::{AuxSink, FrameSink};
use top_bus::work::{Serial, Workers};
use top_dc::board::Board;
use top_dc::flash_image::{self, Settings};
use top_dc::traffic::Instruction;
use top_dc::{ConsoleProfile, map};
use top_disc::{DiscSet, LidAction, LidError, MediaFault};
use top_maple::{
    Controller, ControllerCondition, VMU_FLASH_LEN, Vmu, VmuButtons, format_default_flash,
};
use top_pvr2::renderer::FrameRenderer;
use top_sh7750::cpg::Reset;
use top_sh7750::{Event, Op, Sh7750};
use top_state::file::PowerOn;
use top_state::{MemBlock, MemClass, MemId};
use top_time::civil::CivilTime;
use top_time::{DcTimebase, Time};

use crate::console::{Console, Memory, PORTS, Painter, SOCKETS};
use crate::events::SoundRun;
use crate::schedule::{self, CORE};
use crate::state::Parameters;

/// Levels of the mode pins MD7 to MD0 (U-5287): bus master, area 0 as a
/// 64-bit multiplexed bus, little endian, clock mode 5.
const MODE_PINS: u32 = 0b1010_0101;
/// The version register of the SH7750 (\[2] appendix J, U-5203).
const VERSION: u32 = 0x0402_0500;

/// Where the memories are in the machine (ADR-0060 §3).
const MAIN: [u8; 4] = [0, 0, 0, 0];
const TEXTURE: [u8; 4] = [2, 0, 0, 0];
const SOUND: [u8; 4] = [3, 0, 0, 0];
const FLASH: [u8; 4] = [6, 0, 0, 0];

/// A memory that holds what its chips have after power on.
fn ram(path: [u8; 4], length: u32, power: PowerOn) -> MemBlock {
    let mut block = MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, length as usize);
    let _ = block.update(0, length as usize, |bytes| {
        for (offset, byte) in (0..).zip(bytes) {
            *byte = power.page_byte(path, 1, 1, offset);
        }
    });
    block
}

/// What a run needs from the one who asks for it.
pub trait Caller {
    /// A part of the processor has ended at this tick.
    fn step(&mut self, _: u64) {}

    /// Bracket one board sound sample for host-side measurement.
    fn sample_start(&self) {}
    /// The stereo sample before resampling.
    fn sample_end(&self, _pcm: [i16; 2]) {}

    /// Who runs the render jobs (crate note 19).
    fn workers(&self) -> &dyn Workers {
        &Serial
    }

    /// Who draws frames in the place of the render jobs (crate note 20).
    fn renderer(&self) -> Option<&dyn FrameRenderer> {
        None
    }
}

/// What `caller` lends for drawing.
fn painter(caller: &impl Caller) -> Painter<'_> {
    Painter {
        workers: caller.workers(),
        renderer: caller.renderer(),
    }
}

/// Draws in place.
impl Caller for () {}

const fn never_stop(_: &Machine) -> bool {
    false
}

/// What a console starts with.
pub struct Setup {
    pub profile: ConsoleProfile,
    /// The boot ROM, 2 MiB. The caller has identified it.
    pub boot: Box<[u8]>,
    /// The flash ROM of an earlier session, 128 KiB. Without one the console
    /// gets a new flash ROM for its profile. The copy of the date in it is
    /// brought up to `date` ([`flash_image::keep_clock`], ADR-0069 S12).
    pub flash: Option<Box<[u8]>>,
    /// The discs of the title. The first one is in the drive.
    pub discs: DiscSet,
    /// The date at which the console's clock starts.
    pub date: CivilTime,
    /// What the memories hold before anything is written.
    pub power: PowerOn,
}

/// Why a machine was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// The boot ROM has this size instead of 2 MiB.
    BootSize(usize),
    /// The flash ROM has this size instead of 128 KiB.
    FlashSize(usize),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, size, wanted) = match self {
            Self::BootSize(size) => ("boot", size, map::BOOT_ROM_LEN),
            Self::FlashSize(size) => ("flash", size, map::FLASH_LEN),
        };
        write!(f, "the {name} ROM has {size} bytes instead of {wanted}")
    }
}

impl core::error::Error for BuildError {}

/// What to mount in a controller expansion socket (`0..2` of port `0..4`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VmuMount<'a> {
    /// Leave the socket empty and clear its durable memory block.
    Empty,
    /// Attach a freshly formatted 128 KiB Visual Memory Unit.
    Formatted,
    /// Attach a Visual Memory Unit carrying an existing 128 KiB flash image.
    Image(&'a [u8]),
    /// A battery keeps the unit's calendar even before its first flash write.
    Saved {
        flash: Option<&'a [u8]>,
        date: CivilTime,
        phase: u64,
    },
}

/// Why a Visual Memory Unit mount was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VmuError {
    /// Port (`0..4`) or expansion socket (`0..2`) is out of range.
    Socket,
    /// Calendar phase outside one second.
    Phase,
    /// Supplied flash image has this byte length instead of 128 KiB.
    FlashSize(usize),
}

impl fmt::Display for VmuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Phase => f.write_str("calendar phase outside one second"),
            Self::Socket => f.write_str("expansion socket is out of range"),
            Self::FlashSize(size) => {
                write!(
                    f,
                    "the VMU flash has {size} bytes instead of {VMU_FLASH_LEN}"
                )
            }
        }
    }
}

impl core::error::Error for VmuError {}

/// Why the machine did not go on. Nothing of the next part has happened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Halt {
    /// Emulated time has reached its end (ADR-0060 §2).
    Horizon,
    /// The processor crate does not have this instruction.
    Unimplemented(Op),
    /// The host could not read a frame of the disc (crate note 17). Another
    /// call tries again.
    Media(MediaFault),
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Horizon => f.write_str("the emulated clock has reached its end"),
            Self::Unimplemented(op) => write!(f, "the instruction {op:?} is not implemented"),
            Self::Media(fault) => write!(
                f,
                "frame {} of {} cannot be read: {}",
                fault.frame, fault.path, fault.reason
            ),
        }
    }
}

impl core::error::Error for Halt {}

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) chip: Sh7750,
    pub(crate) console: Console,
    /// When the next part of the processor starts.
    pub(crate) next: u64,
    /// When the present step started.
    pub(crate) step: u64,
    /// Last published run cut reached by this machine.
    pub(crate) cut: u64,
    /// The tick of the next event. It follows from the rest.
    pub(crate) due: u64,
}

impl Machine {
    /// A console that was just switched on, with the first disc in the drive
    /// and nothing in its ports.
    ///
    /// # Errors
    /// Refuses a ROM of the wrong size.
    pub fn new(setup: Setup) -> Result<Self, BuildError> {
        let mut clock = Clock::default();
        clock.set(setup.date);
        Self::power_on_with_clock(setup, clock)
    }

    /// Assembles a console at power-on with a chosen clock state, bringing the
    /// flash settings clock witness up to that clock (ADR-0069 S12).
    pub(crate) fn power_on_with_clock(setup: Setup, clock: Clock) -> Result<Self, BuildError> {
        let now = clock.seconds();
        let mut flash = setup.flash.unwrap_or_else(|| {
            let mut image = vec![0; flash_image::SIZE].into_boxed_slice();
            if let Ok(image) = <&mut [u8; flash_image::SIZE]>::try_from(&mut image[..]) {
                let settings = Settings {
                    clock_set: now,
                    ..Settings::default()
                };
                flash_image::write_image(setup.profile, settings, image);
            }
            image
        });
        if let Ok(image) = <&mut [u8; flash_image::SIZE]>::try_from(&mut flash[..]) {
            flash_image::keep_clock(now, image);
        }
        let mut machine = Self::assembled(Setup {
            flash: Some(flash),
            ..setup
        })?;
        machine.console.board.clock = clock;
        Ok(machine)
    }

    /// The console with its flash ROM as it is.
    fn assembled(setup: Setup) -> Result<Self, BuildError> {
        let Setup {
            profile,
            boot,
            flash,
            discs,
            date,
            power,
        } = setup;
        if boot.len() != map::BOOT_ROM_LEN as usize {
            return Err(BuildError::BootSize(boot.len()));
        }
        let flash = flash.unwrap_or_default();
        if flash.len() != map::FLASH_LEN as usize {
            return Err(BuildError::FlashSize(flash.len()));
        }
        let id = MemId {
            path: FLASH,
            key: 1,
        };
        let mut array = MemBlock::new(id, MemClass::Durable, flash.len());
        let _ = array.write(0, &flash);
        let params = Parameters::new(profile, &boot, &discs, power);
        let vmu_flash = array::from_fn(|port| {
            array::from_fn(|socket| {
                let id = MemId {
                    path: [
                        5,
                        u8::try_from(port + 1).unwrap_or(1),
                        u8::try_from(socket + 1).unwrap_or(1),
                        0,
                    ],
                    key: 1,
                };
                MemBlock::new(id, MemClass::Durable, VMU_FLASH_LEN)
            })
        });
        let memory = Memory {
            boot,
            flash: array,
            main: ram(MAIN, map::MAIN_RAM_LEN, power),
            texture: ram(TEXTURE, map::TEXTURE_RAM_LEN, power),
            sound: ram(SOUND, map::SOUND_RAM_LEN, power),
            vmu_flash,
        };
        let mut machine = Self {
            params,
            chip: Sh7750::power_on(MODE_PINS, VERSION),
            console: Console::new(profile, memory, discs),
            next: 0,
            step: 0,
            cut: 0,
            due: 0,
        };
        machine.console.board.clock.set(date);
        machine.refresh(Painter::SERIAL);
        Ok(machine)
    }

    #[must_use]
    pub const fn processor(&self) -> &Sh7750 {
        &self.chip
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.console.board
    }

    #[must_use]
    pub fn main_memory(&self) -> &[u8] {
        self.console.memory.main.bytes()
    }

    #[must_use]
    pub fn texture_memory(&self) -> &[u8] {
        self.console.memory.texture.bytes()
    }

    #[must_use]
    pub fn sound_memory(&self) -> &[u8] {
        self.console.memory.sound.bytes()
    }

    /// The flash ROM, which the host keeps for the next session.
    #[must_use]
    pub fn flash(&self) -> &[u8] {
        self.console.memory.flash.bytes()
    }

    /// Image at the cut, including completed programming and erases even
    /// when the CPU has not polled the chip. Leave pending operations and
    /// backing memory untouched so saving cannot change the continuation.
    #[must_use]
    pub fn saved_flash(&self) -> Cow<'_, [u8]> {
        let now = schedule::nanoseconds(self.cut);
        let mut chip = self.board().flash;
        let mut image = Cow::Borrowed(self.flash());
        if chip.deadline().is_some_and(|end| end <= now) {
            chip.settle(now, image.to_mut());
        }
        image
    }

    /// When the processor goes on.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::dc(self.next)
    }

    /// What the controller in a port, 0 to 3, reports to the program.
    #[must_use]
    pub fn controller(&self, port: usize) -> Option<ControllerCondition> {
        let controller = self.console.ports.get(port)?.as_ref()?;
        Some(controller.condition())
    }

    /// The same console after its switch was off for a moment. What is plugged
    /// in, the flash ROM and the date stay, and the flash clock witness is
    /// brought up to the kept clock (ADR-0069 S12).
    pub(crate) fn switched_on(&self) -> Result<Self, BuildError> {
        let mut machine = Self::power_on_with_clock(
            Setup {
                profile: self.console.profile,
                boot: self.console.memory.boot.clone(),
                flash: Some(self.saved_flash().into_owned().into_boxed_slice()),
                discs: self.console.discs.clone(),
                date: CivilTime::Y2000,
                power: self.params.power(),
            },
            self.console.board.clock,
        )?;
        machine.console.take_disc(&self.console.disc);
        machine.refresh(Painter::SERIAL);
        for port in 0..PORTS {
            machine.set_controller(port, self.controller(port));
            for socket in 0..SOCKETS {
                if let Some(vmu) = self.vmu(port, socket) {
                    let flash = self.console.memory.vmu_flash[port][socket].bytes();
                    let _ = machine.console.memory.vmu_flash[port][socket].write(0, flash);
                    machine.console.vmus[port][socket] = Some(vmu.power_cycled());
                    machine.console.vmu_units[port][socket] = self.console.vmu_units[port][socket];
                }
            }
        }
        Ok(machine)
    }

    /// Plugs a controller with this input into a port, 0 to 3, or changes the
    /// input of the one that is there. `None` unplugs it.
    ///
    /// # Panics
    /// Panics for another port.
    pub fn set_controller(&mut self, port: usize, input: Option<ControllerCondition>) {
        let slot = &mut self.console.ports[port];
        match input {
            Some(input) => slot
                .get_or_insert_with(Controller::default)
                .set_input(input),
            None => *slot = None,
        }
    }

    /// The Visual Memory Unit docked in `port` (`0..4`), `socket` (`0..2`).
    #[must_use]
    pub fn vmu(&self, port: usize, socket: usize) -> Option<&Vmu> {
        self.console.vmus.get(port)?.get(socket)?.as_ref()
    }

    /// The 128 KiB flash contents of the docked VMU at `(port, socket)`, if one
    /// is attached.
    #[must_use]
    pub fn vmu_flash(&self, port: usize, socket: usize) -> Option<&[u8]> {
        self.vmu(port, socket)?;
        Some(self.console.memory.vmu_flash[port][socket].bytes())
    }

    /// The ADR-0070 T2 unit tag of the docked VMU at `(port, socket)`, if one
    /// is attached (`[0; 32]` for an unnamed test unit).
    #[must_use]
    pub fn vmu_unit(&self, port: usize, socket: usize) -> Option<[u8; 32]> {
        self.vmu(port, socket)?;
        Some(self.console.vmu_units[port][socket])
    }

    /// Attaches, replaces or detaches an unnamed Visual Memory Unit in `port`
    /// (`0..4`), `socket` (`0..2`) at the current cut (`ADR-0078`).
    ///
    /// # Errors
    /// Refuses an out-of-range socket or a flash image whose length is not
    /// [`VMU_FLASH_LEN`].
    pub fn set_vmu(
        &mut self,
        port: usize,
        socket: usize,
        mount: VmuMount<'_>,
    ) -> Result<(), VmuError> {
        self.set_vmu_at(port, socket, self.cut, [0; 32], mount)
    }

    /// Attaches or replaces a Visual Memory Unit carrying ADR-0070 T2 unit tag
    /// `unit` in `port` (`0..4`), `socket` (`0..2`) at the current cut.
    /// [`VmuMount::Empty`] detaches the socket and clears its tag.
    ///
    /// # Errors
    /// Refuses an out-of-range socket or a flash image whose length is not
    /// [`VMU_FLASH_LEN`].
    pub fn insert_vmu(
        &mut self,
        port: usize,
        socket: usize,
        unit: [u8; 32],
        mount: VmuMount<'_>,
    ) -> Result<(), VmuError> {
        self.set_vmu_at(port, socket, self.cut, unit, mount)
    }

    pub(crate) fn set_vmu_at(
        &mut self,
        port: usize,
        socket: usize,
        at: u64,
        unit: [u8; 32],
        mount: VmuMount<'_>,
    ) -> Result<(), VmuError> {
        if port >= PORTS || socket >= SOCKETS {
            return Err(VmuError::Socket);
        }
        let path = Console::vmu_path(port, socket);
        let mut clock = self.console.board.clock;
        clock.run(schedule::crystal_cycles(at).saturating_sub(self.console.schedule.crystal));
        let date = clock.date().unwrap_or(CivilTime::Y2000);
        let (image, vmu) = match mount {
            VmuMount::Empty => {
                self.console.vmus[port][socket] = None;
                self.console.vmu_units[port][socket] = [0; 32];
                let _ = self.console.memory.vmu_flash[port][socket].fill(0, VMU_FLASH_LEN, 0);
                self.console.aux_audio.discard_path(path);
                return Ok(());
            }
            VmuMount::Formatted => (None, Vmu::power_on(at, date)),
            VmuMount::Image(bytes) => (Some(bytes), Vmu::power_on(at, date)),
            VmuMount::Saved { flash, date, phase } => (
                flash,
                Vmu::from_battery(at, date, phase).ok_or(VmuError::Phase)?,
            ),
        };
        let flash = &mut self.console.memory.vmu_flash[port][socket];
        if let Some(bytes) = image {
            if bytes.len() != VMU_FLASH_LEN {
                return Err(VmuError::FlashSize(bytes.len()));
            }
            let _ = flash.write(0, bytes);
        } else {
            let _ = format_default_flash(flash);
        }
        self.console.vmus[port][socket] = Some(vmu);
        self.console.vmu_units[port][socket] = unit;
        self.console.aux_audio.discard_path(path);
        Ok(())
    }

    /// Sets the docked buttons of the Visual Memory Unit at `(port, socket)`.
    /// Returns `false` if no VMU is attached there.
    pub fn set_vmu_buttons(&mut self, port: usize, socket: usize, buttons: VmuButtons) -> bool {
        let Some(vmu) = self
            .console
            .vmus
            .get_mut(port)
            .and_then(|sockets| sockets.get_mut(socket))
            .and_then(Option::as_mut)
        else {
            return false;
        };
        vmu.set_buttons(buttons);
        true
    }

    /// Discs in the set of this launch.
    #[must_use]
    pub fn disc_count(&self) -> usize {
        self.console.discs.discs().len()
    }

    /// Whether the lid of the drive is open, and which disc of the set is
    /// inside.
    #[must_use]
    pub const fn lid(&self) -> (bool, Option<u8>) {
        (self.console.disc.is_open(), self.console.disc.inside())
    }

    /// Does one thing to the lid or the disc under it (crate note 16).
    ///
    /// # Errors
    /// Refuses to move a disc under a closed lid and a disc that the set does
    /// not have. The machine stays as it is.
    pub fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        self.console.move_lid(action)?;
        // A machine that was loaded at this cut has the same.
        self.console.now = self.next;
        self.refresh(Painter::SERIAL);
        Ok(())
    }

    /// The last cut before the event that comes next.
    pub(crate) const fn before_event(&self) -> Time {
        Time::dc(self.due / CORE * CORE)
    }

    /// The first cut that is not before `target`: a core clock.
    #[must_use]
    pub const fn normalize(target: u64) -> u64 {
        target.next_multiple_of(CORE)
    }

    /// Runs every part and every event before `target`, which
    /// [`Machine::normalize`] rounds up. A target in the past does nothing.
    ///
    /// # Errors
    /// Returns [`Halt`] when the machine cannot go on.
    pub fn run_until(&mut self, target: Time) -> Result<(), Halt> {
        self.run(target, &mut (), &mut ())
    }

    /// The same with picture and sound for `sink`, on behalf of `caller`.
    ///
    /// # Errors
    /// Returns [`Halt`] when the machine cannot go on. The sink then has what
    /// came before.
    pub fn run(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
    ) -> Result<(), Halt> {
        self.run_inner(target, sink, &mut (), false, caller, &mut never_stop)
            .map(|_| ())
    }

    /// Runs to `target` or stops early at the first SH-4 instruction boundary
    /// where `stop` returns `true`, returning the reached cut.
    pub(crate) fn run_with_stop(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
        stop: &mut impl FnMut(&Self) -> bool,
    ) -> Result<Time, Halt> {
        self.run_inner(target, sink, &mut (), false, caller, stop)
    }

    /// Runs to `target` with main picture/sound for `sink` and docked
    /// auxiliary-part screens/audio for `aux` (`ADR-0078`). The eight durable
    /// 128 KiB VMU flash blocks are fixed at power-on (`ADR-0070` T6, zero cost
    /// when unstamped); when no VMU is attached `aux` is never called and no
    /// auxiliary PCM buffers are allocated or stepped. On `Err`, tentative
    /// auxiliary output is discarded rather than published into `aux`.
    ///
    /// # Errors
    /// Returns [`Halt`] when the machine cannot go on.
    pub fn run_with_aux(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        aux: &mut impl AuxSink,
        caller: &mut impl Caller,
    ) -> Result<(), Halt> {
        self.run_inner(target, sink, aux, true, caller, &mut never_stop)
            .map(|_| ())
    }

    pub(crate) const fn set_retain_aux(&mut self, retain: bool) {
        self.console.retain_aux = retain;
    }

    pub(crate) fn clear_aux_audio(&mut self) {
        self.console.aux_audio.clear();
    }

    pub(crate) fn deliver_retained_aux(&mut self, aux: &mut impl AuxSink) {
        if self.console.has_vmu() {
            self.console.deliver_aux(aux);
        }
        self.console.aux_audio.clear();
    }

    fn run_inner(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        aux: &mut impl AuxSink,
        collect_aux: bool,
        caller: &mut impl Caller,
        stop: &mut impl FnMut(&Self) -> bool,
    ) -> Result<Time, Halt> {
        if !DcTimebase.is_live(target) {
            return Err(Halt::Horizon);
        }
        let mut target = Self::normalize(target.edge);
        self.console.pending.wanted = sink.wants_pixels();
        self.console.aux_audio.clear();
        let keep_aux = collect_aux || self.console.retain_aux;
        self.console.aux_collect = keep_aux && self.console.has_vmu();
        let mut result = Ok(());
        while self.next < target && result.is_ok() {
            if !self.chip.cpu.mid_step() {
                // `stop` can look at the board.
                self.console.settle_owed();
                if stop(self) {
                    target = self.next;
                    break;
                }
            }
            result = self.part(target, caller);
            if result.is_ok() {
                caller.step(self.next);
            }
            if !self.console.pending.is_empty() {
                self.console.deliver(sink, caller.renderer());
            }
        }
        if result.is_ok()
            && let Some(last) = target.checked_sub(1)
        {
            result = self.events_to(last, caller);
        }
        let end = match result {
            Ok(()) => target,
            Err(Halt::Media(_)) => self.before_event().edge,
            Err(_) => self.next,
        };
        self.console.settle_owed();
        self.console.sound_to(end);
        self.console.deliver(sink, caller.renderer());
        if self.console.has_vmu() {
            self.console.advance_vmus(end);
            if result.is_ok() && collect_aux {
                self.console.deliver_aux(aux);
            }
        }
        self.cut = self.cut.max(end);
        self.console.aux_collect = false;
        if result.is_err() || !self.console.retain_aux {
            self.console.aux_audio.clear();
        }
        self.console.pending.wanted = false;
        result.map(|()| Time::dc(target))
    }

    /// Runs the next part of a step, after the events up to its start. A core
    /// that sleeps does so until the next event or `target`.
    fn part(&mut self, target: u64, caller: &impl Caller) -> Result<(), Halt> {
        let start = self.next;
        if start >= DcTimebase::HORIZON {
            return Err(Halt::Horizon);
        }
        // Keep the event loop's stack frame off the path of a processor
        // access between events. Match the `due <= tick` loop in `events_to`
        // so an event tied with the access still goes first.
        if self.due <= start {
            self.events_to(start, caller)?;
        }
        if !self.chip.cpu.mid_step() {
            self.step = start;
            if self.chip.interrupt().is_some() {
                self.next = start + self.clocks();
                return Ok(());
            }
            if self.chip.cpu.asleep() {
                self.next = Self::normalize(self.due).min(target);
                return Ok(());
            }
        }
        self.console.now = start;
        let (event, issued) = self.chip.part_with_fetch(&mut self.console);
        match event {
            None => self.next = start + CORE,
            Some(Event::Unimplemented(op)) => return Err(Halt::Unimplemented(op)),
            Some(_) => self.next = start.max(self.step + self.clocks()),
        }
        if let Some((pc, word)) = issued {
            self.console.board.traffic.sh4.record(|| Instruction {
                tick: start,
                pc,
                opcode: u32::from(word),
            });
        }
        if self.console.touched {
            self.refresh(painter(caller));
        }
        Ok(())
    }

    /// Ticks of the step that ended last.
    pub(crate) fn clocks(&self) -> u64 {
        u64::from(self.chip.cpu.clocks()) * CORE
    }

    fn events_to(&mut self, tick: u64, caller: &impl Caller) -> Result<(), Halt> {
        while self.due <= tick {
            let watchdog = self.console.events_with_dma(
                &mut self.chip,
                self.due,
                caller,
                SoundRun::Model,
                &mut |_, _, _| {},
            );
            let watchdog = watchdog.map_err(Halt::Media)?;
            if let Some(kind) = watchdog {
                self.chip.reset(kind);
            }
            self.refresh(painter(caller));
        }
        Ok(())
    }

    /// Drives events up to `tick` for a Play runner, forwarding every DMA
    /// memory write to `on_dma_write` and signalling `on_reset` on watchdog or
    /// `SB_SFRES` resets.
    pub(crate) fn events_to_for_caller(
        &mut self,
        tick: u64,
        caller: &impl Caller,
        mut sound: SoundRun<'_>,
        on_dma_write: &mut impl FnMut(u32, u32, bool),
        on_reset: &mut impl FnMut(),
    ) -> Result<(), Halt> {
        let painter = painter(caller);
        while self.due <= tick {
            let watchdog = self
                .console
                .events_with_dma(
                    &mut self.chip,
                    self.due,
                    caller,
                    sound.again(),
                    on_dma_write,
                )
                .map_err(Halt::Media)?;
            if let Some(kind) = watchdog {
                self.chip.reset(kind);
                on_reset();
            }
            if self.refresh_reporting_reset(painter) {
                on_reset();
            }
        }
        Ok(())
    }

    /// Runs [`Self::refresh_reporting_reset`] with what
    /// `caller` lends for drawing, so Play code does not name it.
    pub(crate) fn refresh_for_caller(&mut self, caller: &impl Caller) -> bool {
        self.refresh_reporting_reset(painter(caller))
    }

    /// Does what the last part or event asked for and finds the next event.
    fn refresh(&mut self, painter: Painter<'_>) {
        let _ = self.refresh_reporting_reset(painter);
    }

    /// Like [`Self::refresh`], returning `true` when `SB_SFRES` triggered a
    /// console reset so transient Play caches can flush.
    pub(crate) fn refresh_reporting_reset(&mut self, painter: Painter<'_>) -> bool {
        let console = &mut self.console;
        console.settle_owed();
        console.touched = false;
        let requests = console.board.take_requests();
        if requests.render {
            console.start_render(painter);
        }
        let mut did_reset = false;
        if requests.reset {
            did_reset = true;
            let pixel = console.pixel();
            console.picture_restarts();
            console.disc.silence();
            console.board.reset(console.disc.drive(&console.discs));
            console.keep_pace(pixel);
            console.schedule.reset();
            console.wait = None;
            console.motion = None;
            self.chip.reset(Reset::PowerOn);
        }
        console.arm(&mut self.chip);
        self.due = console.due(&self.chip);
        did_reset
    }
}

#[cfg(test)]
fn machine_with(words: &[u16]) -> Machine {
    let mut boot = vec![0; map::BOOT_ROM_LEN as usize];
    for (place, word) in boot.chunks_exact_mut(2).zip(words) {
        place.copy_from_slice(&word.to_le_bytes());
    }
    Machine::new(Setup {
        profile: ConsoleProfile::default(),
        boot: boot.into(),
        flash: None,
        discs: DiscSet::default(),
        date: CivilTime::new(0).unwrap(),
        power: PowerOn::default(),
    })
    .unwrap()
}

/// Crate note 2.
#[test]
fn a_poll_touches_nothing_before_the_next_event() {
    use top_sh7750::chip::External;

    // `SB_ISTNRM` and `SPG_STATUS`.
    for address in [0x005F_6900, 0x005F_810C] {
        let mut machine = machine_with(&[9]);
        let console = &mut machine.console;
        let event = u64::from(console.board.spg.clocks_to_event(&console.board.core));
        let event = console.schedule.raster + event * console.pixel();

        // Before the event the read owes the board its time and nothing else.
        console.now = event - 1;
        console.read32(address);
        assert!(!console.touched, "0x{address:08X}");
        assert_eq!(console.owed_settle, Some(event - 1));
        assert_eq!(console.schedule.render, 0);
        console.settle_owed();
        assert_eq!(console.owed_settle, None);
        assert_eq!(console.schedule.render, (event - 1) / schedule::BUS);

        // At the event it is an access like any other.
        console.now = event;
        console.read32(address);
        assert!(console.touched, "0x{address:08X}");
        assert_eq!(console.owed_settle, None);

        // So is a write, the read of another register, and each read while
        // the machine keeps a journal.
        console.touched = false;
        console.write32(address, 0);
        assert!(core::mem::take(&mut console.touched));
        // `SB_ISTERR` and `SPG_HBLANK`.
        for other in [0x005F_6908, 0x005F_80D4] {
            console.read32(other);
            assert!(core::mem::take(&mut console.touched), "0x{other:08X}");
        }
        console.board.traffic.gdrom.reset(1);
        console.read32(address);
        assert!(console.touched, "0x{address:08X}");
    }
}

#[test]
fn a_part_runs_the_event_at_its_start() {
    // Three NOPs. Place a sample at the start of the third fetch.
    let mut machine = machine_with(&[9, 9, 9]);
    let tie = 2 * CORE;
    machine.console.schedule.sample = tie;
    machine.refresh(Painter::SERIAL);
    machine.run_until(Time::dc(tie)).unwrap();
    assert_eq!((machine.next, machine.due), (tie, tie));

    // Call the part directly so the final drain of a run cannot hide a late event.
    machine.part(tie + CORE, &()).unwrap();
    assert_eq!(machine.console.schedule.sample, tie + schedule::SAMPLE);
    assert!(machine.due > tie);
}
