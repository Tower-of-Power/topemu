// SPDX-License-Identifier: MPL-2.0
//! The whole board through the addresses of the processor's bus.
use top_dc::board::{Board, Requests};
use top_dc::{Memories, map};
use top_disc::{CdMedia, open_gdi};
use top_gdrom::{GdRom, Identity};
use top_holly::bus_dma::Channel;
use top_holly::maple::{Pattern, Step};
use top_holly::render::Duration;
use top_holly::sb::{Level, error, normal};
use top_state::{MemBlock, MemClass, MemId};

const MAIN: u32 = 0x0C00_0000;
const TEXTURE: u32 = 0x0400_0000;
const SYSTEM: u32 = 0x005F_6800;
const NORMAL: u32 = SYSTEM + 0x100;
const EXTERNAL: u32 = SYSTEM + 0x104;
const ERRORS: u32 = SYSTEM + 0x108;
const MAPLE: u32 = 0x005F_6C00;
const DRIVE: u32 = 0x005F_7000;
const G1: u32 = 0x005F_7400;
const SOUND_DMA: u32 = 0x005F_7800;
const GRAPHICS_DMA: u32 = 0x005F_7C00;
const CORE: u32 = 0x005F_8000;

/// The packet that reads the sector at frame 45,151.
const READ_SECTOR: [u8; 12] = [0x30, 0x20, 0, 0xB0, 0x5F, 0, 0, 0, 0, 0, 1, 0];

struct Rig {
    board: Board,
    media: CdMedia,
    boot: Vec<u8>,
    flash: MemBlock,
    main: MemBlock,
    texture: MemBlock,
    sound: MemBlock,
}

/// Calls a method of the board that takes the memories last.
macro_rules! call {
    ($rig:ident.$method:ident($($argument:expr),*)) => {
        $rig.board.$method($($argument,)* &mut Memories {
            boot: &$rig.boot,
            flash: &mut $rig.flash,
            main: &mut $rig.main,
            texture: &mut $rig.texture,
            sound: &mut $rig.sound,
        })
    };
}

/// A disc whose data track, at frame 45,150, has the frame number in every
/// byte.
fn disc() -> CdMedia {
    let list = b"3\n1 0 4 2048 a 0\n2 4 0 2352 b 0\n3 45000 4 2048 c 0\n";
    open_gdi(list, |name| {
        let size = if name == "b" { 2352 } else { 2048 };
        Some((1..=4).flat_map(|frame| vec![frame; size]).collect())
    })
    .expect("disc")
}

fn block(length: u32) -> MemBlock {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    MemBlock::new(id, MemClass::Volatile, length as usize)
}

impl Rig {
    fn new() -> Self {
        let mut flash = block(map::FLASH_LEN);
        assert!(flash.fill(0, map::FLASH_LEN as usize, 0xFF));
        let media = disc();
        let mut rig = Self {
            board: Board::power_on(GdRom::new(Identity::BLANK, Some(&media))),
            media,
            boot: (0..=255).collect(),
            flash,
            main: block(map::MAIN_RAM_LEN),
            texture: block(map::TEXTURE_RAM_LEN),
            sound: block(map::SOUND_RAM_LEN),
        };
        // All of main memory is open to the DMA channels.
        rig.set(&[
            (MAPLE + 0x8C, 0x6155_007F),
            (G1 + 0xB8, 0x8843_007F),
            (SOUND_DMA + 0xBC, 0x4659_007F),
            (GRAPHICS_DMA + 0x80, 0x6702_007F),
        ]);
        rig
    }

    fn get(&mut self, address: u32) -> u32 {
        call!(self.read32(address))
    }

    fn set(&mut self, writes: &[(u32, u32)]) {
        for &(address, value) in writes {
            call!(self.write32(address, value));
        }
    }

    /// The normal and the error bits, which are then cleared.
    fn raised(&mut self) -> (u32, u32) {
        let raised = (self.get(NORMAL) & 0x003F_FFFF, self.get(ERRORS));
        self.set(&[(NORMAL, u32::MAX), (ERRORS, u32::MAX)]);
        raised
    }

    /// Runs a channel to its end and counts the units.
    fn run(&mut self, channel: Channel) -> u32 {
        let mut units = 0;
        while call!(self.bus_unit(channel)) {
            units += 1;
        }
        units
    }

