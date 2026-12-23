// SPDX-License-Identifier: MPL-2.0
use top_bus::{CycleKind, CycleReq, CycleStatus, Device, LineSink, Response, Size, Target};
use top_io::{
    Accessory, Attachment, Config, Event, GunInput, GunTiming, Identity, Io, PadTiming, PortId,
    Socket, TimeoutOrigin, buttons::*,
};
use top_state::{Pod, Put, Stateful};
use top_time::Time;

#[derive(Default, Debug, PartialEq, Eq)]
struct Lines(Vec<(u64, u16, u8)>);

impl LineSink for Lines {
    fn drive(&mut self, line: u16, level: u8, at: Time) {
        self.0.push((at.edge, line, level));
    }
}

#[derive(Default, PartialEq, Eq, Debug)]
struct Bytes(Vec<u8>);
impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn config() -> Config {
    Config {
        identity: Identity {
            overseas: true,
            pal: false,
            revision: 0,
            disk_present: false,
        },
        hl: 40,
        port_lines: [Some(41), Some(42), Some(43)],
        pullup: [[0; 7]; 3],
        pad: PadTiming {
            origin: TimeoutOrigin::EveryEdge,
            timeout: 168_000,
            mux: 30,
            released_th: 630,
            count_released_th: true,
        },
        gun: GunTiming {
            transport: 11,
            width: 37,
            short_reset: 350,
            long_reset: 1600,
            menacer_lead: 7,
        },
        mouse_ack: top_io::MOUSE_ACK_BLASTEM,
        tap_start: 336,
        tap_ack: 336,
        tap_end: 120,
        nibble_ready: 44,
        keyboard_ack: 60,
        ps2_half: 6_000,
        uart_phase: 0,
        effect_ticks: 3,
    }
}

struct Rig {
    io: Io,
    lines: Lines,
}

const A: u8 = 3;
const B: u8 = 5;
const C: u8 = 7;
const CTRL_A: u8 = 9;
const CTRL_B: u8 = 11;
const TX_A: u8 = 15;
const RX_A: u8 = 17;
const SERIAL_A: u8 = 19;

fn request(offset: u8, size: Size, kind: CycleKind, data: u32) -> CycleReq {
    CycleReq {
        addr: 0xa1_0000 + u32::from(offset),
        kind,
        size,
        data,
        ..CycleReq::default()
    }
}

impl Rig {
    fn new() -> Self {
        Self {
            io: Io::power_on(config(), 0),
            lines: Lines::default(),
        }
    }

    fn attach(&mut self, port: PortId, kind: Accessory, at: u64) {
        self.event(port, Event::Attach(Attachment::single(kind, 0)), at);
    }

    fn event(&mut self, port: PortId, event: Event, at: u64) {
        assert!(self.io.event(port, event, at, &mut self.lines));
    }

    fn write_bus(&mut self, offset: u8, size: Size, value: u32, at: u64) {
        let req = request(offset, size, CycleKind::Write, value);
        self.io.change(&req, Time::md(at), &mut self.lines);
    }

    fn w(&mut self, offset: u8, value: u8, at: u64) {
        self.write_bus(offset, Size::Byte, u32::from(value), at);
    }

    fn read_bus(&mut self, offset: u8, size: Size, at: u64) -> (u32, CycleStatus) {
        let req = request(offset, size, CycleKind::Read, 0);
        self.advance(at);
        let sample = self.io.sample(&req, Time::md(at));
        self.io.change(&req, Time::md(at), &mut self.lines);
        sample
    }

    fn r(&mut self, offset: u8, at: u64) -> u8 {
        let (data, status) = self.read_bus(offset, Size::Byte, at);
        assert_eq!(status, CycleStatus::Ok);
        u8::try_from(data).unwrap()
    }

    fn advance(&mut self, at: u64) {
        self.io.advance(Time::md(at), &mut self.lines);
    }

    fn beam(&mut self, x: u16, y: u16, at: u64) {
        self.io.beam(x, y, at, &mut self.lines);
    }

    fn hl(&self) -> Vec<(u64, u8)> {
        self.lines
            .0
            .iter()
            .filter_map(|&(at, id, level)| (id == 40).then_some((at, level)))
            .collect()
    }
}

#[test]
fn register_map_and_bus_lanes_cm_fc1004_baseline() {
    let mut r = Rig::new();
    let expected = [
        0xa0, 0x7f, 0x7f, 0x7f, 0, 0, 0, 0xff, 0, 0, 0xff, 0, 0, 0xff, 0, 0,
    ];
    for (offset, byte) in (0..32).step_by(2).zip(expected) {
        assert_eq!(r.r(offset, 0), byte);
        assert_eq!(r.r(offset + 1, 0), byte);
        assert_eq!(
            r.read_bus(offset, Size::Word, 0),
            (u32::from(u16::from_be_bytes([byte; 2])), CycleStatus::Ok)
        );
    }
    let req = request(A, Size::Byte, CycleKind::Write, 0x12);
    assert_eq!(
        r.io.respond(&req, Time::md(10)),
        Response::Timed {
            effect: Time::md(13),
            ready: Time::md(13)
        }
    );
    r.w(A - 1, 0x89, 1);
    assert_eq!(r.r(A, 2), 0x7f);
    r.write_bus(A - 1, Size::Word, 0x12a5, 2);
    assert_eq!(r.r(A, 2), 0x7f);
    assert_eq!(r.r(A, 3), 0xff);
    r.w(CTRL_A, 0x7f, 3);
    assert_eq!(r.r(A, 4), 0xa5);
    assert_eq!(r.r(B, 4), 0x7f);
    assert_eq!(r.r(C, 4), 0x7f);
    r.w(1, 0xff, 4);
    r.write_bus(33, Size::Byte, 0, 4);
    assert_eq!(r.r(1, 5), 0xa0);
    for offset in 32..=255 {
        assert_eq!(r.read_bus(offset, Size::Byte, 5), (0, CycleStatus::OpenBus));
    }
    assert_eq!(r.read_bus(A, Size::Word, 5), (0, CycleStatus::OpenBus));
    assert_eq!(r.read_bus(A - 1, Size::Long, 5), (0, CycleStatus::OpenBus));
    for index in [0, 1, 2] {
        let reg = 15 + index * 6;
        let value = 0x84 + index;
        let at = 6 + 2 * u64::from(index);
        r.w(reg, value, at);
        r.w(reg + 2, 0xff, at);
        r.w(reg + 4, 0xc7, at);
        assert_eq!(r.r(reg, at + 1), value);
        assert_eq!(r.r(reg + 2, at + 1), 0);
        assert_eq!(r.r(reg + 4, at + 1), 0xc1);
    }
}

