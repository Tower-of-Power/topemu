// SPDX-License-Identifier: MPL-2.0
//! Two synthetic MIPS I (R3000) firmware programs on real `PlayStation` boards
//! joined by an `SCPH-1040` SIO1 serial link cable on the ADR-0040 bench.

use std::num::NonZeroU64;

use top_core::psx::{
    ConsoleProfile, ConsoleRegion, DiscSet, LINK_SLICE_CLOCKS, MainBoard, Psx, PsxExt, PsxTimebase,
    PsxTimingProfile, SerialPins, VideoStandard, button,
};
use top_host_api::{
    DeviceInput, DevicePath, EventError, HostEvent, HostEventKind, ResetKind, StateError, Time,
    VideoOut,
};
use top_runtime::bench::{PSX_SIO1, PsxLinkSeat, psx_link_cable};
use top_workbench::{
    Bench, BenchFile, BenchHost, CableError, HostSample, InputRouter, Instant, PowerOnError,
    Schedule, Seat, SeatClock, SeatFault, SeatIndex, SeatOutputs, SeatSink, TurnBound, TurnEnd,
    TurnOutcome,
};

const LEFT: SeatIndex = SeatIndex(0);
const RIGHT: SeatIndex = SeatIndex(1);

const FIRMWARE_LEN: usize = 0x8_0000;
const SIO_DATA: u32 = 0x1f80_1050;
const SIO_STAT: u32 = 0x1f80_1054;
const SIO_MODE: u32 = 0x1f80_1058;
const SIO_CTRL: u32 = 0x1f80_105a;
const SIO_BAUD: u32 = 0x1f80_105e;
const I_STAT: u32 = 0x1f80_1070;

const T0: u32 = 8;
const T1: u32 = 9;
const T2: u32 = 10;
const T3: u32 = 11;

const NTSC_TICK: u64 = PsxTimebase::new(PsxTimingProfile::Ntsc).system_clock();
const PAL_TICK: u64 = PsxTimebase::new(PsxTimingProfile::Pal).system_clock();

/// Minimal MIPS I assembler for synthetic firmware tests.
#[derive(Clone, Default)]
struct Program(Vec<u32>);

impl Program {
    fn start() -> Self {
        let mut p = Self::default();
        // Enable 2 MiB RAM window.
        p.sw(0x1f80_1060, 0x0b88);
        p
    }

    fn set(&mut self, reg: u32, value: u32) {
        self.0.push(0x3c00_0000 | (reg << 16) | (value >> 16));
        self.0
            .push(0x3400_0000 | (reg << 21) | (reg << 16) | (value & 0xffff));
    }

    fn sw(&mut self, addr: u32, value: u32) {
        self.set(T0, addr);
        self.set(T1, value);
        self.0.push(0xac00_0000 | (T0 << 21) | (T1 << 16));
    }

    fn sh(&mut self, addr: u32, value: u16) {
        self.set(T0, addr);
        self.set(T1, u32::from(value));
        self.0.push(0xa400_0000 | (T0 << 21) | (T1 << 16));
    }

    fn sb(&mut self, addr: u32, value: u8) {
        self.set(T0, addr);
        self.set(T1, u32::from(value));
        self.0.push(0xa000_0000 | (T0 << 21) | (T1 << 16));
    }

    /// Busy-wait until `(*addr & mask) != 0`.
    fn wait_mask(&mut self, addr: u32, mask: u16) {
        self.set(T0, addr);
        let loop_start = self.0.len();
        self.0.push(0x8c00_0000 | (T0 << 21) | (T2 << 16)); // LW t2, 0(t0)
        self.0.push(0); // load delay slot
        self.0
            .push(0x3000_0000 | (T2 << 21) | (T2 << 16) | u32::from(mask)); // ANDI t2, t2, mask
        let back = u16::try_from(self.0.len() + 1 - loop_start).unwrap();
        let rel = 0_u16.wrapping_sub(back);
        self.0.push(0x1000_0000 | (T2 << 21) | u32::from(rel)); // BEQ t2, $0, loop_start
        self.0.push(0); // branch delay slot
    }

