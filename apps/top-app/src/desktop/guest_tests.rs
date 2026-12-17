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

#[test]
fn guest_notice_holds_only_the_pause_it_made() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-notice");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'G'));
    app.open(&rom).unwrap();
    let id = game(&mut app).id;
    wait_for("the game to run", || !paused(&mut app));

    // The first card pauses the running game; a second kind waits behind it.
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    app.event(guest(Kind::X32DmaSourceUnmapped, 0x400));
    pump(&mut app);
    assert!(paused(&mut app));
    let (owner, first) = app.shell.guest_diagnostic().unwrap();
    assert_eq!(owner, id);
    assert!(first.title.contains("RV"), "{}", first.title);
    // Cartridge games keep ROM context (hash of the launched bytes, labels)
    // since the Mega Drive detectors (#37), so the prompt names the ROM.
    assert!(first.prompt.contains("ROM SHA-1"), "{}", first.prompt);
    app.guest_closed();
    let (_, second) = app.shell.guest_diagnostic().unwrap();
    assert!(second.title.contains("DMA"), "{}", second.title);
    pump(&mut app);
    assert!(paused(&mut app), "still held behind the second card");
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    pump(&mut app);
    assert!(!paused(&mut app), "the notice resumes its own pause");

    // A pause the player made stays after the card closes.
    command(&mut game(&mut app).core, Command::UserPause);
    app.event(guest(Kind::X32InterruptWhileRv, 0xff_fff9));
    pump(&mut app);
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    pump(&mut app);
    assert!(paused(&mut app));
    app.close().unwrap();
}

#[test]
fn a_card_that_arrives_before_the_pause_reply_keeps_the_pause() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-reply");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'G'));
    app.open(&rom).unwrap();
    wait_for("the game to run", || !paused(&mut app));

    // The only card closes before the runtime has answered `NoticePause`,
    // and another kind arrives before that answer too.
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    app.event(guest(Kind::X32DmaSourceUnmapped, 0x400));
    // The first pump delivers the answer; the second waits for anything
    // the answer made the desktop send, which is where a resume would be.
    pump(&mut app);
    pump(&mut app);
    let (_, card) = app.shell.guest_diagnostic().unwrap();
    assert!(card.title.contains("DMA"), "{}", card.title);
    assert!(
        paused(&mut app),
        "the answer must not resume behind the new card"
    );
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    pump(&mut app);
    assert!(!paused(&mut app), "closing the new card resumes its pause");

    // With no new card, the answer still releases the pause it made.
    app.event(guest(Kind::X32InterruptWhileRv, 0xff_fff9));
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    pump(&mut app);
    pump(&mut app);
    assert!(!paused(&mut app));
    app.close().unwrap();
}

/// Issue 208 review: the card closes before the runtime answers its
/// `NoticePause`, and the player presses Pause straight away. The press
/// pauses the running game; the notice's reply must not resume it.
#[test]
fn a_pause_press_after_an_early_card_close_keeps_the_game_paused() {
    use top_host_api::guest::GuestDiagnosticKind as Kind;
    let scratch = Scratch::new("desktop-guest-toggle");
    let mut app = desktop(&scratch.0.join("config"));
    let rom = write(&scratch.0, "game.bin", &counter(b'P'));
    app.open(&rom).unwrap();
    pump(&mut app);
    wait_for("the game to run", || !paused(&mut app));
    let gate = block(&mut app);
    app.event(guest(Kind::X32RvWindowFetch, 0x88_020a));
    app.shell.clear_guest_diagnostic();
    app.guest_closed();
    assert!(!game(&mut app).paused(), "the release returns to running");
    app.game_command(ShellCommand::TogglePause).unwrap();
    assert!(game(&mut app).paused(), "the press pauses");
    gate.send(()).unwrap();
    pump(&mut app);
    pump(&mut app);
    assert!(paused(&mut app), "the player's pause holds");
    assert_eq!(game(&mut app).pause_intent, None);
    app.close().unwrap();
}
