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

// ---------------------------------------------------------------------------
// M3b: IC48 512 KiB boot flash, board revisions & full 4-PCB cartridge suite
// ---------------------------------------------------------------------------

#[test]
fn m3b_ic48_board_revision_bank_switch_during_busy_and_erases() {
    use crate::memory::{BoardRevision, IC48_SLICES};

    assert_eq!(BoardRevision::SammyAm3Aga04.part_number(), "AM3AGA-04");
    assert_eq!(BoardRevision::SammyAm3Aga04.cpu_marking(), "HD6417091RA");
    assert_eq!(
        BoardRevision::SammyAm3Aga04.boot_flash_kind(),
        BootFlashKind::Ic23
    );
    assert_eq!(BoardRevision::Sega837_14624R.part_number(), "837-14624R");
    assert_eq!(BoardRevision::Sega837_14624R.cpu_marking(), "HD6417091T");
    assert_eq!(
        BoardRevision::Sega837_14624R.boot_flash_kind(),
        BootFlashKind::Ic48
    );

    let s0 = vec![0xF0u8; BOOT_FLASH_WINDOW];
    let s1 = vec![0xF1u8; BOOT_FLASH_WINDOW];
    let s2 = vec![0xF2u8; BOOT_FLASH_WINDOW];
    let mut s3 = vec![FLASH_ERASED; BOOT_FLASH_WINDOW];
    s3[0x1_0000] = 0xAA;

    let cfg = BootFlashConfig {
        kind: BootFlashKind::Ic48,
        program_ticks: 100,
        sector_erase_ticks: 400,
        chip_erase_ticks: 900,
        lower_half_protected: true,
    };
    assert_eq!(IC48_SLICES, 4);
    assert_eq!(
        BootMemory::from_ic48_slices(BootFlashConfig::ic23_default(), &[&s0, &s1, &s2, &s3], 0)
            .err(),
        Some(MemoryError::WrongLength)
    );

    let mut mem = BootMemory::from_ic48_slices(cfg, &[&s0, &s1, &s2, &s3], 3).unwrap();
    assert_eq!(mem.active_slice(), 3);
    assert_eq!(mem.flash_slice(0).unwrap()[0], 0xF0);
    assert_eq!(mem.flash_slice(3).unwrap()[0x1_0000], 0xAA);
    assert_eq!(mem.flash_slice(4), None);

    // Lower 64 KiB of each IC48 slice is protected when lower_half_protected is set.
    assert!(mem.is_sector_protected(3, 0x0000));
    assert!(mem.is_sector_protected(3, 0xFFFF));
    assert!(!mem.is_sector_protected(3, 0x1_0000));
    assert_eq!(
        mem.sector_bounds(3, 0x1_0020),
        Some((3 * BOOT_FLASH_WINDOW + 0x1_0000, IC48_SECTOR_BYTES))
    );

    // Start byte program in slice 3 upper half (0x1_0004 = 0x5C) at tick 1_000,
    // then switch visible bank to slice 0 BEFORE deadline!
    mem.write_byte(1_000, 0x0555, 0xAA);
    mem.write_byte(1_000, 0x02AA, 0x55);
    mem.write_byte(1_000, 0x0555, 0xA0);
    mem.write_byte(1_000, 0x1_0004, 0x5C);
    assert!(mem.is_busy());
    assert_eq!(mem.next_deadline(), Some(1_100));

    mem.set_active_slice(0).unwrap();
    assert_eq!(mem.active_slice(), 0);
    // Guest reads while busy still report DQ6 toggle regardless of visible slice.
    let p1 = mem.read_byte(1_050, 0).unwrap();
    let p2 = mem.read_byte(1_060, 0).unwrap();
    assert_ne!(p1 & 0x40, p2 & 0x40);
    // Writes while busy are ignored and do not shift deadline.
    mem.write_byte(1_070, 0x0555, 0xAA);
    assert_eq!(mem.next_deadline(), Some(1_100));

    // Settle at deadline: slice 3 received 0x5C, slice 0 stayed 0xF0.
    assert_eq!(mem.read_byte(1_100, 0), Some(0xF0));
    assert!(!mem.is_busy());
    assert_eq!(mem.peek_flash_slice(3, 0x1_0004), Some(0x5C));
    assert_eq!(mem.peek_flash_slice(0, 0x1_0004), Some(0xF0));

    // Sector erase on slice 3 upper 64 KiB clears 0x1_0000 and 0x1_0004 to 0xFF.
    mem.set_active_slice(3).unwrap();
    mem.write_byte(2_000, 0x0555, 0xAA);
    mem.write_byte(2_000, 0x02AA, 0x55);
    mem.write_byte(2_000, 0x0555, 0x80);
    mem.write_byte(2_000, 0x0555, 0xAA);
    mem.write_byte(2_000, 0x02AA, 0x55);
    mem.write_byte(2_000, 0x1_0000, 0x30);
    assert_eq!(mem.state().busy(), FlashBusy::SectorErase);
    assert_eq!(mem.read_byte(2_400, 0x1_0000), Some(FLASH_ERASED));
    assert_eq!(mem.peek_flash_slice(3, 0x1_0004), Some(FLASH_ERASED));
    assert_eq!(mem.peek_flash_slice(2, 0x1_0000), Some(0xF2));

    // Chip erase clears every unprotected upper 64 KiB sector across all 4 slices
    // while preserving protected lower halves!
    mem.write_byte(3_000, 0x0555, 0xAA);
    mem.write_byte(3_000, 0x02AA, 0x55);
    mem.write_byte(3_000, 0x0555, 0x80);
    mem.write_byte(3_000, 0x0555, 0xAA);
    mem.write_byte(3_000, 0x02AA, 0x55);
    mem.write_byte(3_000, 0x0555, 0x10);
    assert_eq!(mem.state().busy(), FlashBusy::ChipErase);
    mem.settle(3_900);
    assert!(!mem.is_busy());
    for slice in 0..4u8 {
        assert_eq!(mem.peek_flash_slice(slice, 0x1_0000), Some(FLASH_ERASED));
    }
    assert_eq!(mem.peek_flash_slice(0, 0x0000), Some(0xF0));
    assert_eq!(mem.peek_flash_slice(1, 0x0000), Some(0xF1));
    assert_eq!(mem.peek_flash_slice(2, 0x0000), Some(0xF2));

    // Reset command FSM leaves committed flash and SRAM untouched.
    mem.write_byte(4_000, SRAM_BASE + 12, 0x99);
    mem.write_byte(4_000, 0x0555, 0xAA);
    mem.reset_command_fsm();
    assert!(!mem.is_busy());
    assert_eq!(mem.peek_sram_byte(12), Some(0x99));
    assert_eq!(mem.peek_flash_slice(0, 0), Some(0xF0));

    // `new_for_revision` validates length for IC48.
    let img512 = vec![0x42u8; IC48_BYTES];
    let rev_mem = BootMemory::new_for_revision(BoardRevision::Sega837_14624R, &img512, 1).unwrap();
    assert_eq!(rev_mem.peek_flash_byte(0), Some(0x42));
}

