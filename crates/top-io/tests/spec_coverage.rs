// SPDX-License-Identifier: MPL-2.0
//! R3f coverage audit: crates/top-io/src/lib.rs rows the PR's protocol tests did not pin.
//!
//! Every expectation below is read from `crates/top-io/src/lib.rs` (section named
//! in each test) or, where the spec leaves a choice open, from the unknown
//! that records the crate's interim choice. Tests whose only evidence is a
//! single reference or a recorded choice say so in their name.
use top_bus::{CycleKind, CycleReq, Device, LineSink, Size, Target};
use top_io::{
    Accessory, Attachment, Config, Event, GunInput, GunTiming, Identity, Io, PadTiming, PortId,
    Socket, TimeoutOrigin, buttons,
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

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

const HL: u16 = 40;
const DATA: [u8; 3] = [3, 5, 7];
const CTRL: [u8; 3] = [9, 11, 13];
const TX: u8 = 15;
const RX: u8 = 17;
const SCTRL: u8 = 19;

fn config() -> Config {
    Config {
        identity: Identity {
            overseas: true,
            pal: false,
            revision: 0,
            disk_present: false,
        },
        hl: HL,
        port_lines: [None; 3],
        pullup: [[0; 7]; 3],
        pad: PadTiming {
            origin: TimeoutOrigin::EveryRise,
            timeout: 10_000,
            mux: 20,
            released_th: 0,
            count_released_th: true,
        },
        gun: GunTiming {
            transport: 5,
            width: 40,
            short_reset: 100,
            long_reset: 400,
            menacer_lead: 7,
        },
        mouse_ack: [2352, 2520, 2016, 2772, 2184, 2016, 2352, 2016],
        tap_start: 300,
        tap_ack: 200,
        tap_end: 100,
        nibble_ready: 0,
        keyboard_ack: 50,
        ps2_half: 1000,
        uart_phase: 0,
        effect_ticks: 0,
    }
}

struct Rig {
    io: Io,
    lines: Lines,
}

impl Rig {
    fn with(cfg: Config) -> Self {
        Self {
            io: Io::power_on(cfg, 0),
            lines: Lines::default(),
        }
    }

    fn new() -> Self {
        Self::with(config())
    }

    fn event(&mut self, port: PortId, event: Event, at: u64) {
        assert!(self.io.event(port, event, at, &mut self.lines), "{event:?}");
    }

    fn attach(&mut self, port: PortId, attachment: Attachment, at: u64) {
        self.event(port, Event::Attach(attachment), at);
    }

    fn write(&mut self, offset: u8, size: Size, value: u32, at: u64) {
        let req = CycleReq {
            addr: 0xa1_0000 + u32::from(offset),
            kind: CycleKind::Write,
            size,
            data: value,
            ..CycleReq::default()
        };
        self.io.change(&req, Time::md(at), &mut self.lines);
    }

    fn w(&mut self, offset: u8, value: u8, at: u64) {
        self.write(offset, Size::Byte, u32::from(value), at);
    }

    fn r(&mut self, offset: u8, at: u64) -> u8 {
        let req = CycleReq {
            addr: 0xa1_0000 + u32::from(offset),
            kind: CycleKind::Read,
            size: Size::Byte,
            ..CycleReq::default()
        };
        self.io.advance(Time::md(at), &mut self.lines);
        let (data, _) = self.io.sample(&req, Time::md(at));
        self.io.change(&req, Time::md(at), &mut self.lines);
        u8::try_from(data).unwrap()
    }

    fn advance(&mut self, at: u64) {
        self.io.advance(Time::md(at), &mut self.lines);
    }

    fn hl(&self) -> Vec<(u64, u8)> {
        self.lines
            .0
            .iter()
            .filter_map(|&(at, id, level)| (id == HL).then_some((at, level)))
            .collect()
    }

    fn restore(&mut self) {
        let cfg = *self.io.config();
        let mut bytes = Bytes::default();
        self.io.snapshot().put(&mut bytes);
        let mut fresh = Io::power_on(cfg, 0);
        let mut scalars = fresh.snapshot();
        let mut input = &bytes.0[..];
        scalars.get(&mut input).unwrap();
        Io::validate(&scalars, &cfg).unwrap();
        fresh.load_scalars(&scalars);
        self.io = fresh;
    }
}

fn single(kind: Accessory, held: u16) -> Attachment {
    Attachment::single(kind, held)
}

// ---------------------------------------------------------------- bus / pins

/// crates/top-io/src/lib.rs "Power-on observations": Data `$7F`, all lines inputs, and the
/// low-bit latch is only visible after switching direction. The matrix
/// baseline (U-0170) is the `MacDonald` dump, so the latch is `$7F`.
#[test]
fn power_on_data_latch_appears_on_direction_switch_without_a_write() {
    let mut r = Rig::new();
    r.event(
        PortId::Two,
        Event::ExternalLines {
            mask: 0x7f,
            high: 0,
        },
        1,
    );
    assert_eq!(r.r(DATA[1], 2), 0x00, "inputs follow the external lows");
    r.w(CTRL[1], 0x7f, 3);
    assert_eq!(r.r(DATA[1], 4), 0x7f, "outputs present the power-on latch");
}

/// crates/top-io/src/lib.rs "Bus and pin model": `$A10020–$A100FF` is neither read nor
/// written. A write there must not reach any register.
#[test]
fn alias_space_writes_reach_no_register() {
    let mut r = Rig::new();
    for offset in 32..=255_u8 {
        r.w(offset, 0x55, 1);
        r.write(offset & 0xfe, Size::Word, 0x5555, 1);
    }
    let expected = [
        0xa0, 0x7f, 0x7f, 0x7f, 0, 0, 0, 0xff, 0, 0, 0xff, 0, 0, 0xff, 0, 0,
    ];
    for (offset, byte) in (1..32).step_by(2).zip(expected) {
        assert_eq!(r.r(offset, 2), byte, "register at {offset:#x}");
    }
}

/// crates/top-io/src/lib.rs "Version and machine identity": bit 4 is reserved and reads 0,
/// VER is a nibble.
#[test]
fn version_reserved_bit_is_zero_for_any_revision_strap() {
    for revision in [0x10, 0x1f, 0xff] {
        let mut cfg = config();
        cfg.identity.revision = revision;
        let mut r = Rig::with(cfg);
        assert_eq!(r.r(1, 1), 0xa0 | (revision & 15));
    }
}

/// crates/top-io/src/lib.rs "Scheduling and /HL": the enabled TH contribution of every port
/// and RRDY join one active-low line, high only when all are inactive, with
/// no new falling edge while another source holds it low.
#[test]
fn hl_wired_or_over_all_three_ports_and_rrdy() {
    let mut r = Rig::new();
    for ctrl in CTRL {
        r.w(ctrl, 0xc0, 1); // bit 7 enable, TH output driven from Data
    }
    for data in DATA {
        r.w(data, 0x40, 1); // TH high: no contribution
    }
    r.w(DATA[2], 0, 10); // EXT TH low
    r.w(DATA[0], 0, 20); // port 1 joins
    r.w(DATA[2], 0x40, 30); // EXT leaves, port 1 still low
    r.w(SCTRL, 0x28, 40); // SIN + RINT on port 1
    r.event(
        PortId::One,
        Event::Receive {
            data: 0x5a,
            error: false,
        },
        50,
    );
    r.w(DATA[0], 0x40, 60); // TH source gone, RRDY still holds the line
    assert_eq!(r.r(RX, 70), 0x5a); // read clears RRDY
    r.w(DATA[1], 0, 80); // port 2 alone
    r.w(CTRL[1], 0x40, 90); // disabling its enable releases the line
    r.advance(100);
    assert_eq!(r.hl(), [(10, 0), (70, 1), (80, 0), (90, 1)]);
}

/// crates/top-io/src/lib.rs "Light guns" and "Scheduling and /HL": the TH pulse is visible on
/// the Data register whatever Control bit 7 says, /HL only when it is set,
/// and setting bit 7 while TH is already low asserts the line at once.
#[test]
fn gun_pulse_reaches_hl_only_through_control_bit_7() {
    let mut r = Rig::new();
    r.attach(PortId::Two, single(Accessory::Justifier, 0), 1);
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input: GunInput {
                x: 100,
                y: 50,
                offscreen: false,
                buttons: 0,
            },
        },
        1,
    );
    r.w(CTRL[1], 0x30, 2); // TR/TL out, bit 7 clear
    r.w(DATA[1], 0x10, 3); // TL high: reset
    r.w(DATA[1], 0x00, 4); // TL low: armed, primary
    r.io.beam(100, 50, 10, &mut r.lines); // pulse 15..55
    assert_eq!(r.r(DATA[1], 15) & 0x40, 0x40);
    assert_eq!(r.r(DATA[1], 16) & 0x40, 0);
    r.w(CTRL[1], 0xb0, 30);
    assert_eq!(r.r(DATA[1], 56) & 0x40, 0x40);
    assert_eq!(r.hl(), [(30, 0), (55, 1)]);
}

