// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use top_bus::{Apply, Event, Flow, ProbeEvent};
use top_mikey::Mikey;

use super::*;
use crate::lynx::tests::boot;

const A: LynxSeat = LynxSeat::A;
const B: LynxSeat = LynxSeat::B;
const IDLE: &[u8] = &[0x4c, 0x00, 0xfe];
const TURBO_EDGE: u64 = 15;
const RXRDY: u8 = 0x40;
const PARERR: u8 = 0x10;
const OVERRUN: u8 = 0x08;
const FRAMERR: u8 = 0x04;
const RXBRK: u8 = 0x02;
const EVEN_OPEN: u8 = 0x15;
const TXBRK: u8 = 0x02;

fn pair(codes: [&[u8]; 2], configure: impl Fn(LynxSeat, &mut Mikey)) -> System<LynxLink> {
    let seats = [A, B].map(|seat| {
        let model = if seat == A {
            crate::lynx::LynxModel::LynxI
        } else {
            crate::lynx::LynxModel::LynxII
        };
        let mut board = boot(
            model,
            408 + u64::from(seat as u8),
            codes[seat.index()],
            &vec![0; 65536],
        );
        let mikey = &mut board.machine.sys.bus.mikey;
        *mikey = Mikey::power_on(seat == B, 0);
        configure(seat, mikey);
        board
    });
    System::lynx_link_from_seats(seats, NonZeroU64::MIN).unwrap()
}

fn turbo(mikey: &mut Mikey, control: u8) {
    mikey.write(0x9c, 0x10, false);
    mikey.write(0x8c, control, false);
}

fn aligned_pair() -> System<LynxLink> {
    pair([IDLE; 2], |seat, mikey| {
        turbo(mikey, EVEN_OPEN);
        mikey.write(0x8d, if seat == A { 0xaa } else { 0xcc }, false);
    })
}

fn timer4(mikey: &mut Mikey, backup: u8) {
    mikey.write(0x10, backup, false);
    mikey.write(0x12, backup, false);
    mikey.write(0x11, 0x18, false);
}

fn frame_timers(mikey: &mut Mikey, backup: u8) {
    mikey.write(0, backup, false);
    mikey.write(1, 0x18, false);
    mikey.write(8, 104, false);
    mikey.write(9, 0x9f, false);
    mikey.write(0xb0, 0x5a, false);
}

fn rx(s: &System<LynxLink>, seat: LynxSeat) -> (u8, u8) {
    (
        s.lynx_link_peek(seat, 0xfd8c),
        s.lynx_link_peek(seat, 0xfd8d),
    )
}

