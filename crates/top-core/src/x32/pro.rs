// SPDX-License-Identifier: MPL-2.0
//! Mega `EverDrive` PRO emulator profile (32xcd/ram-carts.md §§2, 4–6).
//! The mapper and the two independent cartridge peripherals share a mount.

mod edio;
mod music;

use alloc::{collections::BTreeSet, sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_bus::{CycleReq, Size};
use top_state::{MemBlock, MemClass, MemId, pod_struct};

pub use edio::{SdFile, VirtualSd};
pub use music::{MusicPack, Track};

const BANK_BYTES: usize = 0x8_0000;
const CAPACITY: usize = 32 * BANK_BYTES;
const IDENTITY_MAP: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
const X: u8 = 8;
const W: u8 = 4;
const L: u8 = 2;
const C: u8 = 1;

/// An FPGA model identified by the mounted configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FpgaModel {
    #[default]
    Ssf,
    IremM92,
}

impl FpgaModel {
    /// Recognize the known M92 bitstream without loading it as an executable.
    #[must_use]
    pub fn from_sha1(sha1: [u8; 20]) -> Self {
        // 32xcd/ram-carts.md §7, observation O.
        const M92: [u8; 20] = [
            0xb9, 0x7c, 0x69, 0xdd, 0xa9, 0x7f, 0xd9, 0x05, 0x12, 0x9e, 0x92, 0x97, 0x8d, 0xaa,
            0x58, 0x8e, 0x20, 0xfe, 0xca, 0x56,
        ];
        if sha1 == M92 {
            Self::IremM92
        } else {
            Self::Ssf
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProLoadError {
    UnsupportedFpga(FpgaModel),
    ProgramTooLarge,
    InvalidSdCard,
    InvalidMusicPack,
}

impl core::fmt::Display for ProLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedFpga(FpgaModel::IremM92) =>
                "This game needs the Irem M92 FPGA core, which Tower does not emulate.",
            Self::UnsupportedFpga(FpgaModel::Ssf) => "Unsupported Mega EverDrive PRO FPGA model.",
            Self::ProgramTooLarge => "The program exceeds the 16 MiB Mega EverDrive PRO capacity.",
            Self::InvalidSdCard => "The Mega EverDrive PRO virtual SD card exceeds its limits or contains invalid paths.",
            Self::InvalidMusicPack => "The Mega EverDrive PRO MD+ pack has invalid tracks or exceeds its size limit.",
        })
    }
}

impl core::error::Error for ProLoadError {}

pub(crate) const PATH: [u8; 4] = *b"XPRO";
pub(crate) const VERSION: u16 = 1;
pub const SD_IDENTITY_FIELD: &str = "Mega EverDrive PRO virtual SD card";

pub(crate) fn cartridge_image(image: &crate::cartridge::Image) -> crate::cartridge::Image {
    crate::cartridge::Image::from_raw(image.bytes()[..image.bytes().len().min(0x80000)].into())
}

pub(crate) fn cart_options(mut options: crate::MdOptions, pal: bool) -> crate::MdOptions {
    options.cartridge_board = Some(top_cart::Board::linear(crate::md::cartridge_ticks_per_ms(
        pal,
    )));
    options
}

/// Battery layout for a prepared PRO board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Battery {
    #[default]
    PerGame,
    Shared(crate::x32cd::ram_cart::PcbSlot),
}

/// Host-prepared board options. Audio and SD files are independent attachments.
#[derive(Clone, Default)]
pub struct Mount {
    pub fpga: FpgaModel,
    pub battery: Battery,
    pub write_protected: bool,
    pub music: Option<MusicPack>,
    pub sd: Option<VirtualSd>,
}

#[derive(Clone, Copy, Default)]
struct Overlap {
    read: Option<Read>,
    burst: Option<Burst>,
}
pod_struct!(Overlap {
    1 => read: Option<Read>, 2 => burst: Option<Burst>,
});

#[derive(Clone, Copy, Default)]
struct Read {
    at: u64,
    physical: u32,
}
pod_struct!(Read { 1 => at: u64, 2 => physical: u32 });

