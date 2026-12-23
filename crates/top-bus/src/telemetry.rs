// SPDX-License-Identifier: MPL-2.0
//! Bounded, opt-in observations of committed device work, shared by the devices
//! that report them and the machines that drain them. These buffers are outside
//! the machine state and independent of the execution/trace policy.
use alloc::{boxed::Box, collections::VecDeque};

const CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Drive {
    Cdd,
    NeoGeoCd,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DriveState {
    Stopped,
    Playing,
    Seeking,
    Scanning,
    Paused,
    TrayOpen,
    ChecksumError,
    CommandError,
    Toc,
    NoDisc,
    End,
    Other(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriveStatus {
    pub drive: Drive,
    pub state: DriveState,
    pub track: Option<u8>,
    pub lba: i32,
    pub audio: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiagnosticEvent {
    DriveCommand {
        drive: Drive,
        op: u8,
        query: Option<u8>,
        track: Option<u8>,
        lba: Option<i32>,
        valid_packet: bool,
        invalid_target: bool,
        reply_status: Option<[u8; 2]>,
    },
    DrivePolls {
        drive: Drive,
        status: u32,
        query: u32,
    },
    DriveStatus(DriveStatus),
    SectorRead {
        drive: Drive,
        lba: i32,
    },
    DecoderError {
        drive: Drive,
        lba: i32,
        no_sync: bool,
    },
    Fader {
        gain: u16,
        deemphasis: u8,
        soft: bool,
    },
    CddaMute {
        drive: Drive,
        muted: bool,
    },
    WordRam {
        mode: u8,
    },
    Stamp {
        active: bool,
    },
    SubCpu {
        reset: bool,
        busreq: bool,
        granted: bool,
    },
    SubIrqs {
        irq1: u32,
        irq2: u32,
    },
    VdpMode {
        h40: bool,
        interlace: u8,
        display: bool,
    },
    Tmss {
        boot_rom: bool,
        unlocked: bool,
    },
    Adapter {
        aden: bool,
        rv: bool,
        bank: u8,
    },
    MapperBank {
        register: u8,
        data: u8,
    },
    Pwm {
        running: bool,
    },
    FramebufferSwaps(u32),
    RvToggles(u32),
    /// The board has a place for this ROM chip and the media leave it out.
    MissingRom {
        sha1: [u8; 20],
    },
}

/// Opt-in event queue. Disabled by default, when every call is a no-op.
#[derive(Default)]
pub struct Ring(Option<Box<Buffer>>);

/// Level reported only when it changes.
#[derive(Clone, Copy)]
pub enum Signal {
    Vdp,
    Tmss,
    SubCpu,
    Fader,
    WordRam,
    Media,
    Mute,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Exchange {
    command: [u8; 10],
    reply: [u8; 10],
}

#[derive(Clone, Copy, Default)]
struct Signals {
    values: [Option<DiagnosticEvent>; Signal::Mute as usize + 1],
    drive: Option<DriveStatus>,
    poll: [Option<Exchange>; 2],
}

struct Buffer {
    events: VecDeque<DiagnosticEvent>,
    suspended: bool,
    dropped: u64,
    irq: [u32; 2],
    polls: [u32; 2],
    poll_drive: Option<Drive>,
    swaps: u32,
    rv_toggles: u32,
    signals: Signals,
    published: Signals,
}

impl Ring {
    pub fn enable(&mut self, enabled: bool) {
        if enabled && self.0.is_none() {
            self.0 = Some(Box::new(Buffer {
                events: VecDeque::with_capacity(CAPACITY),
                suspended: false,
                dropped: 0,
                irq: [0; 2],
                polls: [0; 2],
                poll_drive: None,
                swaps: 0,
                rv_toggles: 0,
                signals: Signals::default(),
                published: Signals::default(),
            }));
        } else if !enabled {
            self.0 = None;
        }
    }

    pub fn suspend(&mut self, suspended: bool) {
        if let Some(buffer) = &mut self.0 {
            buffer.suspended = suspended;
        }
    }

    fn active(&mut self) -> Option<&mut Buffer> {
        self.0.as_deref_mut().filter(|buffer| !buffer.suspended)
    }

    pub fn restored(&mut self) {
        if let Some(buffer) = self.active() {
            buffer.events.clear();
            buffer.irq = [0; 2];
            buffer.polls = [0; 2];
            buffer.swaps = 0;
            buffer.rv_toggles = 0;
            // Keep the last published values across rewinds. Discard values
            // seen on a provisional prefix that the scheduler rolled back.
            buffer.signals = buffer.published;
        }
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.0.as_deref().is_some_and(|buffer| !buffer.suspended)
    }

    pub fn push(&mut self, event: DiagnosticEvent) {
        if let Some(buffer) = self.active() {
            if buffer.events.len() == CAPACITY {
                buffer.events.pop_front();
                buffer.dropped = buffer.dropped.saturating_add(1);
            }
            buffer.events.push_back(event);
        }
    }

    pub fn changed(&mut self, signal: Signal, event: DiagnosticEvent) {
        if let Some(buffer) = self.active() {
            let previous = buffer.signals.values[signal as usize].replace(event);
            if previous != Some(event) {
                self.push(event);
            }
        }
    }

    pub fn drive_changed(&mut self, status: DriveStatus) {
        if let Some(buffer) = self.active() {
            let previous = buffer.signals.drive.replace(status);
            if previous.is_none_or(|old| {
                old.state != status.state
                    || old.audio != status.audio
                    || (status.audio && old.track != status.track)
            }) {
                self.push(DiagnosticEvent::DriveStatus(status));
            }
        }
    }

    pub fn drive_command(
        &mut self,
        event: DiagnosticEvent,
        command: [u8; 10],
        reply: Option<[u8; 10]>,
    ) {
        if let DiagnosticEvent::DriveCommand {
            drive,
            op: op @ (0 | 2),
            ..
        } = event
            && let (Some(buffer), Some(reply)) = (self.active(), reply)
        {
            let slot = usize::from(op / 2);
            let exchange = Exchange { command, reply };
            if buffer.signals.poll[slot].replace(exchange) == Some(exchange) {
                buffer.polls[slot] = buffer.polls[slot].saturating_add(1);
                buffer.poll_drive = Some(drive);
                return;
            }
        }
        self.push(event);
    }

    pub fn sub_iack(&mut self, level: u8) {
        if let Some(buffer) = self.active()
            && let Some(n) = buffer.irq.get_mut(usize::from(level.wrapping_sub(1)))
        {
            *n = n.saturating_add(1);
        }
    }

    pub fn framebuffer_swap(&mut self) {
        if let Some(buffer) = self.active() {
            buffer.swaps = buffer.swaps.saturating_add(1);
        }
    }

    pub fn rv_toggle(&mut self) {
        if let Some(buffer) = self.active() {
            buffer.rv_toggles = buffer.rv_toggles.saturating_add(1);
        }
    }

    /// Hand over the queued events and return how many were dropped since the
    /// last call.
    pub fn drain(&mut self, sink: &mut dyn FnMut(DiagnosticEvent)) -> u64 {
        let Some(buffer) = self.active() else {
            return 0;
        };
        buffer.events.drain(..).for_each(&mut *sink);
        buffer.published = buffer.signals;
        let [irq1, irq2] = core::mem::take(&mut buffer.irq);
        if irq1 != 0 || irq2 != 0 {
            sink(DiagnosticEvent::SubIrqs { irq1, irq2 });
        }
        let [status, query] = core::mem::take(&mut buffer.polls);
        if let Some(drive) = buffer.poll_drive.take()
            && (status != 0 || query != 0)
        {
            sink(DiagnosticEvent::DrivePolls {
                drive,
                status,
                query,
            });
        }
        let swaps = core::mem::take(&mut buffer.swaps);
        if swaps != 0 {
            sink(DiagnosticEvent::FramebufferSwaps(swaps));
        }
        let toggles = core::mem::take(&mut buffer.rv_toggles);
        if toggles != 0 {
            sink(DiagnosticEvent::RvToggles(toggles));
        }
        core::mem::take(&mut buffer.dropped)
    }
}

/// Session diagnostic channel. Drain it on retained field boundaries and
/// on stops. Events describe emulated devices and carry no media payloads.
pub trait DiagnosticMachine {
    fn set_diagnostics(&mut self, enabled: bool);
    /// Temporarily suppress capture during prediction, including its private
    /// restore. Any observations queued by the retained field stay pending.
    fn suspend_diagnostics(&mut self, suspended: bool);
    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(DiagnosticEvent)) -> u64;
    fn diagnostic_drive(&self) -> Option<DriveStatus> {
        None
    }
}

/// Logical block address of an absolute disc frame.
#[must_use]
pub fn lba(frame: u32) -> i32 {
    i32::try_from(frame).unwrap_or(i32::MAX) - 150
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_restore_keeps_pending_work_and_rewinds_keep_published_signals() {
        let signal = DiagnosticEvent::Tmss {
            boot_rom: false,
            unlocked: true,
        };
        let mut ring = Ring::default();
        ring.enable(true);
        for _ in 0..=CAPACITY {
            ring.push(signal);
        }
        ring.changed(Signal::Tmss, signal);
        ring.suspend(true);
        ring.changed(
            Signal::Tmss,
            DiagnosticEvent::Tmss {
                boot_rom: true,
                unlocked: false,
            },
        );
        ring.restored();
        assert_eq!(ring.drain(&mut |_| panic!("capture suspended")), 0);
        ring.suspend(false);
        let mut events = alloc::vec::Vec::new();
        assert_eq!(ring.drain(&mut |event| events.push(event)), 2);
        assert_eq!(events.as_slice(), [signal; CAPACITY]);

        for _ in 0..=CAPACITY {
            ring.push(signal);
        }
        ring.restored();
        ring.changed(Signal::Tmss, signal);
        assert_eq!(
            ring.drain(&mut |_| panic!("unchanged signal after rewind")),
            1
        );
    }
}
