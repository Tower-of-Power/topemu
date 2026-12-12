// SPDX-License-Identifier: MPL-2.0
//! User-facing messages through `SET_MESSAGE_EXT` (frontend plan 3.1,
//! ADR-0006 §1.3 "Hack visibility"). Each one originates between runs from
//! a host action, a load or an option change, so it is never an edge
//! effect inside a prediction window (ADR-0006 §1.7).

use std::ffi::CString;

use top_core::Md;
use top_host_api::{CoreSession, OptionDef, OptionSet};
use top_libretro_abi as abi;
use top_session::NativeSession;

use super::Environment;

const DURATION_MS: u32 = 3000;

pub fn notify(environment: Environment, text: &str) {
    if let Ok(text) = CString::new(text) {
        extended(environment, &text, abi::LogLevel::Info);
    }
}

/// Content diagnostics must also reach frontends with the legacy interface.
pub fn diagnostic(environment: Environment, text: &std::ffi::CStr, level: abi::LogLevel) -> bool {
    extended(environment, text, level)
        || environment.call(
            abi::RETRO_ENVIRONMENT_SET_MESSAGE,
            &mut abi::LegacyMessage {
                msg: text.as_ptr(),
                frames: 180,
            },
        )
}

fn extended(environment: Environment, text: &std::ffi::CStr, level: abi::LogLevel) -> bool {
    let mut version = 0u32;
    // The header: a declined query means version 0, legacy messages only.
    if !environment.call(
        abi::RETRO_ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION,
        &mut version,
    ) || version < 1
    {
        return false;
    }
    let mut message = abi::MessageExt {
        msg: text.as_ptr(),
        duration: DURATION_MS,
        priority: 1,
        level: abi::LogLevelValue(level as i32),
        target: abi::MessageTarget(abi::RETRO_MESSAGE_TARGET_ALL),
        kind: abi::MessageType(abi::RETRO_MESSAGE_TYPE_NOTIFICATION),
        progress: -1,
    };
    environment.call(abi::RETRO_ENVIRONMENT_SET_MESSAGE_EXT, &mut message)
}

pub fn is_hack(option: &OptionDef) -> bool {
    option.category.as_deref() == Some("hacks")
}

pub fn name(option: &OptionDef) -> String {
    if option.key.starts_with("HACK-") {
        format!("{} ({})", option.key, option.label)
    } else {
        option.label.clone()
    }
}

/// The hacks the loaded content runs with, said once at load.
pub fn loaded(environment: Environment, session: &NativeSession<Md>) {
    let enabled = session.integrity().hacks;
    let names: Vec<_> = session
        .settings()
        .schema()
        .iter()
        .filter(|option| enabled.contains(&option.key))
        .map(name)
        .collect();
    let text = if names.is_empty() {
        "Tower of Power: running with no hacks.".to_owned()
    } else {
        format!("Tower of Power: running with {}.", names.join(", "))
    };
    notify(environment, &text);
}

/// A hack toggled in the host's options. Hacks are machine identity, so the
/// change applies at the next content load, and the message says so.
pub fn toggled(environment: Environment, option: &OptionDef, value: &str) {
    let label = option
        .values
        .iter()
        .find(|entry| entry.key == value)
        .map_or(value, |entry| entry.label.as_str());
    notify(
        environment,
        &format!(
            "Tower of Power: {} {label} at the next content load.",
            name(option)
        ),
    );
}
