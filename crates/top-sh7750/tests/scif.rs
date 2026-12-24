// SPDX-License-Identifier: MPL-2.0
//! Serial port with FIFOs. The expected values come from chapter 16 of the
//! SH7750 hardware manual (crate reference 2) and its table 15.5, whose bit
//! rate formula is the same.
use top_sh7750::dmac::Dmac;
use top_sh7750::intc::Intc;
use top_sh7750::peripherals::intc::IPRC;
use top_sh7750::peripherals::scif::{
    SCBRR2, SCFCR2, SCFDR2, SCFRDR2, SCFSR2, SCFTDR2, SCLSR2, SCSCR2, SCSMR2, SCSPTR2,
};
use top_sh7750::scif::{LineErrors, Scif};

const TIE: u16 = 0x80;
const RIE: u16 = 0x40;
const TE: u16 = 0x20;
const RE: u16 = 0x10;
const REIE: u16 = 0x08;

const ER: u16 = 0x80;
const TEND: u16 = 0x40;
const TDFE: u16 = 0x20;
const BRK: u16 = 0x10;
const RDF: u16 = 0x02;
const DR: u16 = 0x01;

const GOOD: LineErrors = LineErrors {
    framing: false,
    parity: false,
};
const FRAMING: LineErrors = LineErrors {
    framing: true,
    parity: false,
};
const PARITY: LineErrors = LineErrors {
    framing: false,
    parity: true,
};

/// Peripheral clocks in a bit at the highest rate.
const BIT: u32 = 32;

/// A port at the highest rate, 8 data bits, no parity, one stop bit.
fn open(control: u16, fifo: u16) -> Scif {
    let mut s = Scif::new();
    assert!(s.write(SCBRR2, 0));
    assert!(s.write(SCFCR2, fifo));
    assert!(s.write(SCSCR2, control));
    s
}

fn advance(s: &mut Scif, clocks: u32) -> Vec<u8> {
    let mut sent = Vec::new();
    s.advance(clocks, |byte| sent.push(byte));
    sent
}

/// Reads the flags, then writes zero to `flags`.
fn clear(s: &mut Scif, flags: u16) {
    s.read(SCFSR2);
    s.write(SCFSR2, !flags);
}

fn status(s: &Scif) -> u16 {
    s.peek(SCFSR2).unwrap()
}

#[test]
fn registers() {
    let mut s = Scif::new();
    for (register, initial, kept) in [
        (SCSMR2, 0, 0x7B),
        (SCBRR2, 0xFF, 0xFF),
        (SCSCR2, 0, 0xFA),
        (SCFCR2, 0, 0xFF),
        (SCFDR2, 0, 0),
        (SCFSR2, 0x60, 0x60),
        (SCLSR2, 0, 0),
    ] {
        assert_eq!(s.read(register), Some(initial), "{register:X}");
        assert!(s.write(register, 0xFFFF));
        assert_eq!(s.read(register), Some(kept), "{register:X}");
    }
    assert_eq!(s.read(0xFFE8_0028), None);
    assert!(!s.write(0xFFE8_0028, 0));
    s.reset();
    assert_eq!(s, Scif::new());
}

#[test]
fn frame_times() {
    // Table 15.5: 3.6864 MHz gives 115200 bits/s with n = 0 and N = 0.
    let mut s = open(0, 0);
    assert_eq!(s.frame_clocks(), Some(10 * 3_686_400 / 115_200));
    // N = Pck / (64 * 2^(2n-1) * B) - 1 with n = 2, N = 3: 2048 clocks a bit.
    s.write(SCBRR2, 3);
    for (mode, bits) in [
        (0x02, 10),
        (0x0A, 11),
        (0x22, 11),
        (0x2A, 12),
        (0x42, 9),
        (0x4A, 10),
        (0x62, 10),
        (0x6A, 11),
    ] {
        s.write(SCSMR2, mode);
        assert_eq!(s.frame_clocks(), Some(bits * 2048), "mode {mode:X}");
    }
}

