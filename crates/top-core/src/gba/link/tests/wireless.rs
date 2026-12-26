// SPDX-License-Identifier: MPL-2.0
//! Two live GBA boards. Only the test driver writes the serial registers.
//! Single-source vectors for commands and ready pins, RFU spec notes 2–6.

use super::*;

const LISTEN: u32 = 0x8000_0000;
const ROOM: [u32; 6] = [0x8000_1234, 2, 3, 0x9900_6600, 5, 6];
const FAST: u16 = 0x5003;
const SLAVE: u16 = 0x5000;
const BEACON_CYCLES: u64 = 1_120_000;

struct Pair(System<GbaLink>);

impl Pair {
    fn new() -> Self {
        let (boot, bios) =
            resolve_gba_firmware(GbaFirmwareSource::Open, GbaEntry::DirectCart, None).unwrap();
        Self(
            System::new_gba_link(GbaLinkConfig {
                instance: NonZeroU64::MIN,
                topology: GbaLinkTopology::Wireless,
                seats: (0..2)
                    .map(|_| fixture_config(SPIN.to_le_bytes().into(), boot, bios.clone()))
                    .collect(),
            })
            .unwrap(),
        )
    }

    fn cycle(&self) -> u64 {
        self.0.gba_link_cut().edge().div_ceil(board::reference(1))
    }

    fn wait(&mut self, cycles: u64) {
        let target = cut(self.cycle() + cycles);
        run(&mut self.0, target);
    }

    fn store(&mut self, i: usize, offset: u32, size: Size, value: u32) {
        let cycle = self.cycle();
        write(&mut self.0, i, cycle, offset, size, value);
        run(&mut self.0, after(cycle));
    }

    fn control(&mut self, i: usize, value: u16) {
        self.store(i, 0x128, Size::Word, u32::from(value));
    }

    fn lines(&self, i: usize) -> u32 {
        read(&self.0, i, 0x128, Size::Word) & 0x84
    }

    fn start(&mut self, i: usize, word: u32, mode: u16) {
        self.store(i, 0x120, Size::Long, word);
        self.control(i, mode | 0x80);
    }

    fn result(&self, i: usize) -> u32 {
        assert_eq!(self.lines(i) & 0x80, 0);
        read(&self.0, i, 0x120, Size::Long)
    }

    fn word(&mut self, i: usize, word: u32) -> u32 {
        self.start(i, word, FAST);
        self.wait(262);
        let got = self.result(i);
        assert_eq!(self.lines(i), 4);
        self.control(i, FAST | 8);
        assert_eq!(self.lines(i), 0);
        self.control(i, FAST);
        assert_eq!(self.lines(i), 0);
        got
    }

    fn request(&mut self, i: usize, cmd: u8, args: &[u32]) {
        let header = 0x9966_0000 | (u32::try_from(args.len()).unwrap() << 8) | u32::from(cmd);
        assert_eq!(self.word(i, header), LISTEN);
        for &arg in args {
            assert_eq!(self.word(i, arg), LISTEN);
        }
    }

    fn command(&mut self, i: usize, cmd: u8, args: &[u32]) -> Vec<u32> {
        self.request(i, cmd, args);
        let header = self.word(i, LISTEN);
        assert_eq!(header & !0xff00, 0x9966_0080 | u32::from(cmd));
        (0..header.to_le_bytes()[1])
            .map(|_| self.word(i, LISTEN))
            .collect()
    }

    fn ack(&mut self, i: usize, cmd: u8, args: &[u32]) {
        assert!(self.command(i, cmd, args).is_empty());
    }

    fn reset(&mut self, i: usize) {
        for rcnt in [0x8000, 0x80a0, 0x80a2, 0x80a0, 0] {
            self.store(i, 0x134, Size::Word, rcnt);
        }
        self.control(i, 0x5001);
    }

    fn identify(&mut self, i: usize) {
        self.reset(i);
        // Initial filler and complement progression from RFU spec note 1.
        for (send, expected) in [
            (0x7fff_494e, 0),
            (0xffff_494e, 0x494e_b6b1),
            (0xb6b1_494e, 0x494e_b6b1),
            (0xb6b1_544e, 0x544e_b6b1),
            (0xabb1_544e, 0x544e_abb1),
            (0xabb1_4e45, 0x4e45_abb1),
            (0xb1ba_4e45, 0x4e45_b1ba),
            (0xb1ba_4f44, 0x4f44_b1ba),
            (0xb0bb_4f44, 0x4f44_b0bb),
            (0xb0bb_8001, 0x8001_b0bb),
        ] {
            self.start(i, send, 0x5001);
            self.wait(2053);
            assert_eq!(self.lines(i) & 0x80, 0x80);
            self.wait(1);
            assert_eq!(self.result(i), expected);
        }
        self.ack(i, 0x10, &[]);
    }

