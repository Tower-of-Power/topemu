// SPDX-License-Identifier: MPL-2.0
//! Debugger console for the developer log ports (`top_core::gba`, #621).
//!
//! Lines of the running field wait in the capture and join the history when
//! the field is adopted, or, under netplay, when it is confirmed. A restore
//! drops the waiting lines, so a rolled back field never prints twice.

use alloc::{collections::VecDeque, format, string::String, vec::Vec};
use core::num::NonZeroU64;

use top_core::gba::{GbaConfigError, GbaCut, gba_log_ports_extensions};
use top_host_api::{ConsoleLine, ConsoleView};

use super::{GbaCartInputs, GbaConsole, GbaFirmware, GbaGamePak, GbaSession, launch_config};

const MAX_LINES: usize = 4096;
const LEVELS: [&str; 5] = ["FATAL", "ERROR", "WARN", "INFO", "DEBUG"];

#[derive(Clone, Default)]
pub(super) struct Log {
    lines: VecDeque<ConsoleLine>,
    dropped: u64,
}

impl Log {
    fn push(&mut self, line: ConsoleLine) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.lines.push_back(line);
    }

    /// Format one port message, one console line per guest line.
    pub(super) fn message(&mut self, edge: u64, level: Option<u8>, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let text = text.strip_suffix('\n').unwrap_or(&text);
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let text = match level.and_then(|level| LEVELS.get(usize::from(level))) {
                Some(level) => format!("[{level}] {line}").into(),
                None => line.into(),
            };
            self.push(ConsoleLine {
                at: GbaCut::new(edge).into(),
                text,
            });
        }
    }

    pub(super) fn append(&mut self, other: &mut Self) {
        self.dropped = self.dropped.saturating_add(other.dropped);
        for line in other.lines.drain(..) {
            self.push(line);
        }
        other.dropped = 0;
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

impl GbaSession {
    /// [`Self::launch`] with the developer log ports, which are part of the
    /// machine identity: states, movies and peers do not cross with a machine
    /// without them, and every integrity claim refuses it.
    ///
    /// # Errors
    /// Same as [`Self::launch`].
    pub fn launch_with_log_ports(
        console: GbaConsole,
        instance: NonZeroU64,
        firmware: GbaFirmware,
        pak: Option<GbaGamePak>,
        cold: GbaCartInputs,
    ) -> Result<Self, GbaConfigError> {
        let mut config = launch_config(console, instance, firmware, pak, cold);
        config.identity.extensions_sha256 = gba_log_ports_extensions();
        Self::from_config(config)
    }

    /// Whether the developer log ports are fitted.
    #[must_use]
    pub fn has_log_ports(&self) -> bool {
        self.identity().extensions_sha256 == gba_log_ports_extensions()
    }

    /// The history plus the accepted lines of an unfinished field.
    pub(super) fn console_view(&self) -> ConsoleView {
        let Some(history) = &self.console else {
            return ConsoleView::default();
        };
        let mut log = history.clone();
        log.append(&mut self.capture.log.clone());
        ConsoleView {
            enabled: true,
            lines: log.lines.into_iter().collect::<Vec<_>>().into(),
            dropped: log.dropped,
        }
    }

    pub(super) fn set_console(&mut self, enabled: bool) {
        if enabled {
            self.console.get_or_insert_with(Default::default);
        } else {
            self.console = None;
        }
    }

    /// Forget the history: cleared by the user, or replaced by a loaded state.
    pub(super) fn clear_console(&mut self) {
        if let Some(console) = &mut self.console {
            console.clear();
        }
        self.capture.log.clear();
    }

    /// Accept the lines of a completed field.
    pub(super) fn publish_console(&mut self, lines: &mut Log) {
        match &mut self.console {
            Some(console) => console.append(lines),
            None => lines.clear(),
        }
    }
}
