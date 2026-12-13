// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{Arc, Mutex},
    time::Instant,
};

fn feed(hayes: &mut Hayes, bytes: &[u8]) -> Vec<Action> {
    let mut actions = Vec::new();
    for &byte in bytes {
        hayes.from_guest(byte, &mut actions);
    }
    actions
}

fn drain(hayes: &mut Hayes) -> Vec<u8> {
    hayes.to_guest().drain(..).collect()
}

#[test]
fn every_initialisation_command_is_echoed_and_answered_ok() {
    // Protocol §2.2 and §2.3, in the cartridge's order.
    let mut hayes = Hayes::new();
    for line in [
        "AT&F",
        "ATH0",
        "AT&F&C1V0B0%L3L3",
        "AT%L3",
        "ATH1",
        "ATS7=90S9=90",
    ] {
        let actions = feed(&mut hayes, format!("{line}\r").as_bytes());
        let mut expected = line.as_bytes().to_vec();
        expected.extend_from_slice(b"\r0\r");
        assert_eq!(drain(&mut hayes), expected, "{line}");
        assert_eq!(actions[0], Action::Command(line.into()));
        assert_eq!(
            actions.contains(&Action::HangUp),
            line == "ATH0",
            "only ATH0 hangs up: {line}"
        );
        assert_eq!(hayes.state(), State::Command);
        assert!(!hayes.carrier());
    }
}

#[test]
fn echo_has_no_line_feed_and_lines_that_are_not_commands_get_no_result() {
    let mut hayes = Hayes::new();
    feed(&mut hayes, b"+++\r");
    assert_eq!(drain(&mut hayes), b"+++\r");
    feed(&mut hayes, b"\r");
    assert_eq!(drain(&mut hayes), b"\r");
    feed(&mut hayes, b"at\r");
    assert_eq!(drain(&mut hayes), b"at\r0\r");
}

#[test]
fn tone_dial_connects_and_connect_precedes_server_bytes() {
    let mut hayes = Hayes::new();
    let actions = feed(&mut hayes, b"ATX3DT0800123456\r");
    assert!(actions.contains(&Action::Dial("0800123456".into())));
    assert_eq!(drain(&mut hayes), b"ATX3DT0800123456\r");
    assert_eq!(hayes.state(), State::Dialing);
    // Server bytes that race the result never reach the guest early.
    hayes.from_server(b"early");
    hayes.connected();
    hayes.from_server(b"login: ");
    assert_eq!(drain(&mut hayes), b"1\rlogin: ");
    assert!(hayes.carrier());
}

#[test]
fn pulse_dial_strips_the_pause() {
    let mut hayes = Hayes::new();
    let actions = feed(&mut hayes, b"ATX3DP,555 1234\r");
    assert!(actions.contains(&Action::Dial("5551234".into())));
    // The factory self-test dials with no number.
    let mut hayes = Hayes::new();
    assert!(feed(&mut hayes, b"ATDT\r").contains(&Action::Dial(String::new())));
}

#[test]
fn failed_dial_answers_no_carrier() {
    let mut hayes = Hayes::new();
    feed(&mut hayes, b"ATX3DT1\r");
    drain(&mut hayes);
    hayes.connect_failed();
    assert_eq!(drain(&mut hayes), b"3\r");
    assert_eq!(hayes.state(), State::Command);
    feed(&mut hayes, b"AT\r");
    assert_eq!(drain(&mut hayes), b"AT\r0\r");
}

fn online() -> Hayes {
    let mut hayes = Hayes::new();
    feed(&mut hayes, b"ATDT1\r");
    hayes.connected();
    drain(&mut hayes);
    hayes
}

