// SPDX-License-Identifier: MPL-2.0
//! Structured frontend event queue and thread-safe snapshot view models.

use core::fmt;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use top_rcheevos::client::{
    AchievementBucket, AchievementInfo, GameInfo, LeaderboardBucket, LeaderboardInfo,
    LeaderboardScoreboardInfo, LeaderboardTrackerInfo, ServerErrorInfo, SubsetInfo,
    UserGameSummary,
};

use crate::policy::EligibilityDecision;

/// Connection state of the background `RetroAchievements` client.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ConnectionState {
    /// Not logged in.
    #[default]
    Offline,
    /// Login or initial game load in progress.
    Connecting,
    /// Connected and authenticated.
    Online,
    /// Server unreachable; retryable requests remain queued.
    Disconnected,
}

/// Public account summary stored in [`AchievementsSnapshot`] (never holds a
/// plaintext password or API token).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AccountSnapshot {
    /// Account username.
    pub username: String,
    /// Display name.
    pub display_name: String,
    /// Hardcore score.
    pub score_hardcore: u32,
    /// Softcore score.
    pub score_softcore: u32,
    /// Optional avatar image URL.
    pub avatar_url: Option<String>,
    /// Unread message count reported by the server.
    pub unread_messages: u32,
}

/// Structured event delivered to frontends via
/// [`crate::AchievementsService::drain_events`].
///
/// The custom [`fmt::Debug`] implementation redacts `token` inside
/// [`Self::LoggedIn`] so credentials never appear in diagnostic logs.
#[derive(Clone, PartialEq)]
pub enum AchievementEvent {
    /// Authentication succeeded. `token` is emitted once for config
    /// persistence and is never retained inside [`AchievementsSnapshot`].
    LoggedIn {
        /// Authenticated username.
        username: String,
        /// Display name.
        display_name: String,
        /// API token for `[retroachievements]` config persistence.
        token: String,
        /// Hardcore score.
        score: u32,
        /// Softcore score.
        score_softcore: u32,
    },
    /// Authentication failed.
    LoginFailed {
        /// Human-readable error message.
        message: String,
    },
    /// Current user logged out.
    LoggedOut,
    /// Game achievement set loaded.
    GameLoaded {
        /// Loaded game metadata.
        game: GameInfo,
    },
    /// Game identification or loading failed.
    GameLoadFailed {
        /// Human-readable error message.
        message: String,
    },
    /// Active game was unloaded.
    GameUnloaded,
    /// Achievement triggered and unlocked.
    AchievementUnlocked {
        /// Unlocked achievement metadata.
        achievement: Box<AchievementInfo>,
        /// True when unlocked in Hardcore mode.
        hardcore: bool,
    },
    /// All core achievements for the active game were earned.
    GameMastered {
        /// Game identifier (or `0` if unavailable).
        game_id: u32,
        /// True when mastered in Hardcore mode.
        hardcore: bool,
    },
    /// A bonus/subset achievement set was completed.
    SubsetCompleted {
        /// Completed subset metadata, if provided by `rcheevos`.
        subset: Option<SubsetInfo>,
    },
    /// A leaderboard attempt started.
    LeaderboardStarted {
        /// Leaderboard metadata, if provided.
        leaderboard: Option<LeaderboardInfo>,
    },
    /// A leaderboard attempt failed.
    LeaderboardFailed {
        /// Leaderboard metadata, if provided.
        leaderboard: Option<LeaderboardInfo>,
    },
    /// A leaderboard score was submitted.
    LeaderboardSubmitted {
        /// Leaderboard metadata, if provided.
        leaderboard: Option<LeaderboardInfo>,
    },
    /// Updated leaderboard scoreboard arrived after submission.
    LeaderboardScoreboard {
        /// Scoreboard details, if provided.
        scoreboard: Option<LeaderboardScoreboardInfo>,
    },
    /// Show a primed challenge indicator badge for an achievement.
    ChallengeIndicatorShow {
        /// Primed achievement metadata.
        achievement: Box<AchievementInfo>,
    },
    /// Hide the challenge indicator badge for `achievement_id`.
    ChallengeIndicatorHide {
        /// Achievement identifier.
        achievement_id: u32,
    },
    /// Show the measured progress indicator for an achievement.
    ProgressIndicatorShow {
        /// Achievement metadata with progress fields.
        achievement: Box<AchievementInfo>,
    },
    /// Update the measured progress indicator.
    ProgressIndicatorUpdate {
        /// Achievement metadata with updated progress fields.
        achievement: Box<AchievementInfo>,
    },
    /// Hide the measured progress indicator.
    ProgressIndicatorHide,
    /// Show a leaderboard tracker overlay.
    TrackerShow {
        /// Tracker details.
        tracker: LeaderboardTrackerInfo,
    },
    /// Update an active leaderboard tracker overlay.
    TrackerUpdate {
        /// Updated tracker details.
        tracker: LeaderboardTrackerInfo,
    },
    /// Hide a leaderboard tracker overlay.
    TrackerHide {
        /// Tracker identifier.
        tracker_id: u32,
    },
    /// `RC_CLIENT_EVENT_RESET`: frontend must perform a full cold boot/reset
    /// before continuing in Hardcore mode (ADR-0022 §5).
    ResetRequired,
    /// Connection to the `RetroAchievements` server was lost.
    Disconnected,
    /// Connection to the `RetroAchievements` server was restored.
    Reconnected,
    /// Server reported an error for an API request.
    ServerError {
        /// Structured server error details, if provided.
        error: Option<ServerErrorInfo>,
    },
    /// Hardcore was refused and the session fell back to Softcore or disabled
    /// achievements.
    IneligibleFallback {
        /// Human-readable refusal reason.
        reason: String,
    },
    /// A badge image finished downloading into the local cache.
    BadgeReady {
        /// Validated badge key.
        key: String,
        /// Local cached file path.
        path: PathBuf,
    },
    /// A badge image download or cache write failed.
    BadgeFailed {
        /// Validated badge key.
        key: String,
        /// Human-readable failure reason.
        reason: String,
    },
}

