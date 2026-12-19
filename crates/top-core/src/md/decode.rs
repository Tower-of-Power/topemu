// SPDX-License-Identifier: MPL-2.0
use top_bus::CycleReq;
use top_md::decode::{Bus, Masters};

pub(super) use top_md::decode::{
    Map, Route, Target, bus_word, lower, pbc_sound, selects_vdp, sound_data_port, upper, vdp_port,
};

use super::{MAIN, Resource, SOUND};

pub(super) const MASTERS: Masters = Masters {
    main: MAIN,
    sound: SOUND,
};

const _: () = {
    assert!(Bus::Main.bit() == Resource::Main.bit());
    assert!(Bus::Sound.bit() == Resource::Sound.bit());
};

#[inline]
pub(super) const fn byte_value(req: &CycleReq) -> u8 {
    top_md::decode::byte_value(req, MASTERS)
}

pub(super) trait RouteExt {
    fn uses(self, resource: Resource) -> bool;
}

impl RouteExt for Route {
    #[inline]
    fn uses(self, resource: Resource) -> bool {
        self.uses_mask(resource.bit())
    }
}
