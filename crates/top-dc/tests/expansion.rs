// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the Dreamcast G2 expansion connection point (`BRD-10`).

use top_dc::board::Board;
use top_dc::expansion::{
    BroadbandAdapter, BroadbandState, DEFAULT_BBA_MAC, EmptyExpansion, ExpansionKind, G2Expansion,
    GAPS_BRIDGE_ID, GAPS_BRIDGE_REV, GAPS_DMA_BASE, GAPS_ENABLE_MAGIC, GAPS_OFF_CONTROL,
    GAPS_OFF_DMA_BASE, GAPS_OFF_DMA_OFFSET, GAPS_OFF_ENABLE, GAPS_OFF_IRQ_MASK, GAPS_OFF_REV,
    GAPS_PCI_CONFIG_BASE, GAPS_REGS_BASE, GAPS_RTL_REGS_BASE, MODEM_BASE, ModemKind, ModemSlot,
    ModemState, RTL8139_CLASS_REV, RTL8139_DEVICE_ID, RTL8139_VENDOR_ID,
};
use top_dc::map::{self, Target};
use top_dc::serial::EmptySerial;
use top_dc::{Memories, decode};
use top_gdrom::{GdRom, Identity};
use top_holly::bus_dma::{Channel, Reachability};
use top_holly::sb::{Interrupts, error, external, normal};
use top_state::{MemBlock, MemClass, MemId, Pod, Put, StateError};

const SYSTEM: u32 = 0x005F_6800;
const EXTERNAL: u32 = SYSTEM + 0x104;
const ERRORS: u32 = SYSTEM + 0x108;
const NORMAL: u32 = SYSTEM + 0x100;
const G2_DMA: u32 = 0x005F_7800;
const MAIN: u32 = 0x0C00_0000;

macro_rules! mem {
    ($rig:ident) => {
        &mut Memories {
            boot: &$rig.boot,
            flash: &mut $rig.flash,
            main: &mut $rig.main,
            texture: &mut $rig.texture,
            sound: &mut $rig.sound,
        }
    };
}

struct VecSink(Vec<u8>);

impl Put for VecSink {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn encode_pod<T: Pod>(value: &T) -> Vec<u8> {
    let mut sink = VecSink(Vec::with_capacity(T::WIRE_LEN));
    value.put(&mut sink);
    assert_eq!(sink.0.len(), T::WIRE_LEN);
    sink.0
}

fn decode_pod<T: Pod + Default>(bytes: &[u8]) -> Result<T, StateError> {
    let mut value = T::default();
    let mut cursor = bytes;
    value.get(&mut cursor)?;
    assert_eq!(cursor.len(), 0);
    Ok(value)
}

fn block(length: u32) -> MemBlock {
    let id = MemId {
        path: [0; 4],
        key: 1,
    };
    MemBlock::new(id, MemClass::Volatile, length as usize)
}

struct Rig {
    board: Board,
    boot: Vec<u8>,
    flash: MemBlock,
    main: MemBlock,
    texture: MemBlock,
    sound: MemBlock,
}

impl Rig {
    fn new() -> Self {
        let mut rig = Self {
            board: Board::power_on(GdRom::new(Identity::BLANK, None)),
            boot: vec![0; 16],
            flash: block(map::FLASH_LEN),
            main: block(map::MAIN_RAM_LEN),
            texture: block(map::TEXTURE_RAM_LEN),
            sound: block(map::SOUND_RAM_LEN),
        };
        rig.write32(G2_DMA + 0xBC, 0x4659_007F);
        rig
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.board.write32(address, value, mem!(self));
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.board.read32(address, mem!(self))
    }

