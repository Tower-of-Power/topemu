// SPDX-License-Identifier: MPL-2.0
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{NSActivityOptions, NSObjectProtocol, NSProcessInfo, NSString};

/// Keep App Nap and timer coalescing from interfering with active emulation.
pub(crate) struct GameActivity {
    process: Retained<NSProcessInfo>,
    token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

impl GameActivity {
    pub(crate) fn begin() -> Self {
        objc2::rc::autoreleasepool(|_| {
            let process = NSProcessInfo::processInfo();
            let token = process.beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
                &NSString::from_str("Emulating a game"),
            );
            Self { process, token }
        })
    }
}

impl Drop for GameActivity {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: this is the retained activity returned by this process info.
        objc2::rc::autoreleasepool(|_| unsafe { self.process.endActivity(&self.token) });
    }
}
