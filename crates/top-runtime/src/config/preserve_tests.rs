// SPDX-License-Identifier: MPL-2.0
//! What a save leaves alone: a file whose settings did not change, the type
//! of a value this build does not know, and rows inherited from the defaults.
use super::*;
use std::{fs, path::Path};

fn file(source: &str) -> (tempfile::TempDir, PathBuf, ConfigFile) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    fs::write(&path, source).unwrap();
    let config = ConfigFile::open(path.clone()).unwrap();
    (directory, path, config)
}

fn read(path: &Path) -> toml::Table {
    toml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// NaN never equals itself, but a file that holds one is still unchanged.
#[cfg(unix)]
#[test]
fn an_unchanged_save_with_a_nan_keeps_the_file() {
    use std::os::unix::fs::MetadataExt;
    let source = "version=1\nbindings=[]\ncontent_paths=[]\n[plugin]\nauto=nan\nother=[nan, 1.5]\n";
    let (_directory, path, mut config) = file(source);
    let inode = fs::metadata(&path).unwrap().ino();
    config.save().unwrap();
    assert!(!config.save_async().unwrap(), "nothing to queue");
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode, "not rewritten");

    // An edit is still written, next to the NaN and inside its table.
    config.settings.add_content_path("games".into());
    config.save().unwrap();
    let edited = source.replace("content_paths=[]", "content_paths=[\"games\"]");
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    let plugin = config.settings.extra["plugin"].as_table_mut().unwrap();
    plugin.insert("auto".into(), 2.5.into());
    config.save().unwrap();
    assert_eq!(read(&path)["plugin"]["auto"].as_float(), Some(2.5));
}

/// Every table that keeps unknown values keeps a date as a date, at any
/// depth, through loading and through a save caused by another setting.
#[test]
fn unknown_dates_keep_their_type_through_an_unrelated_save() {
    let source = r#"released = 1990-10-30T12:00:00Z
content_paths = []

[future]
anything = [{ day = 2030-01-03 }]
text = "2030-01-03"

[bios]
checked = 2030-01-04

[library_view]
seen = [07:32:00]

[retroachievements]
since = 2030-01-05

[libretro]
since = 2030-01-06

[[bindings]]
control = { Key = 40 }
port = "One"
button = "Start"
since = 2030-01-07

[[game_bindings.demo]]
port = "One"
button = "Start"
controls = [{ Key = 44 }]
since = { day = 2030-01-08 }
"#;
    let (_directory, path, mut config) = file(source);
    assert!(config.warnings().is_empty());
    let before = read(&path);
    let settings = &config.settings;
    assert!(settings.extra["future"]["anything"][0]["day"].is_datetime());
    assert!(settings.extra["future"]["text"].is_str());
    assert!(settings.bindings[0].extra["since"].is_datetime());
    assert!(settings.game_bindings["demo"][0].extra["since"]["day"].is_datetime());

    config.settings.add_content_path("games".into());
    config.save().unwrap();
    let after = read(&path);
    assert_eq!(after["content_paths"][0].as_str(), Some("games"));
    // The section also gains its known settings, which it did not state.
    assert!(after["retroachievements"]["since"].is_datetime());
    for (key, value) in &before {
        if key != "content_paths" && key != "retroachievements" {
            assert_eq!(after.get(key), Some(value), "{key}");
        }
    }
    let written = fs::read_to_string(&path).unwrap();
    assert!(!written.contains("toml_private"), "{written}");
}

/// A file without `bindings` inherits the default pad rows. Only an edit of
/// those rows writes them.
#[test]
fn inherited_pad_rows_are_written_only_when_edited() {
    let source = "[hotkeys]\ntoggle_pause = \"F2\"\n";
    let (_directory, path, mut config) = file(source);
    assert_eq!(config.settings.bindings, default_bindings());
    config
        .settings
        .hotkeys
        .insert("toggle_pause".into(), "F8".into());
    config.save().unwrap();
    let saved = read(&path);
    assert_eq!(saved["hotkeys"]["toggle_pause"].as_str(), Some("F8"));
    for &layout in Layout::ALL {
        let (key, _) = layout.config_keys().unwrap();
        assert!(!saved.contains_key(key), "{key}");
    }

    let removed = config.settings.bindings.pop().unwrap();
    config.save().unwrap();
    assert_eq!(
        read(&path)["bindings"].as_array().unwrap().len(),
        default_bindings().len() - 1
    );
    // Rows the file states stay stated, even when they equal the defaults.
    config.settings.bindings.push(removed);
    config.save().unwrap();
    assert_eq!(
        read(&path)["bindings"].as_array().unwrap().len(),
        default_bindings().len()
    );
    let reopened = ConfigFile::open(path).unwrap();
    assert_eq!(reopened.settings.bindings, default_bindings());
}

/// An explicit empty list means every row is unbound, not the defaults.
#[test]
fn an_empty_binding_list_stays_empty() {
    let (_directory, path, mut config) = file("bindings = []\n");
    assert!(config.settings.bindings.is_empty());
    config.settings.add_content_path("games".into());
    config.save().unwrap();
    assert_eq!(read(&path)["bindings"].as_array().map(Vec::len), Some(0));
    drop(config);
    assert!(ConfigFile::open(path).unwrap().settings.bindings.is_empty());
}
