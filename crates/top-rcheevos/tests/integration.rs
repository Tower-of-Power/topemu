// SPDX-License-Identifier: MPL-2.0
//! Integration tests for `top-rcheevos` covering console metadata, MD5
//! hashing, custom panic-safe readers, `rc_client` lifecycle/pause/UA/mock
//! trigger flow, progress serialization, and `rc_libretro` helpers.

use std::cell::RefCell;
use std::rc::Rc;

use top_rcheevos::client::{
    AchievementGrouping, ClientEvent, LogLevel, RcClient, ServerCallHandle, ServerRequest,
    ServerResponse, achievement_category,
};
use top_rcheevos::console::{MemoryType, console_memory_regions, console_name, ids};
use top_rcheevos::hash::{
    FileHandle, FileReader, HashError, hash_from_buffer, hash_from_file_with_readers,
};
use top_rcheevos::libretro::{
    LibretroMemoryRegions, MemoryDescriptor, disallowed_settings, is_setting_allowed,
    is_system_allowed, memory_type,
};
use top_rcheevos::{version, version_string};

struct MemFileReader {
    data: Vec<u8>,
    pos: usize,
    opened: bool,
    closed: bool,
}

impl MemFileReader {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            pos: 0,
            opened: false,
            closed: false,
        }
    }
}

impl FileReader for MemFileReader {
    fn open(&mut self, _path_utf8: &str) -> Option<FileHandle> {
        self.opened = true;
        self.pos = 0;
        Some(FileHandle(0))
    }

    fn seek(&mut self, _handle: FileHandle, offset: i64, origin: i32) {
        let base: i64 = match origin {
            0 => 0,
            1 => i64::try_from(self.pos).unwrap_or(0),
            2 => i64::try_from(self.data.len()).unwrap_or(0),
            _ => return,
        };
        let next = base.saturating_add(offset).max(0);
        self.pos = usize::try_from(next)
            .unwrap_or(self.data.len())
            .min(self.data.len());
    }

    fn tell(&mut self, _handle: FileHandle) -> i64 {
        i64::try_from(self.pos).unwrap_or(0)
    }

    fn read(&mut self, _handle: FileHandle, buf: &mut [u8]) -> usize {
        let avail = self.data.len().saturating_sub(self.pos);
        let n = buf.len().min(avail);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        n
    }

    fn close(&mut self, _handle: FileHandle) {
        self.closed = true;
    }
}

struct PanickingFileReader;

impl FileReader for PanickingFileReader {
    fn open(&mut self, _path_utf8: &str) -> Option<FileHandle> {
        panic!("intentional panic inside FileReader::open");
    }

    fn seek(&mut self, _handle: FileHandle, _offset: i64, _origin: i32) {}

    fn tell(&mut self, _handle: FileHandle) -> i64 {
        0
    }

    fn read(&mut self, _handle: FileHandle, _buf: &mut [u8]) -> usize {
        0
    }

    fn close(&mut self, _handle: FileHandle) {}
}

#[test]
fn version_matches_vendored_release() {
    assert_eq!(version(), 12_005_000);
    // `rc_version.h` omits the `.0` patch suffix when `RCHEEVOS_VERSION_PATCH == 0`.
    assert_eq!(version_string(), "12.5");
}

