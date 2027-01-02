// SPDX-License-Identifier: MPL-2.0
use super::*;
use serde_json::{Value, json};
use sha1::Sha1;
use std::path::Path;

pub(crate) fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha1::digest(data))
}

fn dump(hash: &str, size: usize) -> Value {
    json!({"sha1":hash,"crc32":"00abcdef","md5":"0".repeat(32),"size_bytes":size})
}
fn entry(name: &str, issue: u64, base: &str, patch: &[u8], result: &[u8]) -> Value {
    json!({"url":format!("{ROOT}hacks/example/hack.toml"),"data":{
        "schema_version":1,"id":"example","name":name,"author":"Fixture Studio","version":"1.0",
        "description":"A new color palette for the original stages.","permission":"Test fixture",
        "issue_number":4,"issue_url":"https://github.com/Tower-of-Power/games/issues/4",
        "game_issue":issue,"screenshots":[],
        "base":dump(base,result.len()),"result":dump(&hash(result),result.len()),
        "patch":{"file":format!("{ROOT}hacks/example/test.ips"),"format":"ips","sha1":hash(patch)}
    }})
}

pub(super) fn cache_file(dir: &Path, url: &str, bytes: &[u8]) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join(format!("{:x}", Sha256::digest(url))), bytes).unwrap();
}

pub(crate) fn fixture(dir: &Path, base: &[u8]) -> Vec<u8> {
    let patch = b"PATCH\x00\x01\x70\x00\x01ZEOF";
    let mut result = base.to_owned();
    result[0x170] = b'Z';
    let compatible = hash(base);
    let incompatible = "a".repeat(40);
    let compat = json!({"schema_version":1,"system":"md","games":{
        &compatible:{"issue_number":1, "title":"Color Quest", "state":"future-value"},
        &incompatible:{"issue_number":1, "title":"Color Quest (Japan)"},
        "malformed-key":{}, "b".repeat(40):{"issue_number":0, "title":true}
    }});
    let mut arcade = entry("Arcade colors", 1, &compatible, patch, &result);
    let screenshot = format!("{ROOT}hacks/example/stage.png");
    arcade["data"]["screenshots"] = json!([screenshot]);
    cache_file(
        dir,
        &screenshot,
        include_bytes!("../../tests/fixtures/color-quest.png"),
    );
    let mut alternate = entry("Alternate edition", 1, &incompatible, patch, &result);
    alternate["data"]["id"] = json!("alternate");
    let hacks = json!({"schema_version":1,"system":"md","games":{
        &compatible:[arcade,entry("Another family",2,&compatible,patch,&result)],
        &incompatible:[alternate]}});
    cache_file(
        dir,
        &format!("{ROOT}compat/md.json"),
        &serde_json::to_vec(&compat).unwrap(),
    );
    cache_file(
        dir,
        &format!("{ROOT}index/hacks/md.json"),
        &serde_json::to_vec(&hacks).unwrap(),
    );
    cache_file(dir, &format!("{ROOT}hacks/example/test.ips"), patch);
    result
}

/// One compatibility record with a title and a play picture for each hash.
pub(crate) fn records(dir: &Path, system: &str, hashes: &[String]) {
    let games = |record: fn(&str, &str) -> Value| {
        let games: serde_json::Map<_, _> = hashes
            .iter()
            .map(|hash| (hash.clone(), record(system, hash)))
            .collect();
        serde_json::to_vec(&json!({"schema_version":1,"system":system,"games":games})).unwrap()
    };
    let compat = games(|_, hash| json!({"title":format!("Record {hash}"),"state":"ingame"}));
    let media = games(|system, hash| {
        let play = format!("{ROOT}media/{system}/{hash}/play.png");
        json!([{"data":{"screenshots":[play]}}])
    });
    cache_file(dir, &format!("{ROOT}compat/{system}.json"), &compat);
    cache_file(dir, &format!("{ROOT}index/media/{system}.json"), &media);
}

