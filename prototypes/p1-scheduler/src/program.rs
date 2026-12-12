// SPDX-License-Identifier: MPL-2.0
//! Synthetic master programs. Generators are pure functions of a seed.
//!
//! A "instruction" in this prototype is four consecutive actions (`ip % 4`).
//! The scheduler stops before every action, so a snapshot between two of them
//! is a mid-instruction suspend. That is the resumability the reviews ask
//! for; there is no pipeline.

use crate::ids::{BusId, MasterId, ResourceId};
use crate::tables::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Private = 0,
    Bus = 1,
    Sample = 2,
    Done = 3,
}

impl Kind {
    fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::Private,
            1 => Self::Bus,
            2 => Self::Sample,
            3 => Self::Done,
            _ => return None,
        })
    }
}

/// One scheduled action. Line writes use `-1` for "leave", `0`/`1` for set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub kind: Kind,
    pub resources: [ResourceId; 4],
    pub nres: u8,
    pub bus_md: bool,
    pub bus_sdram: bool,
    pub bus_cd: bool,
    pub clocks: u16,
    pub addr: u32,
    pub data: u32,
    pub write: bool,
    pub arm_dma: u16,
    pub busreq_z80: i8,
    pub busreq_sub: i8,
    pub sh2m_irq: i8,
    pub sh2s_irq: i8,
}

impl Action {
    fn empty(kind: Kind) -> Self {
        Self {
            kind,
            resources: [ResourceId::MdBus; 4],
            nres: 0,
            bus_md: false,
            bus_sdram: false,
            bus_cd: false,
            clocks: 1,
            addr: 0,
            data: 0,
            write: false,
            arm_dma: 0,
            busreq_z80: -1,
            busreq_sub: -1,
            sh2m_irq: -1,
            sh2s_irq: -1,
        }
    }

    pub fn done() -> Self {
        let mut a = Self::empty(Kind::Done);
        a.clocks = 0;
        a
    }

    pub fn is_private(self) -> bool {
        self.kind == Kind::Private
    }

    pub fn touch(mut self, r: ResourceId) -> Self {
        if self.nres < 4 {
            self.resources[self.nres as usize] = r;
            self.nres += 1;
        }
        self
    }

    #[inline(always)]
    pub fn primary(self) -> ResourceId {
        for i in 0..self.nres as usize {
            if matches!(
                self.resources[i],
                ResourceId::MdBus | ResourceId::SdramBus | ResourceId::WordRam
            ) {
                return self.resources[i];
            }
        }
        if self.nres > 0 {
            self.resources[0]
        } else {
            ResourceId::Global
        }
    }

    pub fn buses(self) -> impl Iterator<Item = BusId> {
        [
            self.bus_md.then_some(BusId::Md),
            self.bus_sdram.then_some(BusId::Sdram),
            self.bus_cd.then_some(BusId::Cd),
        ]
        .into_iter()
        .flatten()
    }

    pub fn m68k_bus(addr: u32, data: u32) -> Self {
        Self::empty(Kind::Bus)
            .touch(ResourceId::MdBus)
            .with_bus_md()
            .clocks(M68K_BUS_CLOCKS)
            .mem(addr, data, true)
    }

    pub fn m68k_ga(addr: u32, data: u32) -> Self {
        Self::m68k_bus(addr, data).touch(ResourceId::GaRegs)
    }

    pub fn m68k_word(addr: u32, data: u32) -> Self {
        // Holds the 68000 bus and the CD/Word-RAM bus for one 68000 cycle.
        Self::m68k_bus(addr, data)
            .touch(ResourceId::WordRam)
            .touch(ResourceId::GaRegs)
            .with_bus_cd()
    }

    pub fn z80_internal(data: u32) -> Self {
        Self::empty(Kind::Sample)
            .touch(ResourceId::Z80Lines)
            .clocks(Z80_INTERNAL_CLOCKS)
            .mem(0, data, false)
    }

    pub fn z80_banked(addr: u32, data: u32) -> Self {
        Self::empty(Kind::Bus)
            .touch(ResourceId::MdBus)
            .touch(ResourceId::Z80Lines)
            .with_bus_md()
            .clocks(Z80_BANKED_CLOCKS)
            .mem(addr, data, false)
    }

    pub fn sh2_hit() -> Self {
        Self::empty(Kind::Private).clocks(SH2_HIT_CLOCKS)
    }

    pub fn sh2_sample(id: MasterId) -> Self {
        let line = if id == MasterId::Sh2S {
            ResourceId::Sh2SLines
        } else {
            ResourceId::Sh2MLines
        };
        Self::empty(Kind::Sample).touch(line).clocks(SAMPLE_CLOCKS)
    }

