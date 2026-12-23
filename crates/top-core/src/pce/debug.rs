// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free CPU and storage inspection for the PC Engine board.

use alloc::vec::Vec;

use top_bus::pce_observe::{BankAddress, StorageByte};
use top_huc6270::Beam;
use top_huc6280::{Access, Cpu, Io, Lines, Phase, Read, Registers, Snapshot, Speed, translate};
use top_hucpsg::ChannelView;
use top_state::{Pod, Put};

use super::{Pce, PceSpace, decode::PortRead, input::view, mapper::arcade, video};
mod storage;
use crate::System;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceSpaceInfo {
    pub id: PceSpace,
    pub name: &'static str,
    pub len: u32,
    pub writable: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcePeek {
    pub space: PceSpace,
    pub physical: u32,
    pub value: Read,
    pub storage: Option<StorageByte>,
}

/// A logical address and its resolution at one mapper cut. The storage key
/// distinguishes mapper windows that use the same physical bus address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceResolvedAddress {
    pub logical: u16,
    pub page: u8,
    pub physical: BankAddress,
    pub storage: Option<StorageByte>,
    pub mpr: [u8; 8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceCpuView {
    pub registers: Registers,
    pub speed: Speed,
    pub phase: Phase,
    pub pending: Option<Access>,
    pub irq_pins: Lines,
    pub raw_requests: u8,
    pub mask: u8,
    pub io_latch: u8,
    pub timer_counter: u8,
    pub timer_reload: u8,
    pub timer_prescale: u16,
    pub timer_enabled: bool,
}

/// PSG and held mixer state at the cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcePsgView {
    pub selected: u8,
    pub global_volume: u8,
    pub lfo_frequency: u8,
    pub lfo_control: u8,
    pub channels: [ChannelView; 6],
    pub waves: [[u8; 32]; 6],
    /// Each channel's `[left, right]` level in the chip's native units.
    pub outputs: [[i32; 2]; 6],
    pub level: [i32; 2],
    /// The normalized stem the mixer is holding.
    pub stem: [i16; 2],
}

/// Inspect the CPU's existing read-only scalar codec. Field IDs come from
/// the CPU's v1 snapshot. The adapter does not invoke guest register reads.
struct Image<const N: usize> {
    bytes: [u8; N],
    pos: usize,
}

impl<const N: usize> Put for Image<N> {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.pos + bytes.len();
        self.bytes[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
    }
}

fn image<P: Pod, const N: usize>(value: &P) -> Image<N> {
    let mut image = Image {
        bytes: [0; N],
        pos: 0,
    };
    value.put_file(&mut image);
    image
}

const fn offset<P: Pod>(id: u16, len: usize) -> usize {
    const HEADER: usize = 2 + 1 + 4; // Field ID, wire type and payload length.
    let mut index = 0;
    let mut offset = HEADER;
    while index < P::FIELDS.len() {
        let field = &P::FIELDS[index];
        if field.id == id {
            assert!(field.len == len && offset + len <= P::FILE_LEN);
            return offset;
        }
        offset += field.len + HEADER;
        index += 1;
    }
    panic!("missing HuC6280 snapshot field");
}

pub(super) fn cpu_timing(snapshot: &Snapshot) -> (u32, u32, bool) {
    const PROGRAM: usize = offset::<Snapshot>(5, 1);
    const REMAIN: usize = offset::<Snapshot>(20, 4);
    const POST: usize = offset::<Snapshot>(21, 4);
    let Image { bytes, .. } = image::<_, { Snapshot::FILE_LEN }>(snapshot);
    let remaining = u32::from_be_bytes([
        bytes[REMAIN],
        bytes[REMAIN + 1],
        bytes[REMAIN + 2],
        bytes[REMAIN + 3],
    ]);
    let post_wait = u32::from_be_bytes([
        bytes[POST],
        bytes[POST + 1],
        bytes[POST + 2],
        bytes[POST + 3],
    ]);
    (remaining, post_wait, bytes[PROGRAM] == 2)
}

#[derive(Clone, Copy, Default)]
pub(super) struct IoView {
    pub latch: u8,
    raw: u8,
    mask: u8,
    count: u8,
    reload: u8,
    prescale: u16,
    enabled: bool,
}

impl IoView {
    pub(super) fn new(cpu: &Cpu, lines: Lines) -> Self {
        const RELOAD: usize = offset::<Io>(1, 1);
        const COUNT: usize = offset::<Io>(2, 1);
        const SCALE: usize = offset::<Io>(3, 2);
        const ENABLED: usize = offset::<Io>(4, 1);
        let io = cpu.io();
        let Image { bytes, .. } = image::<_, { Io::FILE_LEN }>(io);
        Self {
            latch: io.buffer(),
            raw: io.raw_requests(lines),
            mask: io.irq_disable(),
            count: bytes[COUNT],
            reload: bytes[RELOAD],
            prescale: u16::from_be_bytes([bytes[SCALE], bytes[SCALE + 1]]),
            enabled: bytes[ENABLED] != 0,
        }
    }

    pub const fn timer_read(self) -> u8 {
        let count = if self.count == 0 && self.prescale <= 15 {
            0x7f
        } else {
            self.count
        };
        (self.latch & 0x80) | count
    }

    pub const fn interrupt_read(self, register: u8) -> u8 {
        match register {
            2 => (self.latch & 0xf8) | self.mask,
            3 => (self.latch & 0xf8) | self.raw,
            _ => self.latch,
        }
    }
}

impl System<Pce> {
    #[must_use]
    pub fn pce_cpu(&self) -> PceCpuView {
        let machine = &self.machine.sys;
        let cpu = &machine.cpu;
        let irq_pins = machine.devices.lines();
        let io = IoView::new(cpu, irq_pins);
        PceCpuView {
            registers: cpu.debug_registers(),
            speed: cpu.speed(),
            phase: cpu.phase(),
            pending: cpu.pending_access(),
            irq_pins,
            raw_requests: io.raw,
            mask: io.mask,
            io_latch: io.latch,
            timer_counter: io.count,
            timer_reload: io.reload,
            timer_prescale: io.prescale,
            timer_enabled: io.enabled,
        }
    }

    /// Inspect the PSG without advancing it or touching its latches.
    ///
    /// # Panics
    /// Never: the chip has six channels.
    #[must_use]
    pub fn pce_psg(&self) -> PcePsgView {
        let sound = &self.machine.sys.devices.sound;
        let psg = sound.psg();
        let quiet = sound.quiet_ticks(self.cut().edge);
        PcePsgView {
            selected: psg.selected(),
            global_volume: psg.global_volume(),
            lfo_frequency: psg.lfo_frequency(),
            lfo_control: psg.lfo_control(),
            channels: core::array::from_fn(|channel| {
                psg.channel_after(channel, quiet)
                    .expect("the chip has six channels")
            }),
            waves: core::array::from_fn(|channel| {
                let mut wave = [0; 32];
                if let Some(entries) = psg.wave(channel) {
                    wave.copy_from_slice(entries);
                }
                wave
            }),
            outputs: core::array::from_fn(|channel| psg.channel_output(channel)),
            level: psg.level(),
            stem: sound.mixer().psg_stem(),
        }
    }

    #[must_use]
    pub fn pce_controllers(&self) -> view::PceControllerView {
        view::controllers(&self.machine.sys.devices.input)
    }

    /// Resolve a CPU address for a listing, symbol, or debugger query.
    ///
    /// # Panics
    /// Never: translating a 16-bit address always yields a 21-bit address.
    #[must_use]
    pub fn pce_resolve_address(&self, logical: u16) -> PceResolvedAddress {
        let mpr = self.machine.sys.cpu.registers().mpr;
        let peek = self.pce_peek_logical(logical);
        PceResolvedAddress {
            logical,
            page: logical.to_be_bytes()[0] >> 5,
            physical: BankAddress::from_physical(peek.physical).expect("translated CPU address"),
            storage: peek.storage,
            mpr,
        }
    }

    /// Generation of the current debugger mutation and load history.
    #[must_use]
    pub const fn pce_debug_epoch(&self) -> u64 {
        self.debug_epoch
    }

    /// Atomically replace the architectural image at a fetch boundary.
    ///
    /// # Errors
    /// Refuses a CPU with an in-flight instruction or interrupt.
    pub fn pce_set_registers(&mut self, registers: Registers) -> Result<(), crate::StateError> {
        let machine = &mut self.machine.sys;
        // The power-on cut is a canonical reset seed.
        if machine.board.cpu_edge.is_none() {
            return Err(crate::StateError::InvalidScalar);
        }
        let cpu = &mut machine.cpu;
        let before = cpu.debug_registers();
        cpu.set_debug_registers(registers)?;
        if cpu.debug_registers() != before {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        Ok(())
    }

    #[must_use]
    pub fn pce_peek_logical(&self, logical: u16) -> PcePeek {
        self.pce_peek_physical(translate(&self.machine.sys.cpu.registers().mpr, logical))
    }

    #[must_use]
    pub fn pce_peek_physical(&self, physical: u32) -> PcePeek {
        let machine = &self.machine.sys;
        let io = IoView::new(&machine.cpu, machine.devices.lines());
        let PortRead { value, storage } = machine.devices.peek(physical, io);
        PcePeek {
            space: machine.devices.decode(physical).space(),
            physical,
            value,
            storage,
        }
    }

    /// Write one byte of the 8 KiB work RAM for a session's cheat patches, at
    /// a cut between runs. Returns false and changes nothing outside the block
    /// or when the byte already holds `value`. The write is a host mutation, not
    /// a bus cycle: it is not recorded and replays only if the session repeats
    /// it.
    pub fn pce_poke_wram(&mut self, offset: u16, value: u8) -> bool {
        let at = usize::from(offset);
        let wram = &mut self.machine.sys.devices.wram;
        if wram.bytes().get(at).is_none_or(|&old| old == value) {
            return false;
        }
        let changed = wram.write(at, &[value]);
        if changed {
            self.debug_epoch = self.debug_epoch.wrapping_add(1);
        }
        changed
    }

    /// The stable core spaces for this installed topology. The internal
    /// video memory and register space lengths are in native words.
    #[must_use]
    pub fn pce_spaces(&self) -> Vec<PceSpaceInfo> {
        let size = u32::try_from(self.machine.sys.devices.card.bytes().len()).unwrap_or_default();
        let mut spaces = Vec::from([
            PceSpaceInfo {
                id: PceSpace::Logical,
                name: "CPU logical",
                len: 0x1_0000,
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Physical,
                name: "CPU physical",
                len: 0x20_0000,
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Wram,
                name: "Work RAM",
                len: u32::try_from(self.machine.sys.devices.wram.bytes().len()).unwrap_or_default(),
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Card,
                name: "HuCard ROM",
                len: size,
                writable: false,
            },
            PceSpaceInfo {
                id: PceSpace::Video,
                name: "Video ports",
                len: if self.pce_profile().dual_video() {
                    40
                } else {
                    12
                },
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Sound,
                name: "PSG ports",
                len: 16,
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Timer,
                name: "Timer",
                len: 2,
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Input,
                name: "Controller port",
                len: 1,
                writable: true,
            },
            PceSpaceInfo {
                id: PceSpace::Interrupt,
                name: "IRQ registers",
                len: 4,
                writable: true,
            },
        ]);
        if let Some(view) = self.pce_video() {
            spaces.extend([
                video_space(PceSpace::Vram, "VDC VRAM", view.vram.len()),
                video_space(PceSpace::Satb, "VDC SATB", view.satb.len()),
                video_space(PceSpace::Palette, "VCE palette", view.palette.len()),
                video_space(
                    PceSpace::VdcRegisters,
                    "VDC registers",
                    view.registers.len(),
                ),
            ]);
        }
        if let Some(view) = self.pce_vdc(1) {
            spaces.extend([
                video_space(PceSpace::Vram1, "VDC1 VRAM", view.vram.len()),
                video_space(PceSpace::Satb1, "VDC1 SATB", view.satb.len()),
                video_space(
                    PceSpace::VdcRegisters1,
                    "VDC1 registers",
                    view.registers.len(),
                ),
                video_space(PceSpace::VpcRegisters, "VPC registers", 8),
            ]);
        }
        if self.pce_arcade().is_some() {
            spaces.extend(arcade_spaces());
        }
        spaces
    }

    /// Borrow the first VDC and shared VCE viewer data.
    #[must_use]
    pub fn pce_video(&self) -> Option<PceVideoView<'_>> {
        self.pce_vdc(0)
    }

    /// Borrow the selected VDC (0 or 1) and shared VCE without reading guest ports.
    #[must_use]
    pub fn pce_vdc(&self, index: usize) -> Option<PceVideoView<'_>> {
        let chips = self.machine.sys.devices.video.chips()?;
        let vdc = (*chips.vdcs().get(index)?)?;
        let (field, field_start, field_end) = chips.field();
        Some(PceVideoView {
            registers: core::array::from_fn(|i| {
                vdc.peek_register(i.to_le_bytes()[0]).unwrap_or_default()
            }),
            selected: vdc.selected_register(),
            status: vdc.peek_port(top_huc6270::Port::ControlLow).to_le_bytes()[0],
            vce_control: chips.vce.control(),
            palette_address: chips.vce.palette_address(),
            vram: vdc.block(top_huc6270::Vdc::VRAM_BLOCK)?,
            satb: vdc.block(top_huc6270::Vdc::SATB_BLOCK)?,
            palette: chips.vce.block(top_huc6270::vce::Vce::PALETTE_BLOCK)?,
            raster: PceRasterView {
                field,
                field_start,
                field_end,
                beam: vdc.beam(),
                frame_lines: chips.vce.frame_lines(),
                divider: chips.vce.divider(),
                burst: vdc.burst(),
            },
        })
    }

    /// Snapshot SuperGrafx window widths, priorities, and the ST destination.
    #[must_use]
    pub fn pce_vpc(&self) -> Option<PceVpcView> {
        let vpc = self
            .machine
            .sys
            .devices
            .video
            .chips()?
            .secondary
            .as_ref()?
            .vpc;
        Some(PceVpcView {
            widths: vpc.widths(),
            priority: vpc.priority(),
            st_target: u8::from(vpc.st_target()),
            next_x: vpc.next_x(),
        })
    }

    /// Inspect a byte lane at a native video word index. Lane zero is low.
    /// The VPC space uses byte offsets 0–7 for registers $08–$0F.
    #[must_use]
    pub fn pce_peek_video(&self, space: PceSpace, word: u16, lane: u8) -> Option<PceVideoByte> {
        let chips = self.machine.sys.devices.video.chips()?;
        let second = chips.secondary.as_ref();
        let (value, id) = match space {
            PceSpace::Vram | PceSpace::Vram1 | PceSpace::Satb | PceSpace::Satb1 => {
                let (vdc, key, id) = match space {
                    PceSpace::Vram => (&chips.vdc, top_huc6270::Vdc::VRAM_BLOCK, video::VRAM),
                    PceSpace::Vram1 => (&second?.vdc, top_huc6270::Vdc::VRAM_BLOCK, video::VRAM1),
                    PceSpace::Satb => (&chips.vdc, top_huc6270::Vdc::SATB_BLOCK, video::SATB),
                    _ => (&second?.vdc, top_huc6270::Vdc::SATB_BLOCK, video::SATB1),
                };
                (*vdc.block(key)?.get(usize::from(word))?, Some(id))
            }
            PceSpace::Palette => (
                *chips
                    .vce
                    .block(top_huc6270::vce::Vce::PALETTE_BLOCK)?
                    .get(usize::from(word))?,
                Some(video::PALETTE),
            ),
            PceSpace::VdcRegisters | PceSpace::VdcRegisters1 => {
                let vdc = if space == PceSpace::VdcRegisters {
                    &chips.vdc
                } else {
                    &second?.vdc
                };
                (vdc.peek_register(u8::try_from(word).ok()?)?, None)
            }
            PceSpace::VpcRegisters if word < 8 && lane == 0 => {
                (u16::from(second?.vpc.read(word.to_le_bytes()[0] + 8)), None)
            }
            _ => return None,
        };
        let value = *value.to_le_bytes().as_slice().get(usize::from(lane))?;
        let storage = id.map(|id| StorageByte {
            id,
            offset: u32::from(word) * 2 + u32::from(lane),
            lane,
        });
        Some(PceVideoByte { value, storage })
    }
}