#[test]
fn version_straps_and_disk_detect() {
    for (overseas, pal, base) in [
        (false, false, 0x20),
        (true, false, 0xa0),
        (false, true, 0x60),
        (true, true, 0xe0),
    ] {
        for revision in 0..=15 {
            let cfg = Config {
                identity: Identity {
                    overseas,
                    pal,
                    revision,
                    disk_present: false,
                },
                ..config()
            };
            let mut r = Rig {
                io: Io::power_on(cfg, 0),
                lines: Lines::default(),
            };
            assert_eq!(r.r(1, 0), base | revision);
            r.event(PortId::One, Event::DiskDetect(true), 4);
            assert_eq!(r.r(1, 4), base | revision);
            assert_eq!(r.r(1, 5), (base ^ 0x20) | revision);
        }
    }
}

#[test]
fn control_data_and_per_pin_pullup_obey_pre_edge_read() {
    let cfg = Config {
        pullup: [[4, 5, 6, 7, 8, 9, 10], [0; 7], [0; 7]],
        ..config()
    };
    let mut r = Rig {
        io: Io::power_on(cfg, 0),
        lines: Lines::default(),
    };
    r.w(A, 0x80, 1);
    assert_eq!(r.r(A, 2), 0xff);
    r.event(
        PortId::One,
        Event::ExternalLines {
            mask: 0x7f,
            high: 0x7f,
        },
        2,
    );
    r.w(CTRL_A, 0xff, 3);
    assert_eq!(r.r(CTRL_A, 3), 0);
    assert_eq!(r.r(A, 3), 0xff);
    assert_eq!(r.r(A, 4), 0x80); // Output has logical priority under contention.
    r.event(PortId::One, Event::ExternalLines { mask: 0, high: 0 }, 5);
    r.w(CTRL_A, 0x80, 6);
    assert_eq!(r.r(A, 10), 0x80);
    for (at, expected) in (11..=17).zip([0x81, 0x83, 0x87, 0x8f, 0x9f, 0xbf, 0xff]) {
        assert_eq!(r.r(A, at), expected);
    }
    assert_eq!(r.hl(), [(3, 0), (16, 1)]);
}

#[test]
fn hl_wired_or_levels_and_uart_ready_clear_once_fc_single_source() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::ExternalLines {
            mask: 0x40,
            high: 0,
        },
        1,
    );
    r.w(CTRL_A, 0x80, 2);
    r.w(CTRL_B, 0xc0, 3);
    r.w(B, 0, 4);
    r.w(SERIAL_A, 0x28, 5);
    r.event(
        PortId::One,
        Event::Receive {
            data: 0xee,
            error: true,
        },
        6,
    );
    r.w(CTRL_A, 0, 7);
    r.w(B, 0x40, 8);
    assert_eq!(r.r(SERIAL_A, 9), 0x2e);
    assert_eq!(
        r.read_bus(RX_A - 1, Size::Word, 10),
        (0xeeee, CycleStatus::Ok)
    );
    assert_eq!(r.r(SERIAL_A, 10), 0x2e);
    assert_eq!(r.r(SERIAL_A, 11), 0x28);
    assert_eq!(r.r(RX_A, 12), 0xee);
    r.event(
        PortId::One,
        Event::Receive {
            data: 4,
            error: false,
        },
        13,
    );
    r.w(SERIAL_A, 0, 14);
    r.event(
        PortId::One,
        Event::Receive {
            data: 1,
            error: true,
        },
        15,
    );
    assert_eq!(r.r(SERIAL_A, 16), 2);
    assert_eq!(r.r(RX_A, 17), 4);
    assert_eq!(r.hl(), [(2, 0), (10, 1), (13, 0), (14, 1)]);
}

#[test]
fn uart_all_rates_both_regions_fc_single_source() {
    for (pal, periods) in [
        (false, [33_600, 67_200, 134_400, 537_600]),
        (true, [33_264, 66_528, 133_056, 532_224]),
    ] {
        for (bps, period) in [0, 0x40, 0x80, 0xc0].into_iter().zip(periods) {
            let mut cfg = config();
            cfg.identity.pal = pal;
            cfg.uart_phase = 19;
            let mut r = Rig {
                io: Io::power_on(cfg, 0),
                lines: Lines::default(),
            };
            r.w(SERIAL_A, bps | 0x10, 29);
            r.w(TX_A, 0x96, 31);
            let start = period + 19;
            assert_eq!(r.io.next_output_change(), Time::md(start));
            assert_eq!(r.r(SERIAL_A, start) & 1, 1);
            assert_eq!(r.r(A, start) & 0x10, 0x10);
            assert_eq!(r.r(SERIAL_A, start + 1) & 1, 0);
            r.w(TX_A, 0x01, start + 1);
            for (i, level) in (0..).zip([
                0, 0, 1, 1, 0, 1, 0, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 1,
            ]) {
                assert_eq!(r.r(A, start + period * i + 2) >> 4 & 1, level, "bit {i}");
            }
            assert_eq!(r.r(SERIAL_A, start + 21 * period) & 1, 0);
            assert_eq!(r.io.next_output_change(), Time::md(u64::MAX));
        }
    }
}

#[test]
fn uart_direction_overrides_and_busy_without_sout() {
    let mut r = Rig::new();
    r.w(A, 0x20, 1);
    r.w(CTRL_A, 0x30, 1);
    r.event(
        PortId::One,
        Event::ExternalLines {
            mask: 0x20,
            high: 0,
        },
        2,
    );
    assert_eq!(r.r(A, 3) & 0x30, 0x20);
    r.w(SERIAL_A, 0x30, 4);
    assert_eq!(r.r(A, 5) & 0x30, 0x10);
    r.w(SERIAL_A, 0, 6);
    r.w(TX_A, 0xff, 6);
    assert_eq!(r.r(SERIAL_A, 7), 1);
    assert_eq!(r.r(SERIAL_A, 33_601), 0);
    assert_eq!(r.r(A, 33_602) & 0x30, 0x20);
}

#[test]
fn three_button_and_master_system_rows() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Pad3, 1);
    for (row, pressed) in [
        UP | DOWN | LEFT | RIGHT | top_io::buttons::A | pad_c(),
        START | pad_b(),
        0,
    ]
    .into_iter()
    .enumerate()
    {
        let at = 100 * u64::try_from(row).unwrap() + 100;
        r.event(PortId::One, Event::Pad(pressed), at);
        r.w(CTRL_A, 0x40, at);
        r.w(A, 0x40, at);
        let high = match row {
            0 => 0x10,
            1 => 0x2f,
            _ => 0x3f,
        };
        let low = match row {
            0 => 0x20,
            1 => 0x13,
            _ => 0x33,
        };
        assert_eq!(r.r(A, at + 1) & 0x3f, high);
        r.w(A, 0, at + 3);
        assert_eq!(r.r(A, at + 33) & 0x3f, high);
        assert_eq!(r.r(A, at + 34) & 0x3f, low);
        r.w(A, 0x40, at + 40);
        r.advance(at + 71);
    }
    r.attach(PortId::One, Accessory::SmsPad, 500);
    r.event(PortId::One, Event::Pad(UP | pad_b() | pad_c()), 501);
    assert_eq!(r.r(A, 502) & 0x3f, 0x0e);
    r.w(A, 0, 503);
    assert_eq!(r.r(A, 550) & 0x3f, 0x0e);
}

