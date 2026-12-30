// SPDX-License-Identifier: MPL-2.0
//! Synthetic fixtures only. Bridge and mailbox expectations are the
//! single-source comparisons in the parent specification.

use super::*;
use crate::cart::{G1_TICKS_PER_UNIT, G1Direction};
use alloc::vec;
use sha2::{Digest, Sha256};
use top_disc::{Frame, FrameSource, MediaFault, SectorKind, gdi_layout, parse_gdi};
use top_gdrom::{HIGH_DENSITY_START_FAD as HD, Motion, Wait};

const DISK: DiskId = DiskId {
    region: 7,
    sha1: [7; 20],
    parent_sha1: Some([3; 20]),
    media_digest: [1; 32],
};
const BANK: u32 = 0x0400_0010;
const MAIL: u32 = 0x1400_0000;
const ATA: u32 = 0x1500_01c0;
const BM: u32 = 0x1500_cc00;
const GAME: u32 = 0x1600_0000;
const TABLE: u32 = 0x1000_0080;
const TABLE_PCI: u32 = 0x7800_0080;
const FIRST: u32 = 0x1000_0000;
const STATUS: u32 = ATA + 0x1c;

struct Frames {
    bad: Option<u32>,
}
impl FrameSource for Frames {
    fn identity(&self) -> [u8; 32] {
        [2; 32]
    }
    fn media_digest(&self) -> [u8; 32] {
        DISK.media_digest
    }
    fn read(&self, frame: u32, out: &mut Frame) -> Result<(), MediaFault> {
        if self.bad == Some(frame) {
            return Err(MediaFault {
                frame,
                code: 17,
                container: "fixture".into(),
                path: alloc::string::String::new(),
                reason: "changed hunk".into(),
            });
        }
        *out = Frame {
            kind: SectorKind::Mode1,
            ..Frame::default()
        };
        out.raw[15] = 1;
        for (byte, i) in out.raw[16..2064].iter_mut().zip((0u8..=255u8).cycle()) {
            *byte = i.wrapping_add(frame.to_le_bytes()[0]);
        }
        Ok(())
    }
}

fn file(origin: Origin, bad: Option<u32>) -> Candidate {
    let tracks = parse_gdi(b"3\n1 0 4 2048 a 0\n2 450 0 2352 b 0\n3 45000 4 2048 c 0\n").unwrap();
    let media = gdi_layout(&tracks, &[450, 150, 8])
        .unwrap()
        .with_frame_source(Arc::new(Frames { bad }))
        .unwrap();
    Candidate {
        id: DISK,
        origin,
        media,
    }
}

