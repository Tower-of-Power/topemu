// SPDX-License-Identifier: MPL-2.0
//! Libretro VFS v1–v3 backed by the native filesystem.
//!
//! The trusted core owns each token until it closes it. It must serialize
//! access to a token and must not reuse it after close. The table is read-only
//! even though the libretro negotiation structure uses a mutable pointer.

use std::{
    ffi::{CStr, CString, OsStr, c_char, c_int, c_void},
    fs::{self, File, OpenOptions, ReadDir},
    io::{ErrorKind, Read, Seek, SeekFrom, Write},
    path::Path,
    ptr,
};

use top_libretro_abi as abi;

use super::ffi_boundary;

pub(super) static INTERFACE: abi::VfsInterface = abi::VfsInterface {
    get_path: Some(get_path),
    open: Some(open),
    close: Some(close),
    size: Some(size),
    tell: Some(tell),
    seek: Some(seek),
    read: Some(read),
    write: Some(write),
    flush: Some(flush),
    remove: Some(remove),
    rename: Some(rename),
    truncate: Some(truncate),
    stat: Some(stat),
    mkdir: Some(mkdir),
    opendir: Some(opendir),
    readdir: Some(readdir),
    dirent_get_name: Some(dirent_get_name),
    dirent_is_dir: Some(dirent_is_dir),
    closedir: Some(closedir),
};

struct FileHandle {
    file: File,
    path: CString,
}

struct DirHandle {
    entries: ReadDir,
    include_hidden: bool,
    entry: Option<(CString, bool)>,
}

fn with_path<T>(raw: *const c_char, f: impl FnOnce(&CStr, &Path) -> Option<T>) -> Option<T> {
    if raw.is_null() {
        return None;
    }
    // SAFETY: the C caller lends a NUL-terminated path for this call.
    let raw = unsafe { CStr::from_ptr(raw) };
    #[cfg(unix)]
    let path = {
        use std::os::unix::ffi::OsStrExt;
        OsStr::from_bytes(raw.to_bytes())
    };
    #[cfg(windows)]
    let path = OsStr::new(raw.to_str().ok()?);
    f(raw, Path::new(path))
}

fn with_file<T>(raw: *mut abi::VfsFileHandle, f: impl FnOnce(&mut FileHandle) -> T) -> Option<T> {
    // SAFETY: the core returns a live exclusive token from open (or null).
    unsafe { raw.cast::<FileHandle>().as_mut() }.map(f)
}

fn with_dir<T>(raw: *mut abi::VfsDirHandle, f: impl FnOnce(&mut DirHandle) -> T) -> Option<T> {
    // SAFETY: the core returns a live exclusive token from opendir (or null).
    unsafe { raw.cast::<DirHandle>().as_mut() }.map(f)
}

unsafe extern "C" fn open(path: *const c_char, mode: u32, _: u32) -> *mut abi::VfsFileHandle {
    ffi_boundary(ptr::null_mut(), || {
        with_path(path, |raw, path| {
            let read = mode & abi::RETRO_VFS_FILE_ACCESS_READ != 0;
            let write = mode & abi::RETRO_VFS_FILE_ACCESS_WRITE != 0;
            let replace = write && mode & abi::RETRO_VFS_FILE_ACCESS_UPDATE_EXISTING == 0;
            let file = OpenOptions::new()
                .read(read)
                .write(write)
                .create(replace)
                .truncate(replace)
                .open(path)
                .ok()?;
            if file.metadata().ok()?.is_dir() {
                return None;
            }
            Some(
                Box::into_raw(Box::new(FileHandle {
                    file,
                    path: raw.to_owned(),
                }))
                .cast(),
            )
        })
        .unwrap_or(ptr::null_mut())
    })
}

unsafe extern "C" fn get_path(file: *mut abi::VfsFileHandle) -> *const c_char {
    ffi_boundary(ptr::null(), || {
        with_file(file, |file| file.path.as_ptr()).unwrap_or(ptr::null())
    })
}

unsafe extern "C" fn close(file: *mut abi::VfsFileHandle) -> c_int {
    ffi_boundary(-1, || {
        if file.is_null() {
            return -1;
        }
        // SAFETY: close consumes the original allocation exactly once.
        drop(unsafe { Box::from_raw(file.cast::<FileHandle>()) });
        0
    })
}