#[test]
fn matching_uses_the_canonical_issue_then_base_digest() {
    let dir = tempfile::tempdir().unwrap();
    let base = vec![0; 512];
    fixture(dir.path(), &base);
    let cache = Cache::new(dir.path().into(), Arc::new(AtomicBool::new(false)));
    let entries = lookup(&cache, "md", &hash(&base)).unwrap();
    assert_eq!(
        entries.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
        ["Arcade colors", "Alternate edition"]
    );
    assert_eq!(
        entries[1].base_title.as_deref(),
        Some("Color Quest (Japan)")
    );
    assert!(lookup(&cache, "md", &"f".repeat(40)).unwrap().is_empty());

    // A hack's exact base can identify its family before compat lists that dump.
    cache_file(
        dir.path(),
        &format!("{ROOT}compat/md.json"),
        br#"{"schema_version":1,"system":"md","games":{}}"#,
    );
    let entries = lookup(&cache, "md", &"a".repeat(40)).unwrap();
    assert_eq!(
        entries.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
        ["Alternate edition", "Arcade colors"]
    );
    assert!(entries[0].base_title.is_none());

    // So does a dump that compat lists without an issue, and its title is used.
    cache_file(
        dir.path(),
        &format!("{ROOT}compat/md.json"),
        &serde_json::to_vec(&json!({"schema_version":1,"system":"md","games":{
            "a".repeat(40):{"title":"Color Quest (Japan)"},
        }}))
        .unwrap(),
    );
    let entries = lookup(&cache, "md", &"a".repeat(40)).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0].base_title.as_deref(),
        Some("Color Quest (Japan)")
    );
}

#[test]
fn tdo_catalogue_uses_disc_hashes_and_ignores_single_file_rom_patches() {
    let dir = tempfile::tempdir().unwrap();
    let key = "a".repeat(40);
    let compat = json!({"schema_version":1,"system":"tdo","games":{
        &key:{"issue_number":1, "title":"Fixture 3DO", "state":"playable"},
    }});
    let cheats = json!({"schema_version":1,"system":"tdo","games":{
        &key:[{"data":{"cheats":[
            {"name":"Fixture RAM", "type":"ram", "codes":["00200000:1234"], "validated_sha1":&key},
            {"name":"Serving hash only", "type":"ram", "codes":["00000010:45"]},
            {"name":"Wrong disc", "type":"ram", "codes":["00001000:ff"], "validated_sha1":"b".repeat(40)}
        ]}}],
    }});
    let music = json!({"schema_version":1,"system":"tdo","games":{
        &key:[{"data":{"tracks":[{"command":2,"name":"Fixture Theme"}]}}],
    }});
    let hacks = json!({"schema_version":1,"system":"tdo","games":{
        &key:[entry("Fixture IPS", 1, &key, b"patch", b"rom")],
    }});
    for (path, data) in [
        ("compat/tdo.json", compat),
        ("index/cheats/tdo.json", cheats),
        ("index/music/tdo.json", music),
        ("index/hacks/tdo.json", hacks),
    ] {
        cache_file(
            dir.path(),
            &format!("{ROOT}{path}"),
            &serde_json::to_vec(&data).unwrap(),
        );
    }
    let cache = Cache::new(dir.path().into(), Arc::new(AtomicBool::new(false)));
    let records = library_records(&cache, TDO);
    let record = &records[&[0xaa; 20]];
    assert!(record.compatibility.is_some());
    assert_eq!(
        record
            .cheats
            .iter()
            .map(|cheat| cheat.name.as_str())
            .collect::<Vec<_>>(),
        ["Fixture RAM", "Serving hash only"],
    );
    assert_eq!(record.tracks[0].command, 2);
    // The games schema has no disc patch format. Even a well-formed IPS
    // record with the exact data-track SHA-1 cannot be offered for launch.
    assert!(record.hacks.is_empty());
    assert!(lookup(&cache, TDO, &key).unwrap().is_empty());
}

#[test]
fn cache_refresh_is_atomic_and_stale_entries_survive_a_failed_request() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into(), Arc::new(AtomicBool::new(true)));
    let url = format!("{ROOT}test.json");
    let parse = |b: &[u8]| serde_json::from_slice::<u64>(b).map_err(io::Error::other);
    let get = |fetch: fn() -> io::Result<Vec<u8>>| cache.get_with(&url, 100, parse, fetch);
    assert_eq!(get(|| Ok(b"1".to_vec())).unwrap(), 1);
    assert_eq!(get(|| panic!("fresh cache hit")).unwrap(), 1);
    let path = dir.path().join(format!("{:x}", Sha256::digest(&url)));
    fs::File::open(&path)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    assert_eq!(get(|| Ok(b"broken".to_vec())).unwrap(), 1);
    assert_eq!(get(|| Err(io::Error::other("timeout"))).unwrap(), 1);
    assert_eq!(get(|| Ok(b"2".to_vec())).unwrap(), 2);
    cache.online.store(false, Ordering::Release);
    assert_eq!(get(|| panic!("offline")).unwrap(), 2);
    fs::remove_file(path).unwrap();
    assert_eq!(
        get(|| panic!("offline miss")).unwrap_err().to_string(),
        "The online game database is off. Turn it on in Settings › Library to look for ROM hacks."
    );
}