    /// Countdown loop of `iters` iterations (3 firmware instructions = 66 clocks/iter).
    fn delay(&mut self, iters: u32) {
        self.set(T3, iters);
        let loop_start = self.0.len();
        self.0.push(0x2400_0000 | (T3 << 21) | (T3 << 16) | 0xffff); // ADDIU t3, t3, -1
        let back = u16::try_from(self.0.len() + 1 - loop_start).unwrap();
        let rel = 0_u16.wrapping_sub(back);
        self.0.push(0x1400_0000 | (T3 << 21) | u32::from(rel)); // BNE t3, $0, loop_start
        self.0.push(0); // branch delay slot
    }

    /// Copy a 32-bit word from `from` to RAM `to`.
    fn copy_word(&mut self, from: u32, to: u32) {
        self.set(T0, from);
        self.set(T1, to);
        self.0.push(0x8c00_0000 | (T0 << 21) | (T2 << 16));
        self.0.push(0);
        self.0.push(0xac00_0000 | (T1 << 21) | (T2 << 16));
    }

    /// Copy a byte (via `LBU` + `SB`) from `from` to RAM `to`.
    fn copy_byte(&mut self, from: u32, to: u32) {
        self.set(T0, from);
        self.set(T1, to);
        self.0.push(0x9000_0000 | (T0 << 21) | (T2 << 16)); // LBU t2, 0(t0)
        self.0.push(0);
        self.0.push(0xa000_0000 | (T1 << 21) | (T2 << 16)); // SB t2, 0(t1)
    }

    fn setup_sio(&mut self, mode: u16, baud: u16, ctrl: u16) {
        self.sh(SIO_MODE, mode);
        self.sh(SIO_BAUD, baud);
        self.sh(SIO_CTRL, ctrl);
    }

    fn send_byte(&mut self, byte: u8) {
        self.wait_mask(SIO_STAT, 0x0001); // TX_RDY1
        self.sb(SIO_DATA, byte);
    }

    fn recv_byte_to(&mut self, ram_addr: u32) {
        self.wait_mask(SIO_STAT, 0x0002); // RX_RDY
        self.copy_byte(SIO_DATA, ram_addr);
    }

    fn image(mut self) -> Box<[u8]> {
        // Infinite self-branch + delay slot.
        self.0.extend([0x1000_ffff, 0]);
        let mut rom = vec![0; FIRMWARE_LEN];
        for (dst, word) in rom.chunks_exact_mut(4).zip(self.0) {
            dst.copy_from_slice(&word.to_le_bytes());
        }
        rom.into()
    }
}

fn seat(profile: ConsoleProfile, program: Program) -> PsxLinkSeat {
    let mut system = Psx::power_on(
        profile,
        program.image(),
        DiscSet::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    system.psx_set_pad(0, true).unwrap();
    system.psx_set_pad(1, true).unwrap();
    PsxLinkSeat::new(system).unwrap()
}

fn ntsc() -> ConsoleProfile {
    ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::NorthAmerica)
}

fn pal() -> ConsoleProfile {
    ConsoleProfile::new(MainBoard::Pu18, ConsoleRegion::Europe)
}

fn pair(
    profile: ConsoleProfile,
    left: Program,
    right: Program,
    schedule: Schedule,
) -> Bench<PsxLinkSeat> {
    let mut bench = Bench::power_on_with(
        vec![(seat(profile, left), 0), (seat(profile, right), 0)],
        vec![psx_link_cable(profile.video, [LEFT, RIGHT])],
        InputRouter::default(),
    )
    .unwrap();
    bench.set_schedule(schedule);
    bench
}

#[derive(Default)]
struct Host {
    rollbacks: usize,
}

impl SeatSink for Host {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        panic!("no host output on the serial bench")
    }

    fn video(&mut self, _: VideoOut<'_>) {
        panic!("no display on the serial bench")
    }

    fn mark(&mut self) {}

    fn take_back(&mut self) {
        self.rollbacks += 1;
    }
}

impl BenchHost for Host {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: Vec::new(),
            direct: Vec::new(),
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        self
    }
}

fn turn(bench: &mut Bench<PsxLinkSeat>, host: &mut Host) {
    assert_eq!(bench.step(host).unwrap().end, TurnEnd::Complete);
}

fn until(console: &mut PsxLinkSeat, tick: u64) -> Vec<(Time, u64)> {
    let target = Time::psx(tick);
    assert_eq!(
        console.turn(TurnBound::Until(target), &mut Host::default()),
        TurnOutcome::Reached
    );
    assert_eq!(console.cut(), target);
    let mut changes = Vec::new();
    console
        .link_end(PSX_SIO1)
        .unwrap()
        .take_drives(&mut changes);
    changes
}

