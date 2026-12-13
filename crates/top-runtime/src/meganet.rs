// SPDX-License-Identifier: MPL-2.0
//! Tec Toy Mega Net — host modem (high-level Hayes emulation).
//!
//! # Used in
//!
//! Mega Drive / Genesis with the Tec Toy Mega Net cartridge
//! (`crates/top-cart/src/meganet.rs`). The runtime attaches the modem only
//! when the loaded board is `MegaNet`. The desktop enables the
//! `meganet-gateway` runtime feature; command-line and benchmark tools
//! omit it and can still use an explicit TCP address. Mega Net online is
//! exclusive to the desktop app. The libretro core intentionally has no
//! Mega Net modem.
//!
//! # Overview
//!
//! This is high-level emulation: [`Hayes`] answers what the program waits
//! for and nothing else (single-source \[1] §2, §10). It is not a modem
//! model. The cartridge program speaks the host login, link framing and
//! `#…#` session protocol described in \[1] §3–§7. The runtime can answer
//! login and link frames locally and relay session bytes to the service,
//! or relay the entire modem stream to the reference Python server. It
//! lives outside `top-core` because it touches the network and the wall
//! clock. The core sees only the UART queues, exchanged between fields.
//! See the HTTPS gateway in `gateway.rs` and its link layer in
//! `gateway/link.rs`.
//!
//! # Register / port map
//!
//! ```text
//! State     Guest byte                                    Result
//! command   any                                           echoed, CR included,
//!                                                         never an LF ([1] §2.1)
//! command   CR ending a line starting with AT             0 CR (V0 OK) for every
//!                                                         configuration command
//!                                                         ([1] §2.2)
//! command   CR ending AT…D…                               dial, then 1 CR (CONNECT)
//!                                                         before any server byte,
//!                                                         or 3 CR (NO CARRIER)
//!                                                         ([1] §2.1, §2.3, §10)
//! command   CR ending ATH / ATH0                          0 CR, close connection.
//!                                                         ATH1 only answers 0 CR
//!                                                         ([1] §2.2)
//! command   CR ending ATA                                 3 CR: answering unsupported
//! command   CR ending a line not AT…                      no result ([1] §2.4)
//! dialling  any                                           ignored
//! online    any                                           to gateway/TCP, no echo.
//!                                                         +++ CR returns to command
//!                                                         mode, queues 0 CR, no
//!                                                         guard time ([1] §2.4)
//! dropped   any                                           discarded, no echo, until
//!                                                         +++ CR ([1] §10)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Hayes command mode.** Every byte is echoed, CR included, never an
//!    LF (single-source \[1] §2.1, `$9830`: every byte is compared). A CR
//!    ending a line that starts with `AT` answers `0\r` (`V0` OK) for every
//!    configuration command ([1] §2.2). A line that is not `AT…` gets no
//!    result (`+++\r` and empty lines from the reset loop, [1] §2.4). See
//!    [`Hayes::from_guest`].
//! 2. **Dialling.** The dialled number is logged and otherwise ignored:
//!    every dial goes to the configured server. The dial command the
//!    program sends is `ATX3DT<number>` or `ATX3DP,<number>` (single-source
//!    \[1] §2.3), so `D` is found by walking the AT command line, not by a
//!    `ATD` prefix. `CONNECT` is answered as `1`, the only code the program
//!    accepts besides `10` ([1] §2.1, `$7F3A`). On failure the answer is
//!    `3\r` (NO CARRIER) before any server byte. `ATH`/`ATH0` answer `0\r`
//!    and close the connection; `ATH1` takes the line off hook and only
//!    answers `0\r` ([1] §2.2). `ATA` answers `3\r`: answering is not
//!    supported (fax and the factory jig only, [1] §8, §9). While dialling
//!    the program sends nothing and guest bytes are ignored. See `parse`.
//! 3. **Online and dropped.** Bytes pass to the gateway or TCP stream with
//!    no echo. `+++` immediately followed by CR returns to command mode and
//!    queues `0\r`, with no guard time ([1] §2.4); this closes the gateway
//!    call and leaves a TCP socket open until hang-up or redial. When the
//!    server closes the connection, guest bytes are discarded with no echo
//!    until `+++\r`, and nothing is sent to the guest: the program never
//!    looks for NO CARRIER in data mode and leaves by its own timeouts
//!    ([1] §10). See [`Hayes::server_closed`].
//! 4. **Transport.** TCP connect runs on its own thread (10 s timeout per
//!    resolved address). The gateway checks `GET /v1/health` on a worker
//!    thread with a 10 s timeout before reporting CONNECT. The desktop
//!    notice and log show the reason for a dial failure. Gateway login,
//!    link and network I/O also run on worker threads. The field pump
//!    exchanges queued bytes without blocking on the network.
//! 5. **Configuration.** The server is resolved in this order: environment
//!    variable `TOP_MEGANET_SERVER` ([`SERVER_ENV`]); desktop configuration,
//!    global `[options]` key `meganet_server` ([`SERVER_OPTION`]); default
//!    `https://meganet.topemu.org` ([`DEFAULT_SERVER`]). Use an `https://`
//!    base URL for the Worker gateway and `tcp://host:port` for the raw
//!    Python server or other TCP debugging. Bare `host:port` continues to
//!    use raw TCP. Plain HTTP is accepted only at the loopback addresses
//!    `127.0.0.1` and `[::1]` for local Worker testing. URL schemes are
//!    case-insensitive. See [`server_address`].
//! 6. **Attachment and logging.** The runtime attaches the modem only when
//!    the loaded board is `MegaNet`. It logs to standard error with the
//!    prefix `topemu: meganet:`: the server address at attach, every
//!    command line (`AT> …`), dial, connect, hang-up and connection end.
//!    See [`Modem::new`].
//! 7. **HTTPS gateway.** After CONNECT, the gateway sends the Mega Net
//!    banner and login prompt, accepts the cartridge's fixed host
//!    credentials and ACKs `MAURICIO` and the first DLE or NUL training
//!    byte once each; these steps happen locally (single-source \[1] §3).
//!    Framing, the `/v1/exchange` relay, retries and timeouts are documented
//!    in `gateway.rs`. Coverage: `meganet/tests.rs` exercises every command
//!    of \[1] §2.2–§2.4, tone and pulse dial, CONNECT before server bytes,
//!    NO CARRIER, escape and hang-up, server close, and a modem against a
//!    local TCP listener; `crates/top-runtime/tests/meganet_server.rs` runs
//!    a cartridge-side driver written from \[1] (each step cites its
//!    routine) through the real UART registers and modem — account creation,
//!    welcome, news, mail to self, an unknown-address bounce, the suggestion
//!    reply and acknowledgement of downloaded mail. The raw TCP scenarios
//!    need `TOP_MEGANET_TEST_SERVER`; the local Worker scenario needs
//!    Wrangler, fresh local D1 migrations and `TOP_MEGANET_TEST_WORKER`.
//!    These server tests are opt-in. Headless, the real program reaches the
//!    main menu and the "1ª VEZ" registration form but does not get as far
//!    as dialling: it refuses to connect until user, password and phone are
//!    filled ([1] §5.3), those fields live only in work RAM, and the form is
//!    typed on an on-screen keyboard whose pointer moves only while a
//!    direction is held, so a script cannot fill the 16 mandatory fields.
//!    The dial path is therefore checked by the UART-level session above
//!    and by the owner on the desktop build.
//!
//! # Known unknowns
//!
//! - [U-0592] — Line timing without 2400 bit/s pacing; `+++` without a guard
//!   time and `1` vs `10` for CONNECT on the production modem; hang-up
//!   behaviour in data mode.
//! - [U-0590] and [U-0591] — UART decode, part, clock and reset state:
//!   `crates/top-cart/src/meganet.rs`.
//!
//! # References
//!
//! 1. Archived project notes, *Tec Toy Mega Net (Brazil, 1995): cartridge,
//!    modem and online protocol*, `knowledge/topics/meganet-tectoy-protocol.md`
//!    (2026-12), cited as MN1. See `crates/top-cart/src/meganet.rs` \[1].
//! 2. Tower of Power, [Worker API contract](https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/worker/README.md#api-v1).
//! 3. Tower of Power, [reference bridge](https://github.com/Tower-of-Power/meganet-server/blob/feat/https-worker/meganet_server/bridge.py).
//!
//! [U-0590]: archived source
//! [U-0591]: archived source
//! [U-0592]: archived source
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::mpsc,
    thread,
    time::Duration,
};

