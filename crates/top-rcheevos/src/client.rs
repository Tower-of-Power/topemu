// SPDX-License-Identifier: MPL-2.0
//! Safe wrapper around `vendor/rcheevos/include/rc_client.h`.

use core::fmt;
use std::ffi::CString;

use crate::error::{RcError, codes};
use crate::ffi;

/// Logging verbosity levels (`RC_CLIENT_LOG_LEVEL_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum LogLevel {
    None = 0,
    Error = 1,
    Warn = 2,
    Info = 3,
    Verbose = 4,
}

/// Asynchronous game-loading state (`RC_CLIENT_LOAD_GAME_STATE_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadGameState {
    None,
    AwaitLogin,
    IdentifyingGame,
    FetchingGameData,
    StartingSession,
    Done,
    Aborted,
    Unknown(i32),
}

impl From<i32> for LoadGameState {
    fn from(value: i32) -> Self {
        match value {
            0 => Self::None,
            1 => Self::AwaitLogin,
            2 => Self::IdentifyingGame,
            3 => Self::FetchingGameData,
            4 => Self::StartingSession,
            5 => Self::Done,
            6 => Self::Aborted,
            other => Self::Unknown(other),
        }
    }
}

/// Achievement state (`RC_CLIENT_ACHIEVEMENT_STATE_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AchievementState {
    Inactive,
    Active,
    Unlocked,
    Disabled,
    Unknown(u8),
}

impl From<u8> for AchievementState {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Inactive,
            1 => Self::Active,
            2 => Self::Unlocked,
            3 => Self::Disabled,
            other => Self::Unknown(other),
        }
    }
}

/// Achievement category bitmask constants (`RC_CLIENT_ACHIEVEMENT_CATEGORY_*`).
pub mod achievement_category {
    pub const NONE: i32 = 0;
    pub const CORE: i32 = 1 << 0;
    pub const UNOFFICIAL: i32 = 1 << 1;
    pub const CORE_AND_UNOFFICIAL: i32 = CORE | UNOFFICIAL;
}

/// Achievement list grouping (`RC_CLIENT_ACHIEVEMENT_LIST_GROUPING_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum AchievementGrouping {
    LockState = 0,
    Progress = 1,
}

/// Achievement type (`RC_CLIENT_ACHIEVEMENT_TYPE_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AchievementType {
    Standard,
    Missable,
    Progression,
    Win,
    Unknown(u8),
}

impl From<u8> for AchievementType {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Standard,
            1 => Self::Missable,
            2 => Self::Progression,
            3 => Self::Win,
            other => Self::Unknown(other),
        }
    }
}

/// Achievement unlock bitmask constants (`RC_CLIENT_ACHIEVEMENT_UNLOCKED_*`).
pub mod achievement_unlocked {
    pub const NONE: u8 = 0;
    pub const SOFTCORE: u8 = 1 << 0;
    pub const HARDCORE: u8 = 1 << 1;
    pub const BOTH: u8 = SOFTCORE | HARDCORE;
}

/// Achievement bucket (`RC_CLIENT_ACHIEVEMENT_BUCKET_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AchievementBucketType {
    Unknown,
    Locked,
    Unlocked,
    Unsupported,
    Unofficial,
    RecentlyUnlocked,
    ActiveChallenge,
    AlmostThere,
    Unsynced,
    Other(u8),
}

impl From<u8> for AchievementBucketType {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Unknown,
            1 => Self::Locked,
            2 => Self::Unlocked,
            3 => Self::Unsupported,
            4 => Self::Unofficial,
            5 => Self::RecentlyUnlocked,
            6 => Self::ActiveChallenge,
            7 => Self::AlmostThere,
            8 => Self::Unsynced,
            other => Self::Other(other),
        }
    }
}

/// Leaderboard state (`RC_CLIENT_LEADERBOARD_STATE_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaderboardState {
    Inactive,
    Active,
    Tracking,
    Disabled,
    Unknown(u8),
}

impl From<u8> for LeaderboardState {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Inactive,
            1 => Self::Active,
            2 => Self::Tracking,
            3 => Self::Disabled,
            other => Self::Unknown(other),
        }
    }
}

/// Leaderboard display format (`RC_CLIENT_LEADERBOARD_FORMAT_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaderboardFormat {
    Time,
    Score,
    Value,
    Unknown(u8),
}

impl From<u8> for LeaderboardFormat {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Time,
            1 => Self::Score,
            2 => Self::Value,
            other => Self::Unknown(other),
        }
    }
}

