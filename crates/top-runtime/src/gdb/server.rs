// SPDX-License-Identifier: MPL-2.0
//! A read-only GDB Remote Serial Protocol server for one Mega Drive
//! session.
//!
//! The stub serves a single client over a loopback TCP listener. It can
//! read registers and memory, set instruction breakpoints and run or
//! single-step the 68000, but it never writes guest state on the client's
//! behalf: every write packet and every explicit resume address is
//! refused, so a debug run leaves the machine exactly as Play would.

use std::{
    collections::BTreeMap,
    io,
    net::{SocketAddr, TcpListener, TcpStream},
};

use top_host_api::{
    AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch,
    Probe, Rule, RuleId, RuleSelector, RunControl, RunOutcome, StepUnit, StopReason, VideoOut,
};
use top_session::{DebugSession, M68K, M68K_SPACE};

use super::{
    m68k,
    protocol::{Connection, PacketEvent, PollInterrupt},
};

/// Largest single memory read (`m` packet) this stub serves.
const MAX_MEMORY_READ: u64 = 4096;

#[derive(Default)]
struct NullAudio;

impl AudioSink for NullAudio {
    fn push(&mut self, _batch: PcmBatch<'_>) {}
}

#[derive(Default)]
struct NullEffects;

impl EffectSink for NullEffects {
    fn stage(&mut self, _effect: Effect) {}
}

fn run_control() -> RunControl {
    RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    }
}

/// A loopback-only GDB stub listener.
pub struct GdbServer {
    listener: TcpListener,
}

impl GdbServer {
    /// Bind a loopback address. Non-loopback addresses are refused with
    /// [`io::ErrorKind::PermissionDenied`] so the stub can never be
    /// exposed beyond this host by accident.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::PermissionDenied`] for a non-loopback
    /// address, or the listener's bind error.
    pub fn bind(addr: SocketAddr) -> io::Result<Self> {
        if !addr.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("gdb: refusing non-loopback address {addr}"),
            ));
        }
        Ok(Self {
            listener: TcpListener::bind(addr)?,
        })
    }

    /// The bound address, with the real port when port 0 was requested.
    ///
    /// # Errors
    /// Propagates the listener's local-address error.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Serve one client session over `session` until it detaches, is
    /// killed, or disconnects, clearing every GDB-owned rule on the way
    /// out.
    ///
    /// # Errors
    /// Propagates accept and stream errors, including oversized packets.
    pub fn serve(&self, session: &mut DebugSession) -> io::Result<()> {
        let (stream, _) = self.listener.accept()?;
        let _ = stream.set_nodelay(true);
        let mut conn = Connection::new(stream);
        let mut handler = Handler::default();
        loop {
            match conn.read_packet() {
                Ok(Some(PacketEvent::Packet(payload))) => {
                    match handler.handle(&mut conn, session, &payload) {
                        Ok(Control::Continue) => {}
                        Ok(Control::Detach | Control::Kill | Control::Disconnect) => {
                            handler.clear_all(session);
                            return Ok(());
                        }
                        Err(error) => {
                            handler.clear_all(session);
                            return Err(error);
                        }
                    }
                }
                Ok(Some(PacketEvent::Interrupt)) => {}
                Ok(None) => {
                    handler.clear_all(session);
                    return Ok(());
                }
                Err(error) => {
                    handler.clear_all(session);
                    return Err(error);
                }
            }
        }
    }

    /// Bind `addr`, wrap `system` in a [`DebugSession`] and serve one
    /// client session.
    ///
    /// # Errors
    /// Propagates bind, accept and stream errors. See [`GdbServer::bind`].
    pub fn serve_md(addr: SocketAddr, system: top_core::System<top_core::Md>) -> io::Result<()> {
        let server = Self::bind(addr)?;
        let mut session = DebugSession::new(system);
        server.serve(&mut session)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Continue,
    Detach,
    Kill,
    Disconnect,
}