// Register names A–C are separate from these pad-button bits.
const fn pad_b() -> u16 {
    top_io::buttons::B
}
const fn pad_c() -> u16 {
    top_io::buttons::C
}

#[test]
fn six_button_each_phase_mode_saturation_and_timeout() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Pad6, 1);
    let keys = UP | RIGHT | pad_b() | START | MODE | Y;
    r.event(PortId::One, Event::Pad(keys), 2);
    r.w(CTRL_A, 0x40, 2);
    let phases = [
        0x26, 0x12, 0x26, 0x12, 0x26, 0x10, 0x25, 0x1f, 0x26, 0x12, 0x26, 0x12,
    ];
    for (phase, expected) in (0..).zip(phases) {
        let at = 100 + phase * 100;
        r.w(A, if phase % 2 == 0 { 64 } else { 0 }, at);
        assert_eq!(r.r(A, at + 40) & 63, expected, "phase {phase}");
        assert_eq!(r.r(A, at + 41) & 63, expected);
    }
    assert_eq!(r.r(A, 169_201) & 63, 0x12);
    r.event(
        PortId::One,
        Event::Attach(Attachment::single(Accessory::Pad6, MODE)),
        170_000,
    );
    r.event(PortId::One, Event::Pad(0), 170_001);
    for phase in 0..12 {
        let at = 170_100 + phase * 100;
        r.w(A, if phase % 2 == 0 { 64 } else { 0 }, at);
        assert_eq!(r.r(A, at + 40) & 63, if phase % 2 == 0 { 63 } else { 51 });
    }
}

#[test]
fn pad_timeout_profiles_and_slow_release_count_edges_without_reads() {
    for (origin, expiry) in [
        (TimeoutOrigin::FirstRise, 1200),
        (TimeoutOrigin::EveryRise, 1400),
        (TimeoutOrigin::EveryEdge, 1500),
    ] {
        let cfg = Config {
            pad: PadTiming {
                origin,
                timeout: 1000,
                mux: 0,
                released_th: 50,
                count_released_th: true,
            },
            ..config()
        };
        let mut r = Rig {
            io: Io::power_on(cfg, 0),
            lines: Lines::default(),
        };
        r.attach(PortId::One, Accessory::Pad6, 1);
        r.w(CTRL_A, 0x40, 2);
        for (at, value) in [(100, 0), (200, 64), (300, 0), (400, 64), (500, 0)] {
            r.w(A, value, at);
        }
        assert_eq!(r.r(A, expiry) & 15, 0);
        assert_eq!(r.r(A, expiry + 1) & 15, 3);
    }
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Pad6, 1);
    r.w(CTRL_A, 64, 3);
    r.w(A, 0, 100);
    r.w(CTRL_A, 0, 200);
    assert_eq!(r.r(A, 830) & 63, 0x33);
    assert_eq!(r.r(A, 860) & 63, 0x33);
    assert_eq!(r.r(A, 861) & 63, 0x3f);
    r.w(CTRL_A, 64, 880);
    r.w(A, 64, 920);
    r.w(A, 0, 960);
    assert_eq!(r.r(A, 991) & 15, 0);
}

// crates/top-io/src/lib.rs six-button divergences, GX comparator (single-source). The same
// rule applies to a pad on Port 1 and to an EA 4-Way Play socket.
#[test]
fn floating_th_settles_without_counting_or_rearming() {
    let mut cfg = config();
    cfg.pad = PadTiming {
        origin: TimeoutOrigin::EveryEdge,
        timeout: 1000,
        mux: 0,
        released_th: 50,
        count_released_th: false,
    };
    for ea in [false, true] {
        let mut r = Rig {
            io: Io::power_on(cfg, 0),
            lines: Lines::default(),
        };
        if ea {
            let sockets = Some([Socket::Pad6, Socket::Empty, Socket::Empty, Socket::Empty]);
            r.event(
                PortId::One,
                Event::EaAttach {
                    sockets,
                    held: [0; 4],
                },
                1,
            );
            r.w(CTRL_B, 0x7f, 2);
            r.w(B, 0x0c, 2);
        } else {
            r.attach(PortId::One, Accessory::Pad6, 1);
        }
        r.w(CTRL_A, 64, 2);
        for (at, value) in [(100, 0), (200, 64), (300, 0), (400, 64), (500, 0)] {
            r.w(A, value, at);
        }
        r.w(CTRL_A, 0, 600);
        assert_eq!(r.r(A, 650) & 63, 0x30, "{ea}"); // Two rises, TH still low.
        assert_eq!(r.r(A, 651) & 63, 0x3f, "{ea}"); // High mux again.
        // The fall at 500 owns the timeout.
        assert_eq!(r.io.next_output_change(), Time::md(1500), "{ea}");
        r.w(CTRL_A, 64, 700);
        assert_eq!(r.r(A, 701) & 15, 0, "{ea}"); // Still two rises, ID row.
        r.w(A, 64, 710);
        r.w(A, 0, 720);
        assert_eq!(r.r(A, 721) & 15, 15, "{ea}"); // Driven rise advanced to trailer.
    }
}

fn nibble_start(r: &mut Rig, port_data: u8, at: u64) {
    r.w(port_data, 0x60, at);
    r.w(port_data + 6, 0x60, at);
    r.w(port_data, 0x20, at + 100);
}

fn nibble_step(r: &mut Rig, reg: u8, at: u64, high: bool, wait: u64) -> u8 {
    let tl = if high { 0x10 } else { 0 };
    r.w(reg, tl << 1, at);
    assert_ne!(r.r(reg, at + wait) & 0x10, tl, "at ACK boundary");
    let data = r.r(reg, at + wait + 1);
    assert_eq!(data & 0x10, tl);
    data & 15
}

