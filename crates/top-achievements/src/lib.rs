// SPDX-License-Identifier: MPL-2.0
//! Safe-Rust `RetroAchievements` host service wrapping `top-rcheevos`.
//!
//! # Overview
//!
//! `top-achievements` sits between `top-app` and `top-rcheevos` (ADR-0022 §2).
//! It declares `#![forbid(unsafe_code)]`, keeps all pure-Rust and `#![no_std]`
//! crates free of any `rcheevos` dependency, and provides:
//!
//! - [`service::AchievementsService`]: thread-affine `RcClient` owner with a
//!   dedicated blocking `ureq 3.x` HTTPS worker thread and injectable
//!   [`transport::HttpTransport`] for offline tests.
//! - [`media`]: cartridge buffer hashing (resolved bytes only per ADR-0005
//!   §10.5) and a [`media::DiscCdReader`] adapter over `top-content`'s unified
//!   CUE/BIN, ISO, and CHD [`top_content::ResidentDisc`].
//! - [`policy::EligibilityPolicy`]: allowlist over `(build_id, console,
//!   content, IntegrityReport, hosted_core)` with an empty ADR-0006 Q19
//!   hosted-core allowlist layered ahead of `rc_libretro` denylist checks.
//! - [`badge::BadgeCache`]: bounded disk cache with safe filename validation
//!   and in-flight deduplication.
//! - [`events`]: structured [`events::AchievementEvent`] queue (tokens
//!   redacted in `Debug`) and thread-safe [`events::SnapshotHandle`].
//!
//! # Behaviour and quirks
//!
//! 1. **Canonical `User-Agent`.** [`format_user_agent`] always produces
//!    `TopEmu/<version> (<os>) <rc_client_clause>` with no spoofing (ADR-0022
//!    §3.1) \[1]\[2].
//! 2. **Non-blocking frame evaluation.** `do_frame` never acquires an HTTP
//!    lock and never waits on the worker thread; it reads from a reusable
//!    per-console memory snapshot populated via
//!    `top_host_api::achievements::AchievementMemory` \[1].
//! 3. **Password and token hygiene.** Passwords are wiped via
//!    `secret::ZeroizingString` immediately after request construction and
//!    inside `HttpRequest::drop`; tokens are never stored in
//!    [`events::AchievementsSnapshot`] and are redacted from all `Debug`
//!    formatters \[1].
//! 4. **Softcore-only progress serialization.** `serialize_progress` and
//!    `deserialize_progress` refuse Hardcore mode (ADR-0022 §5) \[1].
//! 5. **Sega CD and 32X CD share console ID 9.** Both hash the first 512
//!    bytes of track 1 sector 0 relative to `INDEX 01` (`U-0084`) \[1]\[2].
//! 6. **No `top-core` dependency.** `DiscCdReader` operates purely on
//!    `top_content::ResidentDisc` and type-inferred normalized frame reads
//!    (`Default::default()`), obeying `tools/arch_lint.py`.
//!
//! # Known unknowns
//!
//! - `U-3200`: `RetroAchievements` Hardcore turbo/remap policy.
//! - `U-3201`: `RetroAchievements` Hardcore run-ahead / preemptive-frames policy.
//!
//! # References
//!
//! 1. `docs/adr/0022-retroachievements.md:1-222` (ADR-0022 binding record).
//! 2. `RetroAchievements/docs` (`378013658b66fa80239776edee0b09e72f7e2f2d`),
//!    `docs/general/hardcore-compliance-requirements.md` §§A–H.
//! 3. `docs/adr/0005-presentation-enhancement-integrity.md` §§9–10.
//! 4. `docs/adr/0006-frontend-core-contract-and-video-backends.md` §§1.5–1.7,
//!    Q19.
//! 5. `crates/top-rcheevos/src/lib.rs:1-119`, `client.rs:1-959`,
//!    `hash.rs:1-137`, `libretro.rs:1-173`.
//! 6. `crates/top-host-api/src/achievements.rs:1-115`.

#![forbid(unsafe_code)]

pub mod badge;
pub mod error;
pub mod events;
pub mod hosted;
pub mod media;
pub mod policy;
mod secret;
pub mod service;
pub mod transport;

pub use badge::{
    BadgeCache, BadgeCacheConfig, BadgeFetchAction, BadgeFetchStatus, DEFAULT_MAX_BYTES_PER_BADGE,
    DEFAULT_MAX_TOTAL_BYTES, MAX_BADGE_KEY_LEN, validate_badge_key, validate_badge_url,
};
pub use error::AchievementsError;
pub use events::{
    AccountSnapshot, AchievementEvent, AchievementsSnapshot, ConnectionState, SnapshotHandle,
};
pub use hosted::{
    HostedAchievementMemory, HostedMemoryRegion, HostedMemoryRegionSlice,
    evaluate_hosted_eligibility, hosted_console_for_core,
};
pub use media::{
    CartridgeMedia, ContentIdentity, DiscCdReader, hash_cartridge, hash_disc_path,
    hash_resident_disc, validate_content_for_achievements,
};
pub use policy::{
    EligibilityDecision, EligibilityPolicy, EligibilityRequest, HostedCoreAllowlistEntry,
    HostedCoreInfo,
};
pub use service::{
    AchievementsService, DEFAULT_MAX_API_RESPONSE_BYTES, DEFAULT_MAX_EVENT_QUEUE,
    DEFAULT_REQUEST_TIMEOUT, ServiceConfig,
};
pub use transport::{HttpMethod, HttpRequest, HttpResponse, HttpTransport, UreqTransport};

/// Canonical product identifier sent in every `User-Agent` header.
pub const USER_AGENT_PRODUCT: &str = "TopEmu";

/// Formats the canonical non-spoofed `RetroAchievements` `User-Agent`:
/// `TopEmu/<version> (<os>) <rc_client_clause>` (ADR-0022 §3.1).
#[must_use]
pub fn format_user_agent(app_version: &str, os_label: &str, rc_client_clause: &str) -> String {
    let version = if app_version.is_empty() {
        "0.0.0"
    } else {
        app_version
    };
    let os = if os_label.is_empty() {
        default_os_label()
    } else {
        os_label
    };
    if rc_client_clause.is_empty() {
        format!("{USER_AGENT_PRODUCT}/{version} ({os})")
    } else {
        format!("{USER_AGENT_PRODUCT}/{version} ({os}) {rc_client_clause}")
    }
}

/// Returns a clean operating-system label for the `User-Agent` header.
#[must_use]
pub fn default_os_label() -> &'static str {
    match std::env::consts::OS {
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" => "macOS",
        "android" => "Android",
        "ios" => "iOS",
        "freebsd" => "FreeBSD",
        other => other,
    }
}