fn slot() -> Slot {
    Slot {
        id: DISK,
        optional: false,
    }
}
fn disc(bad: Option<u32>) -> Disk {
    resolve(&[slot()], &[file(Origin::Set, bad)])
        .unwrap()
        .remove(&7)
        .unwrap()
        .unwrap()
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TestPic {
    part: PicPart,
    material: Option<[u8; 32]>,
    accepted: u32,
    refuse: bool,
}

fn chip() -> TestPic {
    TestPic {
        part: PicPart::Pic16C622A,
        material: Some([5; 32]),
        accepted: 0,
        refuse: false,
    }
}

impl Pic for TestPic {
    fn part(&self) -> PicPart {
        self.part
    }
    fn verified_material(&self) -> Option<[u8; 32]> {
        self.material
    }
    fn valid(&self) -> bool {
        self.accepted < 1 << 30
    }
    fn reset(&mut self) {
        self.accepted = 0;
    }
    fn begin(&mut self, id: DiskId, packet: &[u8; 12]) -> bool {
        id == DISK && packet[0] == 0x30
    }
    fn exchange(&mut self, bytes: &mut [u8]) -> bool {
        if self.refuse {
            return false;
        }
        for byte in bytes {
            *byte = byte.wrapping_add(1);
            self.accepted += 1;
        }
        true
    }
}

type Board = Dimm<TestPic>;
fn fixture(density: Density, words: &[u16]) -> (Profile, Arc<[u8]>) {
    let mut flash = vec![0; 1 << 21];
    for (out, word) in flash.chunks_exact_mut(2).zip(words) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    let profile = Profile {
        density,
        disk: DISK,
        material: [5; 32],
        firmware_sha256: Sha256::digest(&flash).into(),
        drive: top_gdrom::Identity::BLANK,
        cpu_mode: 0,
        cpu_version: 0,
    };
    (profile, flash.into())
}

fn mount(density: Density, bad: Option<u32>) -> Board {
    let (profile, flash) = fixture(density, &[0x0009]);
    let mut d = Board::mount(profile, flash, Some(disc(bad)), chip()).unwrap();
    write(&mut d, BANK, 0x7810_c000);
    d
}
fn board() -> Board {
    mount(Density::MiB256, None)
}
fn write(d: &mut Board, a: u32, v: u32) {
    d.local_access(a, 4, Some(v)).unwrap();
}
fn read(d: &mut Board, a: u32) -> u32 {
    d.local_access(a, 4, None).unwrap()
}
fn byte(d: &mut Board, a: u32, v: u32) {
    d.local_access(a, 1, Some(v)).unwrap();
}
fn edge(d: &mut Board) {
    d.advance_media(d.next_media_edge().unwrap() + 1).unwrap();
}
fn packet(d: &mut Board, bytes: [u8; 12]) {
    byte(d, STATUS, 0xa0);
    edge(d);
    for pair in bytes.chunks_exact(2) {
        d.local_access(ATA, 2, Some(u16::from_le_bytes([pair[0], pair[1]]).into()))
            .unwrap();
    }
    edge(d);
}

fn spin(d: &mut Board) {
    edge(d); // reset
    edge(d); // spin up
}

fn load(d: &mut Board, sectors: u8) {
    spin(d);
    load_after_spin(d, sectors);
}
fn load_after_spin(d: &mut Board, sectors: u8) {
    packet(d, [0; 12]); // unit attention
    assert_eq!(read(d, STATUS) & 1, 1);
    byte(d, ATA + 4, 1);
    let [_, a, b, c] = HD.to_be_bytes();
    packet(d, [0x30, 0x20, a, b, c, 0, 0, 0, 0, 0, sectors, 0]);
    assert!(matches!(
        d.ide.drive.wait(),
        Some(Wait::Sector { to: HD, .. })
    ));
    write(d, TABLE, FIRST);
    write(d, TABLE + 4, 64);
    write(d, TABLE + 8, FIRST + 0x2000);
    write(
        d,
        TABLE + 12,
        0x8000_0000 | (u32::from(sectors) * 2048 - 64),
    );
    write(d, BM + 4, TABLE_PCI);
    byte(d, BM, 9);
}

fn finish(d: &mut Board) {
    for _ in 0..300 {
        if d.ready() {
            return;
        }
        edge(d);
    }
    panic!("IDE stalled");
}

#[test]
fn search_by_region_and_reject_shadowed_or_mismatched_images() {
    let hole = Slot {
        id: DiskId { region: 2, ..DISK },
        optional: true,
    };
    let mut files = [
        file(Origin::Root, None),
        file(Origin::Parent, None),
        file(Origin::Set, None),
    ];
    for (limit, expected) in [(3, Origin::Set), (2, Origin::Parent), (1, Origin::Root)] {
        let map = resolve(&[hole, slot()], &files[..limit]).unwrap();
        assert!(map[&2].is_none());
        let disk = map[&7].as_ref().unwrap();
        assert_eq!(disk.origin(), expected);
        assert!(disk.media.contains_frame(HD) && disk.media.tracks()[2].index_one == HD);
    }
    files[1].id.sha1 = [8; 20];
    assert_eq!(
        resolve(&[slot()], &files[..2]).err(),
        Some(Error::WrongDisk(7))
    );
    files[2].id.parent_sha1 = None;
    assert_eq!(
        resolve(&[slot()], &files).err(),
        Some(Error::WrongParent(7))
    );
    assert_eq!(resolve(&[slot()], &[]).err(), Some(Error::MissingDisk(7)));
    assert_eq!(
        resolve(&[hole, hole], &[]).err(),
        Some(Error::DuplicateRegion(2))
    );
    files[0].id.media_digest = [0; 32];
    assert_eq!(
        resolve(
            &[Slot {
                id: files[0].id,
                optional: false
            }],
            &files[..1]
        )
        .err(),
        Some(Error::WrongDisk(7))
    );
}

#[test]
fn require_matching_board_flash_media_and_pic() {
    let (profile, flash) = fixture(Density::MiB256, &[]);
    let disk = Some(disc(None));
    assert_eq!(
        Board::mount(profile, Arc::from([]), disk.clone(), chip()).err(),
        Some(Error::MissingFirmware)
    );
    assert_eq!(
        Board::mount(profile, flash.clone(), None, chip()).err(),
        Some(Error::MissingDisk(7))
    );
    let mut other = profile;
    other.firmware_sha256[0] ^= 1;
    assert_eq!(
        Board::mount(other, flash.clone(), disk.clone(), chip()).err(),
        Some(Error::WrongFirmware)
    );
    for (part, material, error) in [
        (PicPart::Pic16C621A, Some([5; 32]), Error::WrongPic),
        (PicPart::Pic16C622A, None, Error::MissingMaterial),
        (PicPart::Pic16C622A, Some([1; 32]), Error::WrongMaterial),
    ] {
        let pic = TestPic {
            part,
            material,
            ..chip()
        };
        assert_eq!(
            Board::mount(profile, flash.clone(), disk.clone(), pic).err(),
            Some(error)
        );
    }
}

#[test]
fn single_source_banks_alias_and_stop_at_either_density() {
    for (density, last) in [(Density::MiB256, 0x1f), (Density::MiB512, 0x2f)] {
        let mut d = mount(density, None);
        write(&mut d, 0x1000_0010, 0x1122_3344);
        assert_eq!(read(&mut d, 0x1700_0010), 0x1122_3344);
        write(&mut d, BANK + 4, 0x0070_8090);
        write(&mut d, 0x1a00_0000, 0x5566);
        assert_eq!(read(&mut d, 0x0c00_0000), 0x5566);
        write(&mut d, 0x1800_0000, 42);
        assert_eq!(read(&mut d, GAME), 42);
        byte(&mut d, BANK + 4, last);
        write(&mut d, 0x18ff_fffc, 0xabcd);
        assert_eq!(read(&mut d, 0x18ff_fffc), 0xabcd);
        byte(&mut d, BANK + 4, last + 1);
        assert_eq!(d.local_access(0x1800_0000, 4, None), Err(Error::Density));
        assert_eq!(read(&mut d, GAME), 42);
        write(&mut d, BANK + 12, 2);
        assert_eq!(read(&mut d, 0x1b00_1000), 0x189d_11db);
        write(&mut d, 0x1b00_1010, 0x220);
        assert_eq!(d.local_access(STATUS, 1, None), Err(Error::InvalidPort));
        assert_eq!(read(&mut d, 0x1500_023c), 0x80);
        assert_eq!(d.host_read(0x3e), Err(Error::InvalidPort));
    }
}

#[test]
fn descriptor_drains_only_into_authorised_memory_then_g1() {
    let mut d = board();
    load(&mut d, 2);
    edge(&mut d);
    assert_eq!(d.ide.drive.dma_ready(), 2048);
    edge(&mut d);
    assert_eq!(d.progress().staged, 32);
    assert_eq!(read(&mut d, GAME), 0);
    edge(&mut d);
    assert_eq!(d.progress().remaining, 32);
    assert_eq!(d.host_read(8), Err(Error::NotReady));
    edge(&mut d);
    edge(&mut d);
    assert_eq!(d.progress().descriptor, TABLE_PCI + 8);
    assert_eq!(d.progress().destination, FIRST + 0x2000);
    d.host_reset();
    assert_eq!(d.progress().committed, 64);
    finish(&mut d);
    assert_eq!(d.pic.accepted, 4096);
    assert_eq!(d.progress().committed, 4096);
    assert_eq!(read(&mut d, GAME + 0x2000), 0xa2a1_a09f);
    write(&mut d, MAIL + 0x28, 1);
    assert!(d.host_reset_pending());
    d.host_reset();
    write(&mut d, MAIL + 0x28, 1);
    assert!(!d.host_reset_pending());
    let drive = *d.ide.drive.state();
    d.host_write(0, 0x8000).unwrap();
    assert_eq!(d.host_peek(8), Ok(0x605f));
    assert_eq!(d.host_read(8), Ok(0x605f));
    assert_eq!(d.g1().pio_addr, 0x8000_0002);
    d.host_write(12, 0x8000).unwrap();
    d.host_write(20, 1).unwrap();
    let req = G1DmaRequest {
        dest: 0x0c00_0040,
        length: 32,
        direction: G1Direction::FromCart,
        allowed_range: None,
    };
    d.start_dma(0, req).unwrap();
    let mut burst = [0; 32];
    assert_eq!(
        d.commit_dma_unit(1, &mut burst),
        Err(Error::G1(G1Error::NotReady))
    );
    let commit = d.commit_dma_unit(G1_TICKS_PER_UNIT, &mut burst).unwrap();
    assert!(commit.completed && commit.dma_irq_raised);
    assert_eq!(commit.dest, req.dest);
    assert_eq!(burst, core::array::from_fn(|i| 0x5f + i.to_le_bytes()[0]));
    assert_eq!(d.ide.drive.state(), &drive);
    assert_eq!(d.host_read(0x80), Err(Error::InvalidPort));
    byte(&mut d, GAME + 2, 0);
    assert_eq!(d.host_read(8), Err(Error::NotReady));
    d.cold_load();
    assert_eq!(d.host_read(8), Err(Error::NotReady));
    assert_eq!(d.progress(), Progress::default());
    assert_eq!(d.ide.drive.motion(), Some(Motion::Load));
}

fn same(d: &Board, s: &Checkpoint<TestPic>) {
    assert_eq!(d.cpu, s.cpu);
    assert_eq!(d.bridge, s.bridge);
    assert_eq!(d.pic, s.pic);
    assert_eq!(*d.g1(), s.ports);
    assert_eq!(d.ide.drive.state(), s.ide.drive.state());
    assert_eq!(d.progress(), s.ide.progress);
    assert_eq!(d.ready(), s.ide.ready);
    assert_eq!(d.next_media_edge(), s.ide.next());
    assert_eq!(d.media_ticks(), s.ide.elapsed);
}

fn replay(d: &mut Board, run: impl Fn(&mut Board)) {
    let cut = d.save_state();
    run(d);
    let result = d.save_state();
    d.cold_load();
    d.load_state(&cut).unwrap();
    same(d, &cut);
    run(d);
    same(d, &result);
}

#[test]
fn cuts_inside_motion_sector_staging_and_acknowledgement() {
    use top_sh7750::peripherals::intc::{ICR, ICR_IRLM};
    let mut d = board();
    assert!(d.cpu.on_chip.intc.write(ICR, ICR_IRLM));
    edge(&mut d);
    let half = d.next_media_edge().unwrap() / 2;
    d.advance_media(half).unwrap();
    assert_eq!(d.ide.drive.motion(), Some(Motion::Load));
    replay(&mut d, |d| {
        d.advance_media(d.next_media_edge().unwrap()).unwrap();
        assert_eq!(d.next_media_edge(), Some(0));
        assert_eq!(d.ide.drive.motion(), Some(Motion::Load));
        d.advance_media(1).unwrap();
        assert_ne!(d.ide.drive.motion(), Some(Motion::Load));
    });
    load_after_spin(&mut d, 1);
    edge(&mut d);
    edge(&mut d);
    assert_eq!(d.ide.drive.dma_ready(), 2016);
    assert_eq!(d.progress().staged, 32);
    d.advance_media(100).unwrap();
    replay(&mut d, edge);
    assert_eq!(d.progress().committed, 32);
    replay(&mut d, finish);
    // Source 3 on Holly, IRL3 and the higher priority IDE IRL2 are live.
    d.host_write(0x4c, 0).unwrap();
    assert!(d.g1().ext_irq_pending());
    assert_eq!(d.cpu().on_chip.intc.request().unwrap().code, 0x300);
    read(&mut d, 0x1500_03c8); // alternate status
    assert_eq!(d.cpu().on_chip.intc.request().unwrap().code, 0x300);
    read(&mut d, STATUS);
    assert_eq!(d.cpu().on_chip.intc.request().unwrap().code, 0x360);
    replay(&mut d, |d| write(d, MAIL + 0x24, 1));
    assert!(d.cpu().on_chip.intc.request().is_none());
    assert!(d.g1().ext_irq_pending());
    replay(&mut d, |d| d.host_write(0x4c, 0x101).unwrap());
    assert!(!d.g1().ext_irq_pending());
}

#[test]
fn packet_restart_before_first_grant_uses_only_the_replacement_sector() {
    let mut d = board();
    load(&mut d, 1);
    edge(&mut d);
    assert_eq!(d.ide.drive.dma_ready(), 2048);
    assert_eq!(d.pic.accepted, 0);
    // The shared drive normally holds BSY during DMA. Exercise the bridge
    // with an accepting task file while the first grant is still pending.
    let mut state = *d.ide.drive.state();
    state.regs.status &= !top_gdrom::regs::STATUS_BSY;
    d.ide.drive.restore(&state).unwrap();
    let [_, a, b, c] = (HD + 1).to_be_bytes();
    packet(&mut d, [0x30, 0x20, a, b, c, 0, 0, 0, 0, 0, 1, 0]);
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(1));
    assert_eq!(d.pic.accepted, 0);
    finish(&mut d);
    assert_eq!(d.pic.accepted, 2048);
    assert_eq!(d.host_read(8), Ok(0x6160));
}

