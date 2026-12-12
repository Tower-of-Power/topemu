// SPDX-License-Identifier: MPL-2.0
//! End-to-end Mega Net session against a running test server.
//!
//! The cartridge side is driven through the real UART registers of a
//! `MegaNet` board, one bus access at a time, following the sequences in
//! the protocol reference (archived project notes `meganet-tectoy-protocol.md`,
//! cited per step). The modem between them is the runtime's own.
//!
//! To test the raw TCP service, start the Python server and run:
//! `TOP_MEGANET_TEST_SERVER=127.0.0.1:1995 cargo test -p top-runtime --test meganet_server -- --ignored`
//!
//! To test the gateway, start Wrangler with local D1 migrations applied and run:
//! `TOP_MEGANET_TEST_WORKER=http://127.0.0.1:8787 cargo test -p top-runtime --test meganet_server local_worker -- --ignored`
// Byte-wide test patterns and register values are truncated on purpose.
#![allow(clippy::cast_possible_truncation)]

use std::{thread, time::Duration};

use top_bus::{CycleKind, CycleReq, Size};
use top_cart::{Board, Cartridge, Format, Image, Mapper};
use top_runtime::meganet::{Modem, State};
use top_time::Time;

const THR: u32 = 0x20_0001;
const DLM: u32 = 0x20_0003;
const LCR: u32 = 0x20_0007;
const MCR: u32 = 0x20_0009;
const LSR: u32 = 0x20_000b;
const MSR: u32 = 0x20_000d;

/// One vertical blank of guest time per field, 60 per second (protocol §1.1).
const SECOND: u64 = 60;