#[test]
fn m3b_type1_pcb_profile_sockets_and_mirror() {
    use crate::cart::{SINGLE_BANK_CART_BYTES, TYPE1_IC10_BASE, TYPE1_SLOT_BYTES};

    // 1. Type 1 (`AM3AGB-04`): dolphin-style 8 MiB program + 5x16 MiB data sockets, 0x00 fill.
    let mut t1 = CartridgeImage::for_type1(0x00).unwrap();
    assert_eq!(t1.pcb_profile().pcb_id, "AM3AGB-04");
    assert_eq!(t1.size() as usize, SINGLE_BANK_CART_BYTES);
    t1.place_type1_program(vec![0x11; 64].into_boxed_slice(), false)
        .unwrap();
    t1.place_type1_mask_slot(0, vec![0x10; 32].into_boxed_slice())
        .unwrap(); // IC10 at 0x0080_0000
    for slot in 1..=5u8 {
        t1.place_type1_mask_slot(slot, vec![0x20 + slot; 64].into_boxed_slice())
            .unwrap();
    }
    assert_eq!(
        t1.place_type1_mask_slot(8, vec![1; 4].into_boxed_slice()),
        Err(CartError::InvalidSlot)
    );
    assert_eq!(
        t1.place_type2_data_slot(0, 0, vec![1; 4].into_boxed_slice()),
        Err(CartError::WrongBoard)
    );
    assert_eq!(t1.first_populated_range(), Some((0, 64)));
    assert_eq!(
        t1.last_populated_range(),
        Some((5 * TYPE1_SLOT_BYTES, u64::from(5 * TYPE1_SLOT_BYTES) + 64))
    );
    assert!(t1.is_populated(u64::from(TYPE1_IC10_BASE)));
    assert_eq!(t1.read_byte(u64::from(TYPE1_IC10_BASE)), 0x10);
    assert!(!t1.is_populated(u64::from(6 * TYPE1_SLOT_BYTES)));
    assert_eq!(t1.read_byte(u64::from(6 * TYPE1_SLOT_BYTES)), 0x00);
    assert!(t1.bank_has_data(0));
    assert!(!t1.bank_has_data(1));

    // Type 1 mirrored program flash across upper half (0x0000_0000..0x0100_0000).
    let mut t1_mirror = CartridgeImage::for_type1(0xFF).unwrap();
    t1_mirror
        .place_type1_program(vec![0xDE, 0xAD, 0xBE, 0xEF].into_boxed_slice(), true)
        .unwrap();
    assert_eq!(t1_mirror.read_byte(0x0080_0000), 0xDE);
    assert_eq!(t1_mirror.read_byte(0x00FF_FFFF), 0xEF);
    assert_eq!(
        t1_mirror.place_type1_mask_slot(0, vec![0xAA; 4].into_boxed_slice()),
        Err(CartError::OverlappingSocket)
    );
}

#[test]
fn m3b_type2_pcb_profile_banks_fmem_mirror_and_boundary_wrap() {
    use crate::cart::TYPE2_FMEM2_BASE;

    // 2. Type 2 (`AM3ALW-02`): FMEM1 mirrored, FMEM2 absent, 7 data slots (ngbc-style),
    // bank 3 absent, and 128 MiB intra-bank boundary wrap.
    let mut t2 = CartridgeImage::for_type2(0xFF).unwrap();
    assert_eq!(t2.pcb_profile().pcb_id, "AM3ALW-02");
    assert!(t2.pcb_profile().supports_bank_select);
    t2.place_type2_fmem1(vec![0x34, 0x12, 0x78, 0x56].into_boxed_slice(), true)
        .unwrap();
    // FMEM1 mirrors into 0x0080_0000..0x00FF_FFFF; FMEM2 at 0x0100_0000 is absent (0xFF).
    assert_eq!(t2.read_u16_le(0x0080_0000), 0x1234);
    assert!(!t2.is_populated(u64::from(TYPE2_FMEM2_BASE)));
    assert_eq!(t2.read_byte(u64::from(TYPE2_FMEM2_BASE)), 0xFF);
    // Populate 7 ngbc-class data slots: bank 0 (slots 0,1,2), bank 1 (slots 0,1,2), bank 2 (slot 0 = 288 MiB).
    let ngbc_slots = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (2, 0)];
    for (idx, &(bank, slot)) in ngbc_slots.iter().enumerate() {
        let marker = u8::try_from(0x40 + idx).unwrap();
        t2.place_type2_data_slot(bank, slot, vec![marker; 64].into_boxed_slice())
            .unwrap();
    }
    // Bank 2 slot 1 (320 MiB) and bank 3 are past 320 MiB -> SocketOutOfBounds.
    assert_eq!(
        t2.place_type2_data_slot(2, 1, vec![0xAA; 16].into_boxed_slice()),
        Err(CartError::SocketOutOfBounds)
    );
    assert_eq!(
        t2.place_type2_data_slot(3, 0, vec![0xAA; 16].into_boxed_slice()),
        Err(CartError::SocketOutOfBounds)
    );
    assert!(t2.bank_has_data(0));
    assert!(t2.bank_has_data(1));
    assert!(t2.bank_has_data(2));
    assert!(!t2.bank_has_data(3));
    assert_eq!(
        CartridgeImage::type2_data_slot_base(2, 0),
        Some(288 * 1024 * 1024)
    );
    // Place bytes at the end of bank 0 (`0x07FF_FFF0..0x0800_0000`) to verify
    // 27-bit bank-boundary wrap stays inside bank 0 rather than bleeding into bank 1!
    t2.place_socket(BANK_STRIDE - 16, vec![0xB0; 16].into_boxed_slice())
        .unwrap();

    let mut cart2 = Cartridge::new(t2);
    // Latch prog_addr = TYPE2_BANK_SELECT_WORD first, then select Record 0.
    // Writing +0x80 switches bank BEFORE reselect without changing StreamSource::Record!
    cart2.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16);
    cart2.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16);
    cart2.write_reg(REG_RECORD, 0);
    let mut peek4 = [0u8; 4];
    cart2.peek_stream(0, &mut peek4);
    assert_eq!(peek4, [0x40; 4]); // bank 0 slot 0
    cart2.write_reg(REG_PIO_DATA, 1); // switch to bank 1 without reselecting record
    cart2.peek_stream(0, &mut peek4);
    assert_eq!(peek4, [0x43; 4]); // bank 1 slot 0

    // Writing REG_PROG_HI/LO switches active stream to Program at 0x00FF_FFFE
    // (last 2 bytes of mirrored FMEM1 + 2 bytes of absent FMEM2 = [0x78, 0x56, 0xFF, 0xFF]);
    // reselecting Record 0 returns to bank 1 slot 0.
    cart2.write_reg(REG_PROG_HI, (TYPE2_BANK_SELECT_WORD >> 16) as u16);
    cart2.write_reg(REG_PROG_LO, (TYPE2_BANK_SELECT_WORD & 0xFFFF) as u16);
    cart2.peek_stream(0, &mut peek4);
    assert_eq!(peek4, [0x78, 0x56, 0xFF, 0xFF]);
    cart2.write_reg(REG_RECORD, 0);
    cart2.peek_stream(0, &mut peek4);
    assert_eq!(peek4, [0x43; 4]);

    // Verify 128 MiB wrap on bank 0: start DMA at local offset BANK_STRIDE - 16 for 32 bytes.
    cart2.write_reg(REG_PIO_DATA, 0); // back to bank 0
    let mut wrap_st = cart2.save_state();
    wrap_st.source = StreamSource::Record;
    wrap_st.stream_pos = u64::from(BANK_STRIDE - 16);
    cart2.load_state(wrap_st).unwrap();
    let mut wrap_buf = [0u8; 32];
    cart2.peek_stream(0, &mut wrap_buf);
    assert_eq!(&wrap_buf[..16], &[0xB0; 16]);
    // Wrapped 16 bytes read from bank 0 local 0x0000_0000 (FMEM1 repeating 34 12 78 56)!
    assert_eq!(&wrap_buf[16..20], &[0x34, 0x12, 0x78, 0x56]);
}