    fn clear_errors(&mut self) -> u32 {
        let errors = self.read32(ERRORS);
        self.write32(ERRORS, u32::MAX);
        errors
    }
}

#[test]
fn empty_expansion_matches_baseline_open_bus_and_timeout() {
    let mut baseline = Rig::new();
    let mut with_empty = Rig::new();
    let mut empty = EmptyExpansion;

    for address in [MODEM_BASE, 0x0100_0000, GAPS_REGS_BASE, 0x1400_0000] {
        let expected = baseline.read32(address);
        let actual = with_empty
            .board
            .read32_with_expansion(address, mem!(with_empty), &mut empty);
        assert_eq!(actual, u32::MAX);
        assert_eq!(actual, expected);
        assert_eq!(baseline.clear_errors(), 1 << error::G2_CPU_ACCESS_TIME_OUT);
        assert_eq!(
            with_empty.clear_errors(),
            1 << error::G2_CPU_ACCESS_TIME_OUT
        );
        assert_eq!(
            with_empty
                .board
                .peek_register_with_expansion(decode(address), &empty),
            u32::MAX
        );
    }

    with_empty
        .board
        .write8_with_expansion(MODEM_BASE, 0x42, mem!(with_empty), &mut empty);
    assert_eq!(
        with_empty.clear_errors(),
        1 << error::G2_CPU_ACCESS_TIME_OUT
    );
    assert_eq!(with_empty.read32(EXTERNAL), 0);
}

#[test]
fn modem_slot_registers_and_external_irq() {
    let mut rig = Rig::new();
    let mut modem = ModemSlot::new(ModemKind::Modem56k);

    rig.board
        .write8_with_expansion(MODEM_BASE, 0xA5, mem!(rig), &mut modem);
    rig.board
        .write8_with_expansion(MODEM_BASE + 0x04, 0x3C, mem!(rig), &mut modem);
    rig.board
        .write8_with_expansion(MODEM_BASE + 0x80, 0x7E, mem!(rig), &mut modem);
    assert_eq!(rig.clear_errors(), 0);

    assert_eq!(
        rig.board
            .read8_with_expansion(MODEM_BASE, mem!(rig), &mut modem),
        0xA5
    );
    assert_eq!(
        rig.board
            .read8_with_expansion(MODEM_BASE + 0x04, mem!(rig), &mut modem),
        0x3C
    );
    assert_eq!(
        rig.board
            .read8_with_expansion(MODEM_BASE + 0x80, mem!(rig), &mut modem),
        0x7E
    );
    assert_eq!(
        rig.board
            .peek_register_with_expansion(Target::Modem(0x04), &modem),
        0x3C
    );

    // Unclaimed expansion window still times out.
    let val = rig
        .board
        .read32_with_expansion(GAPS_REGS_BASE, mem!(rig), &mut modem);
    assert_eq!(val, u32::MAX);
    assert_eq!(rig.clear_errors(), 1 << error::G2_CPU_ACCESS_TIME_OUT);

    // Modem IRQ propagates onto SB_ISTEXT bit 2.
    modem.set_irq(true);
    rig.board.step_with_expansion(16, &mut modem);
    assert_eq!(rig.read32(EXTERNAL), 1 << external::MODEM);
    modem.set_irq(false);
    rig.board.sync_expansion_lines(&modem);
    assert_eq!(rig.read32(EXTERNAL), 0);
}

#[test]
fn broadband_adapter_gaps_bridge_id_and_control() {
    let mut rig = Rig::new();
    let mut bba = BroadbandAdapter::new();

    // Read the 16-byte "GAPSPCI_BRIDGE_2" identification string.
    let mut id = [0u8; 16];
    for (i, slot) in id.iter_mut().enumerate() {
        let addr = GAPS_REGS_BASE + u32::try_from(i).expect("index fits in u32");
        *slot = rig.board.read8_with_expansion(addr, mem!(rig), &mut bba);
    }
    assert_eq!(id, GAPS_BRIDGE_ID);
    assert_eq!(
        rig.board
            .peek_register_with_expansion(Target::Expansion(GAPS_REGS_BASE), &bba),
        u32::from_le_bytes(*b"GAPS")
    );
    assert_eq!(
        rig.board
            .read32_with_expansion(GAPS_REGS_BASE + GAPS_OFF_REV, mem!(rig), &mut bba),
        GAPS_BRIDGE_REV
    );

    // Enable handshake using 0x5A14_A501.
    assert!(!bba.is_initialized());
    rig.board.write32_with_expansion(
        GAPS_REGS_BASE + GAPS_OFF_ENABLE,
        GAPS_ENABLE_MAGIC,
        mem!(rig),
        &mut bba,
    );
    assert!(bba.is_initialized());
    assert_eq!(
        rig.board
            .read32_with_expansion(GAPS_REGS_BASE + GAPS_OFF_ENABLE, mem!(rig), &mut bba),
        GAPS_ENABLE_MAGIC
    );

    // Bridge control registers.
    for (offset, value) in [
        (GAPS_OFF_DMA_BASE, GAPS_DMA_BASE),
        (GAPS_OFF_IRQ_MASK, 0x0000_0001),
        (GAPS_OFF_DMA_OFFSET, 0x0000_0100),
        (GAPS_OFF_CONTROL, 0x0000_0081),
    ] {
        rig.board
            .write32_with_expansion(GAPS_REGS_BASE + offset, value, mem!(rig), &mut bba);
        assert_eq!(
            rig.board
                .read32_with_expansion(GAPS_REGS_BASE + offset, mem!(rig), &mut bba),
            value
        );
    }
}

#[test]
fn broadband_adapter_pci_config_rtl_dma_irq_and_reset() {
    let mut rig = Rig::new();
    let mut bba = BroadbandAdapter::new();

    // PCI configuration header identifies RTL8139C (10EC:8139).
    let expected_id = u32::from(RTL8139_VENDOR_ID) | (u32::from(RTL8139_DEVICE_ID) << 16);
    assert_eq!(
        rig.board
            .read32_with_expansion(GAPS_PCI_CONFIG_BASE, mem!(rig), &mut bba),
        expected_id
    );
    assert_eq!(
        rig.board
            .read32_with_expansion(GAPS_PCI_CONFIG_BASE + 0x08, mem!(rig), &mut bba),
        RTL8139_CLASS_REV
    );
    rig.board
        .write16_with_expansion(GAPS_PCI_CONFIG_BASE + 0x04, 0x0007, mem!(rig), &mut bba);
    assert_eq!(
        rig.board
            .read16_with_expansion(GAPS_PCI_CONFIG_BASE + 0x04, mem!(rig), &mut bba),
        0x0007
    );
    rig.board
        .write8_with_expansion(GAPS_PCI_CONFIG_BASE + 0x3C, 9, mem!(rig), &mut bba);
    assert_eq!(
        rig.board
            .read8_with_expansion(GAPS_PCI_CONFIG_BASE + 0x3C, mem!(rig), &mut bba),
        9
    );

    // RTL8139C IDR0..IDR5 carry the default station MAC.
    for (i, expected) in DEFAULT_BBA_MAC.into_iter().enumerate() {
        let addr = GAPS_RTL_REGS_BASE + u32::try_from(i).expect("index fits in u32");
        assert_eq!(
            rig.board.read8_with_expansion(addr, mem!(rig), &mut bba),
            expected
        );
    }

    // G2 External1 DMA transfers a 32-byte unit through the GAPS DMA buffer.
    let mut payload = [0u8; 32];
    for (i, slot) in payload.iter_mut().enumerate() {
        *slot = u8::try_from(i + 0x10).expect("value fits in u8");
    }
    bba.dma_buffer_mut()[..32].copy_from_slice(&payload);
    rig.write32(G2_DMA + 0x20, GAPS_DMA_BASE);
    rig.write32(G2_DMA + 0x24, MAIN);
    rig.write32(G2_DMA + 0x28, 32);
    rig.write32(G2_DMA + 0x2C, 1);
    rig.write32(G2_DMA + 0x34, 1);
    rig.write32(G2_DMA + 0x38, 1);
    assert!(
        rig.board
            .bus_unit_with_expansion(Channel::External1, mem!(rig), &mut bba)
    );
    assert_eq!(rig.clear_errors(), 0);
    assert_eq!(
        rig.read32(MAIN),
        u32::from_le_bytes(payload[..4].try_into().expect("4 bytes"))
    );
    assert_eq!(
        rig.read32(NORMAL) & (1 << normal::EXT1_DMA_DONE),
        1 << normal::EXT1_DMA_DONE
    );

    // Enable the bridge and assert expansion IRQ (SB_ISTEXT bit 3), then reset.
    rig.board.write32_with_expansion(
        GAPS_REGS_BASE + GAPS_OFF_ENABLE,
        GAPS_ENABLE_MAGIC,
        mem!(rig),
        &mut bba,
    );
    assert!(bba.is_initialized());
    bba.set_irq(true);
    rig.board.step_with_expansion(16, &mut bba);
    assert_eq!(rig.read32(EXTERNAL), 1 << external::EXPANSION);

    let mut serial = EmptySerial;
    rig.board
        .reset_with_attachments(GdRom::new(Identity::BLANK, None), &mut serial, &mut bba);
    assert!(!bba.is_initialized());
    assert_eq!(rig.read32(EXTERNAL), 0);
}

#[test]
fn pod_big_endian_round_trip_and_invalid_state_rejection() {
    // ExpansionKind enum rejects out-of-range discriminants.
    assert_eq!(
        decode_pod::<ExpansionKind>(&[ExpansionKind::BroadbandAdapter as u8]),
        Ok(ExpansionKind::BroadbandAdapter)
    );
    assert_eq!(
        decode_pod::<ExpansionKind>(&[0x7F]),
        Err(StateError::InvalidScalar)
    );

    // ModemState round-trip and invalid enum/bool rejection.
    let mut modem_state = ModemState::new(ModemKind::Modem33k6);
    modem_state.control = 0x55;
    modem_state.irq_pending = true;
    modem_state.registers[3] = 0xCD;
    let modem_bytes = encode_pod(&modem_state);
    assert_eq!(decode_pod::<ModemState>(&modem_bytes), Ok(modem_state));

    let mut bad_modem = modem_bytes.clone();
    bad_modem[0] = 9;
    assert_eq!(
        decode_pod::<ModemState>(&bad_modem),
        Err(StateError::InvalidScalar)
    );
    let mut bad_bool = modem_bytes;
    bad_bool[2] = 2;
    assert_eq!(
        decode_pod::<ModemState>(&bad_bool),
        Err(StateError::InvalidScalar)
    );

    // BroadbandState encodes multi-byte integers in big-endian wire order.
    let mut bba_state = BroadbandState::with_mac([0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);
    bba_state.initialized = true;
    bba_state.bridge_enable = GAPS_ENABLE_MAGIC;
    bba_state.dma_base = GAPS_DMA_BASE;
    bba_state.pci_command = 0x0107;
    let encoded = encode_pod(&bba_state);
    // Offset 0: initialized (1), 1: irq_pending (1), 2..6: bridge_enable (BE u32).
    assert_eq!(&encoded[2..6], &GAPS_ENABLE_MAGIC.to_be_bytes());
    assert_eq!(&encoded[6..10], &GAPS_DMA_BASE.to_be_bytes());
    assert_eq!(decode_pod::<BroadbandState>(&encoded), Ok(bba_state));

    // Invalid state invariants are rejected by load_state.
    let mut adapter = BroadbandAdapter::new();
    let mut multicast = bba_state;
    multicast.mac[0] |= 1;
    assert!(!multicast.is_valid());
    assert!(!adapter.load_state(&multicast));

    let mut misaligned = bba_state;
    misaligned.dma_base = GAPS_DMA_BASE + 2;
    assert!(!misaligned.is_valid());
    assert!(!adapter.load_state(&misaligned));

    let mut inconsistent_init = bba_state;
    inconsistent_init.initialized = false;
    assert!(!inconsistent_init.is_valid());
    assert!(!adapter.load_state(&inconsistent_init));
}

#[test]
fn broadband_adapter_dma_folds_image_address_both_directions() {
    const GAPS_DMA_IMAGE: u32 = 0x0384_0000;
    let mut rig = Rig::new();
    let mut bba = BroadbandAdapter::new();

    // Seed canonical DMA buffer and read it through the area-0 mirror address.
    let mut rx_pattern = [0u8; 32];
    for (i, slot) in rx_pattern.iter_mut().enumerate() {
        *slot = u8::try_from(i + 0x40).expect("value fits in u8");
    }
    bba.dma_buffer_mut()[..32].copy_from_slice(&rx_pattern);
    rig.write32(G2_DMA + 0x20, GAPS_DMA_IMAGE);
    rig.write32(G2_DMA + 0x24, MAIN);
    rig.write32(G2_DMA + 0x28, 32);
    rig.write32(G2_DMA + 0x2C, 1);
    rig.write32(G2_DMA + 0x34, 1);
    rig.write32(G2_DMA + 0x38, 1);
    assert!(
        rig.board
            .bus_unit_with_expansion(Channel::External1, mem!(rig), &mut bba)
    );
    assert_eq!(rig.clear_errors(), 0);
    assert_eq!(
        rig.read32(MAIN),
        u32::from_le_bytes(rx_pattern[..4].try_into().expect("4 bytes"))
    );

    // Write from main RAM to the area-0 mirror address and confirm canonical storage updated.
    rig.write32(MAIN + 0x40, 0xCAFE_BABE);
    rig.write32(G2_DMA + 0x34, 0);
    rig.write32(G2_DMA + 0x20, GAPS_DMA_IMAGE + 0x20);
    rig.write32(G2_DMA + 0x24, MAIN + 0x40);
    rig.write32(G2_DMA + 0x28, 32);
    rig.write32(G2_DMA + 0x2C, 0);
    rig.write32(G2_DMA + 0x34, 1);
    rig.write32(G2_DMA + 0x38, 1);
    assert!(
        rig.board
            .bus_unit_with_expansion(Channel::External1, mem!(rig), &mut bba)
    );
    assert_eq!(rig.clear_errors(), 0);
    assert_eq!(&bba.dma_buffer()[0x20..0x24], &0xCAFE_BABEu32.to_le_bytes());
}

#[test]
fn declined_dma_write_skips_source_read_side_effects() {
    const POLICY: Reachability = Reachability {
        g2_memories: &[(0x0040_0000, 0x0040_0FFF)],
        ..Reachability::DREAMCAST
    };
    let setup = |rig: &mut Rig, device: u32| {
        let mut raised = Interrupts::default();
        for (offset, value) in [
            (0x20, device),
            (0x24, 0x0040_0000),
            (0x28, 32),
            (0x2C, 0),
            (0x34, 1),
            (0x38, 1),
        ] {
            rig.board
                .bus_dma
                .write_with_reachability(0x400 | offset, value, &POLICY, &mut raised);
        }
        let _ = rig.board.irq.raise_from(&raised);
    };

    let mut baseline = Rig::new();
    let mut with_empty = Rig::new();
    let mut empty = EmptyExpansion;
    setup(&mut baseline, GAPS_DMA_BASE);
    setup(&mut with_empty, GAPS_DMA_BASE);

    assert!(baseline.board.bus_unit(Channel::External1, mem!(baseline)));
    assert!(with_empty.board.bus_unit_with_expansion(
        Channel::External1,
        mem!(with_empty),
        &mut empty
    ));
    let timeout = 1 << (error::G2_DMA_TIME_OUT_FIRST + 1);
    assert_eq!(baseline.clear_errors(), timeout);
    assert_eq!(with_empty.clear_errors(), timeout);
    assert!(!empty.accepts_dma_write(GAPS_DMA_BASE, 32));
    assert!(!ModemSlot::new(ModemKind::Modem56k).accepts_dma_write(GAPS_DMA_BASE, 32));

    // When the device accepts the write, the source burst is read and triggers the error.
    let mut with_bba = Rig::new();
    let mut bba = BroadbandAdapter::new();
    assert!(bba.accepts_dma_write(GAPS_DMA_BASE, 32));
    assert!(!bba.accepts_dma_write(GAPS_DMA_BASE + 0x7FF0, 32));
    setup(&mut with_bba, GAPS_DMA_BASE);
    assert!(
        with_bba
            .board
            .bus_unit_with_expansion(Channel::External1, mem!(with_bba), &mut bba)
    );
    assert_eq!(
        with_bba.clear_errors(),
        1 << error::SH4_INHIBITED_AREA_ACCESS
    );
}

#[test]
fn broadband_dma_registers_mask_alignment_bits_for_all_widths() {
    let mut rig = Rig::new();
    let mut bba = BroadbandAdapter::new();

    for offset in [GAPS_OFF_DMA_BASE, GAPS_OFF_DMA_OFFSET] {
        let addr = GAPS_REGS_BASE + offset;
        rig.board
            .write32_with_expansion(addr, 0x0184_0002, mem!(rig), &mut bba);
        assert_eq!(
            rig.board.read32_with_expansion(addr, mem!(rig), &mut bba),
            GAPS_DMA_BASE
        );
        rig.board
            .write16_with_expansion(addr, 0x0003, mem!(rig), &mut bba);
        assert_eq!(
            rig.board.read32_with_expansion(addr, mem!(rig), &mut bba),
            0x0184_0000
        );
        rig.board
            .write8_with_expansion(addr, 0x0F, mem!(rig), &mut bba);
        assert_eq!(
            rig.board.read32_with_expansion(addr, mem!(rig), &mut bba),
            0x0184_000C
        );
    }

    let snapshot = *bba.state();
    assert!(snapshot.is_valid());
    let mut reloaded = BroadbandAdapter::new();
    assert!(reloaded.load_state(&snapshot));
}