impl fmt::Debug for AchievementEvent {
    #[allow(clippy::too_many_lines)] // Flat exhaustive match redacting `LoggedIn::token`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoggedIn {
                username,
                display_name,
                token: _,
                score,
                score_softcore,
            } => f
                .debug_struct("LoggedIn")
                .field("username", username)
                .field("display_name", display_name)
                .field("token", &"<redacted>")
                .field("score", score)
                .field("score_softcore", score_softcore)
                .finish(),
            Self::LoginFailed { message } => f
                .debug_struct("LoginFailed")
                .field("message", message)
                .finish(),
            Self::LoggedOut => f.write_str("LoggedOut"),
            Self::GameLoaded { game } => f.debug_struct("GameLoaded").field("game", game).finish(),
            Self::GameLoadFailed { message } => f
                .debug_struct("GameLoadFailed")
                .field("message", message)
                .finish(),
            Self::GameUnloaded => f.write_str("GameUnloaded"),
            Self::AchievementUnlocked {
                achievement,
                hardcore,
            } => f
                .debug_struct("AchievementUnlocked")
                .field("achievement", achievement)
                .field("hardcore", hardcore)
                .finish(),
            Self::GameMastered { game_id, hardcore } => f
                .debug_struct("GameMastered")
                .field("game_id", game_id)
                .field("hardcore", hardcore)
                .finish(),
            Self::SubsetCompleted { subset } => f
                .debug_struct("SubsetCompleted")
                .field("subset", subset)
                .finish(),
            Self::LeaderboardStarted { leaderboard } => f
                .debug_struct("LeaderboardStarted")
                .field("leaderboard", leaderboard)
                .finish(),
            Self::LeaderboardFailed { leaderboard } => f
                .debug_struct("LeaderboardFailed")
                .field("leaderboard", leaderboard)
                .finish(),
            Self::LeaderboardSubmitted { leaderboard } => f
                .debug_struct("LeaderboardSubmitted")
                .field("leaderboard", leaderboard)
                .finish(),
            Self::LeaderboardScoreboard { scoreboard } => f
                .debug_struct("LeaderboardScoreboard")
                .field("scoreboard", scoreboard)
                .finish(),
            Self::ChallengeIndicatorShow { achievement } => f
                .debug_struct("ChallengeIndicatorShow")
                .field("achievement", achievement)
                .finish(),
            Self::ChallengeIndicatorHide { achievement_id } => f
                .debug_struct("ChallengeIndicatorHide")
                .field("achievement_id", achievement_id)
                .finish(),
            Self::ProgressIndicatorShow { achievement } => f
                .debug_struct("ProgressIndicatorShow")
                .field("achievement", achievement)
                .finish(),
            Self::ProgressIndicatorUpdate { achievement } => f
                .debug_struct("ProgressIndicatorUpdate")
                .field("achievement", achievement)
                .finish(),
            Self::ProgressIndicatorHide => f.write_str("ProgressIndicatorHide"),
            Self::TrackerShow { tracker } => f
                .debug_struct("TrackerShow")
                .field("tracker", tracker)
                .finish(),
            Self::TrackerUpdate { tracker } => f
                .debug_struct("TrackerUpdate")
                .field("tracker", tracker)
                .finish(),
            Self::TrackerHide { tracker_id } => f
                .debug_struct("TrackerHide")
                .field("tracker_id", tracker_id)
                .finish(),
            Self::ResetRequired => f.write_str("ResetRequired"),
            Self::Disconnected => f.write_str("Disconnected"),
            Self::Reconnected => f.write_str("Reconnected"),
            Self::ServerError { error } => {
                f.debug_struct("ServerError").field("error", error).finish()
            }
            Self::IneligibleFallback { reason } => f
                .debug_struct("IneligibleFallback")
                .field("reason", reason)
                .finish(),
            Self::BadgeReady { key, path } => f
                .debug_struct("BadgeReady")
                .field("key", key)
                .field("path", path)
                .finish(),
            Self::BadgeFailed { key, reason } => f
                .debug_struct("BadgeFailed")
                .field("key", key)
                .field("reason", reason)
                .finish(),
        }
    }
}