/// Leaderboard list grouping (`RC_CLIENT_LEADERBOARD_LIST_GROUPING_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum LeaderboardGrouping {
    None = 0,
    Tracking = 1,
}

/// Leaderboard bucket (`RC_CLIENT_LEADERBOARD_BUCKET_*`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaderboardBucketType {
    Unknown,
    Inactive,
    Active,
    Unsupported,
    All,
    Other(u8),
}

impl From<u8> for LeaderboardBucketType {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Unknown,
            1 => Self::Inactive,
            2 => Self::Active,
            3 => Self::Unsupported,
            4 => Self::All,
            other => Self::Other(other),
        }
    }
}

/// Owned copy of `rc_client_user_t`.
///
/// The custom [`fmt::Debug`] implementation redacts `token` so credentials are
/// never accidentally emitted to logs.
#[derive(Clone, Eq, PartialEq)]
pub struct UserInfo {
    pub display_name: String,
    pub username: String,
    pub token: String,
    pub score: u32,
    pub score_softcore: u32,
    pub num_unread_messages: u32,
    pub avatar_url: Option<String>,
    pub avatar_last_updated: i64,
}

impl fmt::Debug for UserInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserInfo")
            .field("display_name", &self.display_name)
            .field("username", &self.username)
            .field("token", &"<redacted>")
            .field("score", &self.score)
            .field("score_softcore", &self.score_softcore)
            .field("num_unread_messages", &self.num_unread_messages)
            .field("avatar_url", &self.avatar_url)
            .field("avatar_last_updated", &self.avatar_last_updated)
            .finish()
    }
}

/// Owned copy of `rc_client_user_game_summary_t`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UserGameSummary {
    pub num_core_achievements: u32,
    pub num_unofficial_achievements: u32,
    pub num_unlocked_achievements: u32,
    pub num_unsupported_achievements: u32,
    pub points_core: u32,
    pub points_unlocked: u32,
    pub beaten_time: i64,
    pub completed_time: i64,
}

/// Owned copy of `rc_client_game_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GameInfo {
    pub id: u32,
    pub console_id: u32,
    pub title: String,
    pub hash: String,
    pub badge_name: String,
    pub badge_url: Option<String>,
}

/// Owned copy of `rc_client_subset_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubsetInfo {
    pub id: u32,
    pub title: String,
    pub badge_name: String,
    pub num_achievements: u32,
    pub num_leaderboards: u32,
    pub badge_url: Option<String>,
}

/// Owned copy of `rc_client_achievement_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct AchievementInfo {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub badge_name: String,
    pub measured_progress: String,
    pub measured_percent: f32,
    pub points: u32,
    pub unlock_time: i64,
    pub state: AchievementState,
    pub category: u8,
    pub bucket: AchievementBucketType,
    pub unlocked: u8,
    pub rarity: f32,
    pub rarity_hardcore: f32,
    pub achievement_type: AchievementType,
    pub badge_url: Option<String>,
    pub badge_locked_url: Option<String>,
}

/// Owned copy of `rc_client_achievement_bucket_t`.
#[derive(Clone, Debug, PartialEq)]
pub struct AchievementBucket {
    pub label: String,
    pub subset_id: u32,
    pub bucket_type: AchievementBucketType,
    pub achievements: Vec<AchievementInfo>,
}

/// Owned copy of `rc_client_leaderboard_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaderboardInfo {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub tracker_value: Option<String>,
    pub state: LeaderboardState,
    pub format: LeaderboardFormat,
    pub lower_is_better: bool,
}

/// Owned copy of `rc_client_leaderboard_tracker_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaderboardTrackerInfo {
    pub id: u32,
    pub display: String,
}

/// Owned copy of `rc_client_leaderboard_bucket_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaderboardBucket {
    pub label: String,
    pub subset_id: u32,
    pub bucket_type: LeaderboardBucketType,
    pub leaderboards: Vec<LeaderboardInfo>,
}

/// Owned copy of `rc_client_leaderboard_scoreboard_entry_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaderboardScoreboardEntry {
    pub username: String,
    pub rank: u32,
    pub score: String,
}

/// Owned copy of `rc_client_leaderboard_scoreboard_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LeaderboardScoreboardInfo {
    pub leaderboard_id: u32,
    pub submitted_score: String,
    pub best_score: String,
    pub new_rank: u32,
    pub num_entries: u32,
    pub top_entries: Vec<LeaderboardScoreboardEntry>,
}

