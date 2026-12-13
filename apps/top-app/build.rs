// SPDX-License-Identifier: MPL-2.0
mod identity {
    include!("../../build.rs");

    pub(super) fn set() {
        main();
    }
}

fn main() {
    identity::set();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=topemu.rc");
        println!("cargo:rerun-if-changed=../../assets/icon/topemu.ico");
        embed_resource::compile("topemu.rc", embed_resource::NONE)
            .manifest_required()
            .expect("embed TopEmu executable icon");
    }
}
