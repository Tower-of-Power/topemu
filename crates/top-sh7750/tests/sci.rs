// SPDX-License-Identifier: MPL-2.0
//! Serial port without FIFO. The expected values come from chapter 15 of the
//! SH7750 hardware manual (crate reference 2).
use top_sh7750::intc::Intc;
use top_sh7750::peripherals::intc::IPRB;
use top_sh7750::peripherals::sci::{
    SCBRR1, SCRDR1, SCSCMR1, SCSCR1, SCSMR1, SCSPTR1, SCSSR1, SCTDR1,
};
use top_sh7750::sci::Sci;
use top_sh7750::scif::LineErrors;

const TIE: u8 = 0x80;
const RIE: u8 = 0x40;
const TE: u8 = 0x20;
const RE: u8 = 0x10;
const MPIE: u8 = 0x08;
const TEIE: u8 = 0x04;

const TDRE: u8 = 0x80;
const RDRF: u8 = 0x40;
const ORER: u8 = 0x20;
const FER: u8 = 0x10;
const PER: u8 = 0x08;
const TEND: u8 = 0x04;

/// Peripheral clocks in a bit at the highest rate.
const BIT: u32 = 32;

fn errors(framing: bool, parity: bool) -> LineErrors {
    LineErrors { framing, parity }
}

fn port(smr: u8, scr: u8) -> Sci {
    let mut sci = Sci::new();
    sci.write(SCSMR1, smr);
    sci.write(SCBRR1, 0);
    sci.write(SCSCR1, scr);
    sci
}

/// Writes a byte as the flowchart of figure 15.8 does.
fn send(sci: &mut Sci, byte: u8) {
    assert_ne!(sci.read(SCSSR1).unwrap() & TDRE, 0);
    sci.write(SCTDR1, byte);
    sci.write(SCSSR1, !TDRE & 0xFE);
}

fn status(sci: &Sci) -> u8 {
    sci.peek(SCSSR1).unwrap()
}

fn clear(sci: &mut Sci, flags: u8) {
    sci.read(SCSSR1);
    sci.write(SCSSR1, !flags & 0xFE);
}

/// The interrupt code on the controller.
fn code(sci: &Sci) -> Option<u32> {
    let mut intc = Intc::new();
    intc.write(IPRB, 0xF0);
    sci.drive(&mut intc);
    intc.request().map(|request| request.code)
}

#[test]
fn registers_and_resets() {
    let mut sci = Sci::new();
    // Table 15.2: reset value, and what a write of all ones leaves.
    for (register, reset, kept) in [
        (SCSMR1, 0x00, 0xFF),
        (SCBRR1, 0xFF, 0xFF),
        (SCSCR1, 0x00, 0xFF),
        (SCTDR1, 0xFF, 0xFF),
        (SCSSR1, 0x84, 0x85),
        (SCRDR1, 0x00, 0x00),
        (SCSCMR1, 0x00, 0x0D),
    ] {
        assert_eq!(sci.peek(register), Some(reset), "{register:08X}");
        assert!(sci.write(register, 0xFF));
        assert_eq!(sci.peek(register), Some(kept), "{register:08X}");
    }
    assert_eq!(sci.read(SCSPTR1 + 4), None);
    assert!(!sci.write(SCSPTR1 + 4, 0));
    // Standby keeps the port register; a reset does not.
    sci.write(SCSPTR1, 0xFF);
    sci.standby();
    assert_eq!(sci.peek(SCSCR1), Some(0));
    assert_eq!(sci.peek(SCSPTR1), Some(0x8F));
    sci.reset();
    assert_eq!(sci, Sci::new());
}

#[test]
fn frame_lengths() {
    // Table 15.8, in bits, and the bit rate formula of §15.2.9.
    for (smr, bits) in [
        (0x00, 10),
        (0x08, 11),
        (0x20, 11),
        (0x28, 12),
        (0x40, 9),
        (0x48, 10),
        (0x60, 10),
        (0x68, 11),
        (0x04, 11),
        (0x0C, 12),
        (0x24, 11),
        (0x44, 10),
        (0x4C, 11),
    ] {
        assert_eq!(port(smr, 0).frame_clocks(), Some(bits * BIT), "{smr:02X}");
        // B = Pck / (64 * 2^(2n-1) * (N + 1)).
        let mut slow = port(smr | 2, 0);
        slow.write(SCBRR1, 12);
        assert_eq!(slow.frame_clocks(), Some(bits * BIT * 16 * 13));
        // Clocked mode has eight bits, whatever the format, and
        // B = Pck / (8 * 2^(2n-1) * (N + 1)).
        assert_eq!(port(smr | 0x81, 0).frame_clocks(), Some(8 * 4 * 4));
    }
    assert_eq!(port(0, 2).frame_clocks(), None);
}