    pub fn sh2_miss(id: MasterId, addr: u32) -> Self {
        let line = if id == MasterId::Sh2S {
            ResourceId::Sh2SLines
        } else {
            ResourceId::Sh2MLines
        };
        Self::empty(Kind::Bus)
            .touch(ResourceId::SdramBus)
            .touch(line)
            .with_bus_sdram()
            .clocks(SH2_READ_CLOCKS)
            .mem(addr, 0, false)
    }

    pub fn sh2_write(id: MasterId, addr: u32, data: u32) -> Self {
        let mut a = Self::sh2_miss(id, addr);
        a.clocks = SH2_WRITE_CLOCKS;
        a.write = true;
        a.data = data;
        a
    }

    pub fn sub_local() -> Self {
        Self::empty(Kind::Private).clocks(SUB_BUS_CLOCKS)
    }

    pub fn sub_sample() -> Self {
        Self::empty(Kind::Sample)
            .touch(ResourceId::SubLines)
            .clocks(SAMPLE_CLOCKS)
    }

    pub fn sub_word(addr: u32, data: u32) -> Self {
        Self::empty(Kind::Bus)
            .touch(ResourceId::WordRam)
            .with_bus_cd()
            .clocks(SUB_BUS_CLOCKS)
            .mem(addr, data, true)
    }

    pub fn sub_ga() -> Self {
        // Register touch with no bus hold, so two domains can tie on GaRegs.
        Self::empty(Kind::Sample)
            .touch(ResourceId::GaRegs)
            .clocks(SAMPLE_CLOCKS)
    }

    pub fn dma_beat() -> Self {
        Self::empty(Kind::Bus)
            .touch(ResourceId::MdBus)
            .with_bus_md()
            .clocks(DMA_BEAT_CLOCKS)
    }

    fn with_bus_md(mut self) -> Self {
        self.bus_md = true;
        self.kind = Kind::Bus;
        self
    }

    fn with_bus_sdram(mut self) -> Self {
        self.bus_sdram = true;
        self.kind = Kind::Bus;
        self
    }

    fn with_bus_cd(mut self) -> Self {
        self.bus_cd = true;
        self
    }

    fn clocks(mut self, c: u16) -> Self {
        self.clocks = c;
        self
    }

    fn mem(mut self, addr: u32, data: u32, write: bool) -> Self {
        self.addr = addr;
        self.data = data;
        self.write = write;
        self
    }

    pub fn arm_dma(mut self, beats: u16) -> Self {
        self.arm_dma = beats;
        self
    }

    pub fn busreq_z80(mut self, v: bool) -> Self {
        self.busreq_z80 = if v { 1 } else { 0 };
        if !self.resources().any(|r| r == ResourceId::Z80Lines) {
            self = self.touch(ResourceId::Z80Lines);
        }
        self
    }

    pub fn busreq_sub(mut self, v: bool) -> Self {
        self.busreq_sub = if v { 1 } else { 0 };
        if !self.resources().any(|r| r == ResourceId::SubLines) {
            self = self.touch(ResourceId::SubLines);
        }
        self
    }

    pub fn sh2m_irq(mut self, v: bool) -> Self {
        self.sh2m_irq = if v { 1 } else { 0 };
        self
    }

    pub fn sh2s_irq(mut self, v: bool) -> Self {
        self.sh2s_irq = if v { 1 } else { 0 };
        self
    }

    pub fn with_clocks(mut self, clocks: u16) -> Self {
        self.clocks = clocks;
        self
    }

    pub fn resources(&self) -> impl Iterator<Item = ResourceId> + '_ {
        self.resources.into_iter().take(self.nres as usize)
    }

    /// Masters that can touch any listed resource, including this action's owner.
    #[inline(always)]
    pub fn peer_mask(self) -> u8 {
        let mut mask = 0u8;
        let n = self.nres as usize;
        let mut i = 0;
        while i < n {
            mask |= crate::ids::touch_mask(self.resources[i]);
            i += 1;
        }
        mask
    }

    pub fn to_bytes(self) -> [u8; 24] {
        let mut b = [0u8; 24];
        b[0] = self.kind as u8;
        b[1] = self.nres;
        for i in 0..4 {
            b[2 + i] = self.resources[i] as u8;
        }
        b[6] = self.bus_md as u8;
        b[7] = self.bus_sdram as u8;
        b[8] = self.bus_cd as u8;
        b[9..11].copy_from_slice(&self.clocks.to_le_bytes());
        b[11..15].copy_from_slice(&self.addr.to_le_bytes());
        b[15..19].copy_from_slice(&self.data.to_le_bytes());
        b[19] = self.write as u8;
        b[20..22].copy_from_slice(&self.arm_dma.to_le_bytes());
        b[22] = self.busreq_z80 as u8;
        b[23] = self.busreq_sub as u8;
        // irq nibbles share no extra room; pack into the high bit of write's neighbours
        // Stored separately by the caller via extra bytes. See `write_action`.
        let _ = self.sh2m_irq;
        b
    }
}

