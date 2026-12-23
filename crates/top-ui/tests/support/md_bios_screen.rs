// SPDX-License-Identifier: MPL-2.0
//! The Mega CD rows of the Mega Drive BIOS page: the menu of one region's
//! images, with synthetic names.

use super::{Gallery, GalleryOptions, Key, Role, State, a7800_screens::settings_model, press};
use std::collections::BTreeMap;
use top_ui::{
    UiEvent,
    game_list::System,
    settings::{
        BiosEdit, BiosImage, BiosImages, BiosPage, BiosRow, SettingsEdit, SettingsModel,
        SettingsWindow,
    },
};

const SLOT: &str = "mega_cd_usa";
const MENU: &str = "Mega CD BIOS · USA: version";
const AUTOMATIC: &str = "Automatic (Synthetic Rev B · Model 1)";
const LABELS: [&str; 3] = [
    "Synthetic Rev B · Model 1",
    "Synthetic CDX · CDX / Multi-Mega",
    "Unverified · mine.bin · SHA-1 01234567",
];

fn page(chosen: Option<usize>) -> BiosPage {
    BiosPage {
        folder: "/home/player/TopEmu/BIOS".into(),
        rows: vec![BiosRow {
            key: SLOT,
            label: "Mega CD BIOS · USA",
            status: "revb.bin · 131072 bytes · Verified: Synthetic Rev B".into(),
            detail: "Synthetic image.".into(),
            overridden: chosen.is_some(),
            warning: false,
            alternative_boot: None,
            candidates: vec![],
        }],
        images: vec![BiosImages {
            slot: SLOT,
            automatic: AUTOMATIC.into(),
            images: LABELS
                .iter()
                .enumerate()
                .map(|(at, label)| BiosImage {
                    path: format!("{at}.bin").into(),
                    label: (*label).into(),
                    sha1: at.to_string(),
                })
                .collect(),
            chosen,
        }],
        ..BiosPage::default()
    }
}

/// Open the menu, pick `value`, and return what the window asks for.
fn pick(chosen: Option<usize>, value: &str, scene: &str) -> Vec<SettingsEdit> {
    let bios = page(chosen);
    with_page(&bios, |draw| {
        let closed = draw(vec![]);
        let shown = chosen.map_or(AUTOMATIC, |at| LABELS[at]);
        assert_eq!(closed.node(Role::ComboBox, MENU).1.value(), Some(shown));
        draw(vec![closed.click(Role::ComboBox, MENU)]);
        let open = draw(vec![]);
        for label in LABELS.iter().chain([&AUTOMATIC]) {
            open.node(Role::Button, label);
        }
        open.dump(scene);
        draw(vec![open.click(Role::Button, value)]);
        // The menu is closed and has the focus again.
        let after = draw(vec![]);
        assert!(after.find(Role::Button, LABELS[0]).is_none());
        assert_eq!(after.tree.focus, after.node(Role::ComboBox, MENU).0);
    })
}

/// Show `bios` in the settings window for `script`, which draws one pass per
/// call, and return what the window asked for.
fn with_page(
    bios: &BiosPage,
    script: impl FnOnce(&mut dyn FnMut(Vec<UiEvent>) -> State),
) -> Vec<SettingsEdit> {
    let options = GalleryOptions(vec![], vec![]);
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let model = SettingsModel {
        bios: Some(bios),
        systems: &[System::MegaDrive],
        game_system: Some(System::MegaDrive),
        ..settings_model(&options, &global, &per_game)
    };
    let mut gallery = Gallery {
        window: Some([1440, 960]),
        scale: Some(1.),
        ..Gallery::default()
    };
    let mut window = SettingsWindow::default();
    let mut opened = false;
    let mut draw = |events: Vec<UiEvent>| {
        gallery.see().page(events, |ui| {
            let opener = ui.button("Open");
            // Once: a script that closes the window by mistake must fail.
            if !std::mem::replace(&mut opened, true) {
                window.open_bios_for(&opener, System::MegaDrive);
            }
            window.show(ui, &model);
        })
    };
    draw(vec![]);
    script(&mut draw);
    window.take_edits()
}

