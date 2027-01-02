// SPDX-License-Identifier: MPL-2.0
//! The board with its memories, as the processor's bus reaches it.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::array;

use top_bus::DevicePath;
use top_bus::av::{AuxAudioBuffer, AuxPart, AuxSink};
use top_bus::work::{Job, Serial, Workers};
use top_dc::board::{Board, Memories};
use top_dc::{ConsoleProfile, graphics, map};
use top_disc::DiscSet;
use top_gdrom::{Motion, Wait};
use top_holly::bus_dma::Channel;
use top_holly::core_regs::{FB_R_CTRL, FbRCtrl};
use top_holly::poll;
use top_holly::render::Duration;
use top_maple::{Controller, Vmu};
use top_pvr2::renderer::FrameRenderer;
use top_pvr2::scene::Snapshot;
use top_pvr2::series::{Canvas, Series};
use top_sh7750::chip::{BURST, External, Owed};
use top_state::MemBlock;
use top_time::DcTimebase;

use crate::disc::Disc;
use crate::output::{Beam, Pending, Sound};
use crate::schedule::{self, Schedule};

/// Channel of the processor's DMA controller that feeds the tile accelerator.
pub const TA_CHANNEL: usize = 2;
/// Controller ports on the console.
pub const PORTS: usize = 4;
/// Expansion sockets hosted by each controller.
pub const SOCKETS: usize = 2;
/// Tiles that one render job draws, and the most jobs in a batch. The result
/// does not depend on either (crate note 19).
const JOB_TILES: usize = 4;
const JOBS: usize = 16;

/// What a run lends for drawing. The result does not depend on it (crate note
/// 19), and the machine keeps neither.
#[derive(Clone, Copy)]
pub struct Painter<'a> {
    pub workers: &'a dyn Workers,
    /// Gets each frame first.
    pub renderer: Option<&'a dyn FrameRenderer>,
}

impl Painter<'_> {
    /// Draws in place, in software.
    pub const SERIAL: Self = Painter {
        workers: &Serial,
        renderer: None,
    };
}

pub struct Memory {
    pub boot: Box<[u8]>,
    pub flash: MemBlock,
    pub main: MemBlock,
    pub texture: MemBlock,
    pub sound: MemBlock,
    pub vmu_flash: [[MemBlock; SOCKETS]; PORTS],
}

impl Memory {
    pub fn lend(&mut self) -> Memories<'_> {
        Memories {
            boot: &self.boot,
            flash: &mut self.flash,
            main: &mut self.main,
            texture: &mut self.texture,
            sound: &mut self.sound,
        }
    }
}

/// Everything but the processor.
pub struct Console {
    pub board: Board,
    pub memory: Memory,
    pub profile: ConsoleProfile,
    pub ports: [Option<Controller>; PORTS],
    pub vmus: [[Option<Vmu>; SOCKETS]; PORTS],
    /// ADR-0070 T2 unit tags of docked VMUs (zeros when empty or unnamed).
    pub vmu_units: [[[u8; 32]; SOCKETS]; PORTS],
    pub schedule: Schedule,
    /// The electronics wait of the drive that the schedule waits for.
    pub wait: Option<Wait>,
    /// The motion of the drive that the schedule waits for.
    pub motion: Option<Motion>,
    pub discs: DiscSet,
    pub disc: Disc,
    /// The tick of the running part.
    pub now: u64,
    /// The running part has used a device or an on-chip register, so the
    /// schedule and the lines have to be looked at again.
    pub touched: bool,
    /// The tick of the last free poll (crate note 2), when the board has not
    /// been brought to it or past it since. Empty at every cut.
    pub owed_settle: Option<u64>,
    pub beam: Beam,
    pub sound: Sound,
    /// Picture and sound that the host has not taken yet.
    pub pending: Pending,
    /// Auxiliary speaker PCM produced during the current run interval.
    pub aux_audio: AuxAudioBuffer,
    /// Whether the current run collects auxiliary PCM for delivery to an `AuxSink`.
    pub aux_collect: bool,
    /// Keeps collected auxiliary PCM across `retain_fault_prefix` replay so the
    /// retained prefix can be published once after the final cut is committed.
    pub retain_aux: bool,
    /// Work space of the renderer: its input and its tiles.
    frozen: Vec<u8>,
    canvases: Vec<Canvas>,
}

impl Console {
    pub fn new(profile: ConsoleProfile, memory: Memory, discs: DiscSet) -> Self {
        let disc = Disc::new(&discs);
        Self {
            board: Board::power_on(disc.drive(&discs)),
            memory,
            profile,
            ports: [None; PORTS],
            vmus: array::from_fn(|_| array::from_fn(|_| None)),
            vmu_units: [[[0; 32]; SOCKETS]; PORTS],
            schedule: Schedule::power_on(),
            wait: None,
            motion: None,
            discs,
            disc,
            now: 0,
            touched: false,
            owed_settle: None,
            beam: Beam::default(),
            sound: Sound::SILENT,
            pending: Pending::default(),
            aux_audio: AuxAudioBuffer::new(),
            aux_collect: false,
            retain_aux: false,
            frozen: vec![0; map::TEXTURE_RAM_LEN as usize],
            canvases: vec![Canvas::default(); JOBS * JOB_TILES],
        }
    }

