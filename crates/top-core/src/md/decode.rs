// SPDX-License-Identifier: MPL-2.0
use top_bus::{CycleKind, CycleReq, Size};
use top_state::{Get, Pod, Put, StateError};

use super::{MAIN, Resource, SOUND};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Target {
    Open,
    Float,
    Cartridge,
    TmssRom,
    WorkRam,
    SoundRam,
    Ym,
    Bank,
    SoundFloat,
    Version,
    Io,
    MemoryMode,
    BusRequest,
    Reset,
    Signature,
    BootSelect,
    VdpData,
    VdpStatus,
    VdpCounter,
    VdpDebug,
    Psg,
    Autovector,
    ResetPin,
    Svp,
    PbcMedia,
    PbcUpper,
    PbcUnclaimed,
    PbcMemoryControl,
    PbcPinControl,
    PbcVCounter,
    PbcHCounter,
    PbcPsg,
    PbcVdpData,
    PbcVdpStatus,
    PbcVdpControl,
    PbcPadA,
    PbcPadB,
}

impl Target {
    pub(super) const NATIVE: [Self; 24] = [
        Self::Open,
        Self::Float,
        Self::Cartridge,
        Self::TmssRom,
        Self::WorkRam,
        Self::SoundRam,
        Self::Ym,
        Self::Bank,
        Self::SoundFloat,
        Self::Version,
        Self::Io,
        Self::MemoryMode,
        Self::BusRequest,
        Self::Reset,
        Self::Signature,
        Self::BootSelect,
        Self::VdpData,
        Self::VdpStatus,
        Self::VdpCounter,
        Self::VdpDebug,
        Self::Psg,
        Self::Autovector,
        Self::ResetPin,
        Self::Svp,
    ];
    const PBC: [Self; 13] = [
        Self::PbcMedia,
        Self::PbcUpper,
        Self::PbcUnclaimed,
        Self::PbcMemoryControl,
        Self::PbcPinControl,
        Self::PbcVCounter,
        Self::PbcHCounter,
        Self::PbcPsg,
        Self::PbcVdpData,
        Self::PbcVdpStatus,
        Self::PbcVdpControl,
        Self::PbcPadA,
        Self::PbcPadB,
    ];

    pub const fn is_pbc(self) -> bool {
        self as usize >= Self::NATIVE.len()
    }

    pub const fn is_pbc_board(self) -> bool {
        matches!(
            self,
            Self::PbcMedia | Self::PbcUpper | Self::PbcMemoryControl | Self::PbcUnclaimed
        )
    }

    pub fn describe_pbc<W: Put>(w: &mut W) {
        for target in Self::PBC {
            target.put(w);
        }
    }
}

const _: () = {
    let mut i = 0;
    while i < Target::NATIVE.len() {
        assert!(Target::NATIVE[i] as usize == i);
        i += 1;
    }
    let mut j = 0;
    while j < Target::PBC.len() {
        assert!(Target::PBC[j] as usize == i + j);
        j += 1;
    }
};

const TARGET_ENUM_WIRE_KIND: u8 = <CycleKind as Pod>::WIRE;