// ---------------------------------------------------------------- UART

/// crates/top-io/src/lib.rs "Built-in UART": an enabled TX idles high, and SOUT forces TL to
/// the UART whatever Control says.
#[test]
fn uart_enabled_tx_idles_high_over_an_external_low() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::ExternalLines {
            mask: 0x10,
            high: 0,
        },
        1,
    );
    assert_eq!(r.r(DATA[0], 2) & 0x10, 0);
    r.w(SCTRL, 0x10, 3);
    assert_eq!(r.r(DATA[0], 4) & 0x10, 0x10);
}

/// U-0171 interim choices (recorded there): a decoded receive is deposited
/// only with SIN set; an unread byte is overwritten by the next one with its
/// own error flag. Pins the recorded choice, not hardware.
#[test]
fn uart_receive_choices_recorded_in_u0171() {
    let mut r = Rig::new();
    r.event(
        PortId::One,
        Event::Receive {
            data: 0x11,
            error: true,
        },
        1,
    );
    assert_eq!(r.r(SCTRL, 2) & 7, 0, "SIN clear: nothing deposited");
    assert_eq!(r.r(RX, 2), 0);
    r.w(SCTRL, 0x20, 3);
    r.event(
        PortId::One,
        Event::Receive {
            data: 0x22,
            error: true,
        },
        4,
    );
    r.event(
        PortId::One,
        Event::Receive {
            data: 0x33,
            error: false,
        },
        5,
    );
    assert_eq!(r.r(SCTRL, 6) & 7, 2, "overrun: latest byte, its own error");
    assert_eq!(r.r(RX, 7), 0x33);
    assert_eq!(r.r(SCTRL, 8) & 7, 0);
}