    fn connect(&mut self, host: usize) {
        let client = host ^ 1;
        self.identify(host);
        self.identify(client);
        self.ack(host, 0x17, &[0x003c_0420]);
        self.ack(host, 0x16, &ROOM);
        self.ack(client, 0x1c, &[]);
        assert!(self.command(client, 0x1d, &[]).is_empty());
        self.ack(host, 0x19, &[]);
        self.wait(50_000);
        let rooms = self.command(client, 0x1d, &[]);
        assert_eq!(&rooms[1..], &ROOM);
        assert!((1..=0xffff).contains(&rooms[0]));
        assert_eq!(self.command(client, 0x1e, &[]), rooms);
        self.ack(client, 0x1f, &rooms[..1]);
        assert_eq!(self.command(client, 0x20, &[]), [0x0100_0000]);
        self.wait(BEACON_CYCLES);
        let joined = self.command(client, 0x20, &[]);
        assert_eq!(joined.len(), 1);
        assert!((1..=0xffff).contains(&joined[0]));
        assert_ne!(joined[0], rooms[0]);
        assert_eq!(self.command(host, 0x1a, &[]), joined);
        assert_eq!(self.command(client, 0x21, &[]), joined);
        assert_eq!(self.command(host, 0x1b, &[]), joined);
        assert_eq!(self.command(host, 0x14, &[]), [0xff, joined[0]]);
        assert_eq!(self.command(host, 0x13, &[]), [0x0100_0000 | rooms[0]]);
        assert_eq!(self.command(client, 0x13, &[]), [0x0501_0000 | joined[0]]);
        for i in 0..2 {
            assert_eq!(self.command(i, 0x11, &[]), [0xff]);
        }
    }

    fn event(&mut self, i: usize, cmd: u32) {
        assert_eq!(self.result(i), 0x9966_0000 | cmd);
        self.control(i, SLAVE | 8);
        assert_eq!(self.lines(i), 4);
        self.control(i, SLAVE);
        assert_eq!(self.lines(i), 0);
        self.start(i, 0x9966_0080 | cmd, SLAVE);
        self.wait(260);
        assert_eq!(self.result(i), LISTEN);
        self.control(i, FAST);
    }
}

#[test]
fn rfu_detection_reset_sleep_and_independent_pins() {
    let mut p = Pair::new();
    p.reset(0);
    p.start(0, 0x9966_0010, FAST);
    p.wait(262);
    assert_eq!(p.result(0), 0);
    assert_eq!(read(&p.0, 1, 0x202, Size::Word) & 0x80, 0);
    p.identify(0);
    assert_eq!(read(&p.0, 0, 0x202, Size::Word) & 0x80, 0x80);
    assert_eq!(p.command(0, 0x12, &[]), [8_585_495]);
    p.ack(0, 0x19, &[]);
    p.ack(0, 0x10, &[]);
    assert_eq!(p.command(0, 0x13, &[]), [0]);
    p.ack(0, 0x3d, &[]);
    p.start(0, 0x9966_0010, FAST);
    p.wait(262);
    assert_eq!(p.result(0), u32::MAX);
    p.identify(0);
    assert_eq!(p.command(0, 0x11, &[]), [0]);
}

#[test]
fn rfu_rejects_bad_state_bad_opcode_and_oversize_packets() {
    let mut p = Pair::new();
    p.identify(1);
    for (cmd, args, code) in [
        (0x1d, &[][..], 1),
        (0x7f, &[], 2),
        (0x16, &[1, 2], 0),
        (0x17, &[0x0080_0000], 0),
        (0x24, &[0x9966_0019; 24], 0),
    ] {
        p.request(1, cmd, args);
        assert_eq!(p.word(1, LISTEN), 0x9966_01ee);
        assert_eq!(p.word(1, LISTEN), code);
    }
    assert_eq!(p.command(1, 0x13, &[]), [0]);
}

#[test]
fn rfu_discovery_client_staging_partial_packets_and_disconnect() {
    let mut p = Pair::new();
    p.connect(1);
    p.ack(0, 0x24, &[0x400, 0xaaaa_aaaa]);
    p.ack(0, 0x24, &[0x300, 0x1122_3344]);
    assert!(p.command(1, 0x26, &[]).is_empty());
    p.ack(1, 0x24, &[5, 0x89ab_cdef, 0x1234_5678]);
    p.wait(55_000);
    assert_eq!(p.command(0, 0x26, &[]), [5, 0x89ab_cdef, 0x78]);
    assert_eq!(p.command(1, 0x26, &[]), [0x300, 0x0022_3344]);
    for i in 0..2 {
        assert!(p.command(i, 0x26, &[]).is_empty());
    }
    // The later socket disconnects the earlier one. The final parameter
    // starts SC on that edge. Two cycles have gone to the ready handshake.
    p.ack(0, 0x27, &[]);
    p.start(0, LISTEN, SLAVE);
    p.request(1, 0x30, &[1]);
    p.wait(253);
    assert_eq!(p.lines(0) & 0x80, 0x80);
    p.wait(1);
    assert_eq!(p.result(0), 0x9966_0029);
    assert_eq!(p.word(1, LISTEN), 0x9966_00b0);
    p.event(0, 0x29);
    assert_eq!(p.command(0, 0x13, &[]), [0]);
    assert_eq!(p.command(1, 0x11, &[]), [0]);
}

