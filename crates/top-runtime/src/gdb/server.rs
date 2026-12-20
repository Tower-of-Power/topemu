// SPDX-License-Identifier: MPL-2.0
//! A GDB Remote Serial Protocol server for one debuggable session.
//!
//! The stub serves a single client over a loopback TCP listener. It can
//! read and write registers and memory (subject to [`GdbConfig`] and
//! the session's A0-mut admission pipeline), set instruction breakpoints
//! and read/write/access watchpoints, and continue or single-step the
//! attached CPU. When [`GdbConfig::allow_writes`] is `false` (read-only mode),
//! every write packet and explicit resume address is refused with `E30`.
//! Reverse execution moves along the recorded timeline without debugger
//! writes. Both transports negotiate each action independently.

use std::{
    collections::BTreeMap,
    io,
    net::{SocketAddr, TcpListener, TcpStream},
};

use top_host_api::{
    AccessKind, AudioSink, CoreSession, DebugError, Effect, EffectSink, ExecutionPhase,
    FrameOutputs, PcmBatch, RegisterPoke, ReverseAction, ReverseStop, RuleId, RunControl,
    RunOutcome, StepUnit, StopDetail, StopReason, VideoOut,
};
use top_session::DebugSession;

use super::{
    protocol::{Connection, PacketEvent, PollInterrupt, hex_decode_exact, hex_encode},
    target::{self, GdbArch, GdbRegister, GdbTarget},
};

/// Default loopback address for the GDB stub when no address is specified.
pub const DEFAULT_ADDR: &str = "127.0.0.1:2345";

/// Largest single memory read, write, or watchpoint range this stub serves.
const MAX_MEMORY_ACCESS: u64 = 4096;

/// Configuration for one GDB stub client session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GdbConfig {
    /// Whether write packets (`G`, `P`, `M`, `X`) and explicit resume
    /// addresses (`c<addr>`, `s<addr>`, `C<sig>;<addr>`, `S<sig>;<addr>`)
    /// are admitted. When `false`, every mutating packet returns `E30`
    /// without invoking any mutation API.
    pub allow_writes: bool,
}

impl Default for GdbConfig {
    fn default() -> Self {
        Self { allow_writes: true }
    }
}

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