#[test]
fn m3b_type3_and_development_pcb_profiles_sockets_and_rotation() {
    use crate::cart::{
        DEV_DATA_BASE, DEV_MAX_SOCKETS, DEV_SLOT_BYTES, DisplayRotation, TYPE3_DATA_BASE,
        TYPE3_MAX_SOCKETS, TYPE3_SLOT_BYTES,
    };

    // 3. Type 3 (`171-8355A`): MirrorFlash U3..U16 + vertical rotation metadata (`blokpong`).
    assert_eq!(CartridgeImage::type3_socket_label(0), Some("U3"));
    assert_eq!(CartridgeImage::type3_socket_label(7), Some("U16"));
    assert_eq!(CartridgeImage::type3_socket_label(8), None);
    let mut t3 = CartridgeImage::for_type3(0xFF, DisplayRotation::Rot90).unwrap();
    assert_eq!(t3.pcb_profile().pcb_id, "171-8355A");
    assert_eq!(t3.rotation(), DisplayRotation::Rot90);
    assert!(t3.rotation().is_vertical());
    assert_eq!(t3.rotation().degrees(), 90);
    assert_eq!(t3.data_base(), TYPE3_DATA_BASE);
    t3.place_type3_slot(0, vec![0x31; 32].into_boxed_slice())
        .unwrap(); // U3
    t3.place_type3_slot(TYPE3_MAX_SOCKETS - 1, vec![0x38; 32].into_boxed_slice())
        .unwrap(); // U16 (last slot at 112 MiB)
    assert_eq!(
        t3.place_type3_slot(TYPE3_MAX_SOCKETS, vec![1; 4].into_boxed_slice()),
        Err(CartError::InvalidSlot)
    );
    assert_eq!(t3.read_byte(0), 0x31);
    assert_eq!(t3.read_byte(u64::from(TYPE3_SLOT_BYTES)), 0xFF); // unpopulated U1
    assert_eq!(t3.read_byte(u64::from(7 * TYPE3_SLOT_BYTES)), 0x38); // U16

    // 4. Development (`SYSTEMX 3MODE Rev.B`): 16x8 MiB flash slots (`IC12..=IC27`, `rumblefp`).
    assert_eq!(CartridgeImage::dev_socket_label(0), Some("IC12"));
    assert_eq!(CartridgeImage::dev_socket_label(15), Some("IC27"));
    assert_eq!(CartridgeImage::dev_socket_label(16), None);
    let mut dev = CartridgeImage::for_development(0xFF, DEV_DATA_BASE).unwrap();
    assert_eq!(dev.pcb_profile().pcb_id, "SYSTEMX 3MODE Rev.B");
    dev.place_dev_slot(0, vec![0xD0; 32].into_boxed_slice())
        .unwrap(); // IC12
    dev.place_dev_slot(DEV_MAX_SOCKETS - 1, vec![0xDF; 32].into_boxed_slice())
        .unwrap(); // IC27 at 120 MiB
    assert_eq!(
        dev.place_dev_slot(DEV_MAX_SOCKETS, vec![1; 4].into_boxed_slice()),
        Err(CartError::InvalidSlot)
    );
    assert_eq!(dev.read_byte(0), 0xD0);
    assert_eq!(dev.read_byte(u64::from(DEV_SLOT_BYTES)), 0xFF); // unpopulated IC13
    assert_eq!(dev.read_byte(u64::from(15 * DEV_SLOT_BYTES)), 0xDF); // IC27
}

// ---------------------------------------------------------------------------
// M2: Authorized protection-device boundary tests
// ---------------------------------------------------------------------------

// Synthetic clean-room test transform device (no real keys; purely unit-test XOR).
struct SyntheticXorDevice {
    board: CartridgeBoard,
    fail_at: Option<u64>,
}

impl crate::protection::ProtectionDevice for SyntheticXorDevice {
    fn board(&self) -> CartridgeBoard {
        self.board
    }

    fn scheme(&self) -> crate::protection::ProtectionScheme {
        crate::protection::ProtectionScheme::BoardLogicTransform
    }

    fn transform_dma_word(
        &self,
        cart_addr: u64,
        raw_word: u16,
    ) -> Result<u16, crate::protection::ProtectionError> {
        if self.fail_at == Some(cart_addr) {
            return Err(crate::protection::ProtectionError::TransformFailed);
        }
        #[allow(clippy::cast_possible_truncation)]
        let mask = ((cart_addr as u16) ^ 0xA55A).wrapping_add(1);
        Ok(raw_word ^ mask)
    }
}

#[test]
fn m2_sha256_vectors_and_unprotected_profile_boundary() {
    use crate::protection::{
        PassthroughProtection, ProtectionDevice, ProtectionError, ProtectionMaterial,
        ProtectionProfile, sha256, validate_inventory, verify_execution,
    };

    // Standard FIPS 180-4 SHA-256 test vectors ("" and "abc").
    assert_eq!(
        sha256(b""),
        [
            0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
            0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
            0x78, 0x52, 0xb8, 0x55,
        ]
    );
    assert_eq!(
        sha256(b"abc"),
        [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ]
    );

    // Build a synthetic Type 1 cartridge with deterministic test program bytes.
    let prog_bytes: Vec<u8> = (0u8..64).collect();
    let prog_digest = sha256(&prog_bytes);
    let mut img = CartridgeImage::for_type1(0xFF).unwrap();
    img.place_type1_program(prog_bytes.clone().into_boxed_slice(), false)
        .unwrap();

    // 1. Unprotected profile: passes inventory + execution, rejects unexpected material.
    let unprot = ProtectionProfile::unprotected(CartridgeBoard::Type1);
    assert_eq!(
        validate_inventory(&img, &unprot, Some(prog_digest), None),
        Ok(())
    );
    let verified_unprot = verify_execution(
        &img,
        &unprot,
        Some(prog_digest),
        None,
        None::<&PassthroughProtection>,
    )
    .unwrap();
    let passthrough = PassthroughProtection::from_verified(verified_unprot).unwrap();
    assert_eq!(passthrough.board(), CartridgeBoard::Type1);

    let dummy_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        vec![1; 16].into_boxed_slice(),
    );
    assert_eq!(
        validate_inventory(&img, &unprot, Some(prog_digest), Some(&dummy_mat)),
        Err(ProtectionError::UnexpectedMaterial)
    );
}

#[test]
fn m2_protection_boundary_refuses_missing_truncated_and_mismatched_material() {
    use crate::protection::{
        ProtectionError, ProtectionMaterial, ProtectionProfile, ProtectionReadiness,
        evaluate_readiness, sha256, validate_inventory,
    };

    let prog_bytes: Vec<u8> = (0u8..64).collect();
    let prog_digest = sha256(&prog_bytes);
    let mut img = CartridgeImage::for_type1(0xFF).unwrap();
    img.place_type1_program(prog_bytes.into_boxed_slice(), false)
        .unwrap();

    // Protected profile: strictly refuses missing, truncated, or mismatched inputs.
    let valid_payload = vec![0xA5u8; 32];
    let valid_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        valid_payload.into_boxed_slice(),
    );
    let profile = ProtectionProfile::protected(
        CartridgeBoard::Type1,
        16,
        Some(prog_digest),
        Some(valid_mat.material_digest()),
    );

    // Inventory-only refusal when neither material nor device is supplied.
    assert_eq!(
        evaluate_readiness(
            &img,
            &profile,
            Some(prog_digest),
            None,
            None::<&SyntheticXorDevice>
        ),
        ProtectionReadiness::InventoryOnly(ProtectionError::InventoryOnly)
    );
    assert_eq!(
        validate_inventory(&img, &profile, Some(prog_digest), None),
        Err(ProtectionError::MissingMaterial)
    );

    // Truncated material refused explicitly.
    let short_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        vec![0xA5; 8].into_boxed_slice(),
    );
    assert_eq!(
        validate_inventory(&img, &profile, Some(prog_digest), Some(&short_mat)),
        Err(ProtectionError::TruncatedMaterial {
            expected_min: 16,
            actual: 8,
        })
    );

    // Material board mismatch refused explicitly.
    let wrong_board_mat = ProtectionMaterial::new(
        CartridgeBoard::Type2,
        prog_digest,
        vec![0xA5; 32].into_boxed_slice(),
    );
    assert_eq!(
        validate_inventory(&img, &profile, Some(prog_digest), Some(&wrong_board_mat)),
        Err(ProtectionError::BoardMismatch {
            expected: CartridgeBoard::Type1,
            actual: CartridgeBoard::Type2,
        })
    );

    // Program digest mismatch refused explicitly.
    let bad_prog_digest = sha256(b"different program");
    assert_eq!(
        validate_inventory(&img, &profile, Some(bad_prog_digest), Some(&valid_mat)),
        Err(ProtectionError::ProgramDigestMismatch)
    );

    // Material digest mismatch refused explicitly.
    let tampered_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        vec![0x5A; 32].into_boxed_slice(),
    );
    assert_eq!(
        validate_inventory(&img, &profile, Some(prog_digest), Some(&tampered_mat)),
        Err(ProtectionError::MaterialDigestMismatch)
    );

    // Valid inventory material WITHOUT authorized ProtectionDevice still refuses execution!
    assert_eq!(
        validate_inventory(&img, &profile, Some(prog_digest), Some(&valid_mat)),
        Ok(())
    );
    assert_eq!(
        evaluate_readiness(
            &img,
            &profile,
            Some(prog_digest),
            Some(&valid_mat),
            None::<&SyntheticXorDevice>
        ),
        ProtectionReadiness::InventoryOnly(ProtectionError::UnverifiedDevice)
    );
}

