// SPDX-License-Identifier: MPL-2.0
//! Explicit desktop launch for Jaguar board bring-up.

use std::{collections::BTreeSet, ffi::OsString, fs, io, path::PathBuf};
use top_content::Source;
use top_i18n::t;
use top_runtime::{
    config::Config,
    launch::jag::{
        Board, BootError, Cartridge, CartridgeFormat, CdSpeed, ClockScale, Console, Expansion,
        Firmware, JagLaunch, JagOptions, JagStandard, MemoryTrack, Profile, Role,
    },
};
use top_ui::settings::DataFolder;

use super::{BoardSource, BoardStatus, Launch, Staged};
use crate::folders::{Folders, GameFiles};

#[derive(Default)]
pub(crate) struct Args {
    console: Option<PathBuf>,
    wave: Option<PathBuf>,
    cd: Option<PathBuf>,
    cd_eeprom: Option<PathBuf>,
    cart: Option<PathBuf>,
    memory_track: Option<MemoryTrack>,
    console_kind: Console,
    expansion: Expansion,
    pal: bool,
    machine_options: JagOptions,
}

impl Args {
    pub(crate) fn parse(args: &[OsString]) -> io::Result<Self> {
        let mut launch = Self::default();
        let mut seen = BTreeSet::new();
        for pair in args.chunks(2) {
            let [flag, value] = pair else {
                return Err(usage_error());
            };
            let flag = flag.to_str().ok_or_else(usage_error)?;
            if !seen.insert(flag) || value.to_string_lossy().starts_with("--") {
                return Err(usage_error());
            }
            match flag {
                "--console" => launch.console = Some(value.into()),
                "--wave" => launch.wave = Some(value.into()),
                "--cd" => launch.cd = Some(value.into()),
                "--cd-eeprom" => launch.cd_eeprom = Some(value.into()),
                "--cart" => launch.cart = Some(value.into()),
                "--memory-track" => {
                    launch.memory_track = Some(match value.to_str() {
                        Some("atmel") => MemoryTrack::At29c010,
                        Some("amd") => MemoryTrack::Am29f010,
                        _ => return Err(usage_error()),
                    });
                }
                "--boot" => {
                    launch.console_kind = match value.to_str() {
                        Some("k") => Console::SeriesK,
                        Some("m") => Console::ModelM,
                        Some("stub93") => Console::Stubulator93,
                        Some("stub94") => Console::Stubulator94,
                        Some("open") => Console::Open,
                        _ => return Err(usage_error()),
                    }
                }
                "--cd-boot" => {
                    launch.expansion = match value.to_str() {
                        Some("retail") => Expansion::Retail,
                        Some("developer") => Expansion::Developer,
                        _ => return Err(usage_error()),
                    }
                }
                "--cd-speed" => {
                    launch.machine_options.cd_speed = match value.to_str() {
                        Some("native") => CdSpeed::Native,
                        Some("1x") => CdSpeed::X1,
                        Some("2x") => CdSpeed::X2,
                        _ => return Err(usage_error()),
                    };
                }
                "--clock-scale" => {
                    launch.machine_options.clock_scale = match value.to_str() {
                        Some("1/1") => ClockScale::Stock,
                        Some("5/4") => ClockScale::FiveFour,
                        _ => return Err(usage_error()),
                    };
                }
                "--idle-loop-skip" => {
                    launch.machine_options.idle_loop_skip = match value.to_str() {
                        Some("off") => false,
                        Some("on") => true,
                        _ => return Err(usage_error()),
                    };
                }
                "--region" => {
                    launch.pal = match value.to_str() {
                        Some("pal") => true,
                        Some("ntsc") => false,
                        _ => return Err(usage_error()),
                    }
                }
                _ => return Err(usage_error()),
            }
        }
        if (launch.cd.is_none() && (launch.cd_eeprom.is_some() || launch.memory_track.is_some()))
            || launch.memory_track.is_some() && launch.cart.is_none()
        {
            return Err(usage_error());
        }
        Ok(launch)
    }