#[test]
fn a_mega_cd_row_names_its_images_and_returns_to_automatic() {
    let edits = pick(None, LABELS[1], "mega-cd-bios-automatic");
    assert!(
        matches!(&edits[..], [SettingsEdit::Bios(BiosEdit::ChooseCandidate(SLOT, path))]
            if path.as_os_str() == "1.bin"),
        "{edits:?}"
    );
    let edits = pick(Some(2), AUTOMATIC, "mega-cd-bios-chosen");
    assert!(
        matches!(&edits[..], [SettingsEdit::Bios(BiosEdit::UseFolder(SLOT))]),
        "{edits:?}"
    );
}

#[test]
fn tab_follows_the_reading_order_of_a_bios_row() {
    let bios = page(Some(1));
    with_page(&bios, |draw| {
        // Opened at the BIOS section, the window focuses the first button.
        let first = draw(vec![]);
        let choose = first.node(Role::Button, "Choose file for Mega CD BIOS · USA");
        let folder = first.node(Role::Button, "Use BIOS folder for Mega CD BIOS · USA");
        assert_eq!(first.tree.focus, choose.0);
        let [left, right] = [choose, folder].map(|(_, node)| node.bounds().unwrap());
        assert!(left.x1 <= right.x0, "the buttons keep their places");
        draw(press(Key::Tab).into());
        let next = draw(vec![]);
        assert_eq!(next.tree.focus, folder.0);
    });
}

#[test]
fn the_focus_returns_after_a_candidate_menu_closes() {
    const CANDIDATES: &str = "Choose BIOS candidate for Mega CD BIOS · USA";
    for (files, back) in [
        (2, (Role::ComboBox, CANDIDATES)),
        // The menu goes with its last file.
        (1, (Role::Button, "Choose file for Mega CD BIOS · USA")),
    ] {
        let mut bios = page(None);
        bios.images.clear();
        bios.rows[0].candidates = (0..files)
            .map(|at| (format!("{at}.bin").into(), format!("Synthetic {at}")))
            .collect();
        let edits = with_page(&bios, |draw| {
            let closed = draw(vec![]);
            draw(vec![closed.click(Role::ComboBox, CANDIDATES)]);
            draw(vec![]).node(Role::Button, "Synthetic 0");
            draw(press(Key::Escape).into());
            let cancelled = draw(vec![]);
            assert!(cancelled.find(Role::Button, "Synthetic 0").is_none());
            let menu = cancelled.node(Role::ComboBox, CANDIDATES).0;
            assert_eq!(cancelled.tree.focus, menu, "Escape");

            draw(vec![cancelled.click(Role::ComboBox, CANDIDATES)]);
            let open = draw(vec![]);
            draw(vec![open.click(Role::Button, "Synthetic 0")]);
            let after = draw(vec![]);
            assert!(after.find(Role::Button, "Synthetic 0").is_none());
            assert_eq!(after.tree.focus, after.node(back.0, back.1).0, "{files}");
        });
        assert!(
            matches!(&edits[..], [SettingsEdit::Bios(BiosEdit::ChooseCandidate(SLOT, path))]
                if path.as_os_str() == "0.bin"),
            "{edits:?}"
        );
    }
}

#[test]
fn escape_closes_the_image_menu_and_returns_the_focus() {
    let bios = page(None);
    let edits = with_page(&bios, |draw| {
        let closed = draw(vec![]);
        draw(vec![closed.click(Role::ComboBox, MENU)]);
        draw(vec![]).node(Role::Button, LABELS[0]);
        draw(press(Key::Escape).into());
        let after = draw(vec![]);
        assert!(after.find(Role::Button, LABELS[0]).is_none());
        assert_eq!(after.tree.focus, after.node(Role::ComboBox, MENU).0);
    });
    assert!(edits.is_empty(), "{edits:?}");
}
