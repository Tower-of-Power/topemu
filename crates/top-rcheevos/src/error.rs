// SPDX-License-Identifier: MPL-2.0
//! Error codes returned by `rcheevos` APIs.

use core::fmt;

use crate::ffi;

/// Error returned by an `rcheevos` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RcError {
    /// Raw `RC_*` negative status code from `rc_error.h`.
    pub code: i32,
    /// Message supplied by `rcheevos` or `rc_error_str(code)`.
    pub message: String,
}

impl RcError {
    /// Constructs an [`RcError`] from an `rcheevos` return code and optional message.
    #[must_use]
    pub fn from_code(code: i32, message: Option<&str>) -> Self {
        let resolved = match message {
            Some(msg) if !msg.is_empty() => msg.to_owned(),
            _ => ffi::get_error_str(code).to_owned(),
        };
        Self {
            code,
            message: resolved,
        }
    }

    /// Returns the static description string from `rcheevos` for `code`.
    #[must_use]
    pub fn code_str(code: i32) -> &'static str {
        ffi::get_error_str(code)
    }
}

impl fmt::Display for RcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

impl std::error::Error for RcError {}

/// Known `RC_*` status code constants from `include/rc_error.h`.
pub mod codes {
    pub const RC_OK: i32 = 0;
    pub const RC_OUT_OF_MEMORY: i32 = -19;
    pub const RC_INVALID_STATE: i32 = -25;
    pub const RC_INVALID_JSON: i32 = -26;
    pub const RC_API_FAILURE: i32 = -27;
    pub const RC_LOGIN_REQUIRED: i32 = -28;
    pub const RC_NO_GAME_LOADED: i32 = -29;
    pub const RC_HARDCORE_DISABLED: i32 = -30;
    pub const RC_ABORTED: i32 = -31;
    pub const RC_NO_RESPONSE: i32 = -32;
    pub const RC_ACCESS_DENIED: i32 = -33;
    pub const RC_INVALID_CREDENTIALS: i32 = -34;
    pub const RC_EXPIRED_TOKEN: i32 = -35;
    pub const RC_INSUFFICIENT_BUFFER: i32 = -36;
    pub const RC_INVALID_VARIABLE_NAME: i32 = -37;
    pub const RC_UNKNOWN_VARIABLE_NAME: i32 = -38;
    pub const RC_NOT_FOUND: i32 = -39;
    pub const RC_INVALID_VALUE: i32 = -40;
}