#[test]
fn online_bytes_pass_through_without_echo() {
    let mut hayes = online();
    let frame = [2, 3, 0, b'#', b'+', b'\r', 0x31, 0, 3];
    assert!(feed(&mut hayes, &frame).is_empty());
    assert!(drain(&mut hayes).is_empty());
    assert_eq!(hayes.take_to_server(), frame);
    // Two pluses and a CR, or three pluses and something else, are data.
    feed(&mut hayes, b"++\r+++x\r");
    assert_eq!(hayes.state(), State::Online);
    assert_eq!(hayes.take_to_server(), b"++\r+++x\r");
}

#[test]
fn escape_then_hang_up() {
    // Protocol §2.4: "+++\r" then "ATH0\r", both blind, no guard time.
    let mut hayes = online();
    feed(&mut hayes, b"#bye#\r");
    let actions = feed(&mut hayes, b"+++\r");
    assert_eq!(actions, [Action::Command("+++".into())]);
    assert_eq!(hayes.state(), State::Command);
    assert!(!hayes.carrier());
    assert_eq!(hayes.take_to_server(), b"#bye#\r+++\r");
    assert_eq!(drain(&mut hayes), b"0\r");
    let actions = feed(&mut hayes, b"ATH0\r");
    assert!(actions.contains(&Action::HangUp));
    assert_eq!(drain(&mut hayes), b"ATH0\r0\r");
}

#[test]
fn a_closed_server_stops_delivery_without_echo() {
    let mut hayes = online();
    hayes.server_closed();
    assert_eq!(hayes.state(), State::Dropped);
    assert!(!hayes.carrier());
    hayes.from_server(b"late");
    feed(&mut hayes, &[2, 0, 1, 1, 0, 3]);
    assert!(drain(&mut hayes).is_empty(), "no echo, no data");
    assert!(hayes.take_to_server().is_empty());
    feed(&mut hayes, b"+++\r");
    assert_eq!(hayes.state(), State::Command);
    assert_eq!(drain(&mut hayes), b"0\r");
}

/// A UART stand-in for [`Modem::pump`]: unlimited queues.
#[derive(Default)]
struct Port {
    rx: Vec<u8>,
    tx: Vec<u8>,
    carrier: bool,
}

impl Port {
    fn exchange(&mut self, rx: &[u8], carrier: bool, tx: &mut Vec<u8>) -> usize {
        tx.append(&mut self.tx);
        self.carrier = carrier;
        self.rx.extend_from_slice(rx);
        rx.len()
    }
}

fn quiet(server: String) -> (Modem, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let modem = Modem::with_log(
        server,
        Box::new(move |line| sink.lock().unwrap().push(line.to_owned())),
    );
    (modem, lines)
}

fn pump_until(modem: &mut Modem, port: &mut Port, mut done: impl FnMut(&Port) -> bool) {
    let start = Instant::now();
    while !done(port) {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        assert!(modem.pump(|rx, carrier, tx| Some(port.exchange(rx, carrier, tx))));
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn modem_dials_a_tcp_server_and_relays_both_ways() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"login: ").unwrap();
        let mut reply = [0; 8];
        stream.read_exact(&mut reply).unwrap();
        stream.write_all(&reply).unwrap();
        let mut rest = Vec::new();
        stream.read_to_end(&mut rest).unwrap();
        rest
    });
    let (mut modem, log) = quiet(address);
    let mut port = Port::default();
    port.tx.extend_from_slice(b"ATX3DT123\r");
    pump_until(&mut modem, &mut port, |port| port.rx.ends_with(b"login: "));
    assert_eq!(port.rx, b"ATX3DT123\r1\rlogin: ");
    assert!(port.carrier);
    port.rx.clear();
    port.tx.extend_from_slice(b"MAURICIO");
    pump_until(&mut modem, &mut port, |port| port.rx.len() == 8);
    assert_eq!(port.rx, b"MAURICIO");
    port.rx.clear();
    port.tx.extend_from_slice(b"+++\rATH0\r");
    pump_until(&mut modem, &mut port, |port| {
        port.rx.ends_with(b"ATH0\r0\r")
    });
    assert_eq!(port.rx, b"0\rATH0\r0\r");
    assert!(!port.carrier);
    assert_eq!(server.join().unwrap(), b"+++\r");
    let log = log.lock().unwrap();
    assert!(log.iter().any(|line| line == "AT> ATX3DT123"), "{log:?}");
    assert!(log.iter().any(|line| line.starts_with("connected to")));
    assert!(log.iter().any(|line| line == "hang up"));
}