#[derive(Clone, Copy, Default)]
struct Burst {
    start: u64,
    end: u64,
    data: u16,
}
pod_struct!(Burst { 1 => start: u64, 2 => end: u64, 3 => data: u16 });

#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    banks: [u8; 8],
    controls: u8,
    overlap: Overlap,
    music: music::State,
    edio: edio::State,
}
pod_struct!(State {
    1 => banks: [u8; 8], 2 => controls: u8, 3 => overlap: Overlap,
    4 => music: music::State, 5 => edio: edio::State,
});

#[derive(Clone)]
pub(crate) struct Config {
    pub(crate) identity: [u8; 32],
    pub(crate) sd_identity: [u8; 32],
    music: Option<MusicPack>,
    edio: edio::Config,
}

impl State {
    pub(crate) fn valid(&self, config: &Config) -> bool {
        self.banks.iter().all(|&b| b < 32)
            && self.controls < 16
            && self
                .overlap
                .read
                .is_none_or(|r| (r.physical as usize) < CAPACITY && r.physical & 1 == 0)
            && self.overlap.burst.is_none_or(|b| b.start <= b.end)
            && self.music.valid(config.music.as_ref())
            && self.edio.valid(&config.edio)
    }
}

pub(crate) struct Cart {
    pub(crate) state: State,
    pub(crate) config: Config,
    pub(crate) ram: MemBlock,
    pub(crate) sd: MemBlock,
    program: Option<Arc<[u8]>>,
    battery: Battery,
    protected: bool,
    written: BTreeSet<usize>,
    pal: bool,
}

impl Cart {
    pub(crate) fn new(
        mount: Mount,
        program: Option<Arc<[u8]>>,
        battery: &[u8],
        pal: bool,
    ) -> Result<Self, ProLoadError> {
        if mount.fpga != FpgaModel::Ssf {
            return Err(ProLoadError::UnsupportedFpga(mount.fpga));
        }
        if program.as_ref().is_some_and(|p| p.len() > CAPACITY) {
            return Err(ProLoadError::ProgramTooLarge);
        }
        let (edio, sd, edio_state) = edio::prepare(mount.sd)?;
        let mut identity = Sha256::new();
        identity.update(b"32X Mega EverDrive PRO v1");
        identity.update([
            match mount.battery {
                Battery::PerGame => 0,
                Battery::Shared(slot) => slot.number(),
            },
            u8::from(mount.write_protected),
            u8::from(program.is_some()),
        ]);
        if let Some(program) = &program {
            identity.update((program.len() as u64).to_le_bytes());
            identity.update(program);
        }
        if let Some(pack) = &mount.music {
            identity.update([1]);
            identity.update(pack.identity());
        } else {
            identity.update([0]);
        }
        let mut sd_hash = Sha256::new();
        edio.identity(&sd, &mut sd_hash);
        edio_state.identity(&sd, &mut sd_hash);
        let sd_identity: [u8; 32] = sd_hash.finalize().into();
        identity.update(sd_identity);

        let mut cart = Self {
            state: State {
                edio: edio_state,
                ..State::default()
            },
            config: Config {
                identity: identity.finalize().into(),
                sd_identity,
                music: mount.music,
                edio,
            },
            ram: MemBlock::new(
                MemId {
                    path: *b"xpro",
                    key: 1,
                },
                MemClass::Durable,
                CAPACITY,
            ),
            sd,
            program,
            battery: mount.battery,
            protected: mount.write_protected,
            written: BTreeSet::new(),
            pal,
        };
        match cart.battery {
            Battery::PerGame => {
                cart.fill_pattern(CAPACITY);
                cart.stage_program();
                let base = CAPACITY - BANK_BYTES;
                assert!(
                    cart.ram
                        .write(base, &battery[..battery.len().min(BANK_BYTES)])
                );
            }
            Battery::Shared(_) => {
                let prefix = battery.len().min(CAPACITY);
                assert!(cart.ram.write(0, &battery[..prefix]));
                assert!(cart.ram.fill(prefix, CAPACITY - prefix, 0xff));
            }
        }
        cart.reset();
        Ok(cart)
    }

