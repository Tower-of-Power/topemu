// SPDX-License-Identifier: MPL-2.0
//! Desktop integration bridge connecting `top-achievements`, `top-runtime`'s
//! [`top_runtime::AchievementHook`], and `top-ui`'s `RetroAchievements` views.
//!
//! # Threading model
//!
//! `top_achievements::AchievementsService` owns `!Send` `RcClient`, while
//! `top_runtime::AchievementHook` must be `Send` to move onto the emulation
//! core thread. This module hosts `AchievementsService` on a single dedicated
//! owner thread (`"top-achievements-owner"`) that:
//!
//! - serves login/logout/toggles/badge requests even when no game is running;
//! - receives pooled confirmed-frame memory snapshots from the core thread
//!   without ever blocking it;
//! - answers `can_pause` and Softcore `serialize_progress` queries in FIFO
//!   order after preceding frame snapshots;
//! - forwards drained [`AchievementEvent`] items to the desktop UI loop.
//!
//! # Credential hygiene
//!
//! Plaintext passwords are wiped immediately after dispatch and are never
//! persisted to `config.toml` or written to logs. Tokens are persisted only
//! under `[retroachievements]` in `config.toml` and are explicitly redacted
//! from every diagnostic line (ADR-0022 §3.2).

mod requests;

use std::{
    any::Any,
    collections::{BTreeMap, HashSet, VecDeque},
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use top_achievements::{
    AchievementEvent, AchievementsService, AchievementsSnapshot, BadgeCacheConfig,
    BadgeFetchStatus, CartridgeMedia, ConnectionState, ContentIdentity, EligibilityDecision,
    EligibilityPolicy, EligibilityRequest, HostedAchievementMemory, HostedCoreInfo,
    HostedMemoryRegionSlice, ServiceConfig, SnapshotHandle, UreqTransport,
    evaluate_hosted_eligibility, hosted_console_for_core, validate_badge_key,
};
use top_host_api::{
    achievements::{AchievementConsole, AchievementMemory},
    wire::Entry,
};
use top_runtime::{
    AchievementHook,
    config::{Config, ConfigFile, RetroAchievementsConfig},
};
use top_ui::{
    Color32, ColorImage, Ui,
    achievements::{
        AchievementEntry, AchievementGroup, AchievementsDrawer, AchievementsState,
        ChallengeIndicator, DrawerEmptyState, DrawerModel, GameHeader, HudModel, LeaderboardEntry,
        LeaderboardTracker, ProgressIndicator, StatusPill, Toast, ToastKind, pause_lock_message,
        show_hud,
    },
    settings::{AchievementsAuthStatus, AchievementsSettingsEdit, AchievementsSettingsPage},
};

use crate::diagnostic_log::redact_ra_credentials;
use crate::launch::AchievementMedia;

/// Maximum number of PNG badges kept decoded in RAM at once.
const MAX_DECODED_BADGES: usize = 256;
/// Maximum width or height accepted when decoding a badge PNG.
const MAX_BADGE_DIMENSION: u32 = 512;
/// Maximum simultaneous HUD toast popups.
const MAX_VISIBLE_TOASTS: usize = 4;
/// Default display duration for achievement toasts (seconds).
const TOAST_SECONDS: f64 = 5.0;
/// Maximum in-flight confirmed-frame memory snapshots before dropping extras.
const MAX_FRAMES_IN_FLIGHT: usize = 4;
/// Bounded wait for synchronous owner-thread queries (`can_pause`, `serialize_progress`).
const QUERY_TIMEOUT: Duration = Duration::from_millis(200);
/// Idle poll period for the owner thread to drain HTTP worker replies.
const OWNER_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Achievement unlock bit flags matching `top_rcheevos::client::achievement_unlocked`.
const ACH_UNLOCKED_SOFTCORE: u8 = 1 << 0;
const ACH_UNLOCKED_HARDCORE: u8 = 1 << 1;
/// Achievement category flag matching `top_rcheevos::client::achievement_category::UNOFFICIAL`.
const ACH_CATEGORY_UNOFFICIAL: u8 = 1 << 1;

/// Returns the flattened memory-map byte length for each supported RA console
/// (ADR-0022 §4, verified against `crates/top-session/src/achievements.rs`).
#[must_use]
const fn console_memory_len(console: AchievementConsole) -> usize {
    match console {
        AchievementConsole::MegaDrive | AchievementConsole::VirtualBoy => 0x02_0000,
        AchievementConsole::GameBoyAdvance => 0x05_8000,
        AchievementConsole::Snes => 0x0A_0800,
        AchievementConsole::SegaCd => 0x0B_0000,
        AchievementConsole::Sega32x => 0x06_0000,
        AchievementConsole::MasterSystem | AchievementConsole::GameGear => 0x00_A000,
        AchievementConsole::NeoGeoPocket => 0x00_4000,
        AchievementConsole::Atari2600 => 0x00_0080,
        AchievementConsole::Odyssey2 => 0x00_0140,
        AchievementConsole::ChannelF => 0x01_0c40,
        AchievementConsole::Sg1000 => 0x00_6000,
        AchievementConsole::AtariLynx | AchievementConsole::NeoGeoCd => 0x01_0000,
    }
}

/// Owned snapshot of a confirmed frame's flattened RA memory view.
struct CapturedMemory {
    console: AchievementConsole,
    bytes: Vec<u8>,
}

impl CapturedMemory {
    fn capture(memory: &dyn AchievementMemory, mut bytes: Vec<u8>) -> Option<Self> {
        let console = memory.achievement_console()?;
        let len = console_memory_len(console);
        if bytes.len() == len {
            bytes.fill(0);
        } else {
            bytes.resize(len, 0);
        }
        let mut offset = 0usize;
        while offset < len {
            let Ok(addr) = u32::try_from(offset) else {
                break;
            };
            let read = memory.read_achievement_memory(addr, &mut bytes[offset..]);
            if read == 0 {
                break;
            }
            offset = offset.saturating_add(read).min(len);
        }
        Some(Self { console, bytes })
    }
}

impl AchievementMemory for CapturedMemory {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        Some(self.console)
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let Ok(start) = usize::try_from(address) else {
            return 0;
        };
        if start >= self.bytes.len() || out.is_empty() {
            return 0;
        }
        let count = out.len().min(self.bytes.len() - start);
        out[..count].copy_from_slice(&self.bytes[start..start + count]);
        count
    }
}

enum ServiceCommand {
    LoginWithPassword {
        username: String,
        password: String,
    },
    LoginWithToken {
        username: String,
        token: String,
    },
    Logout,
    SetHardcore {
        enabled: bool,
        allow_pre_game: bool,
    },
    SetUnofficial(bool),
    SetEncore(bool),
    SetSpectator(bool),
    LoadCartridge {
        build_id: String,
        console: AchievementConsole,
        bytes: Vec<u8>,
        path_hint: Option<String>,
        is_patched: bool,
        entries: Vec<Entry>,
        hardcore_blocker: Option<String>,
    },
    LoadDiscPath {
        build_id: String,
        console: AchievementConsole,
        disc_paths: Vec<PathBuf>,
        initial: usize,
        entries: Vec<Entry>,
        hardcore_blocker: Option<String>,
    },
    LoadHostedCartridge {
        build_id: String,
        console: AchievementConsole,
        bytes: Vec<u8>,
        path_hint: Option<String>,
        entries: Vec<Entry>,
        hardcore_blocker: Option<String>,
        hosted_core: HostedCoreInfo,
    },
    LoadHostedDiscPath {
        build_id: String,
        console: AchievementConsole,
        disc_paths: Vec<PathBuf>,
        initial: usize,
        entries: Vec<Entry>,
        hardcore_blocker: Option<String>,
        hosted_core: HostedCoreInfo,
    },
    UnloadGame,
    Frame(CapturedMemory),
    HostedFrame(HostedAchievementMemory),
    Idle,
    Reset,
    MediaChanged(u32),
    CanPause {
        reply: Sender<Result<(), u32>>,
    },
    SerializeProgress {
        reply: Sender<Option<Vec<u8>>>,
    },
    DeserializeProgress(Vec<u8>),
    RequestBadge {
        key: String,
        url: String,
    },
    Shutdown,
}

/// Wipes a `String`'s UTF-8 buffer in place before clearing its length.
fn wipe_string(secret: &mut String) {
    let mut bytes = std::mem::take(secret).into_bytes();
    bytes.fill(0);
    bytes.clear();
}

struct OwnerState {
    service: AchievementsService,
    event_tx: Sender<AchievementEvent>,
    buf_pool: Arc<Mutex<Vec<Vec<u8>>>>,
    frames_in_flight: Arc<AtomicUsize>,
    hardcore_active: Arc<AtomicBool>,
    disc_console: Option<AchievementConsole>,
    disc_paths: Vec<PathBuf>,
}

impl OwnerState {
    fn sync_and_forward(&mut self) {
        self.hardcore_active
            .store(self.service.hardcore_enabled(), Ordering::Release);
        for event in self.service.drain_events() {
            if self.event_tx.send(event).is_err() {
                break;
            }
        }
    }

    fn emit_error(&self, message: &str) {
        let _ = self.event_tx.send(AchievementEvent::GameLoadFailed {
            message: redact_ra_credentials(message, &[]),
        });
    }