/// U-0171 interim choices: a `TxData` write while the holding byte is full
/// replaces it (one frame for the two writes), and a frame in flight keeps
/// the bit period it started with when BPS changes.
#[test]
fn uart_holding_replace_and_mid_frame_rate_change_choices() {
    let period = 33_600;
    let mut r = Rig::new();
    r.w(SCTRL, 0x10, 1);
    r.w(TX, 0x00, 2);
    r.w(TX, 0xff, 3); // replaces the staged byte before the start edge
    let start = period;
    assert_eq!(r.r(DATA[0], start + 1) & 0x10, 0, "start bit");
    r.w(SCTRL, 0x50, start + 2); // 2400 bit/s requested mid-frame
    for bit in 1..=8 {
        assert_eq!(
            r.r(DATA[0], start + bit * period + 1) & 0x10,
            0x10,
            "data bit {bit} of $FF at the old period"
        );
    }
    assert_eq!(r.r(DATA[0], start + 9 * period + 1) & 0x10, 0x10, "stop");
    assert_eq!(r.r(SCTRL, start + 10 * period + 1) & 1, 0);
    assert_eq!(r.io.next_output_change(), Time::md(u64::MAX), "one frame");
}

// ---------------------------------------------------------------- pads

fn pad6(r: &mut Rig, held: u16) {
    r.attach(PortId::One, single(Accessory::Pad6, held), 1);
    r.w(CTRL[0], 0x40, 1);
    r.w(DATA[0], 0x40, 1);
}

/// crates/top-io/src/lib.rs "3-button and 6-button pads": a repeated level does not advance
/// the count, nor does a Data write that leaves TH unchanged, nor a read.
#[test]
fn six_button_count_ignores_repeated_levels_other_bits_and_reads() {
    let mut r = Rig::new();
    pad6(&mut r, 0);
    r.w(CTRL[0], 0x41, 2); // D0 as an output too
    let mut at = 100;
    for low in [true, false, true, false] {
        let th = if low { 0 } else { 0x40 };
        r.w(DATA[0], th, at);
        r.w(DATA[0], th, at + 10); // same level again
        r.w(DATA[0], th | 1, at + 20); // other bit toggles
        r.w(DATA[0], th, at + 30);
        for poll in 0..20 {
            r.r(DATA[0], at + 40 + poll);
        }
        at += 100;
    }
    // Two rises so far: the next low is the ID read (read 5).
    r.w(DATA[0], 0, at);
    assert_eq!(r.r(DATA[0], at + 40) & 0x0f, 0);
}

