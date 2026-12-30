// SPDX-License-Identifier: MPL-2.0
//! Passive samples shared by the cartridge and CD buses. Observed CPU
//! windows are one edge wide. The post-cycle path uses the effect edge.

use top_bus::observe::{NeoDevices, NeoMapping, NeoPcContext, RegisterSample};
use top_lspc::{Lspc, Scalars};
use top_m68000::M68000;
use top_opnb::Opnb;
use top_state::{Pod, Put};
use top_z80::Z80;

/// The running CPU lends its own registers from inside the instruction
/// boundary. Borrow the peer and sound chip without borrowing that CPU.
#[derive(Clone, Copy)]
pub(crate) enum Peer<'a> {
    Main(&'a M68000, &'a Opnb),
    Sound(&'a Z80, &'a Opnb),
}

impl<'a> Peer<'a> {
    pub(crate) fn at_start(self, sample: RegisterSample, usp: u32, ssp: u32) -> Cpus<'a> {
        match self {
            Self::Main(main, chip) => Cpus::with_sound(main, sample, chip),
            Self::Sound(sound, chip) => Cpus {
                main: sample,
                sound: sound.state().regs.sample(),
                usp,
                ssp,
                chip,
            },
        }
    }
}

pub(crate) struct Cpus<'a> {
    main: RegisterSample,
    sound: RegisterSample,
    usp: u32,
    ssp: u32,
    chip: &'a Opnb,
}

impl<'a> Cpus<'a> {
    fn with_sound(main: &M68000, sound: RegisterSample, chip: &'a Opnb) -> Self {
        let regs = main.registers();
        Self {
            main: regs.sample(Some(main.debug_pc() & 0xff_ffff)),
            sound,
            usp: regs.usp,
            ssp: regs.ssp,
            chip,
        }
    }

    pub(crate) fn at_effect(main: &M68000, sound: &Z80, chip: &'a Opnb) -> Self {
        Self::with_sound(main, sound.state().regs.sample(), chip)
    }

    pub(crate) fn context(
        &self,
        video: &Lspc,
        at: u64,
        mailbox: (u8, u8),
        board: NeoMapping,
    ) -> NeoPcContext {
        let controls = video.controls(at);
        let (vram_addr, vram_mod, irq_control) = video_latches(&video.scalars());
        let ym = self.chip.inspect();
        NeoPcContext {
            main: self.main,
            sound: self.sound,
            usp: self.usp,
            ssp: self.ssp,
            board,
            devices: NeoDevices {
                vram_addr,
                vram_mod,
                line: controls.beam.line,
                animation: controls.animation,
                animation_speed: controls.animation_speed,
                irq_control,
                palette_bank: controls.palette_bank,
                ym_bank: ym.selected_bank,
                ym_reg: ym.selected_reg,
                sound_cmd: mailbox.0,
                sound_reply: mailbox.1,
            },
            access: None,
        }
    }
}

// The viewer exposes the beam but the address and written mode are not
// readable ports. Use the chip's existing tagged scalar projection, like
// the PC Engine debugger. No VRAM, guest reads or heap allocation.
// top-lspc/src/lib.rs:1601 (Scalars 1/2/3), raster.rs:50 (Raster 1).
struct Latches {
    bytes: [u8; Scalars::FILE_LEN],
    pos: usize,
}

impl Put for Latches {
    fn put(&mut self, bytes: &[u8]) {
        let end = self.pos + bytes.len();
        self.bytes[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
    }
}

fn video_latches(state: &Scalars) -> (u16, u16, u8) {
    // Each field has a u16 ID, u8 wire type and u32 payload length.
    const HEADER: usize = 7;
    const ADDRESS: usize = HEADER + Scalars::FIELDS[0].len + HEADER;
    const MODULO: usize = ADDRESS + 2 + HEADER;
    const _: () = {
        assert!(Scalars::FIELDS[0].id == 1);
        assert!(Scalars::FIELDS[1].id == 2 && Scalars::FIELDS[1].len == 2);
        assert!(Scalars::FIELDS[2].id == 3 && Scalars::FIELDS[2].len == 2);
    };
    let mut image = Latches {
        bytes: [0; Scalars::FILE_LEN],
        pos: 0,
    };
    state.put_file(&mut image);
    let word = |i: usize| u16::from_be_bytes([image.bytes[i], image.bytes[i + 1]]);
    debug_assert_eq!(word(HEADER), 1);
    debug_assert_eq!(image.bytes[HEADER + 2], u16::WIRE);
    (
        word(ADDRESS),
        word(MODULO),
        image.bytes[2 * HEADER + 1] & 0xf0,
    )
}