#[test]
fn console_names_and_memory_regions_for_topemu_systems() {
    assert_eq!(console_name(ids::MEGA_DRIVE), "Sega Genesis");
    let md = console_memory_regions(ids::MEGA_DRIVE);
    assert_eq!(md.len(), 2);
    assert_eq!(md[0].start_address, 0x00_0000);
    assert_eq!(md[0].end_address, 0x00_FFFF);
    assert_eq!(md[0].real_address, 0xFF_0000);
    assert_eq!(md[0].region_type, MemoryType::SystemRam);
    assert_eq!(md[1].start_address, 0x01_0000);
    assert_eq!(md[1].end_address, 0x01_FFFF);
    assert_eq!(md[1].region_type, MemoryType::SaveRam);

    assert_eq!(console_name(ids::SEGA_CD), "Sega CD");
    let mcd = console_memory_regions(ids::SEGA_CD);
    assert_eq!(mcd.len(), 3);
    assert_eq!(mcd[1].start_address, 0x01_0000);
    assert_eq!(mcd[1].end_address, 0x08_FFFF);
    assert_eq!(mcd[2].start_address, 0x09_0000);
    assert_eq!(mcd[2].end_address, 0x0A_FFFF);
    assert_eq!(mcd[2].real_address, 0x0020_0000);

    assert_eq!(console_name(ids::SEGA_32X), "Sega 32X");
    let s32x = console_memory_regions(ids::SEGA_32X);
    assert_eq!(s32x.len(), 3);
    assert_eq!(s32x[1].start_address, 0x01_0000);
    assert_eq!(s32x[1].end_address, 0x04_FFFF);
    assert_eq!(s32x[1].real_address, 0x0600_0000);
    assert_eq!(s32x[2].start_address, 0x05_0000);
    assert_eq!(s32x[2].end_address, 0x05_FFFF);

    assert_eq!(console_name(ids::MASTER_SYSTEM), "Master System");
    let sms = console_memory_regions(ids::MASTER_SYSTEM);
    assert_eq!(sms.len(), 2);
    assert_eq!(sms[0].start_address, 0x00_0000);
    assert_eq!(sms[0].end_address, 0x00_1FFF);
    assert_eq!(sms[0].real_address, 0x00_C000);

    assert_eq!(console_name(ids::GAME_GEAR), "Game Gear");
    let gg = console_memory_regions(ids::GAME_GEAR);
    assert_eq!(gg.len(), 2);
    assert_eq!(gg[0].start_address, 0x00_0000);
    assert_eq!(gg[0].end_address, 0x00_1FFF);
    assert_eq!(gg[0].real_address, 0x00_C000);

    assert_eq!(console_name(ids::SG1000), "SG-1000");
    let sg = console_memory_regions(ids::SG1000);
    assert_eq!(sg.len(), 4);
    assert_eq!(sg[0].end_address, 0x00_03FF);
    assert_eq!(sg[0].real_address, 0xC000);

    assert_eq!(console_name(ids::ATARI_2600), "Atari 2600");
    let a26 = console_memory_regions(ids::ATARI_2600);
    assert_eq!(a26.len(), 1);
    assert_eq!(a26[0].start_address, 0x00_0000);
    assert_eq!(a26[0].end_address, 0x00_007F);
    assert_eq!(a26[0].real_address, 0x00_0080);

    assert_eq!(console_name(ids::NEO_GEO_CD), "Neo Geo CD");
    let ngcd = console_memory_regions(ids::NEO_GEO_CD);
    assert_eq!(ngcd.len(), 2);
    assert_eq!(ngcd[0].start_address, 0x00_0000);
    assert_eq!(ngcd[0].end_address, 0x00_F2FF);
    assert_eq!(ngcd[0].real_address, 0x0010_0000);
    assert_eq!(ngcd[1].start_address, 0x00_F300);
    assert_eq!(ngcd[1].end_address, 0x00_FFFF);

    assert_eq!(console_name(ids::NEOGEO_POCKET), "Neo Geo Pocket");
    let ngp = console_memory_regions(ids::NEOGEO_POCKET);
    assert_eq!(ngp.len(), 1);
    assert_eq!(ngp[0].start_address, 0x00_0000);
    assert_eq!(ngp[0].end_address, 0x00_3FFF);
    assert_eq!(ngp[0].real_address, 0x00_4000);
}

#[test]
fn md5_buffer_and_custom_file_reader_hashing() {
    assert_eq!(
        hash_from_buffer(ids::MEGA_DRIVE, b"abc").expect("md5 abc"),
        "900150983cd24fb0d6963f7d28e17f72"
    );
    assert_eq!(
        hash_from_buffer(ids::MEGA_DRIVE, b"message digest").expect("md5 message digest"),
        "f96b697d7cb7938d525a2f31aaf161d0"
    );

    let mut reader = MemFileReader::new(b"abc".to_vec());
    let digest =
        hash_from_file_with_readers(ids::MEGA_DRIVE, "synthetic.bin", Some(&mut reader), None)
            .expect("custom FileReader hash");
    assert_eq!(digest, "900150983cd24fb0d6963f7d28e17f72");
    assert!(reader.opened);
    assert!(reader.closed);

    let mut panicker = PanickingFileReader;
    let err = hash_from_file_with_readers(ids::MEGA_DRIVE, "panic.bin", Some(&mut panicker), None)
        .expect_err("panic must be caught at FFI boundary");
    assert_eq!(err, HashError::GenerationFailed);
}

#[test]
fn user_agent_clause_and_mode_flags() {
    let mut client = RcClient::new(|_, _| 0, |_, _| {}).expect("rc_client_create should succeed");
    assert!(client.user_agent_clause().contains("rcheevos/12.5"));
    assert!(client.get_hardcore_enabled());
    assert!(!client.get_unofficial_enabled());
    assert!(!client.get_encore_mode_enabled());
    assert!(!client.get_spectator_mode_enabled());

    client.set_hardcore_enabled(false);
    client.set_unofficial_enabled(true);
    client.set_encore_mode_enabled(true);
    client.set_spectator_mode_enabled(true);
    assert!(!client.get_hardcore_enabled());
    assert!(client.get_unofficial_enabled());
    assert!(client.get_encore_mode_enabled());
    assert!(client.get_spectator_mode_enabled());

    client.set_host("http://127.0.0.1:1").expect("set_host");
    client.enable_logging(LogLevel::None, None);
}

