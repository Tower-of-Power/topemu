// SPDX-License-Identifier: MPL-2.0
//! PC-FX decoder and external bus effects. See [the board map](super::board)
//! and notes 1–7, 18–20 and 22–23 for access widths, waits and byte lanes.

use alloc::boxed::Box;

use top_bus::{PcfxBusRegion, PcfxStorage};
use top_huc6270::Vdc;
use top_huc6272::SCSI_PUMP_CLOCKS;
use top_hucpsg::Psg;
use top_state::{MemBlock, Pod};
use top_time::PcfxTimebase;
use top_v810::{Beat, Bus, BusResult, BusState, Grant, Memory, Space, Width, WordBus};

use super::{
    backup::Backup,
    board::{
        PCFX_APERTURE_READ_WAIT, PCFX_APERTURE_WRITE_WAIT, PCFX_BIOS_WAIT, PCFX_CHIP_IO_READ_WAIT,
        PCFX_CHIP_IO_WRITE_WAIT, PCFX_DRAM_PAGE_MISS_WAIT, PCFX_DRAM_PAGE_SIZE, PCFX_IRQ_HUC6273,
        PCFX_IRQ_KING, PCFX_IRQ_KPORT, PCFX_IRQ_TIMER, PCFX_IRQ_VDC_A, PCFX_IRQ_VDC_B,
    },
    cd::Drive,
    devices::Device,
    fxga::Fxga,
    huc6261::Huc6261,
    input::KPort,
    interrupt::Interrupt,
    king::King,
    rainbow::Rainbow,
    soundbox::{self, SoundBox},
    timer::Timer,
    vdc,
    video::VideoClock,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chip {
    Sound,
    Rainbow,
    Encoder,
    VdcA,
    VdcB,
    King,
}

#[derive(Clone, Copy)]
enum Target {
    Dram,
    DramHole,
    Bios,
    IoHole,
    MemHole,
    Chip(Chip, u32),
    Data(Chip, u32),
    ApertureWriteOnly,
    KPort(u32),
    ExpReset(u32),
    Sys(u32),
    Irq(u32),
    Timer(u32),
    Internal,
    Card,
    Part,
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Gates {
    #[id(1)]
    pub page: u32,
    #[id(2)]
    pub irq: Interrupt,
    #[id(3)]
    pub timer: Timer,
    #[id(4)]
    expanding_reset: bool,
    #[id(5)]
    ar: [u16; 2],
    #[id(6)]
    backup: u8,
}

impl Gates {
    /// Power-on and reset values, which are the same event for this gate array
    /// (board note 21, U-1719).
    pub const RESET: Self = Self {
        // The page tracker starts on page 0, so a first access there is free (note 1).
        page: 0,
        irq: Interrupt::RESET,
        timer: Timer::RESET,
        // Port 700 releases the expansion buses, and both AR hold latches read 0.
        expanding_reset: false,
        ar: [0; 2],
        // Port C80 write-protects internal backup and the FX-BMP card.
        backup: 0,
    };

    pub fn valid(self, cut: u64) -> bool {
        self.page <= 0x00ff_f800
            && self.page % PCFX_DRAM_PAGE_SIZE == 0
            && self.backup <= 3
            && self.irq.valid()
            && self.timer.valid(cut)
    }
}

pub(super) struct BoardBus {
    pub gates: Gates,
    pub bios: Box<[u8]>,
    pub dram: MemBlock,
    pub internal: Backup,
    pub card: Option<Backup>,
    pub kport: KPort,
    pub encoder: Huc6261,
    pub video: VideoClock,
    pub vdc: [Vdc; 2],
    pub king: King,
    pub rainbow: Rainbow,
    pub sound: SoundBox,
    pub psg: Psg,
    pub drive: Drive,
    pub fxga: Option<Box<Fxga>>,
}

impl Bus for BoardBus {
    fn word_bus(&self, space: Space, address: u32, write: bool) -> WordBus {
        self.fxga
            .as_ref()
            .and_then(|_| Fxga::claim(space, address))
            .unwrap_or({
                match (space, address >> 24, write) {
                    (Space::Io, ..) => WordBus::Split16,
                    (_, 0, _) | (_, 0xa0..=0xaf, true) | (_, 0xb0..=0xbf, false) => {
                        WordBus::Native32
                    }
                    _ => WordBus::Split16,
                }
            })
    }
}

impl BoardBus {
    fn decode(&self, space: Space, address: u32, width: Width, write: bool) -> Target {
        if self.fxga.is_some() && Fxga::claim(space, address).is_some() {
            return Target::Part;
        }
        Self::decode_console(space, address, width, write, self.card.is_some())
    }

    fn decode_console(space: Space, address: u32, width: Width, write: bool, card: bool) -> Target {
        if space == Space::Io {
            return Self::io(address);
        }
        match address {
            0..=0x001f_ffff => Target::Dram,
            0x0020_0000..=0x00ff_ffff => Target::DramHole,
            0x8000_0000..=0x807f_ffff => Self::io(address & 0x7f_ffff),
            0xa000_0000..=0xbfff_ffff if width == Width::Byte => Target::MemHole,
            0xa000_0000..=0xafff_ffff if !write => Self::aperture(address),
            0xb000_0000..=0xbfff_ffff if write => Self::aperture(address),
            0xb000_0000..=0xbfff_ffff => Target::ApertureWriteOnly,
            0xe000_0000..=0xe7ff_ffff => Target::Internal,
            0xe800_0000..=0xe9ff_ffff if card => Target::Card,
            0xf000_0000..=0xffff_ffff => Target::Bios,
            _ => Target::MemHole,
        }
    }

    const fn io(port: u32) -> Target {
        let chip = match port {
            0..=0xff => return Target::KPort(port),
            0x100..=0x1ff => Chip::Sound,
            0x200..=0x2ff => Chip::Rainbow,
            0x300..=0x3ff => Chip::Encoder,
            0x400..=0x4ff => Chip::VdcA,
            0x500..=0x5ff => Chip::VdcB,
            0x600..=0x6ff => Chip::King,
            0x700..=0x7ff => return Target::ExpReset(port),
            0xc00..=0xcff => return Target::Sys(port),
            0xe00..=0xeff => return Target::Irq(port),
            0xf00..=0xfff => return Target::Timer(port),
            _ => return Target::IoHole,
        };
        Target::Chip(chip, port)
    }

    const fn aperture(address: u32) -> Target {
        let (chip, port) = match (address >> 26) & 3 {
            0 => (Chip::Encoder, 0x304),
            1 => (Chip::VdcA, 0x404),
            2 => (Chip::VdcB, 0x504),
            _ => (Chip::King, 0x604),
        };
        Target::Data(chip, port)
    }

    pub(super) fn event_port(&self, beat: Beat) -> Option<(top_bus::pcfx_events::PcfxChip, u32)> {
        use top_bus::pcfx_events::PcfxChip;
        let (chip, port) = match self.decode(beat.space, beat.address, beat.width, true) {
            Target::Chip(chip, port) | Target::Data(chip, port) => (
                match chip {
                    Chip::Sound => PcfxChip::SoundBox,
                    Chip::Rainbow => PcfxChip::Rainbow,
                    Chip::Encoder => PcfxChip::Encoder,
                    Chip::VdcA => PcfxChip::VdcA,
                    Chip::VdcB => PcfxChip::VdcB,
                    Chip::King => PcfxChip::King,
                },
                port,
            ),
            Target::KPort(port) => (PcfxChip::Input, port),
            Target::ExpReset(port) | Target::Sys(port) => (PcfxChip::System, port),
            Target::Irq(port) => (PcfxChip::Irq, port),
            Target::Timer(port) => (PcfxChip::Timer, port),
            Target::Part => (
                PcfxChip::Aurora,
                Fxga::debugger_write_port(beat.space, beat.address, beat.width)?,
            ),
            _ => return None,
        };
        Some((chip, port))
    }

    fn wait(&self, beat: Beat, page: u32) -> u8 {
        let write = beat.write.is_some();
        let target = self.decode(beat.space, beat.address, beat.width, write);
        Self::console_wait(beat, target, page)
    }

    fn console_wait(beat: Beat, target: Target, page: u32) -> u8 {
        let write = beat.write.is_some();
        let clocks = match target {
            Target::Dram | Target::DramHole if dram_page(beat.address) != page => {
                PCFX_DRAM_PAGE_MISS_WAIT
            }
            Target::Bios => PCFX_BIOS_WAIT,
            Target::Chip(..) if write => PCFX_CHIP_IO_WRITE_WAIT,
            Target::Chip(..) => PCFX_CHIP_IO_READ_WAIT,
            Target::Data(..) if write => PCFX_APERTURE_WRITE_WAIT,
            Target::Data(..) => PCFX_APERTURE_READ_WAIT,
            _ => 0,
        };
        clocks.to_le_bytes()[0]
    }

    pub fn grant(&mut self, beat: Beat, token: u64, at: u64) -> Receipt {
        let page_before = self.gates.page;
        let wait = self.wait(beat, page_before);
        if matches!(
            self.decode(beat.space, beat.address, beat.width, beat.write.is_some()),
            Target::Dram | Target::DramHole
        ) {
            self.gates.page = dram_page(beat.address);
        }
        Receipt {
            beat,
            token,
            grant: at,
            wait,
            page_before,
            effect: at + u64::from(wait) * PcfxTimebase::CLOCK,
            result: None,
            high: false,
        }
    }

    /// Whether an access touches memory that only the CPU sees.
    pub fn private(&self, beat: Beat) -> bool {
        matches!(
            self.decode(beat.space, beat.address, beat.width, beat.write.is_some()),
            Target::Dram | Target::DramHole | Target::Bios
        )
    }

    /// Grant and apply an access to DRAM or the BIOS. Returns the data read
    /// and the wait. See [`BoardBus::grant`] and [`BoardBus::access`].
    fn private_access(&mut self, address: u32, width: Width, write: Option<u32>) -> (u32, u8) {
        let page = dram_page(address);
        if address >= 0x20_0000 {
            let data = read_bytes(&self.bios, (address & 0xf_ffff) as usize, width);
            return (data, PCFX_BIOS_WAIT.to_le_bytes()[0]);
        }
        let wait = if page == self.gates.page {
            0
        } else {
            self.gates.page = page;
            PCFX_DRAM_PAGE_MISS_WAIT.to_le_bytes()[0]
        };
        let data = if let Some(data) = write {
            let count = width.bytes() as usize;
            let bytes = data.to_le_bytes();
            assert!(self.dram.write(address as usize, &bytes[..count]));
            0
        } else {
            read_bytes(self.dram.bytes(), address as usize, width)
        };
        (data, wait)
    }

    /// For how many clocks from `at` KING and the drive only count.
    pub fn king_quiet_clocks(&mut self, at: u64) -> u32 {
        let drive = self.drive.chip.quiet_clocks();
        if drive == 0 {
            return 0;
        }
        let target = top_huc6272::bus::ScsiBus::target(&self.drive.bus());
        let clock = (at - self.video.reset) / PcfxTimebase::CLOCK;
        let [phase, ..] = (clock % u64::from(SCSI_PUMP_CLOCKS)).to_le_bytes();
        let pump = (SCSI_PUMP_CLOCKS - u16::from(phase)) % SCSI_PUMP_CLOCKS;
        self.king
            .board_quiet_clocks(target, self.video.position(at), pump)
            .min(drive)
    }

    pub fn validate_receipt(
        receipt: Receipt,
        gates: Gates,
        cut: u64,
        next_token: u64,
        fxga: bool,
    ) -> bool {
        let beat = receipt.beat;
        let target = if fxga && Fxga::claim(beat.space, beat.address).is_some() {
            Target::Part
        } else {
            Self::decode_console(
                beat.space,
                beat.address,
                beat.width,
                beat.write.is_some(),
                false,
            )
        };
        let is_dram = matches!(target, Target::Dram | Target::DramHole);
        let page = if is_dram {
            dram_page(beat.address)
        } else {
            receipt.page_before
        };
        let can_wait = matches!(
            target,
            Target::Chip(Chip::King | Chip::VdcA | Chip::VdcB, _)
                | Target::Data(Chip::King | Chip::VdcA | Chip::VdcB, _)
        );
        let Some(nominal) = receipt
            .grant
            .checked_add(u64::from(receipt.wait) * PcfxTimebase::CLOCK)
        else {
            return false;
        };
        receipt.token < next_token
            && receipt.token.checked_add(1) == Some(next_token)
            && receipt.grant < cut
            && receipt.grant % PcfxTimebase::CLOCK == 0
            && receipt.effect < PcfxTimebase::HORIZON
            && receipt.page_before <= 0x00ff_f800
            && receipt.page_before % PCFX_DRAM_PAGE_SIZE == 0
            && gates.page == page
            && Self::console_wait(beat, target, receipt.page_before) == receipt.wait
            && (receipt.effect == nominal
                || (can_wait
                    && receipt.effect > nominal
                    && receipt.effect % PcfxTimebase::CLOCK == 0
                    && (receipt.result.is_some() || receipt.effect < cut + PcfxTimebase::CLOCK)))
            && (!receipt.high
                || (Self::data_word(beat, target)
                    && can_wait
                    && receipt.result.is_none()
                    && receipt.effect > nominal))
            && if receipt.result.is_some() {
                receipt.effect < cut
            } else {
                receipt.effect >= cut
            }
    }

    pub fn reset(&mut self, at: u64) {
        assert!(self.dram.fill(0, self.dram.bytes().len(), 0));
        self.gates = Gates::RESET;
        self.kport.irq = false;
        self.encoder.reset();
        self.video = VideoClock::new(at, self.video.index);
        for chip in &mut self.vdc {
            chip.reset();
        }
        self.king.reset();
        self.rainbow.reset(at);
        self.sound.reset(at / PcfxTimebase::CLOCK);
        self.psg.reset();
        self.drive.chip.reset();
        if let Some(fxga) = &mut self.fxga {
            fxga.reset();
            Fxga::king_mode(&mut self.king);
            self.gates.irq = Interrupt::fxga();
        }
    }

    pub fn lines(&self) -> u8 {
        (u8::from(
            self.fxga
                .as_ref()
                .is_some_and(|fxga| fxga.aurora.irq_line()),
        ) << PCFX_IRQ_HUC6273)
            | (u8::from(self.vdc[1].irq()) << PCFX_IRQ_VDC_B)
            | (u8::from(self.king.irq_level()) << PCFX_IRQ_KING)
            | (u8::from(self.vdc[0].irq()) << PCFX_IRQ_VDC_A)
            | (u8::from(self.kport.irq) << PCFX_IRQ_KPORT)
            | (u8::from(self.gates.timer.irq()) << PCFX_IRQ_TIMER)
    }

    fn chip(&self, chip: Chip) -> Option<&dyn Device> {
        match chip {
            Chip::Sound => Some(&self.sound),
            Chip::Rainbow => Some(&self.rainbow),
            Chip::VdcA | Chip::VdcB | Chip::King | Chip::Encoder => None,
        }
    }

    fn chip_mut(&mut self, chip: Chip) -> Option<&mut dyn Device> {
        match chip {
            Chip::Sound => Some(&mut self.sound),
            Chip::Rainbow => Some(&mut self.rainbow),
            Chip::VdcA | Chip::VdcB | Chip::King | Chip::Encoder => None,
        }
    }

    fn lane(value: u16, address: u32, width: Width) -> u32 {
        if width == Width::Byte {
            u32::from(value.to_le_bytes()[(address & 1) as usize])
        } else {
            u32::from(value)
        }
    }

    fn peek_target(
        &self,
        target: Target,
        space: Space,
        address: u32,
        width: Width,
        at: u64,
    ) -> Option<u32> {
        let value = match target {
            Target::Dram => read_bytes(self.dram.bytes(), address as usize, width),
            Target::Bios => read_bytes(&self.bios, (address & 0xf_ffff) as usize, width),
            Target::IoHole | Target::ApertureWriteOnly => 0,
            Target::DramHole | Target::MemHole => return None,
            Target::Chip(Chip::Encoder, port) | Target::Data(Chip::Encoder, port) => {
                Self::lane(self.encoder.peek(port), 0, width)
            }
            Target::Chip(Chip::King, port) | Target::Data(Chip::King, port) => {
                Self::lane(self.king.peek_port(port), port, width)
            }
            Target::Chip(chip @ (Chip::VdcA | Chip::VdcB), port)
            | Target::Data(chip @ (Chip::VdcA | Chip::VdcB), port) => Self::lane(
                self.vdc[usize::from(chip == Chip::VdcB)].peek_port(vdc::port(port)),
                0,
                width,
            ),
            Target::Chip(chip, port) | Target::Data(chip, port) => {
                chip_value(chip, port, width, self.chip(chip)?.peek(port, width, at))?
            }
            Target::KPort(port) => Self::lane(self.kport.peek(port), port, width),
            Target::Irq(port) => Self::lane(self.gates.irq.read(port, self.lines()), port, width),
            Target::Timer(port) => Self::lane(self.gates.timer.read(port, at), port, width),
            Target::ExpReset(port) => {
                Self::lane(u16::from(self.gates.expanding_reset), port, width)
            }
            Target::Sys(port) => {
                let value = match port & 0xc0 {
                    0 => self.gates.ar[0],
                    0x40 => self.gates.ar[1],
                    0x80 => u16::from(self.gates.backup),
                    _ => 0,
                };
                Self::lane(value, 0, width)
            }
            Target::Internal => u32::from(self.internal.read(address, width)),
            Target::Card => u32::from(self.card.as_ref()?.read(address, width)),
            Target::Part => self.fxga.as_ref()?.read(space, address, width),
        };
        Some(value)
    }

    pub fn peek(&self, space: Space, address: u32, width: Width, at: u64) -> u32 {
        let address = address & !(width.bytes() - 1);
        if width == Width::Word && self.word_bus(space, address, false) == WordBus::Split16 {
            return self.peek(space, address, Width::Half, at)
                | (self.peek(space, address.wrapping_add(2), Width::Half, at) << 16);
        }
        let target = self.decode(space, address, width, false);
        self.peek_target(target, space, address, width, at)
            .unwrap_or(mask(width))
    }

    pub(super) fn debug_byte(&self, space: Space, address: u32, at: u64) -> Option<u8> {
        let target = self.decode(space, address, Width::Byte, false);
        Some(
            self.peek_target(target, space, address, Width::Byte, at)?
                .to_le_bytes()[0],
        )
    }

    pub(super) fn debug_region(
        &self,
        space: Space,
        address: u32,
        width: Width,
        write: bool,
    ) -> PcfxBusRegion {
        match self.decode(space, address, width, write) {
            Target::Dram => PcfxBusRegion::Dram,
            Target::DramHole => PcfxBusRegion::DramHole,
            Target::Bios => PcfxBusRegion::Bios,
            Target::Internal => PcfxBusRegion::InternalBackup,
            Target::Card => PcfxBusRegion::FxBmp,
            Target::Chip(..) => PcfxBusRegion::ChipIo,
            Target::Data(..) if write => PcfxBusRegion::ApertureWrite,
            Target::Data(..) | Target::ApertureWriteOnly => PcfxBusRegion::ApertureRead,
            Target::Part => PcfxBusRegion::Expansion,
            Target::IoHole => PcfxBusRegion::UnmappedIo,
            Target::MemHole => PcfxBusRegion::Open,
            _ => PcfxBusRegion::ControlIo,
        }
    }

    pub(super) fn debug_read_backing(
        &self,
        region: PcfxBusRegion,
        address: u32,
        width: Width,
    ) -> Option<(u32, Width)> {
        let offset = match region {
            PcfxBusRegion::Dram => return Some((address, width)),
            PcfxBusRegion::Bios => return Some((address & 0xf_ffff, width)),
            PcfxBusRegion::InternalBackup => self.internal.cell(address, width)?,
            PcfxBusRegion::FxBmp => self.card.as_ref()?.cell(address, width)?,
            _ => return None,
        };
        Some((u32::try_from(offset).ok()?, Width::Byte))
    }

    /// The physical cell(s) this beat addresses. Honor the backup gate on writes.
    pub(super) fn debug_backing(
        &self,
        space: Space,
        address: u32,
        width: Width,
        write: bool,
    ) -> Option<(PcfxStorage, u32, Width)> {
        let (storage, backup, bit) = match self.decode(space, address, width, write) {
            Target::Dram => return Some((PcfxStorage::Dram, address, width)),
            Target::Internal => (PcfxStorage::InternalBackup, &self.internal, 1),
            Target::Card => (PcfxStorage::FxBmp, self.card.as_ref()?, 2),
            _ => return None,
        };
        if write && self.gates.backup & bit == 0 {
            return None;
        }
        let cell = u32::try_from(backup.cell(address, width)?).ok()?;
        Some((storage, cell, Width::Byte))
    }

    const fn data_word(beat: Beat, target: Target) -> bool {
        matches!(target, Target::Data(..))
            && matches!(beat.width, Width::Word)
            && beat.write.is_some()
    }

    /// Native B-window writes apply the data port twice. Keep the high
    /// half pending if the posted low half still owns the chip port.
    pub fn apply(
        &mut self,
        receipt: &mut Receipt,
        at: u64,
        mut observe: impl FnMut(&Self, Beat),
    ) -> Option<(BusResult, bool)> {
        let beat = receipt.beat;
        let target = self.decode(beat.space, beat.address, beat.width, beat.write.is_some());
        if !Self::data_word(beat, target) {
            let result = self.access(beat, at)?;
            if !result.1 && beat.write.is_some() {
                observe(self, beat);
            }
            return Some(result);
        }
        let mut half = beat;
        half.width = Width::Half;
        let word = beat.write.unwrap_or_default();
        if !receipt.high {
            half.write = Some(word & 0xffff);
            self.access(half, at)?;
            observe(self, half);
            receipt.high = true;
        }
        half.write = Some(word >> 16);
        let result = self.access(half, at)?;
        observe(self, half);
        receipt.high = false;
        Some(result)
    }

    pub fn settle_scsi(&mut self) {
        self.king.settle_scsi(&mut self.drive.bus());
    }

    pub fn access(&mut self, beat: Beat, at: u64) -> Option<(BusResult, bool)> {
        let target = self.decode(beat.space, beat.address, beat.width, beat.write.is_some());
        if let Target::Chip(Chip::King, port) | Target::Data(Chip::King, port) = target {
            let result = if let Some(data) = beat.write {
                let [a, b, ..] = data.to_le_bytes();
                let accepted = if beat.width == Width::Byte {
                    self.king.write_port8(port, a)
                } else {
                    self.king.write_port(port, u16::from_le_bytes([a, b]))
                };
                accepted.then_some(BusResult::Written)?
            } else {
                let value = self.king.read_port(port)?;
                BusResult::Read(Self::lane(value, port, beat.width))
            };
            self.settle_scsi();
            return Some((result, false));
        }
        match target {
            Target::Chip(chip @ (Chip::VdcA | Chip::VdcB), port)
            | Target::Data(chip @ (Chip::VdcA | Chip::VdcB), port) => {
                let index = usize::from(chip == Chip::VdcB);
                let result = if let Some(data) = beat.write {
                    let [lo, hi, ..] = data.to_le_bytes();
                    let value =
                        u16::from_le_bytes([lo, if beat.width == Width::Byte { 0 } else { hi }]);
                    self.vdc[index].write(vdc::port(port), value).ok()?;
                    if port & 4 == 0 {
                        self.gates.ar[index] = value;
                    }
                    BusResult::Written
                } else {
                    let value = self.vdc[index].read(vdc::port(port)).ok()?;
                    BusResult::Read(Self::lane(value, 0, beat.width))
                };
                return Some((result, false));
            }
            Target::Chip(Chip::Encoder, port) | Target::Data(Chip::Encoder, port)
                if beat.write.is_none() =>
            {
                return Some((
                    BusResult::Read(Self::lane(self.encoder.read(port), 0, beat.width)),
                    false,
                ));
            }
            _ => {}
        }
        if let Some(data) = beat.write {
            self.write(target, beat, data, at);
            Some((
                BusResult::Written,
                matches!(target, Target::IoHole | Target::DramHole | Target::MemHole),
            ))
        } else {
            let value = match target {
                Target::Chip(chip, port) | Target::Data(chip, port) if chip != Chip::Encoder => {
                    let width = beat.width;
                    let raw = self
                        .chip_mut(chip)
                        .and_then(|device| device.read(port, width, at));
                    chip_value(chip, port, width, raw)
                }
                _ => self.peek_target(target, beat.space, beat.address, beat.width, at),
            };
            if let Target::KPort(port) = target {
                self.kport.acknowledge(port);
            }
            Some((
                BusResult::Read(value.unwrap_or(mask(beat.width))),
                value.is_none() || matches!(target, Target::IoHole),
            ))
        }
    }

    fn write(&mut self, target: Target, beat: Beat, data: u32, at: u64) {
        let bytes = data.to_le_bytes();
        let low = u16::from_le_bytes([bytes[0], bytes[1]]);
        let byte = beat.width == Width::Byte;
        match target {
            Target::Dram => assert!(
                self.dram
                    .write(beat.address as usize, &bytes[..beat.width.bytes() as usize])
            ),
            Target::Chip(Chip::Encoder, port) | Target::Data(Chip::Encoder, port) => {
                self.encoder
                    .write(port, if byte { u16::from(bytes[0]) } else { low });
            }
            Target::Chip(Chip::Sound, port) | Target::Data(Chip::Sound, port) => {
                if let soundbox::Write::Psg { register, value } = self.sound.write(port, low) {
                    self.psg.write(register, value);
                }
            }
            Target::Chip(chip, port) | Target::Data(chip, port) => {
                if let Some(device) = self.chip_mut(chip) {
                    device.write(port, beat.width, low, at);
                }
            }
            Target::KPort(port) => self.kport.write(port, bytes[0], at),
            Target::Irq(port) => self.gates.irq.write(port, low),
            Target::Timer(port) if !byte => self.gates.timer.write(port, low, at),
            Target::ExpReset(port) if !byte || port & 1 == 0 => {
                self.gates.expanding_reset = low & 1 != 0;
            }
            Target::Sys(port) if port & 0xc0 == 0x80 && (!byte || port & 1 == 0) => {
                self.gates.backup = bytes[0] & 3;
            }
            Target::Internal => {
                self.internal
                    .write(beat.address, beat.width, bytes[0], self.gates.backup);
            }
            Target::Card => {
                if let Some(card) = &mut self.card {
                    card.write(beat.address, beat.width, bytes[0], self.gates.backup);
                }
            }
            Target::Part => {
                if let Some(fxga) = &mut self.fxga {
                    fxga.write(beat.space, beat.address, beat.width, data);
                }
            }
            _ => {}
        }
    }
}

/// The board while the CPU runs alone: DRAM, the BIOS and the bus ordinal.
pub(super) struct Private<'a> {
    pub bus: &'a mut BoardBus,
    pub ordinal: &'a mut u64,
}

impl Bus for Private<'_> {
    fn word_bus(&self, space: Space, address: u32, write: bool) -> WordBus {
        self.bus.word_bus(space, address, write)
    }
}

