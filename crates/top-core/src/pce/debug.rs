// SPDX-License-Identifier: MPL-2.0
//! Side-effect-free CPU and storage inspection for the PC Engine board.

use top_bus::pce_observe::StorageByte;
use top_huc6280::{Access, Cpu, Io, Lines, Phase, Read, Registers, Snapshot, Speed, translate};
use top_hucpsg::ChannelView;
use top_state::{Pod, Put};

use super::{Pce, PceSpace, decode::PortRead};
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
    fn new(cpu: &Cpu, lines: Lines) -> Self {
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
            registers: cpu.registers(),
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

    /// The stable core spaces for this installed topology.
    #[must_use]
    pub fn pce_spaces(&self) -> [PceSpaceInfo; 9] {
        let size = u32::try_from(self.machine.sys.devices.card.bytes().len()).unwrap_or_default();
        [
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
                len: 0x2000,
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
                len: 12,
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
        ]
    }
}
