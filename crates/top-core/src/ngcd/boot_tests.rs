// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::{CdMedia, CdSector, CdTrack, TableKind};

#[path = "../../../../testroms/ngcd/boot_volume.rs"]
mod volume;
use volume::{BLOCK, BLOCKS, FIX, IPL, PCM, PRG, PVD, ROOT, SPR, Z80, boot_volume};

const SCRATCH: u32 = 0x4000;
const IPL_RAM: u32 = 0x4800;
const UPLOAD: u32 = 0xe0_0000;
const AR: u32 = 0xff_0101;
const REG: u32 = 0xff_0103;

fn immediate(code: &mut Vec<u16>, opcode: u16, value: u16, addr: u32) {
    let [a, b, c, d] = addr.to_be_bytes();
    code.extend_from_slice(&[
        opcode,
        value,
        u16::from_be_bytes([a, b]),
        u16::from_be_bytes([c, d]),
    ]);
}

fn byte(code: &mut Vec<u16>, addr: u32, value: u8) {
    immediate(code, 0x13fc, u16::from(value), addr);
}

fn word(code: &mut Vec<u16>, addr: u32, value: u16) {
    immediate(code, 0x33fc, value, addr);
}

fn long(code: &mut Vec<u16>, addr: u32, value: u32) {
    let [a, b, c, d] = value.to_be_bytes();
    word(code, addr, u16::from_be_bytes([a, b]));
    word(code, addr + 2, u16::from_be_bytes([c, d]));
}

fn check_word(code: &mut Vec<u16>, addr: u32, word: u16) {
    immediate(code, 0x0c79, word, addr); // CMPI.W
    code.extend_from_slice(&[0x6702, 0x60fe]); // BEQ.S +2; BRA.S self on mismatch
}

fn read_sector(code: &mut Vec<u16>, mode: u16, destination: u32) {
    byte(code, AR, 1);
    immediate(code, 0x0839, 5, REG); // BTST #5, IFSTAT
    code.push(0x66ee); // Wait for active-low /DECI, including re-selecting IFSTAT.
    byte(code, AR, 15);
    code.extend_from_slice(&[0x4a39, 0xff, 0x0103]); // STAT3 acknowledges /DECI.
    byte(code, AR, 8);
    code.extend_from_slice(&[
        0x7000, 0x7200, // MOVEQ #0,D0/D1
        0x1039, 0xff, 0x0103, // MOVE.B PTL,D0
        0x1239, 0xff, 0x0103, // MOVE.B PTH,D1
        0xe149, 0x8041, 0x5840, // LSL.W #8,D1; OR.W D1,D0; ADDQ.W #4,D0
    ]);
    byte(code, AR, 2);
    byte(code, REG, 0xff); // DBC = $07FF (2,048 bytes).
    byte(code, REG, 7);
    code.extend_from_slice(&[
        0x13c0, 0xff, 0x0103, // MOVE.B D0,DACL
        0xe048, // LSR.W #8,D0
        0x13c0, 0xff, 0x0103, // MOVE.B D0,DACH
    ]);
    byte(code, REG, 0); // DTTRG
    byte(code, 0xff_0061, 0);
    long(code, 0xff_0064, destination);
    long(code, 0xff_0070, u32::try_from(BLOCK / 2).unwrap());
    word(code, 0xff_007e, mode);
    byte(code, 0xff_0061, 0x40);
    byte(code, AR, 7);
    byte(code, REG, 0); // DTACK
}

fn authored_loader() -> Vec<u16> {
    let mut code = vec![0x46fc, 0x2700]; // Mask CPU IRQs and poll /DECI.
    byte(&mut code, AR, 1);
    byte(&mut code, REG, 2); // DOUTEN
    byte(&mut code, AR, 10);
    byte(&mut code, REG, 0x84); // DECEN | WRRQ
    // Play at absolute 00:02:16. The decoder publishes each LBA in turn.
    for nibble in [3, 0, 0, 0, 0, 2, 1, 6, 0, 14] {
        byte(&mut code, 0xff_0163, nibble);
        byte(&mut code, 0xff_0165, 1);
    }
    for lba in PVD..=IPL {
        let destination = if lba == IPL { IPL_RAM } else { SCRATCH };
        read_sector(&mut code, 0xff89, destination);
        match lba {
            PVD => check_word(&mut code, SCRATCH, 0x0143), // Primary descriptor
            ROOT => check_word(&mut code, SCRATCH, 0x2200), // Root directory
            IPL => check_word(&mut code, IPL_RAM, 0x4d41), // MAIN.PRG
            _ => {}
        }
    }
    read_sector(&mut code, 0xff89, 0); // Program DRAM below the vector overlay.
    for (area, take, release, mode) in [
        (0, 0x121, 0x141, 0xff89),
        (5, 0x129, 0x149, 0xfc2d),
        (1, 0x123, 0x143, 0xfc2d),
        (4, 0x127, 0x147, 0xfc2d),
    ] {
        byte(&mut code, 0xff_0105, area);
        if area == 0 {
            byte(&mut code, 0xff_01a1, 2);
        } else if area == 1 {
            byte(&mut code, 0xff_01a3, 1);
        }
        byte(&mut code, 0xff_0000 + take, 0);
        read_sector(&mut code, mode, UPLOAD);
        byte(&mut code, 0xff_0000 + release, 0);
    }
    byte(&mut code, AR, 10);
    byte(&mut code, REG, 0);
    byte(&mut code, 0xff_0183, 1);
    byte(&mut code, 0x3a_0013, 0);
    code.extend_from_slice(&[0x4ef9, 0, 0x0122]); // JMP USER
    code
}