#[test]
fn rfu_wait_times_out_on_the_adapter_clock() {
    let mut p = Pair::new();
    p.identify(0);
    p.ack(0, 0x17, &[1]);
    p.ack(0, 0x27, &[]);
    p.store(0, 0x202, Size::Word, 0x80);
    p.start(0, LISTEN, SLAVE);
    p.wait(270_000);
    assert_eq!(p.lines(0) & 0x80, 0x80);
    assert_eq!(read(&p.0, 0, 0x202, Size::Word) & 0x80, 0);
    p.wait(11_000);
    assert_eq!(read(&p.0, 0, 0x202, Size::Word) & 0x80, 0x80);
    p.event(0, 0x27);
    assert_eq!(p.command(0, 0x13, &[]), [0]);
}

#[test]
fn rfu_savestates_replay_in_flight_data_and_reverse_clock() {
    let mut p = Pair::new();
    p.connect(0);
    p.ack(1, 0x25, &[0x400, 0x9988_7766]);
    p.start(1, LISTEN, SLAVE);
    p.ack(0, 0x25, &[4, 0x1122_3344]);
    p.start(0, LISTEN, SLAVE);
    let at = p.0.machine().wireless.as_ref().unwrap().next();
    run(&mut p.0, GbaCut::new(at + board::reference(90)));
    assert_eq!(p.lines(1) & 0x80, 0x80);
    let mid = positional(&p.0);
    let mut file_tools = p.0.gba_link_file_tools().unwrap();
    let mut bytes = vec![0; file_tools.bound];
    let len = p.0.save_gba_link_file(&mut bytes, &mut file_tools).unwrap();
    let mut slot = p.0.gba_link_slot();
    p.0.save_gba_link_slot(&mut slot).unwrap();

    let end = GbaCut::new(at + board::reference(7000));
    run(&mut p.0, end);
    let expected = positional(&p.0);
    p.0.load_gba_link_slot(&mut slot).unwrap();
    assert_eq!(positional(&p.0), mid);
    step_to::<true>(&mut p.0, end, &mut ());
    assert_eq!(positional(&p.0), expected);
    p.0.load_gba_link_file(&bytes[..len], &mut file_tools)
        .unwrap();
    assert_eq!(positional(&p.0), mid);
    run(&mut p.0, end);
    assert_eq!(positional(&p.0), expected);
    let mut scratch = p.0.gba_link_scratch();
    p.0.load_gba_link_positional(&mid, &mut scratch).unwrap();
    run(&mut p.0, end);
    assert_eq!(positional(&p.0), expected);
    p.event(0, 0x28);
    p.event(1, 0x28);
    assert_eq!(p.command(0, 0x26, &[]), [0x400, 0x9988_7766]);
    assert_eq!(p.command(1, 0x26, &[]), [4, 0x1122_3344]);
}

#[test]
fn rfu_rejects_stale_room_and_console_reset_cancels_partial_command() {
    let mut p = Pair::new();
    p.identify(0);
    p.identify(1);
    p.ack(0, 0x19, &[]);
    let id = p.command(0, 0x13, &[])[0] & 0xffff;
    p.ack(0, 0x1b, &[]);
    p.ack(1, 0x1f, &[id]);
    assert_eq!(p.command(1, 0x21, &[]), [0x01ff_0000]);
    assert_eq!(p.command(1, 0x13, &[]), [0]);
    assert_eq!(p.word(0, 0x9966_0616), LISTEN);
    p.start(0, ROOM[0], FAST);
    let at = cut(p.cycle() + 60);
    p.0.queue_gba_link_input(GbaInputEvent {
        at,
        seat: SeatId(0),
        seq: 0,
        input: crate::gba::GbaInput::Reset,
    })
    .unwrap();
    p.wait(270);
    p.control(0, FAST);
    p.start(0, 0x9966_0010, FAST);
    p.wait(262);
    assert_eq!(p.result(0), 0);
    assert_eq!(p.command(1, 0x13, &[]), [0]);
}

#[test]
fn rfu_maximum_sends_retransmit_and_disconnect_wake() {
    let mut p = Pair::new();
    p.connect(0);
    let mut data = [u32::MAX; 23];
    data[0] = 87;
    p.ack(1, 0x24, &[0x1000, 1, 2, 3, 4]);
    p.ack(0, 0x24, &data);
    p.wait(55_000);
    data[22] = 0x00ff_ffff;
    assert_eq!(p.command(0, 0x26, &[]), [0x1000, 1, 2, 3, 4]);
    assert_eq!(p.command(1, 0x26, &[]), data);
    p.ack(0, 0x37, &[]);
    p.start(0, LISTEN, SLAVE);
    p.wait(55_000);
    p.event(0, 0x28);
    assert_eq!(p.command(1, 0x26, &[]), data);
    p.ack(1, 0x27, &[]);
    p.start(1, LISTEN, SLAVE);
    p.ack(0, 0x30, &[1]);
    p.wait(500);
    p.event(1, 0x29);
    assert_eq!(p.command(1, 0x13, &[]), [0]);
}