#[test]
fn mouse_all_packet_rows_regional_buttons_motion_and_poll_density_single_source() {
    for kind in [Accessory::SegaMouse, Accessory::MegaMouse] {
        for dense in [false, true] {
            let mut r = Rig::new();
            r.attach(PortId::One, kind, 1);
            assert_eq!(r.r(A, 44) & 0x1f, 0);
            assert_eq!(r.r(A, 46) & 0x1f, 16);
            r.event(
                PortId::One,
                Event::Mouse {
                    socket: 0,
                    dx: -1,
                    dy: 256,
                    buttons: 15,
                },
                49,
            );
            nibble_start(&mut r, A, 50);
            assert_eq!(r.r(A, 151) & 0x1f, 0x1b);
            let buttons = if kind == Accessory::MegaMouse { 15 } else { 3 };
            let rows = [15, 15, 9, buttons, 15, 15, 0, 0];
            let delays = [2352, 2520, 2016, 2772, 2184, 2016, 2352, 2016];
            for (index, (expected, wait)) in (0_u64..).zip(rows.into_iter().zip(delays)) {
                let at = 300 + index * 3000;
                let tr = u8::try_from(index & 1).unwrap() << 5;
                r.w(A, tr, at);
                if dense {
                    for poll in (at + 1..at + wait).step_by(19) {
                        assert_eq!(r.r(A, poll) & 0x10, (tr >> 1) ^ 0x10);
                    }
                }
                assert_eq!(r.r(A, at + wait) & 0x10, (tr >> 1) ^ 0x10);
                assert_eq!(r.r(A, at + wait + 1) & 0x1f, (tr >> 1) | expected);
                if index == 2 {
                    r.event(
                        PortId::One,
                        Event::Mouse {
                            socket: 0,
                            dx: 17,
                            dy: -1,
                            buttons: 15,
                        },
                        at + wait + 2,
                    );
                }
            }
            r.w(A, 0x60, 25_000);
            r.w(A, 0x20, 26_000);
            let motion = [15, 15, 2, buttons, 1, 1, 15, 15];
            for (idx, (expected, wait)) in (0_u64..).zip(motion.into_iter().zip(delays)) {
                assert_eq!(
                    nibble_step(&mut r, A, 27_000 + idx * 3000, idx & 1 != 0, wait),
                    expected
                );
            }
            r.w(A, 0x40, 52_000);
            assert_eq!(r.r(A, 52_001) & 0x1f, 0);
            r.w(A, 0x60, 52_002);
            assert_eq!(r.r(A, 52_046) & 0x1f, 0);
            assert_eq!(r.r(A, 52_047) & 0x1f, 16);
        }
    }
}

#[test]
fn team_player_mixed_and_dual_tap_all_type_payload_rows() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::Attach(Attachment {
            kind: Accessory::TeamPlayer,
            held: 0,
            sockets: [Socket::Pad3, Socket::Empty, Socket::Pad6, Socket::MegaMouse],
            socket_held: [DOWN | START, 0, UP | RIGHT | Y | pad_c(), 0],
        }),
        1,
    );
    r.attach(PortId::Two, Accessory::TeamPlayer, 1);
    assert_eq!(r.r(A, 44) & 0x1f, 3);
    assert_eq!(r.r(A, 46) & 0x1f, 0x13);
    r.event(
        PortId::One,
        Event::Mouse {
            socket: 3,
            dx: -257,
            dy: -20,
            buttons: 10,
        },
        50,
    );
    // Both starts are at the same tick, on distinct ports.
    for reg in [A, B] {
        r.w(reg, 0x60, 51);
        r.w(reg + 6, 0x60, 51);
    }
    r.w(A, 0x20, 151);
    r.w(B, 0x20, 151);
    assert_eq!(r.r(A, 487) & 15, 3);
    assert_eq!(r.r(A, 488) & 15, 15);
    assert_eq!(r.r(B, 488) & 15, 15);
    let rows = [0, 0, 0, 15, 1, 2, 13, 7, 6, 13, 13, 7, 10, 15, 15, 14, 12];
    for (idx, expected) in (0_u64..).zip(rows) {
        assert_eq!(
            nibble_step(&mut r, A, 700 + idx * 500, idx & 1 != 0, 336),
            expected
        );
    }
    assert_eq!(r.r(B, 9200) & 0x1f, 31);
    for (idx, expected) in (0_u64..).zip([0, 0, 15, 15, 15, 15]) {
        assert_eq!(
            nibble_step(&mut r, B, 9500 + idx * 500, idx & 1 != 0, 336),
            expected
        );
    }
    r.w(A, 0x60, 13_000);
    assert_eq!(r.r(A, 13_120) & 0x1f, 3);
    assert_eq!(r.r(A, 13_121) & 0x1f, 0x13);
    r.w(A, 0x20, 13_500);
    assert_eq!(r.r(A, 13_837) & 15, 15);
}

#[test]
fn team_player_max_packet_with_four_mice() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::Attach(Attachment {
            kind: Accessory::TeamPlayer,
            held: 0,
            sockets: [Socket::SegaMouse; 4],
            socket_held: [0; 4],
        }),
        1,
    );
    for socket in 0..4 {
        r.event(
            PortId::One,
            Event::Mouse {
                socket,
                dx: i32::from(socket) + 1,
                dy: 0,
                buttons: 0,
            },
            48,
        );
    }
    nibble_start(&mut r, A, 50);
    let expected = [0, 0, 2, 2, 2, 2]
        .into_iter()
        .chain((1..=4).flat_map(|slot| [0, 0, 0, slot, 0, 0]));
    for (idx, nibble) in (0_u64..).zip(expected) {
        assert_eq!(
            nibble_step(&mut r, A, 700 + idx * 500, idx & 1 != 0, 336),
            nibble
        );
    }
}

#[test]
fn ea_select_id_and_shared_th_single_source() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::EaAttach {
            sockets: Some([Socket::Pad3, Socket::Pad6, Socket::Empty, Socket::Pad6]),
            held: [LEFT, UP | X, 0, RIGHT | Y],
        },
        1,
    );
    r.w(CTRL_A, 0x40, 2);
    r.w(CTRL_B, 0x7f, 2);
    r.w(A, 0x40, 2);
    for (i, (select, expected)) in (0_u64..).zip([
        (0x0c, 59),
        (0x1c, 62),
        (0x2c, 63),
        (0x3c, 55),
        (0x7c, 60),
        (0x6c, 63),
    ]) {
        r.w(B, select, 4 + i * 2);
        assert_eq!(r.r(A, 5 + i * 2) & 63, expected);
    }
    for i in 0..6 {
        r.w(A, if i % 2 == 0 { 0 } else { 64 }, 100 + 100 * i);
    }
    r.w(B, 0x1c, 700);
    assert_eq!(r.r(A, 701) & 63, 59);
    r.w(B, 0x3c, 702);
    assert_eq!(r.r(A, 703) & 63, 61);
    r.event(
        PortId::One,
        Event::EaPad {
            socket: 3,
            pressed: Z,
        },
        704,
    );
    assert_eq!(r.r(A, 705) & 63, 62);
}

// ADR-0005 routes EA input through `Event` (reference 160 F5). Each event drives the
// pins at its own tick, and an unusable socket is refused.
#[test]
fn ea_events_drive_pins_at_their_tick_and_refuse_unusable_sockets() {
    let mut r = Rig::new();
    r.w(CTRL_A, 0x40, 1);
    r.w(CTRL_B, 0x7f, 1);
    r.w(A, 0x40, 1);
    r.w(B, 0x0c, 1);
    assert_eq!(r.r(A, 2) & 63, 63);
    r.event(
        PortId::One,
        Event::EaAttach {
            sockets: Some([Socket::Pad3, Socket::Empty, Socket::Empty, Socket::Empty]),
            held: [LEFT, 0, 0, 0],
        },
        3,
    );
    assert_eq!(r.r(A, 4) & 63, 59);
    for socket in [1, 4] {
        let pad = Event::EaPad {
            socket,
            pressed: RIGHT,
        };
        assert!(!r.io.event(PortId::One, pad, 5, &mut r.lines));
    }
    r.event(
        PortId::One,
        Event::EaPad {
            socket: 0,
            pressed: RIGHT,
        },
        6,
    );
    assert_eq!(r.r(A, 7) & 63, 55);
    r.event(
        PortId::One,
        Event::EaAttach {
            sockets: None,
            held: [0; 4],
        },
        8,
    );
    assert_eq!(r.r(A, 9) & 63, 63);
    let pad = Event::EaPad {
        socket: 0,
        pressed: 0,
    };
    assert!(!r.io.event(PortId::One, pad, 10, &mut r.lines));
}