#[test]
fn late_hunk_fault_revokes_the_prefix_and_requires_a_new_packet() {
    let mut d = mount(Density::MiB256, Some(HD + 1));
    load(&mut d, 2);
    // The global ready gate alone cannot prove that the prefix was revoked.
    for _ in 0..3 {
        edge(&mut d);
    }
    assert_eq!(d.bridge.ram.host(0, d.profile.density), Ok(0x5f));
    let fault = Err(Error::MediaRead {
        frame: HD + 1,
        code: 17,
    });
    assert_eq!(d.advance_media(529_200_000_000), fault);
    assert_eq!(d.progress().committed, 2048);
    assert_eq!(
        d.bridge.ram.host(0, d.profile.density),
        Err(Error::NotReady)
    );
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(2));
    assert_eq!(d.next_media_edge(), Some(0));
    let cut = d.save_state();
    assert_eq!(d.advance_media(1), fault);
    same(&d, &cut);
    assert_eq!(d.host_read(8), Err(Error::NotReady));
    byte(&mut d, BM, 0);
    byte(&mut d, BM + 2, 2);
    assert_eq!(d.local_access(BM, 1, Some(9)), Err(Error::NotReady));
    byte(&mut d, STATUS, 0); // NOP cancels the stalled sector read.
    edge(&mut d);
    byte(&mut d, STATUS, 0xa0);
    byte(&mut d, BM, 9);
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(1));
}