    /// Canonical `ADR-0078` device path for controller `port` (`0..4`),
    /// expansion `socket` (`0..2`).
    pub fn vmu_path(port: usize, socket: usize) -> DevicePath {
        DevicePath {
            port: u32::try_from(port).unwrap_or(0),
            sockets: [u8::try_from(socket + 1).unwrap_or(1), 0, 0],
        }
    }

    /// Whether any expansion socket currently holds a Visual Memory Unit.
    pub fn has_vmu(&self) -> bool {
        self.vmus.iter().flatten().any(Option::is_some)
    }

    /// Advances every attached VMU to host tick `at` in canonical `(port, socket)`
    /// order, collecting mono piezo audio when [`Self::aux_collect`] is set.
    pub fn advance_vmus(&mut self, at: u64) {
        for (port, sockets) in self.vmus.iter_mut().enumerate() {
            for (socket, slot) in sockets.iter_mut().enumerate() {
                if let Some(vmu) = slot {
                    let path = Self::vmu_path(port, socket);
                    if self.aux_collect {
                        vmu.advance_to(path, at, &mut self.aux_audio);
                    } else {
                        vmu.advance_to(path, at, &mut ());
                    }
                }
            }
        }
    }

    /// Drains buffered auxiliary speaker PCM and delivers canonical screens for
    /// all attached VMUs in canonical `DevicePath` order (`ADR-0078`).
    pub fn deliver_aux(&mut self, aux: &mut impl AuxSink) {
        let _ = self.aux_audio.drain_ordered(|batch| aux.aux_audio(batch));
        if aux.wants_aux_screens() {
            for (port, sockets) in self.vmus.iter().enumerate() {
                for (socket, slot) in sockets.iter().enumerate() {
                    if let Some(vmu) = slot {
                        vmu.deliver_screen(Self::vmu_path(port, socket), aux);
                    }
                }
            }
        }
    }

    /// Ticks of a pixel clock.
    pub fn pixel(&self) -> u64 {
        if FbRCtrl(self.board.core.read(FB_R_CTRL)).vclk_undivided() {
            DcTimebase::VIDEO_CLOCK
        } else {
            2 * DcTimebase::VIDEO_CLOCK
        }
    }

    /// Gives the parts that count without events their time up to `tick`.
    pub fn settle(&mut self, tick: u64) {
        debug_assert!(self.owed_settle.is_none_or(|owed| owed <= tick));
        self.owed_settle = None;
        self.board.now = schedule::nanoseconds(tick);
        self.board.traffic.tick = tick;
        let schedule = &mut self.schedule;
        let cycles = schedule::crystal_cycles(tick);
        self.board.clock.run(cycles - schedule.crystal);
        schedule.crystal = cycles;
        let pixel = self.pixel();
        let pixels = (tick - self.schedule.raster) / pixel;
        if pixels > 0 {
            // The end of a line is an event, so this passes no more than one.
            let from = self.board.spg;
            self.schedule.raster += pixels * pixel;
            self.board.raster(clocks(pixels));
            let to = self.board.spg;
            if to.clock() == 0 {
                self.line_ended(from, pixel, to.line() == 0);
            }
        }
        let render = tick / schedule::BUS;
        let passed = render - self.schedule.render;
        if passed > 0 {
            self.schedule.render = render;
            self.board.render(clocks(passed));
        }
    }

    /// Brings the board to the last free poll (crate note 2), so that it is
    /// where a poll that reached it would have left it.
    pub fn settle_owed(&mut self) {
        if let Some(tick) = self.owed_settle {
            self.settle(tick);
        }
    }

    /// Whether the two polls of crate note 2 are free. They are not while a
    /// journal of the traffic is kept, which shows every access.
    pub const fn free_polls(&self) -> bool {
        !self.board.traffic.enabled()
    }

    /// Counts the clocks of the on-chip modules up to `tick` as given.
    pub fn owed_at(&mut self, tick: u64) -> Owed {
        let given = &mut self.schedule.on_chip;
        let mut owed = [0; 3];
        for (n, period) in [schedule::CORE, schedule::BUS, schedule::MODULE]
            .into_iter()
            .enumerate()
        {
            let all = tick / period;
            owed[n] = clocks(all - given[n]);
            given[n] = all;
        }
        let [core, bus, peripheral] = owed;
        Owed {
            core,
            bus,
            peripheral,
        }
    }

