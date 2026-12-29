// SPDX-License-Identifier: MPL-2.0
use crate::{
    cart::{
        ADDR_AUTO_ADVANCE_BIT, CART_ID_CLK_BIT, CART_ID_CS_BIT, CART_ID_DATA_BIT,
        CART_ID_RETURN_BIT, CART_ID_RST_BIT, CartError, Cartridge, CartridgeDescriptor,
        CartridgeImage, CartridgeState, G1_TICKS_PER_BYTE, G1_TICKS_PER_UNIT, G1Direction,
        G1DmaRequest, G1Error, G1Poll, M2_STACK_SELECT_BIT, MAX_CART_BYTES, MediaProfile,
        ProtectionDevice, ProtectionMaterial, REG_CART_ID_IN, REG_CART_ID_OUT, REG_DMA_ADDR_HI,
        REG_DMA_ADDR_LO, REG_DMA_COUNT, REG_PIO_ADDR_HI, REG_PIO_ADDR_LO, REG_PIO_DATA,
    },
    io::{
        ANALOG_CENTER, AUDIO_REF_HZ, AUDIO_REF_PERIOD, BUS_HZ, BUS_PERIOD, CABINET_COIN1,
        CABINET_COIN2, CABINET_SERVICE, CABINET_TEST, CABINET_TILT, CORE_HZ, CORE_PERIOD,
        DEFAULT_EEPROM_TIMING, DOT_FULL_HZ, DOT_FULL_PERIOD, DOT_HALF_HZ, DOT_HALF_PERIOD,
        EEPROM_BYTES, GRID_DOMAIN, GRID_HZ, GRID_RATIO, HOST_SAMPLE_HZ, HOST_SAMPLE_PERIOD,
        JVS_115200_HZ, JVS_115200_PERIOD, JVS_BROADCAST_ADDR, JVS_CMD_ADD_COIN, JVS_CMD_CMD_REV,
        JVS_CMD_COMM_REV, JVS_CMD_FEATURES, JVS_CMD_IO_IDENT, JVS_CMD_JVS_REV, JVS_CMD_MAIN_ID,
        JVS_CMD_READ_ANALOG, JVS_CMD_READ_COINS, JVS_CMD_READ_SWITCHES, JVS_CMD_RESET,
        JVS_CMD_RESET_ARG, JVS_CMD_SET_ADDR, JVS_CMD_SUB_COIN, JVS_CMD_WRITE_GPO,
        JVS_CMD_WRITE_GPO_BIT, JVS_HOST_ADDR, JVS_MARK, JVS_MAX_PAYLOAD, JVS_REPORT_OK,
        JVS_REPORT_PARAM_ERR, JVS_STATUS_OK, JVS_STATUS_UNKNOWN_CMD, JVS_SYNC, JvsFrameError,
        JvsIoNode, JvsIoState, JvsPacket, MAPLE_2M_HZ, MAPLE_2M_PERIOD, MIE_GPIO3_CLK_BIT,
        MIE_GPIO3_CS_BIT, MIE_GPIO3_DI_BIT, MODULE_HZ, MODULE_PERIOD, NATIVE_SAMPLE_HZ,
        NATIVE_SAMPLE_PERIOD, NaomiEeproms, NaomiEepromsState, PLAYER_DOWN, PLAYER_LEFT,
        PLAYER_PUSH1, PLAYER_PUSH2, PLAYER_PUSH3, PLAYER_PUSH4, PLAYER_PUSH5, PLAYER_PUSH6,
        PLAYER_PUSH7, PLAYER_RIGHT, PLAYER_SERVICE, PLAYER_START, PLAYER_UP, SH4_EEPROM_CLK_BIT,
        SH4_EEPROM_CS_BIT, SH4_EEPROM_DI_BIT, TYPE1_COIN_MODULUS, TYPE1_GPO_MASK, TYPE1_IO_IDENT,
        decode_jvs_frame, encode_jvs_frame,
    },
    memory::{
        BOOT_ROM_BASE, BOOT_ROM_BYTES, BOOT_ROM_END, BoardConfig, BoardGeneration, BoardMemory,
        BoardMemoryState, BoardRegion, ClxUnit, ELAN_RAM_BASE, ELAN_RAM_END, HOLLY_DMA_B_BASE,
        HOLLY_DMA_B_END, MAIN_RAM_BASE, MAIN_RAM_END, MAIN_RAM_MIRROR_BASE, MAIN_RAM_MIRROR_END,
        MemoryError, MemoryTarget, MonitorMode, SRAM_BASE, SRAM_END, SW1_MONITOR_31KHZ_BIT,
        VRAM_A_NARROW_BASE, VRAM_A_NARROW_END, VRAM_A_WIDE_BASE, VRAM_A_WIDE_END,
        VRAM_B_NARROW_END, VRAM_B_WIDE_BASE, VRAM_B_WIDE_END, VramView, WAVE_RAM_BASE,
        WAVE_RAM_END, WriteOutcome, decode_address, narrow_to_wide_vram_offset,
    },
};
use alloc::{vec, vec::Vec};
use top_eeprom_93c46::{Organization, State as Eeprom93c46State};
use top_state::{Get, MemId, Pod, Put, StateError};
use top_time::DomainId;

struct WireBuf(Vec<u8>);
impl Put for WireBuf {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

struct WireReader<'a>(&'a [u8]);
impl Get for WireReader<'_> {
    fn get<const N: usize>(&mut self) -> Result<[u8; N], StateError> {
        if self.0.len() < N {
            return Err(StateError::Truncated);
        }
        let (head, tail) = self.0.split_at(N);
        let mut out = [0u8; N];
        out.copy_from_slice(head);
        self.0 = tail;
        Ok(out)
    }
}

fn pod_roundtrip<T: Pod + Copy>(value: T, mut target: T) -> T {
    let mut buf = WireBuf(Vec::new());
    value.put(&mut buf);
    assert_eq!(buf.0.len(), T::WIRE_LEN);
    let mut reader = WireReader(&buf.0);
    target.get(&mut reader).unwrap();
    assert!(reader.0.is_empty());
    target
}

// ---------------------------------------------------------------------------
// Memory geometry, straps, SRAM vs flash, boundaries & POD state tests
// ---------------------------------------------------------------------------

#[test]
fn board_config_and_generation_capacities_match_spec() {
    assert_eq!(BoardGeneration::Naomi1.clx_count(), 1);
    assert!(!BoardGeneration::Naomi1.has_elan());
    assert_eq!(BoardGeneration::Naomi1.main_ram_bytes(), 32 * 1024 * 1024);
    assert_eq!(
        BoardGeneration::Naomi1.vram_bytes_per_chip(),
        16 * 1024 * 1024
    );
    assert_eq!(BoardGeneration::Naomi1.total_vram_bytes(), 16 * 1024 * 1024);
    assert_eq!(BoardGeneration::Naomi1.elan_ram_bytes(), 0);
    assert_eq!(BoardGeneration::Naomi1.wave_ram_bytes(), 8 * 1024 * 1024);
    assert_eq!(BoardGeneration::Naomi1.boot_rom_bytes(), 2 * 1024 * 1024);
    assert_eq!(BoardGeneration::Naomi1.sram_bytes(), 32 * 1024);

    assert_eq!(BoardGeneration::Naomi2.clx_count(), 2);
    assert!(BoardGeneration::Naomi2.has_elan());
    assert_eq!(BoardGeneration::Naomi2.total_vram_bytes(), 32 * 1024 * 1024);
    assert_eq!(BoardGeneration::Naomi2.elan_ram_bytes(), 32 * 1024 * 1024);

    let cfg_31 = BoardConfig::new(
        BoardGeneration::Naomi1,
        BoardRegion::Japan,
        MonitorMode::Vga31kHz,
    );
    assert_eq!(cfg_31.sw1_bits, SW1_MONITOR_31KHZ_BIT);
    assert!(cfg_31.monitor.sw1_1_high());
    assert!(cfg_31.validate().is_ok());

    let cfg_15 = BoardConfig::new(
        BoardGeneration::Naomi2,
        BoardRegion::Export,
        MonitorMode::Rgb15kHz,
    );
    assert_eq!(cfg_15.sw1_bits, 0);
    assert!(!cfg_15.monitor.sw1_1_high());
    assert!(cfg_15.validate().is_ok());

    let cfg_sw = BoardConfig::with_sw1(BoardGeneration::Naomi1, BoardRegion::Usa, 0b1011).unwrap();
    assert_eq!(cfg_sw.monitor, MonitorMode::Vga31kHz);
    assert_eq!(
        BoardConfig::with_sw1(BoardGeneration::Naomi1, BoardRegion::Usa, 0x10),
        Err(MemoryError::InvalidConfig)
    );

    // Contradictory SW1:1 vs monitor strap rejected.
    let bad = BoardConfig {
        generation: BoardGeneration::Naomi1,
        region: BoardRegion::Korea,
        monitor: MonitorMode::Vga31kHz,
        sw1_bits: 0,
    };
    assert_eq!(bad.validate(), Err(MemoryError::InvalidConfig));
    assert_eq!(
        BoardMemory::erased(bad).err(),
        Some(MemoryError::InvalidConfig)
    );
}