    /// Sends a packet command to the drive, with its data by DMA.
    fn packet(&mut self, packet: [u8; 12]) {
        call!(self.write8(DRIVE + 0x84, 1));
        call!(self.write8(DRIVE + 0x9C, 0xA0));
        self.elapse();
        for pair in packet.chunks_exact(2) {
            call!(self.write16(DRIVE + 0x80, u16::from_le_bytes([pair[0], pair[1]])));
        }
        self.elapse();
    }

    fn elapse(&mut self) {
        let media = &self.media;
        self.board
            .with_drive(|drive| drive.elapse(Some(media)))
            .expect("frame");
    }
}

fn unit(first: u32) -> [u8; 32] {
    let mut data = [0; 32];
    data[..4].copy_from_slice(&first.to_le_bytes());
    data
}

#[test]
fn memories_answer_with_every_size() {
    let mut rig = Rig::new();
    for base in [MAIN, TEXTURE, 0x0500_0000, 0x0080_0000] {
        rig.set(&[(base + 0x40, 0x4433_2211), (base + 0x44, 0x8877_6655)]);
        assert_eq!(call!(rig.read8(base + 0x41)), 0x22);
        assert_eq!(call!(rig.read16(base + 0x46)), 0x8877);
        call!(rig.write16(base + 0x42, 0xBEEF));
        assert_eq!(rig.get(base + 0x40), 0xBEEF_2211);
        let burst = call!(rig.read_burst(base + 0x40));
        assert_eq!(burst[..6], [0x11, 0x22, 0xEF, 0xBE, 0x55, 0x66]);
        call!(rig.write_burst(base + 0x60, &burst));
        assert_eq!(rig.get(base + 0x64), 0x8877_6655);
    }
    // The second image of main memory.
    assert_eq!(rig.get(MAIN + 0x0100_0040), 0xBEEF_2211);
    // The narrow path sees the first bank in one piece.
    rig.set(&[(0x0500_0104, 0x1234_5678)]);
    assert_eq!(rig.get(TEXTURE + 0x208), 0x1234_5678);

    rig.set(&[(0x10, 0)]);
    assert_eq!(rig.get(0x10), 0x1312_1110);
}

#[test]
fn flash_commands_take_time() {
    let mut rig = Rig::new();
    let flash = 0x0020_0000;
    for (offset, value) in [(0x555, 0xAA), (0x2AA, 0x55), (0x555, 0xA0), (0x20, 0x5A)] {
        call!(rig.write8(flash + offset, value));
    }
    assert_ne!(call!(rig.read8(flash + 0x20)), 0x5A);
    rig.board.now = 10_000;
    assert_eq!(rig.get(flash + 0x20), 0xFFFF_FF5A);
}

#[test]
fn registers_of_every_block() {
    let mut rig = Rig::new();
    for (address, value) in [
        (SYSTEM + 0x4C, 1),
        (SYSTEM + 0x80, 8),
        (SYSTEM + 0x8C, 0),
        (SYSTEM + 0x9C, 0x0B),
        (SOUND_DMA + 0x80, 0x12),
        (CORE, 0x17FD_11DB),
        (CORE + 4, 0x11),
        (MAPLE + 0x80, 0x3A98_0000),
    ] {
        assert_eq!(rig.get(address), value, "{address:08X}");
        assert_eq!(rig.get(address | 0x0200_0000), value, "image");
    }
    let writable = [
        (SYSTEM + 0x44, 0x1F),
        (SYSTEM + 0xA0, 1 << 31),
        (SYSTEM + 0x120, 0x80),
        (SYSTEM + 0x140, 0x10),
        (SYSTEM + 0x84, 1),
        (CORE + 0x20, 0x0010_0000),
        (CORE + 0x1000, 0xAABB_CCDD),
        (GRAPHICS_DMA + 0x04, 0x0C00_0100),
    ];
    rig.set(&writable);
    for (address, value) in writable {
        assert_eq!(rig.get(address), value, "{address:08X}");
    }
    assert_eq!(call!(rig.read16(CORE + 0x1002)), 0xAABB);
    // The clock: permission, low half, high half.
    let clock = 0x0071_0000;
    rig.set(&[(clock + 8, 1), (clock + 4, 0x5678), (clock, 0x1234)]);
    assert_eq!(rig.board.clock.seconds(), 0x1234_5678);
    assert_eq!((rig.get(clock), rig.get(clock + 4)), (0x1234, 0x5678));
    // The raster position.
    rig.board.raster(0x35A * 3);
    assert_eq!(rig.get(CORE + 0x10C) & 0x3FF, 3);
}

