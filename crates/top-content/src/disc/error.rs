// SPDX-License-Identifier: MPL-2.0
//! Stable import failures. Details name the cue, member, line and bound.
//! They never include sector payloads.

use std::fmt;

/// Category names match the disc-content error table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    CueSyntax,
    TextEncoding,
    BoundExceeded,
    UnsupportedFormat,
    UnsupportedLayout,
    DeclarationMismatch,
    MissingMember,
    AmbiguousMember,
    UnsafePath,
    Io,
    InvalidTimeline,
    ArithmeticOverflow,
    DecodeCorrupt,
    DecodeTruncated,
    InvalidTrim,
    InvalidSamples,
    ResidentLimit,
    AllocationFailed,
    Cancelled,
    SourceChanged,
    IdentityMismatch,
    FirmwareMissing,
    FirmwareMismatch,
}

impl ErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CueSyntax => "CueSyntax",
            Self::TextEncoding => "TextEncoding",
            Self::BoundExceeded => "BoundExceeded",
            Self::UnsupportedFormat => "UnsupportedFormat",
            Self::UnsupportedLayout => "UnsupportedLayout",
            Self::DeclarationMismatch => "DeclarationMismatch",
            Self::MissingMember => "MissingMember",
            Self::AmbiguousMember => "AmbiguousMember",
            Self::UnsafePath => "UnsafePath",
            Self::Io => "Io",
            Self::InvalidTimeline => "InvalidTimeline",
            Self::ArithmeticOverflow => "ArithmeticOverflow",
            Self::DecodeCorrupt => "DecodeCorrupt",
            Self::DecodeTruncated => "DecodeTruncated",
            Self::InvalidTrim => "InvalidTrim",
            Self::InvalidSamples => "InvalidSamples",
            Self::ResidentLimit => "ResidentLimit",
            Self::AllocationFailed => "AllocationFailed",
            Self::Cancelled => "Cancelled",
            Self::SourceChanged => "SourceChanged",
            Self::IdentityMismatch => "IdentityMismatch",
            Self::FirmwareMissing => "FirmwareMissing",
            Self::FirmwareMismatch => "FirmwareMismatch",
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One failed import. Dropping it leaves no staged disc.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscError {
    kind: ErrorKind,
    detail: Box<str>,
    missing_member: Option<Box<str>>,
}

impl DiscError {
    pub(crate) fn new(kind: ErrorKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            missing_member: None,
            detail: detail.into().into_boxed_str(),
        }
    }

    pub(crate) fn with_missing_member(mut self, member: &str) -> Self {
        self.missing_member = Some(member.into());
        self
    }

    /// The unresolved CUE member, without parsing technical error text.
    #[must_use]
    pub fn missing_member(&self) -> Option<&str> {
        self.missing_member.as_deref()
    }

    /// Stable category from the disc-content error table.
    #[must_use]
    pub const fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Line, path and bound context. No media bytes.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl fmt::Display for DiscError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for DiscError {}