#[derive(Debug)]
struct Failed(#[allow(dead_code)] &'static str);

type Result<T> = std::result::Result<T, Failed>;

struct Guest {
    cart: Cartridge,
    modem: Modem,
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    field: u64,
    // Link layer (§4).
    tx_seq: u8,
    rx_seq: u8,
    stx_pending: bool,
    stream: Vec<u8>,
    position: usize,
}

fn request(addr: u32, kind: CycleKind, data: u8) -> CycleReq {
    CycleReq {
        addr,
        size: Size::Byte,
        kind,
        data: u32::from(data),
        ..CycleReq::default()
    }
}

impl Guest {
    fn new(server: String) -> Self {
        let board = Board {
            mapper: Mapper::MegaNet,
            ..Board::linear(1000)
        };
        let image = Image::load(&vec![0; 0x4_0000], Format::Raw).unwrap();
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&log);
        Self {
            cart: Cartridge::new(image, board, *b"mnet").unwrap(),
            modem: Modem::with_log(
                server,
                Box::new(move |line| sink.lock().unwrap().push(line.to_owned())),
            ),
            log,
            field: 0,
            tx_seq: 0,
            rx_seq: 0,
            stx_pending: false,
            stream: Vec::new(),
            position: 0,
        }
    }

    // -- bus and field boundary ---------------------------------------------------

    fn poke(&mut self, addr: u32, value: u8) {
        self.cart
            .apply(&request(addr, CycleKind::Write, value), Time::md(0));
    }

    fn peek(&mut self, addr: u32) -> u8 {
        let req = request(addr, CycleKind::Read, 0);
        let value = self.cart.read_driven(&req, Time::md(0)).data as u8;
        self.cart.apply(&req, Time::md(0));
        value
    }

    /// End of a field: the host modem exchanges with the UART.
    fn vblank(&mut self) {
        self.field += 1;
        let cart = &mut self.cart;
        assert!(self.modem.pump(|rx, carrier, tx| {
            cart.meganet_take_tx(tx);
            cart.meganet_set_carrier(carrier);
            Some(cart.meganet_push_rx(rx))
        }));
        thread::sleep(Duration::from_millis(1));
    }

    fn wait(&mut self, fields: u64) {
        for _ in 0..fields {
            self.vblank();
        }
    }

    // -- UART primitives (§1, §1.1) -----------------------------------------------

    /// `$97C8`.
    fn uart_init(&mut self) {
        self.poke(LCR, 0x83);
        self.poke(THR, 0x30);
        self.poke(DLM, 0);
        self.poke(LCR, 0x03);
        self.poke(DLM, 0);
        self.poke(MCR, 0);
        for _ in 0..256 {
            self.peek(THR);
        }
        self.peek(LCR);
        self.peek(LSR);
        self.peek(MSR);
    }

    /// `$9AE2`: wait for TEMT (20 s), then write THR.
    fn putc(&mut self, byte: u8) -> Result<()> {
        let deadline = self.field + 20 * SECOND;
        while self.peek(LSR) & 0x40 == 0 {
            if self.field > deadline {
                return Err(Failed("transmitter stuck"));
            }
            self.vblank();
        }
        self.poke(THR, byte);
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        bytes.iter().try_for_each(|&byte| self.putc(byte))
    }

    /// `$9A02` / `$9A4C` + `$9AD4`.
    fn getc(&mut self, seconds: u64) -> Result<u8> {
        let deadline = self.field + seconds * SECOND;
        while self.peek(LSR) & 1 == 0 {
            if self.field > deadline {
                return Err(Failed("receive timeout"));
            }
            self.vblank();
        }
        Ok(self.peek(THR))
    }

    // -- modem layer (§2) ---------------------------------------------------------

    /// `$9830`: each byte must come back as its echo, then two result bytes.
    fn verified(&mut self, command: &[u8]) -> Result<u8> {
        for &byte in command {
            self.putc(byte)?;
            if self.getc(60)? != byte {
                return Err(Failed("echo mismatch"));
            }
        }
        let result = self.getc(60)?;
        self.getc(60)?;
        Ok(result)
    }

    /// `$98F8` then `$9970`: skip to the first digit, consume one more byte.
    fn dial(&mut self, command: &[u8]) -> Result<u8> {
        for &byte in command {
            self.putc(byte)?;
            if self.getc(60)? != byte {
                return Err(Failed("dial echo mismatch"));
            }
        }
        loop {
            let byte = self.getc(60)?;
            if byte.is_ascii_digit() {
                self.getc(60)?;
                return Ok(byte);
            }
        }
    }

    /// `$70F0` then `$6CF0`.
    fn connect(&mut self) -> Result<u8> {
        self.uart_init();
        self.put(b"AT&F\r")?;
        self.put(b"ATH0\r")?;
        self.wait(4 * SECOND);
        for _ in 0..3 {
            self.uart_init();
            if self.verified(b"AT&F&C1V0B0%L3L3\r")? == b'0' {
                break;
            }
        }
        if self.verified(b"AT%L3\r")? == b'0' {
            self.verified(b"ATH1\r")?;
        }
        if self.verified(b"ATS7=90S9=90\r")? != b'0' {
            return Err(Failed("S registers refused"));
        }
        self.dial(b"ATX3DT0800123456\r")
    }

    /// `$7E9C` (once) after `#bye#` and `$71B8`.
    fn hang_up(&mut self) -> Result<()> {
        self.put(b"ATH0\r")?;
        self.uart_init();
        self.put(b"+++\r")?;
        self.put(b"ATH0\r")?;
        self.wait(SECOND);
        self.uart_init();
        Ok(())
    }

    // -- host login (§3) -----------------------------------------------------------

    /// `$89AA`: naive match of `gin:`, CR on a broken partial match.
    fn wait_gin(&mut self) -> Result<()> {
        let pattern = b"gin:";
        let (mut i, mut matched) = (0, false);
        while i < pattern.len() {
            let byte = self.getc(5)?;
            if matched {
                if byte == pattern[i] {
                    i += 1;
                } else {
                    (i, matched) = (0, false);
                    self.putc(b'\r')?;
                }
            } else if byte == pattern[i] {
                (i, matched) = (1, true);
            }
        }
        Ok(())
    }

    fn wait_ack(&mut self) -> Result<()> {
        loop {
            match self.getc(20)? {
                0x06 => return Ok(()),
                0x15 => return Err(Failed("NAK")),
                _ => {}
            }
        }
    }

    /// `$7EE0`, `$6DEA`.
    fn login(&mut self) -> Result<()> {
        self.wait_gin()?;
        self.put(b"meganet\r")?;
        self.wait(2 * SECOND);
        self.put(b"guerta\r")?;
        self.wait(SECOND);
        self.put(b"MAURICIO")?;
        self.wait_ack()?;
        self.put(&[0x10; 10])?;
        self.wait_ack()?;
        self.expect(b"#bemvindo#")?;
        if self.token()? != 4 {
            return Err(Failed("no ready after bemvindo"));
        }
        Ok(())
    }

    // -- link layer (§4) -------------------------------------------------------------

    /// `$8D24` + `$91A8`.
    fn send_frame(&mut self, data: &[u8]) -> Result<()> {
        let sum = data
            .iter()
            .fold(u16::from(self.tx_seq) + data.len() as u16, |sum, &b| {
                sum.wrapping_add(u16::from(b))
            });
        let mut frame = vec![2, data.len() as u8, self.tx_seq];
        frame.extend_from_slice(data);
        frame.extend_from_slice(&[sum as u8, (sum >> 8) as u8, 3]);
        for _ in 0..10 {
            self.put(&frame)?;
            loop {
                match self.getc(5) {
                    Ok(0x06) => {
                        self.tx_seq = self.tx_seq.wrapping_add(1);
                        return Ok(());
                    }
                    Ok(0x02) => {
                        self.stx_pending = true;
                        self.tx_seq = self.tx_seq.wrapping_add(1);
                        return Ok(());
                    }
                    Ok(0x15) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
        Err(Failed("frame not acknowledged"))
    }

    /// `$8970`.
    fn send(&mut self, data: &[u8]) -> Result<()> {
        data.chunks(127)
            .try_for_each(|chunk| self.send_frame(chunk))
    }

    /// `$9024`.
    fn receive_frame(&mut self) -> Result<Vec<u8>> {
        for _ in 0..10 {
            if self.stx_pending {
                self.stx_pending = false;
            } else {
                while self.getc(60)? != 2 {}
            }
            let len = self.getc(60)? & 0x7f;
            let seq = self.getc(60)?;
            let data = (0..len)
                .map(|_| self.getc(60))
                .collect::<Result<Vec<u8>>>()?;
            let sum = u16::from(self.getc(60)?) << 8 | u16::from(self.getc(60)?);
            let expected = data.iter().fold(u16::from(len) + u16::from(seq), |s, &b| {
                s.wrapping_add(u16::from(b))
            });
            if seq == self.rx_seq.wrapping_sub(1) {
                self.putc(0x06)?;
                continue;
            }
            if sum == expected && seq == self.rx_seq {
                self.putc(0x06)?;
                self.rx_seq = self.rx_seq.wrapping_add(1);
                return Ok(data);
            }
            self.putc(0x15)?;
        }
        Err(Failed("too many bad frames"))
    }

    /// `$8E76` + `$8E4E`.
    fn sgetc(&mut self) -> Result<u8> {
        while self.position >= self.stream.len() {
            self.stream = self.receive_frame()?;
            self.position = 0;
        }
        self.position += 1;
        Ok(self.stream[self.position - 1])
    }

    // -- session stream (§5.1) ----------------------------------------------------

    /// `$88EA`.
    fn expect(&mut self, pattern: &[u8]) -> Result<()> {
        let (mut i, mut matched) = (0, false);
        while i < pattern.len() {
            let byte = self.sgetc()?;
            if matched && byte == pattern[i] {
                i += 1;
            } else if matched {
                (i, matched) = (0, false);
            } else if byte == pattern[i] {
                (i, matched) = (1, true);
            }
        }
        Ok(())
    }

    /// `$884E`: index into `$178B4`, 7 for none.
    fn token(&mut self) -> Result<usize> {
        let mut text = Vec::new();
        let mut previous = 0;
        while text.len() <= 0x100 {
            let byte = self.sgetc()?;
            if byte == b'\r' && previous == b'#' {
                break;
            }
            previous = byte;
            text.push(byte);
        }
        let text = String::from_utf8_lossy(&text).into_owned();
        Ok(["item", "sep", "end", "begin", "ready", "welcome", "abril"]
            .iter()
            .position(|keyword| text.contains(keyword))
            .unwrap_or(7))
    }

    /// `$8C5C`.
    fn body(&mut self, maximum: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let byte = self.sgetc()?;
            if byte == b'#' {
                return Ok(out);
            }
            if out.len() < maximum && byte >= 0x0d {
                out.push(byte);
            }
        }
    }

    // -- commands (§5.2) ------------------------------------------------------------

    /// `$7FEE`.
    fn identify(&mut self, user: &str, password: &str) -> Result<(String, [usize; 2])> {
        self.send(format!("#id {user} {password} SSO#\r").as_bytes())?;
        self.expect(b"#message begin#\r")?;
        let text = self.body(504)?;
        self.expect(b"message end#\r")?;
        let tokens = [self.token()?, self.token()?];
        Ok((text.iter().map(|&b| char::from(b)).collect(), tokens))
    }

    fn list(&mut self, separator: usize) -> Result<Vec<Vec<u8>>> {
        let mut items = Vec::new();
        loop {
            items.push(self.body(25_000)?);
            match self.token()? {
                t if t == separator => {}
                2 if self.token()? == 4 => return Ok(items),
                _ => return Err(Failed("bad list token")),
            }
        }
    }

    /// `$83B0`.
    fn news(&mut self, group: u8) -> Result<Vec<Vec<u8>>> {
        self.send(format!("#send news {}#\r", char::from(group)).as_bytes())?;
        self.expect(format!("#begin news {}#\r", char::from(group)).as_bytes())?;
        self.list(0)
    }

    /// `$8542`.
    fn mail(&mut self) -> Result<Vec<Vec<u8>>> {
        self.send(b"#send mail#\r")?;
        if self.token()? != 3 {
            return Err(Failed("no begin mail"));
        }
        self.list(1)
    }

    /// `$8668`.
    #[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
    fn upload_mail(&mut self, messages: &[(&str, &str, &str)]) -> Result<()> {
        self.send(b"#get mail#\r")?;
        if self.token()? != 4 {
            return Err(Failed("no ready before mail upload"));
        }
        self.send(b"#begin mail#\r")?;
        for (index, (to, subject, body)) in messages.iter().enumerate() {
            if index != 0 {
                self.send(b"#sep#\r")?;
            }
            self.send(format!("To: {to}\r").as_bytes())?;
            self.send(format!("Subject: {subject}\r\r").as_bytes())?;
            self.send(format!("{body}\r").as_bytes())?;
        }
        self.send(b"#end mail#\r")?;
        if self.token()? != 4 {
            return Err(Failed("no ready after mail upload"));
        }
        Ok(())
    }
}

fn server() -> String {
    std::env::var("TOP_MEGANET_TEST_SERVER")
        .expect("set TOP_MEGANET_TEST_SERVER=host:port of a running meganet-server")
}

#[test]
#[ignore = "needs a running meganet-server; see the module comment"]
fn full_session_through_the_uart_and_modem() {
    let mut guest = Guest::new(server());
    assert_eq!(guest.connect().unwrap(), b'1', "CONNECT expected");
    assert_eq!(guest.peek(MSR) & 0x80, 0x80, "carrier while online");
    guest.login().unwrap();
    let (text, tokens) = guest.identify("paulo", "abc123").unwrap();
    assert!(!text.contains("ERRO"), "{text}");
    assert_eq!(tokens[1], 4, "ready after the flag token");
    let outros = guest.news(b'4').unwrap();
    assert_eq!(outros.len(), 4, "Outros has four fixed slots (§5.5)");
    let mails = guest.mail().unwrap();
    assert!(!mails.is_empty());
    guest.send(b"#bye#\r").unwrap();
    guest.hang_up().unwrap();
    assert_eq!(guest.modem.state(), State::Command);
    assert_eq!(guest.peek(MSR) & 0x80, 0, "carrier dropped");
    let log = guest.log.lock().unwrap();
    for expected in ["AT> AT&F&C1V0B0%L3L3", "AT> ATX3DT0800123456", "AT> +++"] {
        assert!(
            log.iter().any(|line| line == expected),
            "{expected}: {log:?}"
        );
    }
    assert!(log.iter().any(|line| line.starts_with("connected to")));
}

#[test]
#[ignore = "needs a running meganet-server; see the module comment"]
fn user_erro_gets_the_error_text() {
    let mut guest = Guest::new(server());
    assert_eq!(guest.connect().unwrap(), b'1');
    guest.login().unwrap();
    let (text, _) = guest.identify("erro", "abc123").unwrap();
    assert!(text.contains("ERRO"), "{text}");
    guest.send(b"#bye#\r").unwrap();
    guest.hang_up().unwrap();
}

#[test]
#[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
#[ignore = "needs a local Wrangler Worker with a fresh D1 database; see the module comment"]
fn local_worker_session_through_the_uart_and_gateway() {
    let url = std::env::var("TOP_MEGANET_TEST_WORKER")
        .expect("set TOP_MEGANET_TEST_WORKER=http://127.0.0.1:<port> for a local Worker");
    let mut guest = Guest::new(url.clone());
    let result = guest.connect();
    assert_eq!(
        result.unwrap(),
        b'1',
        "modem log: {:?}",
        guest.log.lock().unwrap()
    );
    guest.login().unwrap();
    let (text, tokens) = guest.identify("toptest", "abc123").unwrap();
    assert!(text.contains("criada agora"), "{text}");
    assert_eq!(tokens, [6, 4]);
    let welcome = guest.mail().unwrap();
    assert_eq!(welcome.len(), 1);
    assert!(
        welcome[0]
            .windows(22)
            .any(|s| s == b"Bem-vindo ao MEGA NET!")
    );
    assert_eq!(guest.news(b'4').unwrap().len(), 4);
    guest
        .upload_mail(&[
            ("toptest", "Teste", "Mensagem para mim"),
            ("unknown4", "Teste", "Mensagem sem destino"),
            ("sugestoes@meganet.tectoy.com.br", "Ideia", "Mais jogos"),
        ])
        .unwrap();
    let mails = guest.mail().unwrap();
    assert_eq!(mails.len(), 3);
    for (mail, text) in mails.iter().zip([
        "Mensagem para mim",
        "MAILER-DAEMON",
        "Recebemos a sua sugestão",
    ]) {
        let mail: String = mail.iter().copied().map(char::from).collect();
        assert!(mail.contains(text), "{mail:?}");
    }
    // The next exchange carries the ACK for that download.
    guest.send(b"#bye#\r").unwrap();
    for _ in 0..60 * SECOND {
        if guest.modem.state() == State::Dropped {
            break;
        }
        guest.vblank();
    }
    assert_eq!(guest.modem.state(), State::Dropped);
    guest.hang_up().unwrap();
    assert_eq!(guest.modem.state(), State::Command);
    assert_eq!(guest.peek(MSR) & 0x80, 0);

    let mut guest = Guest::new(url);
    assert_eq!(guest.connect().unwrap(), b'1');
    guest.login().unwrap();
    let (text, _) = guest.identify("toptest", "abc123").unwrap();
    assert!(text.contains("Bem-vindo de volta"), "{text}");
    assert_eq!(guest.mail().unwrap(), [b""]);
    guest.send(b"#bye#\r").unwrap();
    guest.hang_up().unwrap();
}

#[test]
fn closed_port_reads_as_no_carrier() {
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let mut guest = Guest::new(address);
    assert_eq!(guest.connect().unwrap(), b'3', "NO CARRIER");
    assert_eq!(guest.modem.state(), State::Command);
}