fn arcade_spaces() -> [PceSpaceInfo; 2] {
    [
        PceSpaceInfo {
            id: PceSpace::ArcadeRam,
            name: "Arcade Card RAM",
            len: u32::try_from(arcade::RAM_LEN).unwrap_or_default(),
            writable: true,
        },
        PceSpaceInfo {
            id: PceSpace::ArcadePorts,
            name: "Arcade Card ports",
            len: arcade::REGISTERS_LEN,
            writable: true,
        },
    ]
}

fn video_space(id: PceSpace, name: &'static str, words: usize) -> PceSpaceInfo {
    PceSpaceInfo {
        id,
        name,
        len: u32::try_from(words).unwrap_or_default(),
        writable: false,
    }
}

/// Native video raster and prediction for a debugger snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceRasterView {
    pub field: u64,
    pub field_start: u64,
    pub field_end: u64,
    pub beam: Beam,
    pub frame_lines: u16,
    pub divider: u8,
    /// Burst mode is latched.
    pub burst: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceVideoByte {
    pub value: u8,
    pub storage: Option<StorageByte>,
}

/// The SuperGrafx VPC registers and full-line position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PceVpcView {
    pub widths: [u16; 2],
    pub priority: [u8; 2],
    /// Zero-based index of the VDC receiving ST0, ST1 and ST2.
    pub st_target: u8,
    /// Full-line VCE dot coordinate of the next sample.
    pub next_x: u16,
}