#[test]
fn transmit_flow() {
    let mut sci = port(0x20, TE | TIE | TEIE);
    assert_eq!(status(&sci), TDRE | TEND);
    assert_eq!(code(&sci), Some(0x520));
    // Writing the byte alone does nothing; clearing TDRE starts the frame, and
    // the shift register takes the byte at once.
    sci.write(SCTDR1, 0x55);
    assert_eq!(sci.clocks_to_event(), None);
    send(&mut sci, 0xA5);
    assert_eq!(status(&sci), TDRE);
    send(&mut sci, 0x5A);
    assert_eq!(status(&sci), 0);
    assert_eq!(code(&sci), None);
    let mut line = Vec::new();
    // Start, eight data bits and parity, then the stop bit begins.
    assert_eq!(sci.clocks_to_event(), Some(10 * BIT));
    sci.advance(10 * BIT - 1, |byte, _| line.push(byte));
    assert_eq!(line.len(), 0);
    sci.advance(1, |byte, _| line.push(byte));
    assert_eq!(line, [0xA5]);
    assert_eq!(status(&sci), TDRE);
    // With nothing to follow, TEND comes at the start of the last stop bit.
    sci.advance(11 * BIT - 1, |byte, _| line.push(byte));
    assert_eq!(status(&sci), TDRE);
    sci.advance(1, |byte, _| line.push(byte));
    assert_eq!(line, [0xA5, 0x5A]);
    assert_eq!(status(&sci), TDRE | TEND);
    sci.write(SCSCR1, TE | TEIE);
    assert_eq!(code(&sci), Some(0x540));
    // A byte in the stop bit waits for its end.
    send(&mut sci, 0x01);
    assert_eq!(status(&sci), 0);
    sci.advance(BIT, |_, _| {});
    assert_eq!(status(&sci), TDRE);
    assert_eq!(sci.clocks_to_event(), Some(10 * BIT));
    // TE clear drops the byte and holds the flags.
    sci.write(SCSCR1, 0);
    assert_eq!((status(&sci), sci.clocks_to_event()), (TDRE | TEND, None));
    clear(&mut sci, TDRE);
    assert_eq!(status(&sci), TDRE | TEND);
}

#[test]
fn flags_need_a_read_first() {
    let mut sci = port(0, TE | RE);
    sci.write(SCSSR1, 0);
    assert_eq!(status(&sci), TDRE | TEND);
    assert!(sci.receive(0x42, LineErrors::default(), false));
    sci.write(SCSSR1, 0);
    assert_eq!(status(&sci), TDRE | RDRF | TEND);
    let _ = sci.peek(SCSSR1);
    sci.write(SCSSR1, !RDRF);
    assert_eq!(status(&sci) & RDRF, RDRF);
    clear(&mut sci, RDRF);
    assert_eq!(status(&sci), TDRE | TEND);
    assert_eq!(sci.read(SCRDR1), Some(0x42));
}

#[test]
fn receive_errors() {
    // Table 15.13: RDRF is set first for the rows with an overrun.
    for (overrun, framing, parity) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, false),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        let mut sci = port(0x20, RE | RIE);
        if overrun {
            assert!(sci.receive(0x11, LineErrors::default(), false));
            assert_eq!(code(&sci), Some(0x500));
        }
        assert_eq!(sci.receive(0x22, errors(framing, parity), false), !overrun);
        let mut flags = TDRE | TEND;
        for (set, flag) in [(overrun, RDRF | ORER), (framing, FER), (parity, PER)] {
            if set {
                flags |= flag;
            }
        }
        assert_eq!(status(&sci), flags);
        assert_eq!(sci.read(SCRDR1), Some(if overrun { 0x11 } else { 0x22 }));
        assert_eq!(code(&sci), Some(0x4E0));
        // Nothing comes in until the error flags are clear.
        clear(&mut sci, RDRF);
        assert!(!sci.receive(0x33, LineErrors::default(), false));
        clear(&mut sci, ORER | FER | PER);
        assert!(sci.receive(0x33, LineErrors::default(), false));
        assert_eq!(status(&sci), TDRE | TEND | RDRF);
    }
    // EIO leaves only the error interrupt.
    let mut sci = port(0, RE | RIE);
    sci.write(SCSPTR1, 0x80);
    sci.receive(0, LineErrors::default(), false);
    assert_eq!(code(&sci), None);
    sci.receive(0, LineErrors::default(), false);
    assert_eq!(code(&sci), Some(0x4E0));
    // No parity bit, no parity error; seven bits have no bit 7.
    let mut sci = port(0x40, RE);
    sci.receive(0xFF, errors(false, true), false);
    assert_eq!(status(&sci), TDRE | TEND | RDRF);
    assert_eq!(sci.read(SCRDR1), Some(0x7F));
    assert!(!port(0, 0).receive(0, LineErrors::default(), false));
}