#[test]
fn addresses_without_a_device() {
    let mut rig = Rig::new();
    assert_eq!(rig.get(0x0040_0000), 0);
    assert_eq!(rig.raised(), (0, 1 << error::SH4_INHIBITED_AREA_ACCESS));
    assert_eq!(rig.get(0x0800_0000), 0);
    assert_eq!(rig.raised(), (0, 0));
    for address in [0x0060_0000, 0x0100_0000, 0x1400_0000] {
        assert_eq!(rig.get(address), u32::MAX);
        assert_eq!(rig.raised(), (0, 1 << error::G2_CPU_ACCESS_TIME_OUT));
    }
    // The inputs of the tile accelerator take bursts only.
    rig.set(&[(0x1100_0000, 1)]);
    assert_eq!((rig.get(TEXTURE), rig.get(0x1100_0000)), (0, 0));
}

#[test]
fn channel_2_writes_textures_and_lists() {
    let mut rig = Rig::new();
    rig.set(&[
        (SYSTEM + 0x120, 1 << normal::CH2_DMA_DONE),
        (SYSTEM, 0x1100_0100),
        (SYSTEM + 4, 64),
        (SYSTEM + 8, 1),
    ]);
    call!(rig.channel_2_unit(&unit(7)));
    assert_eq!(rig.board.channel_2(), Some(0x1100_0120));
    assert_eq!(rig.board.irq.highest_pending(), None);
    call!(rig.channel_2_unit(&unit(8)));
    assert_eq!(rig.board.channel_2(), None);
    assert_eq!(rig.board.irq.highest_pending(), Some(Level::L4));
    assert_eq!(rig.get(TEXTURE + 0x100), 7);
    assert_eq!(rig.get(TEXTURE + 0x120), 8);
    call!(rig.channel_2_unit(&unit(9)));
    assert_eq!(rig.raised(), (1 << normal::CH2_DMA_DONE, 0));

    // The image of the texture input has its own layout register.
    rig.set(&[(SYSTEM + 0x88, 1)]);
    call!(rig.write_burst(0x1300_0200, &unit(9)));
    assert_eq!(rig.get(0x0500_0200), 9);

    // An empty opaque list: a polygon header and the end.
    let header = unit(0x8080_0000);
    call!(rig.write_burst(0x1000_0000, &header));
    call!(rig.write_burst(0x1000_0000, &unit(0)));
    assert_eq!(rig.raised(), (0, 0), "no list was started");
    rig.set(&[(CORE + 8, 0), (CORE + 0x144, 1 << 31)]);
    call!(rig.write_burst(0x1000_0000, &header));
    call!(rig.write_burst(0x1000_0000, &unit(0)));
    assert_eq!(rig.raised(), (1 << normal::OPAQUE_DONE, 0));
}

#[test]
fn sorted_lists() {
    let mut rig = Rig::new();
    rig.set(&[(CORE + 0x144, 1 << 31)]);
    // One start link to a block of one header, whose next link ends all.
    let mut header = unit(0x8080_0000);
    header[24] = 1;
    header[28] = 2;
    call!(rig.write_burst(MAIN + 0x1040, &header));
    call!(rig.write16(MAIN, 0x40));
    rig.set(&[
        (SYSTEM + 0x10, MAIN),
        (SYSTEM + 0x14, MAIN + 0x1000),
        (SYSTEM + 0x20, 1),
    ]);
    assert!(call!(rig.sort_step()));
    assert!(call!(rig.sort_step()));
    assert!(!call!(rig.sort_step()));
    assert!(rig.board.ta.input().list.is_some());
    assert_eq!(rig.raised(), (1 << normal::SORT_DMA_DONE, 0));
}

