// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "top-config-async-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn audio_buffer_targets_round_trip_and_default_is_omitted() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    for target in AudioBufferTarget::ALL {
        let source = format!(
            "version = 1\naudio_buffer_target = \"{}\" # keep\n",
            target.key()
        );
        fs::write(&path, &source).unwrap();
        let mut config = ConfigFile::open(path.clone()).unwrap();
        assert!(config.warnings().is_empty());
        assert_eq!(config.settings.audio_buffer_target, target);
        let encoded = toml::to_string(&config.settings).unwrap();
        assert_eq!(
            encoded.contains("audio_buffer_target"),
            !target.is_default()
        );
        let decoded: Config = toml::from_str(&encoded).unwrap();
        assert_eq!(decoded.audio_buffer_target, target);
        config.settings.save_diagnostic_logs = true;
        config.save_preserving_defaults().unwrap();
        assert!(fs::read_to_string(&path).unwrap().starts_with(&source));
    }
}

#[test]
fn a_syntax_error_says_where_it_is_and_does_not_quote_the_line() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    for value in ["dummysecret", "\"dummysecret", "'dummysecret\" x"] {
        let source = format!("version = 1\n[retroachievements]\ntoken = {value}\n");
        fs::write(&path, source).unwrap();
        let Err(error) = ConfigFile::open(path.clone()) else {
            panic!("{value} was read");
        };
        let text = error.to_string();
        assert!(text.contains(" at line "), "{text}");
        assert!(!text.contains("dummysecret"), "{text}");
    }
}

#[test]
fn malformed_audio_buffer_targets_warn_and_survive_unrelated_edits() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    for value in ["99", "\"bogus\"", "{ bad = true }"] {
        let source = format!("version = 1\naudio_buffer_target = {value} # keep\n");
        fs::write(&path, &source).unwrap();
        let mut config = ConfigFile::open(path.clone()).unwrap();
        assert!(matches!(
            config.warnings(),
            [ConfigWarning::AudioBufferTarget]
        ));
        assert_eq!(config.settings.audio_buffer_target, AudioBufferTarget::Ms60);
        config.settings.save_diagnostic_logs = true;
        config.save().unwrap();
        assert!(fs::read_to_string(&path).unwrap().starts_with(&source));
        config.settings.audio_buffer_target = AudioBufferTarget::Ms40;
        config.save().unwrap();
        let reopened = ConfigFile::open(path.clone()).unwrap();
        assert!(reopened.warnings().is_empty());
        assert_eq!(
            reopened.settings.audio_buffer_target,
            AudioBufferTarget::Ms40
        );
    }
}

#[test]
fn async_save_never_waits_for_io_and_quit_flushes_the_latest_snapshot() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let source = "# preserved\nversion = 1\nfuture = 'kept'\n";
    fs::write(&path, source).unwrap();
    let mut config = ConfigFile::open(path.clone()).unwrap();
    config.worker.take().unwrap().close().unwrap();
    let (entered_tx, entered) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let calls = Arc::new(AtomicUsize::new(0));
    let writes = calls.clone();
    let (worker, _) = SaveWorker::start_with(path.clone(), move |path, bytes| {
        if writes.fetch_add(1, Ordering::Relaxed) == 0 {
            entered_tx.send(()).unwrap();
            // A broken synchronous save implementation fails instead of hanging.
            released.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        crate::atomic_replace(path, bytes)
    })
    .unwrap();
    config.worker = Some(worker);
    config.settings.master_volume = crate::MasterVolume::new(175, false);
    assert!(config.save_async().unwrap());
    entered.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(
        !config.poll_save().unwrap(),
        "poll must return while I/O is blocked"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    config.settings.master_volume = crate::MasterVolume::new(195, true);
    config
        .settings
        .options
        .insert("md_region".into(), "eu".into());
    assert!(
        !config.save_async().unwrap(),
        "only one snapshot may be in flight"
    );
    release.send(()).unwrap();
    config.save().unwrap(); // The same final flush used by desktop shutdown.
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    let read = ConfigFile::open(path.clone()).unwrap();
    assert_eq!(
        read.settings.master_volume,
        crate::MasterVolume::new(195, true)
    );
    assert_eq!(read.settings.options["md_region"], "eu");
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .starts_with("# preserved\n")
    );
    assert_eq!(read.settings.extra["future"].as_str(), Some("kept"));
}

#[test]
fn async_save_failures_leave_the_snapshot_dirty_and_retryable() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let mut config = ConfigFile::open(path.clone()).unwrap();
    config.worker.take().unwrap().close().unwrap();
    let mut fail = true;
    let (worker, _) = SaveWorker::start_with(path.clone(), move |path, bytes| {
        if std::mem::take(&mut fail) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        crate::atomic_replace(path, bytes)
    })
    .unwrap();
    config.worker = Some(worker);
    config.settings.master_volume = crate::MasterVolume::new(85, false);
    config.save_async().unwrap();
    assert_eq!(
        config.wait_save().unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(config.saved.is_none());
    assert!(config.poll_save().unwrap());
    config.save().unwrap();
    assert_eq!(
        ConfigFile::open(path)
            .unwrap()
            .settings
            .master_volume
            .percent(),
        85
    );
}

#[test]
fn async_save_also_writes_game_layers_on_the_io_thread() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let key = "a".repeat(64);
    fs::write(
        &path,
        format!("version = 1\n[game_options.{key}]\nmd_region = 'us'\n"),
    )
    .unwrap();
    let mut config = ConfigFile::open_desktop(path.clone()).unwrap();
    config.worker.take().unwrap().close().unwrap();
    let frame_thread = std::thread::current().id();
    let writes = Arc::new(AtomicUsize::new(0));
    let count = writes.clone();
    let (worker, _) = SaveWorker::start_with(path.clone(), move |path, bytes| {
        assert_ne!(std::thread::current().id(), frame_thread);
        count.fetch_add(1, Ordering::Relaxed);
        crate::atomic_replace(path, bytes)
    })
    .unwrap();
    config.worker = Some(worker);
    config.settings.master_volume = crate::MasterVolume::new(120, false);
    config.save_async().unwrap();
    config.wait_save().unwrap();
    assert_eq!(writes.load(Ordering::Relaxed), 2);
    assert!(
        scratch
            .0
            .join("Games")
            .join(format!("{key}.toml"))
            .is_file()
    );
    assert_eq!(
        ConfigFile::open_desktop(path)
            .unwrap()
            .settings
            .game_options[&key]["md_region"],
        "us"
    );
}

#[test]
fn preload_game_in_ram_round_trips_and_is_omitted_when_off() {
    let scratch = Scratch::new();
    let path = scratch.0.join("config.toml");
    let original = "version = 1\nlanguage = \"de\" # keep\n";
    fs::write(&path, original).unwrap();
    let mut config = ConfigFile::open(path.clone()).unwrap();
    assert!(!config.settings.preload_game_in_ram);
    config.save_preserving_defaults().unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    config.settings.preload_game_in_ram = true;
    config.save_preserving_defaults().unwrap();
    let mut reopened = ConfigFile::open(path.clone()).unwrap();
    assert!(reopened.settings.preload_game_in_ram);
    reopened.settings.preload_game_in_ram = false;
    reopened.save_preserving_defaults().unwrap();
    assert!(
        !fs::read_to_string(&path)
            .unwrap()
            .contains("preload_game_in_ram")
    );
    assert!(!ConfigFile::open(path).unwrap().settings.preload_game_in_ram);
}