fn keyboard_packet(r: &mut Rig, start: u64, count: u64) -> Vec<u8> {
    nibble_start(r, A, start);
    assert_eq!(r.r(A, start + 101) & 15, 1);
    let payload = (0..count)
        .map(|idx| nibble_step(r, A, start + 120 + idx * 80, idx & 1 != 0, 60))
        .collect();
    r.w(A, 0x60, start + 120 + count * 80);
    payload
}

#[test]
fn saturn_keyboard_all_nibbles_held_map_leds_and_make_break_queue() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::SaturnKeyboard, 1);
    let codes = [
        0x89, 0x8a, 0x86, 0x8d, 0x22, 0x21, 0x1a, 0x76, 0x23, 0x1b, 0x1c, 0x15, 0x24,
    ];
    for (idx, code) in (0_u64..).zip(codes) {
        r.event(PortId::One, Event::SaturnKey { code, down: true }, 2 + idx);
    }
    r.event(PortId::One, Event::SaturnLeds(0b101), 19);
    assert_eq!(keyboard_packet(&mut r, 50, 9), [3, 4, 0, 0, 0, 0, 5, 14, 8]);
    for (idx, code) in (0_u64..).zip(codes) {
        assert_eq!(
            keyboard_packet(&mut r, 1200 + 1200 * idx, 12),
            [3, 4, 0, 0, 0, 0, 5, 14, code >> 4, code & 15, 0, 1]
        );
    }
    for (idx, code) in (0_u64..).zip(codes) {
        r.event(
            PortId::One,
            Event::SaturnKey { code, down: false },
            17_000 + idx,
        );
    }
    for (idx, code) in (0_u64..).zip(codes) {
        assert_eq!(
            keyboard_packet(&mut r, 18_000 + 1200 * idx, 12),
            [3, 4, 15, 15, 15, 8, 5, 7, code >> 4, code & 15, 0, 1]
        );
    }
    assert_eq!(
        keyboard_packet(&mut r, 34_000, 12),
        [3, 4, 15, 15, 15, 8, 5, 6, 0, 0, 0, 1]
    );
}

#[test]
fn ps2_both_wire_pairs_bit_order_parity_and_stop_single_source() {
    for (kind, shift) in [(Accessory::Ps2Low, 0), (Accessory::Ps2High, 2)] {
        let mut r = Rig::new();
        r.attach(PortId::One, kind, 1);
        assert_eq!(r.r(A, 2), 0x7f);
        r.event(PortId::One, Event::Ps2Byte(0xa2), 3);
        r.event(PortId::One, Event::Ps2Byte(0x33), 4);
        let bits = [0, 0, 1, 0, 0, 0, 1, 0, 1, 0, 1];
        for (idx, bit) in (0_u64..).zip(bits) {
            let edge = 6003 + 12000 * idx;
            assert_eq!(r.r(A, edge) >> shift & 3, bit << 1 | 1);
            assert_eq!(r.r(A, edge + 1) >> shift & 3, bit << 1);
        }
        assert_eq!(r.r(A, 132_004) >> shift & 3, 3);
        assert_eq!(r.r(A, 144_004) >> shift & 3, 0);
        for (idx, bit) in (0_u64..).zip([1, 1, 0, 0, 1, 1, 0, 0, 1, 1]) {
            assert_eq!(r.r(A, 156_004 + 12000 * idx) >> shift & 3, bit << 1);
        }
    }
}

#[test]
fn ten_key_all_byte_pairs_and_documented_masks_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::TenKey, 1);
    r.event(PortId::One, Event::TenKey([255; 10]), 2);
    nibble_start(&mut r, A, 5);
    for (idx, byte) in (0_u64..).zip([0xc0, 0, 0xa0, 0xd0, 0xff, 0x83, 9, 6, 0, 0x81]) {
        let at = 400 + idx * 800;
        r.w(A, 0x20, at);
        assert_eq!(r.r(A, at + 252) & 15, byte & 15);
        r.w(A, 0, at + 350);
        assert_eq!(r.r(A, at + 602) & 15, byte >> 4);
    }
    r.w(A, 0x60, 9000);
    assert_eq!(r.r(A, 9001) & 15, 15);
}

/// One Activator transaction at Control `$41`: idle, ID, four groups, idle.
fn activator_read(r: &mut Rig, start: u64) -> [u8; 7] {
    r.w(A, 0x40, start);
    r.w(CTRL_A, 0x41, start + 100);
    let mut at = start;
    [0x40, 0, 1, 0, 1, 0, 0x40].map(|data| {
        r.w(A, data, at + 400);
        at += 800;
        r.r(A, at) & 0x7f
    })
}

#[test]
fn activator_groups_follow_every_clock_edge_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Activator, 1);
    let clear = [0x44, 0x04, 0x3f, 0x3c, 0x3f, 0x3c, 0x44];
    assert_eq!(activator_read(&mut r, 100), clear);
    for (at, sensor) in (1_u64..).map(|n| n * 10_000).zip(0..16_usize) {
        r.event(PortId::One, Event::Activator(1 << sensor), at);
        let mut expected = clear;
        expected[2 + sensor / 4] &= !(4 << (sensor % 4));
        assert_eq!(activator_read(&mut r, at + 100), expected, "{sensor}");
        restore(&mut r);
    }
}

#[test]
fn activator_edge_cases_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Activator, 1);
    r.event(PortId::One, Event::Activator(0x8001), 2);
    r.w(A, 0x40, 100);
    r.w(CTRL_A, 0x41, 200);
    let mut at = 1000;
    let mut step = |r: &mut Rig, data| {
        r.w(A, data, at);
        at += 1000;
        r.r(A, at - 500) & 0x7f
    };
    // The last group holds. A rise of TH in the middle aborts.
    for (data, level) in [
        (0, 0x04),
        (1, 0x3b),
        (0, 0x3c),
        (1, 0x3f),
        (0, 0x1c),
        (1, 0x1f),
        (0, 0x1c),
        (0x40, 0x44),
        (0, 0x04),
        (1, 0x3b),
        (0x41, 0x47),
        (0x40, 0x78),
        // TH and D0 together: TH wins and D0 is the new reference.
        (1, 0x07),
        (0, 0x38),
        (0x40, 0x44),
    ] {
        assert_eq!(step(&mut r, data), level, "{data:02x}");
    }
}

