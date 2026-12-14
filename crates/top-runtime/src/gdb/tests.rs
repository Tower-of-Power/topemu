// SPDX-License-Identifier: MPL-2.0
//! Tests for the read-only GDB stub: protocol framing over loopback TCP
//! and an end-to-end session against a self-authored tiny 68000 ROM.

use std::{
    io::{self, Cursor, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use top_core::{Board, Md, MdOptions, Play, System};
use top_host_api::Probe;
use top_session::{DebugSession, M68K_SPACE};

use super::{
    GdbServer,
    m68k::{self, TARGET_XML},
    protocol::{Connection, PacketEvent, checksum, escape_payload, frame_packet, unescape_payload},
};

fn tcp_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(addr).unwrap();
    let (server, _) = listener.accept().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    (server, client)
}

fn read_framed_raw(stream: &mut TcpStream) -> Vec<u8> {
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte).unwrap();
        if byte[0] == b'$' {
            break;
        }
    }
    let mut raw = Vec::new();
    loop {
        stream.read_exact(&mut byte).unwrap();
        if byte[0] == b'#' {
            break;
        }
        raw.push(byte[0]);
    }
    let mut sum = [0u8; 2];
    stream.read_exact(&mut sum).unwrap();
    let expected = u8::from_str_radix(std::str::from_utf8(&sum).unwrap(), 16).unwrap();
    assert_eq!(checksum(&raw), expected);
    unescape_payload(&raw).unwrap()
}

#[test]
fn checksum_and_framing_match_the_specification() {
    assert_eq!(checksum(b""), 0);
    assert_eq!(checksum(b"?"), 0x3f);
    assert_eq!(frame_packet(b"?"), b"$?#3f");
    assert_eq!(frame_packet(b""), b"$#00");
}

#[test]
fn escaping_covers_the_escaped_bytes_and_round_trips() {
    for payload in [&b"$#}"[..], b"a*b", b"plain", b"\x03\x7d"] {
        let escaped = escape_payload(payload);
        assert_eq!(unescape_payload(&escaped).unwrap(), payload);
    }
    assert_eq!(unescape_payload(b"ab}"), None);
    let framed = frame_packet(b"$");
    assert_eq!(framed[1], b'}');
    // '$' escapes to 0x24 ^ 0x20 = 0x04, preceded by '}'.
    assert_eq!(framed[2], b'$' ^ 0x20);
}

#[test]
fn nack_resends_the_packet() {
    let (server_stream, mut client) = tcp_pair();
    let mut server = Connection::new(server_stream);
    let handle = thread::spawn(move || {
        server.send_packet(b"hello").unwrap();
        server
    });
    assert_eq!(read_framed_raw(&mut client), b"hello");
    client.write_all(b"-").unwrap();
    assert_eq!(read_framed_raw(&mut client), b"hello");
    client.write_all(b"+").unwrap();
    let _ = handle.join().unwrap();
}

#[test]
fn bad_checksum_is_nacked_and_the_resend_is_accepted() {
    let (server_stream, mut client) = tcp_pair();
    let handle = thread::spawn(move || {
        let mut server = Connection::new(server_stream);
        server.read_packet().unwrap()
    });
    client.write_all(b"$?#00").unwrap();
    let mut nack = [0u8; 1];
    client.read_exact(&mut nack).unwrap();
    assert_eq!(nack[0], b'-');
    client.write_all(b"$?#3f").unwrap();
    let mut ack = [0u8; 1];
    client.read_exact(&mut ack).unwrap();
    assert_eq!(ack[0], b'+');
    assert_eq!(
        handle.join().unwrap(),
        Some(PacketEvent::Packet(b"?".to_vec()))
    );
}