/// Bind a loopback-only TCP listener, refusing any non-loopback address
/// with [`io::ErrorKind::PermissionDenied`].
pub(super) fn bind_loopback(addr: SocketAddr) -> io::Result<TcpListener> {
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("gdb: refusing non-loopback address {addr}"),
        ));
    }
    TcpListener::bind(addr)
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
        Ok(Self {
            listener: bind_loopback(addr)?,
        })
    }

    /// The bound address, with the real port when port 0 was requested.
    ///
    /// # Errors
    /// Propagates the listener's local-address error.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Serve one client session over `session` with [`GdbConfig::default`]
    /// until it detaches, is killed, or disconnects, clearing every
    /// GDB-owned rule on the way out.
    ///
    /// # Errors
    /// Propagates accept and stream errors, including oversized packets.
    pub fn serve<S: GdbTarget + CoreSession>(&self, session: &mut S) -> io::Result<()> {
        self.serve_with_config(session, GdbConfig::default())
    }

    /// Serve one client session over `session` with `config` until it
    /// detaches, is killed, or disconnects, clearing every GDB-owned
    /// breakpoint and watchpoint rule on the way out while preserving
    /// session locks and the mutation transcript.
    ///
    /// # Errors
    /// Propagates accept and stream errors, including oversized packets.
    pub fn serve_with_config<S: GdbTarget + CoreSession>(
        &self,
        session: &mut S,
        config: GdbConfig,
    ) -> io::Result<()> {
        let mut audio = NullAudio;
        let mut effects = NullEffects;
        self.serve_target(session, config, |target| {
            let outcome = target.run_frame(
                run_control(),
                &mut FrameOutputs {
                    video: VideoOut::None,
                    audio: &mut audio,
                    effects: &mut effects,
                },
            );
            Ok(match outcome {
                RunOutcome::FrameDone => None,
                RunOutcome::Stopped(reason) => Some(reason),
            })
        })
    }

    pub(super) fn serve_target<S: GdbTarget>(
        &self,
        session: &mut S,
        config: GdbConfig,
        mut advance: impl FnMut(&mut S) -> io::Result<Option<StopReason>>,
    ) -> io::Result<()> {
        if !session.permits_gdb() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "GDB disabled by integrity mode",
            ));
        }
        let (stream, _) = self.listener.accept()?;
        let _ = stream.set_nodelay(true);
        let mut conn = Connection::new(stream);
        let mut handler = Handler::new(config);
        loop {
            match conn.read_packet() {
                Ok(Some(PacketEvent::Packet(payload))) => {
                    let result = match handler.dispatch(session, &payload) {
                        PacketAction::Reply(reply) => conn.send_packet(reply.as_bytes()),
                        PacketAction::StartNoAckMode => conn.send_packet(b"OK").map(|()| {
                            conn.set_ack_mode(false);
                        }),
                        PacketAction::Resume { .. } => {
                            match run_blocking(&mut handler, &mut conn, session, &mut advance) {
                                Ok(Some(reply)) => conn.send_packet(reply.as_bytes()),
                                Ok(None) => {
                                    handler.clear_all(session);
                                    return Ok(());
                                }
                                Err(error) => Err(error),
                            }
                        }
                        PacketAction::Detach => {
                            return conn.send_packet(b"OK");
                        }
                        PacketAction::Kill => {
                            return Ok(());
                        }
                    };
                    if let Err(error) = result {
                        handler.clear_all(session);
                        return Err(error);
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

fn run_blocking<S: GdbTarget>(
    handler: &mut Handler,
    conn: &mut Connection<TcpStream>,
    session: &mut S,
    advance: &mut impl FnMut(&mut S) -> io::Result<Option<StopReason>>,
) -> io::Result<Option<String>> {
    loop {
        match conn.poll_interrupt()? {
            PollInterrupt::Interrupt => return Ok(Some(handler.finish_interrupt(session))),
            PollInterrupt::Eof => {
                handler.cancel_step(session);
                return Ok(None);
            }
            PollInterrupt::None => {}
        }
        if let Some(reason) = advance(session)? {
            return Ok(Some(handler.finish_stop(session, &reason)));
        }
    }
}

/// Transport-independent result of handling one decoded RSP packet.
pub(super) enum PacketAction {
    /// Send a reply packet and stay at the GDB prompt.
    Reply(String),
    /// Send `"OK"` and disable `+`/`-` acknowledgements once acknowledged.
    StartNoAckMode,
    /// Resume execution (`step` means a single-step rule was already armed).
    Resume { step: bool },
    /// Client sent `D` (detach); GDB-owned rules have already been cleared.
    Detach,
    /// Client sent `k` (kill); GDB-owned rules have already been cleared.
    Kill,
}

pub(super) struct Handler {
    config: GdbConfig,
    /// Breakpoint type (0 = software, 1 = hardware), address and RSP kind to rule.
    breakpoints: BTreeMap<(u8, u32, u32), RuleId>,
    /// Watchpoint type (2 = write, 3 = read, 4 = access), address and
    /// watched byte length to the underlying session access rule(s).
    watchpoints: BTreeMap<(u8, u32, u32), Vec<RuleId>>,
    step_rule: Option<RuleId>,
}

impl Handler {
    pub(super) fn new(config: GdbConfig) -> Self {
        Self {
            config,
            breakpoints: BTreeMap::new(),
            watchpoints: BTreeMap::new(),
            step_rule: None,
        }
    }

    pub(super) const fn is_stepping(&self) -> bool {
        self.step_rule.is_some()
    }

    pub(super) fn clear_all(&mut self, session: &mut dyn GdbTarget) {
        if let Some(id) = self.step_rule.take() {
            let _ = session.clear_rule(id);
        }
        for (_, id) in std::mem::take(&mut self.breakpoints) {
            let _ = session.clear_rule(id);
        }
        for (_, ids) in std::mem::take(&mut self.watchpoints) {
            for id in ids {
                let _ = session.clear_rule(id);
            }
        }
    }

    fn cancel_step(&mut self, session: &mut dyn GdbTarget) {
        if let Some(id) = self.step_rule.take() {
            let _ = session.clear_rule(id);
        }
    }

    pub(super) fn forget_all_rules(&mut self) {
        self.breakpoints.clear();
        self.watchpoints.clear();
        self.step_rule = None;
    }

    pub(super) fn forget_step(&mut self) {
        self.step_rule = None;
    }

    /// Dispatch one decoded packet payload against `session`. Breakpoints,
    /// watchpoints, and any armed step rule live in `self` so both blocking
    /// [`GdbServer`] and non-blocking live desktop attach share identical
    /// protocol behaviour and cleanup.
    pub(super) fn dispatch(&mut self, session: &mut dyn GdbTarget, payload: &[u8]) -> PacketAction {
        self.dispatch_at_prompt(session, payload, false)
    }

    pub(super) fn dispatch_at_prompt(
        &mut self,
        session: &mut dyn GdbTarget,
        payload: &[u8],
        running: bool,
    ) -> PacketAction {
        if !session.permits_gdb() {
            return PacketAction::Reply("E30".to_owned());
        }
        // Binary memory writes (`X`) carry arbitrary unescaped bytes
        // after `:`, so handle them before UTF-8 decoding.
        if let Some(rest) = payload.strip_prefix(b"X") {
            return PacketAction::Reply(self.memory_write_binary(session, rest));
        }
        let text = String::from_utf8_lossy(payload).into_owned();
        if text == "D" || text.starts_with("D;") {
            self.clear_all(session);
            return PacketAction::Detach;
        }
        if text == "k" {
            self.clear_all(session);
            return PacketAction::Kill;
        }
        if text == "QStartNoAckMode" {
            return PacketAction::StartNoAckMode;
        }
        if text == "vCont?" {
            return PacketAction::Reply("vCont;c;C;s;S;t".to_owned());
        }
        if let Some(rest) = text.strip_prefix("vCont;") {
            return self.vcont_action(session, rest);
        }
        if let Some(reply) = Self::query(session, &text) {
            return PacketAction::Reply(reply);
        }
        if text.starts_with("Hg") || text.starts_with("Hc") {
            return PacketAction::Reply(Self::thread_selection(&text).to_owned());
        }
        match text.as_str() {
            "?" => return PacketAction::Reply("T05thread:1;".to_owned()),
            "bs" => return self.reverse(session, ReverseAction::Step, running),
            "bc" => return self.reverse(session, ReverseAction::Continue, running),
            "g" => {
                let arch = session.arch();
                return PacketAction::Reply(match session.registers(arch.master()) {
                    Ok(registers) => target::format_registers(arch, &registers),
                    Err(_) => "E01".to_owned(),
                });
            }
            _ => {}
        }
        if let Some(rest) = text.strip_prefix('p') {
            return PacketAction::Reply(Self::single_register(session, rest));
        }
        if let Some(rest) = text.strip_prefix('G') {
            return PacketAction::Reply(self.write_all_registers(session, rest));
        }
        if let Some(rest) = text.strip_prefix('P') {
            return PacketAction::Reply(self.write_single_register(session, rest));
        }
        if let Some(rest) = text.strip_prefix('M') {
            return PacketAction::Reply(self.memory_write_hex(session, rest));
        }
        if let Some(rest) = text.strip_prefix('m') {
            return PacketAction::Reply(Self::memory_read(session, rest));
        }
        if text.starts_with(['Z', 'z']) {
            return PacketAction::Reply(self.breakpoint_or_watchpoint(session, &text));
        }
        if text == "c" {
            return self.prepare_resume(session, false);
        }
        if let Some(rest) = text.strip_prefix('c') {
            return self.prepare_resume_at(session, rest, false);
        }
        if text == "s" {
            return self.prepare_resume(session, true);
        }
        if let Some(rest) = text.strip_prefix('s') {
            return self.prepare_resume_at(session, rest, true);
        }
        if let Some(rest) = text.strip_prefix('C') {
            if let Some((_, addr_text)) = rest.split_once(';') {
                return self.prepare_resume_at(session, addr_text, false);
            }
            return self.prepare_resume(session, false);
        }
        if let Some(rest) = text.strip_prefix('S') {
            if let Some((_, addr_text)) = rest.split_once(';') {
                return self.prepare_resume_at(session, addr_text, true);
            }
            return self.prepare_resume(session, true);
        }
        if text.starts_with('T') {
            return PacketAction::Reply(
                if matches!(text.as_str(), "T0" | "T1") {
                    "OK"
                } else {
                    ""
                }
                .to_owned(),
            );
        }
        PacketAction::Reply(String::new())
    }

    fn thread_selection(text: &str) -> &'static str {
        match text[2..].trim() {
            "0" | "-1" | "1" => "OK",
            _ => "E22",
        }
    }

    fn reverse(
        &self,
        session: &mut dyn GdbTarget,
        action: ReverseAction,
        running: bool,
    ) -> PacketAction {
        let master = session.arch().master();
        if !session.supports_reverse(master, action) {
            return PacketAction::Reply(String::new());
        }
        if running || self.step_rule.is_some() {
            return PacketAction::Reply("E30".to_owned());
        }
        PacketAction::Reply(match session.reverse(master, action) {
            Ok(ReverseStop::Stopped(reason)) => {
                self.stop_reply(&reason, action == ReverseAction::Continue)
            }
            Ok(ReverseStop::HistoryStart) => "T05thread:1;replaylog:begin;".to_owned(),
            Err(DebugError::Unsupported) => String::new(),
            Err(DebugError::InvalidTarget) => "E22".to_owned(),
            Err(
                DebugError::Refused
                | DebugError::RefusedBecause(_)
                | DebugError::IntegrityRequiresColdBoot,
            ) => "E30".to_owned(),
            Err(_) => "E01".to_owned(),
        })
    }

    fn query(session: &dyn GdbTarget, text: &str) -> Option<String> {
        if text.starts_with("qSupported") {
            let memory_map = if session.memory_map().is_empty() {
                ""
            } else {
                "qXfer:memory-map:read+;"
            };
            let mut features = format!(
                "PacketSize=4000;QStartNoAckMode+;qXfer:features:read+;{memory_map}\
                 vContSupported+;swbreak+;hwbreak+"
            );
            let master = session.arch().master();
            if session.supports_reverse(master, ReverseAction::Step) {
                features.push_str(";ReverseStep+");
            }
            if session.supports_reverse(master, ReverseAction::Continue) {
                features.push_str(";ReverseContinue+");
            }
            return Some(features);
        }
        if text.starts_with("qXfer:features:read:") {
            return Some(target::features_read(session.arch(), text));
        }
        if text.starts_with("qXfer:memory-map:read:") {
            // A target that does not describe its map is not offered one.
            let regions = session.memory_map();
            return Some(if regions.is_empty() {
                String::new()
            } else {
                target::memory_map_read(text, &regions)
            });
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

    fn vcont_action(&mut self, session: &mut dyn GdbTarget, rest: &str) -> PacketAction {
        let action = rest.split(';').next().unwrap_or("");
        let action = action.split(':').next().unwrap_or("");
        match action.chars().next() {
            Some('c' | 'C') => self.prepare_resume(session, false),
            Some('s' | 'S') => self.prepare_resume(session, true),
            Some('t') => PacketAction::Reply("T02thread:1;".to_owned()),
            _ => PacketAction::Reply(String::new()),
        }
    }

    fn single_register(session: &dyn GdbTarget, rest: &str) -> String {
        let Ok(index) = u64::from_str_radix(rest.trim(), 16) else {
            return "E22".to_owned();
        };
        let Ok(index) = usize::try_from(index) else {
            return "E22".to_owned();
        };
        let arch = session.arch();
        let Some(register) = find_register(arch, index) else {
            return "E22".to_owned();
        };
        match session.registers(arch.master()) {
            Ok(registers) => target::format_register(register, arch.byte_order(), &registers),
            Err(_) => "E01".to_owned(),
        }
    }

    fn memory_read(session: &dyn GdbTarget, rest: &str) -> String {
        let Some((addr_text, len_text)) = rest.trim().split_once(',') else {
            return "E22".to_owned();
        };
        let (Ok(addr), Ok(len)) = (
            u64::from_str_radix(addr_text.trim(), 16),
            u64::from_str_radix(len_text.trim(), 16),
        ) else {
            return "E22".to_owned();
        };
        if len > MAX_MEMORY_ACCESS || addr.checked_add(len).is_none() {
            return "E22".to_owned();
        }
        if len == 0 {
            return String::new();
        }
        let arch = session.arch();
        let max_address = u64::from(arch.max_address());
        if addr > max_address {
            return "E14".to_owned();
        }
        let len = len.min(max_address - addr + 1);
        let space = arch.memory_space();
        let Ok(len_usize) = usize::try_from(len) else {
            return "E22".to_owned();
        };
        let mut buf = vec![0u8; len_usize];
        if session.peek(space, addr, &mut buf).is_ok() {
            return hex_encode(&buf);
        }
        // Partial fallback: return the contiguous readable prefix.
        let mut prefix = Vec::new();
        for offset in 0..len {
            let mut byte = [0u8; 1];
            match session.peek(space, addr + offset, &mut byte) {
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

    fn write_single_register(&self, session: &mut dyn GdbTarget, rest: &str) -> String {
        if !self.config.allow_writes || !session.permits_writes() {
            return "E30".to_owned();
        }
        let Some((reg_text, val_text)) = rest.split_once('=') else {
            return "E22".to_owned();
        };
        let Some(index) = parse_hex_u64(reg_text.trim()).and_then(|v| usize::try_from(v).ok())
        else {
            return "E22".to_owned();
        };
        let arch = session.arch();
        let Some(register) = find_register(arch, index) else {
            return "E22".to_owned();
        };
        let Some(value) = arch.decode_single_register(register, val_text.trim()) else {
            return "E22".to_owned();
        };
        mutation_reply(poke_register(session, register, value))
    }

    fn write_all_registers(&self, session: &mut dyn GdbTarget, mut rest: &str) -> String {
        if !self.config.allow_writes || !session.permits_writes() {
            return "E30".to_owned();
        }
        if !rest.is_ascii() {
            return "E22".to_owned();
        }
        let arch = session.arch();
        let mut values = Vec::with_capacity(arch.registers().len());
        for &register in arch.registers() {
            let Some((chunk, remaining)) = rest.split_at_checked(register.width * 2) else {
                return "E22".to_owned();
            };
            rest = remaining;
            if chunk.bytes().all(|byte| matches!(byte, b'x' | b'X')) {
                values.push(None);
                continue;
            }
            let Some(value) = arch.byte_order().decode(chunk, register.width) else {
                return "E22".to_owned();
            };
            if let Err(error) = arch.validate_register_write(register, value) {
                return map_mutation_error(error);
            }
            values.push(Some(value));
        }
        if !rest.is_empty() {
            return "E22".to_owned();
        }
        let current = match session.registers(arch.master()) {
            Ok(registers) => registers,
            Err(error) => return map_mutation_error(error),
        };
        let pokes = arch.register_pokes(&values, &current);
        if pokes.is_empty() {
            return "OK".to_owned();
        }
        mutation_reply(session.poke_registers(&pokes))
    }

    fn memory_write_hex(&self, session: &mut dyn GdbTarget, rest: &str) -> String {
        if !self.config.allow_writes || !session.permits_writes() {
            return "E30".to_owned();
        }
        let Some((header, data_hex)) = rest.split_once(':') else {
            return "E22".to_owned();
        };
        let Some((addr, len)) = parse_memory_range(header, session.arch().max_address()) else {
            return "E22".to_owned();
        };
        let Some(bytes) = hex_decode_exact(data_hex, len as usize) else {
            return "E22".to_owned();
        };
        write_memory(session, addr, &bytes)
    }

    fn memory_write_binary(&self, session: &mut dyn GdbTarget, rest: &[u8]) -> String {
        if !self.config.allow_writes || !session.permits_writes() {
            return "E30".to_owned();
        }
        let Some(colon) = rest.iter().position(|&byte| byte == b':') else {
            return "E22".to_owned();
        };
        let Ok(header) = std::str::from_utf8(&rest[..colon]) else {
            return "E22".to_owned();
        };
        let data = &rest[colon + 1..];
        let Some((addr, len)) = parse_memory_range(header, session.arch().max_address()) else {
            return "E22".to_owned();
        };
        if data.len() != len as usize {
            return "E22".to_owned();
        }
        write_memory(session, addr, data)
    }

    fn breakpoint_or_watchpoint(&mut self, session: &mut dyn GdbTarget, text: &str) -> String {
        let insert = text.starts_with('Z');
        let Some(kind) = text.as_bytes().get(1).copied() else {
            return "E22".to_owned();
        };
        if matches!(kind, b'2' | b'3' | b'4') {
            return self.watchpoint(session, insert, kind - b'0', &text[2..]);
        }
        if !matches!(kind, b'0' | b'1') {
            return String::new();
        }
        let bp_type = kind - b'0';
        let rest = &text[2..];
        let Some(rest) = rest.strip_prefix(',') else {
            return "E22".to_owned();
        };
        let Some((addr_text, kind_text)) = rest.split_once(',') else {
            return "E22".to_owned();
        };
        let (Some(addr), Some(kind)) = (
            parse_hex_u32(addr_text.trim()),
            parse_hex_u32(kind_text.trim()),
        ) else {
            return "E22".to_owned();
        };
        let arch = session.arch();
        if addr > arch.max_address() {
            return "E22".to_owned();
        }
        let rule = match arch.breakpoint(addr, kind) {
            Ok(rule) => rule,
            Err(error) => return map_rule_error(error),
        };
        let key = (bp_type, addr, kind);
        if insert {
            if self.breakpoints.contains_key(&key) {
                return "OK".to_owned();
            }
            return match session.set_rule(rule) {
                Ok(id) => {
                    self.breakpoints.insert(key, id);
                    "OK".to_owned()
                }
                Err(error) => map_rule_error(error),
            };
        }
        // Removing unknown key is refused with E01 (documented behaviour).
        match self.breakpoints.remove(&key) {
            Some(id) => match session.clear_rule(id) {
                Ok(()) => "OK".to_owned(),
                Err(error) => map_rule_error(error),
            },
            None => "E01".to_owned(),
        }
    }

    fn watchpoint(
        &mut self,
        session: &mut dyn GdbTarget,
        insert: bool,
        wp_type: u8,
        rest: &str,
    ) -> String {
        let Some(rest) = rest.strip_prefix(',') else {
            return "E22".to_owned();
        };
        let arch = session.arch();
        let Some((addr, len)) = parse_memory_range(rest, arch.max_address()) else {
            return "E22".to_owned();
        };
        let Some(span) = len.checked_sub(1) else {
            return "E22".to_owned();
        };
        let end = addr + span;
        let key = (wp_type, addr, len);
        let kinds: &[AccessKind] = match wp_type {
            2 => &[AccessKind::Write],
            3 => &[AccessKind::Read],
            4 => &[AccessKind::Read, AccessKind::Write],
            _ => return String::new(),
        };
        let rules: Result<Vec<_>, _> = kinds
            .iter()
            .map(|&kind| arch.watchpoint(kind, addr..=end))
            .collect();
        let rules = match rules {
            Ok(rules) => rules,
            Err(error) => return map_rule_error(error),
        };
        if insert {
            if self.watchpoints.contains_key(&key) {
                return "OK".to_owned();
            }
            let mut installed = Vec::with_capacity(rules.len());
            for rule in rules {
                match session.set_rule(rule) {
                    Ok(id) => installed.push(id),
                    Err(error) => {
                        for id in installed {
                            let _ = session.clear_rule(id);
                        }
                        return map_rule_error(error);
                    }
                }
            }
            self.watchpoints.insert(key, installed);
            return "OK".to_owned();
        }
        let Some(ids) = self.watchpoints.remove(&key) else {
            return "E01".to_owned();
        };
        let mut first_error = None;
        for id in ids {
            if let Err(error) = session.clear_rule(id)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        match first_error {
            None => "OK".to_owned(),
            Some(error) => map_rule_error(error),
        }
    }

    fn prepare_resume_at(
        &mut self,
        session: &mut dyn GdbTarget,
        addr_text: &str,
        step: bool,
    ) -> PacketAction {
        if !self.config.allow_writes || !session.permits_writes() {
            return PacketAction::Reply("E30".to_owned());
        }
        let arch = session.arch();
        let Some(addr) = parse_hex_u32(addr_text.trim()).filter(|&addr| addr <= arch.max_address())
        else {
            return PacketAction::Reply("E22".to_owned());
        };
        let Some(register) = find_register(arch, arch.pc_register()) else {
            return PacketAction::Reply("E22".to_owned());
        };
        if let Err(error) = poke_register(session, register, u64::from(addr)) {
            return PacketAction::Reply(map_mutation_error(error));
        }
        self.prepare_resume(session, step)
    }

    fn prepare_resume(&mut self, session: &mut dyn GdbTarget, step: bool) -> PacketAction {
        if step {
            let master = session.arch().master();
            match session.step(StepUnit::Instruction { master }) {
                Ok(id) => self.step_rule = Some(id),
                Err(DebugError::InvalidTarget) => return PacketAction::Reply("E22".to_owned()),
                Err(_) => return PacketAction::Reply("E01".to_owned()),
            }
        }
        PacketAction::Resume { step }
    }

    /// Consume a Ctrl-C interrupt while running, cancelling any armed step
    /// rule and formatting the `T02` reply.
    pub(super) fn finish_interrupt(&mut self, session: &mut dyn GdbTarget) -> String {
        self.cancel_step(session);
        "T02thread:1;".to_owned()
    }

    /// Consume a [`StopReason`] while running, clearing any armed step rule
    /// and formatting the exact RSP stop reply.
    pub(super) fn finish_stop(
        &mut self,
        session: &mut dyn GdbTarget,
        reason: &StopReason,
    ) -> String {
        let was_step = self.step_rule.is_some();
        if was_step && reason.step_pending {
            self.cancel_step(session);
        }
        if was_step {
            self.step_rule = None;
        }
        self.stop_reply(reason, !was_step)
    }

    fn stop_reply(&self, reason: &StopReason, with_breakpoint: bool) -> String {
        use std::fmt::Write as _;

        let signal = if reason.device_errors.is_empty() {
            "05"
        } else {
            "0b"
        };
        let mut reply = format!("T{signal}thread:1;");
        for stop in &reason.stops {
            if let Some((wp_type, key_addr)) = self
                .watchpoints
                .iter()
                .find(|(_, ids)| ids.contains(&stop.rule_id))
                .map(|(key, _)| (key.0, key.1))
            {
                let tag = match wp_type {
                    2 => "watch",
                    3 => "rwatch",
                    4 => "awatch",
                    _ => unreachable!("watchpoint type is 2, 3, or 4"),
                };
                let addr = match stop.detail {
                    StopDetail::Access { address, .. } => address,
                    _ => u64::from(key_addr),
                };
                let _ = write!(reply, "{tag}:{addr:x};");
                break;
            }
            if with_breakpoint
                && let Some(bp_type) = self
                    .breakpoints
                    .iter()
                    .find(|(_, id)| **id == stop.rule_id)
                    .map(|(key, _)| key.0)
            {
                reply.push_str(if bp_type == 0 {
                    "swbreak:;"
                } else {
                    "hwbreak:;"
                });
                break;
            }
        }
        reply
    }
}

fn map_rule_error(error: DebugError) -> String {
    match error {
        DebugError::InvalidTarget | DebugError::Unsupported => "E22",
        DebugError::Refused => "E30",
        _ => "E01",
    }
    .to_owned()
}

fn map_mutation_error(error: DebugError) -> String {
    match error {
        DebugError::InvalidTarget => "E22",
        DebugError::Refused | DebugError::Unsupported => "E30",
        DebugError::Unavailable => "E14",
        _ => "E01",
    }
    .to_owned()
}

fn parse_hex_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(text, 16).ok()
}

fn parse_hex_u32(text: &str) -> Option<u32> {
    u32::try_from(parse_hex_u64(text)?).ok()
}

fn parse_memory_range(header: &str, max_address: u32) -> Option<(u32, u32)> {
    let (addr_text, len_text) = header.split_once(',')?;
    let addr = parse_hex_u32(addr_text.trim())?;
    let len = parse_hex_u32(len_text.trim())?;
    let end = addr.checked_add(len.saturating_sub(1))?;
    (u64::from(len) <= MAX_MEMORY_ACCESS && end <= max_address).then_some((addr, len))
}

fn find_register(arch: &dyn GdbArch, number: usize) -> Option<GdbRegister> {
    arch.registers()
        .iter()
        .find(|register| register.number == number)
        .copied()
}

fn poke_register(
    session: &mut dyn GdbTarget,
    register: GdbRegister,
    value: u64,
) -> Result<(), DebugError> {
    let arch = session.arch();
    arch.validate_register_write(register, value)?;
    session.poke_register(RegisterPoke {
        master: arch.master(),
        name: register.name,
        value,
    })
}

fn write_memory(session: &mut dyn GdbTarget, addr: u32, bytes: &[u8]) -> String {
    let space = session.arch().memory_space();
    let cut = session.cut();
    mutation_reply(session.write_bytes(space, u64::from(addr), bytes, cut))
}

fn mutation_reply(result: Result<(), DebugError>) -> String {
    match result {
        Ok(()) => "OK".to_owned(),
        Err(error) => map_mutation_error(error),
    }
}