#[test]
fn refused_beat_never_publishes() {
    let mut d = board();
    d.pic.refuse = true;
    load(&mut d, 1);
    assert_eq!(d.advance_media(529_200_000_000), Err(Error::DeviceFault));
    assert_eq!(d.progress().committed, 0);
    assert_eq!(d.host_read(8), Err(Error::NotReady));
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(2));
    byte(&mut d, BM + 2, 2);
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(0));
}

#[test]
fn empty_prd_is_rejected_but_a_zero_count_still_means_64_kib() {
    let mut d = board();
    write(&mut d, BM + 4, TABLE_PCI);
    assert_eq!(d.local_access(BM, 1, Some(9)), Err(Error::Descriptor));
    assert_eq!(d.progress(), Progress::default());
    assert_eq!(d.local_access(BM, 1, None), Ok(0));
    assert_eq!(d.local_access(BM + 2, 1, None), Ok(0));
    write(&mut d, TABLE, FIRST);
    byte(&mut d, BM, 9);
    assert_eq!(d.progress().remaining, 65536);
}

#[test]
fn bad_descriptors_and_malformed_cuts_are_atomic() {
    let mut d = board();
    write(&mut d, BM + 4, TABLE_PCI);
    for (addr, flags, error) in [
        (0x2000_0000, 32, Error::Density),
        (FIRST, 1, Error::Descriptor),
        (FIRST + 65534, 32, Error::Descriptor),
        (FIRST, 0x10000, Error::Descriptor),
    ] {
        write(&mut d, TABLE, addr);
        write(&mut d, TABLE + 4, flags);
        assert_eq!(d.local_access(BM, 1, Some(9)), Err(error));
        assert_eq!(d.progress(), Progress::default());
    }
    load(&mut d, 1);
    edge(&mut d);
    edge(&mut d);
    let cut = d.save_state();
    finish(&mut d);
    d.host_write(0x40, 0x2345).unwrap();
    let live = d.save_state();
    for i in 0..10 {
        let mut bad = cut.clone();
        match i {
            0 => bad.ide.progress.staged = 33,
            1 => bad.ide.progress.destination = u32::MAX,
            2 => bad.ports.dma_busy = true,
            3 => bad.profile.density = Density::MiB512,
            4 => bad.pic.accepted = u32::MAX,
            5 => bad.fingerprint = None,
            6 => bad.bridge.mailbox[4] = 0,
            7 => bad.ide.progress.descriptor = u32::MAX,
            8 => bad.ide.progress.remaining -= 2,
            _ => bad.layout = None,
        }
        assert_eq!(d.load_state(&bad), Err(StateError::InvalidScalar));
        same(&d, &live);
    }
    d.load_state(&cut).unwrap();
    byte(&mut d, BM, 0);
    assert_eq!(d.local_access(BM, 1, Some(9)), Err(Error::NotReady));
    assert_eq!(d.progress().staged, 0);
    assert!(!d.ready());
    d.cold_load();
    assert_eq!(d.host_read(8), Err(Error::NotReady));
}