#[test]
fn activator_is_a_three_button_pad_while_d0_is_an_input_single_source() {
    use top_io::buttons;
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Activator, 1);
    r.w(CTRL_A, 0x40, 2);
    let low = |panel: u32| 1_u16 << (2 * (panel - 1));
    let high = |panel: u32| 2_u16 << (2 * (panel - 1));
    let mut at = 1000;
    for (sensors, pressed) in [
        (0, 0),
        (low(1), buttons::UP),
        (high(2), buttons::B),
        (high(3), buttons::RIGHT),
        (low(3), buttons::RIGHT | buttons::B),
        (high(4), buttons::A),
        (low(5), buttons::DOWN),
        (low(6), buttons::A),
        (high(7), buttons::LEFT),
        (low(7), buttons::LEFT | buttons::B),
        (low(8), buttons::C),
        (high(4) | high(6), buttons::A | buttons::START),
    ] {
        r.event(PortId::One, Event::Activator(sensors), at);
        r.event(
            PortId::Two,
            Event::Attach(Attachment::single(Accessory::Pad3, pressed)),
            at,
        );
        r.w(CTRL_B, 0x40, at);
        for data in [0x40, 0] {
            r.w(A, data, at + 500);
            r.w(B, data, at + 500);
            at += 1000;
            assert_eq!(r.r(A, at), r.r(B, at), "{sensors:04x}");
        }
    }
}

#[test]
fn conventional_peripheral_ids_on_port_probe() {
    for (kind, id) in [
        (Accessory::Empty, 15),
        (Accessory::Pad3, 13),
        (Accessory::Pad6, 13),
        (Accessory::SegaMouse, 3),
        (Accessory::MegaMouse, 3),
        (Accessory::TeamPlayer, 7),
        (Accessory::SaturnKeyboard, 5),
        (Accessory::Justifier, 1),
        (Accessory::Menacer, 0),
    ] {
        let mut r = Rig::new();
        r.attach(PortId::One, kind, 1);
        r.w(CTRL_A, 0x40, 60);
        let fold = |n: u8| u8::from(n & 0xc != 0) << 1 | u8::from(n & 0x3 != 0);
        let high = fold(r.r(A, 1000));
        r.w(A, 0, 1001);
        let low = fold(r.r(A, 2000));
        assert_eq!(high << 2 | low, id, "{kind:?}");
    }
}

fn restore(r: &mut Rig) {
    let state = r.io.snapshot();
    let cfg = *r.io.config();
    let mut bytes = Bytes::default();
    state.put(&mut bytes);
    let mut fresh = Io::power_on(cfg, 0);
    let mut scalars = fresh.snapshot();
    let mut input = &bytes.0[..];
    scalars.get(&mut input).unwrap();
    assert!(input.is_empty());
    Io::validate(&scalars, &cfg).unwrap();
    fresh.load_scalars(&scalars);
    let mut encoded = Bytes::default();
    fresh.snapshot().put(&mut encoded);
    assert_eq!(encoded, bytes);
    r.io = fresh;
}

#[test]
fn justifier_primary_secondary_arm_optical_transport_and_hl_restore_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::Two, Accessory::Justifier, 1);
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input: GunInput {
                x: 210,
                y: 130,
                offscreen: false,
                buttons: 1,
            },
        },
        2,
    );
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: true,
            input: GunInput {
                x: 15,
                y: 20,
                offscreen: false,
                buttons: 2,
            },
        },
        2,
    );
    r.w(CTRL_B, 0xb0, 3);
    r.w(B, 0x10, 4);
    r.beam(210, 130, 5);
    r.w(B, 0, 6);
    assert_eq!(r.r(B, 7) & 15, 2);
    r.beam(209, 130, 8);
    r.beam(15, 20, 9);
    r.beam(210, 130, 10);
    assert_eq!(r.io.next_output_change(), Time::md(21));
    r.advance(21);
    restore(&mut r);
    assert_eq!(r.r(B, 21) & 64, 64);
    assert_eq!(r.r(B, 22) & 64, 0);
    r.advance(40);
    restore(&mut r);
    assert_eq!(r.r(B, 58) & 64, 0);
    assert_eq!(r.r(B, 59) & 64, 64);
    r.w(B, 0x20, 60);
    r.beam(15, 20, 61);
    r.w(B, 0x30, 62);
    r.w(B, 0x20, 63);
    assert_eq!(r.r(B, 64) & 15, 1);
    r.beam(15, 20, 65);
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: true,
            input: GunInput {
                x: 15,
                y: 20,
                offscreen: true,
                buttons: 2,
            },
        },
        115,
    );
    r.beam(15, 20, 116);
    r.advance(1000);
    assert_eq!(r.hl(), [(21, 0), (58, 1), (72, 0), (109, 1)]);
}

#[test]
fn menacer_eighth_detection_and_short_long_reset_classes_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::Two, Accessory::Menacer, 1);
    r.w(CTRL_B, 0xb0, 2);
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input: GunInput {
                x: 17,
                y: 28,
                offscreen: false,
                buttons: 0b1010,
            },
        },
        3,
    );
    assert_eq!(r.r(B, 4) & 15, 10);
    for (idx, y) in (0_u64..).zip(21..=28) {
        let at = 100 + idx * 50;
        r.beam(17, y, at);
        if y < 28 {
            assert!(r.hl().is_empty());
        }
    }
    r.advance(500);
    assert_eq!(r.hl(), [(461, 0), (498, 1)]);
    r.w(B, 0x10, 600); // Long command selects button sensing.
    r.w(B, 0x30, 2200);
    for (idx, y) in (0_u64..).zip(21..=28) {
        r.beam(17, y, 2300 + idx * 50);
    }
    r.advance(2800);
    assert_eq!(r.hl().len(), 2);
    r.w(B, 0, 3000); // Short command resets the count and returns to sensing.
    r.w(B, 0x20, 3350);
    for (idx, y) in (0_u64..).zip(21..=28) {
        r.beam(17, y, 3500 + idx * 50);
    }
    r.advance(4000);
    assert_eq!(r.hl(), [(461, 0), (498, 1), (3861, 0), (3898, 1)]);
}

fn random_event(step: u8, draw: [u8; 8], kind: Accessory) -> Event {
    let [_, reg, value, mask, low, high, shift, choices] = draw;
    let word = u16::from_le_bytes([value, mask]);
    match step {
        4 => Event::Attach(Attachment {
            kind,
            held: word,
            sockets: [
                Socket::Pad6,
                Socket::SegaMouse,
                Socket::MegaMouse,
                Socket::Empty,
            ],
            socket_held: [0; 4],
        }),
        5 => Event::ExternalLines { mask, high: value },
        6 => Event::Pad(word),
        7 => Event::Mouse {
            socket: shift & 3,
            dx: i32::from(i16::from_le_bytes([value, low])),
            dy: i32::from(i16::from_le_bytes([high, mask])),
            buttons: choices,
        },
        8 => Event::SaturnKey {
            code: value,
            down: shift & 1 != 0,
        },
        9 => Event::Ps2Byte(value),
        10 => Event::Receive {
            data: value,
            error: shift & 1 != 0,
        },
        11 if kind == Accessory::Activator => Event::Activator(word),
        11 => Event::TenKey([value; 10]),
        _ => Event::Gun {
            secondary: shift & 1 != 0,
            input: GunInput {
                x: u16::from(value),
                y: u16::from(mask),
                offscreen: choices & 1 != 0,
                buttons: reg,
            },
        },
    }
}