#[test]
fn sound_memory_and_registers_by_dma() {
    let mut rig = Rig::new();
    rig.set(&[(MAIN + 0x20, 0x55), (0x0080_0040, 0x66)]);
    for (device, memory, direction) in [(0x0080_0000, MAIN, 0), (0x0080_0040, MAIN + 0x80, 1)] {
        rig.set(&[
            (SOUND_DMA, device),
            (SOUND_DMA + 4, memory),
            (SOUND_DMA + 8, 1 << 31 | 64),
            (SOUND_DMA + 0xC, direction),
            (SOUND_DMA + 0x14, 1),
            (SOUND_DMA + 0x18, 1),
        ]);
        assert_eq!(rig.run(Channel::Sound), 2);
        assert_eq!(rig.raised(), (1 << normal::AICA_DMA_DONE, 0));
    }
    assert_eq!(rig.get(0x0080_0020), 0x55);
    assert_eq!(rig.get(MAIN + 0x80), 0x66);

    // Nobody answers on the first expansion channel.
    rig.set(&[
        (SOUND_DMA + 0x20, 0x0100_0000),
        (SOUND_DMA + 0x24, MAIN),
        (SOUND_DMA + 0x28, 32),
        (SOUND_DMA + 0x2C, 1),
        (SOUND_DMA + 0x34, 1),
        (SOUND_DMA + 0x38, 1),
    ]);
    assert_eq!(rig.run(Channel::External1), 1);
    let time_out = 1 << (error::G2_DMA_TIME_OUT_FIRST + 1);
    assert_eq!(rig.raised(), (1 << normal::EXT1_DMA_DONE, time_out));
}

#[test]
fn vertical_blanking_starts_transfers() {
    let mut rig = Rig::new();
    let palette = CORE + 0x1000;
    rig.set(&[
        // Lines of 859 clocks: in at line 260, out at line 21.
        (CORE + 0xCC, 0x0015_0104),
        (SYSTEM + 0x140, 1 << normal::VBLANK_IN),
        (MAIN + 4, 0x1122_3344),
        (GRAPHICS_DMA, palette),
        (GRAPHICS_DMA + 4, MAIN),
        (GRAPHICS_DMA + 8, 32),
        (GRAPHICS_DMA + 0x10, 1),
        (GRAPHICS_DMA + 0x14, 1),
        // The Maple table: reset port 1, the last entry.
        (MAIN + 0x100, 1 << 31 | 1 << 16 | 0x300),
        (MAPLE + 0x04, MAIN + 0x100),
        (MAPLE + 0x10, 1),
        (MAPLE + 0x14, 1),
    ]);
    let line = 0x35A;
    rig.board.raster(line * 21 - 1);
    assert_eq!(call!(rig.maple_step()), None);
    rig.board.raster(1);
    let reset = Step::Line {
        port: 1,
        pattern: Pattern::Reset,
    };
    assert_eq!(call!(rig.maple_step()), Some(reset));
    assert_eq!(rig.run(Channel::Graphics), 0);
    // The transfer is still running when the next blanking comes.
    rig.board.raster(line * (260 - 21));
    assert_eq!(
        rig.raised().0 & (1 << normal::VBLANK_IN | 1 << normal::MAPLE_VBLANK_OVER),
        1 << normal::VBLANK_IN | 1 << normal::MAPLE_VBLANK_OVER
    );
    rig.board.maple_done();
    assert_eq!(call!(rig.maple_step()), None);
    assert_eq!(rig.run(Channel::Graphics), 1);
    assert_eq!(rig.get(palette + 4), 0x1122_3344);
    let done = 1 << normal::PVR_DMA_DONE | 1 << normal::MAPLE_DMA_DONE;
    assert_eq!(rig.raised(), (done, 0));
}