#[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
mod gateway;

/// Server used when neither the environment nor the configuration names one.
pub const DEFAULT_SERVER: &str = "https://meganet.topemu.org";
/// Environment variable that overrides the configured server.
pub const SERVER_ENV: &str = "TOP_MEGANET_SERVER";
/// Global option key in the desktop configuration's `[options]` table.
pub const SERVER_OPTION: &str = "meganet_server";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Hayes V0 result codes the cartridge reads (protocol §2.1).
const OK: &[u8] = b"0\r";
const CONNECT: &[u8] = b"1\r";
const NO_CARRIER: &[u8] = b"3\r";

/// The server address: environment first, then configuration, then default.
#[must_use]
pub fn server_address(configured: Option<&str>) -> String {
    std::env::var(SERVER_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| configured.map(str::to_owned))
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_SERVER.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Echo every byte, answer each AT line with a result code.
    Command,
    /// Waiting for the connection; the guest waits for the result digit.
    Dialing,
    /// Bytes pass through in both directions.
    Online,
    /// The server closed the connection. Guest bytes are dropped (no echo,
    /// which the link layer would misread) until `+++` returns to command mode.
    Dropped,
}

/// What the command interpreter asks its host to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Connect to the server. The number is informational.
    Dial(String),
    /// Close the connection, if any.
    HangUp,
    /// A complete command line, for the log.
    Command(String),
}