fn deliver(console: &mut PsxLinkSeat, tick: u64, value: u64) {
    console
        .link_end(PSX_SIO1)
        .unwrap()
        .deliver(Time::psx(tick), value);
}

fn ram_word(console: &PsxLinkSeat, offset: usize) -> u32 {
    u32::from_le_bytes(
        console.machine().board().ram()[offset..offset + 4]
            .try_into()
            .unwrap(),
    )
}

#[track_caller]
fn same(a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    assert_eq!(a.iter().zip(b).position(|(x, y)| x != y), None);
}

/// Full-duplex bidirectional exchange on both NTSC and PAL pairs.
/// `Schedule::Speculative` (with real rollbacks) must be byte-identical to
/// `Schedule::Lockstep`.
#[test]
fn psx_link_bidirectional_exchange_matches_lockstep_and_speculative() {
    let make_side = |tx_bytes: [u8; 3]| {
        let mut p = Program::start();
        // MUL1, 8N1, 32 clocks/bit; TXEN | DTR | RXEN | RTS | RX_IRQ_EN
        p.setup_sio(0x004d, 32, 0x0827);
        p.wait_mask(SIO_STAT, 0x0100); // wait for peer RTS -> CTS
        for (i, byte) in (0_u32..).zip(tx_bytes) {
            p.send_byte(byte);
            p.recv_byte_to(0x8000_0100 + i);
        }
        p.copy_word(I_STAT, 0x8000_0110);
        p.copy_word(SIO_STAT, 0x8000_0114);
        p
    };

    let left_tx = [0x5a, 0xc3, 0x19];
    let right_tx = [0xa5, 0x3c, 0xe7];

    let [reference, speculative] = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let mut bench = pair(ntsc(), make_side(left_tx), make_side(right_tx), schedule);
        let mut host = Host::default();
        turn(&mut bench, &mut host);
        for (seat_id, expected) in [(LEFT, right_tx), (RIGHT, left_tx)] {
            let console = bench.seat(seat_id).unwrap();
            assert_eq!(console.cut(), Time::psx(LINK_SLICE_CLOCKS * NTSC_TICK));
            assert_eq!(&console.machine().board().ram()[0x100..0x103], &expected);
            assert_ne!(ram_word(console, 0x110) & (1 << 8), 0, "I_STAT.8 latched");
            assert_eq!(ram_word(console, 0x114) & 0x38, 0, "no SIO1 errors");
        }
        assert_eq!(host.rollbacks > 0, schedule == Schedule::Speculative);
        bench.save().unwrap().encode()
    });
    same(&reference, &speculative);

    // PAL consoles exchange identically on the PAL grid.
    let mut pal_bench = pair(
        pal(),
        make_side(left_tx),
        make_side(right_tx),
        Schedule::Speculative,
    );
    turn(&mut pal_bench, &mut Host::default());
    for (seat_id, expected) in [(LEFT, right_tx), (RIGHT, left_tx)] {
        let console = pal_bench.seat(seat_id).unwrap();
        assert_eq!(console.cut(), Time::psx(LINK_SLICE_CLOCKS * PAL_TICK));
        assert_eq!(&console.machine().board().ram()[0x100..0x103], &expected);
    }
}

