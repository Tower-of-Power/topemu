// SPDX-License-Identifier: MPL-2.0
//! Bounded on-disk badge image cache with safe filename validation and
//! in-flight request deduplication.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::error::AchievementsError;

/// Default maximum byte size accepted for a single badge image (512 KiB).
pub const DEFAULT_MAX_BYTES_PER_BADGE: u64 = 512 * 1024;
/// Default maximum cumulative size of the badge cache directory (64 MiB).
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum permitted length for a cache key filename.
pub const MAX_BADGE_KEY_LEN: usize = 128;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Configuration for [`BadgeCache`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BadgeCacheConfig {
    /// Directory where badge images are stored.
    pub cache_dir: PathBuf,
    /// Maximum size of any single cached badge file, in bytes.
    pub max_bytes_per_badge: u64,
    /// Maximum combined size of all files in `cache_dir`, in bytes.
    pub max_total_bytes: u64,
}

impl BadgeCacheConfig {
    /// Creates a cache configuration using the default per-file and total caps.
    #[must_use]
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            max_bytes_per_badge: DEFAULT_MAX_BYTES_PER_BADGE,
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
        }
    }
}

/// Decision returned by [`BadgeCache::begin_fetch`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BadgeFetchAction {
    /// Badge is already present on disk at the returned path.
    Cached(PathBuf),
    /// A download for the same key is already in flight.
    AlreadyInFlight,
    /// Caller should dispatch a background download for `url` and later pass
    /// the downloaded bytes to [`BadgeCache::finish_fetch`].
    Fetch {
        /// Validated cache key.
        key: String,
        /// Download URL.
        url: String,
        /// Final destination path inside the cache directory.
        destination: PathBuf,
    },
    /// Key or URL failed validation and must not be fetched.
    Rejected(String),
}

/// High-level status returned by [`crate::AchievementsService::request_badge`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BadgeFetchStatus {
    /// Badge is already cached locally at the returned path.
    Cached(PathBuf),
    /// Download was already in progress for this key (deduplicated).
    AlreadyInFlight,
    /// Download was queued onto the background HTTP worker thread.
    Queued,
    /// No badge cache directory is configured.
    CacheDisabled,
}

/// Validates that `key` is a safe single-component cache filename.
///
/// Permits only ASCII alphanumeric characters, `-`, `_`, and `.` with no
/// leading or trailing dot, no `..` sequence, no path separators, and length
/// within `1..=MAX_BADGE_KEY_LEN`.
///
/// # Errors
///
/// Returns [`AchievementsError::BadgeCache`] when `key` fails validation.
pub fn validate_badge_key(key: &str) -> Result<(), AchievementsError> {
    if key.is_empty() || key.len() > MAX_BADGE_KEY_LEN {
        return Err(AchievementsError::BadgeCache(
            "badge key must be between 1 and 128 bytes".to_owned(),
        ));
    }
    if key.starts_with('.') || key.ends_with('.') || key.contains("..") {
        return Err(AchievementsError::BadgeCache(
            "badge key must not start or end with '.' or contain '..'".to_owned(),
        ));
    }
    if !key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(AchievementsError::BadgeCache(
            "badge key contains disallowed characters".to_owned(),
        ));
    }
    Ok(())
}

