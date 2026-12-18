// SPDX-License-Identifier: MPL-2.0
//! The GDB stub on the Neo Geo CD (T-NEO-GDB): the packet handler driven with
//! synthetic packets, one blocking session over loopback TCP and one live
//! desktop attach. The machine is the synthetic firmware of
//! [`crate::tests::ngcd_debug_session`]: the 68000 releases the Z80, loads
//! `D0 = 2` at `$C00108`, then loops `addq.l #1,d0` at `$C0010A` and `bra.s`.

use std::thread;

use top_host_api::{DebugCpu, Probe};
use top_session::{DebugSession, NEO_M68K_SPACE, NgcdSession};

use super::{Client, drain_command_reply, machine, reg, tiny_rom, wait_until};
use crate::{
    gdb::{
        GdbConfig, GdbServer, GdbTarget, m68k,
        server::{Handler, PacketAction},
    },
    tests::ngcd_debug_session,
};

/// One packet that must answer with a plain reply.
fn ask(handler: &mut Handler, session: &mut NgcdSession, packet: &str) -> String {
    ask_bytes(handler, session, packet.as_bytes())
}

fn ask_bytes(handler: &mut Handler, session: &mut NgcdSession, packet: &[u8]) -> String {
    match handler.dispatch(session, packet) {
        PacketAction::Reply(reply) => reply,
        _ => panic!("{packet:?} did not produce a plain reply"),
    }
}

#[test]
fn the_memory_map_names_the_storage_windows_and_nothing_else() {
    let mut session = ngcd_debug_session();
    let mut handler = Handler::new(GdbConfig::default());
    let supported = ask(&mut handler, &mut session, "qSupported:multiprocess+");
    for feature in [
        "qXfer:memory-map:read+",
        "qXfer:features:read+",
        "swbreak+",
        "hwbreak+",
    ] {
        assert!(supported.contains(feature), "{feature} in {supported}");
    }

    // The whole document, fetched in 64-byte chunks.
    let mut document = String::new();
    loop {
        let reply = ask(
            &mut handler,
            &mut session,
            &format!("qXfer:memory-map:read::{:x},40", document.len()),
        );
        let (kind, chunk) = reply.split_at(1);
        document.push_str(chunk);
        if kind == "l" {
            break;
        }
        assert_eq!(kind, "m");
        assert_eq!(chunk.len(), 0x40);
    }
    assert_eq!(document, m68k::memory_map_xml(&session.memory_map()));
    assert!(document.starts_with("<?xml version=\"1.0\"?>"));
    assert!(document.contains("<memory type=\"ram\" start=\"0x0\" length=\"0x200000\"/>"));
    assert!(document.contains("<memory type=\"rom\" start=\"0xc00000\" length=\"0x100000\"/>"));
    assert_eq!(document.matches("<memory ").count(), 6);
    assert_eq!(document.matches("type=\"ram\"").count(), 1);

    // A read past the end is the empty last chunk, a malformed one is E22.
    assert_eq!(
        ask(&mut handler, &mut session, "qXfer:memory-map:read::ffff,40"),
        "l"
    );
    assert_eq!(
        ask(&mut handler, &mut session, "qXfer:memory-map:read::zz"),
        "E22"
    );

    // Ports, the unused window and the register slots are outside every
    // window, and a peek there is refused instead of strobing a latch.
    let map = session.memory_map();
    for outside in [
        0x20_0000_u64,
        0x30_0000,
        0x3c_0000,
        0x3f_ffff,
        0xf0_0000,
        0xff_0183,
    ] {
        assert!(
            !map.iter()
                .any(|region| (region.start..region.start + region.len).contains(&outside)),
            "{outside:#x} is inside a window"
        );
        assert!(
            session.peek(NEO_M68K_SPACE, outside, &mut [0]).is_err(),
            "{outside:#x} answered a peek"
        );
    }
    // The windows that hold program RAM and the system ROM do answer.
    for inside in [0x10_0000_u64, 0xc0_0000] {
        assert!(session.peek(NEO_M68K_SPACE, inside, &mut [0]).is_ok());
    }
}

#[test]
fn a_target_without_a_map_is_not_offered_one() {
    let mut session = DebugSession::new(machine(&tiny_rom(), 91));
    let mut handler = Handler::new(GdbConfig::default());
    let PacketAction::Reply(supported) = handler.dispatch(&mut session, b"qSupported") else {
        panic!("qSupported must reply");
    };
    assert!(supported.contains("qXfer:features:read+"));
    assert!(!supported.contains("memory-map"));
    let PacketAction::Reply(reply) =
        handler.dispatch(&mut session, b"qXfer:memory-map:read::0,100")
    else {
        panic!("a memory-map read must reply");
    };
    assert_eq!(reply, "");
}