    fn configure_storage(&self, mut firmware: Firmware) -> io::Result<Firmware> {
        if let Some(part) = self.memory_track {
            firmware = firmware.with_memory_track(part);
        }
        if let Some(bytes) = read(self.cd_eeprom.as_ref(), "jag-cd-eeprom")? {
            let seed = bytes.try_into().map_err(|_: Vec<u8>| {
                io::Error::new(io::ErrorKind::InvalidData, t!("jaguar-cd-eeprom-size"))
            })?;
            firmware = firmware.with_cd_eeprom_seed(seed);
        }
        Ok(firmware)
    }

    pub(crate) fn stage(self, folders: &Folders, config: &Config) -> io::Result<Staged> {
        let profile = Profile {
            board: if self.cd.is_some() {
                Board::Cd
            } else {
                Board::Cart
            },
            region: if self.pal {
                JagStandard::Pal
            } else {
                JagStandard::Ntsc
            },
        };
        let name = label(profile.board);
        let console = read(self.console.as_ref(), Role::Console.name())?;
        let wave = read(self.wave.as_ref(), Role::Wave.name())?;
        let expansion = read(self.cd.as_ref(), Role::Expansion.name())?;
        let firmware = Firmware::resolve(
            profile,
            self.console_kind,
            self.expansion,
            console.as_deref(),
            wave.as_deref(),
            expansion.as_deref(),
        )
        .map_err(firmware_error)?;
        if self.machine_options.cd_speed != CdSpeed::Native
            && !JagOptions::cd_override_available(&firmware)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                t!("jaguar-cd-speed-unqualified"),
            ));
        }
        let firmware = self.configure_storage(firmware)?;
        let format = match self.cart.as_ref().and_then(|path| path.extension()) {
            Some(extension) if extension.eq_ignore_ascii_case("j64") => CartridgeFormat::J64,
            _ => CartridgeFormat::Raw,
        };
        let cartridge = read(self.cart.as_ref(), "jag-cartridge")?
            .map(|bytes| Cartridge::parse(&bytes, format))
            .transpose()
            .map_err(io::Error::other)?;
        let cart_id = cartridge
            .as_ref()
            .map(Cartridge::bytes)
            .map_or_else(|| "empty".into(), crate::game_key);
        let region = if self.pal { "pal" } else { "ntsc" };
        let board_id = if profile.board == Board::Cd {
            "cd"
        } else {
            "cart"
        };
        let key = format!("jag-direct-{board_id}-{region}-{cart_id}");
        let saves = folders.path(DataFolder::Saves, config);
        let memory_track = self.memory_track.map_or("absent", MemoryTrack::save_suffix);
        let save_paths = [
            saves.join(format!("jag-{board_id}-{region}-{cart_id}-eeprom.srm")),
            saves.join(format!("jag-cd-butch2-{region}-eeprom.srm")),
            saves.join(format!(
                "jag-cd-butch2-{region}-memory-track-{memory_track}.srm"
            )),
        ];
        let states = folders.path(DataFolder::States, config);
        let files = GameFiles {
            save: save_paths[0].clone(),
            slots: std::array::from_fn(|i| states.join(format!("{key}.slot{}.state", i + 1))),
            notice: None,
        };
        let source = Source::file(self.cart.unwrap_or_else(|| PathBuf::from(&name)));
        Ok(Staged {
            trace: crate::load_trace::Trace::start(),
            discovery: None,
            mdplus_off: None,
            mdplus: None,
            patch_title: None,
            source,
            key,
            files,
            board: BoardStatus {
                short: name.clone(),
                full: format!("{name} · {}", region.to_ascii_uppercase()),
                source: BoardSource::Explicit,
                sms_profile: None,
            },
            svp_cartridge_boot: false,
            // Like the direct 3DO stage, this has its own Launch dispatch.
            family: top_content::Family::NeoGeoCd,
            disc_targets: Vec::new(),
            launch: Launch::Jag(Box::new(JagLaunch {
                firmware,
                machine_options: self.machine_options,
                cartridge,
                save_paths,
                label: name,
                device_labels: [
                    t!("jaguar-port-empty"),
                    t!("jaguar-standard-pad"),
                    t!("jaguar-team-tap"),
                    t!("jaguar-rotary"),
                    t!("jaguar-rotary-identified"),
                    t!("jaguar-mouse-st"),
                    t!("jaguar-mouse-amiga"),
                    t!("jaguar-mouse-amiga-st-adapter"),
                ],
            })),
            save_enabled: false,
            bytes: Vec::new(),
        })
    }
}