#[test]
fn modem_reports_no_carrier_when_nothing_listens() {
    // Bind then drop, so the port is very likely closed.
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let (mut modem, _) = quiet(address);
    let mut port = Port::default();
    port.tx.extend_from_slice(b"ATX3DT1\r");
    pump_until(&mut modem, &mut port, |port| port.rx.ends_with(b"3\r"));
    assert_eq!(port.rx, b"ATX3DT1\r3\r");
    assert_eq!(modem.state(), State::Command);
}

#[test]
#[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
fn an_unreachable_gateway_reports_no_carrier_and_exposes_the_reason() {
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let (mut modem, _) = quiet(format!("HtTp://{address}"));
    let mut port = Port::default();
    port.tx.extend_from_slice(b"ATDT1\r");
    pump_until(&mut modem, &mut port, |port| port.rx.ends_with(b"3\r"));
    assert_eq!(port.rx, b"ATDT1\r3\r");
    assert!(!port.carrier);
    assert!(
        modem
            .take_dial_failure()
            .unwrap()
            .contains("Worker health check failed")
    );
    assert!(modem.take_dial_failure().is_none());
}

#[test]
fn server_close_stops_delivery() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"bye").unwrap();
    });
    let (mut modem, _) = quiet(format!("TcP://{address}"));
    let mut port = Port::default();
    port.tx.extend_from_slice(b"ATDT1\r");
    let start = Instant::now();
    while modem.state() != State::Dropped {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        modem.pump(|rx, carrier, tx| Some(port.exchange(rx, carrier, tx)));
        thread::sleep(Duration::from_millis(2));
    }
    server.join().unwrap();
    assert_eq!(port.rx, b"ATDT1\r1\rbye");
    port.tx.extend_from_slice(&[2, 1, 0, b'x', 0, 0, 3]);
    modem.pump(|rx, carrier, tx| Some(port.exchange(rx, carrier, tx)));
    assert_eq!(port.rx, b"ATDT1\r1\rbye", "no echo after the drop");
    assert!(!port.carrier);
}

#[test]
fn no_uart_means_no_modem() {
    let (mut modem, _) = quiet(DEFAULT_SERVER.into());
    assert!(!modem.pump(|_, _, _| None));
}

#[test]
fn server_address_prefers_configuration_over_the_default() {
    // The environment variable is process-global; only the fallback
    // order below it is checked here.
    if std::env::var_os(SERVER_ENV).is_none() {
        assert_eq!(server_address(None), DEFAULT_SERVER);
        assert_eq!(server_address(Some("")), DEFAULT_SERVER);
        assert_eq!(server_address(Some("10.0.0.1:1995")), "10.0.0.1:1995");
    }
}

#[test]
fn dial_failures_reach_the_shared_log_as_fixed_kinds() {
    for (reason, kind) in [
        (
            "Worker health check failed: timeout: global",
            "connection timed out",
        ),
        ("Connection timed out (os error 60)", "connection timed out"),
        ("Connection refused (os error 61)", "connection refused"),
        (
            "Worker health check failed: io: Connection refused",
            "connection refused",
        ),
        (
            "failed to lookup address information: nodename nor servname provided",
            "server name did not resolve",
        ),
        (
            "Worker health check failed: http status: 503",
            "server answered with an error",
        ),
        ("invalid Mega Net gateway URL", "invalid server address"),
        (
            "HTTPS gateway support is disabled in this build",
            "gateway support not built in",
        ),
        ("dial worker disconnected", "other error"),
    ] {
        assert_eq!(failure_kind(reason), kind, "{reason}");
        assert!(!kind.contains("://"));
    }
}