/// Loaded VDC register state, BAT/pattern memory, SATB and VCE palette.
pub struct PceVideoView<'a> {
    pub registers: [u16; 32],
    pub selected: u8,
    pub status: u8,
    pub vce_control: u8,
    pub palette_address: u16,
    pub vram: &'a [u16],
    pub satb: &'a [u16],
    pub palette: &'a [u16],
    pub raster: PceRasterView,
}

impl PceVideoView<'_> {
    /// Programmed BAT geometry in tiles.
    #[must_use]
    pub fn bat_size(&self) -> (u16, u16) {
        let mwr = self.registers[9];
        (
            [32, 64, 128, 128][usize::from((mwr >> 4) & 3)],
            if mwr & 0x40 == 0 { 32 } else { 64 },
        )
    }

    /// BAT tile number and palette in programmed table coordinates.
    #[must_use]
    pub fn bat_entry(&self, x: u16, y: u16) -> Option<(u16, u8)> {
        let (width, height) = self.bat_size();
        if x >= width || y >= height {
            return None;
        }
        let word = *self.vram.get(usize::from(y * width + x))?;
        Some((word & 0x0fff, word.to_be_bytes()[0] >> 4))
    }

    /// Decode one raw four-plane BG tile row into eight color indices.
    #[must_use]
    pub fn tile_row(&self, tile: u16, row: u8) -> Option<[u8; 8]> {
        if row >= 8 {
            return None;
        }
        let offset = usize::from(tile) * 16 + usize::from(row);
        let [p0, p1] = self.vram.get(offset)?.to_le_bytes();
        let [p2, p3] = self.vram.get(offset + 8)?.to_le_bytes();
        Some(core::array::from_fn(|x| {
            let shift = 7 - x;
            ((p0 >> shift) & 1)
                | (((p1 >> shift) & 1) << 1)
                | (((p2 >> shift) & 1) << 2)
                | (((p3 >> shift) & 1) << 3)
        }))
    }

    /// Native SATB words for one entry in evaluation order.
    #[must_use]
    pub fn sprite_entry(&self, index: u8) -> Option<[u16; 4]> {
        let start = usize::from(index) * 4;
        self.satb.get(start..start + 4)?.try_into().ok()
    }
}