#[test]
fn registers_and_reads_use_the_68000_set_and_side_effect_free_peeks() {
    let mut session = ngcd_debug_session();
    let mut handler = Handler::new(GdbConfig::default());

    // Same 18-register 68000 description as the Mega Drive.
    let g = ask(&mut handler, &mut session, "g");
    assert_eq!(g.len(), 18 * 8);
    assert_eq!(ask(&mut handler, &mut session, "p0").len(), 8);
    assert_eq!(ask(&mut handler, &mut session, "p10").len(), 8);
    assert_eq!(ask(&mut handler, &mut session, "p12"), "E22");
    let xml = ask(
        &mut handler,
        &mut session,
        "qXfer:features:read:target.xml:0,40",
    );
    assert!(xml.starts_with('m'));

    // The reset vectors are the first words of the system ROM.
    assert_eq!(
        ask(&mut handler, &mut session, "mc00000,8"),
        "0010d00000c00100"
    );
    // A device port is not storage: nothing is read, and nothing is strobed.
    assert_eq!(ask(&mut handler, &mut session, "m300000,2"), "E14");
    assert_eq!(ask(&mut handler, &mut session, "m3c0000,2"), "E14");
    // Past the 24-bit map, and across the end of a window, only the readable
    // prefix comes back.
    assert_eq!(ask(&mut handler, &mut session, "m1000000,1"), "E14");
    let mut tail = [0u8; 2];
    session.peek(NEO_M68K_SPACE, 0x1f_fffe, &mut tail).unwrap();
    assert_eq!(
        ask(&mut handler, &mut session, "m1ffffe,4"),
        format!("{:02x}{:02x}", tail[0], tail[1])
    );
    // Reading changed nothing.
    assert!(session.rules().is_empty());
    assert_eq!(
        session.mutation_transcript().unwrap().entries.len(),
        0,
        "a read must not write"
    );
}

#[test]
fn writes_go_through_the_session_gate_and_read_only_refuses_them() {
    let mut session = ngcd_debug_session();
    let mut handler = Handler::new(GdbConfig::default());

    assert_eq!(ask(&mut handler, &mut session, "M100200,2:abcd"), "OK");
    assert_eq!(ask(&mut handler, &mut session, "m100200,2"), "abcd");
    assert_eq!(
        ask_bytes(&mut handler, &mut session, b"X100210,2:\x12\x34"),
        "OK"
    );
    assert_eq!(ask(&mut handler, &mut session, "m100210,2"), "1234");
    // Both writes are recorded as GDB writes in the mutation transcript.
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(transcript.entries.len(), 2);
    assert!(
        transcript
            .entries
            .iter()
            .all(|entry| entry.origin == top_host_api::MutationOrigin::GdbWrite)
    );

    // ROM is never a byte poke, past the map is malformed, and a malformed
    // length is E22. None of them writes an entry.
    assert_eq!(ask(&mut handler, &mut session, "Mc00100,1:ff"), "E30");
    assert_eq!(ask(&mut handler, &mut session, "M1000000,1:00"), "E22");
    assert_eq!(ask(&mut handler, &mut session, "M100200,2:ab"), "E22");
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 2);

    // The reset cut has no instruction boundary, so a register poke is refused
    // as unavailable and applies nothing.
    assert_eq!(ask(&mut handler, &mut session, "P0=00000005"), "E14");

    // Read-only mode never reaches the mutation API.
    let mut read_only = Handler::new(GdbConfig {
        allow_writes: false,
    });
    for packet in ["M100200,2:ffff", "P0=00000001", "c100", "s100"] {
        assert_eq!(ask(&mut read_only, &mut session, packet), "E30", "{packet}");
    }
    assert_eq!(
        ask_bytes(&mut read_only, &mut session, b"X100200,2:\x01\x02"),
        "E30"
    );
    assert_eq!(ask(&mut handler, &mut session, "m100200,2"), "abcd");
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 2);
}

