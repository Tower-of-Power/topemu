// SPDX-License-Identifier: MPL-2.0
//! Offline unit and integration tests for `top-achievements`.
//!
//! All tests run without network access using an injectable mock
//! [`HttpTransport`] and synthetic media buffers (zero copyrighted ROMs or
//! disc images).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use top_achievements::{
    AchievementEvent, AchievementsError, AchievementsService, BadgeCache, BadgeCacheConfig,
    BadgeFetchAction, BadgeFetchStatus, CartridgeMedia, ContentIdentity, EligibilityDecision,
    EligibilityPolicy, EligibilityRequest, HostedCoreAllowlistEntry, HostedCoreInfo, HttpMethod,
    HttpRequest, HttpResponse, HttpTransport, ServiceConfig, UreqTransport, format_user_agent,
    hash_cartridge, hash_resident_disc, validate_badge_key, validate_badge_url,
};
use top_content::import_cooked_iso;
use top_host_api::achievements::{AchievementConsole, AchievementMemory};
use top_host_api::{EnhancementClass, IntegrityReport, entry_list};
use top_rcheevos::hash::hash_from_buffer;

const LOGIN_JSON: &str = r#"{"Success":true,"User":"TestPlayer","Token":"mock-token-secret","Score":100,"SoftcoreScore":50,"Messages":0,"AvatarUrl":"https://example.invalid/u.png","AvatarUpdatedAt":1700000000}"#;
const SETS_JSON: &str = r#"{"Success":true,"GameId":42,"Title":"Synthetic Test","ConsoleId":1,"ImageIconUrl":"https://example.invalid/00001.png","RichPresenceGameId":42,"RichPresencePatch":"","Sets":[{"AchievementSetId":1,"GameId":42,"Title":"Synthetic Test","Type":"core","ImageIconUrl":"https://example.invalid/00001.png","Achievements":[{"ID":101,"Title":"First Step","Description":"Set RAM byte 0 to 1","Flags":3,"Points":5,"MemAddr":"0xH0000=1","Author":"tester","BadgeName":"12345","Created":1700000000,"Modified":1700000000,"Type":"progression","Rarity":50.0,"RarityHardcore":25.0,"BadgeURL":"https://example.invalid/12345.png","BadgeLockedURL":"https://example.invalid/12345_lock.png"}],"Leaderboards":[]}]}"#;
const START_SESSION_JSON: &str =
    r#"{"Success":true,"Unlocks":[],"HardcoreUnlocks":[],"ServerNow":1700000001}"#;
const AWARD_JSON: &str = r#"{"Success":true,"Score":105,"SoftcoreScore":50,"AchievementID":101,"AchievementsRemaining":0}"#;
const BADGE_BYTES: &[u8] = b"\x89PNG\r\n\x1a\nsynthetic-badge";

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "top-achievements-test-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    user_agent: String,
    debug_text: String,
    saw_login_password: bool,
    saw_login_token: bool,
}

#[derive(Default)]
struct MockTransport {
    requests: Mutex<Vec<RecordedRequest>>,
}

impl MockTransport {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn recorded(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl HttpTransport for MockTransport {
    fn execute(&self, request: HttpRequest) -> HttpResponse {
        let body_text = request
            .body
            .as_deref()
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .unwrap_or("");
        let debug_text = format!("{request:?}");
        let rec = RecordedRequest {
            user_agent: request.user_agent.clone(),
            debug_text,
            saw_login_password: body_text.contains("p=super-secret-pw"),
            saw_login_token: body_text.contains("t=mock-token-secret"),
        };
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rec);

        if request.method == HttpMethod::Get && request.url.contains("badge") {
            return HttpResponse::ok(BADGE_BYTES);
        }

        let reply = if body_text.contains("r=login2") {
            LOGIN_JSON
        } else if body_text.contains("r=achievementsets") {
            SETS_JSON
        } else if body_text.contains("r=startsession") {
            START_SESSION_JSON
        } else if body_text.contains("r=awardachievement") {
            AWARD_JSON
        } else {
            r#"{"Success":true}"#
        };
        HttpResponse::ok(reply)
    }
}

struct MockMemory {
    console: Option<AchievementConsole>,
    ram: Vec<u8>,
}

impl MockMemory {
    fn new(console: Option<AchievementConsole>, size: usize) -> Self {
        Self {
            console,
            ram: vec![0u8; size],
        }
    }
}

impl AchievementMemory for MockMemory {
    fn achievement_console(&self) -> Option<AchievementConsole> {
        self.console
    }