// The main CPU can reach only G1 and its own short boot program.
struct Host<'a>(&'a mut Board);
impl top_sh7750::External for Host<'_> {
    fn read16(&mut self, a: u32) -> u16 {
        if a < 12 {
            // Load 005f704c, write 0x00, then read the other CPU's reply.
            [0xd101, 0xe200, 0x2121, 0x6311, 0x704c, 0x005f][a as usize / 2]
        } else {
            self.0
                .host_read(u16::try_from(a - 0x005f_7000).unwrap())
                .unwrap()
        }
    }
    fn read32(&mut self, a: u32) -> u32 {
        u32::from(self.read16(a)) | (u32::from(self.read16(a + 2)) << 16)
    }
    fn write16(&mut self, a: u32, v: u16) {
        self.0
            .host_write(u16::try_from(a - 0x005f_7000).unwrap(), v)
            .unwrap();
    }
    fn read8(&mut self, _: u32) -> u8 {
        unreachable!()
    }
    fn write8(&mut self, _: u32, _: u8) {
        unreachable!()
    }
    fn write32(&mut self, _: u32, _: u32) {
        unreachable!()
    }
    fn read_burst(&mut self, _: u32) -> [u8; 32] {
        unreachable!()
    }
    fn write_burst(&mut self, _: u32, _: &[u8; 32]) {
        unreachable!()
    }
}