#[test]
fn first_and_last_byte_of_every_ram_block_and_image_edge_naomi1() {
    let cfg = BoardConfig::new(
        BoardGeneration::Naomi1,
        BoardRegion::Japan,
        MonitorMode::Vga31kHz,
    );
    let mut rom = vec![0xEE; BOOT_ROM_BYTES];
    rom[0] = 0x11;
    rom[BOOT_ROM_BYTES - 1] = 0x99;

    assert_eq!(
        BoardMemory::new(cfg, &rom[..BOOT_ROM_BYTES - 1]).err(),
        Some(MemoryError::WrongLength)
    );

    let mut mem = BoardMemory::new(cfg, &rom).unwrap();

    // Boot EPROM first & last byte.
    assert_eq!(mem.read_byte(BOOT_ROM_BASE), Some(0x11));
    assert_eq!(mem.read_byte(BOOT_ROM_END), Some(0x99));

    // Battery SRAM first, last, and edge immediately after (0x0020_8000 unmapped).
    assert_eq!(mem.write_byte(SRAM_BASE, 0xA1), WriteOutcome::Written);
    assert_eq!(mem.write_byte(SRAM_END, 0xA2), WriteOutcome::Written);
    assert_eq!(mem.read_byte(SRAM_BASE), Some(0xA1));
    assert_eq!(mem.read_byte(SRAM_END), Some(0xA2));
    assert_eq!(mem.read_byte(SRAM_END + 1), None);
    assert_eq!(mem.write_byte(SRAM_END + 1, 0x55), WriteOutcome::Unmapped);
    assert_eq!(mem.read_byte(0x0021_FFFF), None); // Dreamcast flash end is unmapped.

    // AICA 8 MiB wave RAM first, above-2MiB, last, and edges.
    assert_eq!(mem.read_byte(WAVE_RAM_BASE - 1), None);
    assert_eq!(mem.write_byte(WAVE_RAM_BASE, 0xB1), WriteOutcome::Written);
    assert_eq!(
        mem.write_byte(WAVE_RAM_BASE + 0x0020_0000, 0xB2),
        WriteOutcome::Written
    );
    assert_eq!(mem.write_byte(WAVE_RAM_END, 0xB3), WriteOutcome::Written);
    assert_eq!(mem.read_byte(WAVE_RAM_BASE), Some(0xB1));
    assert_eq!(mem.read_byte(WAVE_RAM_BASE + 0x0020_0000), Some(0xB2));
    assert_eq!(mem.read_byte(WAVE_RAM_END), Some(0xB3));
    assert_eq!(mem.read_byte(WAVE_RAM_END + 1), None);

    // CLX2 A 16 MiB VRAM wide view first & last byte, plus NAOMI 1 +0x0200_0000 mirror.
    assert_eq!(
        mem.write_byte(VRAM_A_WIDE_BASE, 0xC1),
        WriteOutcome::Written
    );
    assert_eq!(mem.write_byte(VRAM_A_WIDE_END, 0xC2), WriteOutcome::Written);
    assert_eq!(mem.read_byte(VRAM_A_WIDE_BASE), Some(0xC1));
    assert_eq!(mem.read_byte(VRAM_A_WIDE_END), Some(0xC2));
    assert_eq!(mem.read_byte(VRAM_B_WIDE_BASE), Some(0xC1)); // NAOMI 1 mirrors A!
    assert_eq!(mem.read_byte(VRAM_B_WIDE_END), Some(0xC2));

    // Coherent narrow VRAM working hypothesis (U-5841):
    // narrow 0x0040_0000 -> wide 0x0000_0004; narrow 0x0080_0000 -> wide 0x0080_0000.
    assert_eq!(narrow_to_wide_vram_offset(0x0040_0000), 0x0000_0004);
    assert_eq!(narrow_to_wide_vram_offset(0x0080_0000), 0x0080_0000);
    assert_eq!(narrow_to_wide_vram_offset(0x00FF_FFFF), 0x00FF_FFFF);
    assert_eq!(
        mem.write_byte(VRAM_A_NARROW_BASE + 0x0040_0000, 0xD4),
        WriteOutcome::Written
    );
    assert_eq!(mem.read_byte(VRAM_A_WIDE_BASE + 0x0000_0004), Some(0xD4));
    assert_eq!(
        mem.write_byte(VRAM_A_NARROW_BASE + 0x0080_0000, 0xD8),
        WriteOutcome::Written
    );
    assert_eq!(mem.read_byte(VRAM_A_WIDE_BASE + 0x0080_0000), Some(0xD8));
    assert_eq!(mem.read_byte(VRAM_A_NARROW_END), Some(0xC2));
    assert_eq!(mem.read_byte(VRAM_B_NARROW_END), Some(0xC2)); // NAOMI 1 mirrors A!

    // NAOMI 2 ELAN RAM is unmapped on NAOMI 1.
    assert_eq!(mem.read_byte(ELAN_RAM_BASE), None);
    assert_eq!(mem.write_byte(ELAN_RAM_BASE, 0xEE), WriteOutcome::Unmapped);

    // 32 MiB main RAM first, upper-16MiB, last, and +0x0200_0000 mirror.
    assert_eq!(mem.write_byte(MAIN_RAM_BASE, 0xE1), WriteOutcome::Written);
    assert_eq!(
        mem.write_byte(MAIN_RAM_BASE + 0x0100_0000, 0xE2),
        WriteOutcome::Written
    );
    assert_eq!(mem.write_byte(MAIN_RAM_END, 0xE3), WriteOutcome::Written);
    assert_eq!(mem.read_byte(MAIN_RAM_BASE), Some(0xE1));
    assert_eq!(mem.read_byte(MAIN_RAM_BASE + 0x0100_0000), Some(0xE2));
    assert_eq!(mem.read_byte(MAIN_RAM_END), Some(0xE3));
    assert_eq!(mem.read_byte(MAIN_RAM_MIRROR_BASE), Some(0xE1));
    assert_eq!(mem.read_byte(MAIN_RAM_MIRROR_END), Some(0xE3));
    assert_eq!(mem.read_byte(MAIN_RAM_MIRROR_END + 1), None);

    // Verify canonical MemId ordering across all NAOMI 1 blocks.
    let mut ids = Vec::new();
    mem.visit_blocks(|b| ids.push(b.id()));
    assert_eq!(ids.len(), 4);
    assert!(MemId::ordered(&ids));
}

