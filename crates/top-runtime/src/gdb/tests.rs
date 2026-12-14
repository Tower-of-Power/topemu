// SPDX-License-Identifier: MPL-2.0
//! Tests for the GDB stub: protocol framing over loopback TCP, watchpoints,
//! admitted writes, and end-to-end sessions against self-authored tiny 68000 ROMs.

use std::{
    io::{self, Cursor, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    thread,
    time::Duration,
};

use top_core::{Board, Md, MdOptions, Play, System};
use top_host_api::{MutationOrigin, Probe};
use top_session::{DebugSession, M68K_SPACE};

use super::{
    GdbConfig, GdbServer,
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
        self.roundtrip_bytes(payload.as_bytes())
    }

    fn roundtrip_bytes(&mut self, payload: &[u8]) -> String {
        self.stream.write_all(&frame_packet(payload)).unwrap();
        if self.ack {
            let mut byte = [0u8; 1];
            self.stream.read_exact(&mut byte).unwrap();
            assert_eq!(byte[0], b'+', "expected ack");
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
        server
            .serve_with_config(
                &mut session,
                GdbConfig {
                    allow_writes: false,
                },
            )
            .unwrap();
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
    assert_eq!(client.roundtrip("Z2,206,2"), "E22");
    assert_eq!(client.roundtrip("Z3,206,2"), "E22");
    assert_eq!(client.roundtrip("Z4,206,2"), "E22");
    assert_eq!(client.roundtrip("z2,206,2"), "E01");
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

fn rom_with_program(program: &[u16]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x400];
    rom[0..4].copy_from_slice(&0x00ff_fff0_u32.to_be_bytes());
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    for (offset, word) in program.iter().enumerate() {
        rom[0x200 + offset * 2..0x202 + offset * 2].copy_from_slice(&word.to_be_bytes());
    }
    rom
}

fn replace_reg(g_reply: &str, index: usize, value_hex: &str) -> String {
    assert_eq!(value_hex.len(), 8);
    let mut out = g_reply.to_owned();
    out.replace_range(index * 8..index * 8 + 8, value_hex);
    out
}

#[test]
fn default_config_without_writes_matches_play() {
    let rom = tiny_rom();
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut session = DebugSession::new(machine(&rom, 11));
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    assert_eq!(client.roundtrip("Z2,ff0000,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;watch:ff0000;");
    assert_eq!(client.roundtrip("mff0000,2"), "0003");
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);

    let mut session = handle.join().unwrap();
    assert_eq!(session.outside_writes(), 0);
    assert!(session.rules().is_empty());

    let cut = session.cut();
    let debug_hash = session.state_hash().unwrap();
    let mut reference = machine(&rom, 12);
    let mut recovery = reference.slot();
    assert_eq!(
        reference.run_until(&mut Play, cut, &mut recovery),
        top_core::RunOutcome::Reached(cut)
    );
    let (mut scratch, mut cache) = reference.hash_tools();
    let play_hash = reference.state_hash(&mut scratch, &mut cache).unwrap();
    assert_eq!(debug_hash, play_hash);
}

#[test]
fn watchpoints_write_read_access_and_cleanup() {
    // 0x200: MOVE.W #$1234,($FF0010).L
    // 0x208: MOVE.W ($FF0010).L,D2
    // 0x20e: MOVE.W D2,($FF0020).L
    // 0x214: MOVE.W ($FF0020).L,D3
    // 0x21a: BRA.S -2
    let rom = rom_with_program(&[
        0x33fc, 0x1234, 0x00ff, 0x0010, // MOVE.W #$1234,($FF0010).L
        0x3439, 0x00ff, 0x0010, // MOVE.W ($FF0010).L,D2
        0x33c2, 0x00ff, 0x0020, // MOVE.W D2,($FF0020).L
        0x3639, 0x00ff, 0x0020, // MOVE.W ($FF0020).L,D3
        0x60fe, // BRA.S -2
    ]);
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut session = DebugSession::new(machine(&rom, 21));
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    // Invalid, oversized, out-of-range, and unsupported ROM watchpoints.
    for bad in [
        "Z2,ff0010,0",
        "Z2,ff0010,1001",
        "Z2,1000000,2",
        "Z2,fffffe,4",
        "Z2,200,2",
        "Z2,ff0010",
    ] {
        assert_eq!(client.roundtrip(bad), "E22", "{bad}");
    }
    assert_eq!(client.roundtrip("z2,ff0010,2"), "E01");

    // Write watchpoint (Z2): duplicate insert is idempotent.
    assert_eq!(client.roundtrip("Z2,ff0010,2"), "OK");
    assert_eq!(client.roundtrip("Z2,ff0010,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;watch:ff0010;");
    assert_eq!(client.roundtrip("mff0010,2"), "1234");
    assert_eq!(client.roundtrip("z2,ff0010,2"), "OK");
    assert_eq!(client.roundtrip("z2,ff0010,2"), "E01");

    // Read watchpoint (Z3).
    assert_eq!(client.roundtrip("Z3,ff0010,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;rwatch:ff0010;");
    assert_eq!(client.roundtrip("z3,ff0010,2"), "OK");

    // Access watchpoint (Z4): fires on both write and read of $FF0020.
    assert_eq!(client.roundtrip("Z4,ff0020,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;awatch:ff0020;");
    assert_eq!(client.roundtrip("mff0020,2"), "1234");
    assert_eq!(client.roundtrip("c"), "T05thread:1;awatch:ff0020;");

    // Leave Z4 armed across detach and confirm all rules are cleaned up.
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    let session = handle.join().unwrap();
    assert!(
        session.rules().is_empty(),
        "leaked rules: {:?}",
        session.rules()
    );
}

#[test]
fn memory_writes_hex_binary_atomic_refusal_and_integrity() {
    let rom = tiny_rom();
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut session = DebugSession::new(machine(&rom, 31));
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    // Empty X0,0: probe succeeds as a no-op.
    assert_eq!(client.roundtrip("X0,0:"), "OK");

    // Multi-byte hex write (M).
    assert_eq!(client.roundtrip("Mff0040,4:deadbeef"), "OK");
    assert_eq!(client.roundtrip("mff0040,4"), "deadbeef");

    // Multi-byte binary write (X) with escaped RSP delimiters and non-UTF-8 bytes.
    let mut x_pkt = b"Xff0050,8:".to_vec();
    let raw_bytes: [u8; 8] = [b'$', b'#', b'}', b'*', 0x80, 0xff, 0xfe, 0x00];
    x_pkt.extend_from_slice(&raw_bytes);
    assert_eq!(client.roundtrip_bytes(&x_pkt), "OK");
    assert_eq!(client.roundtrip("mff0050,8"), "24237d2a80fffe00");

    // Malformed / oversized packets return E22.
    for bad in [
        "Mff0040,2:aa",
        "Mff0040,1:zz",
        "Mff0040,1001:aa",
        "Mfffffe,3:112233",
        "Xff0040,4:ab",
    ] {
        assert_eq!(client.roundtrip(bad), "E22", "{bad}");
    }

    // ROM and MMIO writes are refused atomically with E30.
    assert_eq!(client.roundtrip("M200,2:1234"), "E30");
    assert_eq!(client.roundtrip("m200,2"), "7001");
    assert_eq!(client.roundtrip_bytes(b"X200,2:\x12\x34"), "E30");
    assert_eq!(client.roundtrip("m200,2"), "7001");
    assert_eq!(client.roundtrip("Mc00000,2:0000"), "E30");
    assert_eq!(client.roundtrip("mff0040,4"), "deadbeef");

    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    let mut session = handle.join().unwrap();
    assert_eq!(session.outside_writes(), 2);
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(transcript.entries.len(), 2);
    assert!(
        transcript
            .entries
            .iter()
            .all(|entry| entry.origin == MutationOrigin::GdbWrite)
    );

    // Integrity mode refuses every GDB write without mutating storage.
    session.set_integrity_mode(true).unwrap();
    let server2 = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr2 = server2.local_addr().unwrap();
    let handle2 = thread::spawn(move || {
        server2.serve(&mut session).unwrap();
        session
    });
    let mut client2 = Client::connect(addr2);
    assert_eq!(client2.roundtrip("QStartNoAckMode"), "OK");
    client2.ack = false;
    assert_eq!(client2.roundtrip("Mff0040,4:00000000"), "E30");
    assert_eq!(client2.roundtrip("X0,0:"), "E30");
    assert_eq!(client2.roundtrip("P0=00000099"), "E30");
    assert_eq!(client2.roundtrip("D"), "OK");
    drop(client2);
    let mut session = handle2.join().unwrap();
    assert_eq!(session.outside_writes(), 2);
    session.set_integrity_mode(false).unwrap();
    let mut check = [0u8; 4];
    session.peek(M68K_SPACE, 0x00ff_0040, &mut check).unwrap();
    assert_eq!(check, [0xde, 0xad, 0xbe, 0xef]);
}

#[test]
fn register_writes_p_g_and_resume_with_address() {
    // 0x200: MOVEQ #1,D0
    // 0x202: MOVEQ #2,D1
    // 0x204: ADD.L D1,D0         (8 cycles: internal idle tail parks at Boundary x Running)
    // 0x206: BRA.S -2
    // 0x208..0x20f: NOP padding
    // 0x210: MOVEQ #7,D0
    // 0x212: ADD.L D1,D0         (8 cycles -> Boundary x Running on step/break at 0x214)
    // 0x214: MOVE.W D0,($FF0000).L
    // 0x21a: BRA.S -2
    let rom = rom_with_program(&[
        0x7001, 0x7202, 0xd081, 0x60fe, 0x4e71, 0x4e71, 0x4e71, 0x4e71, 0x7007, 0xd081, 0x33c0,
        0x00ff, 0x0000, 0x60fe,
    ]);
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut session = DebugSession::new(machine(&rom, 41));
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    // Cut 0 (InReset): validation errors vs unavailable position.
    assert_eq!(client.roundtrip("P0=00000001"), "E14");
    assert_eq!(client.roundtrip("P10=00012700"), "E22");
    assert_eq!(client.roundtrip("P11=00000201"), "E22");
    assert_eq!(client.roundtrip("P12=00000000"), "E22");
    assert_eq!(client.roundtrip("G0000"), "E22");

    // Break at 0x206 right after the 8-cycle ADD.L D1,D0: parks at Boundary x Running.
    assert_eq!(client.roundtrip("Z0,206,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;swbreak:;");
    assert_eq!(client.roundtrip("z0,206,2"), "OK");
    assert_eq!(client.roundtrip("p11"), "00000206");

    // P single register poke + odd/unreadable PC refusals.
    assert_eq!(client.roundtrip("P0=00000042"), "OK");
    assert_eq!(client.roundtrip("p0"), "00000042");
    assert_eq!(client.roundtrip("P11=00000201"), "E22");
    assert_eq!(client.roundtrip("P11=00c00000"), "E14");
    assert_eq!(client.roundtrip("p11"), "00000206");

    // G batch write updates D1 and jumps PC to 0x210 with prefetch refill.
    let g = client.roundtrip("g");
    let g_new = replace_reg(&replace_reg(&g, 1, "00000010"), 17, "00000210");
    assert_eq!(client.roundtrip(&format!("G{g_new}")), "OK");
    assert_eq!(client.roundtrip("p1"), "00000010");
    assert_eq!(client.roundtrip("p11"), "00000210");

    // Stepping executes the refilled instructions at 0x210 (MOVEQ #7,D0)
    // and 0x212 (ADD.L D1,D0 -> 0x17, parking again at Boundary x Running).
    assert_eq!(client.roundtrip("s"), "T05thread:1;");
    assert_eq!(client.roundtrip("p0"), "00000007");
    assert_eq!(client.roundtrip("p11"), "00000212");
    assert_eq!(client.roundtrip("s"), "T05thread:1;");
    assert_eq!(client.roundtrip("p0"), "00000017");
    assert_eq!(client.roundtrip("p11"), "00000214");

    // s<addr> pokes PC and steps; odd address refuses without resuming.
    assert_eq!(client.roundtrip("s211"), "E22");
    assert_eq!(client.roundtrip("p11"), "00000214");
    assert_eq!(client.roundtrip("s210"), "T05thread:1;");
    assert_eq!(client.roundtrip("p0"), "00000007");
    assert_eq!(client.roundtrip("p11"), "00000212");

    // Step across ADD.L D1,D0 back to Boundary x Running at 0x214, then c<addr>.
    assert_eq!(client.roundtrip("s"), "T05thread:1;");
    assert_eq!(client.roundtrip("p11"), "00000214");
    assert_eq!(client.roundtrip("Z0,21a,2"), "OK");
    let stop = client.roundtrip("c210");
    assert_eq!(stop, "T05thread:1;swbreak:;");
    assert_eq!(client.roundtrip("p11"), "0000021a");
    assert_eq!(client.roundtrip("mff0000,2"), "0017");

    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    let session = handle.join().unwrap();
    assert!(session.outside_writes() > 0);
}

#[test]
fn register_write_g_at_stopped_cpu_keeps_unchanged_pc() {
    struct NullAudio;
    impl top_host_api::AudioSink for NullAudio {
        fn push(&mut self, _batch: top_host_api::PcmBatch<'_>) {}
    }
    struct NullEffects;
    impl top_host_api::EffectSink for NullEffects {
        fn stage(&mut self, _effect: top_host_api::Effect) {}
    }
    // 0x200: STOP #$2700 ; 0x204: BRA.S -2
    let rom = rom_with_program(&[0x4e72, 0x2700, 0x60fe]);
    let mut session = DebugSession::new(machine(&rom, 51));
    // Run one frame so the 68000 parks at Boundary x Stopped.
    let mut audio = NullAudio;
    let mut effects = NullEffects;
    let _ = top_host_api::CoreSession::run_frame(
        &mut session,
        top_host_api::RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: top_host_api::ExecutionPhase::Retained,
        },
        &mut top_host_api::FrameOutputs {
            video: top_host_api::VideoOut::None,
            audio: &mut audio,
            effects: &mut effects,
        },
    );

    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let handle = thread::spawn(move || {
        server.serve(&mut session).unwrap();
        session
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    // Changing only D0 in G succeeds even though PC pokes are Unavailable at Stopped.
    let g = client.roundtrip("g");
    let g_d0 = replace_reg(&g, 0, "12345678");
    assert_eq!(client.roundtrip(&format!("G{g_d0}")), "OK");
    assert_eq!(client.roundtrip("p0"), "12345678");

    // Changing D0 AND PC in G refuses atomically with E14 and leaves D0 untouched.
    let other_pc = if reg(&g, 17) == "00000200" {
        "00000204"
    } else {
        "00000200"
    };
    let g_pc = replace_reg(&replace_reg(&g_d0, 0, "87654321"), 17, other_pc);
    assert_eq!(client.roundtrip(&format!("G{g_pc}")), "E14");
    assert_eq!(client.roundtrip("p0"), "12345678");

    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    let _ = handle.join().unwrap();
}

#[test]
fn disconnect_and_reconnect_preserves_transcript_and_locks() {
    let rom = tiny_rom();
    let mut session = DebugSession::new(machine(&rom, 61));
    let work_ram = session
        .address_spaces()
        .iter()
        .find(|(_, name)| *name == "68000 work RAM")
        .unwrap()
        .0;
    let freeze_id = session.add_freeze(work_ram, 0x60, 2).unwrap();

    // First client writes memory, installs a breakpoint + watchpoint, and drops TCP.
    let server1 = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr1 = server1.local_addr().unwrap();
    let handle1 = thread::spawn(move || {
        server1.serve(&mut session).unwrap();
        session
    });
    let mut client1 = Client::connect(addr1);
    assert_eq!(client1.roundtrip("QStartNoAckMode"), "OK");
    client1.ack = false;
    assert_eq!(client1.roundtrip("Z0,206,2"), "OK");
    assert_eq!(client1.roundtrip("Z2,ff0000,2"), "OK");
    assert_eq!(client1.roundtrip("Mff0040,2:cafe"), "OK");
    drop(client1);

    let mut session = handle1.join().unwrap();
    assert!(session.rules().is_empty(), "disconnect clears GDB rules");
    assert_eq!(session.freezes().len(), 1);
    assert_eq!(session.freezes()[0].id, freeze_id);
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 1);

    // Second client reconnects to the same session and sees the mutation.
    let server2 = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr2 = server2.local_addr().unwrap();
    let handle2 = thread::spawn(move || {
        server2.serve(&mut session).unwrap();
        session
    });
    let mut client2 = Client::connect(addr2);
    assert_eq!(client2.roundtrip("QStartNoAckMode"), "OK");
    client2.ack = false;
    assert_eq!(client2.roundtrip("mff0040,2"), "cafe");
    assert_eq!(client2.roundtrip("D"), "OK");
    drop(client2);

    let session = handle2.join().unwrap();
    assert_eq!(session.freezes().len(), 1);
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 1);
}

#[test]
fn malformed_non_ascii_register_write_packet_returns_e22_without_panicking() {
    let rom = tiny_rom();
    let mut session = DebugSession::new(machine(&rom, 9));
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let handle = thread::spawn(move || server.serve(&mut session));

    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    // 48 raw 0x80 bytes lossy-decode to 48 U+FFFD chars = 144 UTF-8 bytes;
    // must return E22 cleanly rather than panicking on byte slice boundaries.
    let mut raw_g = Vec::with_capacity(49);
    raw_g.push(b'G');
    raw_g.extend([0x80u8; 48]);
    client.stream.write_all(&frame_packet(&raw_g)).unwrap();
    assert_eq!(client.read_reply(), "E22");
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);

    handle.join().unwrap().unwrap();
}
