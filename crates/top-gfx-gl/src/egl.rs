// SPDX-License-Identifier: MPL-2.0
//! The Linux EGL boundary. The only platforms selected here have no window system.
use libloading::Library;
use std::{
    ffi::{CStr, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    ptr::{null, null_mut},
    rc::Rc,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Debug)]
pub enum EglDevice {
    /// Mesa's surfaceless platform (honours `LIBGL_ALWAYS_SOFTWARE`).
    Surfaceless,
    /// Select the EGL device whose DRM render node has this exact path.
    RenderNode(PathBuf),
}

use crate::InitError;

type Handle = *mut c_void;
type Proc = *const c_void;
type Bool = u32;

const OPENGL_API: u32 = 0x30a2;
const EXTENSIONS: i32 = 0x3055;
const NONE: i32 = 0x3038;
const PLATFORM_DEVICE_EXT: u32 = 0x313f;
const PLATFORM_SURFACELESS_MESA: u32 = 0x31dd;
const DRM_RENDER_NODE_FILE_EXT: i32 = 0x3377;
const GL_CONTEXT_ATTRIBUTES: &[i32] = &[
    0x3098, 3, // EGL_CONTEXT_MAJOR_VERSION
    0x30fb, 3, // EGL_CONTEXT_MINOR_VERSION
    0x30fd, 1, // EGL_CONTEXT_OPENGL_PROFILE_MASK, CORE_PROFILE_BIT
    0x31bd, 0x31bf, // EGL_CONTEXT_OPENGL_RESET_NOTIFICATION_STRATEGY, LOSE_CONTEXT_ON_RESET
    NONE,
];

struct Egl {
    _library: Library,
    get_proc: unsafe extern "C" fn(*const c_char) -> Proc,
    get_error: unsafe extern "C" fn() -> i32,
    query_string: unsafe extern "C" fn(Handle, i32) -> *const c_char,
    initialize: unsafe extern "C" fn(Handle, *mut i32, *mut i32) -> Bool,
    terminate: unsafe extern "C" fn(Handle) -> Bool,
    bind_api: unsafe extern "C" fn(u32) -> Bool,
    create_context: unsafe extern "C" fn(Handle, Handle, Handle, *const i32) -> Handle,
    destroy_context: unsafe extern "C" fn(Handle, Handle) -> Bool,
    make_current: unsafe extern "C" fn(Handle, Handle, Handle, Handle) -> Bool,
    get_current_context: unsafe extern "C" fn() -> Handle,
}

impl Egl {
    fn load() -> Result<Self, libloading::Error> {
        // SAFETY: Load the system EGL ABI and keep its library resident with the symbols.
        unsafe {
            let library = Library::new("libEGL.so.1")?;
            Ok(Self {
                get_proc: *library.get(b"eglGetProcAddress")?,
                get_error: *library.get(b"eglGetError")?,
                query_string: *library.get(b"eglQueryString")?,
                initialize: *library.get(b"eglInitialize")?,
                terminate: *library.get(b"eglTerminate")?,
                bind_api: *library.get(b"eglBindAPI")?,
                create_context: *library.get(b"eglCreateContext")?,
                destroy_context: *library.get(b"eglDestroyContext")?,
                make_current: *library.get(b"eglMakeCurrent")?,
                get_current_context: *library.get(b"eglGetCurrentContext")?,
                _library: library,
            })
        }
    }

    fn error(&self, operation: &str) -> InitError {
        // SAFETY: eglGetError reads and clears the calling thread's EGL error.
        InitError(format!("{operation}: EGL error {:#06x}", unsafe {
            (self.get_error)()
        }))
    }

    fn proc(&self, name: &CStr) -> Proc {
        // SAFETY: The symbol name is NUL-terminated.
        unsafe { (self.get_proc)(name.as_ptr()) }
    }

    fn required_proc(&self, name: &CStr) -> Result<Proc, InitError> {
        let ptr = self.proc(name);
        if ptr.is_null() {
            return Err(InitError(format!(
                "EGL entry point {} unavailable",
                name.to_string_lossy()
            )));
        }
        Ok(ptr)
    }

    fn has_extension(&self, display: Handle, extension: &str) -> bool {
        // SAFETY: The display is either initialised or EGL_NO_DISPLAY (client extensions).
        unsafe {
            let extensions = (self.query_string)(display, EXTENSIONS);
            !extensions.is_null()
                && CStr::from_ptr(extensions)
                    .to_string_lossy()
                    .split_whitespace()
                    .any(|e| e == extension)
        }
    }

    fn device(&self, node: &OsStr) -> Result<Handle, InitError> {
        type QueryDevices = unsafe extern "C" fn(i32, *mut Handle, *mut i32) -> Bool;
        type QueryDeviceString = unsafe extern "C" fn(Handle, i32) -> *const c_char;
        // SAFETY: The extension entry points have these signatures. The first call
        // obtains a count, and the second writes at most that many device handles.
        unsafe {
            let query = std::mem::transmute::<Proc, QueryDevices>(
                self.required_proc(c"eglQueryDevicesEXT")?,
            );
            let query_string = std::mem::transmute::<Proc, QueryDeviceString>(
                self.required_proc(c"eglQueryDeviceStringEXT")?,
            );
            let mut count = 0;
            if query(0, null_mut(), &raw mut count) == 0 {
                return Err(self.error("eglQueryDevicesEXT (count)"));
            }
            if count <= 0 {
                return Err(InitError("EGL found no devices".into()));
            }
            let mut devices = vec![null_mut(); usize::try_from(count).unwrap()];
            if query(count, devices.as_mut_ptr(), &raw mut count) == 0 {
                return Err(self.error("eglQueryDevicesEXT (list)"));
            }
            for device in devices.into_iter().take(usize::try_from(count).unwrap()) {
                let extensions = query_string(device, EXTENSIONS);
                if extensions.is_null()
                    || !CStr::from_ptr(extensions)
                        .to_string_lossy()
                        .split_whitespace()
                        .any(|e| e == "EGL_EXT_device_drm_render_node")
                {
                    continue;
                }
                let path = query_string(device, DRM_RENDER_NODE_FILE_EXT);
                if !path.is_null() && CStr::from_ptr(path).to_bytes() == node.as_bytes() {
                    return Ok(device);
                }
            }
        }
        Err(InitError(format!(
            "no EGL device for render node {}",
            node.to_string_lossy()
        )))
    }
}