/// A written byte stalls while peer `RTS` is off (`CTS = 0`). When the peer
/// later raises `DTR` and `RTS`, `DSR_IRQ` latches `I_STAT.8` and the stalled
/// byte transmits cleanly.
#[test]
fn psx_link_rts_cts_handshaking_and_dtr_dsr_interrupt() {
    let mut left = Program::start();
    // MUL1, 8N1, 32 clocks/bit; TXEN | DSR_IRQ_EN (no RTS/DTR)
    left.setup_sio(0x004d, 32, 0x1001);
    left.sb(SIO_DATA, 0x42);

    let mut right = Program::start();
    // RXEN only while delaying past turn 1 (~33,000 clocks > 24,576).
    right.setup_sio(0x004d, 32, 0x0004);
    right.delay(500);
    // Assert DTR + RTS (drives peer DSR + CTS).
    right.sh(SIO_CTRL, 0x0026);
    right.recv_byte_to(0x8000_0200);

    let mut bench = pair(ntsc(), left, right, Schedule::Speculative);
    let mut host = Host::default();

    // After turn 1: right has not asserted RTS/DTR yet; left's byte is stalled.
    turn(&mut bench, &mut host);
    let left_sio = bench
        .seat(LEFT)
        .unwrap()
        .machine()
        .board()
        .serial_link()
        .unwrap();
    assert_eq!(left_sio.read_status() & 0x0385, 0); // TX_RDY1=0, TX_RDY2=0, DSR=0, CTS=0, IRQ=0
    assert_eq!(
        bench
            .seat(LEFT)
            .unwrap()
            .machine()
            .board()
            .interrupts()
            .read_stat()
            & (1 << 8),
        0
    );
    assert_eq!(
        bench
            .seat(RIGHT)
            .unwrap()
            .machine()
            .board()
            .serial_link()
            .unwrap()
            .rx_count(),
        0
    );

    // After turn 2: right raised DTR+RTS; left latched DSR IRQ and sent 0x42.
    turn(&mut bench, &mut host);
    let left_board = bench.seat(LEFT).unwrap().machine().board();
    let left_stat = left_board.serial_link().unwrap().read_status();
    assert_eq!(left_stat & 0x0385, 0x0385); // TX_RDY1, TX_RDY2, DSR, CTS, IRQ all set
    assert_ne!(left_board.interrupts().read_stat() & (1 << 8), 0);
    assert_eq!(
        bench.seat(RIGHT).unwrap().machine().board().ram()[0x200],
        0x42
    );
}

/// 9 back-to-back bytes overflow the 8-byte RX FIFO, latching `RX_FIFO_OVERRUN`
/// (bit 4) and overwriting the 8th entry while preserving bytes 0..7.
#[test]
fn psx_link_rx_fifo_overrun_threshold_and_irq_delivery() {
    let mut left = Program::start();
    left.setup_sio(0x004d, 32, 0x0021); // TXEN | RTS
    left.wait_mask(SIO_STAT, 0x0100); // wait for CTS
    for byte in (0x11_u8..=0x99).step_by(0x11) {
        left.send_byte(byte);
    }

    let mut right = Program::start();
    // RXEN | RTS | RX_IRQ_MODE=2 (4 bytes) | RX_IRQ_EN
    right.setup_sio(0x004d, 32, 0x0a24);
    right.delay(200); // ~13,200 clocks: all 9 bytes (~2,880 clocks) have arrived
    right.copy_word(SIO_STAT, 0x8000_0300);
    right.copy_word(I_STAT, 0x8000_0304);
    for i in 0..8_u32 {
        right.copy_byte(SIO_DATA, 0x8000_0310 + i);
    }
    // ACK sticky overrun and IRQ after draining FIFO.
    right.sh(SIO_CTRL, 0x0a34);
    right.copy_word(SIO_STAT, 0x8000_0308);

    let mut bench = pair(ntsc(), left, right, Schedule::Speculative);
    turn(&mut bench, &mut Host::default());

    let rx = bench.seat(RIGHT).unwrap();
    let pre_ack = ram_word(rx, 0x300);
    assert_ne!(pre_ack & (1 << 1), 0, "RX_RDY");
    assert_ne!(pre_ack & (1 << 4), 0, "RX_FIFO_OVERRUN");
    assert_ne!(pre_ack & (1 << 9), 0, "SIO_STAT.9 IRQ");
    assert_ne!(ram_word(rx, 0x304) & (1 << 8), 0, "I_STAT.8");
    assert_eq!(
        &rx.machine().board().ram()[0x310..0x318],
        &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x99]
    );
    let post_ack = ram_word(rx, 0x308);
    assert_eq!(post_ack & ((1 << 1) | (1 << 4) | (1 << 9)), 0);
}