fn positional(s: &System<LynxLink>) -> Vec<u8> {
    let mut bytes = vec![0; s.lynx_link_positional_len()];
    s.lynx_link_encode(&mut bytes, &mut s.state_scratch())
        .unwrap();
    bytes
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Output {
    pictures: Vec<(LynxSeat, Time, u64)>,
    pcm: [Vec<(u64, [i16; 2])>; MAX_SEATS],
}

impl LynxLinkOutput for Output {
    fn picture(&mut self, seat: LynxSeat, picture: LynxLinkPicture<'_>) {
        self.pictures
            .push((seat, picture.at, top_state::xxh64(0, picture.pixels)));
    }

    fn pcm(&mut self, seat: LynxSeat, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm[seat.index()].extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn advance<const REVERSE: bool>(
    s: &mut System<LynxLink>,
    edge: u64,
    out: &mut impl LynxLinkOutput,
) {
    let target = Time::lynx(edge);
    let mut recovery = s.slot();
    assert!(
        matches!(s.run_link_output::<REVERSE>(target, &mut recovery, out), RunOutcome::Reached(cut) if cut == target)
    );
}

fn until(s: &mut System<LynxLink>, edge: u64) {
    advance::<false>(s, edge, &mut ());
}

#[test]
fn lynx_link_reversed_seat_order_invariance() {
    let make = || {
        pair(
            [
                &[0xa9, 23, 0x8d, 0x22, 0xfd, 0x80, 0xfe],
                &[0xa9, 51, 0x8d, 0x22, 0xfd, 0x80, 0xfe],
            ],
            |seat, mikey| {
                frame_timers(mikey, if seat == A { 189 } else { 126 });
                timer4(mikey, 1);
                mikey.write(0x8c, EVEN_OPEN, false);
                mikey.write(0x8d, if seat == A { 0xaa } else { 0xcc }, false);
            },
        )
    };
    let mut forward = make();
    let mut reverse = make();
    let mut a = Output::default();
    let mut b = Output::default();
    for cut in [1, 256, 511, 512, 800, 2000, 3072, 213_376, 319_216] {
        advance::<false>(&mut forward, cut, &mut a);
        advance::<true>(&mut reverse, cut, &mut b);
        assert_eq!(forward.lynx_link_wire(), reverse.lynx_link_wire());
        assert_eq!(positional(&forward), positional(&reverse));
    }
    assert_eq!(a, b);
    assert!(!a.pictures.is_empty());
    assert!(a.pcm[0].iter().any(|(_, frame)| *frame != [0, 0]));
    assert_ne!(a.pcm[0], a.pcm[1]);
}

#[test]
fn lynx_link_wired_and_contention_and_local_echo() {
    let mut aligned = aligned_pair();
    until(&mut aligned, 192);
    for seat in [A, B] {
        let (status, data) = rx(&aligned, seat);
        assert_eq!(status & (RXRDY | PARERR | FRAMERR | RXBRK | 1), RXRDY);
        assert_eq!(data, 0x88);
    }

    let mut offset = pair([IDLE; 2], |seat, mikey| {
        turbo(mikey, EVEN_OPEN);
        if seat == A {
            mikey.write(0x8d, 0xaa, false);
        }
    });
    until(&mut offset, 16);
    offset.machine.sys.seats[B.index()]
        .bus
        .mikey
        .write(0x8d, 0x03, false);
    until(&mut offset, 192);
    for seat in [A, B] {
        let (status, data) = rx(&offset, seat);
        assert_eq!(
            status & (RXRDY | PARERR | FRAMERR | RXBRK),
            RXRDY | PARERR | FRAMERR
        );
        assert_eq!(data, 0x02);
    }

    let mut ttl = pair([IDLE; 2], |seat, mikey| {
        turbo(mikey, if seat == A { EVEN_OPEN & !4 } else { EVEN_OPEN });
        if seat == A {
            mikey.write(0x8d, 0x96, false);
        }
    });
    until(&mut ttl, 192);
    assert_eq!(ttl.lynx_link_wire(), (true, None));
    assert_eq!(rx(&ttl, A).1, 0x96);
    assert_ne!(rx(&ttl, A).0 & RXRDY, 0);
    assert_eq!(rx(&ttl, B).0 & RXRDY, 0);

    // Seat B has an unread peer frame when it transmits its own byte.
    let mut queued = pair([IDLE; 2], |seat, mikey| {
        turbo(mikey, EVEN_OPEN);
        if seat == A {
            mikey.write(0x8d, 0xaa, false);
        }
    });
    until(&mut queued, 208);
    queued.machine.sys.seats[B.index()]
        .bus
        .mikey
        .write(0x8d, 0x55, false);
    until(&mut queued, 400);
    assert_eq!(rx(&queued, B).0 & (RXRDY | OVERRUN), RXRDY);
    let uart = &mut queued.machine.sys.seats[B.index()].bus.mikey;
    assert_eq!(uart.read_bus(0x8d, false, true), 0xaa);
    assert_eq!(uart.read_bus(0x8d, false, true), 0x55);
    assert_eq!(uart.read(0x8c, false, true) & RXRDY, 0);

    // Guest writes TXBRK and reads NOEXP. The peer observes the break only
    // after the CPU strobe's tick and sees both framing and break status.
    let brake = &[
        0xa9,
        EVEN_OPEN | TXBRK,
        0x8d,
        0x8c,
        0xfd,
        0xad,
        0x8b,
        0xfd,
        0x85,
        0x40,
        0x80,
        0xfe,
    ];
    let mut linked = pair([brake, IDLE], |_, mikey| turbo(mikey, EVEN_OPEN));
    let mut inspect = Inspect::trace(Watch::new(0xfd8c), TableKind::Exact);
    inspect.stopping = true;
    let mut recovery = linked.slot();
    let mut endpoint = linked.slot();
    let RunOutcome::Stopped { cut, .. } =
        linked.run_lynx_link_stoppable(&mut inspect, Time::lynx(512), &mut recovery, &mut endpoint)
    else {
        panic!("expected break write");
    };
    assert_eq!(linked.lynx_link_wire(), (true, None));
    until(&mut linked, cut.edge + 1);
    assert_eq!(linked.lynx_link_wire(), (true, Some(cut.edge + 1)));
    until(&mut linked, cut.edge + 2);
    assert_eq!(linked.lynx_link_wire(), (false, None));
    until(&mut linked, cut.edge + 256);
    assert_eq!(
        rx(&linked, B).0 & (RXRDY | FRAMERR | RXBRK),
        RXRDY | FRAMERR | RXBRK
    );
    assert_eq!(linked.lynx_link_peek(A, 0x40) & 4, 0);
    assert_eq!(linked.lynx_link_peek(B, 0xfd8b) & 4, 0);
    linked.lynx_link_set_connected(B, false);
    assert_eq!(linked.lynx_link_peek(B, 0xfd8b) & 4, 4);
}

#[test]
fn lynx_link_mixed_baud_and_mixed_refresh_rates() {
    for stalled in [false, true] {
        let mut s = pair([IDLE; 2], |seat, mikey| {
            if seat == A || !stalled {
                frame_timers(mikey, if seat == A { 189 } else { 126 });
            }
            timer4(mikey, u8::from(seat == B));
            mikey.write(0x8c, EVEN_OPEN & !4, false);
            mikey.write(0x8d, if seat == A { 0xaa } else { 0xcc }, false);
        });
        until(&mut s, TURBO_EDGE + 1);
        let target = s.next_frame_cut().edge;
        assert_eq!(target, TURBO_EDGE + 319_200);
        until(&mut s, 1600);
        assert_ne!(rx(&s, A).0 & RXRDY, 0);
        assert_eq!(rx(&s, B).0 & RXRDY, 0);
        let mut output = Output::default();
        advance::<false>(&mut s, target, &mut output);
        let expected = if stalled {
            Vec::new()
        } else {
            vec![(B, Time::lynx(TURBO_EDGE + 213_360))]
        };
        assert_eq!(
            output
                .pictures
                .iter()
                .map(|&(seat, at, _)| (seat, at))
                .collect::<Vec<_>>(),
            expected
        );
        assert!(
            output.pcm[0]
                .iter()
                .map(|frame| frame.0)
                .eq(output.pcm[1].iter().map(|frame| frame.0))
        );
        assert_eq!(output.pcm[0].first().unwrap().0, 4);
        assert_eq!(output.pcm[0].last().unwrap().0, 956);
        assert_eq!(rx(&s, A).1, 0xaa);
        assert_eq!(rx(&s, B).1, 0xcc);

        let machine = &s.machine.sys;
        let panel = machine.link.panels[B.index()];
        let back = panel.back();
        let pixels = &machine.pictures[B.index()].bytes()[back..back + PANEL_BYTES];
        assert_eq!(pixels.iter().any(|&byte| byte != 0), !stalled);
        let mut slot = s.slot();
        s.save(&mut slot).unwrap();
        let mut first = Output::default();
        let next = TURBO_EDGE + 2 * 213_360 + 1;
        advance::<false>(&mut s, next, &mut first);
        let endpoint = positional(&s);
        s.load(&mut slot).unwrap();
        let mut replay = Output::default();
        advance::<true>(&mut s, next, &mut replay);
        assert_eq!(replay, first);
        assert_eq!(positional(&s), endpoint);
    }
}

#[test]
fn lynx_link_mid_byte_stop_and_restore() {
    let mut straight = aligned_pair();
    until(&mut straight, 650);
    let mut split = aligned_pair();
    until(&mut split, 80);
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mid_byte = positional(&split);

    until(&mut split, 650);
    assert_eq!(positional(&split), positional(&straight));
    split.load(&mut slot).unwrap();
    assert_eq!(positional(&split), mid_byte);
    let mut scratch = split.state_scratch();
    until(&mut split, 650);
    let live = positional(&split);
    assert!(
        split
            .lynx_link_decode(&mid_byte[..mid_byte.len() - 1], &mut scratch)
            .is_err()
    );
    assert_eq!(positional(&split), live);
    let link = split.machine.sys.link;
    split.machine.sys.link.staged_high[A.index()] = false;
    let mismatched_wire = positional(&split);
    split.machine.sys.link = link;
    assert_eq!(
        split.lynx_link_decode(&mismatched_wire, &mut scratch),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(positional(&split), live);

    split.lynx_link_decode(&mid_byte, &mut scratch).unwrap();
    until(&mut split, 650);
    assert_eq!(positional(&split), live);
    let mut tools = split.lynx_link_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    match split.lynx_link_save_file(&mut file, &mut tools) {
        Ok(len) => {
            until(&mut split, 700);
            split.lynx_link_load_file(&file[..len], &mut tools).unwrap();
            assert_eq!(positional(&split), live);
            assert!(
                split
                    .lynx_link_load_file(&file[..len - 1], &mut tools)
                    .is_err()
            );
        }
        // The coordinated schema registration is outside #410's file scope.
        Err(Error::SchemaDrift(key)) => assert_eq!(key.tag, *b"LXLK"),
        Err(error) => panic!("unexpected File encode error: {error:?}"),
    }
    assert_eq!(positional(&split), live);
}

#[derive(Default)]
struct Watch {
    address: Option<u32>,
    cycles: Vec<(u8, Event)>,
}

impl Watch {
    fn new(address: u32) -> Self {
        Self {
            address: Some(address),
            ..Self::default()
        }
    }
}

impl Observer for Watch {
    const ENABLED: bool = true;
    type Reason = Vec<RuleMatch<()>>;

    fn event(&mut self, master: u8, event: &Event) {
        self.cycles.push((master, *event));
    }

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, probe: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Before { addr, .. } = *probe
            && self.address == Some(addr)
            && !resumed
        {
            return Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: (),
            }]);
        }
        Flow::Continue
    }
}

