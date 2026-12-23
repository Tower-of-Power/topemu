// SPDX-License-Identifier: MPL-2.0
//! Non-blocking live-attach GDB Remote Serial Protocol controller for the
//! [`crate::Runtime`] core driver.
//!
//! Shares 100% of the RSP packet semantics, breakpoints, watchpoints,
//! admitted writes, stop-reply formatting, and `clear_all` cleanup with
//! [`super::GdbServer`] via [`super::server::Handler`], while keeping TCP
//! accept, reads, and writes completely non-blocking so the emulation
//! driver never stalls. The runtime supplies a [`GdbTarget`] and the shared
//! handler uses its architecture descriptor for every packet.

use std::{
    io,
    net::{SocketAddr, TcpListener},
};

use top_host_api::StopReason;

use super::{
    GdbConfig,
    protocol::{NonBlockingConnection, PacketEvent, PollInterrupt, PollPacket},
    server::{Handler, PacketAction, bind_loopback},
    target::GdbTarget,
};

/// Upper bound on RSP packets processed per driver poll so runtime commands
/// are never starved by a bursty client.
const MAX_PACKETS_PER_POLL: usize = 64;

/// Playback transition requested by [`LiveGdb::poll`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LiveEvent {
    /// No playback state change needed.
    None,
    /// A client attached to a running session or sent Ctrl-C: pause now.
    Pause,
    /// The client issued `c`/`s`/`vCont`: resume execution.
    Resume { step: bool },
    /// The client detached (`D`) or disconnected: clear rules done; resume if
    /// GDB owned the pause.
    Detached,
    /// The client sent `k` (kill): rules cleared, reply sent, client dropped;
    /// leave the live session paused without quitting the host application.
    Killed,
}

/// Result of one non-blocking [`LiveGdb::poll`] pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LivePoll {
    pub(crate) event: LiveEvent,
    /// True when session state or debug rules may have changed.
    pub(crate) dirty: bool,
}

impl LivePoll {
    const fn idle() -> Self {
        Self {
            event: LiveEvent::None,
            dirty: false,
        }
    }
}

/// Outcome of delivering a [`StopReason`] to an attached live GDB client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StopOutcome {
    /// No client was awaiting a stop reply.
    Ignored,
    /// The stop reply was queued; GDB now holds the paused prompt.
    Delivered,
    /// Sending the stop reply failed; rules were cleared and the client dropped.
    Disconnected,
}

#[derive(Clone, Copy)]
enum CloseKind {
    Detach,
    Kill,
}

impl CloseKind {
    const fn into_event(self) -> LiveEvent {
        match self {
            Self::Detach => LiveEvent::Detached,
            Self::Kill => LiveEvent::Killed,
        }
    }
}

struct LiveClient {
    conn: NonBlockingConnection,
    handler: Handler,
    awaiting_stop: bool,
    closing: Option<CloseKind>,
}

/// Non-blocking loopback GDB stub controller owned by the runtime core driver.
///
/// Accepts one client at a time and keeps the listener open for subsequent
/// reconnects until [`LiveGdb::shutdown`] / drop.
pub struct LiveGdb {
    listener: TcpListener,
    config: GdbConfig,
    client: Option<LiveClient>,
}