/// The Hayes command interpreter, with no I/O of its own.
pub struct Hayes {
    state: State,
    line: Vec<u8>,
    /// Consecutive `+` bytes seen while online.
    pluses: u8,
    to_guest: VecDeque<u8>,
    to_server: Vec<u8>,
}

impl Default for Hayes {
    fn default() -> Self {
        Self::new()
    }
}

impl Hayes {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::Command,
            line: Vec::new(),
            pluses: 0,
            to_guest: VecDeque::new(),
            to_server: Vec::new(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Data carrier detect as the UART's MSR reports it.
    #[must_use]
    pub const fn carrier(&self) -> bool {
        matches!(self.state, State::Online)
    }

    /// Bytes waiting for the guest's receive queue, in order.
    pub fn to_guest(&mut self) -> &mut VecDeque<u8> {
        &mut self.to_guest
    }

    /// Bytes waiting for the server; the caller takes them.
    pub fn take_to_server(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.to_server)
    }

    fn reply(&mut self, bytes: &[u8]) {
        self.to_guest.extend(bytes);
    }

    /// One byte the guest wrote to the UART.
    pub fn from_guest(&mut self, byte: u8, actions: &mut Vec<Action>) {
        match self.state {
            State::Command => self.command_byte(byte, actions),
            // A real modem aborts the dial on a key press; the cartridge
            // never sends one while it waits for the result.
            State::Dialing => {}
            State::Online | State::Dropped => {
                if self.state == State::Online {
                    self.to_server.push(byte);
                }
                // `+++` then CR, with no guard time (protocol §2.4).
                if byte == b'+' {
                    self.pluses = self.pluses.saturating_add(1);
                } else {
                    if byte == b'\r' && self.pluses == 3 {
                        self.state = State::Command;
                        self.line.clear();
                        actions.push(Action::Command("+++".into()));
                        self.reply(OK);
                    }
                    self.pluses = 0;
                }
            }
        }
    }

    fn command_byte(&mut self, byte: u8, actions: &mut Vec<Action>) {
        // E1: echo everything, CR included, never an LF (protocol §2.1).
        self.to_guest.push_back(byte);
        match byte {
            b'\r' => {
                let line = std::mem::take(&mut self.line);
                self.execute(&line, actions);
            }
            // Backspace edits the line, as on a Hayes modem.
            0x08 => {
                self.line.pop();
            }
            b'\n' => {}
            _ if self.line.len() < 256 => self.line.push(byte),
            _ => {}
        }
    }