impl Rewind for Watch {
    type Mark = usize;

    fn mark(&mut self) -> Self::Mark {
        self.cycles.len()
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.cycles.truncate(*mark);
    }
}

#[test]
fn lynx_tie_comlynx_wire_snapshot_and_contention() {
    let t = TURBO_EDGE;
    let mut straight = aligned_pair();
    let mut split = aligned_pair();
    let mut inspect = Inspect::trace(Watch::default(), TableKind::Exact);
    inspect.stopping = true;
    let mut recovery = split.slot();
    let mut endpoint = split.slot();
    let mut saved = split.slot();
    let mut whole = Output::default();
    let mut pieces = Output::default();
    until(&mut split, t - 1);
    assert_eq!(split.lynx_link_wire(), (true, None));
    for (edge, wire) in [
        (t, (true, None)),
        (t + 1, (true, Some(t + 1))),
        (t + 2, (false, None)),
    ] {
        advance::<false>(&mut straight, edge, &mut whole);
        assert!(
            matches!(split.run_lynx_link_stoppable(&mut inspect, Time::lynx(edge), &mut recovery, &mut endpoint), RunOutcome::Reached(cut) if cut.edge == edge)
        );
        assert_eq!(split.lynx_link_wire(), wire);
        assert_eq!(positional(&split), positional(&straight));
        split.save(&mut saved).unwrap();
        split.load(&mut saved).unwrap();
    }
    let stop = t + 11 * 16;
    until(&mut split, stop);
    assert_eq!(rx(&split, A).0 & RXRDY, 0);
    assert_eq!(rx(&split, B).0 & RXRDY, 0);
    advance::<true>(&mut split, 650, &mut pieces);
    advance::<false>(&mut straight, 650, &mut whole);
    assert_eq!(rx(&split, A).1, 0x88);
    assert_eq!(rx(&split, B).1, 0x88);
    assert_eq!(positional(&straight), positional(&split));
    assert_eq!(whole, pieces);
}