/// Owned copy of `rc_client_server_error_t`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerErrorInfo {
    pub error_message: String,
    pub api: String,
    pub result: i32,
    pub related_id: u32,
}

/// Events emitted by `rc_client` covering every `RC_CLIENT_EVENT_*` variant.
#[derive(Clone, Debug, PartialEq)]
pub enum ClientEvent {
    None,
    AchievementTriggered(Option<Box<AchievementInfo>>),
    LeaderboardStarted(Option<LeaderboardInfo>),
    LeaderboardFailed(Option<LeaderboardInfo>),
    LeaderboardSubmitted(Option<LeaderboardInfo>),
    AchievementChallengeIndicatorShow(Option<Box<AchievementInfo>>),
    AchievementChallengeIndicatorHide(Option<Box<AchievementInfo>>),
    AchievementProgressIndicatorShow(Option<Box<AchievementInfo>>),
    AchievementProgressIndicatorHide,
    AchievementProgressIndicatorUpdate(Option<Box<AchievementInfo>>),
    LeaderboardTrackerShow(Option<LeaderboardTrackerInfo>),
    LeaderboardTrackerHide(Option<LeaderboardTrackerInfo>),
    LeaderboardTrackerUpdate(Option<LeaderboardTrackerInfo>),
    LeaderboardScoreboard(Option<LeaderboardScoreboardInfo>),
    Reset,
    GameCompleted,
    ServerError(Option<ServerErrorInfo>),
    Disconnected,
    Reconnected,
    SubsetCompleted(Option<SubsetInfo>),
    Unknown(u32),
}

/// Owned copy of `rc_api_request_t` passed to the server-call callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerRequest {
    pub url: String,
    pub post_data: Option<String>,
    pub content_type: Option<String>,
}

/// HTTP response delivered back to `rcheevos` via [`ServerCallHandle::complete`]
/// or [`RcClient::complete_server_call`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServerResponse {
    pub body: Vec<u8>,
    pub http_status_code: i32,
}

impl ServerResponse {
    /// Sentinel status code indicating a non-retryable client/network error.
    pub const CLIENT_ERROR: i32 = -1;
    /// Sentinel status code indicating a retryable client/network error.
    pub const RETRYABLE_CLIENT_ERROR: i32 = -2;

    /// Constructs a JSON HTTP 200 response from `body`.
    #[must_use]
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            body: body.into(),
            http_status_code: 200,
        }
    }

    /// Constructs a response with an explicit HTTP or sentinel status code.
    #[must_use]
    pub fn with_status(http_status_code: i32, body: impl Into<Vec<u8>>) -> Self {
        Self {
            body: body.into(),
            http_status_code,
        }
    }
}

/// Opaque handle representing an in-flight HTTP request issued by `rcheevos`.
///
/// Dropping a handle without calling [`Self::complete`] is safe; calling
/// [`Self::complete`] after the owning [`RcClient`] has been dropped is a
/// safe no-op.
pub struct ServerCallHandle(pub(crate) ffi::ServerCallHandle);

/// Callback invoked for `rcheevos` diagnostic log messages.
pub type LogCallback = Box<dyn Fn(&str) + 'static>;

impl ServerCallHandle {
    /// Delivers `response` back to `rcheevos`.
    ///
    /// Returns `true` if the owning [`RcClient`] was still alive and the
    /// response callback was invoked.
    #[must_use]
    pub fn complete(self, response: &ServerResponse) -> bool {
        self.0.complete(response)
    }
}

/// Opaque handle returned by asynchronous `RcClient` operations.
///
/// Pass this handle to [`RcClient::abort_async`] to cancel the request and
/// suppress its completion callback.
pub struct AsyncHandle(pub(crate) ffi::AsyncHandle);

/// Safe wrapper over an `rcheevos` `rc_client_t` instance.
///
/// `RcClient` is intentionally thread-affine (`!Send`, `!Sync`) so synchronous
/// reentrant completions of [`ServerCallHandle`] never deadlock or race with
/// destruction. Drive all calls and completions on the owning thread.
pub struct RcClient {
    inner: ffi::RcClientHandle,
}