#[test]
fn oversized_packet_is_rejected() {
    let data = format!("${}#{:02x}", "a".repeat(17 * 1024), 0);
    let mut conn = Connection::new(Cursor::new(data.into_bytes()));
    let error = conn.read_packet().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn target_xml_declares_eighteen_registers() {
    assert!(TARGET_XML.contains("<architecture>m68k</architecture>"));
    assert!(TARGET_XML.contains("org.gnu.gdb.m68k.core"));
    assert_eq!(TARGET_XML.matches("<reg ").count(), 18);
    for name in ["d0", "d7", "a0", "a5", "fp", "sp", "ps", "pc"] {
        assert!(
            TARGET_XML.contains(&format!("name=\"{name}\"")),
            "missing {name}"
        );
    }
}

#[test]
fn target_xml_chunks_with_m_then_l() {
    let total = TARGET_XML.len();
    let first = m68k::features_read("qXfer:features:read:target.xml:0,10");
    assert_eq!(first, format!("m{}", &TARGET_XML[..0x10]));
    let last_offset = total - 3;
    let last = m68k::features_read(&format!(
        "qXfer:features:read:target.xml:{last_offset:x},10"
    ));
    assert_eq!(last, format!("l{}", &TARGET_XML[last_offset..]));
    assert_eq!(
        m68k::features_read("qXfer:features:read:target.xml:fffff,10"),
        "l"
    );
    assert_eq!(
        m68k::features_read("qXfer:features:read:target.xml:zz,10"),
        "E22"
    );
    assert_eq!(m68k::features_read("qXfer:features:read:exec.xml:0,10"), "");
}

#[test]
fn non_loopback_bind_is_refused() {
    for addr in ["0.0.0.0:0", "[::]:0"] {
        let addr: SocketAddr = addr.parse().unwrap();
        let error = GdbServer::bind(addr).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{addr}");
    }
}

/// A tiny self-authored ROM: at `0x200`,
/// `MOVEQ #1,D0; MOVEQ #2,D1; ADD.L D1,D0; MOVE.W D0,($FF0000).L; BRA.S -2`.
fn tiny_rom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x400];
    rom[0..4].copy_from_slice(&0x00ff_fff0_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    let program: [u16; 7] = [0x7001, 0x7202, 0xd081, 0x33c0, 0x00ff, 0x0000, 0x60fe];
    for (offset, word) in program.iter().enumerate() {
        rom[0x200 + offset * 2..0x202 + offset * 2].copy_from_slice(&word.to_be_bytes());
    }
    rom
}