#[test]
fn m2_protection_device_execution_and_pio_vs_protected_dma_separation() {
    use crate::{
        cart::G1ProtectedError,
        protection::{
            PassthroughProtection, ProtectionError, ProtectionMaterial, ProtectionProfile,
            evaluate_readiness, sha256, verify_execution,
        },
    };

    let prog_bytes: Vec<u8> = (0u8..64).collect();
    let prog_digest = sha256(&prog_bytes);
    let mut img = CartridgeImage::for_type1(0xFF).unwrap();
    img.place_type1_program(prog_bytes.into_boxed_slice(), false)
        .unwrap();
    let valid_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        vec![0xA5u8; 32].into_boxed_slice(),
    );
    let profile = ProtectionProfile::protected(
        CartridgeBoard::Type1,
        16,
        Some(prog_digest),
        Some(valid_mat.material_digest()),
    );

    // Wrong-board device refused explicitly.
    let wrong_dev = SyntheticXorDevice {
        board: CartridgeBoard::Type2,
        fail_at: None,
    };
    assert_eq!(
        verify_execution(
            &img,
            &profile,
            Some(prog_digest),
            Some(&valid_mat),
            Some(&wrong_dev)
        ),
        Err(ProtectionError::BoardMismatch {
            expected: CartridgeBoard::Type1,
            actual: CartridgeBoard::Type2,
        })
    );

    // Authorized matching device passes verification; PassthroughProtection still refuses it.
    let good_dev = SyntheticXorDevice {
        board: CartridgeBoard::Type1,
        fail_at: None,
    };
    let readiness = evaluate_readiness(
        &img,
        &profile,
        Some(prog_digest),
        Some(&valid_mat),
        Some(&good_dev),
    );
    assert!(readiness.is_ready());
    let verified_prot = readiness.verified().unwrap();
    assert_eq!(
        PassthroughProtection::from_verified(verified_prot),
        Err(ProtectionError::UnverifiedDevice)
    );

    // Verify protected G1 DMA transforms words while PIO stays raw and sockets stay immutable.
    let mut cart = Cartridge::new(img);
    assert_eq!(cart.read_pio(), 0x0100); // raw untransformed word at byte 0..2
    cart.start_dma(
        1_000,
        G1DmaRequest {
            dest: 0x0C01_0000,
            length: 32,
            direction: G1Direction::FromCart,
            allowed_range: None,
        },
    )
    .unwrap();
    let mut dma_out = [0xCCu8; 32];
    let due = 1_000 + G1_TICKS_PER_UNIT;

    // A failing protection device must abort BEFORE mutating `dma_out` or advancing cursors!
    let failing_dev = SyntheticXorDevice {
        board: CartridgeBoard::Type1,
        fail_at: Some(4),
    };
    assert_eq!(
        cart.commit_dma_unit_protected(due, &mut dma_out, &failing_dev),
        Err(G1ProtectedError::Protection(
            ProtectionError::TransformFailed
        ))
    );
    assert_eq!(dma_out, [0xCCu8; 32]);
    assert_eq!(cart.gdlend(), 0);
    assert_eq!(cart.state().stream_pos, 0);

    // With the valid device, commit succeeds and transforms every 16-bit word.
    let commit = cart
        .commit_dma_unit_protected(due, &mut dma_out, &good_dev)
        .unwrap();
    assert!(commit.completed);
    let expected_word0 = 0x0100u16 ^ (0xA55Au16.wrapping_add(1));
    assert_eq!(u16::from_le_bytes([dma_out[0], dma_out[1]]), expected_word0);
    // Underlying socket and PIO remain completely immutable.
    assert_eq!(cart.read_pio(), 0x0100);
    assert_eq!(cart.image().read_u16_le(0), 0x0100);
}

#[test]
fn m2_file_origin_passes_through_the_protection_device() {
    use crate::protection::{ProtectionDevice, ProtectionError};

    const RECORD: u32 = TYPE1_DATA_BASE + 64;
    const ORIGIN: u32 = 0x0001_0240;
    let device = SyntheticXorDevice {
        board: CartridgeBoard::Type1,
        fail_at: None,
    };
    // The XOR of the test device is its own inverse.
    let seal = |addr: u32, word: u16| {
        device
            .transform_dma_word(u64::from(addr), word)
            .unwrap()
            .to_le_bytes()
    };
    let [lo, hi] = [0x0240u16, 0x0001];
    let mut data = vec![0u8; 0x1_0400];
    data[64 + 8..64 + 10].copy_from_slice(&seal(RECORD + 8, lo));
    data[64 + 10..64 + 12].copy_from_slice(&seal(RECORD + 10, hi));
    let mut img = CartridgeImage::for_type1(0xFF).unwrap();
    img.place_socket(TYPE1_DATA_BASE, data.into_boxed_slice())
        .unwrap();
    let mut cart = Cartridge::new(img);

    assert!(cart.write_reg_protected(REG_FILE_RECORD, 1, &device));
    assert_eq!(cart.state().file_origin, ORIGIN);
    assert!(cart.write_reg_protected(REG_FILE_HI, 0, &device));
    assert!(cart.write_reg_protected(REG_FILE_LO, 0x20, &device));
    assert_eq!(
        cart.current_stream_physical_addr(),
        u64::from(TYPE1_DATA_BASE + ORIGIN + 0x40)
    );
    assert_eq!(cart.check_file_origin(&device), Ok(()));

    // The stored longword is another origin.
    assert!(cart.write_reg(REG_FILE_RECORD, 1));
    assert_ne!(cart.state().file_origin, ORIGIN);

    // Neither half of an origin that the device refuses is kept.
    for fail_at in [RECORD + 8, RECORD + 10] {
        let refusing = SyntheticXorDevice {
            board: CartridgeBoard::Type1,
            fail_at: Some(u64::from(fail_at)),
        };
        assert!(cart.write_reg_protected(REG_FILE_RECORD, 1, &refusing));
        assert_eq!(cart.state().file_origin, 0);
        assert_eq!(
            cart.check_file_origin(&refusing),
            Err(ProtectionError::TransformFailed)
        );
    }
    let other_board = SyntheticXorDevice {
        board: CartridgeBoard::Type2,
        fail_at: None,
    };
    let mismatch = ProtectionError::BoardMismatch {
        expected: CartridgeBoard::Type1,
        actual: CartridgeBoard::Type2,
    };
    assert_eq!(cart.check_file_origin(&other_board), Err(mismatch));
    assert_eq!(cart.peek_unit_protected(32, &other_board), Err(mismatch));
}

// ---------------------------------------------------------------------------
// M4: Specialized cabinet control kits (4P, driving, light-gun, relative encoder)
// ---------------------------------------------------------------------------

#[test]
fn m4_four_player_kit_ports_chutes_and_four_coin_counters() {
    use crate::kits::{CabinetKitKind, FourPlayerKit, FourPlayerState};

    assert_eq!(CabinetKitKind::FourPlayer.expected_ext_id_byte(), 0x00);
    let mut kit = FourPlayerKit::new(DipSwitches::OPERATOR_DEFAULT);
    assert_eq!(kit.read_g2(G2_EXT_ID_OFFSET), Some(0x00));

    // All 4 players and 4 coin chutes independently.
    kit.set_inputs(
        100,
        [PLAYER_PUSH1, PLAYER_PUSH2, PLAYER_PUSH3, PLAYER_START],
        SWITCH_COIN1 | SWITCH_COIN2 | SWITCH_COIN3 | SWITCH_COIN4,
    )
    .unwrap();
    assert_eq!(
        kit.ft0_condition(0).buttons_active_low,
        FT0_IDLE_MASK & !FT0_PUSH1_BIT
    );
    assert_eq!(
        kit.ft0_condition(1).buttons_active_low,
        FT0_IDLE_MASK & !FT0_PUSH2_BIT
    );
    assert_eq!(
        kit.ft0_condition(2).buttons_active_low,
        FT0_IDLE_MASK & !FT0_PUSH3_BIT
    );
    assert_eq!(
        kit.ft0_condition(3).buttons_active_low,
        FT0_IDLE_MASK & !FT0_START_BIT
    );
    assert_eq!(kit.read_g2(G2_COIN_OFFSET), Some(0xF0));
    assert_eq!(kit.coin_edges(), [1, 1, 1, 1]);

    // Base meters 1-2 (+288) and expansion meters 3-4 (+28C CN304) with lockouts.
    assert!(kit.write_g2(200, G2_METER_LOCKOUT_OFFSET, 0x05)); // meter 1 + lockout 1
    assert!(kit.write_g2(210, G2_METER_LOCKOUT_OFFSET, 0x05)); // steady high -> no double count
    assert!(kit.write_g2(220, G2_EXT_OUT_OFFSET, 0x0B)); // meters 3&4 + lockout 4
    assert!(kit.write_g2(230, G2_EXT_OUT_OFFSET, 0x0B)); // steady high -> no double count
    assert!(kit.write_g2(240, G2_EXT_OUT_OFFSET, 0x00));
    assert!(kit.write_g2(250, G2_EXT_OUT_OFFSET, 0x01)); // meter 3 second pulse
    assert_eq!(kit.meter_edges(), [1, 0, 2, 1]);
    assert_eq!(kit.last_meter_ticks(), [200, 0, 250, 220]);
    assert_eq!(kit.lockouts(), 0x01); // lockout 1 still latched on +288, +28C lockouts cleared

    // Pod snapshot round-trip.
    let saved = kit.save_state();
    let decoded = pod_roundtrip(saved, FourPlayerState::new(DipSwitches::OPERATOR_DEFAULT));
    assert_eq!(decoded, saved);
    let mut restored = FourPlayerKit::new(DipSwitches::OPERATOR_DEFAULT);
    restored.load_state(decoded).unwrap();
    assert_eq!(restored.save_state(), saved);
}

