// SPDX-License-Identifier: MPL-2.0
//! Numbers the platform gives an application (developer guide §2.3, §4.4, §5.1, §9.4,
//! §11.3, §11.9).

/// Application heap ceiling in bytes; the module binary itself is loaded into it.
pub const HEAP_BYTES: u32 = 32 * 1024 * 1024;
/// Stack of the application's main context in bytes.
pub const STACK_BYTES: u32 = 32 * 1024;
/// File system shared by all installed content, in bytes.
pub const FILE_SYSTEM_BYTES: u64 = 1024 * 1024 * 1024;
/// Save data ceiling per game in bytes.
pub const SAVE_DATA_BYTES: u32 = 64 * 1024;
/// Name of the directory, inside a game's own directory, that holds its save data.
pub const SAVE_DIRECTORY: &str = "udata";
/// Game size ceilings in megabytes for the low, standard and premium price tiers. The guide
/// prints "MB" without saying whether it means 10^6 or 2^20 bytes.
pub const GAME_SIZE_TIERS_MB: [u32; 3] = [8, 25, 50];
/// Smallest timer period in milliseconds (0 is valid and means the next loop turn).
pub const TIMER_RESOLUTION_MS: u32 = 1;
/// Frame rate ceiling the platform holder asks of games, in frames per second.
pub const FRAME_RATE_CEILING: u32 = 35;
/// How long the Home button must be held to suspend a game, in milliseconds.
pub const HOME_HOLD_MS: u32 = 3000;
/// Sequenced (MIDI or PMD) audio objects that can play at once.
pub const SEQUENCED_OBJECTS: usize = 4;
/// Total polyphony of the sequenced objects.
pub const SEQUENCED_VOICES: usize = 72;
/// Sampled (ADPCM, QCELP or PCM) audio objects that can play at once.
pub const SAMPLED_OBJECTS: usize = 4;
