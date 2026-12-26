// SPDX-License-Identifier: MPL-2.0
fn main() {
    #[cfg(target_os = "macos")]
    if std::env::args().any(|arg| arg == "--cocoa-drawable") {
        cocoa_drawable();
        return;
    }
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    desktop::run();
}

/// Exercise the Cocoa takeover and restoration on the process main thread.
/// Neither the content view nor its tagged subview ever belongs to a window.
#[cfg(target_os = "macos")]
fn cocoa_drawable() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSControl, NSView};
    use top_platform_sdl::GlWindow;
    let mtm = MainThreadMarker::new().unwrap();
    let content = NSView::new(mtm);
    let mut bounds = content.bounds();
    bounds.size.width = 12.;
    bounds.size.height = 12.;
    content.setFrame(bounds);
    let metal = NSControl::new(mtm);
    metal.setTag(42);
    content.addSubview(&metal);
    let gl = GlWindow::offscreen().unwrap();
    for hidden in [false, true] {
        metal.setHidden(hidden);
        let drawable = gl.attach_view(&content, 42).unwrap();
        assert!(metal.isHidden());
        assert!(content.window().is_none());
        gl.make_current().unwrap();
        assert_eq!(drawable.update().unwrap(), [12, 12]);
        gl.swap().unwrap();
        drop(drawable);
        assert_eq!(metal.isHidden(), hidden);
        gl.release().unwrap();
    }
    println!("Windowless Cocoa drawable attached, swapped and restored the tagged subview");
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[path = "../../top-gfx-sdl/tests/support/scenes.rs"]
mod scenes;

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod desktop {
    use std::{
        cell::{Cell, RefCell},
        num::NonZeroU64,
        rc::Rc,
        sync::mpsc,
        time::Duration,
    };

    use sdl3::{
        EventSubsystem,
        event::{Event, WindowEvent},
        gamepad::Button as PadButton,
        hint::Hint,
        joystick::JoystickId,
        keyboard::{Keycode, Mod, Scancode},
        mouse::MouseWheelDirection,
        video::Window,
    };
    use sdl3_sys::everything::{
        SDL_AttachVirtualJoystick, SDL_DetachVirtualJoystick, SDL_EVENT_GAMEPAD_ADDED,
        SDL_EVENT_GAMEPAD_BUTTON_DOWN, SDL_EVENT_GAMEPAD_BUTTON_UP, SDL_EVENT_GAMEPAD_REMOVED,
        SDL_EVENT_RENDER_DEVICE_LOST, SDL_EVENT_RENDER_DEVICE_RESET,
        SDL_EVENT_RENDER_TARGETS_RESET, SDL_EVENT_TEXT_EDITING, SDL_EVENT_TEXT_INPUT, SDL_Event,
        SDL_EventType, SDL_GAMEPAD_BUTTON_SOUTH, SDL_GetBooleanProperty, SDL_GetGamepadFromID,
        SDL_GetRenderer, SDL_GetRendererProperties, SDL_GetTextInputArea,
        SDL_JOYSTICK_TYPE_GAMEPAD, SDL_JoystickID, SDL_PushEvent, SDL_Rect, SDL_RenderEvent,
        SDL_SetBooleanProperty, SDL_SetEventFilter, SDL_StopTextInput, SDL_TextEditingEvent,
        SDL_TextInputActive, SDL_TextInputEvent, SDL_VirtualJoystickDesc, SDL_WINDOW_HIDDEN,
        SDL_WindowID,
    };
    use top_gfx::{Filter, GfxBackend, Rect, Sampler, SurfaceConfig, TexDesc, Wrap};
    use top_gfx_sdl::SdlBackend;
    use top_host_api::{CoreSession, StateError, Time};
    use top_platform_sdl::{
        AccessibilityAdapter, RenderEvent, SdlAudioDevice, SdlAudioOutput, SdlPlatform, clipboard,
        create_canvas, create_window, recover_renderer, set_clipboard, text_input_area,
    };
    use top_runtime::{
        AudioDevice as _, Command, Event as RuntimeEvent, MonotonicClock, Runtime, RuntimeOptions,
        RuntimeSession,
        input::{Button, Control, InputProvider as _},
    };
    use top_test_pattern::TestPatternSession;
    use top_ui::{
        Key, PadAction, PadActionEvent, ScrollUnit, UiBridge, UiEvent, UiFrame, UiInput,
        accesskit::{Action, ActionRequest, Role, TreeId, TreeUpdate},
    };

    /// The desktop starts as it did before shaders: a plain window and
    /// SDL's canvas, on a driver with no OpenGL, as SDL's `dummy` is. A
    /// shader's context is refused there with SDL's reason, and the canvas
    /// keeps drawing (review of reference 337: the desktop asked for an OpenGL
    /// window and could not start at all).
    fn without_opengl(window: &Window) {
        let canvas = create_canvas(window, None).unwrap();
        let error = match top_platform_sdl::GlWindow::new(window) {
            Ok(_) => panic!("the dummy driver made an OpenGL context"),
            Err(error) => error.to_string(),
        };
        assert!(!error.is_empty());
        let mut backend = SdlBackend::default();
        backend.attach_window(canvas);
        backend
            .configure_surface(&SurfaceConfig { size: [192, 128] })
            .unwrap();
        let frame = backend.begin_frame().unwrap();
        backend
            .end_frame(
                frame,
                top_gfx::PresentRequest {
                    vsync: top_gfx::Vsync::Off,
                },
            )
            .unwrap();
        backend.retire_surface();
    }

    pub fn run() {
        if std::env::args().any(|arg| arg == "--release-drivers") {
            release_drivers();
            return;
        }
        area_conversion();
        for hint in ["SDL_VIDEO_DRIVER", "SDL_AUDIO_DRIVER"] {
            assert!(sdl3::hint::set_with_priority(
                hint,
                "dummy",
                &Hint::Override
            ));
            assert_eq!(sdl3::hint::get(hint).as_deref(), Some("dummy"));
        }
        let sdl = top_platform_sdl::init().unwrap();
        let video = sdl.video().unwrap();
        let audio = sdl.audio().unwrap();
        assert_eq!(video.current_video_driver(), "dummy");
        assert_eq!(audio.current_audio_driver(), "dummy");
        let window = create_window(&video, "F12a", [192, 128], true).unwrap();
        assert_eq!(window.window_flags() & SDL_WINDOW_HIDDEN, SDL_WINDOW_HIDDEN);
        without_opengl(&window);
        let attempts = top_platform_sdl::device_creation_attempts()[1];
        let output = SdlAudioOutput::open(audio).unwrap();
        let (old_owner, old_device) = output.stream().unwrap();
        let (_audio_owner, device) = output.stream().unwrap();
        // Transactional switching overlaps streams. Retiring the old session
        // must neither close the retained device nor prevent future bindings.
        drop(old_device);
        drop(old_owner);
        let (probe_owner, probe_device) = output.stream().unwrap();
        drop(probe_device);
        drop(probe_owner);
        assert_eq!(
            top_platform_sdl::device_creation_attempts()[1],
            attempts + 1
        );
        assert!(device.sample_rate().get() > 0);

        let events = sdl.event().unwrap();
        let _joysticks = sdl.joystick().unwrap();
        // An unrelated device arrives first, including on hosts with no controllers.
        let unrelated = attach_virtual_pad();
        let pad = attach_virtual_pad();
        // SAFETY: the callback only reads the event and the ID encoded in userdata.
        unsafe {
            SDL_SetEventFilter(
                Some(only_test_pad),
                std::ptr::without_provenance_mut(pad.0 as usize),
            );
        }
        let adapter = Recording::default();
        let mut platform = SdlPlatform::new(&sdl, adapter.clone()).unwrap();
        let mut bridge = UiBridge::default();
        queued_input(&window, &events, &mut platform, &bridge, pad);
        tool_events(&sdl, &window, &events, &mut platform, &bridge);
        quit_paths(&window, &events, &mut platform, &bridge);
        // SAFETY: the unrelated fixture ID is still attached. The platform
        // must never have opened it, whichever order SDL enumerated the devices.
        assert!(unsafe { SDL_GetGamepadFromID(unrelated) }.is_null());
        // SAFETY: this test owns the virtual joystick.
        assert!(unsafe { SDL_DetachVirtualJoystick(unrelated) });
        clipboard_round_trip(&window, &events, &mut platform, &bridge);
        wheel_keeps_the_system_direction(&window, &events, &mut platform, &bridge);
        focus_loss_releases_keys(&window, &events, &mut platform, &bridge);
        paused_runtime_events(&window, &mut platform, &bridge, device);
        sc_capture_yields_to_text_field(&window, &events, &mut platform, &mut bridge);
        ui_round_trip(&window, &mut platform, &adapter, &mut bridge);
        image_clipboard_round_trip(&window, &mut platform, &mut bridge);
        render_events(&window, &mut platform, &bridge);
        wait_event_wakes_and_preserves_queued_events(
            &sdl,
            &window,
            &events,
            &mut platform,
            &bridge,
        );
        super::scenes::run(Some(&|| create_canvas(&window, Some(c"software")).unwrap()));
        println!("SDL dummy platform and window conformance passed");
    }

    unsafe extern "C" fn only_test_pad(
        userdata: *mut std::ffi::c_void,
        event: *mut SDL_Event,
    ) -> bool {
        // SAFETY: SDL supplies a live event; its type selects the active union member.
        let id = unsafe {
            match SDL_EventType((*event).r#type) {
                SDL_EVENT_GAMEPAD_ADDED | SDL_EVENT_GAMEPAD_REMOVED => (*event).gdevice.which,
                SDL_EVENT_GAMEPAD_BUTTON_DOWN | SDL_EVENT_GAMEPAD_BUTTON_UP => {
                    (*event).gbutton.which
                }
                _ => return true,
            }
        };
        id.0 as usize == userdata.addr()
    }

    fn attach_virtual_pad() -> SDL_JoystickID {
        let desc = SDL_VirtualJoystickDesc {
            version: u32::try_from(size_of::<SDL_VirtualJoystickDesc>()).unwrap(),
            r#type: u16::try_from(SDL_JOYSTICK_TYPE_GAMEPAD.0).unwrap(),
            nbuttons: 1,
            button_mask: 1 << SDL_GAMEPAD_BUTTON_SOUTH.0,
            name: c"F12a virtual pad".as_ptr(),
            ..Default::default()
        };
        // SAFETY: the initialized descriptor and name live through attach.
        let pad = unsafe { SDL_AttachVirtualJoystick(&raw const desc) };
        assert_ne!(pad.0, 0, "{}", sdl3::get_error());
        pad
    }

    /// The ways a person or the system ends the desktop that reach its
    /// event loop as a Quit, and so its one shutdown sequence (review of
    /// reference 337): closing the window, and SIGTERM or SIGINT, which SDL turns
    /// into a Quit event.
    fn quit_paths(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        unsafe extern "C" {
            fn raise(signal: std::ffi::c_int) -> std::ffi::c_int;
        }
        let drained = platform.pump(window, bridge, None, false);
        assert!(!drained.quit);
        events
            .push_event(Event::Window {
                timestamp: 0,
                window_id: window.id(),
                win_event: WindowEvent::CloseRequested,
            })
            .unwrap();
        assert!(
            platform.pump(window, bridge, None, false).quit,
            "window close"
        );
        for (name, signal) in [("SIGTERM", 15), ("SIGINT", 2)] {
            // SAFETY: SDL has installed its handler for this signal, which
            // queues a Quit event instead of ending the process.
            assert_eq!(unsafe { raise(signal) }, 0);
            assert!(platform.pump(window, bridge, None, false).quit, "{name}");
        }
        assert!(!platform.pump(window, bridge, None, false).quit);
    }

    fn tool_events(
        sdl: &sdl3::Sdl,
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        use sdl3_sys::everything::{SDL_WINDOW_BORDERLESS, SDL_WINDOW_RESIZABLE};
        let tool = create_window(window.subsystem(), "Music", [400, 300], true).unwrap();
        assert_eq!(
            tool.window_flags() & SDL_WINDOW_RESIZABLE,
            SDL_WINDOW_RESIZABLE
        );
        assert_ne!(
            tool.window_flags() & SDL_WINDOW_BORDERLESS,
            SDL_WINDOW_BORDERLESS
        );
        let mut input = platform.tool_platform(sdl).unwrap();
        let editor = UiBridge::default();
        push_key(events, tool.id(), Keycode::A, Scancode::A, Mod::NOMOD);
        events
            .push_event(Event::Window {
                timestamp: 0,
                window_id: tool.id(),
                win_event: WindowEvent::CloseRequested,
            })
            .unwrap();
        let (main, secondary) = platform.pump_with_tool(
            window,
            bridge,
            None,
            false,
            Some((&tool, &editor, &mut input)),
        );
        assert!(!main.quit && main.pressed.is_empty());
        assert!(secondary.quit);
        assert_eq!(secondary.pressed.len(), 1);
    }

    #[allow(clippy::too_many_lines)] // End-to-end scripted input scenario on one dummy pad.
    fn queued_input(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
        pad: SDL_JoystickID,
    ) {
        let mut provider = platform.input_provider();

        let added = platform.pump(window, bridge, None, false);
        assert!(added.errors.is_empty(), "{:?}", added.errors);

        push_key(events, window.id(), Keycode::A, Scancode::A, Mod::NOMOD);
        push_editing(window.id(), c"é日", 1, 1);
        push_editing(window.id(), c"", -1, -1);
        push(SDL_Event {
            text: SDL_TextInputEvent {
                r#type: SDL_EVENT_TEXT_INPUT,
                windowID: SDL_WindowID(window.id()),
                text: c"字".as_ptr(),
                ..Default::default()
            },
        });
        events
            .push_event(Event::GamepadButtonDown {
                timestamp: 0,
                which: JoystickId::from(pad),
                button: PadButton::South,
            })
            .unwrap();
        let batch = platform.pump(window, bridge, None, false);
        assert!(batch.errors.is_empty(), "{:?}", batch.errors);
        assert!(matches!(batch.ui.as_slice(), [
            UiEvent::Key { key: Key::A, physical_key: Some(Key::A), pressed: true, repeat: false, .. },
            UiEvent::Preedit { text, active_range_chars: Some(range) },
            UiEvent::Cancel,
            UiEvent::Commit(commit),
        ] if text == "é日" && *range == (1..2) && commit == "字"));
        let mut changes = Vec::new();
        provider.poll(1, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        assert_eq!(
            changes,
            [
                (Control::Key(4), true),
                (Control::Gamepad(0, Button::B), true)
            ]
        );

        // While the UI owns the input (Q97), the pad moves its focus through
        // translated PadKey events (08517e80) and the game sees only the
        // release of what was held, keys included (reference 342 review).
        // The device-aware path (ADR-0024 §5) follows with its semantic
        // actions after the pump's frame tick.
        platform.set_pad_navigation(true);
        for event in [
            Event::GamepadButtonDown {
                timestamp: 0,
                which: JoystickId::from(pad),
                button: PadButton::DPadDown,
            },
            Event::GamepadButtonUp {
                timestamp: 0,
                which: JoystickId::from(pad),
                button: PadButton::DPadDown,
            },
        ] {
            events.push_event(event).unwrap();
        }
        let batch = platform.pump(window, bridge, None, true);
        assert!(
            matches!(
                batch.ui.as_slice(),
                [
                    UiEvent::PadKey {
                        key: Key::ArrowDown,
                        pressed: true,
                        ..
                    },
                    UiEvent::PadKey {
                        key: Key::ArrowDown,
                        pressed: false,
                        ..
                    },
                    UiEvent::PadAction(PadActionEvent {
                        action: PadAction::Down,
                        pressed: true,
                        repeat: false,
                        ..
                    }),
                    UiEvent::PadAction(PadActionEvent {
                        action: PadAction::Down,
                        pressed: false,
                        ..
                    }),
                ]
            ),
            "{:?}",
            batch.ui
        );
        changes.clear();
        provider.poll(2, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        assert_eq!(
            changes,
            [
                (Control::Key(4), false),
                (Control::Gamepad(0, Button::B), false)
            ]
        );
        platform.set_pad_navigation(false);

        // SAFETY: this is the virtual joystick ID returned by attach above.
        assert!(unsafe { SDL_DetachVirtualJoystick(pad) });
        platform.pump(window, bridge, None, true);
        changes.clear();
        provider.poll(3, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        assert!(changes.is_empty(), "{changes:?}");
    }

    fn clipboard_round_trip(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        set_clipboard(window.subsystem(), "chá 日").unwrap();
        assert_eq!(clipboard(window.subsystem()).unwrap(), "chá 日");
        let paste = if cfg!(target_os = "macos") {
            Mod::LGUIMOD
        } else {
            Mod::LCTRLMOD
        };
        push_key(events, window.id(), Keycode::V, Scancode::V, paste);
        let batch = platform.pump(window, bridge, None, true);
        assert!(
            matches!(batch.ui.as_slice(), [UiEvent::ModifiersChanged(_), UiEvent::Paste(text)] if text == "chá 日")
        );
    }

    fn image_clipboard_round_trip(
        window: &Window,
        platform: &mut SdlPlatform<Recording>,
        bridge: &mut UiBridge,
    ) {
        let expected =
            top_ui::ColorImage::from_rgba_unmultiplied([2, 1], &[255, 0, 0, 255, 0, 0, 0, 0]);
        let png = top_ui::vdp::png(&expected).unwrap();
        let mut frame = bridge.run(top_platform_sdl::ui_input(window, 0.), [], |ui| {
            ui.ctx().copy_image(expected.clone());
        });
        assert_eq!(frame.clipboard_image.as_ref().unwrap().size, [2, 1]);
        platform.apply_frame(window, &mut frame).unwrap();
        let mut size = 0;
        // SAFETY: video is initialized, SDL allocates the returned buffer and
        // reports its length. Free it with SDL's allocator after comparison.
        unsafe {
            let data =
                sdl3_sys::clipboard::SDL_GetClipboardData(c"image/png".as_ptr(), &raw mut size);
            assert!(!data.is_null());
            assert_eq!(std::slice::from_raw_parts(data.cast::<u8>(), size), png);
            sdl3_sys::stdinc::SDL_free(data);
        }
        // Replacement exercises cleanup of the image callback allocation.
        set_clipboard(window.subsystem(), "replaced image").unwrap();
    }

    /// Keys held when the window loses focus never see their key-up, so the
    /// pump releases them for the runtime's next field.
    fn focus_loss_releases_keys(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        let mut provider = platform.input_provider();
        let mut changes = Vec::new();
        push_key(events, window.id(), Keycode::A, Scancode::A, Mod::NOMOD);
        platform.pump(window, bridge, None, false);
        provider.poll(1, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        events
            .push_event(Event::Window {
                timestamp: 0,
                window_id: window.id(),
                win_event: WindowEvent::FocusLost,
            })
            .unwrap();
        platform.pump(window, bridge, None, false);
        provider.poll(2, &mut |change| {
            changes.push((change.control, change.pressed));
        });
        assert_eq!(changes, [(Control::Key(4), true), (Control::Key(4), false)]);
    }

    /// A flipped wheel already carries the system's natural-scrolling
    /// direction, so the notches reach the UI as SDL reports them.
    fn wheel_keeps_the_system_direction(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        for direction in [MouseWheelDirection::Normal, MouseWheelDirection::Flipped] {
            events
                .push_event(Event::MouseWheel {
                    timestamp: 0,
                    window_id: window.id(),
                    which: 0,
                    x: 0.5,
                    y: -2.,
                    direction,
                    mouse_x: 0.,
                    mouse_y: 0.,
                    integer_x: 0,
                    integer_y: -2,
                })
                .unwrap();
            let batch = platform.pump(window, bridge, None, false);
            assert!(
                matches!(batch.ui.as_slice(), [UiEvent::Scroll { delta, unit: ScrollUnit::Line, .. }] if delta.map(f32::to_bits) == [0.5_f32, -2.].map(f32::to_bits)),
                "{direction:?}"
            );
        }
    }

    struct PausedFixture(TestPatternSession, mpsc::SyncSender<()>);

    impl RuntimeSession for PausedFixture {
        fn core(&mut self) -> &mut dyn CoreSession {
            &mut self.0
        }

        fn cut(&self) -> Time {
            Time::md(0)
        }

        fn ticks_per_second(&self) -> NonZeroU64 {
            NonZeroU64::new(1_000_000).unwrap()
        }

        fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
            if label == "barrier" {
                self.1.send(()).unwrap();
            }
            Ok(Vec::new())
        }
    }

    fn paused_runtime_events(
        window: &Window,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
        audio: SdlAudioDevice,
    ) {
        let (entered, wait) = mpsc::sync_channel(0);
        let options = RuntimeOptions {
            audio_device: Box::new(audio),
            ..RuntimeOptions::default()
        };
        let (runtime, _) = Runtime::spawn_with(MonotonicClock::default(), None, options, |_| {
            Ok(PausedFixture(TestPatternSession::new(), entered))
        })
        .unwrap();
        for tag in 0..3 {
            let label = if tag == 2 { "barrier" } else { "save" };
            runtime
                .send(
                    tag,
                    Command::Save {
                        label: label.into(),
                    },
                )
                .unwrap();
        }
        // When command 2 enters the session, both preceding replies are queued.
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let batch = platform.pump(window, bridge, Some(&runtime), false);
        let tags: Vec<_> = batch
            .runtime
            .into_iter()
            .filter_map(|event| match event {
                RuntimeEvent::Command { tag, .. } if tag < 2 => Some(tag),
                _ => None,
            })
            .collect();
        assert_eq!(tags, [0, 1]);
        assert!(runtime.status().paused);
        runtime.shutdown().unwrap();
    }

    fn area_conversion() {
        let caret = Rect {
            x: 15,
            y: 9,
            width: 3,
            height: 15,
        };
        for (density, [x, y, w, h]) in [
            (1., [15, 9, 3, 15]),
            (1.5, [10, 6, 2, 10]),
            (2., [8, 5, 1, 7]),
        ] {
            let (area, cursor) = text_input_area(caret, density);
            assert_eq!([area.x, area.y, area.w, area.h], [x, y, w, h]);
            assert_eq!(cursor, 0);
        }
    }

    #[derive(Clone, Default)]
    struct Recording {
        active: Rc<Cell<bool>>,
        updates: Rc<RefCell<Vec<TreeUpdate>>>,
        actions: Rc<RefCell<Vec<ActionRequest>>>,
    }
    impl AccessibilityAdapter for Recording {
        fn is_active(&self) -> bool {
            self.active.get()
        }
        fn update(&mut self, update: TreeUpdate) {
            self.updates.borrow_mut().push(update);
        }
        fn drain_actions(&mut self, action: &mut dyn FnMut(ActionRequest)) {
            self.actions.borrow_mut().drain(..).for_each(action);
        }
    }

    fn sc_typing_target() -> top_runtime::input::TypingTarget {
        use top_host_api::DevicePath;
        use top_runtime::input::{DeclaredBindings, TypingKeys, TypingTarget};
        let sc_decl = top_runtime::family::DeviceDecl {
            id: 0,
            label: "SC-3000 keyboard",
            controls: None,
            keys: Some(&top_session::SC_KEYBOARD),
        };
        TypingTarget {
            path: DevicePath::CONSOLE,
            keys: TypingKeys::for_declared(
                &[(DevicePath::CONSOLE, &sc_decl)],
                DevicePath::CONSOLE,
                &top_session::SC_KEYBOARD,
                &DeclaredBindings::default(),
            ),
            characters: &[],
        }
    }

    fn sc_capture_yields_to_text_field(
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &mut UiBridge,
    ) {
        use top_host_api::DevicePath;
        use top_ui::shell::{TypingDevice, TypingState};

        let mut shell = top_ui::shell::Shell::default();
        shell.set_typing(TypingState {
            devices: vec![TypingDevice {
                path: DevicePath::CONSOLE,
                label: "SC-3000 keyboard".into(),
                plain_escape: true,
            }],
            active: Some(DevicePath::CONSOLE),
        });
        platform.set_typing(Some(sc_typing_target()));
        let provider = platform.input_provider();
        let key = Control::Key(4);
        let push_a = || push_key(events, window.id(), Keycode::A, Scancode::A, Mod::NOMOD);
        let ui_input = |time| UiInput {
            size: [192, 128],
            scale: 1.,
            time,
            focused: true,
        };
        assert!(!shell.owns_input(bridge));
        push_a();
        let batch = platform.pump(window, bridge, None, shell.owns_input(bridge));
        assert!(batch.ui.is_empty() && batch.pressed.is_empty());
        assert_eq!(provider.typing_target(), Some(DevicePath::CONSOLE));
        assert!(provider.is_typing_pressed(key));

        let mut text = String::new();
        bridge
            .run(ui_input(0.), [], |ui| {
                ui.text_edit_singleline(&mut text).request_focus();
            })
            .textures
            .clear();
        bridge
            .run(ui_input(1.), [], |ui| {
                ui.text_edit_singleline(&mut text);
            })
            .textures
            .clear();
        assert!(shell.owns_input(bridge));
        push_a();
        push_editing(window.id(), c"a", 0, 1);
        push(SDL_Event {
            text: SDL_TextInputEvent {
                r#type: SDL_EVENT_TEXT_INPUT,
                windowID: SDL_WindowID(window.id()),
                text: c"a".as_ptr(),
                ..Default::default()
            },
        });
        let batch = platform.pump(window, bridge, None, shell.owns_input(bridge));
        assert_eq!(batch.pressed, [key]);
        assert!(matches!(batch.ui.as_slice(), [
            UiEvent::Key { key: Key::A, pressed: true, .. },
            UiEvent::Preedit { .. },
            UiEvent::Commit(commit),
        ] if commit == "a"));
        assert_eq!(provider.typing_target(), None);
        assert!(!provider.is_typing_pressed(key));
        bridge
            .run(ui_input(2.), batch.ui, |ui| {
                ui.text_edit_singleline(&mut text);
            })
            .textures
            .clear();
        assert_eq!(text, "a");

        bridge
            .run(ui_input(3.), [], |ui| {
                ui.text_edit_singleline(&mut text).surrender_focus();
            })
            .textures
            .clear();
        bridge.run(ui_input(4.), [], |_| {}).textures.clear();
        assert!(!shell.owns_input(bridge));
        let batch = platform.pump(window, bridge, None, shell.owns_input(bridge));
        assert!(batch.ui.is_empty() && batch.pressed.is_empty());
        assert_eq!(provider.typing_target(), Some(DevicePath::CONSOLE));
        assert!(!provider.is_typing_pressed(key));
        push_a();
        let batch = platform.pump(window, bridge, None, shell.owns_input(bridge));
        assert!(batch.ui.is_empty() && batch.pressed.is_empty());
        assert_eq!(provider.typing_target(), Some(DevicePath::CONSOLE));
        assert!(provider.is_typing_pressed(key));
        platform.set_typing(None);
    }

    fn ui_round_trip(
        window: &Window,
        platform: &mut SdlPlatform<Recording>,
        adapter: &Recording,
        bridge: &mut UiBridge,
    ) {
        let mut text = String::new();
        let mut focused = false;
        let mut pass =
            |bridge: &mut UiBridge, events: Vec<UiEvent>, time, focus, editing, secret| {
                let mut frame = bridge.run(
                    UiInput {
                        size: [192, 128],
                        scale: 1.,
                        time,
                        focused: focus,
                    },
                    events,
                    |ui| {
                        let edit = ui.add(egui::TextEdit::singleline(&mut text).password(secret));
                        let leave = ui.button("Done");
                        match editing {
                            Some(true) => edit.request_focus(),
                            Some(false) => leave.request_focus(),
                            None => {}
                        }
                    },
                );
                frame.textures.clear();
                frame
            };
        let empty = pass(bridge, Vec::new(), 0., focused, None, false);
        assert!(empty.accessibility.is_none());
        adapter.active.set(true);
        assert!(platform.pump(window, bridge, None, true).ui.is_empty());
        focused = true;
        let _request = pass(bridge, Vec::new(), 1., focused, Some(true), true);
        let mut entered = pass(bridge, Vec::new(), 2., focused, None, true);
        let input = entered.text_input.unwrap();
        assert!(input.secret);
        entered.clipboard = Some("copied by the UI".into());
        platform.apply_frame(window, &mut entered).unwrap();
        assert_eq!(clipboard(window.subsystem()).unwrap(), "copied by the UI");
        assert_active(window, true);
        let mut area = SDL_Rect::default();
        let mut cursor = -1;
        // SAFETY: valid window on main thread and both outputs are writable.
        assert!(unsafe { SDL_GetTextInputArea(window.raw(), &raw mut area, &raw mut cursor) });
        let (expected, offset) = text_input_area(input.caret, window.pixel_density());
        assert_eq!(
            [area.x, area.y, area.w, area.h, cursor],
            [expected.x, expected.y, expected.w, expected.h, offset]
        );

        let target = {
            let updates = adapter.updates.borrow();
            let update = updates.last().unwrap();
            assert!(update.tree.is_some());
            update
                .nodes
                .iter()
                .find(|(_, node)| node.role() == Role::PasswordInput)
                .unwrap()
                .0
        };
        adapter.actions.borrow_mut().push(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: target,
            data: None,
        });
        push_editing(window.id(), c"compose", 0, 7);
        let batch = platform.pump(window, bridge, None, true);
        assert!(matches!(batch.ui.as_slice(), [
            UiEvent::Preedit { .. }, UiEvent::Accessibility(request)
        ] if request.action == Action::Focus && request.target_node == target));
        let mut reset = pass(bridge, batch.ui, 3., focused, None, true);
        reset.text_input.as_mut().unwrap().reset = true;
        // The operation must succeed while leaving SDL text input active.
        // Dummy supplies no live IME to observe the dismissed composition.
        platform.apply_frame(window, &mut reset).unwrap();
        assert_active(window, true);

        // Device-side dismissal is recovered from the next editing frame.
        // SAFETY: this is the live test window on the main thread.
        assert!(unsafe { SDL_StopTextInput(window.raw()) });
        assert_active(window, false);
        platform.apply_frame(window, &mut reset).unwrap();
        assert_active(window, true);

        adapter.active.set(false);
        platform.pump(window, bridge, None, false);
        let _request = pass(bridge, Vec::new(), 4., focused, Some(false), true);
        let mut left: UiFrame = pass(bridge, Vec::new(), 5., focused, None, true);
        assert!(left.accessibility.is_none());
        assert!(left.text_input.is_none());
        platform.apply_frame(window, &mut left).unwrap();
        assert_active(window, false);
    }

    fn assert_active(window: &Window, expected: bool) {
        // SAFETY: queries the live window from the main thread.
        assert_eq!(unsafe { SDL_TextInputActive(window.raw()) }, expected);
    }

    fn render_events(window: &Window, platform: &mut SdlPlatform<Recording>, bridge: &UiBridge) {
        let mut backend = SdlBackend::default();
        backend.attach_window(create_canvas(window, Some(c"software")).unwrap());
        assert_eq!(backend.caps().vsync, &[top_gfx::Vsync::Off]);
        assert!(!backend.prepare_vsync(1));
        backend
            .configure_surface(&SurfaceConfig { size: [192, 128] })
            .unwrap();
        let sampler = Sampler {
            min: Filter::Nearest,
            mag: Filter::Nearest,
            wrap: Wrap::Clamp,
        };
        let id = backend
            .tex_create(&TexDesc {
                size: [1, 1],
                sampler,
            })
            .unwrap();
        let marker = c"top.test.original_renderer";
        // SAFETY: the live window owns the current renderer, and the
        // renderer's property set lives until the canvas is replaced.
        unsafe {
            let renderer = SDL_GetRenderer(window.raw());
            assert!(!renderer.is_null());
            assert!(SDL_SetBooleanProperty(
                SDL_GetRendererProperties(renderer),
                marker.as_ptr(),
                true
            ));
        }
        for (kind, expected) in [
            (SDL_EVENT_RENDER_TARGETS_RESET, RenderEvent::TargetsReset),
            (SDL_EVENT_RENDER_DEVICE_RESET, RenderEvent::DeviceReset),
            (SDL_EVENT_RENDER_DEVICE_LOST, RenderEvent::DeviceLost),
        ] {
            for window_id in [u32::MAX, window.id()] {
                push(SDL_Event {
                    render: SDL_RenderEvent {
                        r#type: kind,
                        windowID: SDL_WindowID(window_id),
                        ..Default::default()
                    },
                });
            }
            assert_eq!(
                platform.pump(window, bridge, None, false).render,
                [expected]
            );
            recover_renderer(window, &mut backend, expected, Some(c"software")).unwrap();
            // SAFETY: recovery has succeeded on this live window.
            unsafe {
                let renderer = SDL_GetRenderer(window.raw());
                assert!(!renderer.is_null());
                assert_eq!(
                    SDL_GetBooleanProperty(
                        SDL_GetRendererProperties(renderer),
                        marker.as_ptr(),
                        false
                    ),
                    expected != RenderEvent::DeviceLost
                );
            }
            assert!(backend.begin_frame().is_ok());
            backend
                .tex_update(
                    id,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1,
                        height: 1,
                    },
                    &[[255; 4]],
                    sampler,
                )
                .unwrap();
        }
    }

    fn wait_event_wakes_and_preserves_queued_events(
        sdl: &sdl3::Sdl,
        window: &Window,
        events: &EventSubsystem,
        platform: &mut SdlPlatform<Recording>,
        bridge: &UiBridge,
    ) {
        let _ = platform.pump(window, bridge, None, false);
        let wake = top_platform_sdl::repaint_waker(sdl).unwrap();
        let start = std::time::Instant::now();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2));
            wake();
        });
        platform.wait_event(Duration::from_millis(500));
        handle.join().unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(250),
            "wait_event did not wake on repaint_waker ({:?})",
            start.elapsed()
        );
        let _ = platform.pump(window, bridge, None, false);

        push_key(events, window.id(), Keycode::A, Scancode::A, Mod::NOMOD);
        platform.wait_event(Duration::from_millis(50));
        let batch = platform.pump(window, bridge, None, false);
        assert_eq!(batch.pressed, [Control::Key(Scancode::A as u16)]);
        events
            .push_event(Event::KeyUp {
                timestamp: 0,
                window_id: window.id(),
                keycode: Some(Keycode::A),
                scancode: Some(Scancode::A),
                keymod: Mod::NOMOD,
                repeat: false,
                which: 0,
                raw: 0,
            })
            .unwrap();
        let _ = platform.pump(window, bridge, None, false);
    }

    fn push_key(
        events: &EventSubsystem,
        window_id: u32,
        keycode: Keycode,
        scancode: Scancode,
        keymod: Mod,
    ) {
        events
            .push_event(Event::KeyDown {
                timestamp: 0,
                window_id,
                keycode: Some(keycode),
                scancode: Some(scancode),
                keymod,
                repeat: false,
                which: 0,
                raw: 0,
            })
            .unwrap();
    }

    fn push_editing(window_id: u32, text: &'static std::ffi::CStr, start: i32, length: i32) {
        push(SDL_Event {
            edit: SDL_TextEditingEvent {
                r#type: SDL_EVENT_TEXT_EDITING,
                windowID: SDL_WindowID(window_id),
                text: text.as_ptr(),
                start,
                length,
                ..Default::default()
            },
        });
    }

    fn push(mut event: SDL_Event) {
        // SAFETY: callers initialize the event member matching the type tag.
        // Any string pointers point to static storage.
        assert!(
            unsafe { SDL_PushEvent(&raw mut event) },
            "{}",
            sdl3::get_error()
        );
    }

    fn release_drivers() {
        let video: Vec<_> = sdl3::video::drivers().collect();
        let audio: Vec<_> = sdl3::audio::drivers().collect();
        println!("SDL video drivers: {}", video.join(", "));
        println!("SDL audio drivers: {}", audio.join(", "));
        for name in ["dummy", "offscreen", "wayland", "x11"] {
            assert!(video.contains(&name), "missing SDL video driver {name}");
        }
        for name in ["dummy", "alsa", "pipewire", "pulseaudio"] {
            assert!(audio.contains(&name), "missing SDL audio driver {name}");
        }
    }
}