#[test]
fn holly_dma_b_decodes_consistently_on_naomi1_and_naomi2() {
    // NAOMI 1 mirrors +0x0200_0000 windows (including 0x025F_7C00..=0x025F_7FFF) to CLX2 A
    // with the same chip-A DMA offset (0x0800..=0x0BFF), while NAOMI 2 decodes CLX2 B.
    assert_eq!(
        decode_address(BoardGeneration::Naomi1, HOLLY_DMA_B_BASE),
        MemoryTarget::HollyDma {
            chip: ClxUnit::A,
            offset: 0x0800,
            mirror: true,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi1, HOLLY_DMA_B_END),
        MemoryTarget::HollyDma {
            chip: ClxUnit::A,
            offset: 0x0BFF,
            mirror: true,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi1, 0x005F_7C00),
        MemoryTarget::HollyDma {
            chip: ClxUnit::A,
            offset: 0x0800,
            mirror: false,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi2, HOLLY_DMA_B_BASE),
        MemoryTarget::HollyDma {
            chip: ClxUnit::B,
            offset: 0x0000,
            mirror: false,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi2, HOLLY_DMA_B_END),
        MemoryTarget::HollyDma {
            chip: ClxUnit::B,
            offset: 0x03FF,
            mirror: false,
        }
    );
}

#[test]
fn naomi2_decodes_clx_b_and_elan_explicitly_before_aliasing() {
    let cfg = BoardConfig::new(
        BoardGeneration::Naomi2,
        BoardRegion::Japan,
        MonitorMode::Rgb15kHz,
    );
    let mut mem = BoardMemory::erased(cfg).unwrap();

    // Decode check: NAOMI 2 resolves CLX2 B and ELAN explicitly (mirror = false).
    assert_eq!(
        decode_address(BoardGeneration::Naomi2, VRAM_B_WIDE_BASE),
        MemoryTarget::Vram {
            chip: ClxUnit::B,
            view: VramView::Wide,
            offset: 0,
            mirror: false,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi1, VRAM_B_WIDE_BASE),
        MemoryTarget::Vram {
            chip: ClxUnit::A,
            view: VramView::Wide,
            offset: 0,
            mirror: true,
        }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi2, ELAN_RAM_BASE),
        MemoryTarget::ElanRam { offset: 0 }
    );
    assert_eq!(
        decode_address(BoardGeneration::Naomi1, ELAN_RAM_BASE),
        MemoryTarget::Unmapped
    );

    // Separate backing stores for CLX2 A vs CLX2 B and ELAN RAM first/last bytes.
    assert_eq!(
        mem.write_byte(VRAM_A_WIDE_BASE, 0x1A),
        WriteOutcome::Written
    );
    assert_eq!(
        mem.write_byte(VRAM_B_WIDE_BASE, 0x2B),
        WriteOutcome::Written
    );
    assert_eq!(mem.write_byte(VRAM_B_WIDE_END, 0x3B), WriteOutcome::Written);
    assert_eq!(mem.read_byte(VRAM_A_WIDE_BASE), Some(0x1A));
    assert_eq!(mem.read_byte(VRAM_B_WIDE_BASE), Some(0x2B));
    assert_eq!(mem.read_byte(VRAM_B_WIDE_END), Some(0x3B));
    assert_eq!(mem.read_byte(VRAM_B_NARROW_END), Some(0x3B));

    assert_eq!(mem.read_byte(ELAN_RAM_BASE - 1), None); // ELAN command ingress, not RAM
    assert_eq!(mem.write_byte(ELAN_RAM_BASE, 0x71), WriteOutcome::Written);
    assert_eq!(mem.write_byte(ELAN_RAM_END, 0x72), WriteOutcome::Written);
    assert_eq!(mem.write_byte(MAIN_RAM_BASE, 0x88), WriteOutcome::Written);
    assert_eq!(mem.read_byte(ELAN_RAM_BASE), Some(0x71));
    assert_eq!(mem.read_byte(ELAN_RAM_END), Some(0x72));
    assert_eq!(ELAN_RAM_END + 1, MAIN_RAM_BASE);
    assert_eq!(mem.read_byte(ELAN_RAM_END + 1), Some(0x88)); // adjacent Main RAM, distinct from ELAN RAM!

    // Disabling CLX2 B hides B without affecting A.
    assert!(mem.set_clx_b_enabled(false));
    assert_eq!(mem.read_byte(VRAM_B_WIDE_BASE), None);
    assert_eq!(
        mem.write_byte(VRAM_B_WIDE_BASE, 0x99),
        WriteOutcome::Unmapped
    );
    assert_eq!(mem.read_byte(VRAM_A_WIDE_BASE), Some(0x1A));
    assert!(mem.set_clx_b_enabled(true));
    assert_eq!(mem.read_byte(VRAM_B_WIDE_BASE), Some(0x2B));

    // Canonical MemId ordering across all 6 NAOMI 2 blocks.
    let mut ids = Vec::new();
    mem.visit_blocks(|b| ids.push(b.id()));
    assert_eq!(ids.len(), 6);
    assert!(MemId::ordered(&ids));
}

#[test]
fn sram_vs_flash_write_distinction_and_side_effect_free_peek() {
    let cfg = BoardConfig::new(
        BoardGeneration::Naomi1,
        BoardRegion::Export,
        MonitorMode::Vga31kHz,
    );
    let mut rom = vec![0x42; BOOT_ROM_BYTES];
    rom[0] = 0xDE;
    rom[1] = 0xAD;
    let mut mem = BoardMemory::new(cfg, &rom).unwrap();

    // Writing Dreamcast/JEDEC flash unlock bytes to IC27 boot EPROM does NOT
    // mutate EPROM or enter flash identify mode.
    assert_eq!(
        mem.write_byte(BOOT_ROM_BASE + 0x555, 0xAA),
        WriteOutcome::ReadOnlyIgnored
    );
    assert_eq!(
        mem.write_byte(BOOT_ROM_BASE + 0x2AA, 0x55),
        WriteOutcome::ReadOnlyIgnored
    );
    assert_eq!(
        mem.write_byte(BOOT_ROM_BASE + 0x555, 0x90),
        WriteOutcome::ReadOnlyIgnored
    );
    assert_eq!(mem.state().ignored_boot_rom_writes, 3);
    assert_eq!(mem.read_byte(BOOT_ROM_BASE), Some(0xDE));
    assert_eq!(mem.read_byte(BOOT_ROM_BASE + 1), Some(0xAD));
    assert_eq!(mem.read_byte(BOOT_ROM_BASE + 0x555), Some(0x42));

    // Writing the exact same JEDEC bytes to 32 KiB battery SRAM stores literal
    // bytes directly with zero flash unlock / ID state.
    assert_eq!(
        mem.write_byte(SRAM_BASE + 0x555, 0xAA),
        WriteOutcome::Written
    );
    assert_eq!(
        mem.write_byte(SRAM_BASE + 0x2AA, 0x55),
        WriteOutcome::Written
    );
    assert_eq!(
        mem.write_byte(SRAM_BASE + 0x555, 0x90),
        WriteOutcome::Written
    );
    assert_eq!(mem.read_byte(SRAM_BASE + 0x555), Some(0x90));
    assert_eq!(mem.read_byte(SRAM_BASE + 0x2AA), Some(0x55));
    assert_eq!(mem.read_byte(SRAM_BASE), Some(0x00));

    // Boundary-checked aligned reads/writes reject misaligned & cross-region accesses.
    assert_eq!(
        mem.write_u16_le(SRAM_BASE + 1, 0x1234),
        WriteOutcome::Unmapped
    );
    assert_eq!(mem.read_u16_le(SRAM_BASE + 1), None);
    assert_eq!(
        mem.write_u32_le(SRAM_END - 1, 0x1234_5678),
        WriteOutcome::Unmapped
    );
    assert_eq!(mem.read_u32_le(SRAM_END - 1), None);
    assert!(!mem.write_ram_slice(SRAM_END - 1, &[1, 2, 3, 4]));
    assert_eq!(mem.read_byte(SRAM_END), Some(0x00)); // no partial write

    // Side-effect-free peek leaves state and counters unchanged.
    let before = mem.save_state();
    assert_eq!(mem.peek_byte(BOOT_ROM_BASE), Some(0xDE));
    assert_eq!(mem.peek_byte(SRAM_BASE + 0x555), Some(0x90));
    let mut slice = [0u8; 4];
    assert!(mem.peek_slice(BOOT_ROM_BASE, &mut slice));
    assert_eq!(slice, [0xDE, 0xAD, 0x42, 0x42]);
    assert!(!mem.peek_slice(SRAM_END - 1, &mut slice));
    assert_eq!(mem.save_state(), before);

    // POD round-trip and validation.
    let restored = pod_roundtrip(before, BoardMemoryState::reset_state(cfg));
    assert_eq!(restored, before);
    assert!(mem.load_state(restored).is_ok());

    let mut bad_clx_b = restored;
    bad_clx_b.clx_b_enabled = true;
    assert_eq!(mem.load_state(bad_clx_b), Err(StateError::InvalidScalar));

    let mut bad_gen = restored;
    bad_gen.config.generation = BoardGeneration::Naomi2;
    assert_eq!(mem.load_state(bad_gen), Err(StateError::InvalidScalar));
    assert_eq!(mem.save_state(), before); // live state untouched on error
}