/// crates/top-io/src/lib.rs "Mode": Mode held at power-on selects three-button behaviour, kept
/// across ordinary reads and timeout resets.
#[test]
fn six_button_mode_at_power_stays_three_button_across_timeouts() {
    let mut r = Rig::new();
    pad6(&mut r, buttons::MODE);
    r.event(PortId::One, Event::Pad(0), 2);
    for round in 0..3_u64 {
        let base = 100 + round * 20_000;
        for edge in 0..10_u64 {
            let th = if edge % 2 == 0 { 0 } else { 0x40 };
            let at = base + edge * 100;
            r.w(DATA[0], th, at);
            let expected = if th == 0 { 0x33 } else { 0x3f };
            assert_eq!(r.r(DATA[0], at + 40) & 0x3f, expected, "{round}/{edge}");
        }
    }
}

/// crates/top-io/src/lib.rs "Scheduling and /HL": host button events change inputs at their
/// recorded time, and a sample sees the value strictly before its edge.
#[test]
fn pad_event_visible_after_its_edge_only() {
    let mut r = Rig::new();
    r.attach(PortId::One, single(Accessory::Pad3, 0), 1);
    r.w(CTRL[0], 0x40, 1);
    r.w(DATA[0], 0x40, 1);
    r.advance(100);
    r.event(PortId::One, Event::Pad(buttons::UP), 200);
    assert_eq!(r.r(DATA[0], 200) & 1, 1);
    assert_eq!(r.r(DATA[0], 201) & 1, 0);
}

// ---------------------------------------------------------------- mouse

fn mouse_packet(r: &mut Rig, start: u64) -> [u8; 9] {
    let ack = r.io.config().mouse_ack;
    r.w(DATA[0], 0x60, start);
    r.w(CTRL[0], 0x60, start);
    r.w(DATA[0], 0x20, start + 10);
    let mut out = [0; 9];
    out[0] = r.r(DATA[0], start + 20) & 15;
    let mut at = start + 100;
    for (idx, wait) in ack.into_iter().enumerate() {
        let tr = if idx % 2 == 0 { 0 } else { 0x20 };
        r.w(DATA[0], tr, at);
        let wait = u64::from(wait);
        assert_eq!(r.r(DATA[0], at + wait + 1) & 0x10, tr >> 1, "ack {idx}");
        out[idx + 1] = r.r(DATA[0], at + wait + 1) & 15;
        at += wait + 100;
    }
    r.w(DATA[0], 0x60, at);
    out
}

/// crates/top-io/src/lib.rs "Interpretation and delivery" and the Divergences row: overflow is
/// "exceeding the nominal magnitude 255"; the payload is `delta mod 256`
/// with sign 1 for negative. A sweep over ±255/±256 separates the cases.
#[test]
fn mouse_magnitude_sweep_255_and_256_single_source() {
    for (dx, dy, flags, x, y) in [
        (255, -255, 0b0010, 0xff, 0x01),
        (-256, 256, 0b1101, 0x00, 0x00),
        (-255, 255, 0b0001, 0x01, 0xff),
        (256, -256, 0b1110, 0x00, 0x00),
    ] {
        let mut r = Rig::new();
        r.attach(PortId::One, single(Accessory::SegaMouse, 0), 1);
        r.event(
            PortId::One,
            Event::Mouse {
                socket: 0,
                dx,
                dy,
                buttons: 0,
            },
            2,
        );
        let p = mouse_packet(&mut r, 10);
        assert_eq!(p[..4], [11, 15, 15, flags], "dx {dx} dy {dy}");
        assert_eq!([p[5] << 4 | p[6], p[7] << 4 | p[8]], [x, y]);
    }
}