fn machine(rom: &[u8], id: u64) -> System<Md> {
    System::load_image(
        Board::EARLY_NTSC,
        rom,
        top_core::cartridge::Format::Raw,
        Box::new([]),
        &[],
        MdOptions::default(),
        std::num::NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

struct Client {
    stream: TcpStream,
    ack: bool,
}

/// Parse the register at `index` out of a `g` reply.
fn reg(g_reply: &str, index: usize) -> &str {
    &g_reply[index * 8..index * 8 + 8]
}

impl Client {
    fn connect(addr: SocketAddr) -> Self {
        let stream = TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        Self { stream, ack: true }
    }

    fn read_reply(&mut self) -> String {
        String::from_utf8(read_framed_raw(&mut self.stream)).unwrap()
    }

    fn roundtrip(&mut self, payload: &str) -> String {
        self.stream
            .write_all(&frame_packet(payload.as_bytes()))
            .unwrap();
        if self.ack {
            let mut byte = [0u8; 1];
            self.stream.read_exact(&mut byte).unwrap();
            assert_eq!(byte[0], b'+', "expected ack for {payload}");
        }
        let reply = self.read_reply();
        if self.ack {
            self.stream.write_all(b"+").unwrap();
        }
        reply
    }

    fn send_only(&mut self, payload: &str) {
        self.stream
            .write_all(&frame_packet(payload.as_bytes()))
            .unwrap();
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One sequential client session, end to end.
fn loopback_end_to_end_read_only_session() {
    let rom = tiny_rom();

    // Find, on a throwaway session, an address range with a readable
    // prefix shorter than the request and one that is fully unavailable,
    // so the memory expectations below do not hardcode bus holes.
    let probe_session = DebugSession::new(machine(&rom, 7));
    let mut prefix_case: Option<(u64, Vec<u8>, usize)> = None;
    for candidate in [0x3fe_u64, 0x7fe, 0x1ffe, 0xfffe, 0xffffe, 0x3f_fe] {
        let mut readable = Vec::new();
        for offset in 0..4_u64 {
            let mut byte = [0u8; 1];
            if probe_session
                .peek(M68K_SPACE, candidate + offset, &mut byte)
                .is_ok()
            {
                readable.push(byte[0]);
            } else {
                break;
            }
        }
        if !readable.is_empty() && readable.len() < 4 {
            prefix_case = Some((candidate, readable.clone(), readable.len()));
            break;
        }
    }
    let mut unavailable_case: Option<u64> = None;
    'search: for base in [
        0x00a1_0000_u64,
        0x0040_0000,
        0x0080_0000,
        0x00c0_0000,
        0x00e0_0000,
    ] {
        for offset in (0..0x2000).step_by(2) {
            let mut byte = [0u8; 1];
            if probe_session
                .peek(M68K_SPACE, base + offset, &mut byte)
                .is_err()
            {
                unavailable_case = Some(base + offset);
                break 'search;
            }
        }
    }
    drop(probe_session);

    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut session = DebugSession::new(machine(&rom, 1));
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);

    // A corrupt packet is NAKed, then a good one is accepted.
    client.stream.write_all(b"$?#00").unwrap();
    let mut nack = [0u8; 1];
    client.stream.read_exact(&mut nack).unwrap();
    assert_eq!(nack[0], b'-');
    assert_eq!(client.roundtrip("?"), "T05thread:1;");

    // Capability and thread queries.
    assert_eq!(
        client.roundtrip("qSupported"),
        "PacketSize=4000;QStartNoAckMode+;qXfer:features:read+;\
         vContSupported+;swbreak+;hwbreak+"
            .replace(' ', "")
    );
    assert_eq!(client.roundtrip("qAttached"), "1");
    assert_eq!(client.roundtrip("qC"), "QC1");
    assert_eq!(client.roundtrip("qfThreadInfo"), "m1");
    assert_eq!(client.roundtrip("qsThreadInfo"), "l");
    assert_eq!(client.roundtrip("Hg0"), "OK");
    assert_eq!(client.roundtrip("Hc-1"), "OK");
    assert_eq!(client.roundtrip("Hg1"), "OK");
    assert_eq!(client.roundtrip("Hg7"), "E22");
    assert_eq!(client.roundtrip("qSymbol::"), "OK");
    assert_eq!(client.roundtrip("qUnknownQuantum"), "");
    assert_eq!(client.roundtrip("vUnknown"), "");

    // target.xml chunking over the wire.
    let chunk = client.roundtrip("qXfer:features:read:target.xml:0,20");
    assert_eq!(chunk, format!("m{}", &TARGET_XML[..0x20]));
    let whole_len = TARGET_XML.len();
    assert_eq!(
        client.roundtrip(&format!("qXfer:features:read:target.xml:{whole_len:x},20")),
        "l"
    );

    // Registers at cut 0: PC is unavailable, never fabricated.
    let g = client.roundtrip("g");
    assert_eq!(g.len(), 18 * 8);
    assert_eq!(reg(&g, 17), "xxxxxxxx");
    assert_eq!(client.roundtrip("p11"), "xxxxxxxx");
    assert_eq!(client.roundtrip("p0"), reg(&g, 0));
    assert_eq!(client.roundtrip("p12"), "E22");

    // Switch to no-acknowledgement mode for the rest of the session.
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    assert_eq!(client.roundtrip("vCont?"), "vCont;c;C;s;S;t");

    // Read-only enforcement, before any execution.
    for packet in [
        "G0000",
        "P0,12",
        "Mff0000,1,aa",
        "Xff0000,1:aa",
        "c206",
        "s206",
    ] {
        assert_eq!(client.roundtrip(packet), "E30", "{packet}");
    }
    assert_eq!(client.roundtrip("Z2,206,2"), "");
    assert_eq!(client.roundtrip("Z3,206,2"), "");
    assert_eq!(client.roundtrip("Z4,206,2"), "");
    assert_eq!(client.roundtrip("z2,206,2"), "");
    assert_eq!(client.roundtrip("Z0,201,2"), "E22");
    assert_eq!(client.roundtrip("Z0,1000000,2"), "E22");

    // Memory reads at cut 0.
    assert_eq!(client.roundtrip("m200,0"), "");
    assert_eq!(client.roundtrip("m200,2"), "7001");
    assert_eq!(client.roundtrip("m200,1001"), "E22");
    assert_eq!(client.roundtrip("mzz,2"), "E22");
    assert!(prefix_case.is_some(), "no partial-read candidate found");
    if let Some((candidate, bytes, count)) = &prefix_case {
        let reply = client.roundtrip(&format!("m{candidate:x},4"));
        let expected: String = bytes.iter().fold(String::new(), |mut acc, byte| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{byte:02x}");
            acc
        });
        assert_eq!(reply.len(), count * 2, "prefix at {candidate:x}");
        assert_eq!(reply, expected);
    }
    assert!(unavailable_case.is_some(), "no unavailable candidate found");
    if let Some(candidate) = unavailable_case {
        assert_eq!(client.roundtrip(&format!("m{candidate:x},4")), "E14");
    }

    // Breakpoint at the MOVE.W ($206); a duplicate insert is idempotent.
    assert_eq!(client.roundtrip("Z0,206,2"), "OK");
    assert_eq!(client.roundtrip("Z0,206,2"), "OK");
    assert_eq!(client.roundtrip("Z1,206,2"), "OK");

    client.send_only("c");
    let stop = client.read_reply();
    assert!(stop.starts_with("T05thread:1;"), "{stop}");
    assert!(stop.contains("swbreak:"), "{stop}");
    let g = client.roundtrip("g");
    assert_eq!(reg(&g, 17), "00000206");
    // The ADD.L before the breakpoint has already executed.
    assert_eq!(reg(&g, 0), "00000003");
    assert_eq!(reg(&g, 1), "00000002");

    // Single-step executes the store.
    let step_stop = client.roundtrip("s");
    assert_eq!(step_stop, "T05thread:1;");
    let g = client.roundtrip("g");
    assert_eq!(reg(&g, 0), "00000003");
    assert_eq!(reg(&g, 17), "0000020c");
    assert_eq!(client.roundtrip("mff0000,2"), "0003");

    // Removing an unknown breakpoint is E01; known ones remove cleanly.
    assert_eq!(client.roundtrip("z0,300,2"), "E01");
    assert_eq!(client.roundtrip("z0,206,2"), "OK");
    assert_eq!(client.roundtrip("z1,206,2"), "OK");

    // Ctrl-C interrupts the BRA.S loop.
    client.send_only("c");
    client.stream.write_all(&[0x03]).unwrap();
    assert_eq!(client.read_reply(), "T02thread:1;");

    assert_eq!(client.roundtrip("C05;200"), "E30");
    assert_eq!(client.roundtrip("S05;200"), "E30");
    assert!(m68k::format_register(&[], m68k::REGISTER_COUNT).is_none());

    // Breakpoint left armed must be cleared on detach (`D`).
    assert_eq!(client.roundtrip("Z0,206,2"), "OK");
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);

    let mut session = handle.join().unwrap();
    assert_eq!(session.outside_writes(), 0);
    assert!(
        session.rules().is_empty(),
        "leaked rules: {:?}",
        session.rules()
    );

    // Play equivalence at the same cut.
    let cut = session.cut();
    let debug_hash = session.state_hash().unwrap();
    let mut reference = machine(&rom, 2);
    let mut recovery = reference.slot();
    assert_eq!(
        reference.run_until(&mut Play, cut, &mut recovery),
        top_core::RunOutcome::Reached(cut)
    );
    let (mut scratch, mut cache) = reference.hash_tools();
    let play_hash = reference.state_hash(&mut scratch, &mut cache).unwrap();
    assert_eq!(debug_hash, play_hash);
}
