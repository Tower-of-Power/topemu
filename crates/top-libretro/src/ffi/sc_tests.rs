// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::cell::Cell;
use top_test_pattern::sc::{self, RESET, STEPS};

thread_local! {
    static STEP: Cell<usize> = const { Cell::new(0) };
    static POLLED: Cell<bool> = const { Cell::new(false) };
    static KEYBOARD_READS: Cell<u32> = const { Cell::new(0) };
    static KEYBOARD_ADVERTISED: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "C" fn environment(command: u32, data: *mut c_void) -> bool {
    if command != abi::RETRO_ENVIRONMENT_SET_CONTROLLER_INFO {
        return false;
    }
    // SAFETY: this command lends an array terminated by an empty port.
    let ports = data.cast::<abi::ControllerInfo>();
    let first = unsafe { &*ports };
    // Every nonterminating port is followed by another port or a terminator.
    let keyboard = if first.num_types == 0 || unsafe { (*ports.add(1)).num_types } == 0 {
        None
    } else {
        Some(unsafe { &*ports.add(input::SC_KEYBOARD_PORT as usize) })
    };
    let Some(keyboard) = keyboard.filter(|port| port.num_types != 0) else {
        KEYBOARD_ADVERTISED.set(false);
        return true;
    };
    assert_eq!(keyboard.num_types, 2);
    assert_eq!(unsafe { (*keyboard.types).id }, abi::RETRO_DEVICE_KEYBOARD);
    let end = unsafe { &*ports.add(input::SC_KEYBOARD_PORT as usize + 1) };
    assert_eq!(end.num_types, 0);
    KEYBOARD_ADVERTISED.set(true);
    true
}

unsafe extern "C" fn poll() {
    POLLED.set(true);
    KEYBOARD_READS.set(0);
}

unsafe extern "C" fn state(port: u32, device: u32, index: u32, id: u32) -> i16 {
    assert!(POLLED.get());
    assert_eq!(index, 0);
    let step = &STEPS[STEP.get()];
    match device {
        abi::RETRO_DEVICE_KEYBOARD => {
            assert_eq!(port, 0);
            KEYBOARD_READS.set(KEYBOARD_READS.get() + 1);
            let held = match id {
                97 => step.a,
                115 => step.s,
                abi::RETROK_RSHIFT => step.shift,
                abi::RETROK_DELETE => step.reset,
                _ => false,
            };
            i16::from(held)
        }
        abi::RETRO_DEVICE_JOYPAD => {
            i16::from(port == 1 && id == abi::RETRO_DEVICE_ID_JOYPAD_LEFT && step.p2_left)
        }
        _ => panic!("unexpected device {device}"),
    }
}

fn probe() -> SmsSession {
    SmsSettings::new(SmsBoard::Sc3000Ntsc)
        .load(sc::probe(), None, None, NonZeroU64::MIN)
        .unwrap()
}

fn attach_probe() {
    core(|core| {
        let mut session = Session::Sms(Box::new(probe()));
        let Session::Sms(sc) = &mut session else {
            unreachable!()
        };
        let state_size = sc.host_state_size().unwrap();
        core.environment = Environment(Some(environment));
        input::register_loaded(core.environment, &mut session);
        core.loaded = Some(Loaded {
            av: video::av(session.as_core().av_info()),
            format: PixelFormat::Xrgb8888,
            mirrors: Mirrors::new(&mut session),
            session,
            presenter: Deinterlacer::default(),
            dither: top_gfx::dither::Filter::default(),
            packed: Vec::new(),
            delivery: None,
            dropped: 0,
            state_size,
            ext_text: Default::default(),
            sc_keyboard: true,
            neogeo_store: None,
            neogeo_crop_304: false,
            neogeo_crop_buf: Vec::new(),
        });
    });
}

#[test]
#[cfg_attr(
    any(feature = "tower-nes", feature = "tower-pcfx"),
    ignore = "this core serves another system"
)]
fn sc_libretro_keyboard_at_frame_boundaries() {
    let mut expected = probe();
    attach_probe();
    assert!(KEYBOARD_ADVERTISED.get());
    // SAFETY: these callbacks use the ABI types and remain installed through unload.
    unsafe {
        retro_set_input_state(Some(state));
        retro_set_input_poll(Some(poll));
        retro_set_controller_port_device(input::SC_KEYBOARD_PORT, abi::RETRO_DEVICE_KEYBOARD);
        retro_set_controller_port_device(0, abi::RETRO_DEVICE_KEYBOARD);
    }
    for (field, step) in STEPS.iter().enumerate() {
        POLLED.set(false);
        STEP.set(field);
        if field == STEPS.len() - 1 {
            // The final sample releases all keyboard contacts via unplug.
            // Keeping a live callback verifies that no keys are queried.
            unsafe {
                retro_set_controller_port_device(input::SC_KEYBOARD_PORT, abi::RETRO_DEVICE_NONE);
            };
        }
        let cut = expected.cut();
        for &(id, pressed) in step.edges {
            if id == RESET {
                expected.submit_sc_reset(cut, pressed).unwrap();
            } else {
                expected
                    .submit_sc_contact(cut, top_session::ScContact::from_id(id).unwrap(), pressed)
                    .unwrap();
            }
        }
        for (port, buttons) in [
            (0, 0),
            (
                1,
                u16::from(step.p2_left) << abi::RETRO_DEVICE_ID_JOYPAD_LEFT,
            ),
        ] {
            expected
                .push_event(top_host_api::HostEvent {
                    at: Some(cut),
                    kind: top_host_api::HostEventKind::Pad { port, buttons },
                })
                .unwrap();
        }
        let queued = sc::snapshot(&mut expected);
        unsafe { retro_run() };
        assert_eq!(KEYBOARD_READS.get() == 0, field == STEPS.len() - 1);
        expected
            .load_state(
                top_host_api::StateContext::Netplay,
                top_host_api::StateSource::Bytes(&queued),
            )
            .unwrap();
        sc::frame(&mut expected, ExecutionPhase::Replay);
        core(|state| {
            let Session::Sms(session) = &mut state.loaded.as_mut().unwrap().session else {
                panic!("expected SC")
            };
            assert_eq!(&session.work_ram()[..9], &step.bytes);
            assert!(
                sc::snapshot(session.as_mut()) == sc::snapshot(&mut expected),
                "replay mismatch at field {field}"
            );
        });
    }
    // Unload while the keyboard holds contacts and the independent RESET line.
    STEP.set(2);
    unsafe {
        retro_set_controller_port_device(input::SC_KEYBOARD_PORT, abi::RETRO_DEVICE_KEYBOARD);
        retro_run();
    }
    core(|state| {
        let Session::Sms(session) = &state.loaded.as_ref().unwrap().session else {
            panic!("expected SC")
        };
        assert_eq!(&session.work_ram()[..8], &STEPS[2].bytes[..8]);
        assert_eq!(session.work_ram()[8], 2); // RESET has fired once more.
    });
    unsafe { retro_unload_game() };
    core(|state| assert!(state.loaded.is_none()));
    assert!(!KEYBOARD_ADVERTISED.get());
    // The frontend is released for the first poll of the replacement session.
    attach_probe();
    assert!(KEYBOARD_ADVERTISED.get());
    STEP.set(4);
    POLLED.set(false);
    unsafe { retro_run() };
    assert!(KEYBOARD_READS.get() > 0);
    core(|state| {
        let Session::Sms(session) = &state.loaded.as_ref().unwrap().session else {
            panic!("expected SC")
        };
        let mut released = STEPS[4].bytes;
        released[8] = 0;
        assert_eq!(&session.work_ram()[..9], &released);
    });
    unsafe { retro_deinit() };
}

