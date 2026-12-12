// SPDX-License-Identifier: MPL-2.0
/// Two removals from one pass of the Game list page remove the two
/// folders the player saw, not the second one's new neighbour.
#[test]
fn removals_in_one_pass_remove_the_folders_drawn() {
    let scratch = Scratch::new("desktop-folders");
    let mut app = desktop(&scratch.0.join("config"));
    let folders: Vec<_> = ["a", "b", "c"].map(|name| scratch.0.join(name)).into();
    for folder in &folders {
        fs::create_dir_all(folder).unwrap();
        app.config.settings.add_content_path(folder.clone());
    }
    let browse = app.settings_edits(vec![
        SettingsEdit::Folder(FolderEdit::Remove(0)),
        SettingsEdit::Folder(FolderEdit::Remove(1)),
    ]);
    assert!(!browse);
    assert_eq!(app.config.settings.content_paths, [folders[2].clone()]);
}