unsafe extern "C" fn size(file: *mut abi::VfsFileHandle) -> i64 {
    ffi_boundary(-1, || {
        with_file(file, |file| {
            i64::try_from(file.file.metadata().ok()?.len()).ok()
        })
        .flatten()
        .unwrap_or(-1)
    })
}

unsafe extern "C" fn tell(file: *mut abi::VfsFileHandle) -> i64 {
    ffi_boundary(-1, || {
        with_file(file, |file| {
            i64::try_from(file.file.stream_position().ok()?).ok()
        })
        .flatten()
        .unwrap_or(-1)
    })
}

unsafe extern "C" fn seek(file: *mut abi::VfsFileHandle, offset: i64, origin: c_int) -> i64 {
    ffi_boundary(-1, || {
        let from = match origin {
            abi::RETRO_VFS_SEEK_POSITION_START => {
                let Ok(offset) = u64::try_from(offset) else {
                    return -1;
                };
                SeekFrom::Start(offset)
            }
            abi::RETRO_VFS_SEEK_POSITION_CURRENT => SeekFrom::Current(offset),
            abi::RETRO_VFS_SEEK_POSITION_END => SeekFrom::End(offset),
            _ => return -1,
        };
        with_file(file, |file| match file.file.seek(from) {
            Ok(position) => i64::try_from(position).unwrap_or(-1),
            Err(_) => -1,
        })
        .unwrap_or(-1)
    })
}

fn buffer_len(buffer: *const c_void, len: u64) -> Option<usize> {
    let len = usize::try_from(len).ok()?;
    (isize::try_from(len).is_ok() && (len == 0 || !buffer.is_null())).then_some(len)
}

unsafe extern "C" fn read(file: *mut abi::VfsFileHandle, buf: *mut c_void, len: u64) -> i64 {
    ffi_boundary(-1, || {
        let Some(len) = buffer_len(buf, len) else {
            return -1;
        };
        with_file(file, |file| {
            // Read into initialized storage first. The core's output buffer
            // may be uninitialized, so do not borrow it as a Rust slice.
            let mut chunk = [0; 8192];
            let mut copied = 0;
            while copied < len {
                let want = (len - copied).min(chunk.len());
                let count = match file.file.read(&mut chunk[..want]) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => return -1,
                };
                // SAFETY: the core lends len output bytes, and count <= len - copied.
                unsafe {
                    ptr::copy_nonoverlapping(chunk.as_ptr(), buf.cast::<u8>().add(copied), count);
                }
                copied += count;
                if count < want {
                    break;
                }
            }
            i64::try_from(copied).unwrap_or(-1)
        })
        .unwrap_or(-1)
    })
}

unsafe extern "C" fn write(file: *mut abi::VfsFileHandle, buf: *const c_void, len: u64) -> i64 {
    ffi_boundary(-1, || {
        let Some(len) = buffer_len(buf, len) else {
            return -1;
        };
        with_file(file, |file| {
            if len == 0 {
                return 0;
            }
            // SAFETY: the core lends len initialized input bytes and len fits a slice.
            let bytes = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), len) };
            file.file
                .write(bytes)
                .ok()
                .and_then(|count| i64::try_from(count).ok())
                .unwrap_or(-1)
        })
        .unwrap_or(-1)
    })
}

unsafe extern "C" fn flush(file: *mut abi::VfsFileHandle) -> c_int {
    ffi_boundary(-1, || {
        with_file(file, |file| file.file.flush().map_or(-1, |()| 0)).unwrap_or(-1)
    })
}

unsafe extern "C" fn remove(path: *const c_char) -> c_int {
    ffi_boundary(-1, || {
        with_path(path, |_, path| fs::remove_file(path).ok()).map_or(-1, |()| 0)
    })
}

unsafe extern "C" fn rename(old: *const c_char, new: *const c_char) -> c_int {
    ffi_boundary(-1, || {
        with_path(old, |_, old| {
            with_path(new, |_, new| fs::rename(old, new).ok())
        })
        .map_or(-1, |()| 0)
    })
}