#[test]
fn breakpoints_and_watchpoints_install_adr_0013_rules_and_clear_cleanly() {
    let mut session = ngcd_debug_session();
    let mut handler = Handler::new(GdbConfig::default());

    assert_eq!(ask(&mut handler, &mut session, "Z0,c0010a,2"), "OK");
    // Re-inserting is idempotent, odd and out-of-map addresses are refused.
    assert_eq!(ask(&mut handler, &mut session, "Z0,c0010a,2"), "OK");
    assert_eq!(ask(&mut handler, &mut session, "Z0,c0010b,2"), "E22");
    assert_eq!(ask(&mut handler, &mut session, "Z1,1000000,2"), "E22");
    assert_eq!(session.rules().len(), 1);
    assert_eq!(ask(&mut handler, &mut session, "Z1,c0010c,2"), "OK");
    assert_eq!(session.rules().len(), 2);

    // Watchpoints take program RAM; a write watch is one rule and an access
    // watch is a read rule plus a write rule.
    assert_eq!(ask(&mut handler, &mut session, "Z2,100010,2"), "OK");
    assert_eq!(ask(&mut handler, &mut session, "Z4,100020,2"), "OK");
    assert_eq!(session.rules().len(), 5);
    for bad in ["Z2,100010,0", "Z2,fffffe,4", "Z2,1000000,2", "Z2,100010"] {
        assert_eq!(ask(&mut handler, &mut session, bad), "E22", "{bad}");
    }

    assert_eq!(ask(&mut handler, &mut session, "z0,c0010a,2"), "OK");
    assert_eq!(ask(&mut handler, &mut session, "z0,c0010a,2"), "E01");
    assert_eq!(ask(&mut handler, &mut session, "z2,100010,2"), "OK");
    assert_eq!(session.rules().len(), 3);

    // A step arms the session's step rule, and cleanup takes every GDB rule.
    assert!(matches!(
        handler.dispatch(&mut session, b"s"),
        PacketAction::Resume { step: true }
    ));
    assert!(handler.is_stepping());
    handler.clear_all(&mut session);
    assert!(!handler.is_stepping());
    assert!(session.rules().is_empty(), "{:?}", session.rules());

    // The CPU list the stub serves is the family's 68000 first.
    let cpus: &[DebugCpu] = session.cpus();
    assert_eq!(cpus[0].name, "68000");
}

#[test]
fn a_blocking_session_stops_at_a_breakpoint_steps_and_detaches() {
    let server = GdbServer::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    // The session is built on the serving thread, as the runtime does.
    let handle = thread::spawn(move || {
        let mut session = ngcd_debug_session();
        server.serve(&mut session).unwrap();
        session.rules().is_empty()
    });
    let mut client = Client::connect(addr);
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;

    assert_eq!(client.roundtrip("Z0,c0010a,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;swbreak:;");
    // The stop is before `addq.l #1,d0` executes: D0 still holds 2.
    let g = client.roundtrip("g");
    assert_eq!(reg(&g, 0), "00000002");
    assert_eq!(reg(&g, 17), "00c0010a");
    assert_eq!(client.roundtrip("mc0010a,2"), "5280");

    // One instruction later D0 is 3 and the PC is on the branch.
    assert_eq!(client.roundtrip("z0,c0010a,2"), "OK");
    assert_eq!(client.roundtrip("s"), "T05thread:1;");
    let g = client.roundtrip("g");
    assert_eq!(reg(&g, 0), "00000003");
    assert_eq!(reg(&g, 17), "00c0010c");

    // Arm a breakpoint, detach, and the serving thread sees no leaked rule.
    assert_eq!(client.roundtrip("Z0,c0010a,2"), "OK");
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    assert!(handle.join().unwrap(), "a GDB rule outlived the client");
}

#[test]
fn live_attach_serves_a_neo_geo_cd_session() {
    let (runtime, _frames) = crate::Runtime::spawn(crate::MonotonicClock::default(), None, |_| {
        Ok(ngcd_debug_session())
    })
    .unwrap();
    let bound = runtime
        .start_gdb("127.0.0.1:0".parse().unwrap(), GdbConfig::default())
        .unwrap();
    assert!(bound.ip().is_loopback());
    assert_eq!(runtime.status().gdb_addr, Some(bound));

    runtime.send(1, crate::Command::Resume).unwrap();
    assert!(matches!(
        drain_command_reply(&runtime, 1),
        Ok(crate::Reply::Done)
    ));
    // Connecting pauses the running session at a cut the stub can inspect.
    let mut client = Client::connect(bound);
    wait_until(|| runtime.status().paused, "live attach pause");
    assert_eq!(client.roundtrip("?"), "T05thread:1;");
    assert_eq!(client.roundtrip("QStartNoAckMode"), "OK");
    client.ack = false;
    assert!(client.roundtrip("qSupported").contains("memory-map:read+"));
    assert_eq!(client.roundtrip("g").len(), 18 * 8);

    assert_eq!(client.roundtrip("Z0,c0010a,2"), "OK");
    assert_eq!(client.roundtrip("c"), "T05thread:1;swbreak:;");
    assert_eq!(client.roundtrip("p11"), "00c0010a");
    assert_eq!(client.roundtrip("mc0010a,2"), "5280");

    // Detach clears the rule the client armed and lets the session run again.
    assert_eq!(client.roundtrip("D"), "OK");
    drop(client);
    wait_until(
        || !runtime.status().debugger_armed && !runtime.status().paused,
        "detach cleanup and resume",
    );
    runtime.stop_gdb().unwrap();
    assert_eq!(runtime.status().gdb_addr, None);
    runtime.shutdown().unwrap();
}