    fn execute(&mut self, line: &[u8], actions: &mut Vec<Action>) {
        let text = String::from_utf8_lossy(line).trim().to_owned();
        if text.is_empty() {
            return;
        }
        actions.push(Action::Command(text.clone()));
        let upper = text.to_ascii_uppercase();
        let Some(body) = upper.strip_prefix("AT") else {
            // Not a command line: a Hayes modem ignores it.
            return;
        };
        match parse(body) {
            Parsed::Dial(number) => {
                self.state = State::Dialing;
                actions.push(Action::Dial(number));
            }
            Parsed::Answer => self.reply(NO_CARRIER),
            Parsed::Other { hang_up } => {
                if hang_up {
                    actions.push(Action::HangUp);
                }
                self.reply(OK);
            }
        }
    }

    /// The connection opened. `CONNECT` reaches the guest before any
    /// server byte (protocol §2.3 and §10).
    pub fn connected(&mut self) {
        if self.state == State::Dialing {
            self.reply(CONNECT);
            self.state = State::Online;
            self.pluses = 0;
        }
    }

    /// The connection could not be opened: `NO CARRIER`, shown by the
    /// cartridge as "Sem portadora".
    pub fn connect_failed(&mut self) {
        if self.state == State::Dialing {
            self.reply(NO_CARRIER);
            self.state = State::Command;
        }
    }

    /// Bytes from the server, delivered only while online.
    pub fn from_server(&mut self, bytes: &[u8]) {
        if self.state == State::Online {
            self.to_guest.extend(bytes);
        }
    }

    /// The server closed the connection. Nothing is reported to the guest:
    /// the cartridge never looks for `NO CARRIER` in data mode and leaves
    /// by its own timeouts (protocol §10).
    pub fn server_closed(&mut self) {
        if self.state == State::Online {
            self.state = State::Dropped;
        }
    }
}

enum Parsed {
    Dial(String),
    Answer,
    Other { hang_up: bool },
}