/// crates/top-io/src/lib.rs "Interpretation and delivery": the `BlastEm` model samples position
/// at the flags acknowledgment and updates the baseline on end. A
/// transaction aborted before the flags step leaves the motion pending.
#[test]
fn mouse_abort_before_flags_keeps_motion_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::One, single(Accessory::MegaMouse, 0), 1);
    r.event(
        PortId::One,
        Event::Mouse {
            socket: 0,
            dx: 5,
            dy: -3,
            buttons: 0,
        },
        2,
    );
    r.w(DATA[0], 0x60, 10);
    r.w(CTRL[0], 0x60, 10);
    r.w(DATA[0], 0x20, 20);
    r.w(DATA[0], 0x00, 100); // state 2
    r.w(DATA[0], 0x60, 5_000); // abort before the flags acknowledgment
    let p = mouse_packet(&mut r, 6_000);
    assert_eq!([p[3], p[5], p[6], p[7], p[8]], [0b0010, 0, 5, 0xf, 0xd]);
    let p = mouse_packet(&mut r, 40_000);
    assert_eq!([p[3], p[5], p[6], p[7], p[8]], [0, 0, 0, 0, 0], "consumed");
}

/// crates/top-io/src/lib.rs "Timing comparator": acknowledgment delays are a provenance-tagged
/// profile; hardware shows a much slower first acknowledgment. A profile
/// with a slow first step must be expressible and honoured.
#[test]
fn mouse_ack_delays_are_a_profile_parameter() {
    let mut cfg = config();
    cfg.mouse_ack = [20_000, 300, 300, 300, 300, 300, 300, 300];
    let mut r = Rig::with(cfg);
    r.attach(PortId::One, single(Accessory::SegaMouse, 0), 1);
    let p = mouse_packet(&mut r, 10);
    assert_eq!(p[..3], [11, 15, 15]);
}

// ---------------------------------------------------------------- Team Player

fn tap_packet(r: &mut Rig, start: u64, count: usize) -> Vec<u8> {
    let cfg = *r.io.config();
    r.w(DATA[0], 0x60, start);
    r.w(CTRL[0], 0x60, start);
    r.w(DATA[0], 0x20, start + 10);
    let mut at = start + 10 + u64::from(cfg.tap_start) + 1;
    assert_eq!(r.r(DATA[0], at) & 15, 15, "start nibble F");
    let mut out = Vec::new();
    for idx in 0..count {
        let tr = if idx % 2 == 0 { 0 } else { 0x20 };
        r.w(DATA[0], tr, at);
        let ready = at + u64::from(cfg.tap_ack) + 1;
        assert_eq!(r.r(DATA[0], ready) & 0x10, tr >> 1);
        out.push(r.r(DATA[0], ready) & 15);
        at = ready + 10;
    }
    r.w(DATA[0], 0x60, at);
    out
}

/// crates/top-io/src/lib.rs "Mode" with "Sega Team Player": a six-button pad held in Mode at
/// power-on behaves as a three-button pad, so its socket reports type 0
/// and a two-nibble payload.
#[test]
fn team_player_mode_held_six_button_socket_reports_three_button() {
    let mut r = Rig::new();
    r.attach(
        PortId::One,
        Attachment {
            kind: Accessory::TeamPlayer,
            held: 0,
            sockets: [Socket::Pad6, Socket::Pad6, Socket::Empty, Socket::Empty],
            socket_held: [buttons::MODE, 0, 0, 0],
        },
        1,
    );
    let p = tap_packet(&mut r, 100, 11);
    assert_eq!(p, [0, 0, 0, 1, 15, 15, 15, 15, 15, 15, 15]);
}

/// crates/top-io/src/lib.rs "Sega Team Player" mouse payload "as in the standalone mouse": the
/// motion reported in one packet is consumed at its end.
#[test]
fn team_player_mouse_motion_consumed_per_packet_single_source() {
    let mut r = Rig::new();
    r.attach(
        PortId::One,
        Attachment {
            kind: Accessory::TeamPlayer,
            held: 0,
            sockets: [
                Socket::SegaMouse,
                Socket::Empty,
                Socket::Empty,
                Socket::Empty,
            ],
            socket_held: [0; 4],
        },
        1,
    );
    r.event(
        PortId::One,
        Event::Mouse {
            socket: 0,
            dx: 0x12,
            dy: 0,
            buttons: 0,
        },
        2,
    );
    assert_eq!(
        tap_packet(&mut r, 100, 12),
        [0, 0, 2, 15, 15, 15, 0, 0, 1, 2, 0, 0]
    );
    assert_eq!(
        tap_packet(&mut r, 10_000, 12),
        [0, 0, 2, 15, 15, 15, 0, 0, 0, 0, 0, 0]
    );
}