    fn fill_pattern(&mut self, len: usize) {
        let data: Vec<_> = (0..len / 2)
            .flat_map(|i| {
                let index = u16::try_from(i & 0xffff).unwrap();
                0x5a5a_u16
                    .wrapping_add(index.wrapping_mul(0x9e37))
                    .to_be_bytes()
            })
            .collect();
        assert!(self.ram.write(0, &data));
    }

    fn stage_program(&mut self) {
        if let Some(program) = &self.program {
            assert!(self.ram.write(0, &program[..program.len() & !1]));
        }
    }

    pub(crate) fn restore(&mut self, state: &State) {
        self.state = *state;
        self.written.clear();
    }

    pub(crate) fn reset(&mut self) {
        self.state.banks = IDENTITY_MAP;
        self.state.controls = if self.program.is_none() { W | C } else { 0 };
        self.state.overlap = Overlap::default();
        self.state.music.reset();
        if self.program.is_some() && matches!(self.battery, Battery::Shared(_)) {
            self.fill_pattern(30 * BANK_BYTES);
            self.stage_program();
        }
    }

    pub(crate) fn bootable(&self) -> bool {
        self.program.is_some() && self.state.controls & C == 0
    }

    pub(crate) fn battery(&self) -> &[u8] {
        let first = if self.battery == Battery::PerGame {
            CAPACITY - BANK_BYTES
        } else {
            0
        };
        &self.ram.bytes()[first..]
    }

    pub(crate) fn import_battery(&mut self, bytes: &[u8]) -> Result<(), top_cart::CartError> {
        let start = CAPACITY - self.battery().len();
        if bytes.len() != CAPACITY - start {
            return Err(top_cart::CartError::SaveLength);
        }
        assert!(self.ram.write(start, bytes));
        Ok(())
    }

    pub(crate) fn take_written(&mut self) -> BTreeSet<usize> {
        core::mem::take(&mut self.written)
    }

    fn writable(&self) -> bool {
        self.state.controls & W != 0 && !self.protected
    }

    fn index(&self, offset: u32) -> usize {
        let offset = offset as usize & 0x3f_ffff;
        usize::from(self.state.banks[offset / BANK_BYTES]) * BANK_BYTES + offset % BANK_BYTES
    }

    fn write_word(&mut self, index: usize, word: u16) {
        let bytes = word.to_be_bytes();
        if self.ram.bytes()[index..index + 2] != bytes {
            assert!(self.ram.write(index, &bytes));
            let base = CAPACITY - self.battery().len();
            if index >= base {
                self.written.insert((index - base) / top_state::PAGE);
            }
        }
    }

    pub(crate) fn time_write(&mut self, req: &CycleReq) {
        let lo = req.data.to_le_bytes()[0];
        let word = if req.size == Size::Byte {
            u16::from_be_bytes([lo; 2])
        } else {
            u16::try_from(req.data & 0xffff).unwrap()
        };
        match req.addr & !1 {
            0xa1_30d0 => self.state.edio.send(lo, &mut self.sd, &self.config.edio),
            0xa1_30f0 if word & 0x8000 != 0 => {
                self.state.controls = (word >> 11).to_le_bytes()[0] & (X | W | L | C);
                self.state.banks[0] = lo & 31;
            }
            addr @ 0xa1_30f2..=0xa1_30fe if req.strobes().1 => {
                self.state.banks[((addr - 0xa1_30f0) / 2) as usize] = lo & 31;
            }
            _ => {}
        }
    }

    pub(crate) fn time_read(&mut self, addr: u32) -> Option<u16> {
        self.state.edio.read(addr, &self.sd, &self.config.edio)
    }

    pub(crate) fn read(&self, offset: u32, size: Size) -> u32 {
        (0..size as u32).fold(0, |result, byte| {
            let at = offset.wrapping_add(byte);
            let value = self.state.music.read(at & !1).map_or_else(
                || self.ram.bytes()[self.index(at)],
                |word| word.to_be_bytes()[(at & 1) as usize],
            );
            (result << 8) | u32::from(value)
        })
    }