/// Thread-safe snapshot of the current `RetroAchievements` session state for
/// UI rendering and diagnostics. Contains zero passwords or API tokens.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Four independent `rcheevos` mode toggles.
pub struct AchievementsSnapshot {
    /// Current connection state.
    pub connection: ConnectionState,
    /// Logged-in account summary, if any.
    pub account: Option<AccountSnapshot>,
    /// Currently loaded game metadata, if any.
    pub game: Option<GameInfo>,
    /// Progress summary for the active game.
    pub game_summary: UserGameSummary,
    /// Whether Hardcore mode is enabled on the client.
    pub hardcore_enabled: bool,
    /// Whether unofficial achievements are enabled.
    pub unofficial_enabled: bool,
    /// Whether encore mode is enabled.
    pub encore_enabled: bool,
    /// Whether spectator mode is enabled.
    pub spectator_enabled: bool,
    /// Most recent eligibility decision for the active game.
    pub eligibility: EligibilityDecision,
    /// Grouped achievements for the active game.
    pub achievements: Vec<AchievementBucket>,
    /// Grouped leaderboards for the active game.
    pub leaderboards: Vec<LeaderboardBucket>,
    /// Currently primed challenge indicators.
    pub active_challenges: Vec<AchievementInfo>,
    /// Currently displayed measured progress indicator, if any.
    pub active_progress: Option<AchievementInfo>,
    /// Currently active leaderboard trackers.
    pub active_trackers: Vec<LeaderboardTrackerInfo>,
    /// Formatted rich-presence string.
    pub rich_presence: String,
    /// Canonical `User-Agent` sent with every HTTP request.
    pub user_agent: String,
}

impl AchievementsSnapshot {
    /// Creates an empty initial snapshot.
    #[must_use]
    pub fn initial(user_agent: String) -> Self {
        Self {
            connection: ConnectionState::Offline,
            account: None,
            game: None,
            game_summary: UserGameSummary::default(),
            hardcore_enabled: false,
            unofficial_enabled: false,
            encore_enabled: false,
            spectator_enabled: false,
            eligibility: EligibilityDecision::SoftcoreOnly {
                reason: "no game loaded".to_owned(),
            },
            achievements: Vec::new(),
            leaderboards: Vec::new(),
            active_challenges: Vec::new(),
            active_progress: None,
            active_trackers: Vec::new(),
            rich_presence: String::new(),
            user_agent,
        }
    }
}

/// Thread-safe handle allowing UI threads to read [`AchievementsSnapshot`]
/// without touching the `!Send` `RcClient` owner thread.
pub type SnapshotHandle = Arc<RwLock<AchievementsSnapshot>>;
