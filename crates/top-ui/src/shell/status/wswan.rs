// SPDX-License-Identifier: MPL-2.0
//! The panel belongs to the status bar, outside screenshots and shaders.

use top_host_api::wswan::{Orientation, Output, Panel};
use top_i18n::t;

use super::{Chip, Kind, Tone};

pub(super) fn chip(panel: Panel) -> Chip {
    let orientation = match panel.orientation {
        Orientation::Horizontal => t!("option-wswan-orientation-horizontal"),
        Orientation::Vertical => t!("option-wswan-orientation-vertical"),
    };
    let output = match panel.output {
        Output::Headphones => t!("option-wswan-output-headphones"),
        Output::Speaker => t!("option-wswan-output-speaker"),
    };
    let lamp = |on| if on { '●' } else { '○' };
    let circles: String = [4, 2, 1]
        .map(|mask| lamp(panel.circles & mask != 0))
        .into_iter()
        .collect();
    let mut label = vec![orientation, output];
    if panel.speaker {
        label.push(t!("wswan-panel-volume", level = panel.volume));
    }
    if panel.sleep {
        label.push(t!("wswan-panel-sleep"));
    }
    if panel.cartridge {
        label.push(t!("wswan-panel-cartridge"));
    }
    label.push(circles.clone());

    // Report the requested segments independently of the player's override.
    // Name each lit circle for screen readers.
    let mut lights = Vec::new();
    for (on, id) in [
        (panel.horizontal, "option-wswan-orientation-horizontal"),
        (panel.vertical, "option-wswan-orientation-vertical"),
        (panel.sleep, "wswan-panel-sleep"),
        (panel.cartridge, "wswan-panel-cartridge"),
        (panel.headphones, "option-wswan-output-headphones"),
        (panel.speaker, "option-wswan-output-speaker"),
        (panel.circles & 4 != 0, "wswan-panel-large"),
        (panel.circles & 2 != 0, "wswan-panel-medium"),
        (panel.circles & 1 != 0, "wswan-panel-small"),
    ] {
        if on {
            lights.push(t!(id));
        }
    }
    if lights.is_empty() {
        lights.push(t!("wswan-panel-none"));
    }
    let bars = [2, 1].map(|mask| lamp(panel.volume_segments & mask != 0));
    let volume = t!("wswan-panel-volume", level = panel.volume);
    let icons = t!("wswan-panel-lights", lights = lights.join(" · "));
    Chip {
        kind: Kind::Panel,
        label: label.join(" · "),
        short: Some(circles),
        description: format!("{icons}\n{volume} {}{}", bars[0], bars[1]),
        tone: Tone::Quiet,
        command: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wswan_status_distinguishes_the_grip_and_jack_from_the_lit_segments() {
        let panel = Panel {
            orientation: Orientation::Vertical,
            output: Output::Speaker,
            horizontal: true,
            vertical: false,
            sleep: true,
            circles: 5,
            cartridge: true,
            speaker: true,
            headphones: false,
            volume: 2,
            volume_segments: 1,
        };
        for tag in ["en-US", "pt-BR", "es", "de", "ja"] {
            let locale = top_i18n::LocaleSnapshot::for_tag(tag);
            let status = top_i18n::with_locale(&locale, || chip(panel));
            assert_eq!(status.short.as_deref(), Some("●○●"));
            let volume = t!(locale => "wswan-panel-volume", level = 2);
            assert!(status.label.contains(&volume));
            assert!(status.description.ends_with("○●"));
            for id in [
                "option-wswan-orientation-vertical",
                "option-wswan-output-speaker",
            ] {
                assert!(status.label.contains(&locale.t(id)), "{tag} {id}");
            }
            for id in [
                "option-wswan-orientation-horizontal",
                "wswan-panel-sleep",
                "wswan-panel-cartridge",
                "wswan-panel-large",
                "wswan-panel-small",
            ] {
                assert!(status.description.contains(&locale.t(id)), "{tag} {id}");
            }
            assert!(!status.description.contains(&locale.t("wswan-panel-medium")));
            let dark = Panel {
                orientation: Orientation::Horizontal,
                output: Output::Headphones,
                horizontal: false,
                sleep: false,
                cartridge: false,
                circles: 0,
                speaker: false,
                volume_segments: 0,
                ..panel
            };
            let status = top_i18n::with_locale(&locale, || chip(dark));
            assert!(
                status
                    .label
                    .contains(&locale.t("option-wswan-output-headphones"))
            );
            assert!(status.description.contains(&locale.t("wswan-panel-none")));
            assert_eq!(status.short.as_deref(), Some("○○○"));
        }
    }
}