impl System<Pce> {
    /// Configure an optional listening mix. Bit n keeps PSG channel n audible.
    pub fn pce_listen(&mut self, audible: u8) {
        let cut = self.cut().edge;
        self.machine.sys.devices.sound.listen(audible & 0x3f, cut);
    }

    /// Keep debugger output on the retained timeline across a provisional run.
    pub fn pce_without_debug_output<R>(&mut self, run: impl FnOnce(&mut Self) -> R) -> R {
        let devices = &mut self.machine.sys.devices;
        let listening = devices.sound.listening.take();
        let history = if let super::expansion::Expansion::Cd(cd) = &mut devices.expansion {
            Some(core::mem::take(&mut cd.drive.debug))
        } else {
            None
        };
        let result = run(self);
        let devices = &mut self.machine.sys.devices;
        devices.sound.listening = listening;
        if let (Some(history), super::expansion::Expansion::Cd(cd)) =
            (history, &mut devices.expansion)
        {
            cd.drive.debug = history;
        }
        result
    }

    /// Start or stop bounded CD phase and sector history at this cut.
    pub fn pce_trace_cd(&mut self, enabled: bool) -> bool {
        let cut = self.cut().edge;
        let super::expansion::Expansion::Cd(cd) = &mut self.machine.sys.devices.expansion else {
            return false;
        };
        if enabled {
            cd.drive.debug.trace.get_or_insert_with(Default::default);
            cd.drive.trace_phase(cut);
        } else {
            cd.drive.debug.trace = None;
        }
        true
    }

