// SPDX-License-Identifier: MPL-2.0
//! High-level `RetroAchievements` service wrapping `top_rcheevos::RcClient`
//! with a dedicated blocking HTTP worker thread.
//!
//! # Threading model
//!
//! `top_rcheevos::RcClient` is intentionally thread-affine (`!Send`, `!Sync`).
//! [`AchievementsService`] keeps `RcClient` on its owning thread (typically
//! the emulation/core thread) and offloads all blocking HTTPS Connect API and
//! badge-image requests to a dedicated worker thread connected by `mpsc`
//! channels. Frame evaluation ([`AchievementsService::do_frame`]) therefore
//! never blocks on network I/O and never acquires an HTTP lock. UI threads read
//! state exclusively through [`SnapshotHandle`] (`Arc<RwLock<AchievementsSnapshot>>`).
//!
//! # Credential hygiene
//!
//! Passwords passed to [`AchievementsService::login_with_password`] are held
//! transiently in [`ZeroizingString`], wiped immediately after building the
//! login request, and wiped inside [`HttpRequest::drop`] once the worker
//! finishes sending the POST payload. Tokens are never logged and are never
//! retained inside [`AchievementsSnapshot`]; [`AchievementEvent::LoggedIn`]
//! emits the token once for `[retroachievements]` config persistence and
//! redacts it in [`core::fmt::Debug`].

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use top_content::ResidentDisc;
use top_host_api::achievements::{AchievementConsole, AchievementMemory};
use top_rcheevos::client::{
    AchievementGrouping, AchievementInfo, ClientEvent, LeaderboardGrouping, LeaderboardTrackerInfo,
    RcClient, ServerCallHandle, ServerRequest, ServerResponse, achievement_category,
};
use top_rcheevos::console::console_memory_regions;

use crate::badge::{BadgeCache, BadgeCacheConfig, BadgeFetchAction, BadgeFetchStatus};
use crate::error::AchievementsError;
use crate::events::{
    AccountSnapshot, AchievementEvent, AchievementsSnapshot, ConnectionState, SnapshotHandle,
};
use crate::media::{
    CartridgeMedia, hash_cartridge, hash_disc_path, hash_resident_disc,
    validate_content_for_achievements,
};
use crate::policy::{EligibilityDecision, EligibilityPolicy, EligibilityRequest};
use crate::secret::ZeroizingString;
use crate::transport::{HttpMethod, HttpRequest, HttpResponse, HttpTransport, UreqTransport};
use crate::{default_os_label, format_user_agent};

/// Default request timeout for Connect API and badge HTTP requests.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Default maximum Connect API response body size (8 MiB).
pub const DEFAULT_MAX_API_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;
/// Default maximum number of buffered frontend events before dropping oldest.
pub const DEFAULT_MAX_EVENT_QUEUE: usize = 256;

/// Configuration for [`AchievementsService`].
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// Optional custom API host (for mock servers or proxies). `None` uses
    /// `rcheevos`'s built-in `https://retroachievements.org`.
    pub api_host: Option<String>,
    /// Numeric TopEmu version string placed in `User-Agent` (ADR-0022 §3.1).
    pub app_version: String,
    /// OS label placed inside parentheses in `User-Agent` (ADR-0022 §3.1).
    pub os_label: String,
    /// Optional on-disk badge cache configuration.
    pub badge_cache: Option<BadgeCacheConfig>,
    /// Allow plain `http://` URLs (must stay `false` in production).
    pub allow_insecure_http: bool,
    /// Eligibility allowlist policy for Hardcore / Softcore evaluation.
    pub policy: EligibilityPolicy,
    /// Blocking timeout per HTTP request on the worker thread.
    pub request_timeout: Duration,
    /// Maximum Connect API response body size accepted by the worker.
    pub max_api_response_bytes: u64,
    /// Maximum queued [`AchievementEvent`] items before oldest is dropped.
    pub max_event_queue: usize,
}

impl ServiceConfig {
    /// Creates a production-default configuration for `app_version`.
    #[must_use]
    pub fn new(app_version: impl Into<String>) -> Self {
        Self {
            api_host: None,
            app_version: app_version.into(),
            os_label: default_os_label().to_owned(),
            badge_cache: None,
            allow_insecure_http: false,
            policy: EligibilityPolicy::new(),
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            max_api_response_bytes: DEFAULT_MAX_API_RESPONSE_BYTES,
            max_event_queue: DEFAULT_MAX_EVENT_QUEUE,
        }
    }
}

struct RegionBuffer {
    start: u32,
    data: Vec<u8>,
}

struct MemorySnapshot {
    console_id: Option<u32>,
    regions: Vec<RegionBuffer>,
}

impl MemorySnapshot {
    const fn new() -> Self {
        Self {
            console_id: None,
            regions: Vec::new(),
        }
    }

    fn capture(&mut self, memory: &dyn AchievementMemory) {
        let Some(console) = memory.achievement_console() else {
            self.console_id = None;
            return;
        };
        let console_id = console.console_id();
        if self.console_id != Some(console_id) {
            let defs = console_memory_regions(console_id);
            self.regions.clear();
            for def in defs {
                let len = def
                    .end_address
                    .saturating_sub(def.start_address)
                    .saturating_add(1);
                let size = usize::try_from(len).unwrap_or(0);
                self.regions.push(RegionBuffer {
                    start: def.start_address,
                    data: vec![0u8; size],
                });
            }
            self.console_id = Some(console_id);
        }

        for region in &mut self.regions {
            region.data.fill(0);
            let mut offset = 0usize;
            while offset < region.data.len() {
                let Ok(offset_u32) = u32::try_from(offset) else {
                    break;
                };
                let Some(addr) = region.start.checked_add(offset_u32) else {
                    break;
                };
                let read = memory.read_achievement_memory(addr, &mut region.data[offset..]);
                if read == 0 {
                    break;
                }
                offset = offset.saturating_add(read).min(region.data.len());
            }
        }
    }