impl RcClient {
    /// Creates a new [`RcClient`] backed by the provided memory-read and
    /// server-call callbacks.
    ///
    /// Both callbacks use `&self` (`Fn`) so synchronous reentrant calls inside
    /// `complete_server_call` cannot trigger `RefCell` borrow panics.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] if `rc_client_create` returns null (out of memory).
    pub fn new<R, S>(read_memory: R, server_call: S) -> Result<Self, RcError>
    where
        R: Fn(u32, &mut [u8]) -> u32 + 'static,
        S: Fn(ServerRequest, ServerCallHandle) + 'static,
    {
        let inner = ffi::RcClientHandle::new(Box::new(read_memory), Box::new(server_call))?;
        Ok(Self { inner })
    }

    /// Replaces the event handler invoked when achievements, leaderboards,
    /// resets, or server errors occur.
    pub fn set_event_handler<F>(&mut self, handler: F)
    where
        F: Fn(ClientEvent) + 'static,
    {
        self.inner.set_event_handler(Some(Box::new(handler)));
    }

    /// Clears the installed event handler.
    pub fn clear_event_handler(&mut self) {
        self.inner.set_event_handler(None);
    }

    /// Replaces the memory-read callback.
    pub fn set_read_memory_function<R>(&mut self, read_memory: R)
    where
        R: Fn(u32, &mut [u8]) -> u32 + 'static,
    {
        self.inner.set_read_memory_function(Box::new(read_memory));
    }

    /// Controls whether `rcheevos` may read memory outside `do_frame`/`idle`.
    pub fn set_allow_background_memory_reads(&mut self, allowed: bool) {
        self.inner.set_allow_background_memory_reads(allowed);
    }

    /// Delivers an HTTP response for `handle` if it belongs to this client.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_STATE`) if `handle` originated from a
    /// different [`RcClient`] instance or if this client is no longer active.
    pub fn complete_server_call(
        &mut self,
        handle: ServerCallHandle,
        response: &ServerResponse,
    ) -> Result<(), RcError> {
        if !self.inner.owns_server_call(&handle.0) {
            return Err(RcError::from_code(
                codes::RC_INVALID_STATE,
                Some("server call handle does not belong to this client"),
            ));
        }
        if !handle.complete(response) {
            return Err(RcError::from_code(
                codes::RC_ABORTED,
                Some("server call handle could not be completed"),
            ));
        }
        Ok(())
    }

    /// Cancels an in-flight asynchronous operation and drops its callback.
    pub fn abort_async(&mut self, handle: &AsyncHandle) {
        self.inner.abort_async(&handle.0);
    }

    /// Sets whether hardcore mode is enabled (default: `true`).
    pub fn set_hardcore_enabled(&mut self, enabled: bool) {
        self.inner.set_hardcore_enabled(enabled);
    }

    /// Returns whether hardcore mode is currently enabled.
    #[must_use]
    pub fn get_hardcore_enabled(&self) -> bool {
        self.inner.get_hardcore_enabled()
    }

    /// Sets whether unofficial achievements are loaded (evaluated at load).
    pub fn set_unofficial_enabled(&mut self, enabled: bool) {
        self.inner.set_unofficial_enabled(enabled);
    }

    /// Returns whether unofficial achievements are enabled.
    #[must_use]
    pub fn get_unofficial_enabled(&self) -> bool {
        self.inner.get_unofficial_enabled()
    }

    /// Sets whether encore mode is enabled (evaluated at load).
    pub fn set_encore_mode_enabled(&mut self, enabled: bool) {
        self.inner.set_encore_mode_enabled(enabled);
    }

    /// Returns whether encore mode is enabled.
    #[must_use]
    pub fn get_encore_mode_enabled(&self) -> bool {
        self.inner.get_encore_mode_enabled()
    }

    /// Sets whether spectator mode is enabled (default: `false`).
    pub fn set_spectator_mode_enabled(&mut self, enabled: bool) {
        self.inner.set_spectator_mode_enabled(enabled);
    }

    /// Returns whether spectator mode is enabled.
    #[must_use]
    pub fn get_spectator_mode_enabled(&self) -> bool {
        self.inner.get_spectator_mode_enabled()
    }

    /// Configures the `RetroAchievements` API hostname (e.g. for mock servers or
    /// custom endpoints).
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `hostname` contains an
    /// interior NUL byte.
    pub fn set_host(&mut self, hostname: &str) -> Result<(), RcError> {
        let c_host = CString::new(hostname)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid hostname")))?;
        self.inner.set_host(&c_host);
        Ok(())
    }

    /// Returns the `rcheevos/<version>` clause suitable for appending to the
    /// HTTP `User-Agent` header.
    #[must_use]
    pub fn user_agent_clause(&self) -> String {
        self.inner.user_agent_clause()
    }

