// SPDX-License-Identifier: MPL-2.0
use crate::{
    cart::{
        BANK_STRIDE, CartError, Cartridge, CartridgeBoard, CartridgeHeader, CartridgeImage,
        CartridgeState, G1_TICKS_PER_BYTE, G1_TICKS_PER_UNIT, G1Direction, G1DmaRequest, G1Error,
        G1Poll, MAX_CART_BYTES, REG_FILE_HI, REG_FILE_LO, REG_FILE_RECORD, REG_PIO_DATA,
        REG_PROG_HI, REG_PROG_LO, REG_RECORD, StreamSource, TYPE1_DATA_BASE,
        TYPE2_BANK_SELECT_WORD, TYPE2_DATA_BASE,
    },
    io::{
        AUDIO_REF_HZ, AUDIO_REF_PERIOD, BUS_HZ, BUS_PERIOD, CORE_HZ, CORE_PERIOD, CabinetIo,
        CabinetIoState, DIP_SW1_BIT, DIP_SW2_BIT, DOT_FULL_HZ, DOT_FULL_PERIOD, DOT_HALF_HZ,
        DOT_HALF_PERIOD, DipSwitches, ExtensionKind, FT0_AXIS_CENTER, FT0_DOWN_BIT, FT0_IDLE_MASK,
        FT0_LEFT_BIT, FT0_PUSH1_BIT, FT0_PUSH2_BIT, FT0_PUSH3_BIT, FT0_PUSH4_BIT, FT0_PUSH5_BIT,
        FT0_RIGHT_BIT, FT0_SERVICE_BIT, FT0_START_BIT, FT0_TEST_BIT, FT0_UP_BIT, G2_COIN_OFFSET,
        G2_EXT_ID_OFFSET, G2_EXT_OUT_OFFSET, G2_METER_LOCKOUT_OFFSET, GRID_DOMAIN, GRID_HZ,
        GRID_RATIO, HOST_SAMPLE_HZ, HOST_SAMPLE_PERIOD, MAPLE_2M_HZ, MAPLE_2M_PERIOD, MODULE_HZ,
        MODULE_PERIOD, NATIVE_SAMPLE_HZ, NATIVE_SAMPLE_PERIOD, PLAYER_DOWN, PLAYER_LEFT,
        PLAYER_PUSH1, PLAYER_PUSH2, PLAYER_PUSH3, PLAYER_PUSH4, PLAYER_PUSH5, PLAYER_PUSH6,
        PLAYER_RIGHT, PLAYER_START, PLAYER_UP, SWITCH_COIN1, SWITCH_COIN2, SWITCH_COIN3,
        SWITCH_COIN4, SWITCH_SERVICE1, SWITCH_SERVICE2, SWITCH_TEST, SWITCH_TILT, VideoMode,
    },
    memory::{
        BOOT_FLASH_BASE, BOOT_FLASH_END, BOOT_FLASH_WINDOW, BootFlashConfig, BootFlashKind,
        BootFlashState, BootMemory, FLASH_ERASED, FlashBusy, IC23_BYTES, IC23_DEVICE_ID,
        IC23_MANUFACTURER_ID, IC23_SECTOR_BYTES, IC48_BYTES, IC48_DEVICE_ID, IC48_MANUFACTURER_ID,
        IC48_SECTOR_BYTES, MemoryError, MemoryTarget, SRAM_BASE, SRAM_BYTES, SRAM_END,
        decode_address,
    },
};
use alloc::{vec, vec::Vec};
use top_state::{Get, Pod, Put, StateError};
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
// Cartridge & G1 DMA tests
// ---------------------------------------------------------------------------

#[test]
fn sparse_320mib_image_rejects_bad_sockets_and_returns_erased_in_gaps() {
    assert_eq!(
        CartridgeImage::new(CartridgeBoard::Type2, MAX_CART_BYTES + 1, 0, 0xFF).err(),
        Some(CartError::ExceedsMaxSize)
    );

    let mut img =
        CartridgeImage::new(CartridgeBoard::Type2, MAX_CART_BYTES, TYPE2_DATA_BASE, 0xFF).unwrap();
    assert_eq!(
        img.place_socket(0, Vec::new().into_boxed_slice()),
        Err(CartError::SocketOutOfBounds)
    );
    assert_eq!(
        img.place_socket(
            u32::try_from(MAX_CART_BYTES - 4).unwrap(),
            vec![1; 8].into_boxed_slice()
        ),
        Err(CartError::SocketOutOfBounds)
    );

    // Place small sparse sockets at 0, 32 MiB (bank 0 slot 1), and 288 MiB (bank 2 slot 1).
    let prog: Vec<u8> = (0u8..=255).collect();
    img.place_socket(0, prog.into_boxed_slice()).unwrap();
    assert_eq!(
        img.place_socket(128, vec![0xAA; 16].into_boxed_slice()),
        Err(CartError::OverlappingSocket)
    );
    img.place_socket(0x0200_0000, vec![0x33; 128].into_boxed_slice())
        .unwrap();
    let bank2_slot1 = 2 * BANK_STRIDE + TYPE2_DATA_BASE; // 288 MiB
    assert_eq!(bank2_slot1, 288 * 1024 * 1024);
    img.place_socket(bank2_slot1, vec![0x7A; 64].into_boxed_slice())
        .unwrap();

    assert_eq!(img.socket_count(), 3);
    assert_eq!(img.read_byte(0), 0x00);
    assert_eq!(img.read_byte(255), 0xFF);
    assert_eq!(img.read_byte(256), 0xFF); // sparse gap
    assert_eq!(img.read_byte(0x0200_0000), 0x33);
    assert_eq!(img.read_byte(0x0200_0080), 0xFF); // immediately after socket
    assert_eq!(img.read_byte(u64::from(bank2_slot1)), 0x7A);
    assert_eq!(img.read_byte(u64::from(bank2_slot1) + 63), 0x7A);
    assert_eq!(img.read_byte(u64::from(bank2_slot1) + 64), 0xFF);
    assert_eq!(img.read_byte(MAX_CART_BYTES as u64), 0xFF); // past 320 MiB

    // Cross-boundary slice read spanning socket end into sparse gap.
    let mut span = [0u8; 8];
    img.read_slice(0x0200_007C, &mut span);
    assert_eq!(span, [0x33, 0x33, 0x33, 0x33, 0xFF, 0xFF, 0xFF, 0xFF]);

    // Explicit 0x00 erase byte (as in Type 1 `dolphin`).
    let zero_img =
        CartridgeImage::new(CartridgeBoard::Type1, 0x1000, TYPE1_DATA_BASE, 0x00).unwrap();
    assert_eq!(zero_img.read_byte(0x500), 0x00);
    assert_eq!(zero_img.read_u16_le(0x500), 0x0000);
}