    fn read(&self, address: u32, out: &mut [u8]) -> u32 {
        if self.console_id.is_none() || out.is_empty() {
            return 0;
        }
        let mut copied = 0usize;
        let mut cur_addr = address;
        while copied < out.len() {
            let mut matched = false;
            for region in &self.regions {
                let Some(rel_u32) = cur_addr.checked_sub(region.start) else {
                    continue;
                };
                let Ok(rel) = usize::try_from(rel_u32) else {
                    continue;
                };
                if rel >= region.data.len() {
                    continue;
                }
                let avail = region.data.len() - rel;
                let n = (out.len() - copied).min(avail);
                out[copied..copied + n].copy_from_slice(&region.data[rel..rel + n]);
                copied += n;
                matched = true;
                let Ok(step) = u32::try_from(n) else {
                    return u32::try_from(copied).unwrap_or(u32::MAX);
                };
                match cur_addr.checked_add(step) {
                    Some(next) => cur_addr = next,
                    None => return u32::try_from(copied).unwrap_or(u32::MAX),
                }
                break;
            }
            if !matched {
                break;
            }
        }
        u32::try_from(copied).unwrap_or(u32::MAX)
    }
}

enum WorkerJob {
    ApiCall { call_id: u64, request: HttpRequest },
    BadgeFetch { key: String, request: HttpRequest },
    Shutdown,
}

enum WorkerReply {
    ApiCallDone {
        call_id: u64,
        response: HttpResponse,
    },
    BadgeFetchDone {
        key: String,
        result: Result<Vec<u8>, String>,
    },
}

struct HttpWorker {
    job_tx: Option<Sender<WorkerJob>>,
    reply_rx: Receiver<WorkerReply>,
    join: Option<JoinHandle<()>>,
}

impl HttpWorker {
    fn spawn(transport: Arc<dyn HttpTransport>) -> Result<Self, AchievementsError> {
        let (job_tx, job_rx) = mpsc::channel::<WorkerJob>();
        let (reply_tx, reply_rx) = mpsc::channel::<WorkerReply>();
        let join = thread::Builder::new()
            .name("top-achievements-http".to_owned())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    match job {
                        WorkerJob::ApiCall { call_id, request } => {
                            let response = transport.execute(request);
                            if reply_tx
                                .send(WorkerReply::ApiCallDone { call_id, response })
                                .is_err()
                            {
                                break;
                            }
                        }
                        WorkerJob::BadgeFetch { key, request } => {
                            let response = transport.execute(request);
                            let result = if (200..300).contains(&response.status_code) {
                                Ok(response.body)
                            } else {
                                Err(format!("badge HTTP status {}", response.status_code))
                            };
                            if reply_tx
                                .send(WorkerReply::BadgeFetchDone { key, result })
                                .is_err()
                            {
                                break;
                            }
                        }
                        WorkerJob::Shutdown => break,
                    }
                }
            })
            .map_err(|err| {
                AchievementsError::Transport(format!("failed to spawn HTTP worker: {err}"))
            })?;
        Ok(Self {
            job_tx: Some(job_tx),
            reply_rx,
            join: Some(join),
        })
    }

    fn send(&self, job: WorkerJob) -> Result<(), AchievementsError> {
        let Some(tx) = self.job_tx.as_ref() else {
            return Err(AchievementsError::WorkerDisconnected);
        };
        tx.send(job)
            .map_err(|_| AchievementsError::WorkerDisconnected)
    }

    fn try_recv(&self) -> Result<WorkerReply, TryRecvError> {
        self.reply_rx.try_recv()
    }

    fn recv_timeout(&self, timeout: Duration) -> Result<WorkerReply, mpsc::RecvTimeoutError> {
        self.reply_rx.recv_timeout(timeout)
    }
}