// ---------------------------------------------------------------- keyboards

/// crates/top-io/src/lib.rs "Homebrew PS/2": an ordinary device frame on the clock/data pair
/// with a positive half period. A zero half period is a configuration the
/// composition can pass; it must not stall `advance`.
#[test]
fn ps2_zero_half_period_still_delivers_a_frame() {
    let mut cfg = config();
    cfg.ps2_half = 0;
    let mut r = Rig::with(cfg);
    r.attach(PortId::One, single(Accessory::Ps2Low, 0), 1);
    r.event(PortId::One, Event::Ps2Byte(0x1c), 2);
    r.advance(10_000);
    assert_eq!(
        r.r(DATA[0], 10_001) & 3,
        3,
        "lines released after the frame"
    );
    assert_eq!(r.io.next_output_change(), Time::md(u64::MAX));
}

/// crates/top-io/src/lib.rs "Homebrew PS/2" with [PS2]: data is sampled on clock falling
/// edges; while the host holds the clock low the device produces no clock.
/// After release the whole frame arrives: start 0, LSB first, odd parity,
/// stop 1.
#[test]
fn ps2_host_clock_inhibit_defers_the_frame_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::One, single(Accessory::Ps2Low, 0), 1);
    r.w(DATA[0], 0, 2);
    r.w(CTRL[0], 0x01, 2); // host drives the clock line low
    r.event(PortId::One, Event::Ps2Byte(0x1c), 3);
    r.advance(50_000);
    assert_eq!(r.io.next_output_change(), Time::md(u64::MAX), "no clocking");
    r.w(CTRL[0], 0, 50_000); // release
    let mut sampled = Vec::new();
    let mut clock_high = true;
    for at in 50_001..120_000 {
        let pins = r.r(DATA[0], at);
        let clock = pins & 1 != 0;
        if clock_high && !clock {
            sampled.push(pins >> 1 & 1);
        }
        clock_high = clock;
    }
    // 0x1c = 0001_1100: LSB first 0,0,1,1,1,0,0,0; three ones -> parity 0.
    assert_eq!(sampled, [0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 1]);
}

fn keyboard_nibbles(r: &mut Rig, start: u64, count: u64) -> Vec<u8> {
    let ack = u64::from(r.io.config().keyboard_ack);
    r.w(DATA[0], 0x60, start);
    r.w(CTRL[0], 0x60, start);
    r.w(DATA[0], 0x20, start + 10);
    assert_eq!(r.r(DATA[0], start + 11) & 15, 1, "selected ID");
    let mut at = start + 20;
    let mut out = Vec::new();
    for idx in 0..count {
        let tr = if idx % 2 == 0 { 0 } else { 0x20 };
        r.w(DATA[0], tr, at);
        assert_eq!(r.r(DATA[0], at + ack + 1) & 0x10, tr >> 1);
        out.push(r.r(DATA[0], at + ack + 1) & 15);
        at += ack + 10;
    }
    r.w(DATA[0], 0x60, at);
    out
}

/// crates/top-io/src/lib.rs "Saturn keyboard" and U-0172 interim: one key event per packet,
/// retained on a partial read that stops before the key code, consumed once
/// both code nibbles were read even if the trailer is skipped.
#[test]
fn saturn_keyboard_event_consumed_once_code_nibbles_read_u0172() {
    let mut r = Rig::new();
    r.attach(PortId::One, single(Accessory::SaturnKeyboard, 0), 1);
    r.event(
        PortId::One,
        Event::SaturnKey {
            code: 0x45,
            down: true,
        },
        2,
    );
    r.event(
        PortId::One,
        Event::SaturnKey {
            code: 0x45,
            down: false,
        },
        3,
    );
    assert_eq!(keyboard_nibbles(&mut r, 100, 9)[7..], [14, 4]); // stops before code low
    assert_eq!(keyboard_nibbles(&mut r, 2_000, 10)[7..], [14, 4, 5]); // code read
    assert_eq!(keyboard_nibbles(&mut r, 4_000, 10)[7..], [7, 4, 5]); // break next
    assert_eq!(keyboard_nibbles(&mut r, 6_000, 12)[7..], [6, 0, 0, 0, 1]); // queue empty
}