    pub(crate) fn write(&mut self, req: &CycleReq, offset: u32, direct_low: bool) {
        if direct_low && offset < 0x8_0000 && !(0x03_f7f6..=0x03_f7ff).contains(&offset) {
            return;
        }
        if self.config.music.is_some() && req.size == Size::Word {
            self.state
                .music
                .write(offset, u16::try_from(req.data & 0xffff).unwrap());
        }
        if self.writable() {
            let index = self.index(offset);
            if req.size == Size::Byte {
                let old = self.ram.bytes()[index & !1..][..2].try_into().unwrap();
                let mut bytes: [u8; 2] = old;
                bytes[index & 1] = req.data.to_le_bytes()[0];
                self.write_word(index & !1, u16::from_be_bytes(bytes));
            } else {
                self.write_word(index, u16::try_from(req.data & 0xffff).unwrap());
            }
        }
    }

    fn overlap_ticks(&self) -> u64 {
        master_hz(self.pal) / 1_000_000
    }

    pub(crate) fn main_write(&mut self, req: &CycleReq, at: u64) {
        if !self.writable() || (0xa1_3000..=0xa1_30ff).contains(&req.addr) {
            return;
        }
        let interval = self.overlap_ticks();
        let data = if req.size == Size::Byte {
            u16::from_be_bytes([req.data.to_le_bytes()[0]; 2])
        } else {
            u16::try_from(req.data & 0xffff).unwrap()
        };
        let start = self
            .state
            .overlap
            .burst
            .filter(|b| at.abs_diff(b.end) <= interval)
            .map_or(at, |b| b.start.min(at));
        self.state.overlap.burst = Some(Burst {
            start,
            end: at,
            data,
        });
        if let Some(read) = self.state.overlap.read
            && at.abs_diff(read.at) <= interval
        {
            self.write_word(read.physical as usize, data);
        }
    }

    #[cfg(test)]
    pub(crate) fn last_main_write(&self) -> Option<(u64, u16)> {
        self.state.overlap.burst.map(|b| (b.end, b.data))
    }

    pub(crate) fn sh_read(&mut self, offset: u32, size: Size, at: u64) -> u32 {
        let index = self.index(offset) & !1;
        self.state.overlap.read = Some(Read {
            at,
            physical: u32::try_from(index).unwrap(),
        });
        let margin = self.overlap_ticks();
        if let Some(b) = self.state.overlap.burst
            && at >= b.start.saturating_sub(margin)
            && at <= b.end.saturating_add(margin)
        {
            self.write_word(index, b.data);
            return 0;
        }
        self.read(offset, size)
    }

    pub(crate) fn vblank(&mut self, at: u64) {
        if let Some(pack) = &self.config.music {
            self.state.music.vblank(pack, self.pal, at);
        }
    }

    pub(crate) fn pcm(&self, tick: u64) -> [i16; 2] {
        self.config
            .music
            .as_ref()
            .map_or([0; 2], |pack| self.state.music.sample(pack, self.pal, tick))
    }
}