thread_local! {
    static FRAME_SIZE: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    static SYSTEM: Cell<&'static CStr> = const { Cell::new(c"auto") };
    static BOARD: Cell<&'static CStr> = const { Cell::new(c"saved") };
    static DIRECTORY: std::cell::RefCell<Option<CString>> = const { std::cell::RefCell::new(None) };
    static MAP: std::cell::RefCell<Vec<abi::MemoryDescriptor>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "C" fn launch_environment(command: u32, data: *mut c_void) -> bool {
    match command {
        abi::RETRO_ENVIRONMENT_GET_VARIABLE => {
            // SAFETY: the frontend receives the live variable and its NUL-terminated key.
            let variable = unsafe { &mut *data.cast::<abi::Variable>() };
            let key = unsafe { CStr::from_ptr(variable.key) };
            let value = match key.to_bytes() {
                b"top_system" => SYSTEM.get(),
                b"top_sg_board" => BOARD.get(),
                _ => return false,
            };
            variable.value = value.as_ptr();
            true
        }
        abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY => {
            let path = DIRECTORY
                .with_borrow(|value| value.as_ref().map_or(ptr::null(), |path| path.as_ptr()));
            // SAFETY: the frontend is given storage for a C string pointer.
            unsafe { data.cast::<*const c_char>().write(path) };
            !path.is_null()
        }
        abi::RETRO_ENVIRONMENT_SET_MEMORY_MAPS => {
            // SAFETY: the adapter lends the descriptor array for this call.
            let map = unsafe { &*data.cast::<abi::MemoryMap>() };
            MAP.with_borrow_mut(|descriptors| {
                descriptors.clear();
                if map.num_descriptors != 0 {
                    descriptors.extend_from_slice(unsafe {
                        slice::from_raw_parts(map.descriptors, map.num_descriptors as usize)
                    });
                }
            });
            true
        }
        // SAFETY: the helper handles the controller-info command.
        _ => unsafe { environment(command, data) },
    }
}

unsafe extern "C" fn launch_video(data: *const c_void, width: u32, height: u32, pitch: usize) {
    assert!(!data.is_null());
    assert!(pitch >= width as usize * 2);
    FRAME_SIZE.set((width, height));
}

fn launch_core() -> Core {
    Core {
        initialized: true,
        environment: Environment(Some(launch_environment)),
        video: Some(launch_video),
        ..Core::new()
    }
}

fn name(extension: &str) -> FileName<'_> {
    FileName {
        extension: Some(extension),
        ..FileName::default()
    }
}