#[test]
fn transmit() {
    // Trigger 7: nine writes leave eight bytes behind the one on the line.
    let mut s = open(TE, 0);
    for byte in 0..9 {
        s.write(SCFTDR2, byte);
    }
    assert_eq!(s.read(SCFDR2), Some(0x0800));
    clear(&mut s, TDFE | TEND);
    assert_eq!(status(&s), 0);
    // The next byte is taken when the stop bit begins, after nine bits.
    assert_eq!(s.clocks_to_event(), Some(9 * BIT));
    assert!(advance(&mut s, 9 * BIT - 1).is_empty());
    assert_eq!(status(&s), 0);
    assert_eq!(advance(&mut s, 1), [0]);
    assert_eq!(status(&s), TDFE);
    assert_eq!(s.read(SCFDR2), Some(0x0700));
    // The rest, in steps that do not match the bits.
    let mut sent = Vec::new();
    for _ in 0..7 {
        sent.extend(advance(&mut s, 10 * BIT + 3));
    }
    assert_eq!(sent, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(status(&s), TDFE);
    assert_eq!(advance(&mut s, 10 * BIT), [8]);
    assert_eq!(status(&s), TDFE | TEND);
    advance(&mut s, BIT);
    assert_eq!(s.clocks_to_event(), None);
}

#[test]
fn transmit_flags_keep_their_condition() {
    let mut s = open(TE, 0);
    // Nothing to send: the flags cannot be cleared.
    clear(&mut s, TDFE | TEND);
    assert_eq!(status(&s), TDFE | TEND);
    // One byte: TEND clears, TDFE does not.
    s.write(SCFTDR2, 1);
    clear(&mut s, TDFE | TEND);
    assert_eq!(status(&s), TDFE);
    // A flag has to be read as one first.
    advance(&mut s, 10 * BIT);
    assert_eq!(status(&s), TDFE | TEND);
    s.write(SCFTDR2, 1);
    s.write(SCFSR2, 0);
    assert_eq!(status(&s), TDFE | TEND);
}

#[test]
fn transmit_triggers_and_full_fifo() {
    for (setting, trigger) in [(0x00, 7), (0x10, 3), (0x20, 1), (0x30, 0)] {
        let mut s = open(0, setting);
        for byte in 0..=trigger {
            clear(&mut s, TDFE);
            assert_eq!(status(&s) & TDFE, TDFE, "{byte} of {trigger}");
            s.write(SCFTDR2, byte);
        }
        clear(&mut s, TDFE);
        assert_eq!(status(&s) & TDFE, 0, "above {trigger}");
    }
    // The seventeenth byte is ignored; the reset bit empties the FIFO.
    let mut s = open(0, 0);
    for byte in 0..17 {
        s.write(SCFTDR2, byte);
    }
    assert_eq!(s.read(SCFDR2), Some(0x1000));
    s.write(SCSCR2, TE);
    assert_eq!(advance(&mut s, 170 * BIT), (0..16).collect::<Vec<u8>>());
    s.write(SCSCR2, 0);
    s.write(SCFTDR2, 1);
    s.write(SCFCR2, 4);
    assert_eq!(s.read(SCFDR2), Some(0));
}

#[test]
fn disabling_the_transmitter() {
    let mut s = open(TE, 0);
    s.write(SCFTDR2, 1);
    s.write(SCFTDR2, 2);
    advance(&mut s, BIT);
    s.write(SCSCR2, 0);
    assert!(advance(&mut s, 100 * BIT).is_empty());
    assert_eq!(s.read(SCFDR2), Some(0x0100));
    assert_eq!(status(&s) & TEND, TEND);
    // A break: port output, low level.
    assert!(s.txd());
    s.write(SCSPTR2, 2);
    assert!(!s.txd());
    s.write(SCSPTR2, 3);
    assert!(s.txd());
}

#[test]
fn receive_triggers() {
    for (setting, trigger) in [(0x00, 1), (0x40, 4), (0x80, 8), (0xC0, 14)] {
        let mut s = open(RE, setting);
        for byte in 1..trigger {
            assert!(s.receive(byte, GOOD));
            assert_eq!(status(&s) & RDF, 0);
        }
        assert!(s.receive(trigger, GOOD));
        assert_eq!(status(&s) & RDF, RDF, "{trigger}");
        clear(&mut s, RDF);
        assert_eq!(status(&s) & RDF, RDF, "still full");
        assert_eq!(s.read(SCFRDR2), Some(1));
        assert_eq!(status(&s) & RDF, RDF, "until it is cleared");
        clear(&mut s, RDF);
        assert_eq!(status(&s) & RDF, 0);
        assert_eq!(s.read(SCFDR2), Some(u16::from(trigger) - 1));
    }
}

#[test]
fn receive_data_ready() {
    // 15 bit times after the last byte, below the trigger.
    let mut s = open(RE, 0x40);
    s.receive(0x55, GOOD);
    advance(&mut s, 14 * BIT);
    s.receive(0xAA, GOOD);
    assert_eq!(s.clocks_to_event(), Some(15 * BIT));
    advance(&mut s, 15 * BIT - 1);
    assert_eq!(status(&s) & DR, 0);
    advance(&mut s, 1);
    assert_eq!(status(&s) & DR, DR);
    assert_eq!(s.read(SCFRDR2), Some(0x55));
    clear(&mut s, DR);
    assert_eq!(status(&s) & DR, DR);
    assert_eq!(s.read(SCFRDR2), Some(0xAA));
    clear(&mut s, DR);
    assert_eq!(status(&s) & DR, 0);
}

#[test]
fn receive_errors() {
    let mut s = open(RE, 0xC0);
    s.receive(1, GOOD);
    s.receive(2, FRAMING);
    s.receive(3, PARITY);
    s.receive(4, PARITY);
    let both = TEND | TDFE;
    // Two parity errors, one framing error, none in the next byte.
    assert_eq!(status(&s), 0x2100 | ER | both);
    s.read(SCFRDR2);
    assert_eq!(status(&s), 0x2108 | ER | both);
    s.read(SCFRDR2);
    assert_eq!(status(&s), 0x2004 | ER | both);
    clear(&mut s, ER);
    assert_eq!(status(&s), 0x2004 | both);
    // Sixteen errors count as zero.
    let mut s = open(RE, 0);
    for _ in 0..16 {
        s.receive(0, PARITY);
    }
    assert_eq!(status(&s) >> 12, 0);
}

#[test]
fn overrun() {
    let mut s = open(RE, 0);
    for byte in 0..16 {
        assert!(s.receive(byte, GOOD));
    }
    assert_eq!(s.read(SCFDR2), Some(0x10));
    assert_eq!(s.read(SCLSR2), Some(0));
    assert!(!s.receive(16, GOOD));
    // Nothing more is stored until the flag is cleared, also with room.
    assert_eq!(s.peek(SCLSR2), Some(1));
    assert_eq!(s.read(SCFRDR2), Some(0));
    assert!(!s.receive(17, GOOD));
    s.write(SCLSR2, 0);
    assert_eq!(s.read(SCLSR2), Some(1));
    s.write(SCLSR2, 0);
    assert_eq!(s.read(SCLSR2), Some(0));
    assert!(s.receive(18, GOOD));
}

#[test]
fn receive_break_and_disabled_receiver() {
    let mut s = open(RE, 0xC0);
    s.receive_break();
    assert_eq!(status(&s) & 0x0F9F, 0x0100 | ER | BRK | 0x08);
    assert_eq!(s.read(SCFDR2), Some(1));
    assert!(!s.receive(1, GOOD));
    clear(&mut s, BRK);
    assert!(s.receive(1, GOOD));

    let mut s = open(0, 0);
    assert!(!s.receive(1, GOOD));
    s.receive_break();
    assert_eq!(status(&s), TEND | TDFE);
    s.write(SCSCR2, RE);
    s.write(SCFCR2, 2);
    assert!(!s.receive(1, GOOD), "the FIFO is held in reset");
}

#[test]
fn seven_bits_and_loopback() {
    let mut s = open(TE | RE, 1);
    s.write(SCSMR2, 0x40);
    s.write(SCFTDR2, 0xFF);
    assert!(!s.receive(1, GOOD), "the pin is disconnected");
    assert!(advance(&mut s, 9 * BIT).is_empty());
    assert_eq!(s.read(SCFRDR2), Some(0x7F));
}

#[test]
fn modem_lines() {
    let mut s = open(TE, 8);
    assert!(s.rts(), "the receiver is off");
    s.write(SCSCR2, TE | RE);
    assert!(!s.rts());
    for byte in 0..15 {
        assert!(!s.rts());
        s.receive(byte, GOOD);
    }
    assert!(s.rts());
    s.read(SCFRDR2);
    assert!(!s.rts());
    // CTS2 high ends the transmission after the current frame.
    s.write(SCFTDR2, 1);
    s.write(SCFTDR2, 2);
    s.set_cts(true);
    assert_eq!(advance(&mut s, 50 * BIT), [1]);
    assert_eq!(s.read(SCFDR2), Some(0x010E));
    s.set_cts(false);
    assert_eq!(advance(&mut s, 50 * BIT), [2]);
    // Without modem control RTS2 is low and CTS2 has no effect.
    s.write(SCFCR2, 0);
    s.set_cts(true);
    assert!(!s.rts());
    s.write(SCFTDR2, 3);
    assert_eq!(advance(&mut s, 10 * BIT), [3]);
}

#[test]
fn port_register_shows_the_pins() {
    let mut s = Scif::new();
    assert_eq!(s.read(SCSPTR2), Some(0x01));
    s.set_cts(true);
    s.set_rxd(false);
    assert_eq!(s.read(SCSPTR2), Some(0x10));
    s.write(SCSPTR2, 0xFFFF);
    assert_eq!(s.read(SCSPTR2), Some(0xF2));
    assert!(s.rts());
    s.write(SCSPTR2, 0xA0);
    assert_eq!(s.read(SCSPTR2), Some(0xA0));
}

#[test]
fn interrupts() {
    let mut intc = Intc::new();
    intc.write(IPRC, 0x0050);
    let mut code = |s: &Scif| {
        s.drive(&mut intc);
        intc.request().map(|r| r.code)
    };
    let mut s = open(TE | RE, 0);
    assert_eq!(code(&s), None);
    s.write(SCSCR2, TE | RE | TIE);
    assert_eq!(code(&s), Some(0x760));
    s.receive(1, GOOD);
    assert_eq!(code(&s), Some(0x760));
    s.write(SCSCR2, TE | RE | TIE | RIE);
    assert_eq!(code(&s), Some(0x720));
    s.receive(1, PARITY);
    assert_eq!(code(&s), Some(0x700));
    // REIE alone lets the errors through and not the data.
    s.write(SCSCR2, RE | REIE);
    assert_eq!(code(&s), Some(0x700));
    clear(&mut s, ER);
    assert_eq!(code(&s), None);
    for _ in 0..15 {
        s.receive(1, GOOD);
    }
    assert_eq!(code(&s), Some(0x740));
    s.read(SCLSR2);
    s.write(SCLSR2, 0);
    assert_eq!(code(&s), None);
}

#[test]
fn dma_requests() {
    // One channel sends three bytes from memory: RS 10, source up, bytes,
    // cycle steal.
    let mut d = Dmac::new();
    let mut s = open(TE | RE, 0x30);
    for (register, value) in [
        (0xFFA0_0010, 0x0C00_0000),
        (0xFFA0_0014, 0x1FE8_000C),
        (0xFFA0_0018, 3),
        (0xFFA0_001C, 0x1A11),
        (0xFFA0_0040, 1),
    ] {
        assert!(d.write(register, value));
    }
    let mut serve = |s: &mut Scif, byte: u8| {
        s.drive_dma(&mut d);
        let Some(unit) = d.start() else {
            return false;
        };
        assert_eq!(unit.destination, Some(0x1FE8_000C));
        s.dma_write(byte);
        d.finish(unit);
        true
    };
    // The first byte goes to the line at once and leaves the FIFO at its
    // trigger of zero; the second one stays in it.
    assert!(serve(&mut s, 0x40));
    assert_eq!(status(&s) & (TDFE | TEND), TDFE);
    assert!(serve(&mut s, 0x41));
    assert_eq!(status(&s) & (TDFE | TEND), 0);
    assert!(!serve(&mut s, 0));
    assert_eq!(advance(&mut s, 9 * BIT), [0x40]);
    assert!(serve(&mut s, 0x42));
    assert_eq!(advance(&mut s, 20 * BIT), [0x41, 0x42]);
    assert!(!serve(&mut s, 0), "the transfer is over");
    // The reads of the DMAC clear RDF by themselves.
    s.receive(9, GOOD);
    assert_eq!(status(&s) & RDF, RDF);
    assert_eq!(s.dma_read(), 9);
    assert_eq!(status(&s) & RDF, 0);
}

#[test]
fn external_clock() {
    let mut s = open(TE | 2, 0);
    s.write(SCFTDR2, 7);
    assert_eq!(s.frame_clocks(), None);
    assert_eq!(s.clocks_to_event(), None);
    assert!(advance(&mut s, 10_000).is_empty());
    let mut sent = Vec::new();
    s.external_clock(9 * 16 - 1, |byte| sent.push(byte));
    assert!(sent.is_empty());
    s.external_clock(1, |byte| sent.push(byte));
    assert_eq!(sent, [7]);
}