#[test]
fn cartridge_header_parse_reads_observational_fields() {
    let mut header = vec![0x20u8; 0x100];
    header[0x00..0x10].copy_from_slice(b"AW-DIAG-BOARD   ");
    header[0x10..0x30].copy_from_slice(b"TOPEMU SYNTHETIC VENDOR         ");
    header[0x30..0x50].copy_from_slice(b"ATOMISWAVE M0 DIAGNOSTIC        ");
    header[0x50..0x54].copy_from_slice(b"2026");
    header[0x54..0x56].copy_from_slice(b"12");
    header[0x56..0x58].copy_from_slice(b"29");
    header[0x64..0x68].copy_from_slice(&0x8C01_0000u32.to_le_bytes());
    header[0x6C..0x70].copy_from_slice(&0x8C02_0000u32.to_le_bytes());

    let mut img = CartridgeImage::new(CartridgeBoard::Type1, 0x1000, 0x800, 0xFF).unwrap();
    img.place_socket(0, header.into_boxed_slice()).unwrap();
    let parsed = CartridgeHeader::parse(&img).unwrap();
    assert_eq!(&parsed.board_id, b"AW-DIAG-BOARD   ");
    assert_eq!(&parsed.year, b"2026");
    assert_eq!(&parsed.month, b"12");
    assert_eq!(&parsed.day, b"29");
    assert_eq!(parsed.game_entry, 0x8C01_0000);
    assert_eq!(parsed.test_entry, 0x8C02_0000);

    assert!(CartridgeHeader::parse(&CartridgeImage::unpopulated(0xFF)).is_none());
}

