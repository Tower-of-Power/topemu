// SPDX-License-Identifier: MPL-2.0
//! What a host does to a console, as the session takes it.
use top_core::snes::{SnesGunInput, SnesMouseInput, SnesPeripheral};
use top_host_api::clock::ClockAct;

/// One guest-visible input of a console.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnesInputEvent {
    /// Standard pad on port `0` or `1` (`None` = disconnected).
    Pad { port: u8, buttons: Option<u16> },
    /// Attach or detach the Port-2 Super Multitap.
    Port2Multitap { enabled: bool },
    /// Pad plugged into Port-2 Super Multitap sub-port `0..4` (`None` = disconnected).
    MultitapPad { subport: u8, buttons: Option<u16> },
    /// Select a physical device on port 0 or 1.
    Peripheral { port: u8, kind: SnesPeripheral },
    /// Add raw mouse motion and update its button levels.
    Mouse { port: u8, input: SnesMouseInput },
    /// Set aim and buttons for a Port-2 gun.
    Gun {
        secondary: bool,
        input: SnesGunInput,
    },
    /// Console warm reset button.
    Reset,
    /// The player changed the clocks (ADR-0069 A5).
    Clock(ClockAct),
}
