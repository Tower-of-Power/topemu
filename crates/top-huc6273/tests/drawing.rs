// SPDX-License-Identifier: MPL-2.0

// Compile the drawing half while the front end still uses its temporary
// contract. Once both halves are connected, import the modules from
// top_huc6273 and remove these path declarations.
#[path = "../src/pixel/mod.rs"]
pub mod pixel;
#[path = "../src/sprite.rs"]
pub mod sprite;