// ---------------------------------------------------------------------------
// G1 cartridge, latches, PIO/DMA, mid-burst restore & protection tests
// ---------------------------------------------------------------------------

#[test]
fn sparse_512mib_cart_rejects_bad_sockets_and_serves_edges() {
    assert_eq!(
        CartridgeImage::new(CartridgeDescriptor::plain(), MAX_CART_BYTES + 1, 0xFF).err(),
        Some(CartError::ExceedsMaxSize)
    );

    let mut img = CartridgeImage::new(CartridgeDescriptor::plain(), MAX_CART_BYTES, 0xFF).unwrap();
    assert_eq!(
        img.place_socket(0, Vec::new().into_boxed_slice()),
        Err(CartError::SocketOutOfBounds)
    );
    assert_eq!(
        img.place_socket(
            u32::try_from(MAX_CART_BYTES - 2).unwrap(),
            vec![1, 2, 3, 4].into_boxed_slice()
        ),
        Err(CartError::SocketOutOfBounds)
    );

    img.place_socket(0, vec![0x34, 0x12, 0x78, 0x56].into_boxed_slice())
        .unwrap();
    assert_eq!(
        img.place_socket(2, vec![0xAA; 4].into_boxed_slice()),
        Err(CartError::OverlappingSocket)
    );
    let last_base = u32::try_from(MAX_CART_BYTES - 4).unwrap();
    img.place_socket(last_base, vec![0xFE, 0xCA, 0xEF, 0xBE].into_boxed_slice())
        .unwrap();

    assert_eq!(img.socket_count(), 2);
    assert_eq!(img.read_u16_le(0), 0x1234);
    assert_eq!(img.read_byte(4), 0xFF); // sparse gap
    assert_eq!(img.read_u16_le(u64::from(last_base) + 2), 0xBEEF);
    assert_eq!(img.read_byte(MAX_CART_BYTES as u64), 0xFF); // past 512 MiB
}

#[test]
fn g1_pio_fixed_vs_advancing_and_side_effect_free_peek() {
    let mut img = CartridgeImage::new(CartridgeDescriptor::plain(), 0x1000, 0xFF).unwrap();
    let payload: Vec<u8> = (0u8..64).collect();
    img.place_socket(0x100, payload.into_boxed_slice()).unwrap();

    let mut cart = Cartridge::new(img);

    // Fixed mode (bit 31 = 0): PIO reads repeat same word without advancing.
    assert!(cart.write_reg(REG_PIO_ADDR_HI, 0x0000));
    assert!(cart.write_reg(REG_PIO_ADDR_LO, 0x0100));
    assert!(!cart.state().pio_advancing());
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(Some(0x0100)));
    assert_eq!(cart.read_reg(REG_PIO_DATA), Ok(Some(0x0100)));
    assert_eq!(cart.effective_pio_offset(), 0x0100);
    assert_eq!(cart.state().pio_word_count, 2);

    // Advancing mode (bit 31 = 1): each read advances offset by +2 bytes.
    assert!(cart.write_reg(REG_PIO_ADDR_HI, 0x8000));
    assert!(cart.state().pio_advancing());
    assert_eq!(cart.effective_pio_offset(), 0x0100);

    // Debugger peek MUST NOT advance pio_addr, word count, or touch serial pins.
    assert!(cart.write_reg(REG_CART_ID_OUT, CART_ID_CS_BIT | CART_ID_CLK_BIT));
    cart.set_cart_id_return(true);
    let snap = cart.save_state();
    assert_eq!(cart.peek_reg(REG_PIO_DATA), Some(0x0100));
    assert_eq!(cart.peek_reg(REG_PIO_DATA), Some(0x0100));
    assert_eq!(cart.peek_reg(REG_CART_ID_IN), Some(CART_ID_RETURN_BIT));
    assert_eq!(
        cart.peek_reg(REG_CART_ID_OUT),
        Some(CART_ID_CS_BIT | CART_ID_CLK_BIT)
    );
    assert_eq!(cart.save_state(), snap);

    // Real PIO reads advance by 2 bytes each while preserving bit 31.
    assert_eq!(cart.read_pio(), Ok(0x0100));
    assert_eq!(cart.effective_pio_offset(), 0x0102);
    assert!(cart.state().pio_advancing());
    assert_eq!(cart.read_pio(), Ok(0x0302));
    assert_eq!(cart.effective_pio_offset(), 0x0104);
    assert_eq!(cart.state().pio_word_count, 4);

    // DMA latch remained completely independent of PIO writes/reads.
    assert_eq!(cart.state().dma_addr, 0);
    assert!(cart.write_reg(REG_CART_ID_OUT, CART_ID_DATA_BIT | CART_ID_RST_BIT));
    assert_eq!(
        cart.read_reg(REG_CART_ID_OUT),
        Ok(Some(CART_ID_DATA_BIT | CART_ID_RST_BIT))
    );
}