pub(crate) fn game_key(key: &str) -> bool {
    key.starts_with("jag-direct-")
}

fn label(board: Board) -> String {
    match board {
        Board::Cart => t!("jaguar-console"),
        Board::Cd => t!("jaguar-cd-console"),
    }
}

fn read(path: Option<&PathBuf>, role: &str) -> io::Result<Option<Vec<u8>>> {
    path.map(|path| {
        fs::read(path).map_err(|error| {
            io::Error::new(
                error.kind(),
                t!(
                    "jaguar-launch-read",
                    role = role,
                    path = path.display().to_string(),
                    error = error.to_string()
                ),
            )
        })
    })
    .transpose()
}

fn usage_error() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, t!("jaguar-launch-usage"))
}

fn firmware_error(error: BootError) -> io::Error {
    let message = match error {
        BootError::Pairing {
            profile,
            console,
            expansion,
        } => {
            t!(
                "jaguar-firmware-pairing",
                profile = label(profile.board),
                console = format!("{console:?}"),
                expansion = format!("{expansion:?}")
            )
        }
        BootError::Image {
            profile,
            role,
            requested,
            expected_len,
            expected_sha1,
            found,
        } => {
            let expected = t!(
                "jaguar-firmware-expected",
                profile = label(profile.board),
                role = role.name(),
                image = requested,
                length = expected_len.to_string()
            );
            let expected = expected_sha1.map_or(expected.clone(), |hash| {
                format!("{expected} · SHA-1 {hash}")
            });
            found.map_or_else(
                || t!("jaguar-firmware-missing", expected = expected.clone()),
                |(len, hash)| {
                    t!(
                        "jaguar-firmware-mismatch",
                        expected = expected.clone(),
                        length = len.to_string(),
                        hash = hash
                    )
                },
            )
        }
    };
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jaguar_cli_resolves_stock_and_machine_options() {
        assert_eq!(
            Args::parse(&[]).unwrap().machine_options,
            JagOptions::default()
        );
        let args = [
            "--cd-speed",
            "2x",
            "--clock-scale",
            "5/4",
            "--idle-loop-skip",
            "on",
        ]
        .map(OsString::from);
        assert_eq!(
            Args::parse(&args).unwrap().machine_options,
            JagOptions {
                cd_speed: CdSpeed::X2,
                clock_scale: ClockScale::FiveFour,
                idle_loop_skip: true
            },
        );
        for pair in [
            ["--cd-speed", "4x"],
            ["--clock-scale", "2/1"],
            ["--idle-loop-skip", "yes"],
        ] {
            assert!(Args::parse(&pair.map(OsString::from)).is_err());
        }
    }

    #[test]
    fn explicit_jaguar_launch_can_select_open_boot_and_a_raw_cart() {
        let args = [
            "--boot",
            "open",
            "--console",
            "boot.bin",
            "--wave",
            "wave.bin",
            "--cart",
            "fixture.j64",
        ]
        .map(OsString::from);
        let args = Args::parse(&args).unwrap();
        assert_eq!(args.console_kind, Console::Open);
        assert_eq!(args.cart, Some(PathBuf::from("fixture.j64")));
        assert!(args.cd.is_none());
        assert!(!args.pal);
        assert!(Args::parse(&["--cart", "a", "--cart", "b"].map(OsString::from)).is_err());
    }
}