    #[allow(clippy::too_many_lines)] // Straightforward command dispatch on the owner thread.
    fn handle(&mut self, command: ServiceCommand) -> bool {
        match command {
            ServiceCommand::LoginWithPassword {
                username,
                mut password,
            } => {
                let res = self.service.login_with_password(&username, &password);
                wipe_string(&mut password);
                if let Err(err) = res {
                    let _ = self.event_tx.send(AchievementEvent::LoginFailed {
                        message: redact_ra_credentials(&err.to_string(), &[]),
                    });
                }
            }
            ServiceCommand::LoginWithToken { username, token } => {
                let res = self.service.login_with_token(&username, &token);
                if let Err(err) = res {
                    let _ = self.event_tx.send(AchievementEvent::LoginFailed {
                        message: redact_ra_credentials(&err.to_string(), &[]),
                    });
                }
            }
            ServiceCommand::Logout => {
                self.disc_console = None;
                self.disc_paths.clear();
                self.service.logout();
            }
            ServiceCommand::SetHardcore {
                enabled,
                allow_pre_game,
            } => {
                if allow_pre_game {
                    self.service.set_hardcore_preference(enabled);
                } else {
                    self.service.set_hardcore(enabled);
                }
            }
            ServiceCommand::SetUnofficial(enabled) => self.service.set_unofficial(enabled),
            ServiceCommand::SetEncore(enabled) => self.service.set_encore(enabled),
            ServiceCommand::SetSpectator(enabled) => self.service.set_spectator(enabled),
            ServiceCommand::LoadCartridge {
                build_id,
                console,
                bytes,
                path_hint,
                is_patched,
                entries,
                hardcore_blocker,
            } => {
                self.disc_console = None;
                self.disc_paths.clear();
                let label = path_hint.as_deref().unwrap_or("cartridge");
                let content = ContentIdentity::from_resolved_bytes(label, &bytes, is_patched);
                let req = EligibilityRequest {
                    build_id: &build_id,
                    console: Some(console),
                    content: &content,
                    entries: &entries,
                    hardcore_blocker: hardcore_blocker.as_deref(),
                    hosted_core: None,
                };
                let media = CartridgeMedia {
                    bytes: &bytes,
                    path_hint: path_hint.as_deref(),
                    is_patched,
                };
                if let Err(err) = self.service.load_cartridge(&req, &media) {
                    self.emit_error(&err.to_string());
                }
            }
            ServiceCommand::LoadDiscPath {
                build_id,
                console,
                disc_paths,
                initial,
                entries,
                hardcore_blocker,
            } => {
                let Some(path) = disc_paths.get(initial).cloned() else {
                    self.emit_error("no disc image available for achievements");
                    self.sync_and_forward();
                    return true;
                };
                self.disc_console = Some(console);
                self.disc_paths = disc_paths;
                let content = ContentIdentity {
                    label: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("disc")
                        .to_owned(),
                    sha256: None,
                    is_virtual_or_patched: false,
                    has_resolved_bytes: true,
                };
                let req = EligibilityRequest {
                    build_id: &build_id,
                    console: Some(console),
                    content: &content,
                    entries: &entries,
                    hardcore_blocker: hardcore_blocker.as_deref(),
                    hosted_core: None,
                };
                if let Err(err) = self.service.load_disc_path(&req, &path) {
                    self.emit_error(&err.to_string());
                }
            }
            ServiceCommand::LoadHostedCartridge {
                build_id,
                console,
                bytes,
                path_hint,
                entries,
                hardcore_blocker,
                hosted_core,
            } => {
                self.disc_console = None;
                self.disc_paths.clear();
                let label = path_hint.as_deref().unwrap_or("cartridge");
                let content = ContentIdentity::from_resolved_bytes(label, &bytes, false);
                let req = EligibilityRequest {
                    build_id: &build_id,
                    console: Some(console),
                    content: &content,
                    entries: &entries,
                    hardcore_blocker: hardcore_blocker.as_deref(),
                    hosted_core: Some(&hosted_core),
                };
                let media = CartridgeMedia {
                    bytes: &bytes,
                    path_hint: path_hint.as_deref(),
                    is_patched: false,
                };
                if let Err(err) = self.service.load_cartridge(&req, &media) {
                    self.emit_error(&err.to_string());
                }
            }
            ServiceCommand::LoadHostedDiscPath {
                build_id,
                console,
                disc_paths,
                initial,
                entries,
                hardcore_blocker,
                hosted_core,
            } => {
                let Some(path) = disc_paths.get(initial).cloned() else {
                    self.emit_error("no disc image available for achievements");
                    self.sync_and_forward();
                    return true;
                };
                self.disc_console = Some(console);
                self.disc_paths = disc_paths;
                let content = ContentIdentity {
                    label: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("disc")
                        .to_owned(),
                    sha256: None,
                    is_virtual_or_patched: false,
                    has_resolved_bytes: true,
                };
                let req = EligibilityRequest {
                    build_id: &build_id,
                    console: Some(console),
                    content: &content,
                    entries: &entries,
                    hardcore_blocker: hardcore_blocker.as_deref(),
                    hosted_core: Some(&hosted_core),
                };
                if let Err(err) = self.service.load_disc_path(&req, &path) {
                    self.emit_error(&err.to_string());
                }
            }
            ServiceCommand::UnloadGame => {
                self.disc_console = None;
                self.disc_paths.clear();
                self.service.unload_game();
            }
            ServiceCommand::Frame(captured) => {
                self.service.do_frame(&captured);
                self.frames_in_flight
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        Some(n.saturating_sub(1))
                    })
                    .ok();
                if let Ok(mut pool) = self.buf_pool.try_lock()
                    && pool.len() <= MAX_FRAMES_IN_FLIGHT
                {
                    pool.push(captured.bytes);
                }
            }
            ServiceCommand::HostedFrame(memory) => {
                self.service.do_frame(&memory);
                self.frames_in_flight
                    .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                        Some(n.saturating_sub(1))
                    })
                    .ok();
            }
            ServiceCommand::Idle => self.service.idle(),
            ServiceCommand::Reset => self.service.reset(),
            ServiceCommand::MediaChanged(disc_index) => {
                if let (Some(console), Some(path)) = (
                    self.disc_console,
                    usize::try_from(disc_index)
                        .ok()
                        .and_then(|idx| self.disc_paths.get(idx))
                        .cloned(),
                ) && let Err(err) = self.service.change_media_path(console, &path)
                {
                    self.emit_error(&err.to_string());
                }
            }
            ServiceCommand::CanPause { reply } => {
                let _ = reply.send(self.service.can_pause());
            }
            ServiceCommand::SerializeProgress { reply } => {
                let _ = reply.send(self.service.serialize_progress());
            }
            ServiceCommand::DeserializeProgress(bytes) => {
                let _ = self.service.deserialize_progress(&bytes);
            }
            ServiceCommand::RequestBadge { key, url } => {
                if let Ok(BadgeFetchStatus::Cached(path)) = self.service.request_badge(&key, &url) {
                    let _ = self
                        .event_tx
                        .send(AchievementEvent::BadgeReady { key, path });
                }
            }
            ServiceCommand::Shutdown => return false,
        }
        self.sync_and_forward();
        true
    }
}

/// Core-thread [`AchievementHook`] forwarding confirmed cuts to the owner
/// thread without blocking emulation.
struct DesktopAchievementHook {
    cmd_tx: Sender<ServiceCommand>,
    buf_pool: Arc<Mutex<Vec<Vec<u8>>>>,
    frames_in_flight: Arc<AtomicUsize>,
    hardcore: Arc<AtomicBool>,
    console: Option<AchievementConsole>,
    hosted: bool,
}

impl AchievementHook for DesktopAchievementHook {
    fn on_confirmed_frame(&mut self, memory: &dyn AchievementMemory) {
        if self.hosted {
            return;
        }
        let Some(expected) = self.console else {
            return;
        };
        if memory.achievement_console() != Some(expected) {
            return;
        }
        if self.frames_in_flight.load(Ordering::Acquire) >= MAX_FRAMES_IN_FLIGHT {
            return;
        }
        let buf = self
            .buf_pool
            .try_lock()
            .ok()
            .and_then(|mut pool| pool.pop())
            .unwrap_or_default();
        let Some(captured) = CapturedMemory::capture(memory, buf) else {
            return;
        };
        self.frames_in_flight.fetch_add(1, Ordering::AcqRel);
        if self.cmd_tx.send(ServiceCommand::Frame(captured)).is_err() {
            self.frames_in_flight
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    Some(n.saturating_sub(1))
                })
                .ok();
        }
    }

    fn on_hosted_confirmed_frame(&mut self, memory: &top_libretro_host::HostedMemoryView<'_>) {
        if !self.hosted {
            return;
        }
        let Some(expected) = self.console else {
            return;
        };
        if self.frames_in_flight.load(Ordering::Acquire) >= MAX_FRAMES_IN_FLIGHT {
            return;
        }
        let regions: Vec<HostedMemoryRegionSlice<'_>> = memory
            .regions
            .iter()
            .map(|region| HostedMemoryRegionSlice {
                flags: region.flags,
                offset: region.offset,
                start: region.start,
                select: region.select,
                disconnect: region.disconnect,
                len: region.len,
                data: region.data,
                addrspace: (!region.addrspace.is_empty()).then_some(region.addrspace),
            })
            .collect();
        let hosted_memory = HostedAchievementMemory::capture_from_slices(
            expected,
            &regions,
            memory.system_ram,
            memory.save_ram,
        );
        if !hosted_memory.is_mapped() {
            return;
        }
        self.frames_in_flight.fetch_add(1, Ordering::AcqRel);
        if self
            .cmd_tx
            .send(ServiceCommand::HostedFrame(hosted_memory))
            .is_err()
        {
            self.frames_in_flight
                .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    Some(n.saturating_sub(1))
                })
                .ok();
        }
    }

    fn on_idle(&mut self) {
        let _ = self.cmd_tx.send(ServiceCommand::Idle);
    }

    fn on_reset(&mut self) {
        let _ = self.cmd_tx.send(ServiceCommand::Reset);
    }

    fn on_media_changed(&mut self, disc_index: u32) {
        let _ = self.cmd_tx.send(ServiceCommand::MediaChanged(disc_index));
    }

    /// Queries `rc_client_can_pause` on the non-network owner thread with a
    /// bounded `QUERY_TIMEOUT` wait so FIFO frame counts stay exact.
    /// Invoked only on rare player pause commands, never on the hot frame path.
    fn can_pause(&mut self) -> Result<(), u32> {
        if !self.is_hardcore() {
            return Ok(());
        }
        let (reply, rx) = mpsc::channel();
        if self
            .cmd_tx
            .send(ServiceCommand::CanPause { reply })
            .is_err()
        {
            return Ok(());
        }
        rx.recv_timeout(QUERY_TIMEOUT).unwrap_or(Ok(()))
    }

    fn is_hardcore(&self) -> bool {
        self.hardcore.load(Ordering::Acquire)
    }

    /// Captures Softcore progress from the non-network owner thread with a
    /// bounded `QUERY_TIMEOUT` wait so FIFO state matches preceding cuts.
    /// Invoked only on explicit slot saves, never on the hot frame path.
    fn serialize_progress(&mut self) -> Option<Vec<u8>> {
        if self.is_hardcore() {
            return None;
        }
        let (reply, rx) = mpsc::channel();
        self.cmd_tx
            .send(ServiceCommand::SerializeProgress { reply })
            .ok()?;
        rx.recv_timeout(QUERY_TIMEOUT).ok().flatten()
    }

    fn deserialize_progress(&mut self, bytes: &[u8]) {
        if self.is_hardcore() || bytes.is_empty() {
            return;
        }
        let _ = self
            .cmd_tx
            .send(ServiceCommand::DeserializeProgress(bytes.to_vec()));
    }
}

/// Bounded in-memory cache of decoded PNG badge images.
#[derive(Default)]
struct BadgeCacheUi {
    images: BTreeMap<String, ColorImage>,
    order: VecDeque<String>,
}

impl BadgeCacheUi {
    fn insert(&mut self, key: String, image: ColorImage) {
        if !self.images.contains_key(&key) {
            while self.order.len() >= MAX_DECODED_BADGES {
                if let Some(evicted) = self.order.pop_front() {
                    self.images.remove(&evicted);
                }
            }
            self.order.push_back(key.clone());
        }
        self.images.insert(key, image);
    }

    fn get(&self, key: &str) -> Option<&ColorImage> {
        self.images.get(key)
    }
}