#[test]
fn g1_dma_advancing_aligned_burst_tail_upper_ram_irq_and_mid_burst_restore() {
    let mut img = CartridgeImage::new(CartridgeDescriptor::plain(), 0x2000, 0xFF).unwrap();
    let rom_data: Vec<u8> = (0u8..96)
        .map(|i| i.wrapping_mul(3).wrapping_add(5))
        .collect();
    img.place_socket(0x0400, rom_data.clone().into_boxed_slice())
        .unwrap();

    let cfg = BoardConfig::new(
        BoardGeneration::Naomi1,
        BoardRegion::Japan,
        MonitorMode::Vga31kHz,
    );
    let mut mem = BoardMemory::erased(cfg).unwrap();

    let mut cart = Cartridge::new(img);
    // Program DMA advancing mode at offset 0x0400 and board count = 2 blocks (64 B).
    let dma_src = ADDR_AUTO_ADVANCE_BIT | 0x0400;
    assert!(cart.write_reg(REG_DMA_ADDR_HI, (dma_src >> 16) as u16));
    assert!(cart.write_reg(REG_DMA_ADDR_LO, (dma_src & 0xFFFF) as u16));
    assert!(cart.write_reg(REG_DMA_COUNT, 2));
    assert_eq!(cart.board_dma_budget_bytes(), 64);

    // Assert external board IRQ independently before DMA starts.
    cart.set_ext_irq(true);

    // Transfer 67 bytes (32 + 32 + 3 tail) into NAOMI upper 16 MiB main RAM!
    let dest_base = MAIN_RAM_BASE + 0x0100_0200; // 0x0D00_0200
    let req = G1DmaRequest {
        dest: dest_base,
        length: 67,
        direction: G1Direction::FromCart,
        allowed_range: Some((MAIN_RAM_BASE, MAIN_RAM_END + 1)),
    };
    let t0 = 1_000_000u64;
    cart.start_dma(t0, req).unwrap();
    assert!(cart.is_dma_busy());
    assert!(!cart.dma_irq_pending());
    assert_eq!(cart.next_dma_deadline(), Some(t0 + G1_TICKS_PER_UNIT));

    // Poll before deadline is side-effect-free Pending.
    assert_eq!(
        cart.poll_dma(t0 + G1_TICKS_PER_UNIT - 1),
        G1Poll::Pending {
            next_deadline: t0 + G1_TICKS_PER_UNIT,
        }
    );
    let mut buf = [0u8; 32];
    assert_eq!(
        cart.commit_dma_unit(t0 + G1_TICKS_PER_UNIT - 1, &mut buf),
        Err(G1Error::NotReady)
    );

    // Commit burst 1 (32 bytes) at t1.
    let t1 = t0 + G1_TICKS_PER_UNIT;
    let c1 = cart.commit_dma_unit(t1, &mut buf).unwrap();
    assert_eq!(c1.dest, dest_base);
    assert_eq!(c1.len, 32);
    assert!(!c1.completed);
    assert!(!c1.dma_irq_raised);
    assert!(mem.write_ram_slice(c1.dest, &buf[..c1.len]));

    // Mid-burst POD save & restore onto a cloned cartridge instance!
    let mid_state = cart.save_state();
    let wire_state = pod_roundtrip(mid_state, CartridgeState::reset_state());
    assert_eq!(wire_state, mid_state);

    let mut img_clone = CartridgeImage::new(CartridgeDescriptor::plain(), 0x2000, 0xFF).unwrap();
    img_clone
        .place_socket(0x0400, rom_data.clone().into_boxed_slice())
        .unwrap();
    let mut cart_restored = Cartridge::new(img_clone);
    cart_restored.load_state(wire_state).unwrap();

    // Finish burst 2 (32 B) + tail (3 B) on BOTH original and restored instances.
    let t2 = t1 + G1_TICKS_PER_UNIT;
    let mut b2_orig = [0u8; 32];
    let mut b2_rest = [0u8; 32];
    assert_eq!(
        cart.commit_dma_unit(t2, &mut b2_orig),
        cart_restored.commit_dma_unit(t2, &mut b2_rest)
    );
    assert_eq!(b2_orig, b2_rest);
    assert!(mem.write_ram_slice(dest_base + 32, &b2_orig));

    let t3 = t2 + 3 * G1_TICKS_PER_BYTE;
    assert_eq!(
        cart.poll_dma(t3),
        G1Poll::Ready {
            dest: dest_base + 64,
            len: 3,
            is_final: true,
        }
    );
    let mut tail_orig = [0u8; 3];
    let mut tail_rest = [0u8; 3];
    let c3 = cart.commit_dma_unit(t3, &mut tail_orig).unwrap();
    let c3_r = cart_restored.commit_dma_unit(t3, &mut tail_rest).unwrap();
    assert_eq!(c3, c3_r);
    assert!(c3.completed);
    assert!(c3.dma_irq_raised);
    assert_eq!(tail_orig, tail_rest);
    assert!(mem.write_ram_slice(c3.dest, &tail_orig));

    // Verify all 67 bytes landed intact in upper 16 MiB main RAM!
    let mut verify = vec![0u8; 67];
    assert!(mem.peek_slice(dest_base, &mut verify));
    assert_eq!(verify, rom_data[..67]);
    assert_eq!(cart.save_state(), cart_restored.save_state());
    assert_eq!(cart.gdlend(), 67);
    assert_eq!(cart.gdstard(), dest_base + 67);
    assert_eq!(cart.effective_dma_offset(), 0x0400 + 67);

    // Clearing DMA IRQ preserves independent external IRQ!
    assert!(cart.dma_irq_pending());
    assert!(cart.ext_irq_pending());
    cart.clear_dma_irq();
    assert!(!cart.dma_irq_pending());
    assert!(cart.ext_irq_pending());
    cart.set_ext_irq(false);
    assert!(!cart.ext_irq_pending());
}