fn link_with_seats(count: usize, anchor: LynxSeat) -> System<LynxLink> {
    let cart = vec![0; 65_536];
    let code = [0xa9, 23, 0x8d, 0x22, 0xfd, 0x80, 0xfe];
    let boards = LynxSeat::ALL[..count].iter().map(|&seat| {
        let mut board = boot(super::super::LynxModel::LynxII, 410, &code, &cart);
        let mut mikey = Mikey::power_on(true, 0);
        let backup = if seat == anchor { 126 } else { 189 };
        frame_timers(&mut mikey, backup);
        mikey.write(2, backup, false);
        mikey.write(10, 104, false);
        turbo(&mut mikey, EVEN_OPEN);
        if matches!(seat, LynxSeat::A | LynxSeat::H) {
            mikey.write(0x8d, if seat == A { 0xaa } else { 0xcc }, false);
        }
        board.machine.sys.bus.mikey = mikey;
        board
    });
    System::lynx_link_from_seats_with_anchor(boards, anchor, NonZeroU64::MIN).unwrap()
}

#[test]
fn eight_seats_reverse_order_and_mid_byte_restore() {
    let make = || link_with_seats(8, LynxSeat::F);
    let mut straight = make();
    let mut split = make();
    let target = straight.next_frame_cut().edge + 1;
    let (mut whole, mut restored) = (Output::default(), Output::default());
    advance::<false>(&mut straight, target, &mut whole);
    advance::<true>(&mut split, 80, &mut restored);
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let checkpoint = positional(&split);

    advance::<true>(&mut split, target, &mut ());
    assert_eq!(positional(&straight), positional(&split));
    for seat in LynxSeat::ALL {
        assert_eq!(rx(&split, seat).1, 0x88);
    }
    split.load(&mut slot).unwrap();
    assert_eq!(positional(&split), checkpoint);
    advance::<true>(&mut split, target, &mut restored);
    assert_eq!(whole, restored);
    assert_eq!(positional(&straight), positional(&split));
    assert_eq!(restored.pcm[0].len(), restored.pcm[7].len());
    assert!(!restored.pictures.is_empty());

    let live = positional(&split);
    let original = split.machine.sys.link;
    let mut scratch = split.state_scratch();
    for (count, anchor) in [(7, 5), (9, 5), (8, 4), (8, 8)] {
        split.machine.sys.link.seat_count = count;
        split.machine.sys.link.anchor_seat = anchor;
        let corrupt = positional(&split);
        split.machine.sys.link = original;
        assert_eq!(
            split.lynx_link_decode(&corrupt, &mut scratch),
            Err(StateError::InvalidScalar)
        );
        assert_eq!(positional(&split), live);
    }
}