fn instruction(d: &mut Board) {
    for _ in 0..8 {
        if let Some(event) = d.local_part().unwrap() {
            assert_eq!(event, Event::Executed);
            return;
        }
    }
    panic!("local CPU stalled");
}

#[test]
fn single_source_disjoint_processors_contend_for_the_same_status_slot() {
    // Load local 14000024, write 1, read it back from the bridge.
    let (profile, flash) = fixture(
        Density::MiB256,
        &[0xd101, 0xe201, 0x2121, 0x6411, 0x0024, 0x1400],
    );
    let mut d = Board::mount(profile, flash, Some(disc(None)), chip()).unwrap();
    let mut host = Sh7750::power_on(0, 0);
    for _ in 0..2 {
        assert_eq!(host.step(&mut Host(&mut d)), Event::Executed);
        instruction(&mut d);
    }
    assert_eq!(host.cpu.regs.r[1], 0x005f_704c);
    assert_eq!(d.cpu().cpu.regs.r[1], 0x1400_0024);
    // One tied bus grant, main first, then local.
    assert_eq!(host.step(&mut Host(&mut d)), Event::Executed);
    assert_eq!(d.host_peek(0x4c), Ok(0));
    instruction(&mut d);
    assert_eq!(host.step(&mut Host(&mut d)), Event::Executed);
    instruction(&mut d);
    assert_eq!(host.cpu.regs.r[3], 1);
    assert_eq!(d.cpu().cpu.regs.r[4], 1);
    assert!(d.g1().ext_irq_pending());
    for (offset, value) in [
        (0x40, 0x4321),
        (0x44, 0x1234),
        (0x48, 0x9876),
        (0x3c, 0x82ab),
    ] {
        d.host_write(offset, value).unwrap();
        assert_eq!(
            read(&mut d, MAIL + u32::from(offset) - 0x28),
            u32::from(value)
        );
    }
}