#[test]
fn can_pause_softcore_and_hardcore_throttling() {
    let mut client = RcClient::new(|_, _| 0, |_, _| {}).expect("rc_client_create should succeed");

    // Softcore always permits pausing.
    client.set_hardcore_enabled(false);
    assert_eq!(client.can_pause(), Ok(()));
    client.do_frame();
    assert_eq!(client.can_pause(), Ok(()));

    // Hardcore starts decay at 20 * 4 = 80 on first pause, permits an immediate
    // second check while decay == 80, then rejects until decay drops to 60.
    client.set_hardcore_enabled(true);
    assert_eq!(client.can_pause(), Ok(()));
    assert_eq!(client.can_pause(), Ok(()));
    client.do_frame();
    assert_eq!(client.can_pause(), Err(19));
    for _ in 0..19 {
        client.do_frame();
    }
    assert_eq!(client.can_pause(), Ok(()));
}

#[test]
fn libretro_memory_init_find_read_and_denylist() {
    let mut md_ram = vec![0u8; 0x10000];
    md_ram[0x0010] = 0xDE;
    md_ram[0x0011] = 0xAD;
    md_ram[0x0012] = 0xBE;
    md_ram[0x0013] = 0xEF;

    let desc = [MemoryDescriptor {
        flags: 0,
        data: &md_ram,
        offset: 0,
        start: 0x00FF_0000,
        select: 0,
        disconnect: 0,
        len: md_ram.len(),
        addrspace: None,
    }];
    let regions =
        LibretroMemoryRegions::from_memory_map(ids::MEGA_DRIVE, &desc).expect("MD map regions");
    assert!(regions.count() >= 1);
    assert!(regions.total_size() >= 0x10000);

    let found = regions.find(0x0010).expect("find 0x0010");
    assert_eq!(&found[..4], &[0xDE, 0xAD, 0xBE, 0xEF]);

    let mut out = [0u8; 4];
    assert_eq!(regions.read(0x0010, &mut out), 4);
    assert_eq!(out, [0xDE, 0xAD, 0xBE, 0xEF]);

    // Unmapped core-memory callback fallback for Atari 2600 (128 bytes RAM).
    let mut a26_ram = [0u8; 128];
    a26_ram[5] = 0x42;
    let a26_regions = LibretroMemoryRegions::from_core_memory(ids::ATARI_2600, |id| {
        if id == memory_type::SYSTEM_RAM {
            Some(&a26_ram[..])
        } else {
            None
        }
    })
    .expect("A2600 callback regions");
    let mut single = [0u8; 1];
    assert_eq!(a26_regions.read(5, &mut single), 1);
    assert_eq!(single[0], 0x42);

    // Denylist checks (supplement TopEmu's allowlist; never replace it).
    assert_eq!(is_system_allowed("Mesen-S", ids::GAMEBOY), Ok(false));
    assert_eq!(is_system_allowed("", ids::MEGA_DRIVE), Ok(true));
    assert_eq!(
        is_setting_allowed(
            "Genesis Plus GX",
            ids::MEGA_DRIVE,
            "genesis_plus_gx_region_detect",
            "pal",
        ),
        Ok(false)
    );
    assert_eq!(
        is_setting_allowed(
            "Genesis Plus GX",
            ids::MEGA_DRIVE,
            "genesis_plus_gx_region_detect",
            "ntsc-u",
        ),
        Ok(true)
    );
    let gpgx = disallowed_settings("Genesis Plus GX").expect("gpgx table");
    assert!(!gpgx.is_empty());
}