/// Single-thread workload with independent UART echo, independently timed
/// LCD panels and exact PCM. Run in release mode with output capture disabled.
#[test]
#[ignore = "manual release-mode Lynx throughput measurement"]
fn lynx_link_four_seat_throughput() {
    extern crate std;

    struct Bench;
    impl LynxLinkOutput for Bench {
        fn picture(&mut self, _: LynxSeat, picture: LynxLinkPicture<'_>) {
            core::hint::black_box(picture.pixels);
        }

        fn pcm(&mut self, _: LynxSeat, batch: PcmBatch<'_>) {
            core::hint::black_box(batch.frames);
        }
    }

    let mut system = link_with_seats(4, LynxSeat::D);
    let mut recovery = system.slot();
    let start = std::time::Instant::now();
    for _ in 0..120 {
        let cut = system.next_frame_cut();
        assert!(matches!(
            system.run_lynx_link_with_output(cut, &mut recovery, &mut Bench),
            RunOutcome::Reached(reached) if reached == cut
        ));
    }
    let wall = start.elapsed().as_secs_f64();
    let ticks = system.cut().edge;
    #[allow(clippy::cast_precision_loss, clippy::float_arithmetic)]
    let throughput = ticks as f64 / 16_000_000.0 / wall;
    std::println!(
        "ComLynx seats=4 ticks={ticks} wall={wall:.6}s throughput={throughput:.2}x (minimum 1x, target 2x)"
    );
    assert!(throughput >= 1.0, "4-seat ComLynx ran below real time");
}