    #[must_use]
    pub fn pce_cd_tracing(&self) -> bool {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .is_some_and(|cd| cd.drive.debug.trace.is_some())
    }

    #[must_use]
    pub fn pce_cd_transfer(&self) -> Option<super::cd::TransferView> {
        Some(
            self.machine
                .sys
                .devices
                .expansion
                .installed_cd()?
                .drive
                .transfer(),
        )
    }

    #[must_use]
    pub fn pce_cd_toc(&self) -> Option<&crate::CdToc> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()?
            .drive
            .disc()
    }

    #[must_use]
    pub fn pce_fader(&self) -> (u8, u64) {
        self.machine.sys.devices.sound.mixer().fader_view()
    }

    pub fn pce_cd_phases(&self) -> impl Iterator<Item = &super::cd::PhaseRecord> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .and_then(|cd| cd.drive.debug.trace.as_deref())
            .into_iter()
            .flat_map(|trace| trace.phases.iter())
    }

    pub fn pce_cd_sectors(&self) -> impl Iterator<Item = &super::cd::SectorRecord> {
        self.machine
            .sys
            .devices
            .expansion
            .installed_cd()
            .and_then(|cd| cd.drive.debug.trace.as_deref())
            .into_iter()
            .flat_map(|trace| trace.sectors.iter())
    }

    /// Read the Arcade Card port aperture without committing address increments.
    #[must_use]
    pub fn pce_arcade_port(&self, offset: u32) -> Option<Read> {
        if offset >= arcade::REGISTERS_LEN {
            return None;
        }
        let card = self
            .machine
            .sys
            .devices
            .expansion
            .installed_cd()?
            .arcade
            .as_ref()?;
        Some(
            card.peek(arcade::REGISTERS + offset)
                .map_or(PortRead::OPEN.value, |port| PortRead::from(port).value),
        )
    }
}