#[test]
fn synthetic_achievement_trigger_with_mock_server() {
    const LOGIN_JSON: &str = r#"{"Success":true,"User":"TestPlayer","Token":"mock-token-secret","Score":100,"SoftcoreScore":50,"Messages":0,"AvatarUrl":"https://example.invalid/u.png","AvatarUpdatedAt":1700000000}"#;
    const SETS_JSON: &str = r#"{"Success":true,"GameId":42,"Title":"Synthetic Test","ConsoleId":1,"ImageIconUrl":"https://example.invalid/00001.png","RichPresenceGameId":42,"RichPresencePatch":"","Sets":[{"AchievementSetId":1,"GameId":42,"Title":"Synthetic Test","Type":"core","ImageIconUrl":"https://example.invalid/00001.png","Achievements":[{"ID":101,"Title":"First Step","Description":"Set RAM byte 0 to 1","Flags":3,"Points":5,"MemAddr":"0xH0000=1","Author":"tester","BadgeName":"12345","Created":1700000000,"Modified":1700000000,"Type":"progression","Rarity":50.0,"RarityHardcore":25.0,"BadgeURL":"https://example.invalid/12345.png","BadgeLockedURL":"https://example.invalid/12345_lock.png"}],"Leaderboards":[]}]}"#;
    const START_SESSION_JSON: &str =
        r#"{"Success":true,"Unlocks":[],"HardcoreUnlocks":[],"ServerNow":1700000001}"#;
    const AWARD_JSON: &str = r#"{"Success":true,"Score":105,"SoftcoreScore":50,"AchievementID":101,"AchievementsRemaining":0}"#;

    let ram = Rc::new(RefCell::new(vec![0u8; 64]));
    let ram_reader = Rc::clone(&ram);
    let events: Rc<RefCell<Vec<ClientEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let events_sink = Rc::clone(&events);
    let requests: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let requests_sink = Rc::clone(&requests);

    let mut client = RcClient::new(
        move |addr, buf| {
            let mem = ram_reader.borrow();
            let start = usize::try_from(addr).unwrap_or(mem.len());
            if start >= mem.len() {
                return 0;
            }
            let n = buf.len().min(mem.len() - start);
            buf[..n].copy_from_slice(&mem[start..start + n]);
            u32::try_from(n).unwrap_or(0)
        },
        move |req: ServerRequest, handle: ServerCallHandle| {
            let post = req.post_data.unwrap_or_default();
            requests_sink.borrow_mut().push(post.clone());
            let body = if post.contains("r=login2") {
                LOGIN_JSON
            } else if post.contains("r=achievementsets") {
                SETS_JSON
            } else if post.contains("r=startsession") {
                START_SESSION_JSON
            } else if post.contains("r=awardachievement") {
                AWARD_JSON
            } else {
                r#"{"Success":true}"#
            };
            let _ = handle.complete(&ServerResponse::ok(body));
        },
    )
    .expect("rc_client_create should succeed");

    client.set_event_handler(move |ev| {
        events_sink.borrow_mut().push(ev);
    });

    let login_result: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
    let login_out = Rc::clone(&login_result);
    let _ = client
        .login_with_token("TestPlayer", "mock-token-secret", move |res| {
            *login_out.borrow_mut() = Some(res.map_err(|e| e.to_string()));
        })
        .expect("login call");
    assert_eq!(*login_result.borrow(), Some(Ok(())));

    let user = client.get_user_info().expect("logged in user");
    assert_eq!(user.username, "TestPlayer");
    let debug_text = format!("{user:?}");
    assert!(!debug_text.contains("mock-token-secret"));
    assert!(debug_text.contains("<redacted>"));

    let load_result: Rc<RefCell<Option<Result<(), String>>>> = Rc::new(RefCell::new(None));
    let load_out = Rc::clone(&load_result);
    let _ = client
        .begin_load_game("900150983cd24fb0d6963f7d28e17f72", move |res| {
            *load_out.borrow_mut() = Some(res.map_err(|e| e.to_string()));
        })
        .expect("load call");
    assert_eq!(*load_result.borrow(), Some(Ok(())));
    assert!(client.is_game_loaded());
    assert!(client.has_achievements());

    let game = client.get_game_info().expect("game info");
    assert_eq!(game.id, 42);
    assert_eq!(game.title, "Synthetic Test");

    let ach = client.get_achievement_info(101).expect("achievement 101");
    assert_eq!(ach.title, "First Step");
    assert_eq!(ach.points, 5);

    let buckets =
        client.create_achievement_list(achievement_category::CORE, AchievementGrouping::LockState);
    assert!(!buckets.is_empty());

    // Frame 1: memory byte 0 is 0 -> no unlock yet.
    client.do_frame();
    assert!(events.borrow().is_empty());

    // Serialize/deserialize progress while game is active.
    let saved = client.serialize_progress().expect("serialize_progress");
    assert!(!saved.is_empty());
    client
        .deserialize_progress(&saved)
        .expect("deserialize_progress");

    // Frame 2: memory byte 0 becomes 1 -> achievement 101 triggers.
    ram.borrow_mut()[0] = 1;
    client.do_frame();

    let captured = events.borrow();
    let triggered = captured.iter().find_map(|ev| match ev {
        ClientEvent::AchievementTriggered(Some(info)) => Some(info.as_ref()),
        _ => None,
    });
    let info = triggered.expect("AchievementTriggered event");
    assert_eq!(info.id, 101);
    assert_eq!(info.points, 5);
    assert_eq!(info.title, "First Step");
}