fn raw(sector: &[u8; BLOCK], absolute: usize) -> CdSector {
    let mut raw = [0; 2352];
    let bcd = |n: usize| u8::try_from(((n / 10) << 4) + n % 10).unwrap();
    raw[1..11].fill(0xff);
    raw[12..16].copy_from_slice(&[0, bcd(absolute / 75), bcd(absolute % 75), 1]);
    raw[16..2064].copy_from_slice(sector);
    let edc = top_disc::cdrom::edc(&raw[..2064]);
    raw[2064..2068].copy_from_slice(&edc.to_le_bytes());
    CdSector {
        raw,
        subcode: [0; 96],
    }
}

#[derive(Default)]
struct BootTrace {
    sectors: Vec<u32>,
    user: Option<u64>,
    rejected: bool,
}

impl Observer for BootTrace {
    type Reason = ();
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = top_bus::bus_probes::NONE;

    fn event(&mut self, _: u8, event: &Event) {
        match *event {
            Event::NgcdSector { lba, .. } => self.sectors.push(lba),
            Event::NgcdDmaRejected { .. } => self.rejected = true,
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Insn {
            master: MAIN,
            pc: 0x122,
            at,
        } = *event
        {
            self.user.get_or_insert(at);
        }
        Flow::Continue
    }
}

impl Rewind for BootTrace {
    type Mark = (usize, Option<u64>, bool);

    fn mark(&mut self) -> Self::Mark {
        (self.sectors.len(), self.user, self.rejected)
    }

    fn rewind(&mut self, &(len, user, rejected): &Self::Mark) {
        self.sectors.truncate(len);
        self.user = user;
        self.rejected = rejected;
    }
}

/// The synthetic Mode 1 volume and the system that boots it.
pub(super) fn volume_system() -> (System<Ngcd>, alloc::vec::Vec<[u8; BLOCK]>) {
    let sectors = boot_volume();
    let frames = (0..150)
        .map(|at| raw(&[0; BLOCK], at))
        .chain(
            sectors
                .iter()
                .enumerate()
                .map(|(i, sector)| raw(sector, i + 150)),
        )
        .collect();
    let media = CdMedia::new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]),
        150 + u32::try_from(BLOCKS).unwrap(),
    )
    .unwrap()
    .with_sectors(frames)
    .unwrap();
    let code = authored_loader();
    // The test BIOS masks IRQs and extends beyond the dummy exception handler.
    let mut fw = firmware(&[]);
    for (word, value) in fw.system[0x100..].chunks_exact_mut(2).zip(code) {
        word.copy_from_slice(&value.to_be_bytes());
    }
    let system = System::ngcd_boot_with_media(
        Profile {
            board: Board::Front,
            ..PROFILE
        },
        Firmware::from_normalized(fw.system, fw.zoom).unwrap(),
        None,
        NonZeroU64::MIN,
        Box::new([Disc::new(media).unwrap()]),
        Some(0),
    )
    .unwrap();
    (system, sectors)
}

#[test]
fn mode1_volume_reaches_user_after_guest_ipl_and_uploads() {
    let (mut system, sectors) = volume_system();
    let mut slot = system.slot();
    let mut trace = Inspect::trace(BootTrace::default(), TableKind::Fast);
    run(&mut system, &mut trace, 16 * Grid::FIELD, &mut slot);
    assert_eq!(
        trace.obs.sectors,
        (u32::try_from(PVD).unwrap()..=u32::try_from(Z80).unwrap()).collect::<Vec<_>>()
    );
    assert!(trace.obs.user.is_some());
    assert!(!trace.obs.rejected);
    tamper(&mut system, |machine| {
        let program = machine.memory.ram[board::PROGRAM].bytes();
        assert_eq!(&program[0x3000..0x3002], &[0x12, 0x34]);
        assert_eq!(&program[IPL_RAM as usize..][..BLOCK], &sectors[IPL]);
        for (region, offset, lba) in [
            (board::PROGRAM, 0, PRG),
            (board::SPRITE, 0x20_0000, SPR),
            (board::FIX, 0, FIX),
            (board::PCM, 0x08_0000, PCM),
            (board::SOUND_RAM, 0, Z80),
        ] {
            let bytes = &machine.memory.ram[region].bytes()[offset..][..BLOCK];
            assert_eq!(
                top_state::xxh64(0, bytes),
                top_state::xxh64(0, &sectors[lba]),
                "LBA {lba}"
            );
        }
        assert!(machine.controls.sound.released);
        assert_eq!(read(machine, 0, Size::Word), 0x000e); // DRAM vectors selected.
        for area in [0, 5, 1, 4] {
            write(machine, 0xff_0105, Size::Byte, area);
            assert_eq!(read(machine, UPLOAD, Size::Word), 0xffff, "area {area}");
        }
    });
}