#[test]
fn random_register_and_host_sequences_are_replayable_across_encoded_cuts() {
    let accessories = [
        Accessory::Empty,
        Accessory::Pad3,
        Accessory::Pad6,
        Accessory::SmsPad,
        Accessory::SegaMouse,
        Accessory::MegaMouse,
        Accessory::TeamPlayer,
        Accessory::SaturnKeyboard,
        Accessory::Ps2Low,
        Accessory::Ps2High,
        Accessory::TenKey,
        Accessory::Menacer,
        Accessory::Justifier,
        Accessory::Activator,
    ];
    for seed in 1..=13 {
        let mut random = seed * 0x1a2b_3c4d_u64;
        let mut next = || {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random
        };
        let port_ids = [PortId::One, PortId::Two, PortId::Ext];
        let mut a = Rig::new();
        let mut b = Rig::new();
        let mut at = 0;
        for step in 0..1800 {
            let [op, reg, value, mask, low, high, shift, choices] = next().to_le_bytes();
            let delta = u64::from(u16::from_le_bytes([low, high]) & 0x0fff);
            b.advance(at + delta / 2);
            at += delta;
            a.advance(at);
            b.advance(at);
            let port = port_ids[usize::from(shift) % 3];
            let kind = accessories[usize::from(choices) % accessories.len()];
            let word = u32::from(u16::from_le_bytes([value, mask]));
            let size = [Size::Byte, Size::Word, Size::Long][usize::from(op / 19) % 3];
            match op % 13 {
                0..=2 => {
                    for r in [&mut a, &mut b] {
                        r.write_bus(reg & 63, size, word, at);
                    }
                }
                3 => assert_eq!(
                    a.read_bus(reg & 63, size, at),
                    b.read_bus(reg & 63, size, at)
                ),
                step => {
                    let event = random_event(
                        step,
                        [op, reg, value, mask, low, high, shift, choices],
                        kind,
                    );
                    assert_eq!(
                        a.io.event(port, event, at, &mut a.lines),
                        b.io.event(port, event, at, &mut b.lines)
                    );
                    a.beam(u16::from(value), u16::from(mask), at);
                    b.beam(u16::from(value), u16::from(mask), at);
                }
            }
            if step % 29 == 0 {
                restore(&mut b);
            }
            assert_eq!(a.io.next_output_change(), b.io.next_output_change());
        }
        a.advance(at + 1_000_000);
        b.advance(at + 1_000_000);
        let mut left = Bytes::default();
        let mut right = Bytes::default();
        a.io.snapshot().put(&mut left);
        b.io.snapshot().put(&mut right);
        assert_eq!(a.lines, b.lines);
        assert_eq!(left, right);
    }
}

#[test]
fn same_tick_bus_effects_coalesce_before_pad_edge_counting() {
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::Pad6, 1);
    r.w(CTRL_A, 0x40, 2);
    r.w(A, 0, 100);
    r.w(A, 0x40, 100);
    r.advance(100);
    restore(&mut r);
    r.w(A, 0, 200);
    r.w(A, 0x40, 300);
    r.w(A, 0, 400);
    assert_eq!(r.r(A, 440) & 15, 3);
    r.w(A, 0x40, 500);
    r.w(A, 0, 600);
    let low = r.r(A, 640) & 15;
    assert_eq!(low, 0);
    // The ordinary idle high nibble folds to 3, and the ID low nibble to 0.
    assert_eq!((3 << 2) | low, 12);
}

#[test]
fn pad_single_button_wiring_for_every_data_position() {
    let keys = [
        UP,
        DOWN,
        LEFT,
        RIGHT,
        pad_b(),
        pad_c(),
        top_io::buttons::A,
        START,
        Z,
        Y,
        X,
        MODE,
    ];
    for (key, (idle, low, extra)) in keys.into_iter().zip([
        (62, 50, 63),
        (61, 49, 63),
        (59, 51, 63),
        (55, 51, 63),
        (47, 51, 47),
        (31, 51, 31),
        (63, 35, 63),
        (63, 19, 63),
        (63, 51, 62),
        (63, 51, 61),
        (63, 51, 59),
        (63, 51, 55),
    ]) {
        let mut r = Rig::new();
        r.attach(PortId::One, Accessory::Pad6, 1);
        r.event(PortId::One, Event::Pad(key), 2);
        r.w(CTRL_A, 0x40, 2);
        assert_eq!(r.r(A, 3) & 63, idle);
        r.w(A, 0, 10);
        assert_eq!(r.r(A, 41) & 63, low);
        for i in 2..=6 {
            r.w(A, if i % 2 == 0 { 0x40 } else { 0 }, i * 100);
        }
        assert_eq!(r.r(A, 650) & 63, extra);
    }
}

#[test]
fn saturn_keyboard_single_held_positions_and_queue_back_pressure() {
    let codes = [
        0x89, 0x8a, 0x86, 0x8d, 0x22, 0x21, 0x1a, 0x76, 0x23, 0x1b, 0x1c, 0x15, 0x24,
    ];
    for (idx, code) in codes.into_iter().enumerate() {
        let mut r = Rig::new();
        r.attach(PortId::One, Accessory::SaturnKeyboard, 1);
        r.event(PortId::One, Event::SaturnKey { code, down: true }, 2);
        let mut expected = [15, 15, 15, 8];
        expected[idx / 4] ^= if idx == 12 { 8 } else { 1 << (idx % 4) };
        assert_eq!(&keyboard_packet(&mut r, 40, 12)[2..6], expected);
    }
    let mut r = Rig::new();
    r.attach(PortId::One, Accessory::SaturnKeyboard, 1);
    for code in 1..=16 {
        r.event(PortId::One, Event::SaturnKey { code, down: true }, 2);
    }
    assert!(!r.io.event(
        PortId::One,
        Event::SaturnKey {
            code: 0x89,
            down: true
        },
        2,
        &mut r.lines
    ));
    let packet = keyboard_packet(&mut r, 40, 12);
    // A full packet FIFO still updates current held-key compatibility bits.
    assert_eq!(&packet[2..6], [14, 15, 15, 8]);
    assert_eq!(&packet[8..10], [0, 1]);
    r.event(
        PortId::One,
        Event::SaturnKey {
            code: 0x89,
            down: true,
        },
        1200,
    );
    assert_eq!(&keyboard_packet(&mut r, 1250, 12)[8..10], [0, 2]);
}

mod xband {
    use super::*;

    const STEP: u64 = 512;

    fn start(rig: &mut Rig, at: u64) {
        rig.w(B, 0x60, at);
        rig.w(CTRL_B, 0x60, at);
        assert_eq!(rig.r(B, at + STEP) & 0x1f, 0x1c);
        rig.w(B, 0x20, at + STEP);
        assert_eq!(rig.r(B, at + 2 * STEP) & 0x1f, 0x13);
        assert_eq!(clock(rig, at + 2 * STEP, 0), 6);
    }