impl LiveGdb {
    /// Bind a non-blocking loopback listener. Non-loopback addresses are
    /// refused with [`io::ErrorKind::PermissionDenied`].
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::PermissionDenied`] for a non-loopback address,
    /// or the underlying socket bind / non-blocking error.
    pub fn bind(addr: SocketAddr, config: GdbConfig) -> io::Result<Self> {
        let listener = bind_loopback(addr)?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            config,
            client: None,
        })
    }

    /// The bound address, with the real port when port 0 was requested.
    ///
    /// # Errors
    /// Propagates the listener's local-address error.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    pub(crate) fn is_stepping(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|client| client.handler.is_stepping())
    }

    /// Poll the listener and active client without blocking.
    pub(crate) fn poll(&mut self, session: &mut dyn GdbTarget, running: bool) -> LivePoll {
        if !session.permits_gdb() {
            self.shutdown(session);
            return LivePoll::idle();
        }
        if self.client.is_none() {
            let Ok((stream, _)) = self.listener.accept() else {
                return LivePoll::idle();
            };
            let Ok(conn) = NonBlockingConnection::new(stream) else {
                return LivePoll::idle();
            };
            self.client = Some(LiveClient {
                conn,
                handler: Handler::new(self.config),
                awaiting_stop: false,
                closing: None,
            });
            if running {
                return LivePoll {
                    event: LiveEvent::Pause,
                    dirty: false,
                };
            }
        }

        let Some(client) = &mut self.client else {
            return LivePoll::idle();
        };

        if let Some(kind) = client.closing {
            return if let Ok(false) = client.conn.poll_close() {
                LivePoll::idle()
            } else {
                self.client = None;
                LivePoll {
                    event: kind.into_event(),
                    dirty: true,
                }
            };
        }

        if client.awaiting_stop {
            self.poll_running(session)
        } else {
            self.poll_prompt(session, running)
        }
    }

    fn poll_running(&mut self, session: &mut dyn GdbTarget) -> LivePoll {
        let Some(client) = &mut self.client else {
            return LivePoll::idle();
        };
        match client.conn.poll_interrupt() {
            Ok(PollInterrupt::None) => LivePoll::idle(),
            Ok(PollInterrupt::Interrupt) => {
                let reply = client.handler.finish_interrupt(session);
                client.awaiting_stop = false;
                if client.conn.queue_packet(reply.as_bytes(), false).is_err() {
                    client.handler.clear_all(session);
                    self.client = None;
                    return LivePoll {
                        event: LiveEvent::Detached,
                        dirty: true,
                    };
                }
                LivePoll {
                    event: LiveEvent::Pause,
                    dirty: true,
                }
            }
            Ok(PollInterrupt::Eof) | Err(_) => {
                client.handler.clear_all(session);
                self.client = None;
                LivePoll {
                    event: LiveEvent::Detached,
                    dirty: true,
                }
            }
        }
    }

    fn poll_prompt(&mut self, session: &mut dyn GdbTarget, running: bool) -> LivePoll {
        let mut dirty = false;
        for _ in 0..MAX_PACKETS_PER_POLL {
            let Some(client) = &mut self.client else {
                break;
            };
            match client.conn.poll_packet() {
                Ok(PollPacket::None) => break,
                Ok(PollPacket::Eof) | Err(_) => {
                    client.handler.clear_all(session);
                    self.client = None;
                    return LivePoll {
                        event: LiveEvent::Detached,
                        dirty: true,
                    };
                }
                Ok(PollPacket::Event(PacketEvent::Interrupt)) => {
                    if running {
                        return LivePoll {
                            event: LiveEvent::Pause,
                            dirty,
                        };
                    }
                }
                Ok(PollPacket::Event(PacketEvent::Packet(payload))) => {
                    dirty = true;
                    match client
                        .handler
                        .dispatch_at_prompt(session, &payload, running)
                    {
                        PacketAction::Reply(reply) => {
                            if client.conn.queue_packet(reply.as_bytes(), false).is_err() {
                                client.handler.clear_all(session);
                                self.client = None;
                                return LivePoll {
                                    event: LiveEvent::Detached,
                                    dirty: true,
                                };
                            }
                        }
                        PacketAction::StartNoAckMode => {
                            if client.conn.queue_packet(b"OK", true).is_err() {
                                client.handler.clear_all(session);
                                self.client = None;
                                return LivePoll {
                                    event: LiveEvent::Detached,
                                    dirty: true,
                                };
                            }
                        }
                        PacketAction::Resume { step } => {
                            if let Some(note) = client.handler.take_note()
                                && client.conn.queue_packet(note.as_bytes(), false).is_err()
                            {
                                client.handler.clear_all(session);
                                self.client = None;
                                return LivePoll {
                                    event: LiveEvent::Detached,
                                    dirty: true,
                                };
                            }
                            client.awaiting_stop = true;
                            return LivePoll {
                                event: LiveEvent::Resume { step },
                                dirty: true,
                            };
                        }
                        PacketAction::Detach => {
                            return self.finish_close(CloseKind::Detach);
                        }
                        PacketAction::Kill => {
                            return self.finish_close(CloseKind::Kill);
                        }
                    }
                }
            }
        }
        LivePoll {
            event: LiveEvent::None,
            dirty,
        }
    }

    fn finish_close(&mut self, kind: CloseKind) -> LivePoll {
        let Some(client) = &mut self.client else {
            return LivePoll {
                event: kind.into_event(),
                dirty: true,
            };
        };
        let done = client.conn.queue_packet(b"OK", false).is_err()
            || matches!(client.conn.poll_close(), Ok(true) | Err(_));
        if done {
            self.client = None;
            LivePoll {
                event: kind.into_event(),
                dirty: true,
            }
        } else {
            client.closing = Some(kind);
            LivePoll {
                event: LiveEvent::None,
                dirty: true,
            }
        }
    }

    /// Deliver a runtime [`StopReason`] when the attached client is awaiting a
    /// stop reply after `c` / `s` / `vCont`.
    pub(crate) fn on_stop(
        &mut self,
        session: &mut dyn GdbTarget,
        reason: &StopReason,
    ) -> StopOutcome {
        let Some(client) = &mut self.client else {
            return StopOutcome::Ignored;
        };
        if !client.awaiting_stop {
            return StopOutcome::Ignored;
        }
        let reply = client.handler.finish_stop(session, reason);
        client.awaiting_stop = false;
        if client.conn.queue_packet(reply.as_bytes(), false).is_err() {
            client.handler.clear_all(session);
            self.client = None;
            StopOutcome::Disconnected
        } else {
            StopOutcome::Delivered
        }
    }

    /// Notify an attached running client that the host paused the session.
    pub(crate) fn on_external_pause(&mut self, session: &mut dyn GdbTarget) {
        let Some(client) = &mut self.client else {
            return;
        };
        if !client.awaiting_stop {
            return;
        }
        let reply = client.handler.finish_interrupt(session);
        client.awaiting_stop = false;
        if client.conn.queue_packet(reply.as_bytes(), false).is_err() {
            client.handler.clear_all(session);
            self.client = None;
        }
    }

    /// Drop every GDB-owned rule record after the session detached all rules.
    pub(crate) fn on_rules_detached(&mut self) {
        if let Some(client) = &mut self.client {
            client.handler.forget_all_rules();
        }
    }

    /// Drop any armed step record after a timeline restore cancelled stepping.
    pub(crate) fn on_step_cancelled(&mut self) {
        if let Some(client) = &mut self.client {
            client.handler.forget_step();
        }
    }

    /// Clear every GDB-owned rule and drop any attached client.
    pub(crate) fn shutdown(&mut self, session: &mut dyn GdbTarget) {
        if let Some(mut client) = self.client.take() {
            client.handler.clear_all(session);
        }
    }
}
