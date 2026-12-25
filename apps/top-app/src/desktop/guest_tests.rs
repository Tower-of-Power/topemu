// SPDX-License-Identifier: MPL-2.0
fn guest(kind: top_host_api::guest::GuestDiagnosticKind, address: u32) -> Event {
    Event::GuestDiagnostic(top_host_api::guest::GuestDiagnostic {
        kind,
        cpu: top_host_api::guest::GuestCpu::M68000,
        access: top_host_api::guest::GuestAccess::Fetch,
        address,
        at: 1,
        cause: None,
        detail: top_host_api::guest::GuestDetail::None,
    })
}

/// Deliver the replies the runtime has sent, as the frame pump does.
fn pump(app: &mut Desktop) {
    barrier(app);
    let mut events = Vec::new();
    game(app).core.drain(&mut events);
    for event in events {
        app.event(event);
    }
}

fn paused(app: &mut Desktop) -> bool {
    game(app).core.runtime.status().paused
}

/// UX-A1 (plan r3 §2.5 D1): a guest diagnostic never pauses the game or
/// takes its input. Every card reaches the shell, which keeps it for the
/// game's Details and, in the Developer view, shows it as a toast.
#[test]
fn guest_diagnostics_never_pause_the_game() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-notice");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'G'));
    app.open(&rom).unwrap();
    let id = game(&mut app).id;
    wait_for("the game to run", || !paused(&mut app));

    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    app.event(guest(Kind::X32DmaSourceUnmapped, 0x400));
    pump(&mut app);
    pump(&mut app);
    assert!(!paused(&mut app), "a diagnostic never pauses the game");
    assert!(!game(&mut app).paused());
    assert!(!app.shell.owns_input(&app.bridge));
    let (owner, cards) = app.shell.guest_diagnostics().unwrap();
    assert_eq!(owner, id);
    assert_eq!(cards.len(), 2);
    assert!(cards[0].title.contains("RV"), "{}", cards[0].title);
    assert!(cards[1].title.contains("DMA"), "{}", cards[1].title);
    // Cartridge games keep ROM context (hash of the launched bytes, labels)
    // since the Mega Drive detectors (#37), so the prompt names the ROM.
    assert!(cards[0].prompt.contains("ROM SHA-1"), "{}", cards[0].prompt);
    assert_eq!(app.shell.library.developer_notes(id).len(), 2);

    // A pause the player makes stays theirs.
    command(&mut game(&mut app).core, Command::UserPause);
    app.event(guest(Kind::X32InterruptWhileRv, 0xff_fff9));
    pump(&mut app);
    assert!(paused(&mut app));
    app.close().unwrap();
}

/// Diagnostics turned off in the settings drop every card, and later
/// reports are not kept.
#[test]
fn guest_diagnostics_turned_off_are_not_kept() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-off");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'O'));
    app.open(&rom).unwrap();
    wait_for("the game to run", || !paused(&mut app));
    app.config
        .settings
        .options
        .insert(super::guest::GUEST_DIAGNOSTICS_KEY.into(), "off".into());
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    assert!(app.shell.guest_diagnostic().is_none());
    assert!(!paused(&mut app));
    app.close().unwrap();
}

/// The toast is advice for the author of the image. A released game keeps
/// the note in its Details and nothing over the picture.
#[test]
fn guest_toast_needs_an_own_build_and_the_note_does_not() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-release");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'R'));
    // The Mega Drive has no release catalogue: with no symbols beside it,
    // this image may be a released game.
    app.open(&rom).unwrap();
    let id = game(&mut app).id;
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    assert!(app.shell.guest_toast_card().is_none());
    assert_eq!(app.shell.library.developer_notes(id).len(), 1);

    let mut report = |symbols, release, address| {
        game(&mut app).guest_image = super::guest::GuestImage { symbols, release };
        app.event(guest(Kind::X32DmaSourceUnmapped, address));
        (
            app.shell.guest_toast_card().is_some(),
            app.shell.library.developer_notes(id).len(),
        )
    };
    assert_eq!(report(false, Some(true), 0x400), (false, 2));
    assert_eq!(report(false, Some(false), 0x404), (true, 3));
    assert_eq!(report(true, Some(true), 0x408), (true, 4));
    app.close().unwrap();

    // The same image with its symbols beside it is the author's build.
    write(&scratch.0, "game.sym", b"m68k 200 start\n");
    app.open(&rom).unwrap();
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    assert!(app.shell.guest_toast_card().is_some());
    app.close().unwrap();
}