#[test]
fn cartridge_half_writes_pio_stationary_and_type2_bank_limits() {
    let mut img =
        CartridgeImage::new(CartridgeBoard::Type2, MAX_CART_BYTES, TYPE2_DATA_BASE, 0xEE).unwrap();
    // Program socket at 0: 16-bit LE words 0x1234 at word 0, 0x5678 at word 0x0001_0002 (byte 0x0002_0004).
    img.place_socket(0, vec![0x34, 0x12, 0xBC, 0x9A].into_boxed_slice())
        .unwrap();
    img.place_socket(0x0002_0004, vec![0x78, 0x56].into_boxed_slice())
        .unwrap();

    // Bank 0 record 0 at 32 MiB: file origin +8 = 0x0000_1000 (relative to data_base).
    let mut b0_dir = vec![0u8; 128];
    b0_dir[8..12].copy_from_slice(&0x0000_1000u32.to_le_bytes());
    b0_dir[64] = 0xA1;
    img.place_socket(TYPE2_DATA_BASE, b0_dir.into_boxed_slice())
        .unwrap();
    img.place_socket(
        TYPE2_DATA_BASE + 0x1000 + 6,
        vec![0xDE, 0xAD, 0xBE, 0xEF].into_boxed_slice(),
    )
    .unwrap();

    // Bank 2 record 0 at 288 MiB: distinctive bytes.
    let b2_base = 2 * BANK_STRIDE + TYPE2_DATA_BASE;
    let mut b2_dir = vec![0xC2u8; 64];
    b2_dir[8..12].copy_from_slice(&0x0000_0200u32.to_le_bytes());
    img.place_socket(b2_base, b2_dir.into_boxed_slice())
        .unwrap();
    img.place_socket(
        b2_base + 0x200,
        vec![0x55, 0x66, 0x77, 0x88].into_boxed_slice(),
    )
    .unwrap();

    let mut cart = Cartridge::new(img);

    // Half-write order 1: HI then LO preserves HI.
    assert!(cart.write_reg(REG_PROG_HI, 0x0001));
    assert!(cart.write_reg(REG_PROG_LO, 0x0002));
    assert_eq!(cart.state().prog_addr, 0x0001_0002);
    assert_eq!(cart.read_pio(), 0x5678);
    // Repeated PIO reads leave prog_addr stationary.
    assert_eq!(cart.read_pio(), 0x5678);
    assert_eq!(cart.peek_pio(), 0x5678);
    assert_eq!(cart.state().prog_addr, 0x0001_0002);

    // Half-write order 2: LO then HI preserves LO.
    assert!(cart.write_reg(REG_PROG_LO, 0x0000));
    assert_eq!(cart.state().prog_addr, 0x0001_0000);
    assert!(cart.write_reg(REG_PROG_HI, 0x0000));
    assert_eq!(cart.state().prog_addr, 0x0000_0000);
    assert_eq!(cart.read_reg(REG_PIO_DATA), Some(0x1234));
    assert_eq!(cart.read_reg(REG_PROG_LO), None);

    // Record stream selects data_base + record * 64.
    assert!(cart.write_reg(REG_RECORD, 1));
    assert_eq!(cart.state().source, StreamSource::Record);
    let mut rec_peek = [0u8; 4];
    cart.peek_stream(0, &mut rec_peek);
    assert_eq!(rec_peek[0], 0xA1);

    // File stream: record 0 origin (0x1000) + word displacement 3 (6 bytes).
    assert!(cart.write_reg(REG_FILE_RECORD, 0));
    assert!(cart.write_reg(REG_FILE_HI, 0));
    assert!(cart.write_reg(REG_FILE_LO, 3));
    assert_eq!(cart.state().source, StreamSource::File);
    let mut file_peek = [0u8; 4];
    cart.peek_stream(0, &mut file_peek);
    assert_eq!(file_peek, [0xDE, 0xAD, 0xBE, 0xEF]);

    // Switch Type 2 bank to bank 2 via word 0x007F_FFFF write to +0x80.
    assert!(cart.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16));
    assert!(cart.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16));
    assert!(cart.write_reg(REG_PIO_DATA, 0x00FA)); // low 2 bits = 2
    assert_eq!(cart.state().bank, 2);

    // Program PIO stays fixed on socket 0 even while bank == 2!
    assert!(cart.write_reg(REG_PROG_HI, 0));
    assert!(cart.write_reg(REG_PROG_LO, 0));
    assert_eq!(cart.read_pio(), 0x1234);

    // Reselect file stream in bank 2 -> reaches 288 MiB + 0x200!
    assert!(cart.write_reg(REG_FILE_RECORD, 0));
    assert!(cart.write_reg(REG_FILE_LO, 0));
    assert_eq!(
        cart.current_stream_physical_addr(),
        u64::from(b2_base + 0x200)
    );
    cart.peek_stream(0, &mut file_peek);
    assert_eq!(file_peek, [0x55, 0x66, 0x77, 0x88]);

    // Bank 3 reaches past 320 MiB (384 MiB + 32 MiB) -> returns erased byte 0xEE.
    assert!(cart.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16));
    assert!(cart.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16));
    assert!(cart.write_reg(REG_PIO_DATA, 3));
    assert_eq!(cart.state().bank, 3);
    assert!(cart.write_reg(REG_RECORD, 0));
    cart.peek_stream(0, &mut rec_peek);
    assert_eq!(rec_peek, [0xEE; 4]);

    // Type 1 boards ignore bank select writes and keep bank == 0.
    let t1_img =
        CartridgeImage::new(CartridgeBoard::Type1, 0x10_0000, TYPE1_DATA_BASE, 0x00).unwrap();
    let mut t1_cart = Cartridge::new(t1_img);
    t1_cart.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16);
    t1_cart.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16);
    t1_cart.write_reg(REG_PIO_DATA, 2);
    assert_eq!(t1_cart.state().bank, 0);
    assert_eq!(t1_cart.state().ignored_write_count, 1);
}