/// Validates that `url` uses an allowed scheme and contains a non-empty host
/// for badge downloads.
///
/// # Errors
///
/// Returns [`AchievementsError::BadgeCache`] if the URL scheme is disallowed
/// or the host is missing/malformed.
pub fn validate_badge_url(url: &str, allow_insecure_http: bool) -> Result<(), AchievementsError> {
    let rest = if let Some(stripped) = url.strip_prefix("https://") {
        stripped
    } else if allow_insecure_http {
        let Some(stripped) = url.strip_prefix("http://") else {
            return Err(AchievementsError::BadgeCache(
                "badge URL must use HTTPS (or HTTP when explicitly allowed in tests)".to_owned(),
            ));
        };
        stripped
    } else {
        return Err(AchievementsError::BadgeCache(
            "badge URL must use HTTPS (or HTTP when explicitly allowed in tests)".to_owned(),
        ));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || url.contains('\0') || authority.chars().any(char::is_whitespace) {
        return Err(AchievementsError::BadgeCache(
            "badge URL must contain a non-empty host".to_owned(),
        ));
    }
    Ok(())
}

/// Bounded disk cache with in-flight deduplication for badge images.
pub struct BadgeCache {
    config: BadgeCacheConfig,
    in_flight: HashSet<String>,
}

impl BadgeCache {
    /// Creates a new [`BadgeCache`], creating `config.cache_dir` if missing.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::BadgeCache`] if the directory cannot be
    /// created or the size bounds are zero.
    pub fn new(config: BadgeCacheConfig) -> Result<Self, AchievementsError> {
        if config.max_bytes_per_badge == 0 || config.max_total_bytes == 0 {
            return Err(AchievementsError::BadgeCache(
                "badge cache size limits must be greater than zero".to_owned(),
            ));
        }
        fs::create_dir_all(&config.cache_dir).map_err(|err| {
            AchievementsError::BadgeCache(format!("failed to create cache directory: {err}"))
        })?;
        Ok(Self {
            config,
            in_flight: HashSet::new(),
        })
    }

    /// Returns the configured cache root directory.
    #[must_use]
    pub fn cache_dir(&self) -> &Path {
        &self.config.cache_dir
    }

    /// Returns the configured per-badge byte limit.
    #[must_use]
    pub const fn max_bytes_per_badge(&self) -> u64 {
        self.config.max_bytes_per_badge
    }

    /// Returns the configured cumulative cache byte limit.
    #[must_use]
    pub const fn max_total_bytes(&self) -> u64 {
        self.config.max_total_bytes
    }

    /// Returns the number of badge downloads currently marked in flight.
    #[must_use]
    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    /// Resolves the on-disk path for `key` if it is valid and currently cached.
    #[must_use]
    pub fn cached_path(&self, key: &str) -> Option<PathBuf> {
        validate_badge_key(key).ok()?;
        let path = self.config.cache_dir.join(key);
        path.is_file().then_some(path)
    }

    /// Begins a badge fetch with validation and in-flight deduplication.
    pub fn begin_fetch(
        &mut self,
        key: &str,
        url: &str,
        allow_insecure_http: bool,
    ) -> BadgeFetchAction {
        if let Err(err) = validate_badge_key(key) {
            return BadgeFetchAction::Rejected(err.to_string());
        }
        if let Err(err) = validate_badge_url(url, allow_insecure_http) {
            return BadgeFetchAction::Rejected(err.to_string());
        }
        let destination = self.config.cache_dir.join(key);
        if destination.is_file() {
            return BadgeFetchAction::Cached(destination);
        }
        if self.in_flight.contains(key) {
            return BadgeFetchAction::AlreadyInFlight;
        }
        self.in_flight.insert(key.to_owned());
        BadgeFetchAction::Fetch {
            key: key.to_owned(),
            url: url.to_owned(),
            destination,
        }
    }

    /// Clears the in-flight marker after a failed badge download.
    pub fn fail_fetch(&mut self, key: &str) {
        self.in_flight.remove(key);
    }

    /// Stores downloaded badge `bytes` for `key`, enforces size limits with
    /// deterministic eviction, and clears the in-flight marker.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::BadgeCache`] if `key` is invalid, `bytes`
    /// exceed size caps, or disk I/O fails.
    pub fn finish_fetch(&mut self, key: &str, bytes: &[u8]) -> Result<PathBuf, AchievementsError> {
        self.in_flight.remove(key);
        validate_badge_key(key)?;
        let size = u64::try_from(bytes.len())
            .map_err(|_| AchievementsError::BadgeCache("badge size overflow".to_owned()))?;
        if size == 0 {
            return Err(AchievementsError::BadgeCache(
                "refusing to cache empty badge image".to_owned(),
            ));
        }
        if size > self.config.max_bytes_per_badge {
            return Err(AchievementsError::BadgeCache(format!(
                "badge '{key}' ({size} bytes) exceeds per-badge cap ({} bytes)",
                self.config.max_bytes_per_badge
            )));
        }
        if size > self.config.max_total_bytes {
            return Err(AchievementsError::BadgeCache(format!(
                "badge '{key}' ({size} bytes) exceeds total cache cap ({} bytes)",
                self.config.max_total_bytes
            )));
        }

        self.evict_for(size, key)?;

        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_name = format!(".tmp-{}-{seq}", std::process::id());
        let temp_path = self.config.cache_dir.join(temp_name);
        let final_path = self.config.cache_dir.join(key);

        if let Err(err) = fs::write(&temp_path, bytes) {
            let _ = fs::remove_file(&temp_path);
            return Err(AchievementsError::BadgeCache(format!(
                "failed to write temp badge file: {err}"
            )));
        }
        if let Err(err) = fs::rename(&temp_path, &final_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(AchievementsError::BadgeCache(format!(
                "failed to commit cached badge file: {err}"
            )));
        }

        Ok(final_path)
    }

    /// Computes the total size in bytes of regular non-temporary files in the
    /// cache directory.
    ///
    /// # Errors
    ///
    /// Returns [`AchievementsError::BadgeCache`] if the directory cannot be
    /// read.
    pub fn total_bytes(&self) -> Result<u64, AchievementsError> {
        let entries = self.list_entries()?;
        Ok(entries
            .iter()
            .fold(0u64, |acc, e| acc.saturating_add(e.len)))
    }

    fn evict_for(&self, incoming_size: u64, incoming_key: &str) -> Result<(), AchievementsError> {
        let mut entries = self.list_entries()?;
        let mut total = entries
            .iter()
            .filter(|e| e.name != incoming_key)
            .fold(0u64, |acc, e| acc.saturating_add(e.len));

        if total.saturating_add(incoming_size) <= self.config.max_total_bytes {
            return Ok(());
        }

        // Oldest modification time first, tie-broken deterministically by name.
        entries.sort_by(|a, b| {
            a.modified
                .cmp(&b.modified)
                .then_with(|| a.name.cmp(&b.name))
        });
        for entry in entries {
            if entry.name == incoming_key {
                continue;
            }
            if total.saturating_add(incoming_size) <= self.config.max_total_bytes {
                break;
            }
            if fs::remove_file(&entry.path).is_ok() {
                total = total.saturating_sub(entry.len);
            }
        }
        if total.saturating_add(incoming_size) > self.config.max_total_bytes {
            return Err(AchievementsError::BadgeCache(format!(
                "unable to free enough space in cache for '{incoming_key}' ({incoming_size} bytes; cap {} bytes)",
                self.config.max_total_bytes
            )));
        }
        Ok(())
    }

    fn list_entries(&self) -> Result<Vec<CacheEntry>, AchievementsError> {
        let read_dir = fs::read_dir(&self.config.cache_dir).map_err(|err| {
            AchievementsError::BadgeCache(format!("failed to read cache directory: {err}"))
        })?;
        let mut out = Vec::new();
        for item in read_dir {
            let Ok(entry) = item else {
                continue;
            };
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with(".tmp-") {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(CacheEntry {
                name,
                path,
                len: meta.len(),
                modified,
            });
        }
        Ok(out)
    }
}

struct CacheEntry {
    name: String,
    path: PathBuf,
    len: u64,
    modified: SystemTime,
}
