// SPDX-License-Identifier: MPL-2.0
#[test]
fn a_game_switch_starts_a_new_rewind_history() {
    let scratch = Scratch::new("desktop-rewind-switch");
    let root = scratch.0.join("config");
    let mut app = desktop(&root);
    let first = write(&scratch.0, "first.bin", &counter(b'A'));
    let second = write(&scratch.0, "second.bin", &counter(b'B'));
    app.open(&first).unwrap();
    let core = &mut game(&mut app).core;
    command(core, Command::Pause);
    for _ in 0..6 {
        command(core, Command::RunField);
    }
    assert!(core.runtime.status().rewind_fields >= 6);

    app.open(&second).unwrap();
    let core = &mut game(&mut app).core;
    command(core, Command::Pause);
    command(core, Command::RunField);
    let fields = core.runtime.status().rewind_fields;
    assert!(fields > 0);
    command(core, Command::Rewind { fields });
    assert_eq!(core.runtime.status().rewind_fields, 0);
    assert_eq!(core.runtime.status().cut, top_host_api::Time::md(0));
    app.close().unwrap();
}