    /// Enables or disables `rcheevos` diagnostic logging.
    ///
    /// Callers must never persist or emit plaintext passwords or session
    /// tokens received inside verbose logs.
    pub fn enable_logging(&mut self, level: LogLevel, handler: Option<LogCallback>) {
        self.inner.enable_logging(level as i32, handler);
    }

    /// Starts an asynchronous login using username and password.
    ///
    /// Passwords are passed directly to `rcheevos` and never logged or stored
    /// by this wrapper.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `username` or `password`
    /// contains an interior NUL byte.
    pub fn login_with_password<F>(
        &mut self,
        username: &str,
        password: &str,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_user = CString::new(username)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid username")))?;
        let c_pass = CString::new(password)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid password")))?;
        Ok(self
            .inner
            .begin_login_with_password(&c_user, &c_pass, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Starts an asynchronous login using username and API token.
    ///
    /// Tokens are passed directly to `rcheevos` and never logged or persisted
    /// by this wrapper.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `username` or `token`
    /// contains an interior NUL byte.
    pub fn login_with_token<F>(
        &mut self,
        username: &str,
        token: &str,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_user = CString::new(username)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid username")))?;
        let c_token = CString::new(token)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid token")))?;
        Ok(self
            .inner
            .begin_login_with_token(&c_user, &c_token, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Logs out the current user.
    pub fn logout(&mut self) {
        self.inner.logout();
    }

    /// Returns information about the currently logged-in user, or `None`.
    #[must_use]
    pub fn get_user_info(&self) -> Option<UserInfo> {
        self.inner.get_user_info()
    }

    /// Returns the achievement summary for the currently loaded game.
    #[must_use]
    pub fn get_user_game_summary(&self) -> UserGameSummary {
        self.inner.get_user_game_summary()
    }

    /// Starts identifying and loading a game from a path and/or memory buffer.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `file_path` contains an
    /// interior NUL byte.
    pub fn begin_identify_and_load_game<F>(
        &mut self,
        console_id: u32,
        file_path: Option<&str>,
        data: Option<&[u8]>,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_path = match file_path {
            Some(path) => Some(CString::new(path).map_err(|_| {
                RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid file path"))
            })?),
            None => None,
        };
        Ok(self
            .inner
            .begin_identify_and_load_game(console_id, c_path.as_deref(), data, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Starts loading a game identified by its 32-character hex MD5 `hash`.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `hash` contains an interior
    /// NUL byte.
    pub fn begin_load_game<F>(
        &mut self,
        hash: &str,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_hash = CString::new(hash)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid game hash")))?;
        Ok(self
            .inner
            .begin_load_game(&c_hash, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Returns the current asynchronous load-game state.
    #[must_use]
    pub fn get_load_game_state(&self) -> LoadGameState {
        LoadGameState::from(self.inner.get_load_game_state())
    }

    /// Returns `true` if a game is currently loaded.
    #[must_use]
    pub fn is_game_loaded(&self) -> bool {
        self.inner.is_game_loaded()
    }

    /// Unloads the current game.
    pub fn unload_game(&mut self) {
        self.inner.unload_game();
    }

    /// Starts identifying and switching the active disc in a multi-disc game.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `file_path` contains an
    /// interior NUL byte.
    pub fn begin_identify_and_change_media<F>(
        &mut self,
        file_path: Option<&str>,
        data: Option<&[u8]>,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_path = match file_path {
            Some(path) => Some(CString::new(path).map_err(|_| {
                RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid media path"))
            })?),
            None => None,
        };
        Ok(self
            .inner
            .begin_identify_and_change_media(c_path.as_deref(), data, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Switches the active disc in a multi-disc game by its MD5 `hash`.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] (`RC_INVALID_VALUE`) if `hash` contains an interior
    /// NUL byte.
    pub fn begin_change_media<F>(
        &mut self,
        hash: &str,
        callback: F,
    ) -> Result<Option<AsyncHandle>, RcError>
    where
        F: FnOnce(Result<(), RcError>) + 'static,
    {
        let c_hash = CString::new(hash)
            .map_err(|_| RcError::from_code(codes::RC_INVALID_VALUE, Some("invalid media hash")))?;
        Ok(self
            .inner
            .begin_change_media(&c_hash, Box::new(callback))
            .map(AsyncHandle))
    }

    /// Returns metadata for the currently loaded game, or `None`.
    #[must_use]
    pub fn get_game_info(&self) -> Option<GameInfo> {
        self.inner.get_game_info()
    }

    /// Returns `true` if there are active achievements, leaderboards, or rich
    /// presence entries requiring per-frame processing.
    #[must_use]
    pub fn is_processing_required(&self) -> bool {
        self.inner.is_processing_required()
    }

    /// Evaluates achievements, leaderboards, and rich presence for the current
    /// frame and advances pause-decay state.
    pub fn do_frame(&mut self) {
        self.inner.do_frame();
    }

    /// Processes periodic background queues when emulation is paused.
    pub fn idle(&mut self) {
        self.inner.idle();
    }

    /// Resets achievement and leaderboard runtime state after a system reset.
    pub fn reset(&mut self) {
        self.inner.reset();
    }

    /// Checks whether pausing is currently permitted by `RetroAchievements`
    /// hardcore rate limiting.
    ///
    /// Call only when the user actually requests a pause.
    ///
    /// # Errors
    ///
    /// Returns `Err(frames_remaining)` when hardcore pause throttling denies
    /// the request until more frames have been processed.
    pub fn can_pause(&mut self) -> Result<(), u32> {
        self.inner.can_pause()
    }

    /// Returns the number of bytes required to serialize the runtime progress.
    #[must_use]
    pub fn progress_size(&self) -> usize {
        self.inner.progress_size()
    }

    /// Serializes current achievement/leaderboard runtime state.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] if no game is loaded or `rcheevos` fails to
    /// serialize into the allocated buffer.
    pub fn serialize_progress(&mut self) -> Result<Vec<u8>, RcError> {
        self.inner.serialize_progress()
    }

    /// Restores achievement/leaderboard runtime state from `serialized`.
    ///
    /// # Errors
    ///
    /// Returns [`RcError`] if `serialized` is invalid or rejected by `rcheevos`.
    pub fn deserialize_progress(&mut self, serialized: &[u8]) -> Result<(), RcError> {
        self.inner.deserialize_progress(serialized)
    }

    /// Returns `true` if the current game has any queryable achievements.
    #[must_use]
    pub fn has_achievements(&self) -> bool {
        self.inner.has_achievements()
    }

    /// Returns metadata for achievement `id`, or `None` if not found.
    #[must_use]
    pub fn get_achievement_info(&mut self, id: u32) -> Option<AchievementInfo> {
        self.inner.get_achievement_info(id)
    }

    /// Returns achievements grouped into owned buckets matching `category`
    /// (bitmask from [`achievement_category`]) and `grouping`.
    #[must_use]
    pub fn create_achievement_list(
        &mut self,
        category: i32,
        grouping: AchievementGrouping,
    ) -> Vec<AchievementBucket> {
        self.inner
            .create_achievement_list(category, grouping as i32)
    }

    /// Returns `true` if the current game has any leaderboards.
    #[must_use]
    pub fn has_leaderboards(&self) -> bool {
        self.inner.has_leaderboards()
    }

    /// Returns metadata for leaderboard `id`, or `None` if not found.
    #[must_use]
    pub fn get_leaderboard_info(&self, id: u32) -> Option<LeaderboardInfo> {
        self.inner.get_leaderboard_info(id)
    }

    /// Returns leaderboards grouped into owned buckets matching `grouping`.
    #[must_use]
    pub fn create_leaderboard_list(
        &mut self,
        grouping: LeaderboardGrouping,
    ) -> Vec<LeaderboardBucket> {
        self.inner.create_leaderboard_list(grouping as i32)
    }

    /// Returns metadata for subset `subset_id`, or `None` if not found.
    #[must_use]
    pub fn get_subset_info(&mut self, subset_id: u32) -> Option<SubsetInfo> {
        self.inner.get_subset_info(subset_id)
    }

    /// Returns the achievement summary for `subset_id`.
    #[must_use]
    pub fn get_user_subset_summary(&self, subset_id: u32) -> UserGameSummary {
        self.inner.get_user_subset_summary(subset_id)
    }

    /// Returns all subsets for the currently loaded game.
    #[must_use]
    pub fn create_subset_list(&mut self) -> Vec<SubsetInfo> {
        self.inner.create_subset_list()
    }

    /// Returns `true` if the current game defines rich presence.
    #[must_use]
    pub fn has_rich_presence(&self) -> bool {
        self.inner.has_rich_presence()
    }

    /// Returns the current formatted rich-presence string.
    #[must_use]
    pub fn rich_presence_message(&mut self) -> String {
        self.inner.rich_presence_message()
    }
}