/// Decodes cached badge PNG bytes with strict size bounds using the workspace
/// `png` crate (no extra crates.io deps).
fn decode_badge_png(bytes: &[u8]) -> Option<ColorImage> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.width == 0
        || info.height == 0
        || info.width > MAX_BADGE_DIMENSION
        || info.height > MAX_BADGE_DIMENSION
    {
        return None;
    }
    let out_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; out_size];
    let frame = reader.next_frame(&mut buf).ok()?;
    let size = [frame.width as usize, frame.height as usize];
    let data = &buf[..frame.buffer_size()];
    match frame.color_type {
        png::ColorType::Rgb => Some(ColorImage::from_rgb(size, data)),
        png::ColorType::Rgba => Some(ColorImage::from_rgba_unmultiplied(size, data)),
        png::ColorType::Grayscale => Some(ColorImage::from_gray(size, data)),
        png::ColorType::GrayscaleAlpha => {
            let pixels = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| Color32::from_rgba_unmultiplied(p[0], p[0], p[0], p[1]))
                .collect();
            Some(ColorImage::new(size, pixels))
        }
        png::ColorType::Indexed => None,
    }
}

/// Confirmation prompt shown when enabling Hardcore requires a cold reboot
/// (`RC_CLIENT_EVENT_RESET` or `DebugError::IntegrityRequiresColdBoot`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct HardcoreResetPrompt {
    pub reason: String,
}

/// Result returned when applying a Settings → `RetroAchievements` edit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum EditOutcome {
    None,
    /// Save `config.toml`.
    SaveConfig,
    /// Disable integrity mode and switch `rc_client` to Softcore without losing gameplay.
    LeaveHardcore,
    /// Request enabling Hardcore mid-session (prompts cold reboot if required).
    RequestHardcore,
}

/// Summary of events processed during [`DesktopAchievements::poll`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct PollOutcome {
    pub save_config: bool,
    pub changed: bool,
}

/// Builds the sidecar path storing Softcore achievement progress alongside a
/// savestate slot file.
#[must_use]
pub(super) fn ra_sidecar_path(slot_path: &Path) -> PathBuf {
    let mut path = slot_path.as_os_str().to_owned();
    path.push(".ra");
    PathBuf::from(path)
}

/// Reads a configured integer run-ahead depth from global or per-game options.
fn configured_run_ahead(config: &Config, game_key: &str) -> u32 {
    let lookup = |key: &str| {
        config
            .game_options
            .get(game_key)
            .and_then(|opts| opts.get(key))
            .or_else(|| config.options.get(key))
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
    };
    lookup("run_ahead")
        .max(lookup(top_session::A2600_RUN_AHEAD_KEY))
        .max(lookup(top_session::NGCD_RUN_AHEAD_KEY))
        .max(lookup(top_session::NGP_RUN_AHEAD_KEY))
        .max(lookup(top_session::NEOGEO_RUN_AHEAD_KEY))
}

/// Evaluates local frontend options that disqualify Hardcore mode at launch
/// (ADR-0005 §10.3, ADR-0022 §5).
#[must_use]
#[allow(clippy::fn_params_excessive_bools)]
pub(super) fn evaluate_hardcore_launch_blockers(
    cheats_enabled: bool,
    run_ahead: u32,
    rewind_enabled: bool,
    debugger_open: bool,
    informed_presentation: bool,
) -> Option<String> {
    if cheats_enabled {
        return Some("Cheats are enabled. Disable cheats to use Hardcore mode.".to_owned());
    }
    if run_ahead > 0 {
        return Some(
            "Run-ahead is enabled (U-3201). Disable run-ahead to use Hardcore mode.".to_owned(),
        );
    }
    if rewind_enabled {
        return Some("Rewind is enabled. Disable rewind to use Hardcore mode.".to_owned());
    }
    if debugger_open {
        return Some("The debugger is open. Close the debugger to use Hardcore mode.".to_owned());
    }
    if informed_presentation {
        return Some(
            "An informed presentation enhancement is active (ADR-0005 §10.3). Disable it to use Hardcore mode."
                .to_owned(),
        );
    }
    None
}

/// Desktop `RetroAchievements` controller held by `Desktop`.
pub(super) struct DesktopAchievements {
    owner: Option<OwnerHandle>,
    snapshot: SnapshotHandle,
    hardcore_active: Arc<AtomicBool>,
    pub(super) drawer: AchievementsDrawer,
    auth_status: AchievementsAuthStatus,
    settings_message: Option<String>,
    settings_error: Option<String>,
    last_ineligible_reason: Option<String>,
    /// Why the next launch's machine can never hold Hardcore.
    machine_blocker: Option<&'static str>,
    last_error: Option<String>,
    toasts: Vec<(Toast, Option<String>, f64)>,
    pub(super) reset_prompt: Option<HardcoreResetPrompt>,
    badges: BadgeCacheUi,
    requested_badges: HashSet<String>,
    pending_logs: Vec<String>,
    game_active: bool,
    session_build_id: String,
}

struct OwnerHandle {
    cmd_tx: Sender<ServiceCommand>,
    event_rx: Receiver<AchievementEvent>,
    buf_pool: Arc<Mutex<Vec<Vec<u8>>>>,
    frames_in_flight: Arc<AtomicUsize>,
    join: Option<JoinHandle<()>>,
}