#[derive(Default)]
struct Handler {
    /// Breakpoint type (0 = software, 1 = hardware) and address to rule.
    breakpoints: BTreeMap<(u8, u32), RuleId>,
    step_rule: Option<RuleId>,
    /// Set when the client disconnects while the target is running.
    eof: bool,
}

impl Handler {
    fn clear_all(&mut self, session: &mut DebugSession) {
        if let Some(id) = self.step_rule.take() {
            let _ = session.clear_rule(id);
        }
        for (_, id) in std::mem::take(&mut self.breakpoints) {
            let _ = session.clear_rule(id);
        }
    }

    fn cancel_step(&mut self, session: &mut DebugSession) {
        if let Some(id) = self.step_rule.take() {
            let _ = session.clear_rule(id);
        }
    }

    /// Handle one packet payload. `session` is the debug session the
    /// connection owns. Breakpoints live in `self`; a step rule armed by
    /// `s` also lives there so it can be cancelled on Ctrl-C.
    fn handle(
        &mut self,
        conn: &mut Connection<TcpStream>,
        session: &mut DebugSession,
        payload: &[u8],
    ) -> io::Result<Control> {
        let text = String::from_utf8_lossy(payload).into_owned();
        // Packets that end the session.
        if text == "D" || text.starts_with("D;") {
            self.clear_all(session);
            conn.send_packet(b"OK")?;
            return Ok(Control::Detach);
        }
        if text == "k" {
            self.clear_all(session);
            return Ok(Control::Kill);
        }
        if let Some(reply) = self.reply(conn, session, &text)? {
            conn.send_packet(reply.as_bytes())?;
        }
        if self.eof {
            self.eof = false;
            return Ok(Control::Disconnect);
        }
        Ok(Control::Continue)
    }

    /// Compute the reply for one packet, or `None` when the packet is
    /// answered with no reply at all (kill is handled in [`Self::handle`]).
    fn reply(
        &mut self,
        conn: &mut Connection<TcpStream>,
        session: &mut DebugSession,
        text: &str,
    ) -> io::Result<Option<String>> {
        // `QStartNoAckMode` is answered, then acknowledgements stop.
        if text == "QStartNoAckMode" {
            conn.send_packet(b"OK")?;
            conn.set_ack_mode(false);
            return Ok(None);
        }
        if text == "vCont?" {
            return Ok(Some("vCont;c;C;s;S;t".to_owned()));
        }
        if let Some(rest) = text.strip_prefix("vCont;") {
            return self.vcont_action(conn, session, rest);
        }
        if let Some(reply) = Self::query(text) {
            return Ok(Some(reply));
        }
        if text.starts_with("Hg") || text.starts_with("Hc") {
            return Ok(Some(Self::thread_selection(text).to_owned()));
        }
        match text {
            "?" => return Ok(Some("T05thread:1;".to_owned())),
            "g" => {
                return Ok(Some(match session.registers(M68K) {
                    Ok(registers) => m68k::format_registers(&registers),
                    Err(_) => "E01".to_owned(),
                }));
            }
            _ => {}
        }
        if let Some(rest) = text.strip_prefix('p') {
            return Ok(Some(Self::single_register(session, rest)));
        }
        // Read-only enforcement: register/memory writes and explicit
        // resume addresses are refused, never silently ignored.
        if text.starts_with(['G', 'P', 'M', 'X']) {
            return Ok(Some("E30".to_owned()));
        }
        if let Some(rest) = text.strip_prefix('m') {
            return Ok(Some(Self::memory_read(session, rest)));
        }
        if text.starts_with(['Z', 'z']) {
            return Ok(Some(self.breakpoint(session, text)));
        }
        if text == "c" || text.starts_with('C') {
            if text.contains(';') {
                return Ok(Some("E30".to_owned()));
            }
            return self.resume(conn, session, false);
        }
        if text == "s" || text.starts_with('S') {
            if text.contains(';') {
                return Ok(Some("E30".to_owned()));
            }
            return self.resume(conn, session, true);
        }
        if text.starts_with('c') || text.starts_with('s') {
            return Ok(Some("E30".to_owned()));
        }
        if text.starts_with('T') {
            return Ok(Some(
                if matches!(text, "T0" | "T1") {
                    "OK"
                } else {
                    ""
                }
                .to_owned(),
            ));
        }
        Ok(Some(String::new()))
    }