fn master_hz(pal: bool) -> u64 {
    crate::md::ticks_per_second(pal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Board, MdLoadError, MdOptions, S32x, S32xFirmware, System};
    use alloc::{boxed::Box, vec};
    use core::num::NonZeroU64;
    use top_bus::CycleKind;

    fn write(addr: u32, size: Size, data: u32) -> CycleReq {
        CycleReq {
            addr,
            size,
            data,
            kind: CycleKind::Write,
            ..CycleReq::default()
        }
    }

    fn program() -> crate::cartridge::Image {
        let mut bytes = vec![0; 0x400];
        bytes[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
        bytes[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
        bytes[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        crate::cartridge::Image::from_raw(bytes.into())
    }

    fn firmware() -> S32xFirmware {
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master: Box::new([0; 2048]),
            slave: Box::new([0; 1024]),
        }
    }

    // Single-source F, ram-carts.md §§2, 4.
    #[test]
    fn pro_ctrl0_protection_and_all_windows_reset() {
        let program = program();
        let mut cart =
            Cart::new(Mount::default(), Some(program.bytes().into()), &[], false).unwrap();
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        let datum = write(0x20, Size::Word, 0x1234);
        cart.write(&datum, datum.addr, false);
        assert_eq!(cart.read(0x20, Size::Word), 0);
        cart.time_write(&write(0xa1_30f0, Size::Word, 0x201f));
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        cart.time_write(&write(0xa1_30f0, Size::Word, 0xa000));
        cart.write(&datum, datum.addr, true);
        assert_eq!(cart.read(0x20, Size::Word), 0);
        cart.write(&datum, datum.addr, false);
        assert_eq!(cart.read(0x20, Size::Word), 0x1234);
        for window in 1..8_u32 {
            let port = 0xa1_30f0 + 2 * window;
            cart.time_write(&write(port, Size::Byte, 31));
            assert_eq!(
                cart.state.banks[window as usize],
                u8::try_from(window).unwrap()
            );
            cart.time_write(&write(port + 1, Size::Byte, 0));
            assert_eq!(cart.read(window * 0x8_0000 + 0x20, Size::Word), 0x1234);
        }
        cart.time_write(&write(0xa1_30f1, Size::Byte, 0x88));
        assert!(!cart.bootable());
        assert_eq!(cart.state.banks[0], 8);
        cart.reset();
        assert!(cart.bootable());
        assert_eq!(cart.state.banks, IDENTITY_MAP);
        assert_eq!(cart.read(0x20, Size::Word), 0x1234);
        assert!(!cart.writable());
    }

    // Single-source F with the reference 798 open-command decision.
    #[test]
    fn pro_music_accepts_words_only_while_open_and_retains_the_waiter() {
        let pack = MusicPack::new(vec![
            Track {
                number: 1,
                samples: Box::default(),
            },
            Track {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            Track {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut cart = Cart::new(
            Mount {
                music: Some(pack),
                ..Mount::default()
            },
            None,
            &[],
            false,
        )
        .unwrap();
        for (addr, size, value) in [
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Byte, 0xcd),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0xcd54),
            (0x03_f7fe, Size::Word, 0x1102),
            (0x03_f7fe, Size::Word, 0x1300),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0),
            (0x03_f7fe, Size::Word, 0x1103),
            (0x03_f7fa, Size::Word, 0xcd54),
        ] {
            cart.write(&write(addr, size, value), addr, false);
        }
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(0);
        assert_eq!(cart.pcm(0), [111, -111]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0xffff);
        cart.vblank(10_000_000);
        assert_eq!(cart.pcm(10_000_000), [0; 2]);
        assert_eq!(cart.read(0x03_f7fe, Size::Word), 0);
        cart.write(&write(0x03_f7fe, Size::Word, 0x1400), 0x03_f7fe, false);
        cart.vblank(20_000_000);
        assert_eq!(cart.pcm(20_000_000), [111, -111]);
    }

    #[test]
    fn pro_m92_has_a_typed_launch_refusal() {
        let model = FpgaModel::from_sha1([
            0xb9, 0x7c, 0x69, 0xdd, 0xa9, 0x7f, 0xd9, 0x05, 0x12, 0x9e, 0x92, 0x97, 0x8d, 0xaa,
            0x58, 0x8e, 0x20, 0xfe, 0xca, 0x56,
        ]);
        let result = System::<S32x>::load_pro_cartridge(
            Board::EARLY_NTSC,
            &program(),
            Box::default(),
            MdOptions::default(),
            firmware(),
            NonZeroU64::MIN,
            Mount {
                fpga: model,
                ..Mount::default()
            },
            &[],
        );
        assert_eq!(
            result.err(),
            Some(MdLoadError::MegaEverDrivePro(
                ProLoadError::UnsupportedFpga(FpgaModel::IremM92)
            ))
        );
    }

    fn edio_send(cart: &mut Cart, bytes: &[u8]) {
        for &byte in bytes {
            cart.time_write(&write(0xa1_30d1, Size::Byte, u32::from(byte)));
        }
    }

    fn finish_edio_test_write(cart: &mut Cart) {
        assert_eq!(cart.time_read(0xa1_30d2), Some(1));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        edio_send(cart, &[0x33]);
        edio_send(cart, &[0x2b, 0xd4, 0xcf, !0xcf, 0, 0, 3, 0xff]);
        edio_send(cart, &[0x2b, 0xd4, 0xca, !0xca, 0, 0, 0, 2]);
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0x2222));
        assert_eq!(cart.time_read(0xa1_30d0), Some(0x3333));
    }

    #[test]
    fn pro_timer_and_mapper_survive_positional_slot_and_file() {
        let build = || {
            System::<S32x>::load_pro_cartridge(
                Board::EARLY_NTSC,
                &program(),
                Box::default(),
                MdOptions::default(),
                firmware(),
                NonZeroU64::MIN,
                Mount {
                    sd: Some(VirtualSd {
                        capacity: 1025,
                        rom_path: "/SHFX.32X".into(),
                        files: Vec::new(),
                    }),
                    ..Mount::default()
                },
                &[],
            )
            .unwrap()
        };
        let mut system = build();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(0));
        assert_eq!(cart.time_read(0xa1_30d7), Some(1));
        cart.time_write(&write(0xa1_30f2, Size::Word, 31));
        edio_send(cart, b"\x2b\xd4\xc9\x36\x06\x00\x04save");
        edio_send(cart, &[0x2b, 0xd4, 0xcc, !0xcc, 0, 0, 4, 1]);
        assert_eq!(cart.time_read(0xa1_30d0), Some(0));
        edio_send(cart, &[0x22; 1024]);

        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        let mut positional = vec![0; system.positional_len()];
        let mut scratch = system.state_scratch();
        system.encode(&mut positional, &mut scratch).unwrap();
        let mut tools = system.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let len = system.save_file(&mut bytes, &mut tools).unwrap();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        cart.time_write(&write(0xa1_30f2, Size::Word, 1));
        system.load(&mut slot).unwrap();
        let cart = system.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);

        let mut other = build();
        let mut tools = other.file_tools(0).unwrap();
        other.load_file(&bytes[..len], &mut tools).unwrap();
        let cart = other.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);
        other.decode(&positional, &mut scratch).unwrap();
        let cart = other.machine.sys.m.board.pro_mut().unwrap();
        assert_eq!(cart.time_read(0xa1_30d6), Some(2));
        assert_eq!(cart.state.banks[1], 31);
        finish_edio_test_write(cart);
    }
    #[test]
    #[ignore = "build the authored PRO fixture first"]
    fn pro_authored_ssf_and_mdplus_fixture() {
        extern crate std;
        let path = std::env::var_os("TOP_PRO_FIXTURE").expect("path to the authored pro.32x");
        let bytes = std::fs::read(path).unwrap();
        let music = MusicPack::new(vec![
            Track {
                number: 2,
                samples: vec![[111, -111]; 1000].into(),
            },
            Track {
                number: 3,
                samples: vec![[222, -222]; 1000].into(),
            },
        ])
        .unwrap();
        let mut system = System::<S32x>::load_pro_cartridge(
            Board::EARLY_NTSC,
            &crate::cartridge::Image::from_raw(bytes.into()),
            Box::default(),
            MdOptions::default(),
            firmware(),
            NonZeroU64::MIN,
            Mount {
                music: Some(music),
                ..Mount::default()
            },
            &[],
        )
        .unwrap();
        let mut slot = system.slot();
        let end = crate::Time::md(12_000_000);
        assert_eq!(
            system.run_until(&mut crate::Play, end, &mut slot),
            crate::RunOutcome::Reached(end)
        );
        assert_eq!(
            &system.machine.sys.m.board.work_ram()[0x100..0x104],
            b"PASS"
        );
    }
}