    /// The pixel clock had a period of `before` until now. A new clock starts
    /// inside its period, so that the last pixel is less than one ago.
    pub fn keep_pace(&mut self, before: u64) {
        let pixel = self.pixel();
        if pixel != before {
            let since = (self.now - self.schedule.raster) % pixel;
            self.schedule.raster = self.now - since;
        }
    }

    fn write_with(&mut self, address: u32, write: impl FnOnce(&mut Board, &mut Memories<'_>)) {
        let device = self.reach(address);
        let pixel = if device { self.pixel() } else { 0 };
        write(&mut self.board, &mut self.memory.lend());
        if device {
            self.keep_pace(pixel);
        }
    }

    /// An access to `address` begins (crate quirk 2). Returns true when it goes
    /// to a device.
    fn reach(&mut self, address: u32) -> bool {
        let plain = match address >> 26 {
            1 | 3 => true,
            // While the drive's DMA runs, the ROM raises an error.
            0 => address < map::BOOT_ROM_LEN && !self.board.bus_dma.busy(Channel::Drive),
            _ => false,
        };
        if !plain {
            self.settle(self.now);
            self.touched = true;
        }
        !plain
    }

    /// A read of up to one word at `address` begins.
    fn reach_word(&mut self, address: u32) {
        // The registers are all behind the boot ROM in area 0.
        let registers = address >> 26 == 0 && address >= map::BOOT_ROM_LEN;
        if !(registers && self.poll(address)) {
            self.reach(address);
        }
    }

    /// Does what a free poll needs (crate note 2). Returns false, with nothing
    /// done, for any other read.
    //
    // Out of line, so that a read of memory does not save the registers that
    // only this needs.
    #[inline(never)]
    fn poll(&mut self, address: u32) -> bool {
        let free = self.free_polls()
            && match map::decode(address) {
                map::Target::SystemBus(at) => poll::system_bus(at) && self.before_event(),
                map::Target::GraphicsCore(at) => poll::graphics_core(at) && self.settle_raster(),
                _ => false,
            };
        if free {
            self.owed_settle = Some(self.now);
        }
        free
    }

    /// Whether no interrupt can have been raised since the board was settled.
    fn before_event(&self) -> bool {
        let pixels = (self.now - self.schedule.raster) / self.pixel();
        let passed = self.now / schedule::BUS - self.schedule.render;
        let render = self.board.render.next_event();
        clocks(pixels) < self.board.spg.clocks_to_event(&self.board.core)
            && render.is_none_or(|left| clocks(passed) < left)
    }

    /// Brings the raster alone to the present. Returns false, with nothing
    /// done, when an interrupt or the end of a line is on the way.
    fn settle_raster(&mut self) -> bool {
        let pixel = self.pixel();
        let pixels = (self.now - self.schedule.raster) / pixel;
        let board = &mut self.board;
        let advanced = board.spg.advance_before_event(&board.core, clocks(pixels));
        if advanced {
            self.schedule.raster += pixels * pixel;
        }
        advanced
    }

    /// What the boot ROM holds for an access that a cache covers (crate note
    /// 21). A 64-bit `FMOV` comes here as two longwords. `None` for any other
    /// memory.
    ///
    /// Nearly every fetch and most reads come here and end in RAM, so the
    /// only question is whether the address is in the ROM. It has no mirror.
    fn cached_rom<const N: usize>(&self, address: u32) -> Option<[u8; N]> {
        let at = address & map::PHYSICAL_MASK;
        if at >= map::BOOT_ROM_LEN {
            return None;
        }
        self.memory.boot.get(at as usize..)?.first_chunk().copied()
    }

    /// The render that `STARTRENDER` asked for (crate quirk 6). The board gets
    /// its duration before anything here knows who draws it.
    pub fn start_render(&mut self, painter: Painter<'_>) {
        let input = graphics::snapshot(&self.board.core, self.memory.texture.bytes());
        let tiles = u32::try_from(input.regions().count()).unwrap_or(u32::MAX);
        let end = tiles.max(1).saturating_mul(schedule::TILE_CLOCKS);
        if !self.board.start_render(Duration {
            isp: end,
            tsp: end,
            video: end,
        }) {
            return;
        }
        self.frozen.copy_from_slice(self.memory.texture.bytes());
        let input = graphics::snapshot(&self.board.core, &self.frozen);
        let mut store = |at: usize, bytes: &[u8]| {
            let _ = self.memory.texture.write(at, bytes);
        };
        // A renderer that declines has stored nothing.
        if let Some(renderer) = painter.renderer
            && renderer.render(&input, &mut store).is_ok()
        {
            return;
        }
        let workers = painter.workers;
        let canvases = workers.width().clamp(1, JOBS) * JOB_TILES;
        let canvases = &mut self.canvases[..canvases];
        let mut series = Series::new(&input.registers);
        loop {
            let tiles = series.deal(&input, canvases);
            if tiles.is_empty() {
                break;
            }
            draw(&input, tiles, workers);
            series.collect_with(&input, tiles, &mut store);
        }
    }
}

/// Draws tiles in jobs of [`JOB_TILES`]. A job reads the frozen input and writes
/// its own tiles.
fn draw(input: &Snapshot<'_>, tiles: &mut [Canvas], workers: &dyn Workers) {
    let mut parts = tiles.chunks_mut(JOB_TILES);
    let count = parts.len();
    let mut jobs: [_; JOBS] = array::from_fn(|_| {
        let mut part = parts.next();
        move || {
            for tile in part.iter_mut().flat_map(|part| part.iter_mut()) {
                tile.draw(input);
            }
        }
    });
    let mut jobs = jobs.each_mut().map(|job| job as &mut Job<'_>);
    workers.run(&mut jobs[..count]);
}

/// A number of clocks between two events. Something happens at every sound
/// sample, so it is small.
fn clocks(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

impl External for Console {
    fn read8(&mut self, address: u32) -> u8 {
        self.reach_word(address);
        self.board.read8(address, &mut self.memory.lend())
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.reach_word(address);
        self.board.read16(address, &mut self.memory.lend())
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.reach_word(address);
        self.board.read32(address, &mut self.memory.lend())
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        self.read_cached16(address)
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        match self.cached_rom(address) {
            Some(bytes) => u8::from_le_bytes(bytes),
            None => self.read8(address),
        }
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        match self.cached_rom(address) {
            Some(bytes) => u16::from_le_bytes(bytes),
            None => self.read16(address),
        }
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        match self.cached_rom(address) {
            Some(bytes) => u32::from_le_bytes(bytes),
            None => self.read32(address),
        }
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.reach(address);
        self.board.read_burst(address, &mut self.memory.lend())
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.write_with(address, |board, memory| {
            board.write8(address, value, memory);
        });
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.write_with(address, |board, memory| {
            board.write16(address, value, memory);
        });
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.write_with(address, |board, memory| {
            board.write32(address, value, memory);
        });
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.write_with(address, |board, memory| {
            board.write_burst(address, data, memory);
        });
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.touched = true;
        if channel != TA_CHANNEL {
            return;
        }
        self.schedule.demanded = false;
        if let Ok(unit) = data.try_into() {
            self.board.channel_2_unit(unit, &mut self.memory.lend());
        }
    }

    fn owed(&mut self) -> Owed {
        self.touched = true;
        self.owed_at(self.now)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_dc::ConsoleProfile;
    use top_dc::map::{self, Target};
    use top_disc::DiscSet;
    use top_sh7750::chip::External;
    use top_state::file::PowerOn;
    use top_time::civil::CivilTime;

    use crate::machine::{Machine, Setup};

    #[test]
    fn only_the_boot_rom_answers_a_cached_read_on_its_own() {
        const LAST: [u8; 4] = [0x12, 0x34, 0x56, 0x78];
        const FLASH: [u8; 4] = [0x9A, 0xBC, 0xDE, 0xF0];
        let end = map::BOOT_ROM_LEN;
        let mut boot = vec![0x5A; end as usize];
        boot[end as usize - 4..].copy_from_slice(&LAST);
        let mut flash = vec![0xFF; map::FLASH_LEN as usize];
        flash[..4].copy_from_slice(&FLASH);
        let mut console = Machine::new(Setup {
            profile: ConsoleProfile::default(),
            boot: boot.into(),
            flash: Some(flash.into()),
            discs: DiscSet::default(),
            date: CivilTime::new(0).unwrap(),
            power: PowerOn::default(),
        })
        .unwrap()
        .console;

        let mut read = |address: u32| {
            let bytes = console.read_cached32(address).to_le_bytes();
            // The other sizes come from the same place, and so does a read
            // that no cache covers.
            assert_eq!(console.read32(address).to_le_bytes(), bytes);
            assert_eq!(console.read_cached16(address).to_le_bytes(), bytes[..2]);
            assert_eq!(console.read_cached8(address), bytes[0]);
            bytes
        };

        assert_eq!(map::decode(end - 4), Target::BootRom(end - 4));
        assert_eq!(read(end - 4), LAST);

        assert_eq!(map::decode(end), Target::Flash(0));
        assert_eq!(read(end), FLASH);

        // The image of area 0 leaves the boot ROM out.
        for image in [0x0200_0000, 0x0200_0000 + end - 4] {
            assert_eq!(map::decode(image), Target::Unmapped(image));
            let bytes = read(image);
            assert!(
                bytes != LAST && bytes != [0x5A; 4],
                "{image:08x}: {bytes:x?}"
            );
        }
    }
}