/// Mismatched baud rates, mismatched parity, `TX_OUTPUT_LEVEL` break inversion,
/// and disabled reception (`RXEN = 0`) behave per local UART framing rules.
#[test]
fn psx_link_mismatched_baud_and_parity_raise_framing_and_parity_errors() {
    let run_case = |tx: (u16, u16, u16), byte: u8, invert_mid_frame: bool, rx: (u16, u16, u16)| {
        let mut left = Program::start();
        left.setup_sio(tx.0, tx.1, tx.2);
        left.wait_mask(SIO_STAT, 0x0100);
        left.send_byte(byte);
        if invert_mid_frame {
            // Assert TX_INVERT (CTRL bit 3) while the byte is mid-shift so its stop bit is driven low.
            left.sh(SIO_CTRL, tx.2 | 0x0008);
        }

        let mut right = Program::start();
        right.setup_sio(rx.0, rx.1, rx.2);

        let mut bench = pair(ntsc(), left, right, Schedule::Speculative);
        turn(&mut bench, &mut Host::default());
        let sio = bench
            .seat(RIGHT)
            .unwrap()
            .machine()
            .board()
            .serial_link()
            .unwrap();
        (sio.rx_count(), sio.peek_data() & 0xff, sio.read_status())
    };

    // 1. Mismatched baud (sender half rate, byte 0x00) -> bad stop bit + inverted RX level.
    let (count, _, status) = run_case((0x004d, 64, 0x0021), 0x00, false, (0x004d, 32, 0x0024));
    assert!(count >= 1);
    assert_ne!(status & (1 << 5), 0, "bad stop bit on baud mismatch");
    assert_ne!(status & (1 << 6), 0, "RX_INPUT_LEVEL low at stop sample");

    // 2. Parity mismatch (sender 8E1, receiver 8O1) -> parity error, clean stop bit.
    let (count, data, status) = run_case((0x005d, 32, 0x0021), 0x55, false, (0x007d, 32, 0x0024));
    assert_eq!(count, 1);
    assert_eq!(data, 0x55);
    assert_ne!(status & (1 << 3), 0, "parity error");
    assert_eq!(status & (1 << 5), 0, "stop bit valid");

    // 3. TX invert (CTRL bit 3) asserted mid-frame drives stop bit low -> bad stop bit.
    let (count, data, status) = run_case((0x004d, 32, 0x0021), 0x5a, true, (0x004d, 32, 0x0024));
    assert_eq!(count, 1);
    assert_eq!(data, 0x5a);
    assert_ne!(status & (1 << 5), 0, "bad stop bit on TX invert");
    assert_ne!(status & (1 << 6), 0, "RX_INPUT_LEVEL inverted");

    // 4. RXEN = 0 ignores all incoming traffic without flagging errors.
    let (count, _, status) = run_case((0x004d, 32, 0x0021), 0xaa, false, (0x004d, 32, 0x0020));
    assert_eq!(count, 0);
    assert_eq!(status & 0x3a, 0);
}