#[test]
fn g1_dma_fixed_mode_protection_violation_and_reset_while_open() {
    let mut img = CartridgeImage::new(CartridgeDescriptor::plain(), 0x1000, 0xFF).unwrap();
    img.place_socket(0x200, vec![0xAA, 0x55, 0x11, 0x22].into_boxed_slice())
        .unwrap();

    let mut cart = Cartridge::new(img);
    // Fixed DMA mode (bit 31 = 0) repeats word 0x55AA across 5 bytes without advancing.
    assert!(cart.write_reg(REG_DMA_ADDR_HI, 0x0000));
    assert!(cart.write_reg(REG_DMA_ADDR_LO, 0x0200));
    assert!(!cart.state().dma_advancing());
    cart.start_dma(
        0,
        G1DmaRequest {
            dest: MAIN_RAM_BASE,
            length: 5,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let mut out = [0u8; 5];
    let c = cart
        .commit_dma_unit(5 * G1_TICKS_PER_BYTE, &mut out)
        .unwrap();
    assert!(c.completed);
    assert_eq!(out, [0xAA, 0x55, 0xAA, 0x55, 0xAA]);
    assert_eq!(cart.effective_dma_offset(), 0x0200); // stationary!

    // Reverse direction rejected cleanly.
    assert_eq!(
        cart.start_dma(
            100,
            G1DmaRequest {
                dest: MAIN_RAM_BASE,
                length: 32,
                direction: G1Direction::ToCart,
                allowed_range: None,
            }
        ),
        Err(G1Error::ReverseDirection)
    );
    cart.ack_dma_status();

    // Protection violation aborts before advancing dma_addr or transferring bytes.
    assert!(cart.write_reg(REG_DMA_ADDR_HI, 0x8000));
    cart.start_dma(
        100,
        G1DmaRequest {
            dest: MAIN_RAM_BASE + 0x100,
            length: 32,
            direction: G1Direction::FromCart,
            allowed_range: Some((MAIN_RAM_BASE, MAIN_RAM_BASE + 0x110)),
        },
    )
    .unwrap();
    let mut buf = [0u8; 32];
    assert_eq!(
        cart.commit_dma_unit(100 + G1_TICKS_PER_UNIT, &mut buf),
        Err(G1Error::ProtectionViolation)
    );
    assert!(!cart.is_dma_busy());
    assert_eq!(cart.effective_dma_offset(), 0x0200);
    assert_eq!(cart.gdlend(), 0);
    cart.ack_dma_status();

    // Reset while a multi-burst DMA transfer is open aborts cleanly!
    cart.start_dma(
        200,
        G1DmaRequest {
            dest: MAIN_RAM_BASE,
            length: 64,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    assert!(cart.is_dma_busy());
    assert!(
        cart.commit_dma_unit(200 + G1_TICKS_PER_UNIT, &mut buf)
            .is_ok()
    );
    assert!(cart.is_dma_busy());

    cart.reset();
    assert!(!cart.is_dma_busy());
    assert!(!cart.dma_irq_pending());
    assert!(cart.state().aborted_on_reset());
    assert_eq!(cart.state().dma_remaining, 0);
    assert_eq!(cart.state().pio_addr, 0);
    assert_eq!(cart.state().dma_addr, 0);
}

#[test]
fn protection_profiles_report_missing_mismatched_and_readout_errors_without_faking() {
    // 1. M1 missing material: raw PIO allowed, protected DMA refused with MissingProtectionMaterial.
    let mut m1_img = CartridgeImage::new(
        CartridgeDescriptor::m1(ProtectionDevice::None, ProtectionMaterial::Missing),
        0x1000,
        0xFF,
    )
    .unwrap();
    m1_img
        .place_socket(0, vec![0x34, 0x12].into_boxed_slice())
        .unwrap();
    let mut m1 = Cartridge::new(m1_img);
    assert_eq!(m1.descriptor().profile, MediaProfile::M1);
    assert_eq!(m1.read_pio(), Ok(0x1234));
    assert_eq!(
        m1.start_dma(
            0,
            G1DmaRequest {
                dest: MAIN_RAM_BASE,
                length: 32,
                direction: G1Direction::FromCart,
                allowed_range: None,
            }
        ),
        Err(G1Error::MissingProtectionMaterial)
    );

    // 2. M4 with mismatched GD PIC16C622A instead of PIC16C621A: both PIO and DMA refused.
    let m4_mismatch_img = CartridgeImage::new(
        CartridgeDescriptor::m4(
            ProtectionDevice::Pic16c622a,
            ProtectionMaterial::VerifiedLocal,
        ),
        0x1000,
        0xFF,
    )
    .unwrap();
    let mut m4_mismatch = Cartridge::new(m4_mismatch_img);
    assert_eq!(
        m4_mismatch.read_pio(),
        Err(G1Error::MismatchedProtectionDevice)
    );
    assert_eq!(m4_mismatch.peek_reg(REG_PIO_DATA), None);
    assert_eq!(
        m4_mismatch.start_dma(
            0,
            G1DmaRequest {
                dest: MAIN_RAM_BASE,
                length: 32,
                direction: G1Direction::FromCart,
                allowed_range: None,
            }
        ),
        Err(G1Error::MismatchedProtectionDevice)
    );

    // 3. M4 with readout-only PIC record: explicit UnsupportedReadoutOnly.
    let m4_readout_img = CartridgeImage::new(
        CartridgeDescriptor::m4(
            ProtectionDevice::Pic16c621a,
            ProtectionMaterial::ReadoutOnly,
        ),
        0x1000,
        0xFF,
    )
    .unwrap();
    let mut m4_readout = Cartridge::new(m4_readout_img);
    assert_eq!(m4_readout.read_pio(), Err(G1Error::UnsupportedReadoutOnly));

    // 4. M2 fitted with 315-5881 verified local: refuses substitution with UnsupportedProtectionDevice.
    let m2_crypto_img = CartridgeImage::new(
        CartridgeDescriptor::m2(
            ProtectionDevice::Sega315_5881,
            ProtectionDevice::Sega315_5881,
            ProtectionMaterial::VerifiedLocal,
        ),
        0x1000,
        0xFF,
    )
    .unwrap();
    let mut m2_crypto = Cartridge::new(m2_crypto_img);
    assert_eq!(
        m2_crypto.read_pio(),
        Err(G1Error::UnsupportedProtectionDevice)
    );

    // 5. Unprotected M2 stack select bit 28 (+0x1000_0000) reaches second stacked PCB!
    let mut m2_plain_img = CartridgeImage::new(
        CartridgeDescriptor::m2(
            ProtectionDevice::None,
            ProtectionDevice::None,
            ProtectionMaterial::NotRequired,
        ),
        0x1000_1000,
        0xFF,
    )
    .unwrap();
    m2_plain_img
        .place_socket(M2_STACK_SELECT_BIT, vec![0xBE, 0xBA].into_boxed_slice())
        .unwrap();
    let mut m2_plain = Cartridge::new(m2_plain_img);
    assert!(m2_plain.write_reg(REG_PIO_ADDR_HI, (M2_STACK_SELECT_BIT >> 16) as u16));
    assert!(m2_plain.write_reg(REG_PIO_ADDR_LO, 0));
    assert_eq!(m2_plain.read_pio(), Ok(0xBABE));
}

// ---------------------------------------------------------------------------
// Clock grid, dual 93C46 EEPROMs (x16 & x8), JVS wire & cabinet I/O tests
// ---------------------------------------------------------------------------

#[test]
fn clock_grid_ratios_and_periods_are_exact() {
    assert_eq!(GRID_DOMAIN, DomainId::Arcade);
    assert_eq!(GRID_RATIO.numerator.get(), GRID_HZ);
    assert_eq!(GRID_RATIO.denominator.get(), 1);
    assert_eq!(CORE_HZ * CORE_PERIOD, GRID_HZ);
    assert_eq!(BUS_HZ * BUS_PERIOD, GRID_HZ);
    assert_eq!(MODULE_HZ * MODULE_PERIOD, GRID_HZ);
    assert_eq!(DOT_FULL_HZ * DOT_FULL_PERIOD, GRID_HZ);
    assert_eq!(DOT_HALF_HZ * DOT_HALF_PERIOD, GRID_HZ);
    assert_eq!(AUDIO_REF_HZ * AUDIO_REF_PERIOD, GRID_HZ);
    assert_eq!(NATIVE_SAMPLE_HZ * NATIVE_SAMPLE_PERIOD, GRID_HZ);
    assert_eq!(HOST_SAMPLE_HZ * HOST_SAMPLE_PERIOD, GRID_HZ);
    assert_eq!(MAPLE_2M_HZ * MAPLE_2M_PERIOD, GRID_HZ);
    assert_eq!(JVS_115200_HZ * JVS_115200_PERIOD, GRID_HZ);
}

fn shift_sh4_eeprom_bits(eeproms: &mut NaomiEeproms, t: &mut u64, value: u32, bit_count: u8) {
    for shift in (0..bit_count).rev() {
        let di = if (value >> shift) & 1 != 0 {
            SH4_EEPROM_DI_BIT
        } else {
            0
        };
        *t += 1_000;
        eeproms.write_mainboard_port(*t, SH4_EEPROM_CS_BIT | di);
        *t += 1_000;
        eeproms.write_mainboard_port(*t, SH4_EEPROM_CS_BIT | SH4_EEPROM_CLK_BIT | di);
    }
}

fn shift_mie_eeprom_bits(eeproms: &mut NaomiEeproms, t: &mut u64, value: u32, bit_count: u8) {
    for shift in (0..bit_count).rev() {
        let di = if (value >> shift) & 1 != 0 {
            MIE_GPIO3_DI_BIT
        } else {
            0
        };
        *t += 1_000;
        eeproms.write_mie_gpio3(*t, MIE_GPIO3_CS_BIT | di);
        *t += 1_000;
        eeproms.write_mie_gpio3(*t, MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT | di);
    }
}

#[test]
fn serial_eeproms_x16_mainboard_and_x8_mie_are_independent_and_roundtrip() {
    let mut eeproms = NaomiEeproms::erased();
    let mut t = 10_000u64;

    // 1. Mainboard x16 EEPROM: EWEN (1 + 00 + 110000 = 9 bits), then WRITE addr 5 = 0xCAFE.
    eeproms.write_mainboard_port(t, SH4_EEPROM_CS_BIT);
    shift_sh4_eeprom_bits(&mut eeproms, &mut t, 0b1_0011_0000, 9);
    t += 1_000;
    eeproms.write_mainboard_port(t, 0); // deselect

    t += 1_000;
    eeproms.write_mainboard_port(t, SH4_EEPROM_CS_BIT);
    // WRITE opcode 01, 6-bit address 0x05, 16-bit payload 0xCAFE.
    shift_sh4_eeprom_bits(&mut eeproms, &mut t, (0b1_0100_0101 << 16) | 0xCAFE, 25);
    t += 1_000;
    eeproms.write_mainboard_port(t, 0); // deselect -> starts programming busy!
    assert!(eeproms.mainboard().busy_until().is_some());

    // Mid-program POD state save & restore!
    let mid = eeproms.save_state();
    let mid_rt = pod_roundtrip(mid, NaomiEepromsState::reset_state());
    assert_eq!(mid_rt, mid);
    let mut eeproms_copy = NaomiEeproms::erased();
    eeproms_copy.load_state(mid_rt).unwrap();

    // Advance past write deadline on both -> 0xCAFE stored big-endian at word 5 (bytes 10..12).
    let done_t = t + DEFAULT_EEPROM_TIMING.write + 10_000;
    eeproms.advance(done_t);
    eeproms_copy.advance(done_t);
    assert_eq!(eeproms.mainboard_bytes()[10..12], [0xCA, 0xFE]);
    assert_eq!(eeproms_copy.mainboard_bytes()[10..12], [0xCA, 0xFE]);
    // MIE x8 EEPROM remained completely untouched!
    assert!(eeproms.mie_bytes().iter().all(|&b| b == 0xFF));

    // Read back word 5 from mainboard x16 over SH-4 port bits.
    t = done_t + 1_000;
    eeproms.write_mainboard_port(t, SH4_EEPROM_CS_BIT);
    shift_sh4_eeprom_bits(&mut eeproms, &mut t, 0b1_1000_0101, 9);
    // Dummy 0 bit appears on DO right after the last address edge!
    assert_eq!(eeproms.read_mainboard_port_do(), 0);
    let mut read_word = 0u16;
    for _ in 0..16 {
        t += 1_000;
        eeproms.write_mainboard_port(t, SH4_EEPROM_CS_BIT);
        t += 1_000;
        eeproms.write_mainboard_port(t, SH4_EEPROM_CS_BIT | SH4_EEPROM_CLK_BIT);
        read_word = (read_word << 1) | u16::from(eeproms.read_mainboard_port_do() != 0);
    }
    assert_eq!(read_word, 0xCAFE);
    t += 1_000;
    eeproms.write_mainboard_port(t, 0);

    // 2. MIE x8 EEPROM: EWEN (1 + 00 + 1100000 = 10 bits), then WRITE addr 0x2A = 0x5B.
    t += 1_000;
    eeproms.write_mie_gpio3(t, MIE_GPIO3_CS_BIT);
    shift_mie_eeprom_bits(&mut eeproms, &mut t, 0b10_0110_0000, 10);
    t += 1_000;
    eeproms.write_mie_gpio3(t, 0);

    t += 1_000;
    eeproms.write_mie_gpio3(t, MIE_GPIO3_CS_BIT);
    // WRITE opcode 01, 7-bit address 0x2A, 8-bit payload 0x5B.
    shift_mie_eeprom_bits(&mut eeproms, &mut t, (0b10_1010_1010 << 8) | 0x5B, 18);
    t += 1_000;
    eeproms.write_mie_gpio3(t, 0);
    t += DEFAULT_EEPROM_TIMING.write + 10_000;
    eeproms.advance(t);
    assert_eq!(eeproms.mie_bytes()[0x2A], 0x5B);

    // Read back byte 0x2A from MIE x8 over GPIO 3/5.
    t += 1_000;
    eeproms.write_mie_gpio3(t, MIE_GPIO3_CS_BIT);
    shift_mie_eeprom_bits(&mut eeproms, &mut t, 0b11_0010_1010, 10);
    assert_eq!(eeproms.read_mie_gpio5_do(), 0); // dummy 0
    let mut read_byte = 0u8;
    for _ in 0..8 {
        t += 1_000;
        eeproms.write_mie_gpio3(t, MIE_GPIO3_CS_BIT);
        t += 1_000;
        eeproms.write_mie_gpio3(t, MIE_GPIO3_CS_BIT | MIE_GPIO3_CLK_BIT);
        read_byte = (read_byte << 1) | u8::from(eeproms.read_mie_gpio5_do() != 0);
    }
    assert_eq!(read_byte, 0x5B);

    // Validate swapped organisation state is rejected!
    let bad = NaomiEepromsState {
        mainboard: Eeprom93c46State::reset(Organization::X8),
        mie: Eeprom93c46State::reset(Organization::X8),
    };
    assert_eq!(eeproms.load_state(bad), Err(StateError::InvalidScalar));

    // Canonical MemId ordering of EEPROM blocks.
    let mut ids = Vec::new();
    eeproms.visit_blocks(|b| {
        assert_eq!(b.len(), EEPROM_BYTES);
        ids.push(b.id());
    });
    assert!(MemId::ordered(&ids));
}

#[test]
fn jvs_wire_framing_escaping_checksum_and_errors() {
    // Synthetic example from README.md §6: node 1, payload [0x10] -> sum 0x13.
    let wire = encode_jvs_frame(0x01, &[JVS_CMD_IO_IDENT]).unwrap();
    assert_eq!(wire, vec![0xE0, 0x01, 0x02, 0x10, 0x13]);
    assert_eq!(
        decode_jvs_frame(&wire),
        Ok(JvsPacket {
            node: 0x01,
            payload: vec![JVS_CMD_IO_IDENT],
        })
    );

    // Escaped reserved bytes (0xD0 and 0xE0) inside payload AND escaped checksum!
    // Choose node=0x01, payload=[0xD0, 0xE0, 0x2B]:
    // length = 4, sum = (0x01 + 0x04 + 0xD0 + 0xE0 + 0x2B) & 0xFF = 0xE0 (must be escaped!).
    let esc_wire = encode_jvs_frame(0x01, &[0xD0, 0xE0, 0x2B]).unwrap();
    assert_eq!(
        esc_wire,
        vec![
            JVS_SYNC, 0x01, 0x04, JVS_MARK, 0xCF, JVS_MARK, 0xDF, 0x2B, JVS_MARK, 0xDF
        ]
    );
    assert_eq!(
        decode_jvs_frame(&esc_wire),
        Ok(JvsPacket {
            node: 0x01,
            payload: vec![0xD0, 0xE0, 0x2B],
        })
    );

    // Escaped checksum == 0xD0: node=0x01, payload=[0xCD], length=2, sum=0xD0.
    let d0_sum = encode_jvs_frame(0x01, &[0xCD]).unwrap();
    assert_eq!(d0_sum, vec![JVS_SYNC, 0x01, 0x02, 0xCD, JVS_MARK, 0xCF]);
    assert_eq!(
        decode_jvs_frame(&d0_sum),
        Ok(JvsPacket {
            node: 0x01,
            payload: vec![0xCD],
        })
    );

    // Error cases.
    assert_eq!(
        encode_jvs_frame(0x01, &vec![0u8; JVS_MAX_PAYLOAD + 1]),
        Err(JvsFrameError::PayloadTooLarge)
    );
    assert_eq!(decode_jvs_frame(&[]), Err(JvsFrameError::Truncated));
    assert_eq!(
        decode_jvs_frame(&[0x01, 0x02, 0x10, 0x13]),
        Err(JvsFrameError::MissingSync)
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x02, JVS_MARK]),
        Err(JvsFrameError::DanglingEscape)
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x02, JVS_MARK, 0x12, 0x00]),
        Err(JvsFrameError::InvalidEscape(0x12))
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x02, JVS_SYNC, 0x13]),
        Err(JvsFrameError::UnexpectedSync)
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x00, 0x01]),
        Err(JvsFrameError::ZeroLength)
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x03, 0x10, 0x14]),
        Err(JvsFrameError::LengthMismatch {
            expected: 3,
            actual: 2,
        })
    );
    assert_eq!(
        decode_jvs_frame(&[JVS_SYNC, 0x01, 0x02, 0x10, 0x14]),
        Err(JvsFrameError::BadChecksum {
            expected: 0x13,
            actual: 0x14,
        })
    );
}