#[test]
fn g1_dma_zero_length_and_reverse_direction() {
    let mut img = CartridgeImage::new(CartridgeBoard::Type1, 0x2000, 0x1000, 0xFF).unwrap();
    img.place_socket(0, vec![0xAA; 64].into_boxed_slice())
        .unwrap();
    let mut cart = Cartridge::new(img);

    // Zero-length transfer completes immediately without advancing stream.
    cart.start_dma(
        100,
        G1DmaRequest {
            dest: 0x0C00_1000,
            length: 0,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    assert!(!cart.is_dma_busy());
    assert!(cart.dma_completed());
    assert_eq!(cart.poll_dma(100), G1Poll::Completed);
    assert_eq!(cart.gdstard(), 0x0C00_1000);
    assert_eq!(cart.gdlend(), 0);
    assert_eq!(cart.state().stream_pos, 0);
    cart.ack_dma_status();
    assert_eq!(cart.poll_dma(100), G1Poll::Idle);

    // Reverse direction is refused cleanly without advancing stream.
    assert_eq!(
        cart.start_dma(
            100,
            G1DmaRequest {
                dest: 0x0C00_1000,
                length: 32,
                direction: G1Direction::ToCart,
                allowed_range: None,
            },
        ),
        Err(G1Error::ReverseDirection)
    );
    assert_eq!(cart.state().stream_pos, 0);
}

#[test]
fn g1_dma_handles_31_32_33_byte_tails() {
    let mut img = CartridgeImage::new(CartridgeBoard::Type1, 0x2000, 0x1000, 0xFF).unwrap();
    let pattern: Vec<u8> = (0u8..128)
        .map(|i| i.wrapping_mul(3).wrapping_add(1))
        .collect();
    img.place_socket(0, pattern.clone().into_boxed_slice())
        .unwrap();
    let mut cart = Cartridge::new(img);

    // 31-byte tail: single 31-byte unit; polling never consumes bytes.
    cart.start_dma(
        1_000,
        G1DmaRequest {
            dest: 0x0C01_0000,
            length: 31,
            direction: G1Direction::FromCart,
            allowed_range: Some((0x0C00_0000, 0x0D00_0000)),
        },
    )
    .unwrap();
    let due31 = 1_000 + 31 * G1_TICKS_PER_BYTE;
    assert_eq!(
        cart.poll_dma(due31 - 1),
        G1Poll::Pending {
            next_deadline: due31
        }
    );
    assert_eq!(
        cart.poll_dma(due31),
        G1Poll::Ready {
            dest: 0x0C01_0000,
            len: 31,
            is_final: true
        }
    );
    assert_eq!(cart.state().stream_pos, 0);
    assert_eq!(cart.gdlend(), 0);
    let mut buf = [0u8; 32];
    assert_eq!(
        cart.commit_dma_unit(due31 - 1, &mut buf),
        Err(G1Error::NotReady)
    );
    assert_eq!(
        cart.commit_dma_unit(due31, &mut buf[..16]),
        Err(G1Error::BufferTooSmall)
    );
    let commit = cart.commit_dma_unit(due31, &mut buf).unwrap();
    assert_eq!(
        (commit.dest, commit.len, commit.completed),
        (0x0C01_0000, 31, true)
    );
    assert_eq!(&buf[..31], &pattern[..31]);
    assert_eq!(cart.gdstard(), 0x0C01_001F);
    assert_eq!(cart.gdlend(), 31);
    assert_eq!(cart.state().stream_pos, 31);

    // 32-byte exact unit.
    cart.write_reg(REG_PROG_LO, 0);
    cart.start_dma(
        2_000,
        G1DmaRequest {
            dest: 0x0C02_0000,
            length: 32,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let commit = cart
        .commit_dma_unit(2_000 + G1_TICKS_PER_UNIT, &mut buf)
        .unwrap();
    assert!(commit.completed);
    assert_eq!(&buf[..32], &pattern[..32]);
    assert_eq!(cart.gdlend(), 32);

    // 33-byte tail: unit 1 = 32 bytes, unit 2 = 1 byte.
    cart.write_reg(REG_PROG_LO, 0);
    cart.start_dma(
        5_000,
        G1DmaRequest {
            dest: 0x0C03_0000,
            length: 33,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let u1_due = 5_000 + G1_TICKS_PER_UNIT;
    assert!(!cart.commit_dma_unit(u1_due, &mut buf).unwrap().completed);
    assert_eq!(&buf[..32], &pattern[..32]);
    let u2_due = u1_due + G1_TICKS_PER_BYTE;
    assert_eq!(cart.next_dma_deadline(), Some(u2_due));
    let mut tail_byte = [0u8; 1];
    assert!(
        cart.commit_dma_unit(u2_due, &mut tail_byte)
            .unwrap()
            .completed
    );
    assert_eq!(tail_byte[0], pattern[32]);
    assert_eq!(cart.gdstard(), 0x0C03_0021);
    assert_eq!(cart.gdlend(), 33);
    assert_eq!(cart.state().stream_pos, 33);
}

#[test]
fn g1_dma_enforces_gdapro_protection_and_cancellation() {
    let mut img = CartridgeImage::new(CartridgeBoard::Type1, 0x2000, 0x1000, 0xFF).unwrap();
    img.place_socket(0, vec![0x5A; 128].into_boxed_slice())
        .unwrap();
    let mut cart = Cartridge::new(img);
    let mut buf = [0u8; 32];

    // GDAPRO protection boundary: unit 1 allowed, unit 2 crosses limit -> fault precedes mutation.
    cart.start_dma(
        10_000,
        G1DmaRequest {
            dest: 0x0C00_0000,
            length: 64,
            direction: G1Direction::FromCart,
            allowed_range: Some((0x0C00_0000, 0x0C00_0030)),
        },
    )
    .unwrap();
    let t1 = 10_000 + G1_TICKS_PER_UNIT;
    assert!(cart.commit_dma_unit(t1, &mut buf).is_ok());
    let t2 = t1 + G1_TICKS_PER_UNIT;
    assert_eq!(
        cart.poll_dma(t2),
        G1Poll::Error(G1Error::ProtectionViolation)
    );
    assert_eq!(
        cart.commit_dma_unit(t2, &mut buf),
        Err(G1Error::ProtectionViolation)
    );
    assert!(!cart.is_dma_busy());
    assert_eq!(cart.dma_error(), G1Error::ProtectionViolation);
    assert_eq!(cart.gdstard(), 0x0C00_0020);
    assert_eq!(cart.gdlend(), 32);
    assert_eq!(cart.state().stream_pos, 32);

    // Mid-transfer cancellation preserves committed bytes and stops remaining units.
    cart.ack_dma_status();
    cart.write_reg(REG_PROG_LO, 0);
    cart.start_dma(
        20_000,
        G1DmaRequest {
            dest: 0x0C04_0000,
            length: 96,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let c_t1 = 20_000 + G1_TICKS_PER_UNIT;
    assert!(cart.commit_dma_unit(c_t1, &mut buf).is_ok());
    cart.cancel_dma();
    assert!(!cart.is_dma_busy());
    assert!(!cart.dma_completed());
    assert_eq!(cart.next_dma_deadline(), None);
    assert_eq!(cart.gdstard(), 0x0C04_0020);
    assert_eq!(cart.gdlend(), 32);
    assert_eq!(cart.state().stream_pos, 32);
}

// ---------------------------------------------------------------------------
// Boot flash (IC23 / IC48) & 128 KiB battery SRAM tests
// ---------------------------------------------------------------------------

#[test]
fn memory_boundary_decode_and_sram_vs_flash_write_distinction() {
    assert_eq!(
        decode_address(BOOT_FLASH_BASE),
        MemoryTarget::BootFlash { offset: 0 }
    );
    assert_eq!(
        decode_address(BOOT_FLASH_END),
        MemoryTarget::BootFlash {
            offset: u32::try_from(BOOT_FLASH_WINDOW - 1).unwrap()
        }
    );
    assert_eq!(decode_address(0x0002_0000), MemoryTarget::Unmapped);
    assert_eq!(decode_address(0x001F_FFFF), MemoryTarget::Unmapped);
    assert_eq!(
        decode_address(SRAM_BASE),
        MemoryTarget::BatterySram { offset: 0 }
    );
    assert_eq!(
        decode_address(SRAM_END),
        MemoryTarget::BatterySram {
            offset: u32::try_from(SRAM_BYTES - 1).unwrap()
        }
    );
    assert_eq!(decode_address(0x0022_0000), MemoryTarget::Unmapped);

    let cfg = BootFlashConfig {
        kind: BootFlashKind::Ic23,
        program_ticks: 100,
        sector_erase_ticks: 500,
        chip_erase_ticks: 1_000,
        lower_half_protected: false,
    };
    let mut mem = BootMemory::erased(cfg, 0).unwrap();

    // Unmapped reads/writes cleanly return None / false.
    assert_eq!(mem.read_byte(0, 0x0002_0000), None);
    assert!(!mem.write_byte(0, 0x0002_0000, 0x12));
    assert_eq!(mem.peek_byte(0x0022_0000), None);

    // SRAM is zero-initialized and accepts direct writes with NO unlock sequence.
    assert_eq!(mem.read_byte(0, SRAM_BASE), Some(0x00));
    assert!(mem.write_byte(0, SRAM_BASE, 0xA5));
    assert!(mem.write_byte(0, SRAM_END, 0x5A));
    assert_eq!(mem.read_byte(0, SRAM_BASE), Some(0xA5));
    assert_eq!(mem.read_byte(0, SRAM_END), Some(0x5A));
    assert_eq!(mem.peek_sram_byte(0), Some(0xA5));

    // Boot flash ignores plain writes without JEDEC unlock sequence.
    assert!(mem.write_byte(0, BOOT_FLASH_BASE + 0x10, 0x42));
    assert_eq!(mem.read_byte(0, BOOT_FLASH_BASE + 0x10), Some(FLASH_ERASED));
    assert_eq!(mem.state().busy(), FlashBusy::Idle);

    // Wrong-length SRAM / flash images rejected cleanly.
    assert_eq!(mem.load_sram(&[0u8; 64]), Err(MemoryError::WrongLength));
    assert_eq!(
        BootMemory::new(cfg, &[0xFF; 16], 0).err(),
        Some(MemoryError::WrongLength)
    );
    assert_eq!(
        BootMemory::erased(cfg, 1).err(),
        Some(MemoryError::InvalidSlice)
    );
}

#[test]
fn boot_flash_jedec_fsm_busy_toggle_protection_and_side_effect_free_peek() {
    let cfg = BootFlashConfig {
        kind: BootFlashKind::Ic23,
        program_ticks: 100,
        sector_erase_ticks: 500,
        chip_erase_ticks: 1_000,
        lower_half_protected: true,
    };
    let mut mem = BootMemory::erased(cfg, 0).unwrap();

    // Enter JEDEC software ID mode (555=AA, 2AA=55, 555=90).
    mem.write_byte(0, 0x0555, 0xAA);
    mem.write_byte(0, 0x02AA, 0x55);
    mem.write_byte(0, 0x0555, 0x90);
    assert!(mem.state().is_identifying());
    assert_eq!(mem.read_byte(0, 0x0000), Some(IC23_MANUFACTURER_ID));
    assert_eq!(mem.read_byte(0, 0x0001), Some(IC23_DEVICE_ID));
    // Lower half protected = 1, upper half unprotected = 0.
    assert_eq!(mem.read_byte(0, 0x0002), Some(1));
    assert_eq!(mem.read_byte(0, 0x1_0002), Some(0));
    // Side-effect-free peek reads raw array even while in ID mode!
    assert_eq!(mem.peek_byte(0x0000), Some(FLASH_ERASED));
    assert!(mem.state().is_identifying());
    // Exit ID mode via 0xF0.
    mem.write_byte(0, 0x0000, 0xF0);
    assert!(!mem.state().is_identifying());

    // Attempt to program protected lower half -> ignored (stays idle & erased).
    mem.write_byte(10, 0x0555, 0xAA);
    mem.write_byte(10, 0x02AA, 0x55);
    mem.write_byte(10, 0x0555, 0xA0);
    mem.write_byte(10, 0x0100, 0x12);
    assert_eq!(mem.state().busy(), FlashBusy::Idle);
    assert_eq!(mem.read_byte(10, 0x0100), Some(FLASH_ERASED));

    // Program byte in unprotected upper half (0x1_0100) with 0x3C at tick 1000.
    let target = 0x0001_0100u32;
    mem.write_byte(1_000, 0x0555, 0xAA);
    mem.write_byte(1_000, 0x02AA, 0x55);
    mem.write_byte(1_000, 0x0555, 0xA0);
    mem.write_byte(1_000, target, 0x3C);
    assert_eq!(mem.state().busy(), FlashBusy::Program);
    assert_eq!(mem.next_deadline(), Some(1_100));

    // Side-effect-free peek during busy does NOT flip DQ6 or commit early!
    let before_peek = mem.save_state();
    assert_eq!(mem.peek_byte(target), Some(FLASH_ERASED));
    assert_eq!(mem.peek_byte(target), Some(FLASH_ERASED));
    assert_eq!(mem.save_state(), before_peek);

    // Guest reads while busy toggle DQ6 (bit 6) and return inverted DQ7 (!0x3C & 0x80 = 0x80).
    let s1 = mem.read_byte(1_050, target).unwrap();
    let s2 = mem.read_byte(1_060, target).unwrap();
    assert_eq!(s1 & 0x80, 0x80);
    assert_eq!(s2 & 0x80, 0x80);
    assert_ne!(s1 & 0x40, s2 & 0x40);

    // At deadline 1_100, operation settles and array reflects 0x3C.
    assert_eq!(mem.read_byte(1_100, target), Some(0x3C));
    assert_eq!(mem.state().busy(), FlashBusy::Idle);

    // Flash programming only clears bits (0x3C & 0xF0 = 0x30).
    mem.write_byte(2_000, 0x0555, 0xAA);
    mem.write_byte(2_000, 0x02AA, 0x55);
    mem.write_byte(2_000, 0x0555, 0xA0);
    mem.write_byte(2_000, target, 0xF0);
    assert_eq!(mem.read_byte(2_100, target), Some(0x30));

    // Sector erase clears the 16 KiB sector back to 0xFF and toggles DQ6+DQ2 while busy.
    mem.write_byte(3_000, 0x0555, 0xAA);
    mem.write_byte(3_000, 0x02AA, 0x55);
    mem.write_byte(3_000, 0x0555, 0x80);
    mem.write_byte(3_000, 0x0555, 0xAA);
    mem.write_byte(3_000, 0x02AA, 0x55);
    mem.write_byte(3_000, target, 0x30);
    assert_eq!(mem.state().busy(), FlashBusy::SectorErase);
    let e1 = mem.read_byte(3_200, target).unwrap();
    let e2 = mem.read_byte(3_250, target).unwrap();
    assert_eq!(e1 & 0x44, 0x44);
    assert_eq!(e2 & 0x44, 0x00);
    assert_eq!(mem.read_byte(3_500, target), Some(FLASH_ERASED));
    assert_eq!(IC23_SECTOR_BYTES, 0x4000);
    assert_eq!(IC23_BYTES, 131_072);
}

#[test]
fn ic48_four_slice_view_isolates_slices_and_preserves_full_512k_image() {
    let mut image = vec![FLASH_ERASED; IC48_BYTES];
    for slice in 0..4u8 {
        let base = usize::from(slice) * BOOT_FLASH_WINDOW;
        image[base] = 0xA0 + slice;
        image[base + 0x100] = 0xFF;
    }
    let cfg = BootFlashConfig {
        kind: BootFlashKind::Ic48,
        program_ticks: 50,
        sector_erase_ticks: 200,
        chip_erase_ticks: 500,
        lower_half_protected: false,
    };
    let mut mem = BootMemory::new(cfg, &image, 0).unwrap();

    for slice in 0..4u8 {
        assert_eq!(mem.peek_flash_slice(slice, 0), Some(0xA0 + slice));
    }
    assert_eq!(mem.peek_flash_slice(4, 0), None);
    assert_eq!(mem.set_active_slice(4), Err(MemoryError::InvalidSlice));

    // Switch visible window to slice 2 and program offset 0x100.
    mem.set_active_slice(2).unwrap();
    assert_eq!(mem.read_byte(0, 0), Some(0xA2));
    mem.write_byte(10, 0x0555, 0xAA);
    mem.write_byte(10, 0x02AA, 0x55);
    mem.write_byte(10, 0x0555, 0xA0);
    mem.write_byte(10, 0x0100, 0x77);
    assert_eq!(mem.read_byte(60, 0x0100), Some(0x77));

    // Only slice 2 changed; slices 0, 1, 3 are untouched.
    assert_eq!(mem.peek_flash_slice(0, 0x0100), Some(0xFF));
    assert_eq!(mem.peek_flash_slice(1, 0x0100), Some(0xFF));
    assert_eq!(mem.peek_flash_slice(2, 0x0100), Some(0x77));
    assert_eq!(mem.peek_flash_slice(3, 0x0100), Some(0xFF));

    // Check IC48 ID bytes.
    mem.write_byte(100, 0x0555, 0xAA);
    mem.write_byte(100, 0x02AA, 0x55);
    mem.write_byte(100, 0x0555, 0x90);
    assert_eq!(mem.read_byte(100, 0), Some(IC48_MANUFACTURER_ID));
    assert_eq!(mem.read_byte(100, 1), Some(IC48_DEVICE_ID));
    assert_eq!(IC48_SECTOR_BYTES, 0x1_0000);
}

// ---------------------------------------------------------------------------
// Cabinet I/O, FT0 mapping, DIPs, G2 coins/meters & clock grid tests
// ---------------------------------------------------------------------------

#[test]
fn clock_grid_constants_match_arcade_domain_and_exact_periods() {
    assert_eq!(GRID_DOMAIN, DomainId::Arcade);
    assert_eq!(GRID_HZ, 529_200_000_000);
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
}

#[test]
fn dip_switches_pack_polarity_and_reject_undefined_bits() {
    let def = DipSwitches::OPERATOR_DEFAULT;
    assert_eq!(def.packed(), 0);
    assert_eq!(def.video_mode(), VideoMode::Rgb15kHz);
    assert!(!def.test_menu_on_boot());
    assert_eq!(def.hardware_active_low(), DIP_SW1_BIT | DIP_SW2_BIT);

    let vga_menu = DipSwitches::new(VideoMode::Vga31kHz, true);
    assert_eq!(vga_menu.packed(), DIP_SW1_BIT | DIP_SW2_BIT);
    assert_eq!(vga_menu.video_mode(), VideoMode::Vga31kHz);
    assert!(vga_menu.test_menu_on_boot());
    assert_eq!(vga_menu.hardware_active_low(), 0);

    assert_eq!(
        DipSwitches::from_packed(1).unwrap().hardware_active_low(),
        2
    );
    assert_eq!(
        DipSwitches::from_packed(2).unwrap().hardware_active_low(),
        1
    );
    assert_eq!(DipSwitches::from_packed(4), None);
    assert_eq!(DipSwitches::from_packed(0xFF), None);
}

#[test]
fn every_ft0_service_and_test_bit_independently_and_in_chords() {
    let mut io = CabinetIo::new(DipSwitches::OPERATOR_DEFAULT);

    for port in 0..4u8 {
        assert_eq!(io.ft0_mask(port), FT0_IDLE_MASK);
        assert_eq!(io.ft0_condition(port).axes, [FT0_AXIS_CENTER; 6]);
    }
    assert_eq!(
        io.set_inputs(1, [0x0800, 0, 0, 0], 0),
        Err(StateError::InvalidScalar)
    );

    let single_bits: [(u16, u16); 10] = [
        (PLAYER_UP, FT0_UP_BIT),
        (PLAYER_DOWN, FT0_DOWN_BIT),
        (PLAYER_LEFT, FT0_LEFT_BIT),
        (PLAYER_RIGHT, FT0_RIGHT_BIT),
        (PLAYER_PUSH1, FT0_PUSH1_BIT),
        (PLAYER_PUSH2, FT0_PUSH2_BIT),
        (PLAYER_PUSH3, FT0_PUSH3_BIT),
        (PLAYER_PUSH4, FT0_PUSH4_BIT),
        (PLAYER_PUSH5, FT0_PUSH5_BIT),
        (PLAYER_START, FT0_START_BIT),
    ];
    for &(player_bit, ft0_bit) in &single_bits {
        io.set_inputs(10, [player_bit, 0, 0, 0], 0).unwrap();
        assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK & !ft0_bit);
        assert_eq!(io.ft0_mask(1), FT0_IDLE_MASK);

        io.set_inputs(11, [0, player_bit, 0, 0], 0).unwrap();
        assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK);
        assert_eq!(io.ft0_mask(1), FT0_IDLE_MASK & !ft0_bit);
    }

    // Push 6 is unconnected on stock 5-button JAMMA (FT0 bit 8 stays released).
    io.set_inputs(12, [PLAYER_PUSH6, PLAYER_PUSH6, 0, 0], 0)
        .unwrap();
    assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK);
    assert_eq!(io.ft0_mask(1), FT0_IDLE_MASK);

    // README §5 witness: P1 Push 1 + Push 5 alone -> 0xFDFB, LE bytes [0xFB, 0xFD, ...].
    io.set_inputs(20, [PLAYER_PUSH1 | PLAYER_PUSH5, 0, 0, 0], 0)
        .unwrap();
    assert_eq!(io.ft0_mask(0), 0xFDFB);
    assert_eq!(
        io.ft0_condition(0).to_le_bytes(),
        [0xFB, 0xFD, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80]
    );

    // Service1 -> port 0 bit 13 only; Test -> port 0 bit 14 only.
    io.set_inputs(30, [0; 4], SWITCH_SERVICE1).unwrap();
    assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK & !FT0_SERVICE_BIT);
    assert_eq!(io.ft0_mask(1), FT0_IDLE_MASK);

    io.set_inputs(31, [0; 4], SWITCH_TEST).unwrap();
    assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK & !FT0_TEST_BIT);
    assert_eq!(io.ft0_mask(1), FT0_IDLE_MASK);

    // Service2 and Tilt do not fabricate FT0 or coin bits.
    io.set_inputs(32, [0; 4], SWITCH_SERVICE2 | SWITCH_TILT)
        .unwrap();
    assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK);
    assert_eq!(io.read_g2(G2_COIN_OFFSET), Some(0xFF));

    // Multi-button + Service1 + Test + Coin1 chord.
    io.set_inputs(
        40,
        [
            PLAYER_UP | PLAYER_RIGHT | PLAYER_PUSH2 | PLAYER_PUSH4 | PLAYER_START,
            0,
            0,
            0,
        ],
        SWITCH_SERVICE1 | SWITCH_TEST | SWITCH_COIN1,
    )
    .unwrap();
    let expected_chord = FT0_IDLE_MASK
        & !(FT0_UP_BIT
            | FT0_RIGHT_BIT
            | FT0_PUSH2_BIT
            | FT0_PUSH4_BIT
            | FT0_START_BIT
            | FT0_SERVICE_BIT
            | FT0_TEST_BIT);
    assert_eq!(io.ft0_mask(0), expected_chord);
    assert_eq!(io.read_g2(G2_COIN_OFFSET), Some(0xFE));
}

#[test]
fn g2_coin_chutes_edges_meters_lockouts_and_extension_ports() {
    let mut io = CabinetIo::new(DipSwitches::OPERATOR_DEFAULT);
    assert_eq!(io.read_g2(G2_COIN_OFFSET), Some(0xFF));

    // Coin chutes 1..=4 independently: never affect FT0, count rising edges only.
    for (idx, bit) in [SWITCH_COIN1, SWITCH_COIN2, SWITCH_COIN3, SWITCH_COIN4]
        .into_iter()
        .enumerate()
    {
        io.set_inputs(100 + idx as u64 * 10, [0; 4], bit).unwrap();
        assert_eq!(io.ft0_mask(0), FT0_IDLE_MASK);
        assert_eq!(io.read_g2(G2_COIN_OFFSET), Some(u32::from(!bit)));
        // Holding the coin closed across another sample does NOT double-count.
        io.set_inputs(101 + idx as u64 * 10, [0; 4], bit).unwrap();
        io.set_inputs(102 + idx as u64 * 10, [0; 4], 0).unwrap();
    }
    assert_eq!(io.coin_edges(), [1, 1, 1, 1]);

    // Chord of all 4 coins active at once.
    io.set_inputs(
        200,
        [0; 4],
        SWITCH_COIN1 | SWITCH_COIN2 | SWITCH_COIN3 | SWITCH_COIN4,
    )
    .unwrap();
    assert_eq!(io.read_g2(G2_COIN_OFFSET), Some(0xF0));
    assert_eq!(io.coin_edges(), [2, 2, 2, 2]);
    assert_eq!(io.state().last_coin_tick, [200; 4]);

    // G2 extension IDs (+284), meters/lockouts (+288), and expansion output (+28C).
    io.set_extension_kinds(ExtensionKind::LightGun, ExtensionKind::Mouse);
    assert_eq!(io.read_g2(G2_EXT_ID_OFFSET), Some(0x90));
    assert!(io.write_g2(300, G2_METER_LOCKOUT_OFFSET, 0x05));
    assert!(io.write_g2(310, G2_METER_LOCKOUT_OFFSET, 0x05)); // steady high -> no second count
    assert_eq!(io.meter_edges(), [1, 0]);
    assert_eq!(io.lockouts(), 1);
    assert!(io.write_g2(320, G2_METER_LOCKOUT_OFFSET, 0x0A));
    assert!(io.write_g2(330, G2_METER_LOCKOUT_OFFSET, 0x01));
    assert_eq!(io.meter_edges(), [2, 1]);
    assert_eq!(io.state().last_meter_tick, [330, 320]);
    assert!(io.write_g2(340, G2_EXT_OUT_OFFSET, 0x1234));
    assert_eq!(io.read_g2(G2_EXT_OUT_OFFSET), Some(0x1234));
    assert_eq!(io.state().last_ext_out_tick, 340);
    assert_eq!(io.read_g2(0x290), None);
    assert!(!io.write_g2(350, 0x290, 0));
}

// ---------------------------------------------------------------------------
// Deterministic top-state Pod snapshot round-trip tests
// ---------------------------------------------------------------------------

#[test]
fn pod_snapshot_roundtrips_and_validation_refuses_corrupt_state() {
    // 1. CartridgeState round-trip.
    let img =
        CartridgeImage::new(CartridgeBoard::Type2, MAX_CART_BYTES, TYPE2_DATA_BASE, 0xFF).unwrap();
    let mut cart = Cartridge::new(img);
    cart.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16);
    cart.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16);
    cart.write_reg(REG_PIO_DATA, 2);
    cart.write_reg(REG_RECORD, 5);
    cart.start_dma(
        4_000,
        G1DmaRequest {
            dest: 0x0C01_0000,
            length: 48,
            direction: G1Direction::FromCart,
            allowed_range: Some((0x0C00_0000, 0x0D00_0000)),
        },
    )
    .unwrap();
    let saved_cart = cart.save_state();
    let decoded_cart = pod_roundtrip(saved_cart, CartridgeState::reset_state());
    assert_eq!(decoded_cart, saved_cart);
    cart.reset();
    cart.load_state(decoded_cart).unwrap();
    assert_eq!(cart.save_state(), saved_cart);

    // Corrupt bank >= 4 rejected without altering live state.
    let mut bad_cart = saved_cart;
    bad_cart.bank = 4;
    assert_eq!(cart.load_state(bad_cart), Err(StateError::InvalidScalar));
    assert_eq!(cart.save_state(), saved_cart);

    // 2. BootFlashState round-trip.
    let cfg = BootFlashConfig {
        kind: BootFlashKind::Ic48,
        program_ticks: 100,
        sector_erase_ticks: 500,
        chip_erase_ticks: 1_000,
        lower_half_protected: false,
    };
    let mut mem = BootMemory::erased(cfg, 3).unwrap();
    mem.write_byte(500, 0x0555, 0xAA);
    mem.write_byte(500, 0x02AA, 0x55);
    mem.write_byte(500, 0x0555, 0xA0);
    mem.write_byte(500, 0x0040, 0x55);
    let saved_flash = mem.save_state();
    let decoded_flash = pod_roundtrip(saved_flash, BootFlashState::reset_state(0));
    assert_eq!(decoded_flash, saved_flash);
    mem.load_state(decoded_flash, 550).unwrap();
    assert_eq!(mem.save_state(), saved_flash);
    // Out-of-range deadline rejected cleanly (at now = 500, busy_until = 600; now = 700 > 600).
    assert_eq!(
        mem.load_state(decoded_flash, 700),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(mem.save_state(), saved_flash);

    // 3. CabinetIoState round-trip.
    let mut io = CabinetIo::new(DipSwitches::new(VideoMode::Vga31kHz, true));
    io.set_inputs(
        777,
        [PLAYER_PUSH1 | PLAYER_START, PLAYER_LEFT, 0, 0],
        SWITCH_COIN2 | SWITCH_TEST,
    )
    .unwrap();
    io.write_g2(800, G2_METER_LOCKOUT_OFFSET, 0x0F);
    let saved_io = io.save_state();
    let decoded_io = pod_roundtrip(saved_io, CabinetIoState::new(DipSwitches::OPERATOR_DEFAULT));
    assert_eq!(decoded_io, saved_io);
    let mut io2 = CabinetIo::new(DipSwitches::OPERATOR_DEFAULT);
    io2.load_state(decoded_io).unwrap();
    assert_eq!(io2.save_state(), saved_io);

    let mut bad_io = saved_io;
    bad_io.players[0] = 0xFFFF;
    assert_eq!(io2.load_state(bad_io), Err(StateError::InvalidScalar));
    assert_eq!(io2.save_state(), saved_io);
}