// Each store uses two PC-relative literal loads followed by MOV.B/W/L.
// The scheduler grants the firmware time between task-file handoffs.
fn diagnostic() -> alloc::vec::Vec<u16> {
    let mut image = vec![0; 256];
    let mut pc = 0usize;
    let mut pool = 128usize;
    let mut store = |address: u32, value: u32, opcode: u16| {
        for (reg, literal) in [(0xd100, address), (0xd200, value)] {
            let disp = u16::try_from(pool / 2 - pc / 2 - 1).unwrap();
            image[pc] = reg | disp;
            let [a, b, c, d] = literal.to_le_bytes();
            image[pool] = u16::from_le_bytes([a, b]);
            image[pool + 1] = u16::from_le_bytes([c, d]);
            pc += 1;
            pool += 2;
        }
        image[pc] = opcode;
        pc += 1;
    };
    store(BANK, 0x7810_c000, 0x2122);
    store(STATUS, 0xa0, 0x2120);
    for _ in 0..6 {
        store(ATA, 0, 0x2121);
    }
    store(ATA + 4, 1, 0x2120);
    store(STATUS, 0xa0, 0x2120);
    // READ, user data only, frame 45150, one sector.
    for value in [0x2030, 0xb000, 0x005e, 0, 0, 1] {
        store(ATA, value, 0x2121);
    }
    store(TABLE, 0x2fff_f800, 0x2122);
    store(TABLE + 4, 0x8000_0800, 0x2122);
    store(BM + 4, TABLE_PCI, 0x2122);
    store(BM, 9, 0x2120);
    store(MAIL + 0x28, 1, 0x2122);
    image
}

#[test]
fn local_firmware_loads_last_sector_of_512_mib_before_reboot() {
    fn stores(d: &mut Board, count: usize) {
        for _ in 0..count * 3 {
            instruction(d);
            d.local_clocks(d.cpu().cpu.clocks(), 1, 0, 0);
        }
    }
    let (profile, flash) = fixture(Density::MiB512, &diagnostic());
    let mut d = Board::mount(profile, flash, Some(disc(None)), chip()).unwrap();
    spin(&mut d);
    stores(&mut d, 2);
    edge(&mut d);
    stores(&mut d, 6);
    edge(&mut d);
    assert_eq!(read(&mut d, STATUS) & 1, 1);
    stores(&mut d, 2);
    edge(&mut d);
    stores(&mut d, 10);
    assert_eq!(d.progress().destination, 0x2fff_f800);
    for _ in 0..130 {
        edge(&mut d);
    }
    assert_eq!(d.progress().committed, 2048);
    assert_eq!(d.ide.drive.wait(), Some(Wait::Status));
    assert!(!d.ready());
    replay(&mut d, edge);
    assert!(d.ready());
    stores(&mut d, 1);
    assert!(d.host_reset_pending());
    d.host_reset();
    d.host_write(0, 0x1fff).unwrap();
    d.host_write(4, 0xfffe).unwrap();
    assert_eq!(d.host_read(8), Ok(0x5e5d));
    d.host_write(4, 0xffff).unwrap();
    assert_eq!(d.host_read(8), Err(Error::Density));
    d.host_write(12, 0x9fff).unwrap();
    d.host_write(16, 0xffe0).unwrap();
    let mut request = G1DmaRequest {
        dest: 0x0c00_0000,
        length: 33,
        direction: G1Direction::FromCart,
        allowed_range: None,
    };
    assert_eq!(d.start_dma(0, request), Err(Error::Density));
    request.length = 32;
    d.start_dma(0, request).unwrap();
    replay(&mut d, |d| {
        let mut data = [0; 32];
        assert!(
            d.commit_dma_unit(G1_TICKS_PER_UNIT, &mut data)
                .unwrap()
                .completed
        );
        assert_eq!(&data[30..], &[0x5d, 0x5e]);
    });
}

#[test]
fn mismatched_end_of_table_aborts_and_does_not_publish() {
    for count in [32, 2048] {
        let mut d = board();
        load(&mut d, 1);
        write(&mut d, TABLE + 12, 0x8000_0000 | count);
        assert_eq!(d.advance_media(529_200_000_000), Err(Error::TransferLength));
        assert_eq!(d.host_read(8), Err(Error::NotReady));
        assert!(!d.ready());
        let cut = d.save_state();
        d.load_state(&cut).unwrap();
    }
}