    fn clock(rig: &mut Rig, at: u64, drive: u8) -> u8 {
        rig.w(B, drive, at);
        let sample = rig.r(B, at + STEP);
        assert_eq!(sample & 0x10, (drive & 0x20) >> 1);
        sample & 0x0f
    }

    fn read(rig: &mut Rig, start_at: u64) -> Vec<u8> {
        start(rig, start_at);
        let at = start_at + 3 * STEP;
        assert_eq!(clock(rig, at, 0x20), 9);
        let count = u64::from(clock(rig, at + STEP, 0));
        let result = (0..count)
            .map(|index| {
                let edge = at + (2 + 2 * index) * STEP;
                clock(rig, edge, 0x20) << 4 | clock(rig, edge + STEP, 0)
            })
            .collect();
        rig.w(B, 0x60, at + (2 + 2 * count) * STEP);
        result
    }

    fn write(rig: &mut Rig, start_at: u64, command: u8) {
        start(rig, start_at);
        let at = start_at + 3 * STEP;
        rig.w(CTRL_B, 0x6f, at);
        for (edge, drive) in
            (at..)
                .step_by(512)
                .zip([0x20, 2, 0x20, 0, 0x20 | (command >> 4), command & 15])
        {
            assert_eq!(clock(rig, edge, drive), drive & 15);
        }
        rig.w(B, 0x60, at + 6 * STEP);
        rig.w(CTRL_B, 0x60, at + 6 * STEP);
    }

    fn key(rig: &mut Rig, at: u64, scan: &[u8]) {
        let mut bytes = [0; 8];
        bytes[..scan.len()].copy_from_slice(scan);
        rig.event(PortId::Two, Event::XbandKey(bytes), at);
    }

    fn round_trip(rig: &Rig) -> Rig {
        let mut bytes = Bytes::default();
        rig.io.snapshot().put_file(&mut bytes);
        let mut loaded = Rig::new();
        let mut state = loaded.io.snapshot();
        state.get_file(&mut bytes.0.as_slice()).unwrap();
        Io::validate(&state, loaded.io.config()).unwrap();
        loaded.io.load_scalars(&state);
        loaded
    }

    // ID, framing, scan stream and command semantics from the archived
    // protocol and firmware summarized in `crates/top-io/src/xband.rs`.
    #[test]
    fn xband_discovery_make_break_extended_and_caps() {
        let mut rig = Rig::new();
        let attach = Event::Attach(Attachment::single(Accessory::XbandKeyboard, 0));
        assert!(!rig.io.event(PortId::One, attach, 1, &mut rig.lines));
        rig.event(PortId::Two, attach, 1);
        for (at, scan) in [
            (2, &[0x1c][..]),
            (3, &[0xf0, 0x1c]),
            (4, &[0xe0, 0x75]),
            (5, &[0xe0, 0xf0, 0x75]),
            (6, &[0x58]),
            (7, &[0xf0, 0x58]),
        ] {
            key(&mut rig, at, scan);
        }

        start(&mut rig, 10);
        assert_eq!(clock(&mut rig, 10 + 3 * STEP, 0x20), 9);
        rig.w(B, 0x60, 10 + 4 * STEP); // Discovery does not consume scan codes.
        assert_eq!(
            read(&mut rig, 3_000),
            [
                0, 0x1c, 0xf0, 0x1c, 0xe0, 0x75, 0xe0, 0xf0, 0x75, 0x58, 0xf0, 0x58
            ]
        );
        assert_eq!(rig.io.xband_caps_led(), Some(false));
        assert!(read(&mut rig, 20_000).is_empty());

        write(&mut rig, 25_000, 0xed);
        let mut rig = round_trip(&rig);
        assert_eq!(rig.io.xband_caps_led(), Some(false));
        write(&mut rig, 31_000, 7);
        assert_eq!(rig.io.xband_caps_led(), Some(true));
        key(&mut rig, 36_000, &[0x32]);
        write(&mut rig, 37_000, 0xff);
        assert_eq!(rig.io.xband_caps_led(), Some(true));
        assert_eq!(read(&mut rig, 43_000), [0, 0x32]);
        assert!(read(&mut rig, 48_000).is_empty());

        write(&mut rig, 52_000, 0xed);
        write(&mut rig, 57_000, 3);
        assert_eq!(rig.io.xband_caps_led(), Some(false));
    }

    #[test]
    fn xband_count_only_read_preserves_the_packet() {
        let mut rig = Rig::new();
        rig.attach(PortId::Two, Accessory::XbandKeyboard, 1);
        key(&mut rig, 2, &[0x1c]);
        let at = 100;
        start(&mut rig, at);
        assert_eq!(clock(&mut rig, at + 3 * STEP, 0x20), 9);
        assert_eq!(clock(&mut rig, at + 4 * STEP, 0), 2);
        rig.w(B, 0x60, at + 5 * STEP);
        assert_eq!(read(&mut rig, 4_000), [0, 0x1c]);

        key(&mut rig, 9_000, &[0x32]);
        let at = 10_000;
        start(&mut rig, at);
        assert_eq!(clock(&mut rig, at + 3 * STEP, 0x20), 9);
        assert_eq!(clock(&mut rig, at + 4 * STEP, 0), 2);
        rig.w(B, 0x20, at + 5 * STEP); // Request the type nibble.
        rig.w(B, 0x60, at + 5 * STEP + 10); // End before TL acknowledges it.
        assert!(read(&mut rig, 14_000).is_empty());
    }

    #[test]
    fn xband_resume_pending_ack_and_abort_partial_read() {
        let mut rig = Rig::new();
        rig.attach(PortId::Two, Accessory::XbandKeyboard, 1);
        for at in 2..16 {
            key(&mut rig, at, &[0x1c]);
        }
        key(&mut rig, 16, &[0xe0, 0xf0, 0x75]);
        let at = 100;
        start(&mut rig, at);
        assert_eq!(clock(&mut rig, at + 3 * STEP, 0x20), 9);
        assert_eq!(clock(&mut rig, at + 4 * STEP, 0), 15);

        let high = at + 5 * STEP;
        rig.w(B, 0x20, high);
        assert_eq!(
            rig.r(B, high + 1) & 0x1f,
            15,
            "TL and data still hold the count"
        );
        let mut loaded = round_trip(&rig);
        for rig in [&mut rig, &mut loaded] {
            assert_eq!(rig.r(B, high + 324) & 0x1f, 15);
            assert_eq!(rig.r(B, high + 325) & 0x1f, 0x10);
            rig.w(B, 0x60, high + STEP); // Abort after the type high nibble.
            assert_eq!(read(rig, 4_000), [0, 0xe0, 0xf0, 0x75]);
            assert!(read(rig, 12_000).is_empty());
            rig.attach(PortId::Two, Accessory::Pad3, 16_000);
            assert_eq!(rig.io.xband_caps_led(), None);
            rig.attach(PortId::Two, Accessory::XbandKeyboard, 16_001);
            assert!(read(rig, 17_000).is_empty());
        }
    }
}