/// Arbitrary sub-clock, mid-instruction, and mid-bit cuts match one continuous
/// run, and a 9600-baud mid-byte `BenchFile` round-trip resumes cleanly.
#[test]
fn psx_link_arbitrary_cut_invariance_and_mid_byte_bench_file_round_trip() {
    // Part A: arbitrary cuts on a single linked seat (including sub-clock ticks).
    let mut tx_prog = Program::start();
    tx_prog.setup_sio(0x004d, 16, 0x0021); // MUL1, 8N1, 16 clocks/bit
    tx_prog.sb(SIO_DATA, 0x55);

    let end = 1_000 * NTSC_TICK;
    let mut whole = seat(ntsc(), tx_prog.clone());
    deliver(
        &mut whole,
        10 * NTSC_TICK,
        SerialPins {
            data: true,
            flow: true,
            ready: false,
        }
        .encode(),
    );
    let expected_drives = until(&mut whole, end);
    assert!(expected_drives.len() >= 10, "expected full bit stream");
    let expected_digest = whole.digest().unwrap();
    let expected_cp = whole.checkpoint().unwrap();

    let mut split = seat(ntsc(), tx_prog);
    deliver(
        &mut split,
        10 * NTSC_TICK,
        SerialPins {
            data: true,
            flow: true,
            ready: false,
        }
        .encode(),
    );
    let mut split_drives = Vec::new();
    let cuts = [
        1,
        NTSC_TICK - 1,
        NTSC_TICK,
        NTSC_TICK + 1,
        10 * NTSC_TICK - 1,
        10 * NTSC_TICK,
        10 * NTSC_TICK + 1,
    ];
    for cut in cuts {
        split_drives.extend(until(&mut split, cut));
    }
    let mut cur = *cuts.last().unwrap();
    let mut restored_once = false;
    while cur < end {
        cur = (cur + 17 * NTSC_TICK + 3).min(end);
        split_drives.extend(until(&mut split, cur));
        if !restored_once && cur > 620 * NTSC_TICK {
            let mid = split.checkpoint().unwrap();
            let mid_digest = split.digest().unwrap();
            split.restore(&mid).unwrap();
            assert_eq!(split.digest().unwrap(), mid_digest);
            restored_once = true;
        }
    }
    assert!(restored_once);
    assert_eq!(split_drives, expected_drives);
    assert_eq!(split.digest().unwrap(), expected_digest);
    same(&split.checkpoint().unwrap().0, &expected_cp.0);

    // Part B: 9600 baud (MUL16, baud=0x00DC -> 3,520 clocks/bit, 8E2 = 12 bits = 42,240 clocks).
    // Turn 1 ends at 24,576 clocks: right in the middle of the byte in flight.
    let mut sender = Program::start();
    sender.setup_sio(0x00de, 0x00dc, 0x0021); // MUL16, 8E2, TXEN | RTS
    sender.wait_mask(SIO_STAT, 0x0100);
    sender.send_byte(0x53);

    let mut receiver = Program::start();
    receiver.setup_sio(0x00de, 0x00dc, 0x0824); // MUL16, 8E2, RXEN | RTS | RX_IRQ_EN
    receiver.recv_byte_to(0x8000_0400);
    receiver.copy_word(SIO_STAT, 0x8000_0404);
    receiver.copy_word(I_STAT, 0x8000_0408);

    let mut bench = pair(
        ntsc(),
        sender.clone(),
        receiver.clone(),
        Schedule::Speculative,
    );
    let mut host = Host::default();
    turn(&mut bench, &mut host);

    // Confirm mid-byte state at turn 1 cut.
    let tx_stat = bench
        .seat(LEFT)
        .unwrap()
        .machine()
        .board()
        .serial_link()
        .unwrap()
        .read_status();
    let rx_sio = bench
        .seat(RIGHT)
        .unwrap()
        .machine()
        .board()
        .serial_link()
        .unwrap();
    assert_eq!(tx_stat & (1 << 2), 0, "sender still mid-byte");
    assert_eq!(rx_sio.rx_count(), 0, "receiver has not completed byte yet");

    let saved = BenchFile::decode(&bench.save().unwrap().encode()).unwrap();
    let mut resumed = pair(ntsc(), sender, receiver, Schedule::Speculative);
    resumed.load(&saved).unwrap();

    for consoles in [&mut bench, &mut resumed] {
        turn(consoles, &mut host);
        let right = consoles.seat(RIGHT).unwrap();
        assert_eq!(right.machine().board().ram()[0x400], 0x53);
        assert_eq!(ram_word(right, 0x404) & 0x38, 0);
        assert_ne!(ram_word(right, 0x408) & (1 << 8), 0);
    }
    same(
        &bench.save().unwrap().encode(),
        &resumed.save().unwrap().encode(),
    );
}

/// Soft reset releases active `TXD`/`RTS`/`DTR` outputs once on the next
/// nonempty advance and preserves incoming `RXD`/`CTS`/`DSR` levels, including
/// across a checkpoint saved right after reset.
#[test]
fn psx_link_reset_releases_outputs_and_preserves_inputs() {
    let mut p = Program::start();
    // Assert DTR + RTS and drive TXD low via TX_INVERT.
    p.setup_sio(0x004d, 32, 0x002b); // TXEN | DTR | TX_INVERT | RTS
    let mut tx = seat(ntsc(), p);
    let incoming = SerialPins {
        data: false,
        flow: true,
        ready: true,
    };
    deliver(&mut tx, 50 * NTSC_TICK, incoming.encode());
    let cut = 600 * NTSC_TICK;
    let drives = until(&mut tx, cut);
    assert_eq!(
        drives.last().map(|&(_, v)| v),
        Some(
            SerialPins {
                data: false,
                flow: true,
                ready: true,
            }
            .encode()
        )
    );
    // Queue a future arrival that reset must discard.
    deliver(&mut tx, cut + 10 * NTSC_TICK, SerialPins::IDLE.encode());
    tx.admit(&[HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::Soft),
    }])
    .unwrap();
    let at_reset = tx.checkpoint().unwrap();

    // Zero-length advance emits nothing.
    assert!(until(&mut tx, cut).is_empty());
    // Nonempty advance releases all outputs back to IDLE at `cut` once.
    let release = [(Time::psx(cut), SerialPins::IDLE.encode())];
    assert_eq!(until(&mut tx, cut + NTSC_TICK), release);
    assert_eq!(
        tx.machine().board().serial_link().unwrap().input_pins(),
        incoming
    );

    // Restoring the checkpoint saved right after reset still emits the release.
    tx.restore(&at_reset).unwrap();
    assert_eq!(until(&mut tx, cut + 2 * NTSC_TICK), release);
    assert_eq!(
        tx.machine().board().serial_link().unwrap().input_pins(),
        incoming
    );
}