#[test]
fn only_the_selected_maple_port_can_latch_the_beam() {
    const POSITION: u32 = CORE + 0xC4;
    let mut rig = Rig::new();
    rig.set(&[
        (CORE + 0xC8, 1023),        // No HBlank interrupt on these lines.
        (CORE + 0xD8, 0x020C_0359), // 525 lines of 858 clocks.
        (MAIN, 0x8002_0200),        // Last entry, port 2, give the gun the line.
        (MAPLE + 0x04, MAIN),
        (MAPLE + 0x14, 1),
        (MAPLE + 0x18, 1),
    ]);
    rig.board.raster(50 * 858 + 320);
    assert_eq!(
        call!(rig.maple_step()),
        Some(Step::Line {
            port: 2,
            pattern: Pattern::LightGun,
        })
    );
    // The port gets the line only when the pattern finishes.
    rig.board.light_gun_pulse(2);
    assert_eq!(rig.get(POSITION), 0);
    rig.board.maple_done();
    assert_eq!(rig.get(MAPLE + 0x18), 0);
    assert_eq!(rig.raised(), (1 << normal::MAPLE_DMA_DONE, 0));
    for port in [0, 1, 3, 6] {
        rig.board.light_gun_pulse(port);
        assert_eq!(rig.get(POSITION), 0);
    }

    rig.board.light_gun_pulse(2);
    assert_eq!(rig.get(POSITION), 0x0032_0140);
    rig.board.raster(858 + 1);
    assert_eq!(rig.get(CORE + 0x10C) & 0x3FF, 51);
    rig.set(&[(POSITION, u32::MAX)]);
    assert_eq!(rig.get(POSITION), 0x0032_0140);
    assert_eq!(rig.raised(), (0, 0));

    // The return pattern releases the line, leaving the last capture intact.
    rig.set(&[(MAIN, 0x8002_0400), (MAPLE + 0x18, 1)]);
    assert_eq!(
        call!(rig.maple_step()),
        Some(Step::Line {
            port: 2,
            pattern: Pattern::LightGunReturn,
        })
    );
    rig.board.maple_done();
    rig.board.light_gun_pulse(2);
    assert_eq!(rig.get(POSITION), 0x0032_0140);
    assert_eq!(rig.raised(), (1 << normal::MAPLE_DMA_DONE, 0));

    // Give the line to a different gun. The previous port no longer drives it.
    rig.set(&[(MAIN, 0x8001_0200), (MAPLE + 0x18, 1)]);
    assert_eq!(
        call!(rig.maple_step()),
        Some(Step::Line {
            port: 1,
            pattern: Pattern::LightGun,
        })
    );
    rig.board.maple_done();
    rig.board.light_gun_pulse(2);
    assert_eq!(rig.get(POSITION), 0x0032_0140);
    rig.board.light_gun_pulse(1);
    assert_eq!(rig.get(POSITION), 0x0033_0141);
}

#[test]
fn a_sector_from_the_disc() {
    let mut rig = Rig::new();
    rig.elapse();
    let media = &rig.media;
    rig.board.with_drive(|drive| drive.settle(Some(media)));
    let command = DRIVE + 0x9C;
    // The first packet fails: the lid was closed. The second reads.
    for packet in [[0; 12], READ_SECTOR] {
        rig.packet(packet);
        if packet[0] == 0 {
            while rig.board.drive.wait().is_some() {
                rig.elapse();
            }
            assert_eq!(rig.get(EXTERNAL), 1);
            assert_eq!(rig.get(NORMAL) >> 30, 1);
            assert_eq!(call!(rig.read8(DRIVE + 0x18)) & 1, 1);
            assert_eq!(rig.get(EXTERNAL), 1, "the alternate status keeps it");
            call!(rig.read8(command));
            assert_eq!(rig.get(EXTERNAL), 0);
        }
    }

    // The channel asks for one unit more than the 2,048 bytes of the sector.
    rig.set(&[
        (MAIN + 0x800, u32::MAX),
        (G1 + 0x04, MAIN),
        (G1 + 0x08, 2048 + 32),
        (G1 + 0x0C, 1),
        (G1 + 0x14, 1),
        (G1 + 0x18, 1),
    ]);
    assert_eq!(rig.run(Channel::Drive), 0, "the sector has not come");
    assert_eq!(rig.get(0), 0, "the ROM is away");
    let shut = 1 << error::G1_ROM_FLASH_ACCESS_DURING_DMA;
    assert_eq!(rig.raised(), (0, shut));
    rig.elapse();
    assert_eq!(rig.run(Channel::Drive), 64);
    assert_eq!(rig.get(MAIN), 0x0202_0202);
    assert_eq!(rig.get(MAIN + 0x7FC), 0x0202_0202);
    assert_eq!(rig.get(MAIN + 0x800), u32::MAX);
    assert_eq!(rig.get(G1 + 0xF8), 2048);
    // The program gives up.
    rig.set(&[(G1 + 0x14, 0)]);
    assert_eq!(rig.get(0), 0x0302_0100);
    assert_eq!(rig.raised(), (0, 0));
}