#[test]
fn multiprocessor_format() {
    let mut sci = port(0x04, TE | RE | MPIE);
    let mut line = Vec::new();
    // The bit is not buffered: set it, send the address, then clear it.
    sci.read(SCSSR1);
    sci.write(SCTDR1, 0x02);
    sci.write(SCSSR1, 0x01);
    sci.advance(11 * BIT, |byte, mark| line.push((byte, mark)));
    send(&mut sci, 0x76);
    sci.advance(11 * BIT, |byte, mark| line.push((byte, mark)));
    assert_eq!(line, [(0x02, true), (0x76, false)]);
    // Skipped data set RDRF but no error flag (§15.3.3).
    sci.receive(0x10, LineErrors::default(), false);
    assert_eq!(status(&sci) & (RDRF | ORER), RDRF);
    sci.receive(0x11, LineErrors::default(), false);
    assert_eq!(status(&sci) & (RDRF | ORER), RDRF);
    clear(&mut sci, RDRF);
    // The address clears MPIE.
    sci.receive(0x02, LineErrors::default(), true);
    assert_eq!(sci.peek(SCSCR1), Some(TE | RE));
    sci.receive(0x12, LineErrors::default(), false);
    assert_eq!(status(&sci) & (RDRF | ORER), RDRF | ORER);
}

#[test]
fn clocked_mode() {
    let mut sci = port(0x80, TE | RE);
    let mut line = Vec::new();
    send(&mut sci, 0x81);
    send(&mut sci, 0x18);
    // The port looks for the next byte at bit 7.
    assert_eq!(sci.clocks_to_event(), Some(7 * 4));
    sci.advance(7 * 4, |byte, _| line.push(byte));
    assert_eq!((status(&sci), line.as_slice()), (TDRE, &[0x81][..]));
    sci.advance(8 * 4, |byte, _| line.push(byte));
    assert_eq!(status(&sci), TDRE | TEND);
    assert_eq!(line, [0x81, 0x18]);
    sci.advance(4, |_, _| {});
    // An error flag blocks the transmitter too (§15.5).
    sci.receive(1, LineErrors::default(), false);
    sci.receive(2, LineErrors::default(), false);
    send(&mut sci, 0x42);
    assert_eq!(sci.clocks_to_event(), None);
    clear(&mut sci, ORER);
    assert_eq!(sci.clocks_to_event(), Some(7 * 4));

    // An external clock is one pulse to a bit, and 16 without C/A.
    for (smr, pulses) in [(0x80, 7), (0x00, 9 * 16)] {
        let mut sci = port(smr, TE | 2);
        send(&mut sci, 0x42);
        let mut sent = 0;
        sci.advance(1_000_000, |_, _| sent += 1);
        assert_eq!((sent, sci.clocks_to_event()), (0, None));
        sci.external_clock(pulses - 1, |_, _| sent += 1);
        assert_eq!(sent, 0);
        sci.external_clock(1, |_, _| sent += 1);
        assert_eq!(sent, 1);
    }
}

#[test]
fn dma_accesses_clear_the_flags() {
    let mut sci = port(0, TE | RE);
    sci.dma_write(0x12);
    assert_eq!(status(&sci), TDRE);
    sci.dma_write(0x34);
    assert_eq!(status(&sci), 0);
    sci.receive(0x56, LineErrors::default(), false);
    assert_eq!(sci.dma_read(), 0x56);
    assert_eq!(status(&sci), 0);
    let mut line = Vec::new();
    sci.advance(30 * BIT, |byte, _| line.push(byte));
    assert_eq!(line, [0x12, 0x34]);
}

#[test]
fn pins_as_port() {
    let mut sci = Sci::new();
    assert_eq!(sci.peek(SCSPTR1), Some(0x05));
    sci.set_rxd(false);
    sci.set_sck(false);
    assert_eq!(sci.peek(SCSPTR1), Some(0x00));
    // The pins read back, whatever the port drives on TxD.
    sci.write(SCSPTR1, 0x03);
    assert_eq!(sci.peek(SCSPTR1), Some(0x02));
    sci.write(SCSPTR1, 0x0C);
    assert_eq!(sci.peek(SCSPTR1), Some(0x0C));
    // Clock output takes SCK away from the port.
    sci.write(SCSCR1, 1);
    assert_eq!(sci.peek(SCSPTR1), Some(0x08));
    // A break: drive a low level, then turn the transmitter off.
    sci.write(SCSPTR1, 0x02);
    assert!(!sci.txd());
    sci.write(SCSCR1, TE);
    assert!(sci.txd());
}