/// Contract checks: cable clock/profile validation, `PSone` refusal, bad cuts,
/// bad wire values, and pad/console input release.
#[test]
fn psx_link_cable_and_seat_contract_checks() {
    // PSone (PM-41) has no physical serial port.
    let psone = ConsoleProfile::new(MainBoard::Pm41, ConsoleRegion::NorthAmerica);
    let sys = Psx::power_on(
        psone,
        Program::start().image(),
        DiscSet::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    assert_eq!(PsxLinkSeat::new(sys).err(), Some(EventError::Refused));

    // Mixing NTSC and PAL consoles on one cable fails with UnequalClocks (ADR-0040 T5).
    let mixed = Bench::power_on_with(
        vec![
            (seat(ntsc(), Program::start()), 0),
            (seat(pal(), Program::start()), 0),
        ],
        vec![psx_link_cable(VideoStandard::Ntsc, [LEFT, RIGHT])],
        InputRouter::default(),
    );
    assert!(matches!(
        mixed,
        Err(PowerOnError::Cable(0, CableError::UnequalClocks))
    ));

    // Cable clock acceptance and state validation.
    let mut cable = psx_link_cable(VideoStandard::Ntsc, [LEFT, RIGHT]).cable;
    let mut console = seat(ntsc(), Program::start());
    let pal_console = seat(pal(), Program::start());
    let ntsc_clock = SeatClock::new(console.rate(), console.cut(), 0).unwrap();
    let pal_clock = SeatClock::new(pal_console.rate(), pal_console.cut(), 0).unwrap();
    let other_domain = SeatClock::new(console.rate(), Time::ngp(0), 0).unwrap();
    assert!(cable.accepts(&[ntsc_clock, ntsc_clock]));
    assert!(!cable.accepts(&[ntsc_clock]));
    assert!(!cable.accepts(&[pal_clock, pal_clock]));
    assert!(!cable.accepts(&[ntsc_clock, other_domain]));
    assert_eq!(cable.restore(&[1]), Err(StateError::Invalid));

    // TurnBound::Field, bad cuts, and out-of-range wire values are refused.
    assert_eq!(
        console.turn(TurnBound::Field, &mut Host::default()),
        TurnOutcome::Failed(SeatFault::Contract)
    );
    until(&mut console, 5 * NTSC_TICK);
    for bad in [
        Time::psx(4 * NTSC_TICK),
        Time::ngp(5 * NTSC_TICK),
        Time::psx(PsxTimebase::new(PsxTimingProfile::Ntsc).horizon()),
    ] {
        assert_eq!(
            console.turn(TurnBound::Until(bad), &mut Host::default()),
            TurnOutcome::Failed(SeatFault::BadCut)
        );
    }
    deliver(&mut console, 5 * NTSC_TICK, 8);
    assert_eq!(
        console.turn(
            TurnBound::Until(Time::psx(6 * NTSC_TICK)),
            &mut Host::default()
        ),
        TurnOutcome::Failed(SeatFault::Contract)
    );

    // Pad and console device events plus port/console release.
    let mut pad_console = seat(ntsc(), Program::start());
    let press_cross = HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path: DevicePath::port(0),
            input: DeviceInput {
                actions: 1, // cross
                ..DeviceInput::default()
            },
        },
    };
    pad_console.admit(&[press_cross.clone()]).unwrap();
    assert_eq!(pad_console.machine().buttons(0), Some(button::CROSS));
    pad_console.release_port(0).unwrap();
    assert_eq!(pad_console.machine().buttons(0), Some(0));
    assert_eq!(pad_console.release_port(2), Err(EventError::Unsupported));
    assert_eq!(
        pad_console.admit(&[press_cross.clone(), press_cross]),
        Err(EventError::Unsupported)
    );
    pad_console.release_console().unwrap();
}
