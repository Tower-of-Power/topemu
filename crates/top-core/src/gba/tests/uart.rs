// SPDX-License-Identifier: MPL-2.0
//! Board-level integration tests for GBA SIO UART mode (#644).

use top_gba::ports::Mmio;
use top_gba::sio::UartFrame;
use top_time::gba::MasterCycle;

use super::*;

const SIOCNT: u32 = 0x0400_0128;
const IF: u32 = 0x0400_0202;
const SIO_IRQ: u16 = 0x0080;

const UART_MODE: u16 = 0x3000;
const UART_DATA_8BIT: u16 = 0x0080;
const UART_FIFO_EN: u16 = 0x0100;
const UART_TX_EN: u16 = 0x0400;
const UART_RX_EN: u16 = 0x0800;
const UART_IRQ_EN: u16 = 0x4000;
const UART_TX_FULL: u16 = 0x0010;
const UART_ERROR: u16 = 0x0040;

fn board() -> System<Gba> {
    // Tight Thumb self-branch (`b .`) at ROM start so the CPU stays parked
    // while the test drives UART I/O directly.
    rom_cpu(&[0xe7fe], true, false)
}

fn sio_write(system: &mut System<Gba>, offset: u16, value: u32) {
    setup(system, |m| {
        let tick = m.board.tick;
        let _ = m.devices.sio.mmio(
            MasterCycle(tick),
            Mmio::Write {
                offset,
                size: Size::Word,
                value,
            },
        );
    });
}

fn sio_read(system: &mut System<Gba>, offset: u16) -> u32 {
    setup(system, |m| {
        let tick = m.board.tick;
        m.devices
            .sio
            .mmio(
                MasterCycle(tick),
                Mmio::Read {
                    offset,
                    size: Size::Word,
                },
            )
            .value
    })
}

fn peek16(system: &System<Gba>, addr: u32) -> u16 {
    let value = system
        .debug_peek(system.gba_cut(), addr, Size::Word)
        .unwrap();
    u16::from_le_bytes([value.to_le_bytes()[0], value.to_le_bytes()[1]])
}

fn ack_sio_irq(system: &mut System<Gba>) {
    setup(system, |m| {
        m.seed_firmware_io(0x202, Size::Word, u32::from(SIO_IRQ));
    });
}

#[test]
fn uart_fifo_posts_if7_and_survives_savestate_round_trip() {
    let mut system = board();
    let cnt = UART_MODE | UART_DATA_8BIT | UART_FIFO_EN | UART_TX_EN | UART_RX_EN | UART_IRQ_EN | 3;
    sio_write(&mut system, 0x128, u32::from(cnt));

    // Queue first byte while idle: moves straight to shifter, empties TX FIFO,
    // posts IF.7 on the first step edge, and publishes IF on the next clock.
    sio_write(&mut system, 0x12a, 0x41);
    let next = cut(system.machine().board.tick + 2);
    system.run_to(next, &mut ()).unwrap();
    assert_eq!(peek16(&system, IF) & SIO_IRQ, SIO_IRQ);
    ack_sio_irq(&mut system);

    // Fill all 4 TX FIFO slots while 0x41 is shifting (wraps ring index).
    for b in [0x42u32, 0x43, 0x44, 0x45] {
        sio_write(&mut system, 0x12a, b);
    }
    assert_eq!(peek16(&system, SIOCNT) & UART_TX_FULL, UART_TX_FULL);

    // Round-trip Slot, Positional, and File savestates mid-transfer.
    let mut slot = system.gba_slot();
    system.save_gba_slot(&mut slot).unwrap();
    let mut scratch = system.gba_state_scratch();
    let mut positional = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut positional, &mut scratch)
        .unwrap();
    let (file_bound, chunks) = system.gba_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; file_bound];
    let file_len = system.save_gba_file(&mut file, &mut scratch).unwrap();

    // Verify all three forms restore cleanly without losing UART FIFO state.
    system.load_gba_slot(&mut slot).unwrap();
    system
        .load_gba_positional(&positional, &mut scratch)
        .unwrap();
    system
        .load_gba_file(&file[..file_len], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(peek16(&system, SIOCNT) & UART_TX_FULL, UART_TX_FULL);

    // Advance across all 5 frame deadlines and verify order + exact empty IRQ.
    let mut sent = Vec::new();
    let mut empty_irqs = Vec::new();
    for index in 0..5 {
        let due = system.machine().devices.sio.next_clock();
        assert!(due < u64::MAX);
        // Run two cycles past the deadline so post_sio requests IF.7 and
        // Irq::step publishes it on the following clock.
        system.run_to(cut(due + 2), &mut ()).unwrap();
        let frame = setup(&mut system, |m| m.devices.sio.uart_take_tx()).unwrap();
        sent.push(frame.data);
        if peek16(&system, IF) & SIO_IRQ != 0 {
            empty_irqs.push(index);
            ack_sio_irq(&mut system);
        }
    }
    assert_eq!(sent, [0x41, 0x42, 0x43, 0x44, 0x45]);
    // Only the drain of 0x44 (moving 0x45 to the shifter) empties the FIFO.
    assert_eq!(empty_irqs, [3]);
}

#[test]
fn uart_single_stage_and_error_flag_bus_vs_peek() {
    let mut system = board();
    let cnt = UART_MODE | UART_DATA_8BIT | UART_TX_EN | UART_RX_EN | UART_IRQ_EN | 3;
    sio_write(&mut system, 0x128, u32::from(cnt));

    sio_write(&mut system, 0x12a, 0x5a);
    let due = system.machine().devices.sio.next_clock();
    system.run_to(cut(due + 2), &mut ()).unwrap();
    assert_eq!(peek16(&system, IF) & SIO_IRQ, SIO_IRQ);
    ack_sio_irq(&mut system);
    let tx = setup(&mut system, |m| m.devices.sio.uart_take_tx()).unwrap();
    assert_eq!(tx.data, 0x5a);

    // Deliver a framing error (stop_bit = true) directly on the board's SIO.
    let sig = setup(&mut system, |m| {
        m.devices.sio.uart_deliver_rx(UartFrame {
            data: 0x33,
            bits: 8,
            parity: None,
            stop_bit: true,
        })
    });
    assert!(sig.serial_irq);
    assert_eq!(peek16(&system, SIOCNT) & UART_ERROR, UART_ERROR);
    // Pure debug peek must not clear the error flag.
    assert_eq!(peek16(&system, SIOCNT) & UART_ERROR, UART_ERROR);
    // Bus read returns the error flag and clears it afterwards.
    let sampled = sio_read(&mut system, 0x128);
    assert_ne!(sampled & u32::from(UART_ERROR), 0);
    assert_eq!(peek16(&system, SIOCNT) & UART_ERROR, 0);
}