impl Drop for HttpWorker {
    fn drop(&mut self) {
        if let Some(tx) = self.job_tx.take() {
            let _ = tx.send(WorkerJob::Shutdown);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

enum PendingOutcome {
    Login(Result<(), String>),
    LoadGame(Result<(), String>),
    ChangeMedia(Result<(), String>),
}

struct EventQueueState {
    events: VecDeque<AchievementEvent>,
    max_events: usize,
    connection: ConnectionState,
    active_challenges: Vec<AchievementInfo>,
    active_progress: Option<AchievementInfo>,
    active_trackers: Vec<LeaderboardTrackerInfo>,
}

impl EventQueueState {
    fn new(max_events: usize) -> Self {
        Self {
            events: VecDeque::new(),
            max_events: max_events.max(1),
            connection: ConnectionState::Offline,
            active_challenges: Vec::new(),
            active_progress: None,
            active_trackers: Vec::new(),
        }
    }

    fn push(&mut self, event: AchievementEvent) {
        match &event {
            AchievementEvent::ChallengeIndicatorShow { achievement } => {
                self.active_challenges.retain(|a| a.id != achievement.id);
                self.active_challenges.push((**achievement).clone());
            }
            AchievementEvent::ChallengeIndicatorHide { achievement_id } => {
                self.active_challenges.retain(|a| a.id != *achievement_id);
            }
            AchievementEvent::ProgressIndicatorShow { achievement }
            | AchievementEvent::ProgressIndicatorUpdate { achievement } => {
                self.active_progress = Some((**achievement).clone());
            }
            AchievementEvent::ProgressIndicatorHide => {
                self.active_progress = None;
            }
            AchievementEvent::TrackerShow { tracker }
            | AchievementEvent::TrackerUpdate { tracker } => {
                if let Some(existing) = self.active_trackers.iter_mut().find(|t| t.id == tracker.id)
                {
                    existing.display.clone_from(&tracker.display);
                } else {
                    self.active_trackers.push(tracker.clone());
                }
            }
            AchievementEvent::TrackerHide { tracker_id } => {
                self.active_trackers.retain(|t| t.id != *tracker_id);
            }
            AchievementEvent::Disconnected => {
                self.connection = ConnectionState::Disconnected;
            }
            AchievementEvent::Reconnected => {
                self.connection = ConnectionState::Online;
            }
            AchievementEvent::LoggedOut => {
                self.connection = ConnectionState::Offline;
                self.active_challenges.clear();
                self.active_progress = None;
                self.active_trackers.clear();
            }
            AchievementEvent::GameUnloaded | AchievementEvent::ResetRequired => {
                self.active_challenges.clear();
                self.active_progress = None;
                self.active_trackers.clear();
            }
            AchievementEvent::LoggedIn { .. }
            | AchievementEvent::LoginFailed { .. }
            | AchievementEvent::GameLoaded { .. }
            | AchievementEvent::GameLoadFailed { .. }
            | AchievementEvent::AchievementUnlocked { .. }
            | AchievementEvent::GameMastered { .. }
            | AchievementEvent::SubsetCompleted { .. }
            | AchievementEvent::LeaderboardStarted { .. }
            | AchievementEvent::LeaderboardFailed { .. }
            | AchievementEvent::LeaderboardSubmitted { .. }
            | AchievementEvent::LeaderboardScoreboard { .. }
            | AchievementEvent::ServerError { .. }
            | AchievementEvent::IneligibleFallback { .. }
            | AchievementEvent::BadgeReady { .. }
            | AchievementEvent::BadgeFailed { .. } => {}
        }

        if self.events.len() >= self.max_events {
            let _ = self.events.pop_front();
        }
        self.events.push_back(event);
    }

    fn drain(&mut self) -> Vec<AchievementEvent> {
        self.events.drain(..).collect()
    }
}

/// High-level safe-Rust `RetroAchievements` host service.
///
/// Wraps [`RcClient`] on the owning thread while executing all Connect API and
/// badge HTTP requests asynchronously on a dedicated background worker thread.
pub struct AchievementsService {
    client: RcClient,
    worker: HttpWorker,
    user_agent: String,
    allow_insecure_http: bool,
    policy: EligibilityPolicy,
    eligibility: EligibilityDecision,
    badge_cache: Option<BadgeCache>,
    memory_snapshot: Rc<RefCell<MemorySnapshot>>,
    pending_calls: Rc<RefCell<BTreeMap<u64, ServerCallHandle>>>,
    pending_outcomes: Rc<RefCell<VecDeque<PendingOutcome>>>,
    event_state: Rc<RefCell<EventQueueState>>,
    hardcore_flag: Rc<Cell<bool>>,
    current_game_id: Rc<Cell<u32>>,
    snapshot: SnapshotHandle,
}

impl AchievementsService {
    /// Creates a new [`AchievementsService`] using the production `ureq 3.x`
    /// HTTPS transport.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if the badge cache directory cannot be
    /// initialized, the `rcheevos` client fails to allocate, the API host is
    /// invalid, or the worker thread cannot be spawned.
    pub fn new(config: ServiceConfig) -> Result<Self, AchievementsError> {
        let transport: Arc<dyn HttpTransport> = Arc::new(UreqTransport::new(
            config.allow_insecure_http,
            config.request_timeout,
        ));
        Self::with_transport(config, transport)
    }

    /// Creates a new [`AchievementsService`] backed by an injectable
    /// [`HttpTransport`] (for offline unit tests).
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if the badge cache directory cannot be
    /// initialized, the `rcheevos` client fails to allocate, the API host is
    /// invalid, or the worker thread cannot be spawned.
    pub fn with_transport(
        config: ServiceConfig,
        transport: Arc<dyn HttpTransport>,
    ) -> Result<Self, AchievementsError> {
        let badge_cache = match config.badge_cache {
            Some(cache_cfg) => Some(BadgeCache::new(cache_cfg)?),
            None => None,
        };

        let worker = HttpWorker::spawn(transport)?;
        let job_tx = worker
            .job_tx
            .clone()
            .ok_or(AchievementsError::WorkerDisconnected)?;

        let memory_snapshot = Rc::new(RefCell::new(MemorySnapshot::new()));
        let mem_reader = Rc::clone(&memory_snapshot);

        let pending_calls: Rc<RefCell<BTreeMap<u64, ServerCallHandle>>> =
            Rc::new(RefCell::new(BTreeMap::new()));
        let calls_sink = Rc::clone(&pending_calls);
        let next_call_id = Rc::new(Cell::new(1u64));
        let user_agent_slot = Rc::new(RefCell::new(String::new()));
        let ua_reader = Rc::clone(&user_agent_slot);
        let max_api_bytes = config.max_api_response_bytes;

        let mut client = RcClient::new(
            move |addr, buf| mem_reader.borrow().read(addr, buf),
            move |req: ServerRequest, handle: ServerCallHandle| {
                let call_id = next_call_id.get();
                next_call_id.set(call_id.wrapping_add(1).max(1));

                let body = req.post_data.map(String::into_bytes);
                let method = if body.is_some() {
                    HttpMethod::Post
                } else {
                    HttpMethod::Get
                };
                let user_agent = ua_reader.borrow().clone();
                let http_req = HttpRequest {
                    url: req.url,
                    method,
                    body,
                    content_type: req.content_type,
                    user_agent,
                    max_response_bytes: max_api_bytes,
                };
                calls_sink.borrow_mut().insert(call_id, handle);
                if job_tx
                    .send(WorkerJob::ApiCall {
                        call_id,
                        request: http_req,
                    })
                    .is_err()
                {
                    let _ = calls_sink.borrow_mut().remove(&call_id);
                }
            },
        )?;

        client.set_allow_background_memory_reads(false);
        if let Some(host) = config.api_host.as_deref() {
            client.set_host(host)?;
        }

        let user_agent = format_user_agent(
            &config.app_version,
            &config.os_label,
            &client.user_agent_clause(),
        );
        user_agent_slot.borrow_mut().clone_from(&user_agent);

        let event_state = Rc::new(RefCell::new(EventQueueState::new(config.max_event_queue)));
        let events_sink = Rc::clone(&event_state);
        let hardcore_flag = Rc::new(Cell::new(client.get_hardcore_enabled()));
        let hardcore_reader = Rc::clone(&hardcore_flag);
        let current_game_id = Rc::new(Cell::new(0u32));
        let game_id_reader = Rc::clone(&current_game_id);

        client.set_event_handler(move |ev| {
            if let Some(mapped) = map_client_event(ev, hardcore_reader.get(), game_id_reader.get())
            {
                events_sink.borrow_mut().push(mapped);
            }
        });

        let snapshot = Arc::new(RwLock::new(AchievementsSnapshot::initial(
            user_agent.clone(),
        )));
        let mut service = Self {
            client,
            worker,
            user_agent,
            allow_insecure_http: config.allow_insecure_http,
            policy: config.policy,
            eligibility: EligibilityDecision::SoftcoreOnly {
                reason: "no game loaded".to_owned(),
            },
            badge_cache,
            memory_snapshot,
            pending_calls,
            pending_outcomes: Rc::new(RefCell::new(VecDeque::new())),
            event_state,
            hardcore_flag,
            current_game_id,
            snapshot,
        };
        service.refresh_snapshot();
        Ok(service)
    }

    /// Returns the canonical `TopEmu/<version> (<os>) <rc_client_clause>`
    /// `User-Agent` sent with every request.
    #[must_use]
    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    /// Returns a clone of the thread-safe [`SnapshotHandle`] for UI threads.
    #[must_use]
    pub fn snapshot_handle(&self) -> SnapshotHandle {
        Arc::clone(&self.snapshot)
    }

    /// Returns a cloned copy of the latest [`AchievementsSnapshot`].
    #[must_use]
    pub fn snapshot(&self) -> AchievementsSnapshot {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Drains all queued [`AchievementEvent`] values in FIFO order.
    pub fn drain_events(&mut self) -> Vec<AchievementEvent> {
        self.event_state.borrow_mut().drain()
    }

    /// Returns the currently logged-in account summary (without any token).
    #[must_use]
    pub fn current_user(&self) -> Option<AccountSnapshot> {
        self.client.get_user_info().map(|user| AccountSnapshot {
            username: user.username,
            display_name: user.display_name,
            score_hardcore: user.score,
            score_softcore: user.score_softcore,
            avatar_url: user.avatar_url,
            unread_messages: user.num_unread_messages,
        })
    }

    /// Initiates login with username and password.
    ///
    /// The password is held transiently in a [`ZeroizingString`], wiped
    /// immediately after constructing the HTTP request, and never retained,
    /// persisted, or logged.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if `username` or `password` is empty or
    /// rejected by `rcheevos`.
    pub fn login_with_password(
        &mut self,
        username: &str,
        password: &str,
    ) -> Result<(), AchievementsError> {
        if username.is_empty() {
            return Err(AchievementsError::InvalidArgument(
                "username must not be empty".to_owned(),
            ));
        }
        if password.is_empty() {
            return Err(AchievementsError::InvalidArgument(
                "password must not be empty".to_owned(),
            ));
        }

        let mut secret = ZeroizingString::from_str_copy(password);
        let outcomes = Rc::clone(&self.pending_outcomes);
        self.event_state.borrow_mut().connection = ConnectionState::Connecting;

        let result = self
            .client
            .login_with_password(username, secret.as_str(), move |res| {
                outcomes
                    .borrow_mut()
                    .push_back(PendingOutcome::Login(res.map_err(|err| err.to_string())));
            });
        secret.wipe();
        drop(secret);

        let _handle = result?;
        self.process_outcomes();
        self.refresh_snapshot();
        Ok(())
    }

    /// Initiates login with username and API token.
    ///
    /// Tokens are never logged and never retained in [`AchievementsSnapshot`].
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if `username` or `token` is empty or
    /// rejected by `rcheevos`.
    pub fn login_with_token(
        &mut self,
        username: &str,
        token: &str,
    ) -> Result<(), AchievementsError> {
        if username.is_empty() {
            return Err(AchievementsError::InvalidArgument(
                "username must not be empty".to_owned(),
            ));
        }
        if token.is_empty() {
            return Err(AchievementsError::InvalidArgument(
                "token must not be empty".to_owned(),
            ));
        }

        let outcomes = Rc::clone(&self.pending_outcomes);
        self.event_state.borrow_mut().connection = ConnectionState::Connecting;
        let _handle = self.client.login_with_token(username, token, move |res| {
            outcomes
                .borrow_mut()
                .push_back(PendingOutcome::Login(res.map_err(|err| err.to_string())));
        })?;
        self.process_outcomes();
        self.refresh_snapshot();
        Ok(())
    }

    /// Logs out the active user and clears local game/account state.
    pub fn logout(&mut self) {
        self.client.logout();
        self.current_game_id.set(0);
        self.pending_calls.borrow_mut().clear();
        self.event_state
            .borrow_mut()
            .push(AchievementEvent::LoggedOut);
        self.refresh_snapshot();
    }

    /// Evaluates eligibility, hashes resolved cartridge bytes, and begins
    /// loading the matching achievement set.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::UnsupportedConsole`] if `request.console`
    /// is `None`, [`AchievementsError::VirtualContentRefused`] for unhashed
    /// virtual entries, [`AchievementsError::Ineligible`] if disabled by
    /// policy, or hashing/client errors.
    pub fn load_cartridge(
        &mut self,
        request: &EligibilityRequest<'_>,
        media: &CartridgeMedia<'_>,
    ) -> Result<String, AchievementsError> {
        let console = self.prepare_load(request)?;
        let hash = hash_cartridge(console, media)?;
        self.begin_load_hash(&hash)?;
        Ok(hash)
    }

    /// Evaluates eligibility, hashes an already-imported [`ResidentDisc`] via
    /// `top-content`'s unified CUE/BIN and CHD reader, and begins loading the
    /// matching achievement set.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if unsupported, ineligible, or hashing
    /// fails.
    pub fn load_disc(
        &mut self,
        request: &EligibilityRequest<'_>,
        disc: &ResidentDisc,
    ) -> Result<String, AchievementsError> {
        let console = self.prepare_load(request)?;
        let hash = hash_resident_disc(console, disc)?;
        self.begin_load_hash(&hash)?;
        Ok(hash)
    }

    /// Evaluates eligibility, streams a CUE/BIN, cooked ISO, or CHD file via
    /// `top-content`, hashes it, and begins loading the matching achievement
    /// set.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if unsupported, ineligible, or disc
    /// import/hashing fails.
    pub fn load_disc_path(
        &mut self,
        request: &EligibilityRequest<'_>,
        path: &Path,
    ) -> Result<String, AchievementsError> {
        let console = self.prepare_load(request)?;
        let (hash, _identity) = hash_disc_path(console, path)?;
        self.begin_load_hash(&hash)?;
        Ok(hash)
    }

    /// Switches the active disc in a multi-disc game using an imported
    /// [`ResidentDisc`].
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if hashing or `change_media` fails.
    pub fn change_media_disc(
        &mut self,
        console: AchievementConsole,
        disc: &ResidentDisc,
    ) -> Result<String, AchievementsError> {
        let hash = hash_resident_disc(console, disc)?;
        self.begin_change_media_hash(&hash)?;
        Ok(hash)
    }

    /// Switches the active disc in a multi-disc game by streaming a CUE/BIN,
    /// ISO, or CHD path through `top-content`.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if disc import, hashing, or
    /// `change_media` fails.
    pub fn change_media_path(
        &mut self,
        console: AchievementConsole,
        path: &Path,
    ) -> Result<String, AchievementsError> {
        let (hash, _identity) = hash_disc_path(console, path)?;
        self.begin_change_media_hash(&hash)?;
        Ok(hash)
    }

    /// Switches the active media in a multi-disc/multi-media game from resolved
    /// cartridge bytes.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError`] if hashing or `change_media` fails.
    pub fn change_media_cartridge(
        &mut self,
        console: AchievementConsole,
        media: &CartridgeMedia<'_>,
    ) -> Result<String, AchievementsError> {
        let hash = hash_cartridge(console, media)?;
        self.begin_change_media_hash(&hash)?;
        Ok(hash)
    }

    /// Unloads the active game and clears active overlays.
    pub fn unload_game(&mut self) {
        self.client.unload_game();
        self.current_game_id.set(0);
        self.event_state
            .borrow_mut()
            .push(AchievementEvent::GameUnloaded);
        self.refresh_snapshot();
    }

    /// Evaluates achievements, leaderboards, and rich presence for the current
    /// confirmed frame cut.
    ///
    /// Never holds any HTTP lock and never blocks on the network worker.
    pub fn do_frame(&mut self, memory: &dyn AchievementMemory) {
        self.poll_worker();
        if memory.achievement_console().is_none() {
            return;
        }
        {
            self.memory_snapshot.borrow_mut().capture(memory);
        }
        self.client.do_frame();
        self.process_outcomes();
        self.refresh_snapshot();
    }

    /// Drives background `rcheevos` queues while emulation is paused.
    pub fn idle(&mut self) {
        self.poll_worker();
        self.client.idle();
        self.process_outcomes();
        self.refresh_snapshot();
    }

    /// Non-blockingly drains all completed replies from the HTTP worker thread
    /// and delivers them to `RcClient` or [`BadgeCache`].
    ///
    /// Returns the number of replies processed.
    pub fn poll_worker(&mut self) -> usize {
        let mut count = 0usize;
        loop {
            match self.worker.try_recv() {
                Ok(reply) => {
                    self.handle_worker_reply(reply);
                    count += 1;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if count > 0 {
            self.process_outcomes();
            self.refresh_snapshot();
        }
        count
    }

    /// Waits up to `timeout` for one reply from the HTTP worker thread and
    /// processes it (intended for deterministic offline tests).
    pub fn poll_blocking_once(&mut self, timeout: Duration) -> bool {
        let Ok(reply) = self.worker.recv_timeout(timeout) else {
            return false;
        };
        self.handle_worker_reply(reply);
        self.process_outcomes();
        self.refresh_snapshot();
        true
    }

    /// Resets `rcheevos` runtime state after a system reset or cold boot.
    pub fn reset(&mut self) {
        self.client.reset();
        self.refresh_snapshot();
    }

    /// Queries Hardcore pause throttling (`rc_client_can_pause`).
    ///
    /// # Errors
    ///
    /// Returns `Err(frames_remaining)` when Hardcore rate limiting denies
    /// pausing until more frames have been processed.
    pub fn can_pause(&mut self) -> Result<(), u32> {
        self.client.can_pause()
    }

    /// Enables or disables Hardcore mode.
    ///
    /// Enabling Hardcore while a game is loaded triggers `RC_CLIENT_EVENT_RESET`
    /// and emits [`AchievementEvent::ResetRequired`].
    pub fn set_hardcore(&mut self, enabled: bool) {
        let effective = enabled && self.eligibility.hardcore_allowed();
        if enabled && !effective {
            let reason = self.eligibility.reason().map(str::to_owned);
            if let Some(reason) = reason {
                self.event_state
                    .borrow_mut()
                    .push(AchievementEvent::IneligibleFallback { reason });
            }
        }
        self.hardcore_flag.set(effective);
        self.client.set_hardcore_enabled(effective);
        self.refresh_snapshot();
    }

    /// Forces Hardcore mode directly on `RcClient` (without requiring a game to
    /// be pre-approved yet) so pre-game preferences and reset transitions stay
    /// accurate. Prefer [`Self::set_hardcore`] when a game is active.
    pub fn set_hardcore_preference(&mut self, enabled: bool) {
        self.hardcore_flag.set(enabled);
        self.client.set_hardcore_enabled(enabled);
        self.refresh_snapshot();
    }

    /// Returns whether Hardcore mode is currently enabled on `RcClient`.
    #[must_use]
    pub fn hardcore_enabled(&self) -> bool {
        self.client.get_hardcore_enabled()
    }

    /// Enables or disables unofficial achievements (evaluated at game load).
    pub fn set_unofficial(&mut self, enabled: bool) {
        self.client.set_unofficial_enabled(enabled);
        self.refresh_snapshot();
    }

    /// Returns whether unofficial achievements are enabled.
    #[must_use]
    pub fn unofficial_enabled(&self) -> bool {
        self.client.get_unofficial_enabled()
    }

    /// Enables or disables encore mode (evaluated at game load).
    pub fn set_encore(&mut self, enabled: bool) {
        self.client.set_encore_mode_enabled(enabled);
        self.refresh_snapshot();
    }

    /// Returns whether encore mode is enabled.
    #[must_use]
    pub fn encore_enabled(&self) -> bool {
        self.client.get_encore_mode_enabled()
    }

    /// Enables or disables spectator mode.
    pub fn set_spectator(&mut self, enabled: bool) {
        self.client.set_spectator_mode_enabled(enabled);
        self.refresh_snapshot();
    }

    /// Returns whether spectator mode is enabled.
    #[must_use]
    pub fn spectator_enabled(&self) -> bool {
        self.client.get_spectator_mode_enabled()
    }

    /// Serializes Softcore runtime progress for embedding in save states.
    ///
    /// Always returns `None` when Hardcore mode is active (ADR-0022 §5).
    #[must_use]
    pub fn serialize_progress(&mut self) -> Option<Vec<u8>> {
        if self.client.get_hardcore_enabled() {
            return None;
        }
        self.client.serialize_progress().ok()
    }

    /// Restores Softcore runtime progress from bytes previously produced by
    /// [`Self::serialize_progress`].
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::HardcoreRestricted`] when Hardcore mode is
    /// active, or [`AchievementsError::Client`] if `bytes` are rejected by
    /// `rcheevos`.
    pub fn deserialize_progress(&mut self, bytes: &[u8]) -> Result<(), AchievementsError> {
        if self.client.get_hardcore_enabled() {
            return Err(AchievementsError::HardcoreRestricted(
                "progress deserialization is allowed only in Softcore mode".to_owned(),
            ));
        }
        self.client.deserialize_progress(bytes)?;
        Ok(())
    }

    /// Requests an asynchronous badge image download into the configured
    /// [`BadgeCache`], deduplicating concurrent requests for the same `key`.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::BadgeCache`] if the key or URL fails
    /// validation, or [`AchievementsError::WorkerDisconnected`] if the worker
    /// exited.
    pub fn request_badge(
        &mut self,
        key: &str,
        url: &str,
    ) -> Result<BadgeFetchStatus, AchievementsError> {
        let Some(cache) = self.badge_cache.as_mut() else {
            return Ok(BadgeFetchStatus::CacheDisabled);
        };
        let action = cache.begin_fetch(key, url, self.allow_insecure_http);
        match action {
            BadgeFetchAction::Cached(path) => Ok(BadgeFetchStatus::Cached(path)),
            BadgeFetchAction::AlreadyInFlight => Ok(BadgeFetchStatus::AlreadyInFlight),
            BadgeFetchAction::Rejected(reason) => Err(AchievementsError::BadgeCache(reason)),
            BadgeFetchAction::Fetch {
                key,
                url,
                destination: _,
            } => {
                let max_bytes = cache.max_bytes_per_badge();
                let request = HttpRequest {
                    url,
                    method: HttpMethod::Get,
                    body: None,
                    content_type: None,
                    user_agent: self.user_agent.clone(),
                    max_response_bytes: max_bytes,
                };
                if let Err(err) = self.worker.send(WorkerJob::BadgeFetch {
                    key: key.clone(),
                    request,
                }) {
                    if let Some(cache) = self.badge_cache.as_mut() {
                        cache.fail_fetch(&key);
                    }
                    return Err(err);
                }
                Ok(BadgeFetchStatus::Queued)
            }
        }
    }

    fn prepare_load(
        &mut self,
        request: &EligibilityRequest<'_>,
    ) -> Result<AchievementConsole, AchievementsError> {
        let Some(console) = request.console else {
            self.eligibility = EligibilityDecision::Disabled {
                reason: "system has no supported RetroAchievements console ID".to_owned(),
            };
            self.refresh_snapshot();
            return Err(AchievementsError::UnsupportedConsole);
        };

        validate_content_for_achievements(request.content)?;

        let decision = self.policy.evaluate(request);
        match &decision {
            EligibilityDecision::Disabled { reason } => {
                let msg = reason.clone();
                self.eligibility = decision;
                self.event_state
                    .borrow_mut()
                    .push(AchievementEvent::IneligibleFallback {
                        reason: msg.clone(),
                    });
                self.refresh_snapshot();
                return Err(AchievementsError::Ineligible(msg));
            }
            EligibilityDecision::SoftcoreOnly { reason } => {
                let msg = reason.clone();
                self.hardcore_flag.set(false);
                self.client.set_hardcore_enabled(false);
                self.event_state
                    .borrow_mut()
                    .push(AchievementEvent::IneligibleFallback { reason: msg });
            }
            EligibilityDecision::HardcoreAllowed => {
                // Intentionally do not auto-enable Hardcore after a prior
                // SoftcoreOnly fallback; the frontend re-enables it explicitly
                // via `set_hardcore(true)` so `RC_CLIENT_EVENT_RESET` and a
                // cold boot occur per ADR-0022 §5.
            }
        }
        self.eligibility = decision;
        Ok(console)
    }

    fn begin_load_hash(&mut self, hash: &str) -> Result<(), AchievementsError> {
        let outcomes = Rc::clone(&self.pending_outcomes);
        let _handle = self.client.begin_load_game(hash, move |res| {
            outcomes
                .borrow_mut()
                .push_back(PendingOutcome::LoadGame(res.map_err(|err| err.to_string())));
        })?;
        self.process_outcomes();
        self.refresh_snapshot();
        Ok(())
    }

    fn begin_change_media_hash(&mut self, hash: &str) -> Result<(), AchievementsError> {
        let outcomes = Rc::clone(&self.pending_outcomes);
        let _handle = self.client.begin_change_media(hash, move |res| {
            outcomes.borrow_mut().push_back(PendingOutcome::ChangeMedia(
                res.map_err(|err| err.to_string()),
            ));
        })?;
        self.process_outcomes();
        self.refresh_snapshot();
        Ok(())
    }

    fn handle_worker_reply(&mut self, reply: WorkerReply) {
        match reply {
            WorkerReply::ApiCallDone { call_id, response } => {
                let handle = self.pending_calls.borrow_mut().remove(&call_id);
                if let Some(handle) = handle {
                    let rc_resp = ServerResponse::with_status(response.status_code, response.body);
                    // `pending_calls` borrow is already dropped so synchronous
                    // follow-up requests inside `complete_server_call` cannot
                    // trigger a RefCell borrow panic.
                    let _ = self.client.complete_server_call(handle, &rc_resp);
                }
            }
            WorkerReply::BadgeFetchDone { key, result } => {
                let Some(cache) = self.badge_cache.as_mut() else {
                    return;
                };
                match result {
                    Ok(bytes) => match cache.finish_fetch(&key, &bytes) {
                        Ok(path) => {
                            self.event_state
                                .borrow_mut()
                                .push(AchievementEvent::BadgeReady { key, path });
                        }
                        Err(err) => {
                            self.event_state
                                .borrow_mut()
                                .push(AchievementEvent::BadgeFailed {
                                    key,
                                    reason: err.to_string(),
                                });
                        }
                    },
                    Err(reason) => {
                        cache.fail_fetch(&key);
                        self.event_state
                            .borrow_mut()
                            .push(AchievementEvent::BadgeFailed { key, reason });
                    }
                }
            }
        }
    }

    fn process_outcomes(&mut self) {
        loop {
            let next = self.pending_outcomes.borrow_mut().pop_front();
            let Some(outcome) = next else {
                break;
            };
            match outcome {
                PendingOutcome::Login(Ok(())) => {
                    if let Some(user) = self.client.get_user_info() {
                        let mut state = self.event_state.borrow_mut();
                        state.connection = ConnectionState::Online;
                        state.push(AchievementEvent::LoggedIn {
                            username: user.username,
                            display_name: user.display_name,
                            token: user.token,
                            score: user.score,
                            score_softcore: user.score_softcore,
                        });
                    }
                }
                PendingOutcome::Login(Err(message)) => {
                    let mut state = self.event_state.borrow_mut();
                    state.connection = ConnectionState::Offline;
                    state.push(AchievementEvent::LoginFailed { message });
                }
                PendingOutcome::LoadGame(Ok(())) => {
                    if let Some(game) = self.client.get_game_info() {
                        self.current_game_id.set(game.id);
                        self.event_state
                            .borrow_mut()
                            .push(AchievementEvent::GameLoaded { game });
                    }
                }
                PendingOutcome::LoadGame(Err(message)) => {
                    self.event_state
                        .borrow_mut()
                        .push(AchievementEvent::GameLoadFailed { message });
                }
                PendingOutcome::ChangeMedia(Ok(())) => {
                    if let Some(game) = self.client.get_game_info() {
                        self.current_game_id.set(game.id);
                        self.event_state
                            .borrow_mut()
                            .push(AchievementEvent::GameLoaded { game });
                    }
                }
                PendingOutcome::ChangeMedia(Err(message)) => {
                    self.event_state
                        .borrow_mut()
                        .push(AchievementEvent::GameLoadFailed { message });
                }
            }
        }
    }

    fn refresh_snapshot(&mut self) {
        let account = self.current_user();
        let game = self.client.get_game_info();
        let game_summary = self.client.get_user_game_summary();
        let achievements = if self.client.has_achievements() {
            let category = if self.client.get_unofficial_enabled() {
                achievement_category::CORE_AND_UNOFFICIAL
            } else {
                achievement_category::CORE
            };
            self.client
                .create_achievement_list(category, AchievementGrouping::LockState)
        } else {
            Vec::new()
        };
        let leaderboards = if self.client.has_leaderboards() {
            self.client
                .create_leaderboard_list(LeaderboardGrouping::Tracking)
        } else {
            Vec::new()
        };
        let rich_presence = if self.client.has_rich_presence() {
            self.client.rich_presence_message()
        } else {
            String::new()
        };

        let (connection, active_challenges, active_progress, active_trackers) = {
            let state = self.event_state.borrow();
            (
                state.connection,
                state.active_challenges.clone(),
                state.active_progress.clone(),
                state.active_trackers.clone(),
            )
        };

        let mut snap = self
            .snapshot
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        snap.connection = connection;
        snap.account = account;
        snap.game = game;
        snap.game_summary = game_summary;
        snap.hardcore_enabled = self.client.get_hardcore_enabled();
        snap.unofficial_enabled = self.client.get_unofficial_enabled();
        snap.encore_enabled = self.client.get_encore_mode_enabled();
        snap.spectator_enabled = self.client.get_spectator_mode_enabled();
        snap.eligibility = self.eligibility.clone();
        snap.achievements = achievements;
        snap.leaderboards = leaderboards;
        snap.active_challenges = active_challenges;
        snap.active_progress = active_progress;
        snap.active_trackers = active_trackers;
        snap.rich_presence = rich_presence;
        snap.user_agent.clone_from(&self.user_agent);
    }
}

fn map_client_event(
    event: ClientEvent,
    hardcore: bool,
    current_game_id: u32,
) -> Option<AchievementEvent> {
    match event {
        ClientEvent::None | ClientEvent::Unknown(_) => None,
        ClientEvent::AchievementTriggered(Some(achievement)) => {
            Some(AchievementEvent::AchievementUnlocked {
                achievement,
                hardcore,
            })
        }
        ClientEvent::AchievementTriggered(None) => None,
        ClientEvent::LeaderboardStarted(leaderboard) => {
            Some(AchievementEvent::LeaderboardStarted { leaderboard })
        }
        ClientEvent::LeaderboardFailed(leaderboard) => {
            Some(AchievementEvent::LeaderboardFailed { leaderboard })
        }
        ClientEvent::LeaderboardSubmitted(leaderboard) => {
            Some(AchievementEvent::LeaderboardSubmitted { leaderboard })
        }
        ClientEvent::AchievementChallengeIndicatorShow(Some(achievement)) => {
            Some(AchievementEvent::ChallengeIndicatorShow { achievement })
        }
        ClientEvent::AchievementChallengeIndicatorShow(None) => None,
        ClientEvent::AchievementChallengeIndicatorHide(Some(achievement)) => {
            Some(AchievementEvent::ChallengeIndicatorHide {
                achievement_id: achievement.id,
            })
        }
        ClientEvent::AchievementChallengeIndicatorHide(None) => None,
        ClientEvent::AchievementProgressIndicatorShow(Some(achievement)) => {
            Some(AchievementEvent::ProgressIndicatorShow { achievement })
        }
        ClientEvent::AchievementProgressIndicatorShow(None) => None,
        ClientEvent::AchievementProgressIndicatorHide => {
            Some(AchievementEvent::ProgressIndicatorHide)
        }
        ClientEvent::AchievementProgressIndicatorUpdate(Some(achievement)) => {
            Some(AchievementEvent::ProgressIndicatorUpdate { achievement })
        }
        ClientEvent::AchievementProgressIndicatorUpdate(None) => None,
        ClientEvent::LeaderboardTrackerShow(Some(tracker)) => {
            Some(AchievementEvent::TrackerShow { tracker })
        }
        ClientEvent::LeaderboardTrackerShow(None) => None,
        ClientEvent::LeaderboardTrackerHide(Some(tracker)) => Some(AchievementEvent::TrackerHide {
            tracker_id: tracker.id,
        }),
        ClientEvent::LeaderboardTrackerHide(None) => None,
        ClientEvent::LeaderboardTrackerUpdate(Some(tracker)) => {
            Some(AchievementEvent::TrackerUpdate { tracker })
        }
        ClientEvent::LeaderboardTrackerUpdate(None) => None,
        ClientEvent::LeaderboardScoreboard(scoreboard) => {
            Some(AchievementEvent::LeaderboardScoreboard { scoreboard })
        }
        ClientEvent::Reset => Some(AchievementEvent::ResetRequired),
        ClientEvent::GameCompleted => Some(AchievementEvent::GameMastered {
            game_id: current_game_id,
            hardcore,
        }),
        ClientEvent::ServerError(error) => Some(AchievementEvent::ServerError { error }),
        ClientEvent::Disconnected => Some(AchievementEvent::Disconnected),
        ClientEvent::Reconnected => Some(AchievementEvent::Reconnected),
        ClientEvent::SubsetCompleted(subset) => Some(AchievementEvent::SubsetCompleted { subset }),
    }
}