/// Walk the commands after `AT`. `D` takes the rest of the line. Only `H`
/// with no argument or `H0` hangs up; the cartridge sends `ATH1` to take
/// the line off hook (protocol §2.2).
fn parse(body: &str) -> Parsed {
    let bytes = body.as_bytes();
    let mut hang_up = false;
    let mut i = 0;
    let digits = |mut i: usize| {
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    while let Some(&c) = bytes.get(i) {
        i += 1;
        match c {
            b'D' => {
                let number = body[i..]
                    .trim_start_matches(['T', 'P'])
                    .chars()
                    .filter(|c| !matches!(c, ',' | ' ' | ';' | 'W' | '@' | '!'))
                    .collect();
                return Parsed::Dial(number);
            }
            b'A' => return Parsed::Answer,
            b'H' => {
                let end = digits(i);
                hang_up = matches!(&body[i..end], "" | "0");
                i = end;
            }
            // Extended prefixes take one letter, then digits.
            b'&' | b'%' | b'\\' => i = digits(i + 1),
            // Register access: S<n>=<v> or S<n>?
            b'S' => {
                i = digits(i);
                if bytes.get(i) == Some(&b'=') {
                    i = digits(i + 1);
                } else if bytes.get(i) == Some(&b'?') {
                    i += 1;
                }
            }
            // Extended syntax (`+FCLASS=1;...`) runs to the next `;`.
            b'+' => {
                while bytes.get(i).is_some_and(|&b| b != b';') {
                    i += 1;
                }
                i += 1;
            }
            _ => i = digits(i),
        }
    }
    Parsed::Other { hang_up }
}

/// The transport side of the modem.
enum Link {
    Idle,
    Connecting(mpsc::Receiver<io::Result<TcpStream>>),
    Open(TcpStream),
    #[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
    Gateway(gateway::Connection),
}

/// The modem: [`Hayes`] plus its gateway or TCP connection.
pub struct Modem {
    hayes: Hayes,
    server: String,
    link: Link,
    pending: Vec<u8>,
    actions: Vec<Action>,
    tx: Vec<u8>,
    dial_failure: Option<String>,
    log: Box<dyn FnMut(&str) + Send>,
}

impl Modem {
    /// A modem that dials a gateway URL or TCP address and logs to standard error.
    #[must_use]
    pub fn new(server: String) -> Self {
        Self::with_log(
            server,
            Box::new(|line| eprintln!("topemu: meganet: {line}")),
        )
    }

    #[must_use]
    pub fn with_log(server: String, log: Box<dyn FnMut(&str) + Send>) -> Self {
        Self {
            hayes: Hayes::new(),
            server,
            link: Link::Idle,
            pending: Vec::new(),
            actions: Vec::new(),
            tx: Vec::new(),
            dial_failure: None,
            log,
        }
    }

    #[must_use]
    pub const fn state(&self) -> State {
        self.hayes.state()
    }

    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The endpoint and reason for the last failed dial, for the host display.
    pub fn take_dial_failure(&mut self) -> Option<String> {
        self.dial_failure.take()
    }

    /// One exchange at a field boundary. `port` is the guest UART: it
    /// queues the bytes it is given and returns how many it took (or
    /// `None` without a UART), drives carrier detect and appends what the
    /// guest transmitted to the vector. Returns `false` when there is no UART.
    pub fn pump(
        &mut self,
        mut port: impl FnMut(&[u8], bool, &mut Vec<u8>) -> Option<usize>,
    ) -> bool {
        let mut tx = std::mem::take(&mut self.tx);
        tx.clear();
        if port(&[], self.hayes.carrier(), &mut tx).is_none() {
            self.tx = tx;
            return false;
        }
        for &byte in &tx {
            self.hayes.from_guest(byte, &mut self.actions);
        }
        self.tx = tx;
        self.run_actions();
        self.poll_link();
        // Echoes and server bytes reach the guest at this same boundary.
        let carrier = self.hayes.carrier();
        self.tx.clear();
        let pending = self.hayes.to_guest();
        if !pending.is_empty() {
            let (front, _) = pending.as_slices();
            let taken = port(front, carrier, &mut self.tx).unwrap_or(0);
            pending.drain(..taken);
        }
        true
    }

    fn run_actions(&mut self) {
        for action in std::mem::take(&mut self.actions) {
            match action {
                Action::Command(line) => {
                    (self.log)(&format!("AT> {line}"));
                    crate::diagnostic_log("Mega Net: command received");
                    #[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
                    if line == "+++" && matches!(self.link, Link::Gateway(_)) {
                        self.close();
                    }
                }
                Action::Dial(number) => {
                    (self.log)(&format!("dial {number:?} -> {}", self.server));
                    crate::diagnostic_log("Mega Net: dialling");
                    self.close();
                    self.dial_failure = None;
                    if matches!(scheme(&self.server), Some("http" | "https")) {
                        self.dial_gateway();
                        continue;
                    }
                    let (send, receive) = mpsc::channel();
                    let server = self.server.clone();
                    let started =
                        thread::Builder::new()
                            .name("meganet-dial".into())
                            .spawn(move || {
                                let _ = send.send(connect(&server));
                            });
                    match started {
                        Ok(_) => self.link = Link::Connecting(receive),
                        Err(error) => {
                            self.dial_failed(&error.to_string());
                        }
                    }
                }
                Action::HangUp => {
                    if matches!(self.link, Link::Open(_)) {
                        (self.log)("hang up");
                        crate::diagnostic_log("Mega Net: hang up");
                    }
                    self.close();
                }
            }
        }
    }

    fn dial_gateway(&mut self) {
        #[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
        match gateway::Connection::start(&self.server) {
            Ok(connection) => self.link = Link::Gateway(connection),
            Err(error) => self.dial_failed(&error.to_string()),
        }
        #[cfg(not(all(feature = "meganet-gateway", not(target_arch = "wasm32"))))]
        self.dial_failed("HTTPS gateway support is disabled in this build");
    }

    fn dial_failed(&mut self, reason: &str) {
        let detail = format!("{} ({reason})", self.server);
        (self.log)(&format!("no carrier: {detail}"));
        // The shared log never carries the address or the dial string, only
        // whether the default server was used and what kind of failure it was.
        let server = if self.server == DEFAULT_SERVER {
            "default server"
        } else {
            "custom server"
        };
        crate::diagnostic_log(&format!(
            "Mega Net: no carrier ({server}: {})",
            failure_kind(reason)
        ));
        self.dial_failure = Some(detail);
        self.hayes.connect_failed();
        self.link = Link::Idle;
    }

    fn close(&mut self) {
        // Bytes the guest sent before the escape in this same field still
        // go out (best effort) before the socket closes.
        self.pending.extend(self.hayes.take_to_server());
        if let Link::Open(stream) = &mut self.link {
            let _ = stream.write_all(&self.pending);
        }
        if let Link::Open(stream) = &self.link {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        self.link = Link::Idle;
        self.pending.clear();
    }

    fn poll_link(&mut self) {
        if let Link::Connecting(receive) = &self.link {
            match receive.try_recv() {
                Ok(Ok(stream)) => {
                    (self.log)(&format!("connected to {}", self.server));
                    crate::diagnostic_log("Mega Net: connected");
                    self.hayes.connected();
                    self.link = Link::Open(stream);
                }
                Ok(Err(error)) => {
                    self.dial_failed(&error.to_string());
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.dial_failed("dial worker disconnected");
                }
            }
        }
        // Guest bytes typed before the escape still go out; then stop.
        self.pending.extend(self.hayes.take_to_server());
        #[cfg(all(feature = "meganet-gateway", not(target_arch = "wasm32")))]
        if let Link::Gateway(connection) = &self.link {
            while let Some(output) = connection.poll() {
                match output {
                    gateway::Output::Connected => {
                        (self.log)(&format!("connected to {}", self.server));
                        crate::diagnostic_log("Mega Net: connected");
                        self.hayes.connected();
                    }
                    gateway::Output::Bytes(bytes) => self.hayes.from_server(&bytes),
                    gateway::Output::Ended(reason) => {
                        if self.hayes.state() == State::Dialing {
                            self.dial_failed(&reason);
                        } else {
                            self.connection_ended(&reason);
                        }
                        return;
                    }
                }
            }
            if !self.pending.is_empty() {
                connection.send(std::mem::take(&mut self.pending));
            }
            return;
        }
        let Link::Open(stream) = &mut self.link else {
            self.pending.clear();
            return;
        };
        let mut closed = None;
        while !self.pending.is_empty() {
            match stream.write(&self.pending) {
                Ok(0) => {
                    closed = Some("write returned 0".to_owned());
                    break;
                }
                Ok(n) => {
                    self.pending.drain(..n);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    closed = Some(error.to_string());
                    break;
                }
            }
        }
        let mut buffer = [0; 4096];
        while closed.is_none() {
            match stream.read(&mut buffer) {
                Ok(0) => closed = Some("closed by the server".to_owned()),
                Ok(n) => self.hayes.from_server(&buffer[..n]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => closed = Some(error.to_string()),
            }
        }
        if let Some(reason) = closed {
            self.connection_ended(&reason);
        }
    }

    fn connection_ended(&mut self, reason: &str) {
        (self.log)(&format!("connection ended: {reason}"));
        crate::diagnostic_log("Mega Net: connection ended");
        self.hayes.server_closed();
        self.link = Link::Idle;
        self.pending.clear();
    }
}

fn scheme(server: &str) -> Option<&'static str> {
    let (prefix, _) = server.split_once("://")?;
    ["https", "http", "tcp"]
        .into_iter()
        .find(|name| prefix.eq_ignore_ascii_case(name))
}

/// A fixed description of a dial failure, safe for the shared diagnostic log:
/// the raw reason can quote the server URL or a resolved address.
fn failure_kind(reason: &str) -> &'static str {
    let reason = reason.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| reason.contains(word));
    if has(&["disabled in this build"]) {
        "gateway support not built in"
    } else if has(&[
        "invalid mega net gateway url",
        "invalid input",
        "invalid socket address",
    ]) {
        "invalid server address"
    } else if has(&["timed out", "timeout"]) {
        "connection timed out"
    } else if has(&["refused"]) {
        "connection refused"
    } else if has(&[
        "dns",
        "resolve",
        "lookup",
        "nodename",
        "host not found",
        "no address",
    ]) {
        "server name did not resolve"
    } else if has(&["tls", "certificate", "handshake"]) {
        "TLS error"
    } else if has(&["unreachable", "no route"]) {
        "network unreachable"
    } else if has(&["status", "http"]) {
        "server answered with an error"
    } else {
        "other error"
    }
}

fn connect(server: &str) -> io::Result<TcpStream> {
    let server = if scheme(server) == Some("tcp") {
        &server["tcp://".len()..]
    } else {
        server
    };
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
    for address in server.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => {
                stream.set_nonblocking(true)?;
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests;