// eglInitialize is idempotent and eglTerminate isn't reference-counted by EGL.
// Keep our displays initialised while any backend is using them.
static DISPLAY_USERS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

pub(crate) struct Display {
    egl: &'static Egl,
    handle: Handle,
}
impl Display {
    pub(crate) fn new(device: &EglDevice) -> Result<Rc<Self>, InitError> {
        type GetPlatformDisplay = unsafe extern "C" fn(u32, Handle, *const i32) -> Handle;
        static EGL: OnceLock<Result<Egl, libloading::Error>> = OnceLock::new();
        let egl = EGL
            .get_or_init(Egl::load)
            .as_ref()
            .map_err(|e| InitError(format!("loading libEGL.so.1: {e}")))?;
        // EGL_EXT_device_base is the predecessor that includes both smaller extensions.
        let has = |name| egl.has_extension(null_mut(), name);
        let (platform, native) = match device {
            EglDevice::Surfaceless if has("EGL_MESA_platform_surfaceless") => {
                (PLATFORM_SURFACELESS_MESA, null_mut())
            }
            EglDevice::RenderNode(node)
                if has("EGL_EXT_platform_device")
                    && (has("EGL_EXT_device_base")
                        || (has("EGL_EXT_device_enumeration") && has("EGL_EXT_device_query"))) =>
            {
                (PLATFORM_DEVICE_EXT, egl.device(node.as_os_str())?)
            }
            _ => {
                return Err(InitError(
                    "requested headless EGL platform unavailable".into(),
                ));
            }
        };
        let mut users = DISPLAY_USERS.lock().unwrap();
        // SAFETY: The platform uses either a device handle from EGL or
        // EGL_DEFAULT_DISPLAY on the surfaceless platform. No attributes are supplied.
        let handle = unsafe {
            let get_display = std::mem::transmute::<Proc, GetPlatformDisplay>(
                egl.required_proc(c"eglGetPlatformDisplayEXT")?,
            );
            get_display(platform, native, null())
        };
        if handle.is_null() {
            return Err(egl.error("eglGetPlatformDisplayEXT"));
        }
        if let Some((_, count)) = users.iter_mut().find(|(key, _)| *key == handle.addr()) {
            *count += 1;
        } else {
            // SAFETY: The handle is from EGL and the version outputs are optional.
            if unsafe { (egl.initialize)(handle, null_mut(), null_mut()) } == 0 {
                return Err(egl.error("eglInitialize"));
            }
            users.push((handle.addr(), 1));
        }
        Ok(Rc::new(Self { egl, handle }))
    }
}
impl Drop for Display {
    fn drop(&mut self) {
        let mut users = DISPLAY_USERS.lock().unwrap();
        let index = users
            .iter()
            .position(|(key, _)| *key == self.handle.addr())
            .unwrap();
        users[index].1 -= 1;
        if users[index].1 == 0 {
            users.swap_remove(index);
            // SAFETY: All our contexts for this display have been destroyed.
            unsafe { (self.egl.terminate)(self.handle) };
        }
    }
}

pub(crate) struct Context {
    display: Rc<Display>,
    handle: Handle,
}
impl Context {
    pub(crate) fn new(display: Rc<Display>) -> Result<Self, InitError> {
        let egl = display.egl;
        if !egl.has_extension(display.handle, "EGL_KHR_no_config_context") {
            return Err(InitError("EGL_KHR_no_config_context unavailable".into()));
        }
        // SAFETY: Bind desktop OpenGL on this thread. EGL_KHR_no_config_context
        // permits EGL_NO_CONFIG_KHR. This context has no share group.
        let handle = unsafe {
            if (egl.bind_api)(OPENGL_API) == 0 {
                return Err(egl.error("eglBindAPI"));
            }
            (egl.create_context)(
                display.handle,
                null_mut(),
                null_mut(),
                GL_CONTEXT_ATTRIBUTES.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err(egl.error("creating EGL OpenGL 3.3 core context"));
        }
        let context = Self { display, handle };
        context.make_current()?;
        Ok(context)
    }

    pub(crate) fn proc(&self, name: &CStr) -> Proc {
        self.display.egl.proc(name)
    }

    pub(crate) fn make_current(&self) -> Result<(), InitError> {
        let egl = self.display.egl;
        // SAFETY: This context and display are live and thread-bound. Both surfaces
        // are EGL_NO_SURFACE, so EGL never provides a default framebuffer.
        unsafe {
            if (egl.get_current_context)() != self.handle
                && (egl.make_current)(self.display.handle, null_mut(), null_mut(), self.handle) == 0
            {
                return Err(egl.error("making surfaceless EGL context current"));
            }
        }
        Ok(())
    }
}
impl Drop for Context {
    fn drop(&mut self) {
        let egl = self.display.egl;
        // SAFETY: The context belongs to this thread and the display outlives it.
        unsafe {
            if (egl.get_current_context)() == self.handle {
                (egl.make_current)(self.display.handle, null_mut(), null_mut(), null_mut());
            }
            (egl.destroy_context)(self.display.handle, self.handle);
        }
    }
}
