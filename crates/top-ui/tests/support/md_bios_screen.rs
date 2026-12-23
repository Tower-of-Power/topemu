// SPDX-License-Identifier: MPL-2.0
//! The Mega CD rows of the Mega Drive BIOS page: the menu of one region's
//! images, with synthetic names.

use super::{Gallery, GalleryOptions, Role, a7800_screens::settings_model};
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
    let options = GalleryOptions(vec![], vec![]);
    let (global, per_game) = (BTreeMap::new(), BTreeMap::new());
    let bios = page(chosen);
    let model = SettingsModel {
        bios: Some(&bios),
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
    let mut draw = |gallery: &mut Gallery, events: Vec<UiEvent>| {
        gallery.see().page(events, |ui| {
            let opener = ui.button("Open");
            if !window.is_open() {
                window.open_bios_for(&opener, System::MegaDrive);
            }
            window.show(ui, &model);
        })
    };
    draw(&mut gallery, vec![]);
    let closed = draw(&mut gallery, vec![]);
    let shown = chosen.map_or(AUTOMATIC, |at| LABELS[at]);
    assert_eq!(closed.node(Role::ComboBox, MENU).1.value(), Some(shown));
    draw(&mut gallery, vec![closed.click(Role::ComboBox, MENU)]);
    let open = draw(&mut gallery, vec![]);
    for label in LABELS.iter().chain([&AUTOMATIC]) {
        open.node(Role::Button, label);
    }
    open.dump(scene);
    draw(&mut gallery, vec![open.click(Role::Button, value)]);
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