// ---------------------------------------------------------------- guns

/// crates/top-io/src/lib.rs "Light guns", Justifier row: TL 1 resets/disables acquisition, TL
/// 0 enables it, and a change of TR selection keeps it armed. Releasing the
/// command lines to inputs is not a valid arm.
#[test]
fn justifier_acquisition_needs_driven_arm_on_the_selected_gun_single_source() {
    let mut r = Rig::new();
    r.attach(PortId::Two, single(Accessory::Justifier, 0), 1);
    for secondary in [false, true] {
        r.event(
            PortId::Two,
            Event::Gun {
                secondary,
                input: GunInput {
                    x: 10,
                    y: 10,
                    offscreen: false,
                    buttons: 0,
                },
            },
            1,
        );
    }
    r.w(CTRL[1], 0xb0, 2);
    r.w(DATA[1], 0x10, 3);
    r.w(DATA[1], 0x00, 4); // armed, primary
    r.w(DATA[1], 0x20, 5); // TR selects secondary: still armed
    r.io.beam(10, 10, 10, &mut r.lines);
    r.w(DATA[1], 0x30, 100);
    r.w(DATA[1], 0x20, 101); // armed, secondary
    r.w(CTRL[1], 0x80, 102); // TR/TL released to inputs
    r.io.beam(10, 10, 110, &mut r.lines);
    r.w(CTRL[1], 0xb0, 200);
    r.w(DATA[1], 0x30, 201);
    r.w(DATA[1], 0x20, 202); // armed again, secondary
    r.io.beam(10, 10, 210, &mut r.lines);
    r.advance(1_000);
    assert_eq!(r.hl(), [(15, 0), (55, 1), (215, 0), (255, 1)]);
}

/// crates/top-io/src/lib.rs "Pointer and beam contract": an offscreen pointer has no target
/// raster event, and a queued pulse survives a scheduler cut and a restore.
#[test]
fn menacer_offscreen_has_no_event_and_queued_pulse_survives_restore() {
    let mut r = Rig::new();
    r.attach(PortId::Two, single(Accessory::Menacer, 0), 1);
    r.w(CTRL[1], 0xb0, 2);
    r.w(DATA[1], 0x20, 2);
    let mut input = GunInput {
        x: 30,
        y: 40,
        offscreen: true,
        buttons: 0,
    };
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input,
        },
        3,
    );
    for (i, y) in (0_u64..).zip(33..=40) {
        assert_eq!(r.io.gun_targets(y).next(), None);
        r.io.beam(30, y, 10 + i, &mut r.lines);
    }
    r.advance(1_000);
    assert!(r.hl().is_empty());
    input.offscreen = false;
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input,
        },
        1_000,
    );
    assert_eq!(r.io.gun_targets(32).next(), None);
    assert_eq!(r.io.gun_targets(41).next(), None);
    for (i, y) in (0_u64..).zip(33..=40) {
        assert!(r.io.gun_targets(y).eq([30]));
        r.io.beam(30, y, 1_010 + i, &mut r.lines);
    }
    assert_eq!(r.io.gun_targets(40).next(), None);
    r.restore(); // pulse queued for 1_022, not yet started
    r.advance(1_030);
    r.restore(); // pulse active
    r.advance(2_000);
    assert_eq!(r.hl(), [(1_022, 0), (1_062, 1)]);
}

/// crates/top-io/src/lib.rs Menacer row: TR low asserts the reset command, and a long command
/// selects button sensing. Neither state offers a raster target, so the
/// composition schedules no detection for it (reference 160 F4).
#[test]
fn menacer_offers_no_target_during_a_reset_command_or_in_button_mode() {
    let mut r = Rig::new();
    r.attach(PortId::Two, single(Accessory::Menacer, 0), 1);
    r.w(CTRL[1], 0xb0, 2);
    r.w(DATA[1], 0x20, 2); // TR high, TL low: sensing.
    let input = GunInput {
        x: 30,
        y: 40,
        offscreen: false,
        buttons: 0,
    };
    r.event(
        PortId::Two,
        Event::Gun {
            secondary: false,
            input,
        },
        3,
    );
    r.advance(50);
    assert!(r.io.gun_targets(40).eq([30]));
    r.w(DATA[1], 0x10, 100); // TR low with TL high: a long command starts.
    r.advance(150);
    assert_eq!(r.io.gun_targets(40).next(), None);
    r.w(DATA[1], 0x30, 600); // Held past long_reset: button sensing.
    r.advance(650);
    assert_eq!(r.io.gun_targets(40).next(), None);
    r.w(DATA[1], 0, 700); // A short command returns to sensing.
    r.w(DATA[1], 0x20, 900);
    r.advance(950);
    assert!(r.io.gun_targets(40).eq([30]));
}