#[test]
fn m4_driving_kit_extrema_calibration_gears_and_outputs() {
    use crate::kits::{
        CabinetKitKind, DrivingCalibration, DrivingInput, DrivingKit, DrivingKitState, GearPosition,
    };

    assert_eq!(CabinetKitKind::Driving.expected_ext_id_byte(), 0x00);
    let mut kit = DrivingKit::new(DipSwitches::OPERATOR_DEFAULT);
    assert_eq!(kit.read_g2(G2_EXT_ID_OFFSET), Some(0x00));

    // Extrema sweep: full left + full throttle + zero brake + 2nd gear.
    kit.set_input(
        100,
        DrivingInput {
            steering: 0x00,
            accelerator: 0xFF,
            brake: 0x00,
            gear: GearPosition::Second,
            buttons: PLAYER_START,
            switches: 0,
        },
    )
    .unwrap();
    let port0 = kit.ft0_condition(0);
    assert_eq!(
        port0.buttons_active_low,
        FT0_IDLE_MASK & !(FT0_PUSH2_BIT | FT0_START_BIT)
    );
    let port2 = kit.ft0_condition(2);
    assert_eq!(port2.axes, [0xFF, 0x00, 0x00, 0x80, 0x80, 0x80]);

    // Full right + full brake + ShiftUp.
    kit.set_input(
        200,
        DrivingInput {
            steering: 0xFF,
            accelerator: 0x00,
            brake: 0xFF,
            gear: GearPosition::ShiftUp,
            buttons: 0,
            switches: SWITCH_COIN1,
        },
    )
    .unwrap();
    assert_eq!(
        kit.ft0_condition(0).buttons_active_low,
        FT0_IDLE_MASK & !FT0_UP_BIT
    );
    assert_eq!(
        kit.ft0_condition(2).axes,
        [0x00, 0xFF, 0xFF, 0x80, 0x80, 0x80]
    );
    assert_eq!(kit.read_g2(G2_COIN_OFFSET), Some(0xFE));

    // Dead zone + polarity inversion (integer-only).
    assert_eq!(
        kit.set_calibration(DrivingCalibration {
            steering_dead_zone: 65,
            ..DrivingCalibration::default()
        }),
        Err(StateError::InvalidScalar)
    );
    kit.set_calibration(DrivingCalibration {
        steering_dead_zone: 8,
        invert_steering: true,
        invert_accelerator: true,
        invert_brake: false,
    })
    .unwrap();
    // Steering near center snaps to 0x80; full left (0x00) inverts to 0xFF.
    kit.set_input(
        300,
        DrivingInput {
            steering: 0x7B, // inverted = 0x84, diff from 0x80 = 4 <= 8 -> 0x80
            accelerator: 0x00,
            brake: 0x40,
            gear: GearPosition::Neutral,
            buttons: 0,
            switches: 0,
        },
    )
    .unwrap();
    assert_eq!(kit.effective_steering(), 0x80);
    assert_eq!(kit.effective_accelerator(), 0xFF);
    assert_eq!(kit.effective_brake(), 0x40);

    // Lamps & motor output decoded from G2 +28C.
    assert!(kit.write_g2(400, G2_EXT_OUT_OFFSET, 0x003A_0055 & 0xFFFF));
    assert!(kit.write_g2(410, G2_EXT_OUT_OFFSET, 0x7F_15));
    assert_eq!(kit.output().lamps, 0x15);
    assert_eq!(kit.output().motor_command, 0x7F);
    assert_eq!(kit.output().last_update_tick, 410);

    // Pod snapshot round-trip.
    let saved = kit.save_state();
    let decoded = pod_roundtrip(
        saved,
        DrivingKit::new(DipSwitches::OPERATOR_DEFAULT).save_state(),
    );
    assert_eq!(decoded, saved);
    let mut bad: DrivingKitState = decoded;
    bad.calibration.steering_dead_zone = 99;
    assert_eq!(kit.load_state(bad), Err(StateError::InvalidScalar));
}

#[test]
fn m4_light_gun_kit_ext_id_spg_latch_and_offscreen_transitions() {
    use crate::kits::{CabinetKitKind, LightGunInput, LightGunKit, RasterGeometry};

    assert_eq!(CabinetKitKind::LightGun.expected_ext_id_byte(), 0x50);
    let mut kit = LightGunKit::new(DipSwitches::new(VideoMode::Vga31kHz, false));
    assert_eq!(kit.read_g2(G2_EXT_ID_OFFSET), Some(0x50));
    assert_eq!(kit.raster(), RasterGeometry::VGA_31KHZ);

    // Unarmed gun mode produces no latch even when aimed onscreen with trigger held.
    kit.set_gun_input(
        0,
        LightGunInput {
            trigger: true,
            reload: false,
            start: true,
            aim_x: 320,
            aim_y: 240,
            offscreen: false,
        },
    )
    .unwrap();
    assert_eq!(kit.sample_optical_pulse(0, 1_000, 0), None);
    assert_eq!(
        kit.ft0_condition(2).buttons_active_low,
        FT0_IDLE_MASK & !(FT0_PUSH1_BIT | FT0_START_BIT)
    );

    // Arm gun mode -> optical pulse latches exact SPG_TRIGGER_POS ((240 << 16) | 320).
    kit.set_gun_mode(0, true).unwrap();
    let latch = kit.sample_optical_pulse(0, 1_500, 0).unwrap();
    assert_eq!((latch.x, latch.y, latch.tick), (320, 240, 1_500));
    assert_eq!(latch.to_spg_trigger_pos(), (0x00F0u32 << 16) | 0x0140);
    assert_eq!(kit.latched_pulse(0), Some(latch));

    // Transition onscreen -> offscreen: clears stale latch, suppresses pulse, counts offscreen shot.
    kit.set_gun_input(
        0,
        LightGunInput {
            trigger: false,
            reload: false,
            start: false,
            aim_x: 320,
            aim_y: 240,
            offscreen: true,
        },
    )
    .unwrap();
    assert_eq!(kit.latched_pulse(0), None);
    kit.set_gun_input(
        0,
        LightGunInput {
            trigger: true,
            reload: true,
            start: false,
            aim_x: 320,
            aim_y: 240,
            offscreen: true,
        },
    )
    .unwrap();
    assert_eq!(kit.sample_optical_pulse(0, 2_000, 0), None);
    assert_eq!(kit.gun_state(0).unwrap().offscreen_shots, 1);
    assert_eq!(
        kit.ft0_condition(2).buttons_active_low,
        FT0_IDLE_MASK & !(FT0_PUSH1_BIT | FT0_PUSH2_BIT)
    );

    // Out-of-bounds coordinates on 15 kHz RGB (640x240) automatically count as offscreen.
    kit.set_raster(RasterGeometry::RGB_15KHZ).unwrap();
    kit.set_gun_mode(1, true).unwrap();
    kit.set_gun_input(
        1,
        LightGunInput {
            trigger: true,
            reload: false,
            start: false,
            aim_x: 100,
            aim_y: 300, // >= 240 height!
            offscreen: false,
        },
    )
    .unwrap();
    assert!(kit.gun_state(1).unwrap().effective_offscreen);
    assert_eq!(kit.sample_optical_pulse(1, 2_500, 1), None);

    // Return onscreen at valid 15 kHz coordinates -> latches with odd field parity.
    kit.set_gun_input(
        1,
        LightGunInput {
            trigger: true,
            reload: false,
            start: false,
            aim_x: 639,
            aim_y: 239,
            offscreen: false,
        },
    )
    .unwrap();
    let p2_latch = kit.sample_optical_pulse(1, 3_000, 1).unwrap();
    assert_eq!(p2_latch.field_parity, 1);
    assert_eq!(p2_latch.to_spg_trigger_pos(), (0x00EFu32 << 16) | 0x027F);

    // Pod snapshot round-trip.
    let saved = kit.save_state();
    let decoded = pod_roundtrip(
        saved,
        LightGunKit::new(DipSwitches::OPERATOR_DEFAULT).save_state(),
    );
    assert_eq!(decoded, saved);
    let mut restored = LightGunKit::new(DipSwitches::OPERATOR_DEFAULT);
    restored.load_state(decoded).unwrap();
    assert_eq!(restored.save_state(), saved);
}