impl Pod for Target {
    const WIRE: u8 = TARGET_ENUM_WIRE_KIND;
    const WIRE_LEN: usize = u8::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        (*self as u8).put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        let [value] = r.get()?;
        let i = usize::from(value);
        *self = if i < Self::NATIVE.len() {
            Self::NATIVE[i]
        } else {
            *Self::PBC
                .as_slice()
                .get(i - Self::NATIVE.len())
                .ok_or(StateError::InvalidScalar)?
        };
        Ok(())
    }

    fn describe<W: Put>(w: &mut W) {
        // The native transaction schema is frozen. PBC has its own layout
        // discriminator and validates its routes against the PBC decoder.
        w.put(b"enum(");
        u8::describe(w);
        for target in Self::NATIVE {
            target.put(w);
        }
        w.put(b")");
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Route {
    pub target: Target,
    pub address: u32,
    pub buses: u8,
}

impl Route {
    pub const fn uses(self, resource: Resource) -> bool {
        self.buses & resource.bit() != 0
    }
}

/// Compatibility-mode selects are made in the host ASIC. Keep the full
/// address on the route and in the receipt, even for an aliased I/O port.
pub(super) fn pbc_sound(req: &CycleReq) -> Route {
    let [port, ..] = req.addr.to_le_bytes();
    let odd = port & 1 != 0;
    let target = match req.kind {
        CycleKind::IoRead => match (port, odd) {
            (0x40..=0x7f, false) => Target::PbcVCounter,
            (0x40..=0x7f, true) => Target::PbcHCounter,
            (0x80..=0xbf, false) => Target::PbcVdpData,
            (0x80..=0xbf, true) => Target::PbcVdpStatus,
            (0xc0 | 0xdc, _) => Target::PbcPadA,
            (0xc1 | 0xdd, _) => Target::PbcPadB,
            _ => Target::PbcUnclaimed,
        },
        CycleKind::IoWrite => match (port, odd) {
            (0x00..=0x3f, false) => Target::PbcMemoryControl,
            (0x00..=0x3f, true) => Target::PbcPinControl,
            (0x40..=0x7f, _) => Target::PbcPsg,
            (0x80..=0xbf, false) => Target::PbcVdpData,
            (0x80..=0xbf, true) => Target::PbcVdpControl,
            _ => Target::PbcUnclaimed,
        },
        CycleKind::Iack => Target::PbcUnclaimed,
        _ if req.addr & 0xffff >= 0xc000 => Target::PbcUpper,
        _ => Target::PbcMedia,
    };
    Route {
        target,
        address: req.addr & 0xffff,
        buses: Resource::Sound.bit(),
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent board selects.
pub(super) struct Map {
    pub bank: u16,
    pub sound_accessible: bool,
    pub tmss: bool,
    pub internal_boot: bool,
    pub unlocked: bool,
}

impl Map {
    pub fn route(&self, req: &CycleReq) -> Route {
        let address = req.addr & 0xff_ffff;
        if req.master == SOUND {
            return self.sound(req, address & 0xffff);
        }
        if matches!(req.kind, CycleKind::Pin) {
            return Route {
                target: Target::ResetPin,
                address,
                buses: 0,
            };
        }
        if matches!(req.kind, CycleKind::Iack) {
            return Route {
                target: Target::Autovector,
                address,
                buses: Resource::Main.bit(),
            };
        }
        if self.sound_accessible && (0xa0_0000..=0xa0_ffff).contains(&address) {
            let offset = address & 0x7fff;
            return Route {
                address: offset,
                target: if offset >= 0x7f00 {
                    Target::Open
                } else {
                    local_sound(offset)
                },
                buses: Resource::Sound.bit(),
            };
        }
        Route {
            target: self.main(req, address),
            address,
            buses: Resource::Main.bit(),
        }
    }

    fn sound(&self, req: &CycleReq, address: u32) -> Route {
        let external = match address {
            _ if matches!(
                req.kind,
                CycleKind::IoRead | CycleKind::IoWrite | CycleKind::Iack
            ) =>
            {
                return Route {
                    target: Target::SoundFloat,
                    address,
                    buses: Resource::Sound.bit(),
                };
            }
            0x7f00..=0x7f1f => 0xc0_0000 | (address & 0x1f),
            0x8000..=0xffff => (u32::from(self.bank) << 15) | (address & 0x7fff),
            _ => {
                return Route {
                    target: local_sound(address),
                    address,
                    buses: Resource::Sound.bit(),
                };
            }
        };
        let target = match external {
            0xc0_0010..=0xc0_0017 if address < 0x8000 && !req.kind.is_write() => Target::SoundFloat,
            0xa0_0000..=0xa0_ffff => Target::Open,
            0xe0_0000..=0xff_ffff if !req.kind.is_write() => Target::SoundFloat,
            _ => self.main(req, external),
        };
        Route {
            target,
            address: external,
            buses: Resource::Main.bit() | Resource::Sound.bit(),
        }
    }

    fn main(&self, req: &CycleReq, address: u32) -> Target {
        match address {
            0..=0x3f_ffff if self.internal_boot => Target::TmssRom,
            0..=0x3f_ffff => Target::Cartridge,
            0x40_0000..=0x7f_ffff
            | 0xa0_0000..=0xa0_ffff
            | 0xa1_0020..=0xa1_00ff
            | 0xa1_1300..=0xa1_13ff
            | 0xa1_2000..=0xa1_20ff
            | 0xa1_3000..=0xa1_30ff => Target::Float,
            0xa1_0000..=0xa1_0001 => Target::Version,
            0xa1_0002..=0xa1_001f => Target::Io,
            0xa1_1000..=0xa1_10ff => Target::MemoryMode,
            0xa1_1100..=0xa1_11ff => Target::BusRequest,
            0xa1_1200..=0xa1_12ff => Target::Reset,
            0xa1_4000 | 0xa1_4002 if self.tmss && req.size == Size::Word => Target::Signature,
            0xa1_4100..=0xa1_4101 if self.tmss && lower(req, address) => Target::BootSelect,
            0xc0_0000..=0xdf_ffff if self.unlocked && selects_vdp(address) => {
                vdp_port(req, address)
            }
            0xe0_0000..=0xff_ffff => Target::WorkRam,
            _ => Target::Open,
        }
    }
}

pub(super) const fn selects_vdp(address: u32) -> bool {
    address & 0xe7_00e0 == 0xc0_0000
}

/// Subdecode after the VDP aperture has been selected.
pub(super) fn vdp_port(req: &CycleReq, address: u32) -> Target {
    match (address & 0x1f, req.kind.is_write()) {
        (0..=3, _) => Target::VdpData,
        (4..=7, _) => Target::VdpStatus,
        (8..=15, false) => Target::VdpCounter,
        (16..=23, true) if lower(req, address) => Target::Psg,
        (24..=31, false) | (16..=23, true) => Target::Float,
        (24..=31, true) => Target::VdpDebug,
        _ => Target::Open,
    }
}

pub(super) fn sound_data_port(address: u32) -> bool {
    matches!(local_sound(address & 0x7fff), Target::SoundRam | Target::Ym)
}

fn local_sound(address: u32) -> Target {
    match address {
        0..=0x3fff => Target::SoundRam,
        0x4000..=0x5fff => Target::Ym,
        0x6000..=0x60ff => Target::Bank,
        _ => Target::SoundFloat,
    }
}

pub(super) fn upper(req: &CycleReq, addr: u32) -> bool {
    req.size != Size::Byte || addr & 1 == 0
}

pub(super) fn lower(req: &CycleReq, addr: u32) -> bool {
    req.size != Size::Byte || addr & 1 != 0
}

pub(super) fn bus_word(req: &CycleReq) -> u16 {
    let [low, high, ..] = req.data.to_le_bytes();
    u16::from_le_bytes([low, if req.size == Size::Byte { low } else { high }])
}

pub(super) const fn byte_value(req: &CycleReq) -> u8 {
    let [low, high, ..] = req.data.to_le_bytes();
    if matches!(req.size, Size::Byte) || req.master != MAIN {
        low
    } else {
        high
    }
}