fn serialized(core: &mut Core) -> Vec<u8> {
    let mut bytes = vec![0; core.loaded.as_ref().unwrap().state_size];
    // SAFETY: the byte buffer is writable and sized for the loaded session.
    assert!(unsafe { core.serialize(bytes.as_mut_ptr().cast(), bytes.len()) });
    bytes
}

#[test]
fn sg_sc_launch_retries_conflicts_and_reloads_between_md_and_gg() {
    let mut core = launch_core();
    let mut payload = vec![0; 0x8000];
    payload[0] = 0x76;
    let mut md = vec![0; 0x8000];
    md[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0x00, 0, 0, 2, 0]);
    md[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    md[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    assert!(core.load(name("md"), &md));
    assert!(matches!(
        core.loaded.as_ref().unwrap().session,
        Session::Md(_)
    ));
    core.unload();

    for (ext, system, board, ram) in [
        ("sg", c"auto", SmsBoard::Sg1000Ntsc, 1024),
        ("sg1000", c"auto", SmsBoard::Sg1000Ntsc, 1024),
        ("sc", c"auto", SmsBoard::Sc3000Ntsc, 2048),
        ("sc3000", c"auto", SmsBoard::Sc3000Ntsc, 2048),
        ("sc", c"sc-3000-pal", SmsBoard::Sc3000Pal, 2048),
    ] {
        SYSTEM.set(system);
        assert!(core.load(name(ext), &payload));
        let loaded = core.loaded.as_ref().unwrap();
        let Session::Sms(session) = &loaded.session else {
            panic!("expected Z80 session")
        };
        assert_eq!(session.board(), board);
        let lines = if board.is_pal() { 313.0 } else { 262.0 };
        let fps = 10_738_635.0 / (2.0 * 342.0 * lines);
        assert!((loaded.av.timing.fps - fps).abs() < 1e-10);
        assert_eq!(loaded.mirrors.size(abi::RETRO_MEMORY_SYSTEM_RAM), ram);
        assert_eq!(loaded.mirrors.size(abi::RETRO_MEMORY_SAVE_RAM), 0);
        assert!(loaded.mirrors.data(abi::RETRO_MEMORY_SAVE_RAM).is_none());
        assert_eq!(KEYBOARD_ADVERTISED.get(), board.is_sc());
        MAP.with_borrow(|map| {
            assert_eq!(map.len(), 1);
            assert_eq!(
                (map[0].start, map[0].select, map[0].disconnect, map[0].len),
                (0xc000, 0xc000, 0x4000 - ram, ram)
            );
        });
        FRAME_SIZE.set((0, 0));
        core.run();
        assert_eq!(FRAME_SIZE.get(), (284, 192));
        core.unload();
        assert!(!KEYBOARD_ADVERTISED.get());
        MAP.with_borrow(|map| assert!(map.is_empty()));
    }

    SYSTEM.set(c"auto");
    assert!(!core.load(FileName::default(), &payload));
    assert!(core.loaded.is_none());
    assert!(core.load(name("md"), &md));
    core.unload();
    SYSTEM.set(c"sc-3000-ntsc");
    assert!(core.load(FileName::default(), &payload));
    core.unload();

    SYSTEM.set(c"auto");
    payload[0x7ff0..0x7ff8].copy_from_slice(b"TMR SEGA");
    payload[0x7fff] = 0x6c;
    assert!(!core.load(name("sc"), &payload));
    assert!(core.loaded.is_none());
    assert!(core.load(name("gg"), &payload));
    assert!(matches!(&core.loaded.as_ref().unwrap().session,
        Session::Sms(session) if session.board().is_gg()));
    FRAME_SIZE.set((0, 0));
    core.run();
    assert_eq!(FRAME_SIZE.get(), (160, 144));
    core.unload();
}

#[test]
fn basic_overrides_export_volatile_ram_and_reject_a_different_board_state() {
    let mut core = launch_core();
    let mut payload = vec![0; 0x8000];
    let program = [
        0x3a, 0x00, 0xe0, 0x32, 0x01, 0xc0, // Read a work RAM mirror and store the result.
        0x3a, 0x00, 0x80, 0x32, 0x01, 0x80, // Read and write expansion RAM.
        0x76,
    ];
    payload[..program.len()].copy_from_slice(&program);
    let mut ii_a = Vec::new();
    for (board, work, cart) in [
        (c"sc-basic-ii-a", 0x800, 0),
        (c"sc-basic-ii-b", 0x800, 0x800),
        (c"sc-basic-iii-a", 0x800, 0x4000),
        (c"sc-basic-iii-b", 0, 0x8000),
    ] {
        BOARD.set(board);
        assert!(core.load(name("sc"), &payload));
        let loaded = core.loaded.as_ref().unwrap();
        let memory = abi::RETRO_MEMORY_SYSTEM_RAM;
        assert_eq!(loaded.mirrors.size(memory), work + cart);
        assert_eq!(loaded.mirrors.size(abi::RETRO_MEMORY_SAVE_RAM), 0);
        assert!(loaded.mirrors.data(abi::RETRO_MEMORY_SAVE_RAM).is_none());
        let ram = loaded.mirrors.data(memory).unwrap().cast::<u8>();
        MAP.with_borrow(|map| {
            assert_eq!(map.len(), usize::from(work != 0) + usize::from(cart != 0));
            if cart != 0 {
                let desc = map.last().unwrap();
                assert_eq!(desc.ptr, ram.cast());
                assert_eq!(
                    (
                        desc.offset,
                        desc.start,
                        desc.select,
                        desc.disconnect,
                        desc.len
                    ),
                    (work, 0x8000, 0xffff & !(cart - 1), 0, cart)
                );
            }
        });
        // SAFETY: a host can edit the mirror between libretro calls.
        unsafe {
            if work != 0 {
                ram.write(0x41);
            }
            if cart != 0 {
                ram.add(work).write(0x82);
            }
        }
        core.run();
        // SAFETY: the allocation stays valid through run, and both offsets are in bounds.
        unsafe {
            if work != 0 {
                assert_eq!(ram.add(1).read(), 0x41);
            }
            if cart != 0 {
                assert_eq!(ram.add(work + 1).read(), 0x82);
            }
        }
        let current = serialized(&mut core);
        if board == c"sc-basic-ii-a" {
            ii_a = current;
        } else if board == c"sc-basic-ii-b" {
            assert!(!core.unserialize(&ii_a));
            assert_eq!(serialized(&mut core), current);
        }
        core.unload();
    }
}

#[test]
fn sg_state_cannot_mutate_sc_system_ram_mirrors() {
    let mut core = launch_core();
    let mut payload = vec![0; 0x8000];
    payload[0] = 0x76;
    assert!(core.load(name("sg"), &payload));
    core.run();
    let sg = serialized(&mut core);
    core.unload();
    BOARD.set(c"sc-basic-iii-b");
    assert!(core.load(name("sc"), &payload));
    let memory = abi::RETRO_MEMORY_SYSTEM_RAM;
    let mirrors = &core.loaded.as_ref().unwrap().mirrors;
    let len = mirrors.size(memory);
    let ram = mirrors.data(memory).unwrap().cast::<u8>();
    assert_eq!(len, 0x8000);
    // SAFETY: the live descriptor covers this host-writable allocation.
    let expected = unsafe {
        let slice = core::slice::from_raw_parts_mut(ram, len);
        slice.fill(0xa5);
        slice.to_vec()
    };

    let before = serialized(&mut core);
    assert!(!core.unserialize(&sg));
    let mirrors = &core.loaded.as_ref().unwrap().mirrors;
    assert_eq!(mirrors.size(memory), len);
    assert_eq!(mirrors.data(memory).unwrap().cast::<u8>(), ram);
    // SAFETY: the same mirror and length remain installed after rejection.
    assert_eq!(unsafe { core::slice::from_raw_parts(ram, len) }, expected);
    assert_eq!(serialized(&mut core), before);
}

#[test]
fn odd_and_oversize_payloads_retain_their_full_identity_at_launch() {
    let mut core = launch_core();
    for (len, accessible) in [(0xc001, 0xc001), (5 * 1024 * 1024, 4 * 1024 * 1024)] {
        let mut payload = vec![0; len];
        payload[0] = 0x76;
        payload[len - 1] = 0x5a;
        assert!(core.load(name("sg"), &payload));
        let Session::Sms(session) = &core.loaded.as_ref().unwrap().session else {
            panic!("expected SG");
        };
        let identity = session.session_identity().discrete.unwrap();
        assert_eq!(identity.payload.bytes, len as u64);
        assert_eq!(
            identity.payload.sha256,
            <[u8; 32]>::from(Sha256::digest(&payload))
        );
        assert_eq!(
            identity.wiring.sg_rom_aperture(len as u64),
            Some(accessible)
        );
        core.unload();
    }
}

#[test]
fn sc_board_preference_survives_core_reopen_and_clears_by_payload() {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            DIRECTORY.set(None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let scratch =
        Scratch(std::env::temp_dir().join(format!("top-libretro-sc-board-{}", std::process::id())));
    std::fs::create_dir(&scratch.0).unwrap();
    DIRECTORY.set(Some(CString::new(scratch.0.to_str().unwrap()).unwrap()));

    let mut payload = vec![0; 0x8000];
    payload[0] = 0x76;
    let ram = |core: &Core| {
        core.loaded
            .as_ref()
            .unwrap()
            .mirrors
            .size(abi::RETRO_MEMORY_SYSTEM_RAM)
    };
    for (board, expected) in [
        (c"sc-basic-ii-a", 0x800),
        (c"sc-basic-ii-b", 0x1000),
        (c"sc-basic-iii-a", 0x4800),
        (c"sc-basic-iii-b", 0x8000),
    ] {
        BOARD.set(board);
        let mut core = launch_core();
        assert!(core.load(name("sc"), &payload));
        assert_eq!(ram(&core), expected);
        core.unload();

        BOARD.set(c"saved");
        let mut reopened = launch_core();
        assert!(reopened.load(name("sc3000"), &payload));
        assert_eq!(ram(&reopened), expected);
        reopened.unload();
    }
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
    let mut other = payload.clone();
    other.push(1);
    let mut core = launch_core();
    assert!(core.load(name("sc"), &other));
    assert_eq!(ram(&core), 0x800);
    core.unload();
    BOARD.set(c"auto");
    assert!(core.load(name("sc"), &payload));
    assert_eq!(ram(&core), 0x800);
    core.unload();
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 0);
}