/// Full action blob including IRQ writes (26 bytes).
pub fn write_action(buf: &mut Vec<u8>, a: Action) {
    buf.extend_from_slice(&a.to_bytes());
    buf.push(a.sh2m_irq as u8);
    buf.push(a.sh2s_irq as u8);
}

pub fn read_action(bytes: &[u8]) -> Result<Action, String> {
    if bytes.len() < 26 {
        return Err("short action".into());
    }
    let kind = Kind::from_u8(bytes[0]).ok_or("bad kind")?;
    let nres = bytes[1];
    if nres > 4 {
        return Err("nres".into());
    }
    let mut resources = [ResourceId::MdBus; 4];
    for i in 0..4 {
        resources[i] = ResourceId::from_u8(bytes[2 + i]).ok_or("bad resource")?;
    }
    let clocks = u16::from_le_bytes([bytes[9], bytes[10]]);
    let addr = u32::from_le_bytes(bytes[11..15].try_into().unwrap());
    let data = u32::from_le_bytes(bytes[15..19].try_into().unwrap());
    let arm_dma = u16::from_le_bytes([bytes[20], bytes[21]]);
    Ok(Action {
        kind,
        resources,
        nres,
        bus_md: bytes[6] != 0,
        bus_sdram: bytes[7] != 0,
        bus_cd: bytes[8] != 0,
        clocks,
        addr,
        data,
        write: bytes[19] != 0,
        arm_dma,
        busreq_z80: bytes[22] as i8,
        busreq_sub: bytes[23] as i8,
        sh2m_irq: bytes[24] as i8,
        sh2s_irq: bytes[25] as i8,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    Generated {
        seed: u64,
        len: u64,
    },
    Script(Vec<Action>),
    /// DMA engine, or an absent master. Actions are injected, not rolled.
    Idle,
}

#[derive(Clone, Copy, Debug)]
pub struct Caps {
    pub sh2: bool,
    pub cd: bool,
    pub dma: bool,
}

pub fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

pub fn master_seed(global: u64, id: MasterId) -> u64 {
    let x = splitmix(global ^ (0xA5A5_0000 + id as u64));
    if x == 0 {
        1
    } else {
        x
    }
}

#[inline(always)]
pub fn xs(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

/// One generated action. RNG consumption depends only on `id` and `caps`.
///
/// Not inlined: the match is large, and inlining it into every commit blows
/// the instruction cache of the scheduling loop.
#[inline(never)]
pub fn roll(
    id: MasterId,
    rng: &mut u64,
    caps: Caps,
    z80_br: &mut bool,
    sub_br: &mut bool,
) -> Action {
    let bucket = xs(rng) % 100;
    match id {
        MasterId::M68k => {
            let addr = xs(rng) as u32;
            let data = (xs(rng) as u32) & 0xFFFF;
            let mut a = if caps.cd && bucket < 20 {
                Action::m68k_word(addr, data)
            } else if caps.cd && bucket < 35 {
                Action::m68k_ga(addr, data)
            } else if caps.sh2 && bucket < 55 {
                Action::m68k_bus(addr, data)
                    .touch(ResourceId::Sh2MLines)
                    .sh2m_irq(bucket & 1 == 0)
            } else if caps.sh2 && bucket < 75 {
                Action::m68k_bus(addr, data)
                    .touch(ResourceId::Sh2SLines)
                    .sh2s_irq(true)
            } else {
                Action::m68k_bus(addr, data)
            };
            if caps.dma {
                let gate = xs(rng);
                if gate % 41 == 0 {
                    a.arm_dma = 8;
                }
            }
            let br = xs(rng);
            if br % 29 == 0 {
                a = a.busreq_z80(*z80_br);
                *z80_br = !*z80_br;
            }
            if caps.cd {
                let sbr = xs(rng);
                if sbr % 31 == 0 {
                    a = a.busreq_sub(*sub_br);
                    *sub_br = !*sub_br;
                }
            }
            a
        }
        MasterId::Z80 => {
            let addr = xs(rng) as u32;
            let data = xs(rng) as u32;
            if bucket < 70 {
                Action::z80_internal(data)
            } else {
                Action::z80_banked(addr, data)
            }
        }
        MasterId::Sh2M | MasterId::Sh2S => {
            let addr = (xs(rng) as u32) & 0x0003_FFFF;
            let data = xs(rng) as u32;
            match bucket {
                0..=49 => Action::sh2_hit(),
                50..=69 => Action::sh2_sample(id),
                70..=84 => Action::sh2_miss(id, addr),
                _ => Action::sh2_write(id, addr, data),
            }
        }
        MasterId::Sub => {
            let addr = xs(rng) as u32;
            let data = xs(rng) as u32;
            if bucket < 50 {
                Action::sub_local()
            } else if bucket < 75 {
                Action::sub_sample()
            } else {
                Action::sub_word(addr, data)
            }
        }
        MasterId::Dma => Action::dma_beat(),
    }
}