#[test]
fn jvs_two_node_enumeration_and_identification() {
    let mut node_far = JvsIoNode::new();
    let mut node_near = JvsIoNode::new();

    // Broadcast reset (F0 D9 twice) produces no reply and clears addresses.
    let reset_wire =
        encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_RESET, JVS_CMD_RESET_ARG]).unwrap();
    for _ in 0..2 {
        assert_eq!(node_far.handle_wire_frame(&reset_wire, false), Ok(None));
        assert_eq!(
            node_near.handle_wire_frame(&reset_wire, node_far.sense_out()),
            Ok(None)
        );
    }
    assert_eq!(node_far.state().reset_count, 2);
    assert!(node_far.sense_out());
    assert!(node_near.sense_out());

    // First F1 01 assigns far node (downstream_unassigned = false); near node sees sense_out=true so ignores!
    let assign_1 = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    let near_saw_downstream = node_far.sense_out();
    assert_eq!(
        node_near.handle_wire_frame(&assign_1, near_saw_downstream),
        Ok(None)
    );
    let r1 = node_far
        .handle_wire_frame(&assign_1, false)
        .unwrap()
        .unwrap();
    let p1 = decode_jvs_frame(&r1).unwrap();
    assert_eq!(p1.node, JVS_HOST_ADDR);
    assert_eq!(p1.payload, vec![JVS_STATUS_OK, JVS_REPORT_OK]);
    assert_eq!(node_far.address(), Some(0x01));
    assert!(!node_far.sense_out());

    // Second F1 02 assigns near node now that far node grounded sense!
    let assign_2 = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x02]).unwrap();
    assert_eq!(node_far.handle_wire_frame(&assign_2, false), Ok(None));
    let r2 = node_near
        .handle_wire_frame(&assign_2, node_far.sense_out())
        .unwrap()
        .unwrap();
    assert_eq!(
        decode_jvs_frame(&r2).unwrap().payload,
        vec![JVS_STATUS_OK, JVS_REPORT_OK]
    );
    assert_eq!(node_near.address(), Some(0x02));

    // Query identity, revisions, features and main ID on node 1.
    let info_req = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_IO_IDENT,
            JVS_CMD_CMD_REV,
            JVS_CMD_JVS_REV,
            JVS_CMD_COMM_REV,
            JVS_CMD_FEATURES,
            JVS_CMD_MAIN_ID,
            b'N',
            b'A',
            0,
        ],
    )
    .unwrap();
    let info_reply = decode_jvs_frame(
        &node_far
            .handle_wire_frame(&info_req, false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(info_reply.payload[0], JVS_STATUS_OK);
    assert_eq!(info_reply.payload[1], JVS_REPORT_OK);
    assert_eq!(
        &info_reply.payload[2..2 + TYPE1_IO_IDENT.len()],
        TYPE1_IO_IDENT
    );
}

const EXPECTED_JVS_POLL: &[u8] = &[
    JVS_STATUS_OK,
    // 0x20: OK, system (Test|Tilt = 0xC0), P1 [0xE2, 0x90], P2 [0x5D, 0x68]
    JVS_REPORT_OK,
    0xC0,
    0xE2,
    0x90,
    0x5D,
    0x68,
    // 0x21: OK, slot 1 = 1, slot 2 = 0
    JVS_REPORT_OK,
    0x00,
    0x01,
    0x00,
    0x00,
    // 0x22: OK, 4 big-endian analog channels
    JVS_REPORT_OK,
    0x12,
    0x34,
    0x56,
    0x78,
    0x9A,
    0xBC,
    0xDE,
    0xF0,
];

#[test]
fn jvs_cabinet_inputs_and_double_coin_protection() {
    let mut node_far = JvsIoNode::new();
    let assign_1 = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert!(
        node_far
            .handle_wire_frame(&assign_1, false)
            .unwrap()
            .is_some()
    );

    // Drive 2P digital, Test, Service, Tilt, Coin 1 & analog channels.
    let p1_bits = PLAYER_START | PLAYER_UP | PLAYER_PUSH1 | PLAYER_PUSH3 | PLAYER_PUSH6;
    let p2_bits = PLAYER_SERVICE
        | PLAYER_DOWN
        | PLAYER_LEFT
        | PLAYER_RIGHT
        | PLAYER_PUSH2
        | PLAYER_PUSH4
        | PLAYER_PUSH5
        | PLAYER_PUSH7;
    let analog = [
        0x1234,
        0x5678,
        0x9ABC,
        0xDEF0,
        ANALOG_CENTER,
        0x0000,
        0xFFFF,
        0x4321,
    ];
    let sw = CABINET_TEST | CABINET_TILT | CABINET_SERVICE | CABINET_COIN1;
    node_far.set_inputs([p1_bits, p2_bits], sw, analog).unwrap();
    assert_eq!(node_far.coin_counts(), [1, 0]);

    // Holding COIN1 across repeated set_inputs MUST NOT mint a second coin!
    node_far.set_inputs([p1_bits, p2_bits], sw, analog).unwrap();
    assert_eq!(node_far.coin_counts(), [1, 0]);

    // Multi-command poll: 0x20 switches (2P × 2B), 0x21 coins (2 slots), 0x22 analog (4 ch).
    let poll_wire = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_READ_SWITCHES,
            2,
            2,
            JVS_CMD_READ_COINS,
            2,
            JVS_CMD_READ_ANALOG,
            4,
        ],
    )
    .unwrap();
    let poll_a = decode_jvs_frame(
        &node_far
            .handle_wire_frame(&poll_wire, false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    // Repeated JVS 0x21 read MUST return identical coin count (double-coin protection).
    let poll_b = decode_jvs_frame(
        &node_far
            .handle_wire_frame(&poll_wire, false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(poll_a, poll_b);
    assert_eq!(poll_a.payload.as_slice(), EXPECTED_JVS_POLL);

    // POD save/restore while COIN1 is held preserves prev_coin_levels -> no double coin!
    let saved = node_far.save_state();
    let restored = pod_roundtrip(saved, JvsIoState::reset_state());
    assert_eq!(restored, saved);
    let mut node_clone = JvsIoNode::new();
    node_clone.load_state(restored).unwrap();
    node_clone
        .set_inputs([0, 0], CABINET_COIN1, analog)
        .unwrap();
    assert_eq!(node_clone.coin_counts(), [1, 0]);

    // Release COIN1, then press COIN1 and COIN2 -> increments each by 1.
    node_clone.set_inputs([0, 0], 0, analog).unwrap();
    node_clone
        .set_inputs([0, 0], CABINET_COIN1 | CABINET_COIN2, analog)
        .unwrap();
    assert_eq!(node_clone.coin_counts(), [2, 1]);
}

#[test]
fn jvs_coin_ops_gpo_errors_and_invalid_state() {
    let mut node_clone = JvsIoNode::new();
    let assign_1 = encode_jvs_frame(JVS_BROADCAST_ADDR, &[JVS_CMD_SET_ADDR, 0x01]).unwrap();
    assert!(
        node_clone
            .handle_wire_frame(&assign_1, false)
            .unwrap()
            .is_some()
    );
    let analog = [ANALOG_CENTER; 8];
    node_clone
        .set_inputs([0, 0], CABINET_COIN1 | CABINET_COIN2, analog)
        .unwrap();
    node_clone.set_inputs([0, 0], 0, analog).unwrap();
    node_clone
        .set_inputs([0, 0], CABINET_COIN1, analog)
        .unwrap();
    assert_eq!(node_clone.coin_counts(), [2, 1]);
    let saved = node_clone.save_state();

    // JVS coin subtract (0x30), coin add (0x31 mod 16,384) and 6-bit GPO (0x32 / 0x38).
    let ops = encode_jvs_frame(
        0x01,
        &[
            JVS_CMD_SUB_COIN,
            1,
            0x00,
            0x01,
            JVS_CMD_ADD_COIN,
            2,
            0x3F,
            0xFF, // 1 + 16383 = 16384 mod 16384 = 0!
            JVS_CMD_WRITE_GPO,
            1,
            0xFF, // masked to high 6 bits 0xFC
            JVS_CMD_WRITE_GPO_BIT,
            1,
            0, // clear bit 7 -> 0x7C
        ],
    )
    .unwrap();
    let ops_reply =
        decode_jvs_frame(&node_clone.handle_wire_frame(&ops, false).unwrap().unwrap()).unwrap();
    assert_eq!(
        ops_reply.payload,
        vec![
            JVS_STATUS_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK,
            JVS_REPORT_OK
        ]
    );
    assert_eq!(node_clone.coin_counts(), [1, 0]);
    assert_eq!(node_clone.outputs(), 0x7C);
    assert_eq!(node_clone.outputs() & !TYPE1_GPO_MASK, 0);

    // Unknown command and out-of-range parameters report cleanly.
    let bad_param = encode_jvs_frame(0x01, &[JVS_CMD_READ_COINS, 9]).unwrap();
    let bad_param_reply = decode_jvs_frame(
        &node_clone
            .handle_wire_frame(&bad_param, false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        bad_param_reply.payload,
        vec![JVS_STATUS_OK, JVS_REPORT_PARAM_ERR]
    );

    let unknown_cmd = encode_jvs_frame(0x01, &[0x7F]).unwrap();
    let unknown_reply = decode_jvs_frame(
        &node_clone
            .handle_wire_frame(&unknown_cmd, false)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(unknown_reply.payload, vec![JVS_STATUS_UNKNOWN_CMD]);

    // Invalid state validation rejects overflowed coin count or low GPO bits.
    let mut bad_state = saved;
    bad_state.coin_counts[0] = TYPE1_COIN_MODULUS;
    assert_eq!(
        node_clone.load_state(bad_state),
        Err(StateError::InvalidScalar)
    );
}