// ---------------------------------------------------------------- determinism / state

/// ADR-0002/ADR-0005: an event earlier than the reached time is refused and
/// changes nothing, so a replay cannot depend on late delivery.
#[test]
fn past_host_events_are_refused_without_effect() {
    let mut r = Rig::new();
    r.attach(PortId::One, single(Accessory::Pad3, 0), 1);
    r.w(CTRL[0], 0x40, 1);
    r.w(DATA[0], 0x40, 1);
    r.advance(100);
    let mut before = Bytes::default();
    r.io.snapshot().put(&mut before);
    assert!(
        !r.io
            .event(PortId::One, Event::Pad(buttons::UP), 50, &mut r.lines)
    );
    let mut after = Bytes::default();
    r.io.snapshot().put(&mut after);
    assert_eq!(before.0, after.0);
    assert_eq!(r.r(DATA[0], 101) & 1, 1);
}

/// ADR-0003 validation: scalars whose register histories disagree with the
/// configuration they are loaded under are refused.
#[test]
fn validate_refuses_scalars_from_another_identity() {
    let r = Rig::new();
    let mut other = config();
    other.identity.pal = true;
    assert!(Io::validate(&r.io.snapshot(), &other).is_err());
    assert!(Io::validate(&r.io.snapshot(), r.io.config()).is_ok());
}

/// crates/top-io/src/lib.rs V11/V12: a first TL-low command arms, including a direction-only
/// write that drives an existing Data latch. TH and /HL routing do not gate it.
#[test]
fn justifier_level_gate_data_control_and_individual_releases_single_source() {
    for latch_first in [false, true] {
        let mut r = Rig::new();
        r.attach(PortId::Two, single(Accessory::Justifier, 0), 1);
        // Preload without a gun attached, so V11 has no preceding TL-high
        // command on this attachment. V12 writes the latch with pins inputs.
        if latch_first {
            r.w(DATA[1], 0x00, 2);
            assert_eq!(r.io.gun_targets(20).next(), None);
            r.w(CTRL[1], 0xb0, 3);
        } else {
            r.attach(PortId::Two, single(Accessory::Empty, 0), 2);
            r.w(CTRL[1], 0xb0, 3);
            r.w(DATA[1], 0x00, 4);
            r.attach(PortId::Two, single(Accessory::Justifier, 0), 5);
            r.w(DATA[1], 0x00, 6);
        }
        r.event(
            PortId::Two,
            Event::Gun {
                secondary: false,
                input: GunInput {
                    x: 10,
                    y: 20,
                    offscreen: false,
                    buttons: 0,
                },
            },
            7,
        );
        r.advance(8);
        assert!(r.io.gun_targets(20).eq([10]));
        r.w(DATA[1], 0x40, 10); // TH latch only
        r.advance(11);
        assert!(r.io.gun_targets(20).eq([10]));
        r.w(CTRL[1], 0x30, 11); // /HL disconnected, still armed
        r.advance(12);
        assert!(r.io.gun_targets(20).eq([10]));
        for (index, control) in [0x90, 0xa0].into_iter().enumerate() {
            let at = 20 + u64::try_from(index).unwrap() * 10;
            r.w(CTRL[1], control, at); // release TR or TL individually
            r.advance(at + 1);
            assert_eq!(r.io.gun_targets(20).next(), None);
            r.w(CTRL[1], 0xb0, at + 1);
            r.advance(at + 2);
            assert!(r.io.gun_targets(20).eq([10]));
        }
        r.io.beam(10, 20, 50, &mut r.lines);
        r.advance(100);
        assert_eq!(r.hl(), [(55, 0), (95, 1)]);
    }
}