#[test]
fn the_cache_drops_its_oldest_downloads_past_the_budget() {
    let dir = tempfile::tempdir().unwrap();
    let online = Arc::new(AtomicBool::new(true));
    let mut cache = Cache::new(dir.path().into(), online.clone());
    cache.budget = 100;
    let url = |name: &str| format!("{ROOT}hacks/example/{name}.png");
    let path = |name: &str| dir.path().join(format!("{:x}", Sha256::digest(url(name))));
    let length = |bytes: &[u8]| -> io::Result<usize> { Ok(bytes.len()) };
    let age = |path: &Path, hours: u64| {
        let time = std::time::SystemTime::now() - Duration::from_secs(hours * 3600);
        // Windows changes the time only through a handle that can write.
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    };
    for (name, hours) in [("old", 9), ("middle", 6), ("new", 3)] {
        cache_file(dir.path(), &url(name), &[0; 30]);
        age(&path(name), hours);
    }
    // Files the cache did not name are neither counted nor removed.
    let notes = dir.path().join("notes.txt");
    fs::write(&notes, [0_u8; 500]).unwrap();
    age(&notes, 90);
    // An interrupted write leaves its temporary file; another may be running.
    let entry = "a".repeat(64);
    let abandoned = dir.path().join(format!(".{entry}.1.0.tmp"));
    let running = dir.path().join(format!(".{entry}.1.1.tmp"));
    fs::write(&abandoned, [0_u8; 30]).unwrap();
    age(&abandoned, 2);
    fs::write(&running, [0_u8; 30]).unwrap();

    // A write that fails still answers, and evicts nothing.
    fs::create_dir(path("blocked")).unwrap();
    let get = |name: &str| cache.get_with(&url(name), 100, length, || Ok(vec![0; 30]));
    assert_eq!(get("blocked").unwrap(), 30);
    assert!(
        ["old", "middle", "new"]
            .iter()
            .all(|name| path(name).is_file())
    );
    assert!(abandoned.is_file());

    assert_eq!(get("latest").unwrap(), 30);
    assert!(!path("old").exists());
    assert!(
        ["middle", "new", "latest"]
            .iter()
            .all(|name| path(name).is_file())
    );
    assert!(notes.is_file() && running.is_file() && !abandoned.exists());

    online.store(false, Ordering::Release);
    assert_eq!(get("middle").unwrap(), 30);
    assert!(get("old").is_err());
}

#[test]
fn rejects_invalid_index_and_hack_fields_before_use() {
    let key = "a".repeat(40);
    let original = entry("Example", 1, &key, b"patch", b"rom");
    for (field, bad) in [
        ("/data/game_issue", json!(0)),
        ("/data/base/sha1", json!("f".repeat(40))),
        ("/data/patch/sha1", json!("INVALID")),
        ("/data/patch/file", json!("http://example.org/patch")),
        ("/data/base/crc32", json!("wrong")),
        (
            "/data/screenshots",
            json!(["https://example.org/outside.png"]),
        ),
        ("/data/name", json!("")),
        ("/data/version", json!(null)),
    ] {
        let mut item = original.clone();
        *item.pointer_mut(field).unwrap() = bad;
        let index = json!({"schema_version":1,"system":"md","games":{&key:[item]}});
        assert!(
            hacks(&serde_json::to_vec(&index).unwrap(), "md").is_err(),
            "{field}"
        );
    }
    for bad in [
        json!({"schema_version":2,"system":"md","games":{}}),
        json!({"schema_version":1,"system":"gg","games":{}}),
        json!({"schema_version":1,"system":"md","games":[]}),
    ] {
        assert!(compat::parse(&serde_json::to_vec(&bad).unwrap(), "md").is_err());
    }
}

#[test]
fn library_index_failures_back_off_and_keep_stale_data() {
    let dir = tempfile::tempdir().unwrap();
    let online = Arc::new(AtomicBool::new(true));
    let cache = Cache::new(dir.path().into(), Arc::clone(&online)).for_library();
    let url = format!("{ROOT}compat/md.json");
    cache_file(dir.path(), &url, b"1");
    let file = dir.path().join(format!("{:x}", Sha256::digest(&url)));
    fs::File::open(file)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    let parse = |b: &[u8]| serde_json::from_slice::<u64>(b).map_err(io::Error::other);
    assert_eq!(
        cache
            .get_with(&url, 100, parse, || Err(io::Error::other("timeout")))
            .unwrap(),
        1
    );
    assert_eq!(
        cache
            .get_with(&url, 100, parse, || panic!("back off"))
            .unwrap(),
        1
    );
    online.store(false, Ordering::Release);
    assert_eq!(
        cache
            .get_with(&url, 100, parse, || panic!("offline"))
            .unwrap(),
        1
    );
}