/// Quirk 1 of the DMA steps: zeros fill the last unit after the length, and
/// the drive keeps its bytes for the next transfer.
#[test]
fn an_uneven_length_from_the_disc() {
    let done = (1 << normal::GD_DMA_DONE, 0);
    let start = |length| {
        [
            (G1 + 0x04, MAIN),
            (G1 + 0x08, length),
            (G1 + 0x0C, 1),
            (G1 + 0x14, 1),
            (G1 + 0x18, 1),
        ]
    };
    for (length, units, words) in [(1, 1, 1), (31, 1, 16), (32, 1, 16), (33, 2, 17)] {
        let mut rig = Rig::new();
        rig.elapse();
        let media = &rig.media;
        rig.board.with_drive(|drive| drive.settle(Some(media)));
        rig.packet([0; 12]);
        while rig.board.drive.wait().is_some() {
            rig.elapse();
        }
        rig.packet(READ_SECTOR);
        rig.elapse();
        assert_eq!(rig.board.drive.dma_ready(), 2048);
        assert!(rig.main.fill(0, 128, 0xFF));

        rig.set(&start(length));
        assert_eq!(rig.run(Channel::Drive), units, "{length}");
        assert_eq!(rig.raised(), done, "{length}");
        assert_eq!(rig.get(G1 + 0x08), length);
        assert_eq!(rig.get(G1 + 0xF8), units * 32);
        let (sent, end) = (length as usize, units as usize * 32);
        let memory = rig.main.bytes();
        assert!(memory[..sent].iter().all(|&byte| byte == 2), "{length}");
        assert!(memory[sent..end].iter().all(|&byte| byte == 0), "{length}");
        assert!(memory[end..128].iter().all(|&byte| byte == 0xFF));

        // The rest of the sector, whose last unit is not full either.
        let rest = 2048 - words * 2;
        assert_eq!(rig.board.drive.dma_ready(), rest);
        rig.set(&start(u32::try_from(rest).expect("a sector")));
        assert_eq!(rig.run(Channel::Drive) as usize, rest.div_ceil(32));
        assert_eq!(rig.raised(), done, "{length}");
        let memory = rig.main.bytes();
        assert!(memory[..rest].iter().all(|&byte| byte == 2), "{length}");
        assert_eq!(rig.board.drive.dma_ready(), 0);
    }
}

#[test]
fn requests_for_the_owner() {
    let mut rig = Rig::new();
    let nothing = Requests::default();
    rig.set(&[(SYSTEM + 0x90, 0x7610)]);
    assert_eq!(rig.board.take_requests(), nothing);
    rig.set(&[(CORE + 0x14, 1), (CORE + 8, 0)]);
    let requests = rig.board.take_requests();
    assert!(requests.render && !requests.reset);
    assert_eq!(rig.board.take_requests(), nothing);
    assert!(rig.board.start_render(Duration {
        isp: 10,
        tsp: 20,
        video: 30
    }));
    rig.board.render(20);
    let ends = 1 << normal::RENDER_DONE_ISP | 1 << normal::RENDER_DONE_TSP;
    assert_eq!(rig.raised(), (ends, 0));

    rig.set(&[(MAIN, 5), (SYSTEM + 0x90, 0x7611)]);
    assert!(rig.board.take_requests().reset);
    let drive = GdRom::new(Identity::BLANK, None);
    rig.board.reset(drive);
    assert_eq!(rig.get(CORE + 8), 7);
    assert_eq!(rig.get(MAIN), 5);
}

#[test]
fn the_sound_chip_interrupts() {
    let mut rig = Rig::new();
    let chip = 0x0070_0000;
    // The software interrupt for the main processor, bit 5.
    rig.set(&[
        (SYSTEM + 0x114, 2),
        (chip + 0x28B4, 1 << 5),
        (chip + 0x28B8, 1 << 5),
    ]);
    assert_eq!(rig.get(EXTERNAL), 2);
    assert_eq!(rig.board.irq.highest_pending(), Some(Level::L2));
    rig.set(&[(chip + 0x28BC, 1 << 5)]);
    assert_eq!(rig.get(EXTERNAL), 0);
    let mut memory = Memories {
        boot: &[],
        flash: &mut block(0),
        main: &mut block(0),
        texture: &mut block(0),
        sound: &mut rig.sound,
    };
    assert_eq!(rig.board.sample([0; 2], &mut memory), [0; 2]);
}