#[test]
fn m4_relative_encoder_kit_ext_id_clamping_polarity_and_reset_on_read() {
    use crate::kits::{
        CabinetKitKind, ENCODER_AXIS_BIAS, ENCODER_DELTA_MAX, ENCODER_DELTA_MIN, RelativeEncoderKit,
    };

    assert_eq!(CabinetKitKind::RelativeEncoder.expected_ext_id_byte(), 0xA0);
    let mut kit = RelativeEncoderKit::new(DipSwitches::OPERATOR_DEFAULT);
    assert_eq!(kit.read_g2(G2_EXT_ID_OFFSET), Some(0xA0));

    // Accumulate signed deltas and hold button 0 (active-high bit 0 -> active-low 0xFE).
    kit.set_buttons(0, 0x01).unwrap();
    kit.add_delta(0, 25, -40, 120).unwrap();
    kit.add_delta(0, 10, -5, -20).unwrap();

    // Side-effect-free peek sees accumulated totals without clearing them.
    let peeked = kit.peek_report(0).unwrap();
    assert_eq!((peeked.dx, peeked.dy, peeked.dreel), (35, -45, 100));
    assert_eq!(peeked.overflow, 0);
    assert_eq!(peeked.buttons_active_low, 0xFE);

    // First guest poll emits totals and resets accumulators to 0 while keeping button held!
    let polled = kit.poll_report(0).unwrap();
    assert_eq!(polled, peeked);
    let wire = polled.to_ft9_bytes();
    assert_eq!(wire[0], 0xFE);
    assert_eq!(
        u16::from_le_bytes([wire[4], wire[5]]),
        ENCODER_AXIS_BIAS + 35
    );
    assert_eq!(
        u16::from_le_bytes([wire[6], wire[7]]),
        ENCODER_AXIS_BIAS - 45
    );
    assert_eq!(
        u16::from_le_bytes([wire[8], wire[9]]),
        ENCODER_AXIS_BIAS + 100
    );
    assert_eq!(u16::from_le_bytes([wire[10], wire[11]]), ENCODER_AXIS_BIAS);

    // Second poll with no further motion returns exact zero deltas and still-held button!
    let after = kit.poll_report(0).unwrap();
    assert_eq!((after.dx, after.dy, after.dreel), (0, 0, 0));
    assert_eq!(after.buttons_active_low, 0xFE);
    assert_eq!(kit.channel_state(0).unwrap().poll_count, 2);

    // Extrema clamping + polarity inversion on channel 1.
    kit.set_polarity(1, true, false, true).unwrap();
    kit.add_delta(1, 2_000, -2_000, -900).unwrap();
    let clamped = kit.poll_report(1).unwrap();
    // dx: +2000 inverted -> -2000 clamped to -512 (0x000)
    // dy: -2000 clamped to -512 (0x000)
    // dreel: -900 inverted -> +900 clamped to +511 (0x3FF)
    assert_eq!(clamped.dx, ENCODER_DELTA_MIN);
    assert_eq!(clamped.dy, ENCODER_DELTA_MIN);
    assert_eq!(clamped.dreel, ENCODER_DELTA_MAX);
    assert_eq!(clamped.overflow, 0x07);
    let clamped_wire = clamped.to_ft9_bytes();
    assert_eq!(
        u16::from_le_bytes([clamped_wire[4], clamped_wire[5]]),
        0x0000
    );
    assert_eq!(
        u16::from_le_bytes([clamped_wire[8], clamped_wire[9]]),
        0x03FF
    );

    // Pod snapshot round-trip.
    let saved = kit.save_state();
    let decoded = pod_roundtrip(
        saved,
        RelativeEncoderKit::new(DipSwitches::OPERATOR_DEFAULT).save_state(),
    );
    assert_eq!(decoded, saved);
}

// ---------------------------------------------------------------------------
// M4b: Communications module stubs & deterministic OfflineLinkPeer tests
// ---------------------------------------------------------------------------

#[test]
fn m4b_comm_board_options_absent_vs_present_offline_vs_linked() {
    use crate::comm::{
        COMM_ID_SAMLAN, COMM_ID_SEGA_BOARD, COMM_ID_SERIAL, COMM_IRQ_DOORBELL,
        COMM_IRQ_LINK_CHANGE, COMM_IRQ_RX_READY, COMM_REG_CONTROL, COMM_REG_DOORBELL, COMM_REG_ID,
        COMM_REG_IRQ_MASK, COMM_REG_IRQ_STATUS, COMM_REG_STATUS, COMM_STATUS_LINK_UP,
        COMM_STATUS_READY, COMM_STATUS_RX_AVAIL, CommBoardKind, CommDiagnostic, CommModule,
        CommModuleState, LinkError, OfflineLinkPeer, SAMLAN_EEPROM_BYTES, SEGA_COMM_SHARED_BASE,
    };

    // 1. Absent board (`CommBoardKind::None`): unmapped G2, diagnostic = Absent.
    let mut absent = CommModule::absent();
    assert_eq!(absent.kind(), CommBoardKind::None);
    assert!(!absent.is_installed());
    assert_eq!(absent.diagnostic(None), CommDiagnostic::Absent);
    assert_eq!(absent.read_g2(COMM_REG_ID, None), None);
    assert!(!absent.write_g2(10, COMM_REG_CONTROL, 0));
    assert_eq!(absent.queue_tx(b"hi"), Err(LinkError::BoardAbsent));

    // 2. Sega 837-14508R (`xtrmhnt2`-class): PresentOffline when unplugged, PresentLinked when plugged.
    let mut sega = CommModule::sega_comm_board();
    let mut peer = OfflineLinkPeer::new(500).unwrap();
    assert_eq!(sega.kind(), CommBoardKind::SegaCommBoard);
    assert_eq!(sega.diagnostic(None), CommDiagnostic::PresentOffline);
    assert_eq!(sega.diagnostic(Some(&peer)), CommDiagnostic::PresentOffline);
    assert_eq!(
        sega.read_g2(COMM_REG_ID, Some(&peer)),
        Some(COMM_ID_SEGA_BOARD)
    );
    let offline_status = sega.read_g2(COMM_REG_STATUS, Some(&peer)).unwrap();
    assert_ne!(offline_status & COMM_STATUS_READY, 0);
    assert_eq!(offline_status & COMM_STATUS_LINK_UP, 0);

    // 32 KiB shared mailbox RAM works offline via both helpers and G2 word accesses.
    assert!(sega.write_g2(100, SEGA_COMM_SHARED_BASE + 0x10, 0xCAFE_BABE));
    assert_eq!(
        sega.peek_g2(SEGA_COMM_SHARED_BASE + 0x10, Some(&peer)),
        Some(0xCAFE_BABE)
    );
    let mut shared_check = [0u8; 4];
    assert!(sega.read_shared_ram(0x10, &mut shared_check));
    assert_eq!(u32::from_le_bytes(shared_check), 0xCAFE_BABE);

    // Doorbell + IRQ mask + W1C status acknowledge.
    assert!(sega.write_g2(
        110,
        COMM_REG_IRQ_MASK,
        COMM_IRQ_DOORBELL | COMM_IRQ_RX_READY
    ));
    assert!(!sega.irq_pending());
    assert!(sega.write_g2(120, COMM_REG_DOORBELL, 1));
    assert!(sega.irq_pending());
    assert!(sega.write_g2(130, COMM_REG_IRQ_STATUS, COMM_IRQ_DOORBELL));
    assert!(!sega.irq_pending());

    // Plugging the peer transitions diagnostic to PresentLinked and sets LINK_UP bit.
    peer.plug(200);
    assert_eq!(sega.diagnostic(Some(&peer)), CommDiagnostic::PresentLinked);
    let linked_status = sega.read_g2(COMM_REG_STATUS, Some(&peer)).unwrap();
    assert_ne!(linked_status & COMM_STATUS_LINK_UP, 0);
    sega.sync_with_peer(200, 0, &mut peer).unwrap();
    assert_ne!(
        sega.peek_g2(COMM_REG_IRQ_STATUS, Some(&peer)).unwrap() & COMM_IRQ_LINK_CHANGE,
        0
    );

    // 3. SAMLAN (`AM3AJG-01`): G2 ID + 128-byte L46R EEPROM.
    let init_eeprom = [0xAAu8; SAMLAN_EEPROM_BYTES];
    let mut samlan = CommModule::samlan(Some(&init_eeprom));
    assert_eq!(samlan.read_g2(COMM_REG_ID, None), Some(COMM_ID_SAMLAN));
    assert_eq!(samlan.samlan_eeprom().unwrap()[0], 0xAA);
    assert!(samlan.write_samlan_eeprom_word(0, 0x1234));
    assert_eq!(&samlan.samlan_eeprom().unwrap()[0..2], &[0x34, 0x12]);
    assert!(!samlan.write_samlan_eeprom_word(64, 0));

    // 4. Serial (`DE-9` / `CN3`): G2 ID + Pod state round-trip.
    let serial = CommModule::serial();
    assert_eq!(serial.read_g2(COMM_REG_ID, None), Some(COMM_ID_SERIAL));
    assert_eq!(serial.diagnostic(None), CommDiagnostic::PresentOffline);

    let saved_sega = sega.save_state();
    let decoded_sega = pod_roundtrip(
        saved_sega,
        CommModuleState::reset_state(CommBoardKind::SegaCommBoard),
    );
    assert_eq!(decoded_sega, saved_sega);
    assert_eq!(
        sega.load_state(CommModuleState::reset_state(CommBoardKind::SamLan)),
        Err(StateError::InvalidScalar)
    );
    let _ = COMM_STATUS_RX_AVAIL;
}