unsafe extern "C" fn truncate(file: *mut abi::VfsFileHandle, len: i64) -> i64 {
    ffi_boundary(-1, || {
        let Ok(len) = u64::try_from(len) else {
            return -1;
        };
        with_file(file, |file| file.file.set_len(len).map_or(-1, |()| 0)).unwrap_or(-1)
    })
}

unsafe extern "C" fn stat(path: *const c_char, size: *mut i32) -> c_int {
    ffi_boundary(0, || {
        with_path(path, |_, path| {
            let metadata = fs::metadata(path).ok()?;
            if !size.is_null() {
                // SAFETY: the core lends an optional writable size output.
                unsafe { size.write(i32::try_from(metadata.len()).unwrap_or(i32::MAX)) };
            }
            let mut flags = abi::RETRO_VFS_STAT_IS_VALID;
            if metadata.is_dir() {
                flags |= abi::RETRO_VFS_STAT_IS_DIRECTORY;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::FileTypeExt;
                if metadata.file_type().is_char_device() {
                    flags |= abi::RETRO_VFS_STAT_IS_CHARACTER_SPECIAL;
                }
            }
            Some(flags)
        })
        .unwrap_or(0)
    })
}

unsafe extern "C" fn mkdir(path: *const c_char) -> c_int {
    ffi_boundary(-1, || {
        with_path(path, |_, path| {
            Some(match fs::create_dir(path) {
                Ok(()) => 0,
                Err(error) if error.kind() == ErrorKind::AlreadyExists && path.is_dir() => -2,
                Err(_) => -1,
            })
        })
        .unwrap_or(-1)
    })
}

unsafe extern "C" fn opendir(path: *const c_char, include_hidden: bool) -> *mut abi::VfsDirHandle {
    ffi_boundary(ptr::null_mut(), || {
        with_path(path, |_, path| {
            let entries = fs::read_dir(path).ok()?;
            Some(
                Box::into_raw(Box::new(DirHandle {
                    entries,
                    include_hidden,
                    entry: None,
                }))
                .cast(),
            )
        })
        .unwrap_or(ptr::null_mut())
    })
}

fn hidden(name: &OsStr, entry: &fs::DirEntry) -> bool {
    if name.as_encoded_bytes().starts_with(b".") {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x02;
        entry
            .metadata()
            .is_ok_and(|metadata| metadata.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
    }
    #[cfg(unix)]
    {
        let _ = entry;
        false
    }
}

unsafe extern "C" fn readdir(dir: *mut abi::VfsDirHandle) -> bool {
    ffi_boundary(false, || {
        with_dir(dir, |dir| {
            dir.entry = dir
                .entries
                .by_ref()
                .filter_map(Result::ok)
                .find_map(|entry| {
                    let name = entry.file_name();
                    if !dir.include_hidden && hidden(&name, &entry) {
                        return None;
                    }
                    #[cfg(unix)]
                    let bytes = name.as_encoded_bytes();
                    #[cfg(windows)]
                    let bytes = name.to_str()?.as_bytes();
                    let name = CString::new(bytes).ok()?;
                    let file_type = entry.file_type().ok()?;
                    let is_dir = if file_type.is_symlink() {
                        fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir())
                    } else {
                        file_type.is_dir()
                    };
                    Some((name, is_dir))
                });
            dir.entry.is_some()
        })
        .unwrap_or(false)
    })
}

unsafe extern "C" fn dirent_get_name(dir: *mut abi::VfsDirHandle) -> *const c_char {
    ffi_boundary(ptr::null(), || {
        with_dir(dir, |dir| dir.entry.as_ref().map(|(name, _)| name.as_ptr()))
            .flatten()
            .unwrap_or(ptr::null())
    })
}

unsafe extern "C" fn dirent_is_dir(dir: *mut abi::VfsDirHandle) -> bool {
    ffi_boundary(false, || {
        with_dir(dir, |dir| {
            dir.entry.as_ref().is_some_and(|(_, is_dir)| *is_dir)
        })
        .unwrap_or(false)
    })
}

unsafe extern "C" fn closedir(dir: *mut abi::VfsDirHandle) -> c_int {
    ffi_boundary(-1, || {
        if dir.is_null() {
            return -1;
        }
        // SAFETY: closedir consumes the original allocation exactly once.
        drop(unsafe { Box::from_raw(dir.cast::<DirHandle>()) });
        0
    })
}