    fn thread_selection(text: &str) -> &'static str {
        match text[2..].trim() {
            "0" | "-1" | "1" => "OK",
            _ => "E22",
        }
    }

    fn query(text: &str) -> Option<String> {
        if text.starts_with("qSupported") {
            return Some(
                "PacketSize=4000;QStartNoAckMode+;qXfer:features:read+;\
                 vContSupported+;swbreak+;hwbreak+"
                    .replace(' ', ""),
            );
        }
        if text.starts_with("qXfer:features:read:") {
            return Some(m68k::features_read(text));
        }
        let reply = match text {
            "qAttached" => "1",
            "qC" => "QC1",
            "qfThreadInfo" => "m1",
            "qsThreadInfo" => "l",
            _ if text.starts_with("qSymbol") => "OK",
            _ if text.starts_with('q') || text.starts_with('v') => "",
            _ => return None,
        };
        Some(reply.to_owned())
    }

    fn vcont_action(
        &mut self,
        conn: &mut Connection<TcpStream>,
        session: &mut DebugSession,
        rest: &str,
    ) -> io::Result<Option<String>> {
        let action = rest.split(';').next().unwrap_or("");
        let action = action.split(':').next().unwrap_or("");
        match action.chars().next() {
            Some('c' | 'C') => self.resume(conn, session, false),
            Some('s' | 'S') => self.resume(conn, session, true),
            Some('t') => Ok(Some("T02thread:1;".to_owned())),
            _ => Ok(Some(String::new())),
        }
    }

    fn single_register(session: &DebugSession, rest: &str) -> String {
        let Ok(index) = u64::from_str_radix(rest.trim(), 16) else {
            return "E22".to_owned();
        };
        let Ok(index) = usize::try_from(index) else {
            return "E22".to_owned();
        };
        if index >= m68k::REGISTER_COUNT {
            return "E22".to_owned();
        }
        match session.registers(M68K) {
            Ok(registers) => {
                m68k::format_register(&registers, index).unwrap_or_else(|| "xxxxxxxx".to_owned())
            }
            Err(_) => "E01".to_owned(),
        }
    }

    fn memory_read(session: &DebugSession, rest: &str) -> String {
        let Some((addr_text, len_text)) = rest.trim().split_once(',') else {
            return "E22".to_owned();
        };
        let (Ok(addr), Ok(len)) = (
            u64::from_str_radix(addr_text.trim(), 16),
            u64::from_str_radix(len_text.trim(), 16),
        ) else {
            return "E22".to_owned();
        };
        if len > MAX_MEMORY_READ || addr.checked_add(len).is_none() {
            return "E22".to_owned();
        }
        if len == 0 {
            return String::new();
        }
        let Ok(len_usize) = usize::try_from(len) else {
            return "E22".to_owned();
        };
        let mut buf = vec![0u8; len_usize];
        if session.peek(M68K_SPACE, addr, &mut buf).is_ok() {
            return hex_encode(&buf);
        }
        // Partial fallback: return the contiguous readable prefix.
        let mut prefix = Vec::new();
        for offset in 0..len {
            let mut byte = [0u8; 1];
            match session.peek(M68K_SPACE, addr + offset, &mut byte) {
                Ok(()) => prefix.push(byte[0]),
                Err(_) => break,
            }
        }
        if prefix.is_empty() {
            "E14".to_owned()
        } else {
            hex_encode(&prefix)
        }
    }

    fn breakpoint(&mut self, session: &mut DebugSession, text: &str) -> String {
        let insert = text.starts_with('Z');
        let Some(kind) = text.as_bytes().get(1).copied() else {
            return "E22".to_owned();
        };
        // Watchpoints are unsupported in this stub; GDB expects the
        // empty (unsupported) reply for them.
        if matches!(kind, b'2' | b'3' | b'4') {
            return String::new();
        }
        if !matches!(kind, b'0' | b'1') {
            return String::new();
        }
        let bp_type = kind - b'0';
        let rest = &text[2..];
        let Some(rest) = rest.strip_prefix(',') else {
            return "E22".to_owned();
        };
        let Some((addr_text, _kind)) = rest.split_once(',') else {
            return "E22".to_owned();
        };
        let Ok(addr) = u64::from_str_radix(addr_text.trim(), 16) else {
            return "E22".to_owned();
        };
        if addr > 0x00ff_ffff || addr & 1 != 0 {
            return "E22".to_owned();
        }
        let Ok(addr) = u32::try_from(addr) else {
            return "E22".to_owned();
        };
        let key = (bp_type, addr);
        if insert {
            if self.breakpoints.contains_key(&key) {
                return "OK".to_owned();
            }
            return match session.set_rule(Rule {
                source: M68K,
                selector: RuleSelector::Instruction { pc: addr },
            }) {
                Ok(id) => {
                    self.breakpoints.insert(key, id);
                    "OK".to_owned()
                }
                Err(DebugError::InvalidTarget) => "E22".to_owned(),
                Err(_) => "E01".to_owned(),
            };
        }
        // Removing unknown key is refused with E01 (documented behaviour).
        match self.breakpoints.remove(&key) {
            Some(id) => match session.clear_rule(id) {
                Ok(()) => "OK".to_owned(),
                Err(_) => "E01".to_owned(),
            },
            None => "E01".to_owned(),
        }
    }

    fn resume(
        &mut self,
        conn: &mut Connection<TcpStream>,
        session: &mut DebugSession,
        step: bool,
    ) -> io::Result<Option<String>> {
        let mut audio = NullAudio;
        let mut effects = NullEffects;
        if step {
            match session.step(StepUnit::Instruction { master: M68K }) {
                Ok(id) => self.step_rule = Some(id),
                Err(DebugError::InvalidTarget) => return Ok(Some("E22".to_owned())),
                Err(_) => return Ok(Some("E01".to_owned())),
            }
        }
        loop {
            match conn.poll_interrupt()? {
                PollInterrupt::Interrupt => {
                    if step {
                        self.cancel_step(session);
                    }
                    return Ok(Some("T02thread:1;".to_owned()));
                }
                PollInterrupt::Eof => {
                    self.cancel_step(session);
                    self.eof = true;
                    return Ok(None);
                }
                PollInterrupt::None => {}
            }
            let outcome = session.run_frame(
                run_control(),
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut effects,
                },
            );
            match outcome {
                RunOutcome::FrameDone => {}
                RunOutcome::Stopped(reason) => {
                    if step && reason.step_pending {
                        self.cancel_step(session);
                    }
                    if step {
                        self.step_rule = None;
                    }
                    return Ok(Some(self.stop_reply(&reason, !step)));
                }
            }
        }
    }

    fn stop_reply(&self, reason: &StopReason, with_breakpoint: bool) -> String {
        let signal = if reason.device_errors.is_empty() {
            "05"
        } else {
            "0b"
        };
        let mut reply = format!("T{signal}thread:1;");
        if with_breakpoint {
            for stop in &reason.stops {
                let found = self
                    .breakpoints
                    .iter()
                    .find(|(_, id)| **id == stop.rule_id)
                    .map(|(key, _)| key.0);
                if let Some(bp_type) = found {
                    reply.push_str(if bp_type == 0 {
                        "swbreak:;"
                    } else {
                        "hwbreak:;"
                    });
                    break;
                }
            }
        }
        reply
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}