#[test]
fn m4b_offline_link_peer_deterministic_latency_unplug_and_reconnect() {
    use crate::comm::{
        COMM_CTRL_RESET, COMM_REG_CONTROL, COMM_REG_STATUS, COMM_STATUS_RX_AVAIL, CommModule,
        LinkCableState, LinkError, OfflineLinkPeer, OfflineLinkPeerState, exchange_pair,
    };

    assert_eq!(
        OfflineLinkPeer::new(0).err(),
        Some(LinkError::InvalidTiming)
    );
    let mut peer = OfflineLinkPeer::new(1_000).unwrap();
    let mut cab_a = CommModule::sega_comm_board();
    let mut cab_b = CommModule::sega_comm_board();

    // Unplugged peer refuses direct sends cleanly.
    assert_eq!(
        peer.send_packet(100, 0, b"PING"),
        Err(LinkError::CableUnplugged)
    );

    // Plug cable at tick 1_000 and queue bidirectional packets.
    peer.plug(1_000);
    assert_eq!(peer.cable_state(), LinkCableState::Plugged);
    cab_a.queue_tx(b"HELLO-B").unwrap();
    cab_b.queue_tx(b"HELLO-A").unwrap();
    let (sa, sb) = exchange_pair(1_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!((sa.tx_sent, sb.tx_sent), (1, 1));
    assert_eq!(peer.next_any_delivery_tick(), Some(2_000));

    // One tick before delivery deadline (1_999): neither cabinet receives yet.
    let (sa, sb) = exchange_pair(1_999, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!((sa.rx_received, sb.rx_received), (0, 0));
    assert_eq!(cab_a.pop_rx(), None);
    assert_eq!(cab_b.pop_rx(), None);

    // Exact delivery deadline (2_000): both receive their peer's packet deterministically.
    let (sa, sb) = exchange_pair(2_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!((sa.rx_received, sb.rx_received), (1, 1));
    assert_ne!(
        cab_a.peek_g2(COMM_REG_STATUS, Some(&peer)).unwrap() & COMM_STATUS_RX_AVAIL,
        0
    );
    assert_eq!(cab_a.pop_rx().as_deref(), Some(b"HELLO-A".as_slice()));
    assert_eq!(cab_b.pop_rx().as_deref(), Some(b"HELLO-B".as_slice()));
    assert_eq!(peer.delivered_frames(), 2);

    // Unplug mid-flight: in-flight frames are dropped and counted cleanly.
    cab_a.queue_tx(b"LOST-FRAME").unwrap();
    exchange_pair(3_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!(peer.in_flight_count(1), 1);
    peer.unplug(3_500);
    assert_eq!(peer.dropped_frames(), 1);
    assert_eq!(peer.in_flight_count(1), 0);
    assert_eq!(peer.last_link_change_tick(), 3_500);
    exchange_pair(4_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!(cab_b.pop_rx(), None);

    // Reconnect across a cut and confirm clean subsequent exchange.
    peer.plug(5_000);
    cab_a.queue_tx(b"RECONNECTED").unwrap();
    exchange_pair(5_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    exchange_pair(6_000, &mut cab_a, &mut cab_b, &mut peer).unwrap();
    assert_eq!(cab_b.pop_rx().as_deref(), Some(b"RECONNECTED".as_slice()));

    // Holding board in reset suppresses transmission and clears queues.
    cab_a.queue_tx(b"FLUSHED").unwrap();
    assert!(cab_a.write_g2(6_100, COMM_REG_CONTROL, COMM_CTRL_RESET));
    assert_eq!(cab_a.tx_queued(), 0);
    assert!(cab_a.write_g2(6_200, COMM_REG_CONTROL, 0));

    // Pod snapshot round-trip for OfflineLinkPeerState.
    let saved_peer = peer.save_state();
    let decoded_peer = pod_roundtrip(
        saved_peer,
        OfflineLinkPeerState {
            cable: LinkCableState::Unplugged,
            latency_ticks: 1,
            next_seq: 0,
            last_link_change_tick: 0,
            dropped_frames: 0,
            delivered_frames: 0,
        },
    );
    assert_eq!(decoded_peer, saved_peer);
    let mut bad_peer = decoded_peer;
    bad_peer.latency_ticks = 0;
    assert_eq!(peer.load_state(bad_peer), Err(StateError::InvalidScalar));
}

#[test]
fn m2_protection_scheme_compatibility_and_unchecked_program_digest() {
    use crate::protection::{
        PassthroughProtection, ProtectionError, ProtectionMaterial, ProtectionProfile,
        ProtectionReadiness, evaluate_readiness, sha256, verify_execution,
    };

    let prog_bytes: Vec<u8> = (0u8..64).collect();
    let prog_digest = sha256(&prog_bytes);
    let mut img = CartridgeImage::for_type1(0xFF).unwrap();
    img.place_type1_program(prog_bytes.into_boxed_slice(), false)
        .unwrap();

    // Construct a valid Type 1 PassthroughProtection via an Unprotected profile.
    let unprot = ProtectionProfile::unprotected(CartridgeBoard::Type1);
    let verified_unprot = verify_execution(
        &img,
        &unprot,
        Some(prog_digest),
        None,
        None::<&PassthroughProtection>,
    )
    .unwrap();
    let passthrough = PassthroughProtection::from_verified(verified_unprot).unwrap();

    // PassthroughProtection is accepted for Unprotected on the same board.
    assert!(
        evaluate_readiness(&img, &unprot, Some(prog_digest), None, Some(&passthrough)).is_ready()
    );

    // PassthroughProtection for the SAME board MUST be rejected for BoardLogicTransform!
    let valid_mat = ProtectionMaterial::new(
        CartridgeBoard::Type1,
        prog_digest,
        vec![0xA5u8; 32].into_boxed_slice(),
    );
    let prot_checked = ProtectionProfile::protected(
        CartridgeBoard::Type1,
        16,
        Some(prog_digest),
        Some(valid_mat.material_digest()),
    );
    assert_eq!(
        evaluate_readiness(
            &img,
            &prot_checked,
            Some(prog_digest),
            Some(&valid_mat),
            Some(&passthrough)
        ),
        ProtectionReadiness::InventoryOnly(ProtectionError::UnverifiedDevice)
    );

    // A BoardLogicTransform device is rejected for an Unprotected profile.
    let xform_dev = SyntheticXorDevice {
        board: CartridgeBoard::Type1,
        fail_at: None,
    };
    assert_eq!(
        verify_execution(&img, &unprot, Some(prog_digest), None, Some(&xform_dev)),
        Err(ProtectionError::UnverifiedDevice)
    );

    // Unchecked program_digest stays None on VerifiedProtection when neither
    // profile.expected_program_digest nor actual_program_digest is supplied.
    let prot_unchecked = ProtectionProfile::protected(
        CartridgeBoard::Type1,
        16,
        None,
        Some(valid_mat.material_digest()),
    );
    let verified_unchecked = verify_execution(
        &img,
        &prot_unchecked,
        None,
        Some(&valid_mat),
        Some(&xform_dev),
    )
    .unwrap();
    assert_eq!(verified_unchecked.program_digest(), None);

    // Checked program_digest is reported when validated.
    let verified_checked = verify_execution(
        &img,
        &prot_checked,
        Some(prog_digest),
        Some(&valid_mat),
        Some(&xform_dev),
    )
    .unwrap();
    assert_eq!(verified_checked.program_digest(), Some(prog_digest));
}

#[test]
fn m4_light_gun_raster_shrink_invalidates_out_of_bounds_latch() {
    use crate::kits::{LightGunInput, LightGunKit, RasterGeometry};

    let mut kit = LightGunKit::new(DipSwitches::new(VideoMode::Vga31kHz, false));
    kit.set_gun_mode(0, true).unwrap();
    kit.set_gun_input(
        0,
        LightGunInput {
            trigger: true,
            reload: false,
            start: false,
            aim_x: 320,
            aim_y: 400,
            offscreen: false,
        },
    )
    .unwrap();
    let latch = kit.sample_optical_pulse(0, 1_000, 0).unwrap();
    assert_eq!((latch.x, latch.y), (320, 400));

    // Move aim to y=100 (onscreen in 15 kHz) while keeping trigger held and prior
    // y=400 latch stored, then shrink raster from 640x480 to 640x240 (15 kHz).
    kit.set_gun_input(
        0,
        LightGunInput {
            trigger: true,
            reload: false,
            start: false,
            aim_x: 320,
            aim_y: 100,
            offscreen: false,
        },
    )
    .unwrap();
    kit.set_video_mode(VideoMode::Rgb15kHz);
    assert_eq!(kit.raster(), RasterGeometry::RGB_15KHZ);
    assert_eq!(kit.latched_pulse(0), None);
    let gun0 = kit.gun_state(0).unwrap();
    assert!(!gun0.latched);
    assert_eq!((gun0.last_latch.x, gun0.last_latch.y), (0, 0));

    // Saved state after raster shrink passes validation cleanly.
    let saved = kit.save_state();
    let mut restored = LightGunKit::new(DipSwitches::OPERATOR_DEFAULT);
    restored.load_state(saved).unwrap();
    assert_eq!(restored.save_state(), saved);

    // Corrupt snapshot carrying an out-of-bounds stored latch (even when !latched)
    // is rejected cleanly without mutating live state.
    let mut bad = saved;
    bad.guns[0].latched = false;
    bad.guns[0].last_latch.y = 400;
    assert_eq!(restored.load_state(bad), Err(StateError::InvalidScalar));
    assert_eq!(restored.save_state(), saved);
}

#[test]
fn m4b_snapshots_preserve_inflight_frames_tx_rx_queues_and_rx_irq() {
    use crate::comm::{
        COMM_IRQ_RX_READY, COMM_REG_IRQ_MASK, COMM_REG_IRQ_STATUS, COMM_REG_STATUS,
        COMM_STATUS_RX_AVAIL, CommModule, LinkCableState, OfflineLinkPeer, SAMLAN_EEPROM_BYTES,
        exchange_pair,
    };

    // (a) Frame sent at tick 1 with latency 10 survives save_snapshot + load_snapshot
    // and arrives at tick 11 (not at tick 10).
    let mut peer = OfflineLinkPeer::plugged(0, 10).unwrap();
    assert_eq!(peer.send_packet(1, 0, b"IN-FLIGHT").unwrap(), 11);
    let peer_snap = peer.save_snapshot();

    // Mutate live peer (unplug drops its live in-flight frame), then restore snapshot.
    peer.unplug(5);
    assert_eq!(peer.in_flight_count(1), 0);
    peer.load_snapshot(peer_snap.clone()).unwrap();
    assert_eq!(peer.in_flight_count(1), 1);
    assert_eq!(peer.recv_ready(10, 1), None);
    let delivered = peer.recv_ready(11, 1).unwrap();
    assert_eq!(delivered.payload, b"IN-FLIGHT");
    assert_eq!(delivered.deliver_at, 11);

    // Corrupt peer snapshot (frames present while Unplugged) rejected cleanly.
    let mut bad_peer_snap = peer_snap;
    bad_peer_snap.state.cable = LinkCableState::Unplugged;
    assert_eq!(
        peer.load_snapshot(bad_peer_snap),
        Err(StateError::InvalidScalar)
    );

    // (b) Queued RX packet + COMM_IRQ_RX_READY + TX queue + Sega shared RAM survive
    // save_snapshot + pop/mutate + load_snapshot cleanly.
    let mut peer2 = OfflineLinkPeer::plugged(0, 10).unwrap();
    let mut cab_a = CommModule::sega_comm_board();
    let mut cab_b = CommModule::sega_comm_board();
    assert!(cab_b.write_g2(0, COMM_REG_IRQ_MASK, COMM_IRQ_RX_READY));
    assert!(cab_b.write_shared_ram(0x20, b"MAILBOX"));
    cab_a.queue_tx(b"FROM-A").unwrap();
    exchange_pair(1, &mut cab_a, &mut cab_b, &mut peer2).unwrap();
    exchange_pair(11, &mut cab_a, &mut cab_b, &mut peer2).unwrap();
    cab_b.queue_tx(b"PENDING-TX").unwrap();
    assert_eq!(cab_b.rx_queued(), 1);
    assert_eq!(cab_b.tx_queued(), 1);
    assert!(cab_b.irq_pending());
    assert_ne!(
        cab_b.peek_g2(COMM_REG_IRQ_STATUS, Some(&peer2)).unwrap() & COMM_IRQ_RX_READY,
        0
    );

    let mod_snap = cab_b.save_snapshot();
    // Pop RX, overwrite shared RAM, and verify load_snapshot restores everything!
    assert_eq!(cab_b.pop_rx().as_deref(), Some(b"FROM-A".as_slice()));
    assert!(!cab_b.irq_pending());
    assert!(cab_b.write_shared_ram(0x20, b"WIPED!!"));

    cab_b.load_snapshot(mod_snap.clone()).unwrap();
    assert_eq!(cab_b.rx_queued(), 1);
    assert_eq!(cab_b.tx_queued(), 1);
    assert!(cab_b.irq_pending());
    assert_ne!(
        cab_b.peek_g2(COMM_REG_STATUS, Some(&peer2)).unwrap() & COMM_STATUS_RX_AVAIL,
        0
    );
    let mut ram_buf = [0u8; 7];
    assert!(cab_b.read_shared_ram(0x20, &mut ram_buf));
    assert_eq!(&ram_buf, b"MAILBOX");
    assert_eq!(cab_b.pop_rx().as_deref(), Some(b"FROM-A".as_slice()));
    assert!(!cab_b.irq_pending());

    // Corrupt module snapshot (COMM_IRQ_RX_READY set with empty rx_queue) rejected cleanly.
    let mut bad_mod_snap = mod_snap;
    bad_mod_snap.rx_queue.clear();
    assert_eq!(
        cab_b.load_snapshot(bad_mod_snap),
        Err(StateError::InvalidScalar)
    );

    // SAMLAN EEPROM survives CommModule::save_snapshot + load_snapshot.
    let mut samlan = CommModule::samlan(Some(&[0x11; SAMLAN_EEPROM_BYTES]));
    assert!(samlan.write_samlan_eeprom_word(2, 0xABCD));
    let samlan_snap = samlan.save_snapshot();
    assert!(samlan.write_samlan_eeprom_word(2, 0x0000));
    samlan.load_snapshot(samlan_snap).unwrap();
    assert_eq!(&samlan.samlan_eeprom().unwrap()[4..6], &[0xCD, 0xAB]);
}