impl Memory for Private<'_> {
    fn serves(&self, address: u32, _: Width, write: bool) -> bool {
        address < 0x20_0000 || (address >= 0xf000_0000 && !write)
    }

    fn access(&mut self, address: u32, width: Width, write: Option<u32>) -> (u32, u8) {
        *self.ordinal += 1;
        self.bus.private_access(address, width, write)
    }
}

fn chip_value(chip: Chip, _port: u32, width: Width, raw: Option<u16>) -> Option<u32> {
    match chip {
        Chip::Sound | Chip::Rainbow => Some(0),
        _ => raw.map(|value| BoardBus::lane(value, 0, width)),
    }
}

const fn dram_page(address: u32) -> u32 {
    address & !(PCFX_DRAM_PAGE_SIZE - 1)
}

const fn mask(width: Width) -> u32 {
    match width {
        Width::Byte => 0xff,
        Width::Half => 0xffff,
        Width::Word => u32::MAX,
    }
}

fn read_bytes(bytes: &[u8], offset: usize, width: Width) -> u32 {
    let count = width.bytes() as usize;
    let mut value = [0; 4];
    value[..count].copy_from_slice(&bytes[offset..offset + count]);
    u32::from_le_bytes(value)
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Receipt {
    #[id(1)]
    beat: Beat,
    #[id(2)]
    token: u64,
    #[id(3)]
    pub grant: u64,
    #[id(4)]
    pub wait: u8,
    #[id(5)]
    pub effect: u64,
    #[id(6)]
    pub result: Option<u32>,
    #[id(7)]
    page_before: u32,
    #[id(8)]
    high: bool,
}

impl Receipt {
    pub fn grant(self) -> Grant {
        Grant {
            beat: self.beat,
            token: self.token,
        }
    }

    pub fn state(self) -> BusState {
        let grant = self.grant();
        match self.result {
            None => BusState::Granted(grant),
            Some(data) => BusState::Applied(
                grant,
                if grant.beat.write.is_some() {
                    BusResult::Written
                } else {
                    BusResult::Read(data)
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use core::num::NonZeroU64;

    use super::*;
    use crate::{
        System,
        pcfx::{PcfxBios, PcfxProfile},
    };

    #[test]
    fn unmapped_io_reports_open_status_without_changing_zero_readback() {
        let bios =
            PcfxBios::synthetic(vec![0; super::super::board::PCFX_BIOS_SIZE].into_boxed_slice())
                .unwrap();
        let mut core =
            System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN)
                .unwrap();
        let bus = &mut core.machine.sys.bus;
        for (space, address) in [(Space::Io, 0x78_0000), (Space::Memory, 0x8078_0000)] {
            let beat = Beat {
                space,
                address,
                width: Width::Half,
                ..Beat::default()
            };
            assert_eq!(bus.access(beat, 0), Some((BusResult::Read(0), true)));
            assert_eq!(
                bus.access(
                    Beat {
                        write: Some(1),
                        ..beat
                    },
                    0
                ),
                Some((BusResult::Written, true))
            );
        }
        for (address, value) in [(0xe800_0000, 0xffff), (0xffff_fff0, 0)] {
            let beat = Beat {
                space: Space::Memory,
                address,
                width: Width::Half,
                ..Beat::default()
            };
            assert_eq!(
                bus.access(beat, 0),
                Some((BusResult::Read(value), value != 0))
            );
        }
    }

    #[test]
    fn waits_match_decode_and_only_dram_grants_move_the_page() {
        let bios =
            PcfxBios::synthetic(vec![0; super::super::board::PCFX_BIOS_SIZE].into_boxed_slice())
                .unwrap();
        let mut system =
            System::pcfx_power_on(PcfxProfile::console(&bios, false), bios, NonZeroU64::MIN)
                .unwrap();
        let bus = &mut system.machine.sys.bus;
        for (i, (space, address, width, write, clocks)) in [
            (Space::Fetch, 0xffff_fff0, Width::Half, None, 2),
            (Space::Memory, 0, Width::Word, Some(1), 0),
            (Space::Memory, 0x800, Width::Word, Some(2), 3),
            (Space::Fetch, 0xffff_fff2, Width::Half, None, 2),
            (Space::Memory, 0x804, Width::Half, None, 0),
            (Space::Memory, 0x0020_0000, Width::Half, None, 3),
            (Space::Io, 0x605, Width::Byte, Some(3), 2),
            (Space::Memory, 0x8000_0604, Width::Half, None, 4),
            (Space::Memory, 0xac00_0000, Width::Half, None, 4),
            (Space::Memory, 0xbc00_0000, Width::Half, Some(4), 2),
            (Space::Memory, 0xac00_0000, Width::Byte, None, 0),
            (Space::Memory, 0x808, Width::Half, None, 3),
        ]
        .into_iter()
        .enumerate()
        {
            let at = i as u64 * 8 * PcfxTimebase::CLOCK;
            let beat = Beat {
                space,
                address,
                width,
                write,
                ..Beat::default()
            };
            let receipt = bus.grant(beat, i as u64, at);
            assert_eq!(receipt.effect, at + clocks * PcfxTimebase::CLOCK);
        }
        assert_eq!(
            bus.word_bus(Space::Memory, 0xac00_0000, false),
            WordBus::Split16
        );
        assert_eq!(
            bus.word_bus(Space::Memory, 0xbc00_0000, false),
            WordBus::Native32
        );
    }
}