impl Drop for OwnerHandle {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(ServiceCommand::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl DesktopAchievements {
    /// Initializes the desktop controller and triggers token-only auto-login
    /// when enabled with non-empty `(username, token)`.
    pub(super) fn new(config: &RetroAchievementsConfig, cache_dir: PathBuf) -> Self {
        let build_id = format!("topemu-{}", env!("TOP_APP_VERSION"));
        let fallback_ua = top_achievements::format_user_agent(
            env!("TOP_APP_VERSION"),
            top_achievements::default_os_label(),
            "rcheevos/12.5.0",
        );
        let initial_snapshot = Arc::new(RwLock::new(AchievementsSnapshot::initial(fallback_ua)));
        let hardcore_active = Arc::new(AtomicBool::new(false));
        let mut controller = Self {
            owner: None,
            snapshot: initial_snapshot,
            hardcore_active,
            drawer: AchievementsDrawer::default(),
            auth_status: AchievementsAuthStatus::SignedOut,
            settings_message: None,
            settings_error: None,
            last_ineligible_reason: None,
            machine_blocker: None,
            last_error: None,
            toasts: Vec::new(),
            reset_prompt: None,
            badges: BadgeCacheUi::default(),
            requested_badges: HashSet::new(),
            pending_logs: Vec::new(),
            game_active: false,
            session_build_id: build_id,
        };
        if let Err(err) = controller.spawn_owner(cache_dir, config) {
            controller.push_log(&format!("RA service unavailable: {err}"));
            controller.settings_error = Some(err);
            return controller;
        }
        controller.sync_flags(config);
        if config.enabled && !config.username.is_empty() && !config.token.is_empty() {
            controller.auth_status = AchievementsAuthStatus::Connecting;
            controller.settings_message = Some("Signing in to RetroAchievements…".to_owned());
            controller.push_log(&format!("RA auto-login started for '{}'", config.username));
            controller.send(ServiceCommand::LoginWithToken {
                username: config.username.clone(),
                token: config.token.clone(),
            });
        }
        controller
    }

    /// Creates an offline controller with no background thread (for unit tests).
    #[cfg(test)]
    pub(super) fn offline_for_test() -> Self {
        let ua = top_achievements::format_user_agent("0.0.0", "Test", "rcheevos/12.5.0");
        Self {
            owner: None,
            snapshot: Arc::new(RwLock::new(AchievementsSnapshot::initial(ua))),
            hardcore_active: Arc::new(AtomicBool::new(false)),
            drawer: AchievementsDrawer::default(),
            auth_status: AchievementsAuthStatus::SignedOut,
            settings_message: None,
            settings_error: None,
            last_ineligible_reason: None,
            machine_blocker: None,
            last_error: None,
            toasts: Vec::new(),
            reset_prompt: None,
            badges: BadgeCacheUi::default(),
            requested_badges: HashSet::new(),
            pending_logs: Vec::new(),
            game_active: false,
            session_build_id: "topemu-test".to_owned(),
        }
    }

    fn spawn_owner(
        &mut self,
        cache_dir: PathBuf,
        config: &RetroAchievementsConfig,
    ) -> Result<(), String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<ServiceCommand>();
        let (event_tx, event_rx) = mpsc::channel::<AchievementEvent>();
        let buf_pool = Arc::new(Mutex::new(Vec::new()));
        let buf_pool_owner = Arc::clone(&buf_pool);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<SnapshotHandle, String>>();
        let frames_in_flight = Arc::new(AtomicUsize::new(0));
        let frames_clone = Arc::clone(&frames_in_flight);
        let hardcore_clone = Arc::clone(&self.hardcore_active);
        let initial_hardcore = config.hardcore;
        let initial_unofficial = config.unofficial;
        let initial_encore = config.encore;
        let initial_spectator = config.spectator;

        let join = thread::Builder::new()
            .name("top-achievements-owner".to_owned())
            .spawn(move || {
                let mut svc_cfg = ServiceConfig::new(env!("TOP_APP_VERSION"));
                svc_cfg.badge_cache = Some(BadgeCacheConfig::new(cache_dir));
                svc_cfg.allow_insecure_http = false;
                svc_cfg.policy = desktop_policy();
                let transport = requests::Told(UreqTransport::new(
                    svc_cfg.allow_insecure_http,
                    svc_cfg.request_timeout,
                ));
                let service = AchievementsService::with_transport(svc_cfg, Arc::new(transport));
                let mut service = match service {
                    Ok(service) => service,
                    Err(err) => {
                        let _ = ready_tx.send(Err(err.to_string()));
                        return;
                    }
                };
                service.set_hardcore_preference(initial_hardcore);
                service.set_unofficial(initial_unofficial);
                service.set_encore(initial_encore);
                service.set_spectator(initial_spectator);
                let _ = ready_tx.send(Ok(service.snapshot_handle()));

                let mut owner = OwnerState {
                    service,
                    event_tx,
                    buf_pool: buf_pool_owner,
                    frames_in_flight: frames_clone,
                    hardcore_active: hardcore_clone,
                    disc_console: None,
                    disc_paths: Vec::new(),
                };
                owner.sync_and_forward();
                loop {
                    match cmd_rx.recv_timeout(OWNER_POLL_INTERVAL) {
                        Ok(command) => {
                            if !owner.handle(command) {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if owner.service.poll_worker() > 0 {
                                owner.sync_and_forward();
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|err| format!("failed to spawn achievements thread: {err}"))?;

        match ready_rx.recv() {
            Ok(Ok(snapshot)) => {
                self.snapshot = snapshot;
                self.owner = Some(OwnerHandle {
                    cmd_tx,
                    event_rx,
                    buf_pool,
                    frames_in_flight,
                    join: Some(join),
                });
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                let _ = join.join();
                Err("achievements thread exited during startup".to_owned())
            }
        }
    }

    fn send(&self, command: ServiceCommand) {
        if let Some(owner) = &self.owner {
            let _ = owner.cmd_tx.send(command);
        }
    }

    fn sync_flags(&self, config: &RetroAchievementsConfig) {
        self.send(ServiceCommand::SetUnofficial(config.unofficial));
        self.send(ServiceCommand::SetEncore(config.encore));
        self.send(ServiceCommand::SetSpectator(config.spectator));
    }

    fn push_log(&mut self, message: &str) {
        self.pending_logs.push(redact_ra_credentials(message, &[]));
    }

    /// Drains redacted diagnostic log lines emitted by the RA controller.
    pub(super) fn drain_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_logs)
    }

    /// Returns whether Hardcore mode is currently active on the RA client.
    #[must_use]
    pub(super) fn is_hardcore_active(&self) -> bool {
        self.hardcore_active.load(Ordering::Acquire)
    }

    /// The client also reports its saved Hardcore preference between games.
    /// Only a game admitted to the service can lock a running profile.
    pub(super) fn game_has_hardcore(&self) -> bool {
        self.game_active && self.is_hardcore_active()
    }

    /// Applies an edit emitted by Settings → `RetroAchievements`.
    ///
    /// Passwords are dropped/wiped immediately and are never saved or logged.
    #[allow(clippy::too_many_lines)] // Keep each settings edit with its service and UI effects.
    pub(super) fn apply_settings_edit(
        &mut self,
        edit: AchievementsSettingsEdit,
        config: &mut ConfigFile,
        game_running: bool,
    ) -> EditOutcome {
        let ra = &mut config.settings.retroachievements;
        match edit {
            AchievementsSettingsEdit::SignIn {
                username,
                mut password,
            } => {
                let user = username.trim().to_owned();
                if user.is_empty() || password.is_empty() {
                    wipe_string(&mut password);
                    self.auth_status = AchievementsAuthStatus::Error;
                    self.settings_error = Some("Username and password are required.".to_owned());
                    return EditOutcome::None;
                }
                self.auth_status = AchievementsAuthStatus::Connecting;
                self.settings_error = None;
                self.settings_message = Some("Signing in to RetroAchievements…".to_owned());
                self.push_log(&format!("RA sign-in requested for '{user}'"));
                // Transfer password once to the owner thread and wipe our copy.
                let secret = std::mem::take(&mut password);
                wipe_string(&mut password);
                self.send(ServiceCommand::LoginWithPassword {
                    username: user,
                    password: secret,
                });
                EditOutcome::None
            }
            AchievementsSettingsEdit::SignOut => {
                ra.username.clear();
                ra.token.clear();
                self.auth_status = AchievementsAuthStatus::SignedOut;
                self.settings_message = Some("Signed out.".to_owned());
                self.settings_error = None;
                self.last_ineligible_reason = None;
                self.reset_prompt = None;
                self.push_log("RA signed out; cleared stored credentials");
                self.send(ServiceCommand::Logout);
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetEnabled(enabled) => {
                ra.enabled = enabled;
                self.push_log(&format!("RA enabled = {enabled}"));
                if !enabled {
                    self.send(ServiceCommand::UnloadGame);
                } else if !ra.username.is_empty() && !ra.token.is_empty() {
                    self.auth_status = AchievementsAuthStatus::Connecting;
                    self.send(ServiceCommand::LoginWithToken {
                        username: ra.username.clone(),
                        token: ra.token.clone(),
                    });
                }
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetHardcore(enabled) => {
                ra.hardcore = enabled;
                if enabled {
                    if game_running {
                        self.push_log("RA Hardcore requested mid-session");
                        self.send(ServiceCommand::SetHardcore {
                            enabled: true,
                            allow_pre_game: false,
                        });
                        return EditOutcome::RequestHardcore;
                    }
                    self.send(ServiceCommand::SetHardcore {
                        enabled: true,
                        allow_pre_game: true,
                    });
                    return EditOutcome::SaveConfig;
                }
                // Disabling Hardcore mid-session drops integrity claim and switches
                // rc_client to Softcore immediately without losing gameplay.
                self.reset_prompt = None;
                self.hardcore_active.store(false, Ordering::Release);
                self.send(ServiceCommand::SetHardcore {
                    enabled: false,
                    allow_pre_game: !game_running,
                });
                self.push_log("RA Hardcore disabled; switched to Softcore");
                if game_running {
                    EditOutcome::LeaveHardcore
                } else {
                    EditOutcome::SaveConfig
                }
            }
            AchievementsSettingsEdit::SetUnofficial(enabled) => {
                ra.unofficial = enabled;
                self.send(ServiceCommand::SetUnofficial(enabled));
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetEncore(enabled) => {
                ra.encore = enabled;
                self.send(ServiceCommand::SetEncore(enabled));
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetSpectator(enabled) => {
                ra.spectator = enabled;
                self.send(ServiceCommand::SetSpectator(enabled));
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetNotifications(enabled) => {
                ra.notifications = enabled;
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetChallengeIndicators(enabled) => {
                ra.challenge_indicators = enabled;
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetProgressIndicators(enabled) => {
                ra.progress_indicators = enabled;
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetLeaderboardTrackers(enabled) => {
                ra.leaderboard_trackers = enabled;
                EditOutcome::SaveConfig
            }
            AchievementsSettingsEdit::SetRichPresence(enabled) => {
                ra.rich_presence = enabled;
                EditOutcome::SaveConfig
            }
        }
    }

    /// Name a machine property that keeps the next launch in Softcore.
    pub(super) fn block_hardcore(&mut self, reason: Option<&'static str>) {
        self.machine_blocker = reason;
    }

    /// The hook to pass in `RuntimeOptions::achievement_hook`, or `None` when
    /// the launch earns no achievements. Eligibility waits for
    /// [`Self::prepare_launch`], which judges the session itself.
    pub(super) fn launch_hook(
        &self,
        config: &Config,
        media: Option<&AchievementMedia<'_>>,
    ) -> Option<Box<dyn AchievementHook>> {
        if !config.retroachievements.enabled {
            return None;
        }
        let (console, hosted) = match media? {
            AchievementMedia::Cartridge { console, .. }
            | AchievementMedia::DiscPath { console, .. } => (*console, false),
            AchievementMedia::Hosted {
                system_name,
                extension,
                rom_path,
                rom_bytes,
                ..
            } => {
                if rom_path.is_none() && rom_bytes.is_none() {
                    return None;
                }
                (hosted_console_for_core(system_name, extension)?, true)
            }
        };
        let owner = self.owner.as_ref()?;
        Some(Box::new(DesktopAchievementHook {
            cmd_tx: owner.cmd_tx.clone(),
            buf_pool: Arc::clone(&owner.buf_pool),
            frames_in_flight: Arc::clone(&owner.frames_in_flight),
            hardcore: Arc::clone(&self.hardcore_active),
            console: Some(console),
            hosted,
        }))
    }

    /// Evaluates eligibility for the session that has just started, begins
    /// game identification, and returns whether the session must enter
    /// integrity mode. `entries` is the session's own active-entry list.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(super) fn prepare_launch(
        &mut self,
        config: &Config,
        game_key: &str,
        cheats_enabled: bool,
        rewind_enabled: bool,
        debugger_open: bool,
        media: Option<AchievementMedia<'_>>,
        entries: Vec<Entry>,
    ) -> bool {
        self.last_ineligible_reason = None;
        self.last_error = None;
        self.reset_prompt = None;
        self.requested_badges.clear();
        self.toasts.clear();
        let machine_blocker = self.machine_blocker.take();

        let ra = &config.retroachievements;
        if !ra.enabled {
            self.game_active = false;
            self.hardcore_active.store(false, Ordering::Release);
            return false;
        }

        let Some(media) = media else {
            self.game_active = false;
            self.hardcore_active.store(false, Ordering::Release);
            self.push_log("RA skipped: unsupported or deferred system");
            self.send(ServiceCommand::UnloadGame);
            return false;
        };

        let run_ahead = configured_run_ahead(config, game_key);
        let blocker = evaluate_hardcore_launch_blockers(
            cheats_enabled,
            run_ahead,
            rewind_enabled,
            debugger_open,
            // No desktop launch-time informed-presentation pack exists yet;
            // the session's entry list and EligibilityPolicy stay authoritative.
            false,
        )
        .or_else(|| machine_blocker.map(str::to_owned));
        if let Some(reason) = &blocker {
            self.push_log(&format!("RA Hardcore disqualified at launch: {reason}"));
            if ra.hardcore {
                self.last_ineligible_reason = Some(reason.clone());
            }
        }

        let build_id = self.session_build_id.clone();
        let wants_hardcore = ra.hardcore && blocker.is_none();

        if let AchievementMedia::Hosted {
            core_name,
            core_version,
            system_name,
            extension,
            core_options,
            rom_path,
            rom_bytes,
            is_disc,
        } = media
        {
            return self.prepare_hosted_launch(
                ra,
                &build_id,
                wants_hardcore,
                entries,
                blocker,
                core_name,
                core_version,
                system_name,
                extension,
                core_options,
                rom_path,
                rom_bytes,
                is_disc,
            );
        }

        self.send(ServiceCommand::SetHardcore {
            enabled: wants_hardcore,
            allow_pre_game: true,
        });

        let (console, content_identity) = match media {
            AchievementMedia::Cartridge {
                console,
                bytes,
                path_hint,
                is_patched,
            } => {
                self.push_log(&format!(
                    "RA identifying cartridge (console={}, bytes={}, patched={is_patched})",
                    console.console_id(),
                    bytes.len()
                ));
                let identity = ContentIdentity::from_resolved_bytes(
                    path_hint.unwrap_or("cartridge"),
                    bytes,
                    is_patched,
                );
                self.send(ServiceCommand::LoadCartridge {
                    build_id: build_id.clone(),
                    console,
                    bytes: bytes.to_vec(),
                    path_hint: path_hint.map(str::to_owned),
                    is_patched,
                    entries: entries.clone(),
                    hardcore_blocker: blocker.clone(),
                });
                (console, identity)
            }
            AchievementMedia::DiscPath { console, path } => {
                let (disc_paths, initial) = top_runtime::mdcd::disc_set_selection(path)
                    .unwrap_or_else(|_| (vec![path.to_path_buf()], 0));
                self.push_log(&format!(
                    "RA identifying disc path (console={}, discs={})",
                    console.console_id(),
                    disc_paths.len()
                ));
                let identity = ContentIdentity {
                    label: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("disc")
                        .to_owned(),
                    sha256: None,
                    is_virtual_or_patched: false,
                    has_resolved_bytes: true,
                };
                self.send(ServiceCommand::LoadDiscPath {
                    build_id: build_id.clone(),
                    console,
                    disc_paths,
                    initial,
                    entries: entries.clone(),
                    hardcore_blocker: blocker.clone(),
                });
                (console, identity)
            }
            AchievementMedia::Hosted { .. } => unreachable!("handled above"),
        };

        let decision = desktop_policy().evaluate(&EligibilityRequest {
            build_id: &build_id,
            console: Some(console),
            content: &content_identity,
            entries: &entries,
            hardcore_blocker: blocker.as_deref(),
            hosted_core: None,
        });
        let enter_integrity = wants_hardcore && decision.hardcore_allowed();
        self.hardcore_active
            .store(enter_integrity, Ordering::Release);
        if ra.hardcore
            && !enter_integrity
            && self.last_ineligible_reason.is_none()
            && let Some(reason) = decision.reason()
        {
            self.last_ineligible_reason = Some(reason.to_owned());
        }

        self.game_active = true;
        enter_integrity
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn prepare_hosted_launch(
        &mut self,
        ra: &RetroAchievementsConfig,
        build_id: &str,
        wants_hardcore: bool,
        entries: Vec<Entry>,
        hardcore_blocker: Option<String>,
        core_name: &str,
        core_version: &str,
        system_name: &str,
        extension: &str,
        core_options: &[(String, String)],
        rom_path: Option<&Path>,
        rom_bytes: Option<&[u8]>,
        is_disc: bool,
    ) -> bool {
        let console = hosted_console_for_core(system_name, extension);
        let path_hint = rom_path
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str());
        let content_identity = if let Some(bytes) = rom_bytes {
            ContentIdentity::from_resolved_bytes(path_hint.unwrap_or("content"), bytes, false)
        } else if let Some(_path) = rom_path {
            ContentIdentity {
                label: path_hint.unwrap_or("disc").to_owned(),
                sha256: None,
                is_virtual_or_patched: false,
                has_resolved_bytes: true,
            }
        } else {
            self.game_active = false;
            self.hardcore_active.store(false, Ordering::Release);
            self.push_log("RA skipped for hosted core without content");
            self.send(ServiceCommand::UnloadGame);
            return false;
        };

        let policy = desktop_policy();
        let decision = evaluate_hosted_eligibility(
            &policy,
            build_id,
            core_name,
            core_version,
            console,
            &content_identity,
            &entries,
            hardcore_blocker.as_deref(),
            core_options,
        );
        if !decision.softcore_allowed() {
            self.game_active = false;
            self.hardcore_active.store(false, Ordering::Release);
            if let Some(reason) = decision.reason() {
                self.last_ineligible_reason = Some(reason.to_owned());
                self.push_log(&format!(
                    "RA disabled for hosted core '{core_name}': {reason}"
                ));
            }
            self.send(ServiceCommand::UnloadGame);
            return false;
        }

        let Some(console) = console else {
            self.game_active = false;
            self.hardcore_active.store(false, Ordering::Release);
            self.send(ServiceCommand::UnloadGame);
            return false;
        };

        let enter_integrity = wants_hardcore && decision.hardcore_allowed();
        self.hardcore_active
            .store(enter_integrity, Ordering::Release);
        self.send(ServiceCommand::SetHardcore {
            enabled: enter_integrity,
            allow_pre_game: true,
        });
        if ra.hardcore
            && !enter_integrity
            && self.last_ineligible_reason.is_none()
            && let Some(reason) = decision.reason()
        {
            self.last_ineligible_reason = Some(reason.to_owned());
            self.push_log(&format!(
                "RA hosted core '{core_name}' forced to Softcore: {reason}"
            ));
        }

        let hosted_core = HostedCoreInfo {
            library_name: core_name.to_owned(),
            build_id: core_version.to_owned(),
            settings: core_options.to_vec(),
        };
        if let Some(bytes) = rom_bytes.filter(|_| !is_disc) {
            self.push_log(&format!(
                "RA identifying hosted cartridge via '{core_name}' (console={}, bytes={})",
                console.console_id(),
                bytes.len()
            ));
            self.send(ServiceCommand::LoadHostedCartridge {
                build_id: build_id.to_owned(),
                console,
                bytes: bytes.to_vec(),
                path_hint: path_hint.map(str::to_owned),
                entries,
                hardcore_blocker,
                hosted_core,
            });
        } else if let Some(path) = rom_path {
            let (disc_paths, initial) = top_runtime::mdcd::disc_set_selection(path)
                .unwrap_or_else(|_| (vec![path.to_path_buf()], 0));
            self.push_log(&format!(
                "RA identifying hosted disc path via '{core_name}' (console={}, discs={})",
                console.console_id(),
                disc_paths.len()
            ));
            self.send(ServiceCommand::LoadHostedDiscPath {
                build_id: build_id.to_owned(),
                console,
                disc_paths,
                initial,
                entries,
                hardcore_blocker,
                hosted_core,
            });
        }

        self.game_active = true;
        enter_integrity
    }

    /// Unloads the active game from the RA service.
    pub(super) fn unload_game(&mut self) {
        self.game_active = false;
        self.hardcore_active.store(false, Ordering::Release);
        self.reset_prompt = None;
        self.last_ineligible_reason = None;
        self.toasts.clear();
        self.send(ServiceCommand::UnloadGame);
    }

    /// Drains queued events from the owner thread and expires old toasts.
    pub(super) fn poll(&mut self, config: &mut ConfigFile, now: f64) -> PollOutcome {
        let mut outcome = PollOutcome::default();
        let before_toasts = self.toasts.len();
        self.toasts.retain(|(_, _, expires)| *expires > now);
        outcome.changed |= self.toasts.len() != before_toasts;

        let mut events = Vec::new();
        if let Some(owner) = &self.owner {
            while let Ok(event) = owner.event_rx.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            let ev_outcome = self.handle_event(event, config, now);
            outcome.save_config |= ev_outcome.save_config;
            outcome.changed |= ev_outcome.changed;
        }
        outcome
    }

    /// Dispatches one [`AchievementEvent`] into desktop state, config, logs,
    /// and HUD toasts. Exposed for deterministic offline unit tests.
    #[allow(clippy::too_many_lines)] // Exhaustive match over all AchievementEvent variants.
    pub(super) fn handle_event(
        &mut self,
        event: AchievementEvent,
        config: &mut ConfigFile,
        now: f64,
    ) -> PollOutcome {
        let mut outcome = PollOutcome {
            save_config: false,
            changed: true,
        };
        let notifications = config.settings.retroachievements.notifications;
        match event {
            AchievementEvent::LoggedIn {
                username,
                display_name,
                token,
                score,
                score_softcore,
            } => {
                // Persist ONLY (username, token), never a password.
                config
                    .settings
                    .retroachievements
                    .username
                    .clone_from(&username);
                config.settings.retroachievements.token = token;
                self.auth_status = AchievementsAuthStatus::SignedIn;
                self.settings_error = None;
                self.settings_message = Some(format!(
                    "Signed in as {display_name} ({score} HC / {score_softcore} SC)."
                ));
                self.push_log(&format!(
                    "RA login succeeded for '{username}' (HC={score}, SC={score_softcore})"
                ));
                outcome.save_config = true;
            }
            AchievementEvent::LoginFailed { message } => {
                let safe = redact_ra_credentials(&message, &[]);
                self.auth_status = AchievementsAuthStatus::Error;
                self.settings_message = None;
                self.settings_error = Some(safe.clone());
                self.push_log(&format!("RA login failed: {safe}"));
            }
            AchievementEvent::LoggedOut => {
                self.auth_status = AchievementsAuthStatus::SignedOut;
                self.last_ineligible_reason = None;
                self.reset_prompt = None;
                self.push_log("RA logged out");
            }
            AchievementEvent::GameLoaded { game } => {
                self.last_error = None;
                self.push_log(&format!(
                    "RA game loaded: id={} console={} hash={} title='{}'",
                    game.id, game.console_id, game.hash, game.title
                ));
                if let Some(url) = game.badge_url.as_deref() {
                    let key = format!("game-{}.png", game.badge_name);
                    self.ensure_badge(&key, url);
                }
            }
            AchievementEvent::GameLoadFailed { message } => {
                let safe = redact_ra_credentials(&message, &[]);
                self.last_error = Some(safe.clone());
                self.push_log(&format!("RA game load failed: {safe}"));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Error,
                            hardcore: false,
                            title: "RetroAchievements load failed".to_owned(),
                            description: safe,
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::GameUnloaded => {
                self.last_error = None;
                self.last_ineligible_reason = None;
                self.push_log("RA game unloaded");
            }
            AchievementEvent::AchievementUnlocked {
                achievement,
                hardcore,
            } => {
                let badge_key = badge_key_for_ach(&achievement.badge_name, false);
                if let Some(url) = achievement.badge_url.as_deref() {
                    self.ensure_badge(&badge_key, url);
                }
                self.push_log(&format!(
                    "RA achievement unlocked: id={} hardcore={hardcore} points={}",
                    achievement.id, achievement.points
                ));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Unlock,
                            hardcore,
                            title: achievement.title,
                            description: achievement.description,
                            points: Some(achievement.points),
                            badge: None,
                        },
                        Some(badge_key),
                        now,
                    );
                }
            }
            AchievementEvent::GameMastered { game_id, hardcore } => {
                self.push_log(&format!(
                    "RA game mastered: id={game_id} hardcore={hardcore}"
                ));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Mastery,
                            hardcore,
                            title: if hardcore {
                                "Game Mastered!".to_owned()
                            } else {
                                "Game Completed!".to_owned()
                            },
                            description: format!("Game #{game_id}"),
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::SubsetCompleted { subset } => {
                let title = subset
                    .as_ref()
                    .map_or_else(|| "Subset Completed!".to_owned(), |s| s.title.clone());
                self.push_log(&format!("RA subset completed: '{title}'"));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Mastery,
                            hardcore: self.is_hardcore_active(),
                            title,
                            description: "Bonus achievement set completed.".to_owned(),
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::LeaderboardStarted { leaderboard } => {
                if let Some(lb) = leaderboard {
                    self.push_log(&format!("RA leaderboard started: id={}", lb.id));
                }
            }
            AchievementEvent::LeaderboardFailed { leaderboard } => {
                if let Some(lb) = leaderboard {
                    self.push_log(&format!("RA leaderboard failed: id={}", lb.id));
                }
            }
            AchievementEvent::LeaderboardSubmitted { leaderboard } => {
                let title = leaderboard
                    .as_ref()
                    .map_or_else(|| "Leaderboard".to_owned(), |lb| lb.title.clone());
                self.push_log(&format!("RA leaderboard submitted: '{title}'"));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::LeaderboardSubmitted,
                            hardcore: self.is_hardcore_active(),
                            title,
                            description: "Score submitted.".to_owned(),
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::LeaderboardScoreboard { scoreboard } => {
                if let Some(board) = scoreboard {
                    self.push_log(&format!(
                        "RA leaderboard scoreboard: id={} rank={} best='{}'",
                        board.leaderboard_id, board.new_rank, board.best_score
                    ));
                }
            }
            AchievementEvent::ChallengeIndicatorShow { achievement }
            | AchievementEvent::ProgressIndicatorShow { achievement }
            | AchievementEvent::ProgressIndicatorUpdate { achievement } => {
                if let Some(url) = achievement.badge_url.as_deref() {
                    let key = badge_key_for_ach(&achievement.badge_name, false);
                    self.ensure_badge(&key, url);
                }
            }
            AchievementEvent::ChallengeIndicatorHide { .. }
            | AchievementEvent::ProgressIndicatorHide
            | AchievementEvent::TrackerShow { .. }
            | AchievementEvent::TrackerUpdate { .. }
            | AchievementEvent::TrackerHide { .. } => {}
            AchievementEvent::ResetRequired => {
                self.request_cold_boot_prompt(
                    "Enabling Hardcore mode requires a clean cold reboot/reset (ADR-0022 §5)."
                        .to_owned(),
                );
            }
            AchievementEvent::Disconnected => {
                self.push_log("RA server disconnected; unlocks queued offline");
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Warning,
                            hardcore: false,
                            title: "RetroAchievements offline".to_owned(),
                            description: "Connection lost. Progress will retry automatically."
                                .to_owned(),
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::Reconnected => {
                self.push_log("RA server reconnected");
            }
            AchievementEvent::ServerError { error } => {
                let message = error.map_or_else(
                    || "Server error".to_owned(),
                    |err| redact_ra_credentials(&err.error_message, &[]),
                );
                self.last_error = Some(message.clone());
                self.push_log(&format!("RA server error: {message}"));
                if notifications {
                    self.push_toast(
                        Toast {
                            kind: ToastKind::Error,
                            hardcore: false,
                            title: "RetroAchievements server error".to_owned(),
                            description: message,
                            points: None,
                            badge: None,
                        },
                        None,
                        now,
                    );
                }
            }
            AchievementEvent::IneligibleFallback { reason } => {
                let safe = redact_ra_credentials(&reason, &[]);
                self.hardcore_active.store(false, Ordering::Release);
                self.push_log(&format!("RA Hardcore fallback to Softcore: {safe}"));
                if config.settings.retroachievements.hardcore {
                    self.last_ineligible_reason = Some(safe.clone());
                    if notifications {
                        self.push_toast(
                            Toast {
                                kind: ToastKind::Warning,
                                hardcore: false,
                                title: "Hardcore unavailable".to_owned(),
                                description: safe,
                                points: None,
                                badge: None,
                            },
                            None,
                            now,
                        );
                    }
                }
            }
            AchievementEvent::BadgeReady { key, path } => {
                if let Ok(bytes) = fs::read(&path)
                    && let Some(image) = decode_badge_png(&bytes)
                {
                    self.badges.insert(key, image);
                } else {
                    outcome.changed = false;
                }
            }
            AchievementEvent::BadgeFailed { key, reason } => {
                let safe = redact_ra_credentials(&reason, &[]);
                self.push_log(&format!("RA badge '{key}' failed: {safe}"));
                outcome.changed = false;
            }
        }
        outcome
    }

    /// Opens the confirmation prompt offering a clean cold reboot into Hardcore
    /// or staying in Softcore.
    pub(super) fn request_cold_boot_prompt(&mut self, reason: String) {
        self.push_log(&format!("RA Hardcore cold reboot required: {reason}"));
        self.reset_prompt = Some(HardcoreResetPrompt { reason });
    }

    /// Resolves the Hardcore reset confirmation dialog when the user chooses
    /// to stay in Softcore.
    pub(super) fn stay_in_softcore(&mut self) {
        self.reset_prompt = None;
        self.hardcore_active.store(false, Ordering::Release);
        self.send(ServiceCommand::SetHardcore {
            enabled: false,
            allow_pre_game: false,
        });
        self.push_log("RA user chose to stay in Softcore");
    }

    /// Routes `CommandError::PauseRateLimited` to a polite non-intrusive
    /// notice without dropping Hardcore or integrity mode.
    pub(super) fn handle_pause_rate_limited(
        &mut self,
        frames_remaining: u32,
        fps: f64,
        notifications: bool,
        now: f64,
    ) -> String {
        let message = pause_lock_message(frames_remaining, fps);
        if notifications {
            self.push_toast(
                Toast {
                    kind: ToastKind::Warning,
                    hardcore: self.is_hardcore_active(),
                    title: "Pause locked".to_owned(),
                    description: message.clone(),
                    points: None,
                    badge: None,
                },
                None,
                now,
            );
        }
        message
    }

    fn ensure_badge(&mut self, key: &str, url: &str) {
        if validate_badge_key(key).is_err() {
            return;
        }
        if self.badges.get(key).is_some() || !self.requested_badges.insert(key.to_owned()) {
            return;
        }
        self.send(ServiceCommand::RequestBadge {
            key: key.to_owned(),
            url: url.to_owned(),
        });
    }

    fn push_toast(&mut self, toast: Toast, badge_key: Option<String>, now: f64) {
        while self.toasts.len() >= MAX_VISIBLE_TOASTS {
            self.toasts.remove(0);
        }
        self.toasts.push((toast, badge_key, now + TOAST_SECONDS));
    }

    /// Builds the view model for Settings → `RetroAchievements`.
    #[must_use]
    pub(super) fn settings_page(
        &self,
        config: &RetroAchievementsConfig,
        game_running: bool,
    ) -> AchievementsSettingsPage {
        let snap = self.snapshot();
        let (username, hardcore_score, softcore_score) = snap.account.as_ref().map_or_else(
            || (config.username.clone(), 0u64, 0u64),
            |acct| {
                (
                    acct.username.clone(),
                    u64::from(acct.score_hardcore),
                    u64::from(acct.score_softcore),
                )
            },
        );
        AchievementsSettingsPage {
            auth_status: self.auth_status,
            username,
            hardcore_score,
            softcore_score,
            enabled: config.enabled,
            hardcore: config.hardcore,
            unofficial: config.unofficial,
            encore: config.encore,
            spectator: config.spectator,
            notifications: config.notifications,
            challenge_indicators: config.challenge_indicators,
            progress_indicators: config.progress_indicators,
            leaderboard_trackers: config.leaderboard_trackers,
            rich_presence: config.rich_presence,
            message: self.settings_message.clone(),
            error: self.settings_error.clone(),
            game_running,
        }
    }

    /// Builds the compact status bar pill view model (returns `None` when RA is
    /// disabled).
    #[must_use]
    pub(super) fn status_pill(
        &self,
        config: &RetroAchievementsConfig,
    ) -> Option<(AchievementsState, Option<String>, Option<String>)> {
        if !config.enabled {
            return None;
        }
        let snap = self.snapshot();
        let state = match snap.connection {
            ConnectionState::Offline => AchievementsState::SignedOut,
            ConnectionState::Connecting => AchievementsState::Connecting,
            ConnectionState::Disconnected => AchievementsState::Offline,
            ConnectionState::Online => {
                if self.last_ineligible_reason.is_some()
                    || matches!(snap.eligibility, EligibilityDecision::Disabled { .. })
                {
                    AchievementsState::Ineligible
                } else if snap.hardcore_enabled {
                    AchievementsState::Hardcore
                } else {
                    AchievementsState::Softcore
                }
            }
        };
        let rich_presence =
            (config.rich_presence && !snap.rich_presence.is_empty()).then_some(snap.rich_presence);
        let detail = self
            .last_ineligible_reason
            .clone()
            .or_else(|| snap.game.as_ref().map(|g| g.title.clone()));
        Some((state, rich_presence, detail))
    }

    /// Builds a borrowed [`StatusPill`] from values produced by [`Self::status_pill`].
    #[must_use]
    pub(super) fn as_status_pill(
        data: Option<&(AchievementsState, Option<String>, Option<String>)>,
    ) -> Option<StatusPill<'_>> {
        data.map(|(state, rich_presence, detail)| StatusPill {
            state: *state,
            rich_presence: rich_presence.as_deref(),
            detail: detail.as_deref(),
        })
    }

    /// Renders HUD overlays and the Achievements drawer. Automatically
    /// suppresses ALL overlays when `game_only` (`Hide interface (for capture)`) is active.
    #[allow(clippy::too_many_lines)]
    pub(super) fn draw_overlays(
        &mut self,
        ui: &mut Ui,
        video_rect: Option<top_gfx::Rect>,
        config: &RetroAchievementsConfig,
        game_only: bool,
    ) {
        if game_only {
            return;
        }
        let snap = self.snapshot();
        let mut active_handles: Vec<Box<dyn Any>> = Vec::new();
        let badges = &self.badges;

        // Upload/retain cached textures through egui's per-frame texture cache
        // without naming egui::TextureHandle or egui::TextureId directly.
        macro_rules! badge_id {
            ($key:expr) => {
                badges.get($key).map(|image| {
                    let handle = ui.ctx().load_texture_cached(
                        $key,
                        ui.make_persistent_id(("ra_badge", $key)),
                        image.clone(),
                        Default::default(),
                    );
                    let id = handle.id();
                    active_handles.push(Box::new(handle));
                    id
                })
            };
        }

        if config.enabled {
            let toasts: Vec<Toast> = if config.notifications {
                self.toasts
                    .iter()
                    .map(|(toast, key, _)| {
                        let mut out = toast.clone();
                        out.badge = key.as_deref().and_then(|k| badge_id!(k));
                        out
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let challenges: Vec<ChallengeIndicator> = if config.challenge_indicators {
                snap.active_challenges
                    .iter()
                    .map(|ach| {
                        let key = badge_key_for_ach(&ach.badge_name, false);
                        ChallengeIndicator {
                            id: ach.id,
                            title: ach.title.clone(),
                            badge: badge_id!(key.as_str()),
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let progress = if config.progress_indicators {
                snap.active_progress.as_ref().map(|ach| {
                    let key = badge_key_for_ach(&ach.badge_name, false);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let current = ach.measured_percent.clamp(0.0, 100.0).round() as u32;
                    ProgressIndicator {
                        id: ach.id,
                        title: ach.title.clone(),
                        current,
                        target: 100,
                        formatted: (!ach.measured_progress.is_empty())
                            .then(|| ach.measured_progress.clone()),
                        badge: badge_id!(key.as_str()),
                    }
                })
            } else {
                None
            };

            let leaderboards: Vec<LeaderboardTracker> = if config.leaderboard_trackers {
                snap.active_trackers
                    .iter()
                    .map(|tracker| LeaderboardTracker {
                        id: tracker.id,
                        title: format!("LB #{}", tracker.id),
                        value: tracker.display.clone(),
                    })
                    .collect()
            } else {
                Vec::new()
            };

            if !toasts.is_empty()
                || !challenges.is_empty()
                || progress.is_some()
                || !leaderboards.is_empty()
            {
                let area = if let Some(v) = video_rect {
                    let scale = ui.ctx().pixels_per_point().max(f32::EPSILON);
                    let mut rect = ui.max_rect();
                    #[allow(clippy::cast_precision_loss)]
                    {
                        rect.min.x = v.x as f32 / scale;
                        rect.min.y = v.y as f32 / scale;
                        rect.max.x = (v.x as f32 + v.width as f32) / scale;
                        rect.max.y = (v.y as f32 + v.height as f32) / scale;
                    }
                    rect
                } else {
                    ui.max_rect()
                };
                show_hud(
                    ui,
                    area,
                    &HudModel {
                        game_only,
                        toasts: &toasts,
                        challenges: &challenges,
                        progress: progress.as_ref(),
                        leaderboards: &leaderboards,
                    },
                );
            }
        }

        if self.drawer.open {
            let empty_state = if snap.connection == ConnectionState::Offline {
                Some(DrawerEmptyState::SignedOut)
            } else if snap.connection == ConnectionState::Disconnected {
                Some(DrawerEmptyState::OfflineError)
            } else if !self.game_active {
                Some(DrawerEmptyState::NoGameLoaded)
            } else if snap.game.is_none() {
                Some(DrawerEmptyState::Loading)
            } else if snap.achievements.is_empty() {
                Some(DrawerEmptyState::NoAchievements)
            } else {
                None
            };

            let header = snap.game.as_ref().map(|game| {
                let icon_key = format!("game-{}.png", game.badge_name);
                GameHeader {
                    title: game.title.clone(),
                    icon: badge_id!(icon_key.as_str()),
                    hash: (!game.hash.is_empty()).then(|| game.hash.clone()),
                    status: Some(if snap.hardcore_enabled {
                        "Hardcore".to_owned()
                    } else {
                        "Softcore".to_owned()
                    }),
                    hardcore: snap.hardcore_enabled,
                    ineligible_reason: self
                        .last_ineligible_reason
                        .clone()
                        .or_else(|| snap.eligibility.reason().map(str::to_owned)),
                    unlocked_count: snap.game_summary.num_unlocked_achievements,
                    total_count: snap.game_summary.num_core_achievements,
                    earned_points: snap.game_summary.points_unlocked,
                    total_points: snap.game_summary.points_core,
                    rich_presence: (config.rich_presence && !snap.rich_presence.is_empty())
                        .then(|| snap.rich_presence.clone()),
                }
            });

            let mut entries = Vec::new();
            for bucket in &snap.achievements {
                for ach in &bucket.achievements {
                    let unlocked = ach.unlocked != 0;
                    let unlocked_hardcore = (ach.unlocked & ACH_UNLOCKED_HARDCORE) != 0;
                    let is_unofficial = (ach.category & ACH_CATEGORY_UNOFFICIAL) != 0;
                    let group = if unlocked {
                        AchievementGroup::Unlocked
                    } else if is_unofficial {
                        AchievementGroup::Unofficial
                    } else if format!("{:?}", ach.achievement_type) == "Missable" {
                        AchievementGroup::Missable
                    } else if format!("{:?}", ach.state) == "Active" {
                        AchievementGroup::Active
                    } else {
                        AchievementGroup::Locked
                    };
                    let key = badge_key_for_ach(&ach.badge_name, !unlocked);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let progress = (!unlocked && ach.measured_percent > 0.0).then(|| {
                        (
                            ach.measured_percent.clamp(0.0, 100.0).round() as u32,
                            100u32,
                        )
                    });
                    let rarity_value = if unlocked_hardcore {
                        ach.rarity_hardcore
                    } else {
                        ach.rarity
                    };
                    let rarity = (rarity_value > 0.0).then(|| format!("{rarity_value:.1}% earned"));
                    entries.push(AchievementEntry {
                        id: ach.id,
                        title: ach.title.clone(),
                        description: ach.description.clone(),
                        points: ach.points,
                        group,
                        unlocked_hardcore: unlocked_hardcore
                            || (unlocked && (ach.unlocked & ACH_UNLOCKED_SOFTCORE) == 0),
                        badge: badge_id!(key.as_str()),
                        progress,
                        progress_label: (!ach.measured_progress.is_empty())
                            .then(|| ach.measured_progress.clone()),
                        rarity,
                    });
                }
            }

            let mut leaderboards = Vec::new();
            for bucket in &snap.leaderboards {
                for lb in &bucket.leaderboards {
                    let state_name = format!("{:?}", lb.state);
                    leaderboards.push(LeaderboardEntry {
                        id: lb.id,
                        title: lb.title.clone(),
                        description: lb.description.clone(),
                        active: matches!(state_name.as_str(), "Active" | "Tracking"),
                        best_score: None,
                        current_value: lb.tracker_value.clone(),
                    });
                }
            }

            let drawer_model = DrawerModel {
                empty_state,
                error_message: self.last_error.as_deref(),
                header: header.as_ref(),
                achievements: &entries,
                leaderboards: &leaderboards,
            };
            self.drawer.show(ui.ctx(), &drawer_model);
        }

        drop(active_handles);
    }

    fn snapshot(&self) -> AchievementsSnapshot {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// Shared eligibility policy for both synchronous launch checks and the
/// service owner thread (empty hosted-core allowlist per ADR-0006 Q19;
/// pre-approval release gate per ADR-0022 §5).
fn desktop_policy() -> EligibilityPolicy {
    EligibilityPolicy::new()
}

fn badge_key_for_ach(badge_name: &str, locked: bool) -> String {
    if locked {
        format!("ach-{badge_name}_lock.png")
    } else {
        format!("ach-{badge_name}.png")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_config() -> (tempfile::TempDir, ConfigFile) {
        let dir = tempfile::tempdir().unwrap();
        let cfg = ConfigFile::open(dir.path().join("config.toml")).unwrap();
        (dir, cfg)
    }

    #[test]
    fn sign_in_never_persists_or_logs_password_and_login_saves_token_only() {
        let (_dir, mut config) = temp_config();
        let mut ra = DesktopAchievements::offline_for_test();

        let secret_password = "super-secret-password-999".to_owned();
        let outcome = ra.apply_settings_edit(
            AchievementsSettingsEdit::SignIn {
                username: "alice".to_owned(),
                password: secret_password.clone(),
            },
            &mut config,
            false,
        );
        assert_eq!(outcome, EditOutcome::None);
        assert!(config.settings.retroachievements.token.is_empty());
        let logs = ra.drain_logs().join("\n");
        assert!(!logs.contains(&secret_password));
        assert!(logs.contains("alice"));

        let api_token = "tok_live_abcdef123456";
        let poll = ra.handle_event(
            AchievementEvent::LoggedIn {
                username: "alice".to_owned(),
                display_name: "Alice".to_owned(),
                token: api_token.to_owned(),
                score: 1200,
                score_softcore: 300,
            },
            &mut config,
            1.0,
        );
        assert!(poll.save_config);
        assert_eq!(config.settings.retroachievements.username, "alice");
        assert_eq!(config.settings.retroachievements.token, api_token);
        let logs = ra.drain_logs().join("\n");
        assert!(!logs.contains(api_token));
        let debug_cfg = format!("{:?}", config.settings.retroachievements);
        assert!(!debug_cfg.contains(api_token));
        assert!(!debug_cfg.contains(&secret_password));

        let sign_out =
            ra.apply_settings_edit(AchievementsSettingsEdit::SignOut, &mut config, false);
        assert_eq!(sign_out, EditOutcome::SaveConfig);
        assert!(config.settings.retroachievements.token.is_empty());
        assert!(config.settings.retroachievements.username.is_empty());
    }

    #[test]
    fn credential_redactor_strips_passwords_tokens_and_headers() {
        let raw = "POST password=my_pass&t=secret_tok&y=other_tok Authorization: Bearer xyz123 {\"Token\":\"json_tok\"}";
        let redacted = redact_ra_credentials(raw, &["literal_secret"]);
        for forbidden in ["my_pass", "secret_tok", "other_tok", "xyz123", "json_tok"] {
            assert!(
                !redacted.contains(forbidden),
                "leaked {forbidden} in {redacted}"
            );
        }
        assert!(redacted.contains("<redacted>"));
        let literal = redact_ra_credentials("err literal_secret ok", &["literal_secret"]);
        assert!(!literal.contains("literal_secret"));
        assert!(literal.contains("<redacted>"));
    }

    #[test]
    fn hardcore_eligibility_blockers_report_exact_reasons() {
        assert_eq!(
            evaluate_hardcore_launch_blockers(false, 0, false, false, false),
            None
        );
        assert!(
            evaluate_hardcore_launch_blockers(true, 0, false, false, false)
                .unwrap()
                .contains("Cheats")
        );
        assert!(
            evaluate_hardcore_launch_blockers(false, 2, false, false, false)
                .unwrap()
                .contains("Run-ahead")
        );
        assert!(
            evaluate_hardcore_launch_blockers(false, 0, true, false, false)
                .unwrap()
                .contains("Rewind")
        );
        assert!(
            evaluate_hardcore_launch_blockers(false, 0, false, true, false)
                .unwrap()
                .contains("debugger")
        );
        assert!(
            evaluate_hardcore_launch_blockers(false, 0, false, false, true)
                .unwrap()
                .contains("informed presentation")
        );
    }

    #[test]
    fn reset_required_and_stay_softcore_transitions() {
        let (_dir, mut config) = temp_config();
        let mut ra = DesktopAchievements::offline_for_test();
        ra.hardcore_active.store(true, Ordering::Release);

        let poll = ra.handle_event(AchievementEvent::ResetRequired, &mut config, 2.0);
        assert!(poll.changed);
        assert!(ra.reset_prompt.is_some());

        ra.stay_in_softcore();
        assert!(ra.reset_prompt.is_none());
        assert!(!ra.is_hardcore_active());

        let disable = ra.apply_settings_edit(
            AchievementsSettingsEdit::SetHardcore(false),
            &mut config,
            true,
        );
        assert_eq!(disable, EditOutcome::LeaveHardcore);
        assert!(!config.settings.retroachievements.hardcore);
    }

    #[test]
    fn pause_rate_limited_routes_notice_without_dropping_hardcore() {
        let mut ra = DesktopAchievements::offline_for_test();
        ra.hardcore_active.store(true, Ordering::Release);

        let message = ra.handle_pause_rate_limited(120, 60.0, true, 5.0);
        assert!(message.contains("120 frames"));
        assert!(
            ra.is_hardcore_active(),
            "pause lock must never drop Hardcore"
        );
        assert_eq!(ra.toasts.len(), 1);
        assert_eq!(ra.toasts[0].0.kind, ToastKind::Warning);
        assert!(ra.toasts[0].0.hardcore);
    }

    #[test]
    fn hud_event_dispatch_and_sidecar_path() {
        let (_dir, mut config) = temp_config();
        config.settings.retroachievements.notifications = true;
        let mut ra = DesktopAchievements::offline_for_test();

        let _ = ra.handle_event(
            AchievementEvent::IneligibleFallback {
                reason: "run-ahead active".to_owned(),
            },
            &mut config,
            1.0,
        );
        assert_eq!(
            ra.last_ineligible_reason.as_deref(),
            Some("run-ahead active")
        );
        assert_eq!(ra.toasts.len(), 1);
        assert_eq!(ra.toasts[0].0.kind, ToastKind::Warning);

        let _ = ra.handle_event(
            AchievementEvent::GameMastered {
                game_id: 42,
                hardcore: true,
            },
            &mut config,
            2.0,
        );
        assert_eq!(ra.toasts.len(), 2);
        assert_eq!(ra.toasts[1].0.kind, ToastKind::Mastery);
        assert!(ra.toasts[1].0.hardcore);

        let _ = ra.handle_event(
            AchievementEvent::LeaderboardSubmitted { leaderboard: None },
            &mut config,
            3.0,
        );
        assert_eq!(ra.toasts.len(), 3);
        assert_eq!(ra.toasts[2].0.kind, ToastKind::LeaderboardSubmitted);

        // Expire old toasts cleanly.
        let expired = ra.poll(&mut config, 10.0);
        assert!(expired.changed);
        assert!(ra.toasts.is_empty());

        assert_eq!(
            ra_sidecar_path(Path::new("/tmp/game.slot1.state")),
            PathBuf::from("/tmp/game.slot1.state.ra")
        );
    }

    #[test]
    fn ineligible_fallback_stays_quiet_when_user_chose_softcore() {
        let (_dir, mut config) = temp_config();
        config.settings.retroachievements.hardcore = false;
        config.settings.retroachievements.notifications = true;
        let mut ra = DesktopAchievements::offline_for_test();
        ra.hardcore_active.store(true, Ordering::Release);

        let _ = ra.handle_event(
            AchievementEvent::IneligibleFallback {
                reason: "pre-approval gate".to_owned(),
            },
            &mut config,
            1.0,
        );
        assert!(!ra.is_hardcore_active());
        assert!(
            ra.last_ineligible_reason.is_none(),
            "explicit Softcore must not show Ineligible status"
        );
        assert!(
            ra.toasts.is_empty(),
            "explicit Softcore must not show a Hardcore unavailable warning toast"
        );
    }

    #[test]
    fn hardcore_preference_only_locks_an_active_achievement_session() {
        let mut ra = DesktopAchievements::offline_for_test();
        ra.hardcore_active.store(true, Ordering::Release);
        assert!(ra.is_hardcore_active());
        assert!(!ra.game_has_hardcore());

        ra.game_active = true;
        assert!(ra.game_has_hardcore());
        ra.hardcore_active.store(false, Ordering::Release);
        assert!(!ra.game_has_hardcore());

        ra.unload_game();
        // The owner can publish the pre-game preference again after unload.
        ra.hardcore_active.store(true, Ordering::Release);
        assert!(!ra.game_has_hardcore());
    }

    #[test]
    fn unload_and_disabled_launch_clear_hardcore_active() {
        let (_dir, mut config) = temp_config();
        let mut ra = DesktopAchievements::offline_for_test();

        ra.hardcore_active.store(true, Ordering::Release);
        ra.unload_game();
        assert!(!ra.is_hardcore_active());

        ra.hardcore_active.store(true, Ordering::Release);
        config.settings.retroachievements.enabled = false;
        assert!(ra.launch_hook(&config.settings, None).is_none());
        assert!(!ra.prepare_launch(
            &config.settings,
            "game",
            false,
            false,
            false,
            None,
            Vec::new()
        ));
        assert!(!ra.is_hardcore_active());

        ra.hardcore_active.store(true, Ordering::Release);
        config.settings.retroachievements.enabled = true;
        assert!(ra.launch_hook(&config.settings, None).is_none());
        assert!(!ra.prepare_launch(
            &config.settings,
            "mld",
            false,
            false,
            false,
            None,
            Vec::new()
        ));
        assert!(!ra.is_hardcore_active());
    }

    #[test]
    fn badge_png_decodes_valid_image_and_rejects_oversized() {
        let mut valid_png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut valid_png, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[0xF5, 0xC4, 0x51, 0xFF]).unwrap();
        }
        let img = decode_badge_png(&valid_png).expect("valid 1x1 badge decodes");
        assert_eq!(img.size, [1, 1]);

        let mut huge = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut huge, MAX_BADGE_DIMENSION + 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let row = vec![0u8; (MAX_BADGE_DIMENSION as usize + 1) * 4];
            writer.write_image_data(&row).unwrap();
        }
        assert!(
            decode_badge_png(&huge).is_none(),
            "oversized badge must be rejected"
        );
    }

    #[test]
    fn game_only_obs_mode_suppresses_ra_overlays() {
        let (_dir, mut config) = temp_config();
        config.settings.retroachievements.enabled = true;
        config.settings.retroachievements.notifications = true;
        let mut ra = DesktopAchievements::offline_for_test();
        ra.drawer.open = true;
        let _ = ra.handle_event(
            AchievementEvent::GameMastered {
                game_id: 7,
                hardcore: true,
            },
            &mut config,
            1.0,
        );

        let mut bridge = top_ui::UiBridge::default();
        let input = top_ui::UiInput {
            size: [800, 600],
            scale: 1.0,
            time: 0.0,
            focused: true,
        };
        let mut frame = bridge.run(input, Vec::new(), |ui| {
            ra.draw_overlays(ui, None, &config.settings.retroachievements, true);
        });
        assert!(
            frame.meshes.is_empty(),
            "OBS Game-only mode must emit zero RA overlay meshes"
        );
        frame.textures.clear();
    }

    #[test]
    fn hosted_libretro_session_is_forced_softcore_under_q19_empty_allowlist() {
        let (_dir, mut config) = temp_config();
        config.settings.retroachievements.enabled = true;
        config.settings.retroachievements.hardcore = true;
        let mut ra = DesktopAchievements::offline_for_test();
        let rom = PathBuf::from("game.md");
        let enter_integrity = ra.prepare_launch(
            &config.settings,
            "hosted-key",
            false,
            false,
            false,
            Some(AchievementMedia::Hosted {
                core_name: "Genesis Plus GX",
                core_version: "1.7.4",
                system_name: "Sega - Mega Drive - Genesis",
                extension: "md",
                core_options: &[],
                rom_path: Some(&rom),
                rom_bytes: Some(b"synthetic-rom"),
                is_disc: false,
            }),
            Vec::new(),
        );
        assert!(!enter_integrity);
        assert!(!ra.is_hardcore_active());
        assert!(
            ra.last_ineligible_reason
                .as_deref()
                .is_some_and(|reason| reason.contains("Q19")),
            "expected Q19 refusal reason, got {:?}",
            ra.last_ineligible_reason
        );
    }

    #[test]
    fn a_launch_is_judged_from_the_entries_of_its_session() {
        let (_dir, mut config) = temp_config();
        config.settings.retroachievements.enabled = true;
        config.settings.retroachievements.hardcore = true;
        let mut ra = DesktopAchievements::offline_for_test();
        let mut reason = |entries| {
            let media = AchievementMedia::Cartridge {
                console: AchievementConsole::MegaDrive,
                bytes: b"synthetic-rom",
                path_hint: Some("game.md"),
                is_patched: false,
            };
            let hardcore = ra.prepare_launch(
                &config.settings,
                "game",
                false,
                false,
                false,
                Some(media),
                entries,
            );
            assert!(!hardcore);
            ra.last_ineligible_reason.clone().unwrap()
        };
        let altered = Entry {
            id: "md_strict_video".to_owned(),
            kind: top_host_api::wire::EntryKind::Option,
            class: top_host_api::EnhancementClass::MachineAltering,
            value: "on".to_owned(),
            default: false,
            digests: Vec::new(),
        };
        assert!(reason(vec![altered]).contains("machine-altering"));
        assert!(reason(Vec::new()).contains("allowlist"));
    }

    #[test]
    fn desktop_hosted_hook_captures_map_raw_fallback_and_ignores_unmapped() {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let in_flight = Arc::new(AtomicUsize::new(0));
        let mut hook = DesktopAchievementHook {
            cmd_tx,
            buf_pool: Arc::new(Mutex::new(Vec::new())),
            frames_in_flight: Arc::clone(&in_flight),
            hardcore: Arc::new(AtomicBool::new(false)),
            console: Some(AchievementConsole::MegaDrive),
            hosted: true,
        };

        // 1. SET_MEMORY_MAPS WRAM + huge unmapped ROM descriptor.
        let mut wram = vec![0u8; 0x1_0000];
        wram[0] = 0x42;
        wram[0x00ff] = 0x99;
        let rom = vec![0xaa; 0x10_0000];
        let map_view = top_libretro_host::HostedMemoryView {
            regions: vec![
                top_libretro_host::MemoryRegionView {
                    flags: 0,
                    offset: 0,
                    start: 0,
                    select: 0,
                    disconnect: 0,
                    len: rom.len(),
                    data: &rom,
                    addrspace: "ROM",
                },
                top_libretro_host::MemoryRegionView {
                    flags: 1 << 2,
                    offset: 0,
                    start: 0x00ff_0000,
                    select: 0,
                    disconnect: 0,
                    len: wram.len(),
                    data: &wram,
                    addrspace: "WRAM",
                },
            ],
            system_ram: &[],
            save_ram: &[],
        };
        hook.on_hosted_confirmed_frame(&map_view);
        assert_eq!(in_flight.load(Ordering::Acquire), 1);
        match cmd_rx.try_recv().expect("expected HostedFrame") {
            ServiceCommand::HostedFrame(memory) => {
                assert!(memory.is_mapped());
                assert_eq!(memory.total_size(), 0x02_0000);
                assert_eq!(memory.read_achievement_byte(0), Some(0x42));
                assert_eq!(memory.read_achievement_byte(0x00ff), Some(0x99));
            }
            _ => panic!("expected ServiceCommand::HostedFrame"),
        }

        // 2. Empty regions falls back to raw system_ram.
        in_flight.store(0, Ordering::Release);
        let raw_view = top_libretro_host::HostedMemoryView {
            regions: Vec::new(),
            system_ram: &wram,
            save_ram: &[],
        };
        hook.on_hosted_confirmed_frame(&raw_view);
        assert_eq!(in_flight.load(Ordering::Acquire), 1);
        match cmd_rx.try_recv().expect("expected fallback HostedFrame") {
            ServiceCommand::HostedFrame(memory) => {
                assert!(memory.is_mapped());
                assert_eq!(memory.read_achievement_byte(0), Some(0x42));
            }
            _ => panic!("expected ServiceCommand::HostedFrame"),
        }

        // 3. Empty/unmappable memory sends nothing and leaves in_flight unchanged.
        in_flight.store(0, Ordering::Release);
        hook.on_hosted_confirmed_frame(&top_libretro_host::HostedMemoryView::default());
        assert_eq!(in_flight.load(Ordering::Acquire), 0);
        assert!(cmd_rx.try_recv().is_err());

        // 4. on_confirmed_frame is a no-op when hosted == true.
        let stub = CapturedMemory {
            console: AchievementConsole::MegaDrive,
            bytes: vec![0x77; 0x2_0000],
        };
        hook.on_confirmed_frame(&stub);
        assert_eq!(in_flight.load(Ordering::Acquire), 0);
        assert!(cmd_rx.try_recv().is_err());
    }
}