    fn read_achievement_memory(&self, address: u32, out: &mut [u8]) -> usize {
        let Ok(start) = usize::try_from(address) else {
            return 0;
        };
        if start >= self.ram.len() {
            return 0;
        }
        let n = out.len().min(self.ram.len() - start);
        out[..n].copy_from_slice(&self.ram[start..start + n]);
        n
    }
}

fn wait_for_event<F>(service: &mut AchievementsService, predicate: F) -> Option<AchievementEvent>
where
    F: Fn(&AchievementEvent) -> bool,
{
    for _ in 0..16 {
        let events = service.drain_events();
        if let Some(found) = events.into_iter().find(|ev| predicate(ev)) {
            return Some(found);
        }
        if !service.poll_blocking_once(Duration::from_secs(2)) {
            break;
        }
    }
    service.drain_events().into_iter().find(predicate)
}

fn wait_for_event_with_memory<F>(
    service: &mut AchievementsService,
    memory: &dyn AchievementMemory,
    predicate: F,
) -> Option<AchievementEvent>
where
    F: Fn(&AchievementEvent) -> bool,
{
    for _ in 0..16 {
        let events = service.drain_events();
        if let Some(found) = events.into_iter().find(|ev| predicate(ev)) {
            return Some(found);
        }
        if !service.poll_blocking_once(Duration::from_secs(2)) {
            break;
        }
        // `allow_background_memory_reads` is disabled, so `rcheevos` finishes
        // game activation during `do_frame` using live memory.
        service.do_frame(memory);
    }
    service.drain_events().into_iter().find(predicate)
}

fn test_config(build_id: &str, release_approved: bool) -> ServiceConfig {
    let mut cfg = ServiceConfig::new("0.1.0");
    "Linux".clone_into(&mut cfg.os_label);
    cfg.api_host = Some("https://ra.example.invalid".to_owned());
    cfg.policy = EligibilityPolicy::new()
        .with_native_build(build_id)
        .with_release_approval(release_approved);
    cfg
}

#[test]
fn canonical_user_agent_format() {
    assert_eq!(
        format_user_agent("0.0.32-dev", "Linux", "rcheevos/12.5.0"),
        "TopEmu/0.0.32-dev (Linux) rcheevos/12.5.0"
    );
    let mock = MockTransport::new();
    let cfg = test_config("native-1", true);
    let service = AchievementsService::with_transport(cfg, mock).expect("create service");
    assert_eq!(service.user_agent(), "TopEmu/0.1.0 (Linux) rcheevos/12.5");
}

#[test]
fn password_login_token_login_and_logout_redact_secrets() {
    let mock = MockTransport::new();
    let mut service = AchievementsService::with_transport(
        test_config("native-1", true),
        Arc::clone(&mock) as Arc<dyn HttpTransport>,
    )
    .expect("create service");

    service
        .login_with_password("TestPlayer", "super-secret-pw")
        .expect("start password login");
    let logged_in = wait_for_event(&mut service, |ev| {
        matches!(ev, AchievementEvent::LoggedIn { .. })
    })
    .expect("LoggedIn event");

    let event_debug = format!("{logged_in:?}");
    assert!(!event_debug.contains("mock-token-secret"));
    assert!(event_debug.contains("<redacted>"));

    let snap = service.snapshot();
    let snap_debug = format!("{snap:?}");
    assert!(!snap_debug.contains("super-secret-pw"));
    assert!(!snap_debug.contains("mock-token-secret"));
    let account = snap.account.expect("account snapshot");
    assert_eq!(account.username, "TestPlayer");
    assert_eq!(account.score_hardcore, 100);
    assert_eq!(account.score_softcore, 50);

    let recorded = mock.recorded();
    assert!(!recorded.is_empty());
    assert!(recorded[0].saw_login_password);
    assert!(!recorded[0].debug_text.contains("super-secret-pw"));
    assert_eq!(recorded[0].user_agent, "TopEmu/0.1.0 (Linux) rcheevos/12.5");

    service.logout();
    assert!(service.current_user().is_none());
    let logout_ev = service.drain_events();
    assert!(
        logout_ev
            .iter()
            .any(|e| matches!(e, AchievementEvent::LoggedOut))
    );

    service
        .login_with_token("TestPlayer", "mock-token-secret")
        .expect("start token login");
    let token_ev = wait_for_event(&mut service, |ev| {
        matches!(ev, AchievementEvent::LoggedIn { .. })
    })
    .expect("token LoggedIn event");
    assert!(format!("{token_ev:?}").contains("<redacted>"));
    assert!(mock.recorded().iter().any(|r| r.saw_login_token));
}

#[test]
fn cartridge_and_synthetic_disc_hashing_and_unsupported_console() {
    let base_rom = b"base-rom-bytes-0123456789";
    let patched_rom = b"patched-rom-bytes-abcdef";
    let base_hash = hash_cartridge(
        AchievementConsole::MegaDrive,
        &CartridgeMedia {
            bytes: base_rom,
            path_hint: Some("game.md"),
            is_patched: false,
        },
    )
    .expect("base cart hash");
    let patched_hash = hash_cartridge(
        AchievementConsole::MegaDrive,
        &CartridgeMedia {
            bytes: patched_rom,
            path_hint: Some("game.md"),
            is_patched: true,
        },
    )
    .expect("patched cart hash");
    assert_ne!(base_hash, patched_hash);
    assert_eq!(
        patched_hash,
        hash_from_buffer(AchievementConsole::MegaDrive.console_id(), patched_rom)
            .expect("expected md5")
    );

    // Unhashed virtual entry must be refused (ADR-0005 §10.5).
    let mock = MockTransport::new();
    let mut service = AchievementsService::with_transport(test_config("native-1", true), mock)
        .expect("create service");
    let virtual_id = ContentIdentity::unhashed_virtual("virtual-patch");
    let virtual_req = EligibilityRequest {
        build_id: "native-1",
        console: Some(AchievementConsole::MegaDrive),
        content: &virtual_id,
        entries: &[],
        hardcore_blocker: None,
        hosted_core: None,
    };
    let err = service
        .load_cartridge(
            &virtual_req,
            &CartridgeMedia {
                bytes: &[],
                path_hint: None,
                is_patched: true,
            },
        )
        .expect_err("unhashed virtual must fail");
    assert!(matches!(
        err,
        AchievementsError::VirtualContentRefused { .. }
    ));

    // Console None (e.g., Mega LD / LaserActive) must be explicitly refused.
    let valid_id = ContentIdentity::from_resolved_bytes("megald", base_rom, false);
    let none_req = EligibilityRequest {
        build_id: "native-1",
        console: None,
        content: &valid_id,
        entries: &[],
        hardcore_blocker: None,
        hosted_core: None,
    };
    let err = service
        .load_cartridge(
            &none_req,
            &CartridgeMedia {
                bytes: base_rom,
                path_hint: None,
                is_patched: false,
            },
        )
        .expect_err("None console must fail");
    assert_eq!(err, AchievementsError::UnsupportedConsole);

    // Synthetic Sega CD / 32X CD (console 9) cooked ISO hashing via top-content.
    let mut sector0 = vec![0u8; 2048];
    sector0[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
    sector0[0x100..0x108].copy_from_slice(b"TOPEMUCD");
    let disc = import_cooked_iso(&sector0).expect("import synthetic cooked iso");
    let disc_hash =
        hash_resident_disc(AchievementConsole::SegaCd, &disc).expect("hash synthetic sega cd");
    let expected = hash_from_buffer(AchievementConsole::MegaDrive.console_id(), &sector0[..512])
        .expect("md5 of 512-byte disc header");
    assert_eq!(disc_hash, expected);
}

#[test]
fn achievement_trigger_reset_event_pause_gate_and_softcore_progress() {
    let mock = MockTransport::new();
    let mut service = AchievementsService::with_transport(test_config("native-1", true), mock)
        .expect("create service");
    service
        .login_with_token("TestPlayer", "mock-token-secret")
        .expect("login");
    wait_for_event(&mut service, |ev| {
        matches!(ev, AchievementEvent::LoggedIn { .. })
    })
    .expect("logged in");

    let rom = b"synthetic-game-rom";
    let content = ContentIdentity::from_resolved_bytes("game.md", rom, false);
    let req = EligibilityRequest {
        build_id: "native-1",
        console: Some(AchievementConsole::MegaDrive),
        content: &content,
        entries: &[],
        hardcore_blocker: None,
        hosted_core: None,
    };

    // Start in Softcore mode to test progress serialization round-trip and
    // RC_CLIENT_EVENT_RESET when switching to Hardcore mid-game.
    let mut mem = MockMemory::new(Some(AchievementConsole::MegaDrive), 0x20000);
    service.set_hardcore_preference(false);
    let _hash = service
        .load_cartridge(
            &req,
            &CartridgeMedia {
                bytes: rom,
                path_hint: Some("game.md"),
                is_patched: false,
            },
        )
        .expect("load cartridge");
    wait_for_event_with_memory(&mut service, &mem, |ev| {
        matches!(ev, AchievementEvent::GameLoaded { .. })
    })
    .expect("game loaded");

    // Softcore pause is never throttled.
    assert_eq!(service.can_pause(), Ok(()));
    service.do_frame(&mem);
    assert_eq!(service.can_pause(), Ok(()));

    // Softcore progress serialization round-trip succeeds.
    let saved = service
        .serialize_progress()
        .expect("softcore progress bytes");
    assert!(!saved.is_empty());
    service
        .deserialize_progress(&saved)
        .expect("softcore progress restore");

    // Switching Softcore -> Hardcore mid-game emits ResetRequired.
    service.set_hardcore(true);
    let reset_events = service.drain_events();
    assert!(
        reset_events
            .iter()
            .any(|ev| matches!(ev, AchievementEvent::ResetRequired))
    );

    // Hardcore refuses progress serialization/deserialization.
    assert!(service.serialize_progress().is_none());
    assert!(matches!(
        service.deserialize_progress(&saved),
        Err(AchievementsError::HardcoreRestricted(_))
    ));

    // Acknowledge reset and verify Hardcore pause rate limiting.
    service.reset();
    assert_eq!(service.can_pause(), Ok(()));
    assert_eq!(service.can_pause(), Ok(()));
    service.do_frame(&mem);
    assert_eq!(service.can_pause(), Err(19));
    for _ in 0..19 {
        service.do_frame(&mem);
    }
    assert_eq!(service.can_pause(), Ok(()));

    // Setting RAM byte 0 to 1 triggers achievement 101.
    mem.ram[0] = 1;
    service.do_frame(&mem);
    let unlocked = wait_for_event(&mut service, |ev| {
        matches!(ev, AchievementEvent::AchievementUnlocked { .. })
    })
    .expect("AchievementUnlocked event");
    match unlocked {
        AchievementEvent::AchievementUnlocked {
            achievement,
            hardcore,
        } => {
            assert_eq!(achievement.id, 101);
            assert!(hardcore);
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[test]
#[allow(clippy::too_many_lines)] // Covers native, integrity, and Q19 hosted-core rules together.
fn eligibility_policy_enforces_integrity_and_q19_hosted_allowlist() {
    let rom = b"abc";
    let content = ContentIdentity::from_resolved_bytes("test.md", rom, false);
    let policy = EligibilityPolicy::new()
        .with_native_build("topemu-1.0")
        .with_release_approval(true);

    // Clean native approved build passes.
    let ok = policy.evaluate(&EligibilityRequest {
        build_id: "topemu-1.0",
        console: Some(AchievementConsole::MegaDrive),
        content: &content,
        entries: &[],
        hardcore_blocker: None,
        hosted_core: None,
    });
    assert_eq!(ok, EligibilityDecision::HardcoreAllowed);

    // FinalPresentation remains allowed.
    let final_pres = IntegrityReport {
        options: Vec::new(),
        hacks: Vec::new(),
        enhancements: vec![EnhancementClass::FinalPresentation],
    };
    assert_eq!(
        policy.evaluate(&EligibilityRequest {
            build_id: "topemu-1.0",
            console: Some(AchievementConsole::MegaDrive),
            content: &content,
            entries: &entry_list(&[], &final_pres),
            hardcore_blocker: None,
            hosted_core: None,
        }),
        EligibilityDecision::HardcoreAllowed
    );

    // MachineAltering refused for Hardcore (Softcore still allowed).
    let machine_alt = IntegrityReport {
        options: Vec::new(),
        hacks: Vec::new(),
        enhancements: vec![EnhancementClass::MachineAltering],
    };
    let decision = policy.evaluate(&EligibilityRequest {
        build_id: "topemu-1.0",
        console: Some(AchievementConsole::MegaDrive),
        content: &content,
        entries: &entry_list(&[], &machine_alt),
        hardcore_blocker: None,
        hosted_core: None,
    });
    assert!(matches!(decision, EligibilityDecision::SoftcoreOnly { .. }));
    assert!(decision.softcore_allowed());
    assert!(!decision.hardcore_allowed());

    // InformedPresentation refused for Hardcore.
    let informed = IntegrityReport {
        options: Vec::new(),
        hacks: Vec::new(),
        enhancements: vec![EnhancementClass::InformedPresentation],
    };
    assert!(matches!(
        policy.evaluate(&EligibilityRequest {
            build_id: "topemu-1.0",
            console: Some(AchievementConsole::MegaDrive),
            content: &content,
            entries: &entry_list(&[], &informed),
            hardcore_blocker: None,
            hosted_core: None,
        }),
        EligibilityDecision::SoftcoreOnly { .. }
    ));

    // The host's own reason refuses Hardcore with an empty list.
    let blocked = policy.evaluate(&EligibilityRequest {
        build_id: "topemu-1.0",
        console: Some(AchievementConsole::MegaDrive),
        content: &content,
        entries: &[],
        hardcore_blocker: Some("Rewind is enabled."),
        hosted_core: None,
    });
    assert!(blocked.softcore_allowed());
    assert_eq!(blocked.reason(), Some("Rewind is enabled."));

    // Unknown/empty hosted core is NOT approved despite rc_libretro returning
    // allowed for empty names (ADR-0006 Q19).
    let unknown_hosted = HostedCoreInfo {
        library_name: String::new(),
        build_id: "unknown-1".to_owned(),
        settings: Vec::new(),
    };
    assert!(matches!(
        policy.evaluate(&EligibilityRequest {
            build_id: "topemu-1.0",
            console: Some(AchievementConsole::MegaDrive),
            content: &content,
            entries: &[],
            hardcore_blocker: None,
            hosted_core: Some(&unknown_hosted),
        }),
        EligibilityDecision::SoftcoreOnly { .. }
    ));

    // Even when explicitly allowlisted, rc_libretro disallowed settings still
    // block Hardcore.
    let hosted_policy = policy.with_hosted_core(HostedCoreAllowlistEntry {
        library_name: "Genesis Plus GX".to_owned(),
        build_id: "gpgx-pinned".to_owned(),
        console: AchievementConsole::MegaDrive,
    });
    let bad_setting_core = HostedCoreInfo {
        library_name: "Genesis Plus GX".to_owned(),
        build_id: "gpgx-pinned".to_owned(),
        settings: vec![("genesis_plus_gx_region_detect".to_owned(), "pal".to_owned())],
    };
    assert!(matches!(
        hosted_policy.evaluate(&EligibilityRequest {
            build_id: "topemu-1.0",
            console: Some(AchievementConsole::MegaDrive),
            content: &content,
            entries: &[],
            hardcore_blocker: None,
            hosted_core: Some(&bad_setting_core),
        }),
        EligibilityDecision::SoftcoreOnly { .. }
    ));

    // Release approval gate defaults to false (ADR-0022 §5).
    let unapproved_release = EligibilityPolicy::new().with_native_build("topemu-1.0");
    assert!(matches!(
        unapproved_release.evaluate(&EligibilityRequest {
            build_id: "topemu-1.0",
            console: Some(AchievementConsole::MegaDrive),
            content: &content,
            entries: &[],
            hardcore_blocker: None,
            hosted_core: None,
        }),
        EligibilityDecision::SoftcoreOnly { .. }
    ));
}

#[test]
fn badge_cache_validation_dedup_bounds_and_worker_download() {
    assert!(validate_badge_key("12345.png").is_ok());
    assert!(validate_badge_key("../evil.png").is_err());
    assert!(validate_badge_key("sub/dir.png").is_err());
    assert!(validate_badge_key(".hidden").is_err());
    assert!(validate_badge_key("trailing.").is_err());
    assert!(validate_badge_key("").is_err());
    assert!(validate_badge_url("https://example.invalid/a.png", false).is_ok());
    assert!(validate_badge_url("https://", false).is_err());
    assert!(validate_badge_url("https:///path", false).is_err());
    assert!(validate_badge_url("http://example.invalid/a.png", false).is_err());

    let dir = TempDir::new("badge-cache");
    let mut cache = BadgeCache::new(BadgeCacheConfig {
        cache_dir: dir.path.clone(),
        max_bytes_per_badge: 10,
        max_total_bytes: 16,
    })
    .expect("create badge cache");

    // First fetch is scheduled; second is deduplicated.
    assert!(matches!(
        cache.begin_fetch("a.png", "https://example.invalid/a.png", false),
        BadgeFetchAction::Fetch { .. }
    ));
    assert_eq!(
        cache.begin_fetch("a.png", "https://example.invalid/a.png", false),
        BadgeFetchAction::AlreadyInFlight
    );
    assert_eq!(cache.in_flight_count(), 1);

    // Oversized badge rejected and clears in-flight state.
    assert!(cache.finish_fetch("a.png", &[1u8; 11]).is_err());
    assert_eq!(cache.in_flight_count(), 0);

    // Store two 9-byte badges in a 16-byte cache -> first evicted.
    let path_a = cache.finish_fetch("a.png", &[1u8; 9]).expect("cache a");
    assert!(path_a.is_file());
    let path_b = cache.finish_fetch("b.png", &[2u8; 9]).expect("cache b");
    assert!(path_b.is_file());
    assert!(cache.total_bytes().expect("total bytes") <= 16);

    // Async badge download through AchievementsService worker thread.
    let worker_dir = TempDir::new("badge-worker");
    let mock = MockTransport::new();
    let mut cfg = test_config("native-1", true);
    cfg.badge_cache = Some(BadgeCacheConfig::new(&worker_dir.path));
    let mut service =
        AchievementsService::with_transport(cfg, mock).expect("create service with badge cache");

    assert_eq!(
        service
            .request_badge("12345.png", "https://example.invalid/badge/12345.png")
            .expect("queue badge"),
        BadgeFetchStatus::Queued
    );
    assert_eq!(
        service
            .request_badge("12345.png", "https://example.invalid/badge/12345.png")
            .expect("dedup badge"),
        BadgeFetchStatus::AlreadyInFlight
    );

    let ready = wait_for_event(&mut service, |ev| {
        matches!(ev, AchievementEvent::BadgeReady { .. })
    })
    .expect("BadgeReady event");
    match ready {
        AchievementEvent::BadgeReady { key, path } => {
            assert_eq!(key, "12345.png");
            assert_eq!(fs::read(path).expect("read cached badge"), BADGE_BYTES);
        }
        other => panic!("unexpected event: {other:?}"),
    }
    assert!(matches!(
        service
            .request_badge("12345.png", "https://example.invalid/badge/12345.png")
            .expect("cached badge"),
        BadgeFetchStatus::Cached(_)
    ));
}

#[test]
fn ureq_transport_rejects_insecure_http_by_default() {
    let transport = UreqTransport::new(false, Duration::from_secs(1));
    let resp = transport.execute(HttpRequest {
        url: "http://example.invalid/api".to_owned(),
        method: HttpMethod::Get,
        body: None,
        content_type: None,
        user_agent: "TopEmu/0.1.0 (Linux) rcheevos/12.5.0".to_owned(),
        max_response_bytes: 1024,
    });
    assert_eq!(resp.status_code, HttpResponse::CLIENT_ERROR);
}
