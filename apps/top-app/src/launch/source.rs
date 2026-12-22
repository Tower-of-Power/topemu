// SPDX-License-Identifier: MPL-2.0
//! Resolve debugger source files within the sidecar and compilation directories.

use std::{
    io,
    path::{Component, Path, PathBuf},
};

const EXTENSIONS: &[&str] = &[
    "c", "h", "s", "asm", "inc", "i", "cpp", "cc", "hpp", "rs", "x68", "68k", "z80", "bas", "lst",
];

/// Read a source file that a sidecar names, from the directory beside it. The
/// path is checked as for any sidecar source: it stays within that directory.
pub(super) fn read_beside(sidecar: &Path, recorded: &str, limit: usize) -> Result<String, String> {
    let directory = sidecar.parent().filter(|path| !path.as_os_str().is_empty());
    let root = directory
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .map_err(|error| format!("sidecar directory unavailable ({error})"))?;
    read_source(&root, recorded, None, limit)
        .map_err(|error| format!("Cannot read source {recorded} ({error})"))
}

pub(super) fn load(symbols: &mut top_session::Symbols, sidecar: &Path) {
    symbols.load_sources(reader(sidecar));
}

/// The host read of the source files that `sidecar` names.
pub(super) fn reader(
    sidecar: &Path,
) -> impl FnMut(&str, Option<&str>, usize) -> Result<String, String> {
    let directory = sidecar.parent().filter(|path| !path.as_os_str().is_empty());
    let root = directory.unwrap_or_else(|| Path::new(".")).canonicalize();
    move |recorded, comp_dir, limit| {
        let result = match &root {
            Ok(root) => read_source(root, recorded, comp_dir, limit),
            Err(error) => Err(io::Error::other(format!(
                "sidecar directory unavailable ({error})"
            ))),
        };
        result.map_err(|error| format!("Cannot read source {recorded} ({error})"))
    }
}

fn read_source(
    sidecar_root: &Path,
    recorded: &str,
    comp_dir: Option<&str>,
    limit: usize,
) -> io::Result<String> {
    let comp_root = comp_dir
        .and_then(|path| normalize(Path::new(&path.replace('\\', "/"))).ok())
        .and_then(|path| sidecar_root.join(path).canonicalize().ok())
        .filter(|path| path.is_dir());
    let recorded = recorded.replace('\\', "/");
    let recorded = Path::new(&recorded);
    let primary = normalize(recorded).map(|path| sidecar_root.join(path));
    let fallback = recorded.file_name().map(|name| sidecar_root.join(name));
    let duplicate = primary.as_ref().ok() == fallback.as_ref();
    let read = |path: &Path| read_candidate(sidecar_root, comp_root.as_deref(), path, limit);
    primary.and_then(|path| read(&path)).or_else(|error| {
        let Some(fallback) = fallback.filter(|_| !duplicate) else {
            return Err(error);
        };
        read(&fallback).map_err(|fallback| {
            io::Error::other(format!(
                "{error}. sidecar directory fallback failed ({fallback})"
            ))
        })
    })
}

fn normalize(path: &Path) -> io::Result<PathBuf> {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if normalized.file_name().is_some() => {
                normalized.pop();
            }
            Component::ParentDir => {
                return Err(io::Error::other("source path contains parent traversal"));
            }
            _ => normalized.push(component),
        }
    }
    Ok(normalized)
}

fn check_extension(path: &Path) -> io::Result<()> {
    let allowed = path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|ext| {
            EXTENSIONS
                .iter()
                .any(|allowed| ext.eq_ignore_ascii_case(allowed))
        });
    if allowed {
        Ok(())
    } else {
        Err(io::Error::other("unsupported source file extension"))
    }
}

fn read_candidate(
    sidecar_root: &Path,
    comp_root: Option<&Path>,
    path: &Path,
    limit: usize,
) -> io::Result<String> {
    check_extension(path)?;
    let path = path.canonicalize()?;
    if !path.starts_with(sidecar_root) && !comp_root.is_some_and(|root| path.starts_with(root)) {
        return Err(io::Error::other(
            "source file is outside the sidecar and compilation directories",
        ));
    }
    check_extension(&path)?;
    String::from_utf8(super::read_sidecar(&path, limit)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn source_paths_reject_absolute_and_parent_escapes() {
        let scratch = tempfile::tempdir().unwrap();
        let elf_root = scratch.path().join("elf");
        fs::create_dir(&elf_root).unwrap();
        let elf_root = elf_root.canonicalize().unwrap();
        let outside = scratch.path().join("outside.c");
        fs::write(&outside, "outside").unwrap();

        assert!(read_source(&elf_root, outside.to_str().unwrap(), None, 32).is_err());
        assert!(read_source(&elf_root, "../outside.c", None, 32).is_err());

        fs::write(elf_root.join("outside.c"), "beside ELF").unwrap();
        for path in [outside.to_str().unwrap(), "../outside.c"] {
            assert_eq!(
                read_source(&elf_root, path, None, 32).unwrap(),
                "beside ELF"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn source_paths_check_canonical_containment_and_extensions() {
        use std::os::unix::fs::symlink;
        let scratch = tempfile::tempdir().unwrap();
        let elf_root = scratch.path().join("elf");
        fs::create_dir(&elf_root).unwrap();
        let elf_root = elf_root.canonicalize().unwrap();
        let outside = scratch.path().join("outside.c");
        fs::write(&outside, "outside").unwrap();
        symlink(outside, elf_root.join("escape.c")).unwrap();
        assert!(read_source(&elf_root, "escape.c", None, 32).is_err());

        let disallowed = elf_root.join("notes.txt");
        fs::write(&disallowed, "text file").unwrap();
        symlink(disallowed, elf_root.join("inside.c")).unwrap();
        assert!(read_source(&elf_root, "inside.c", None, 32).is_err());
    }

    #[test]
    fn source_paths_accept_normalized_names_within_the_declared_roots() {
        let scratch = tempfile::tempdir().unwrap();
        let elf_root = scratch.path().join("elf");
        let compilation = scratch.path().join("compilation");
        fs::create_dir(&elf_root).unwrap();
        fs::create_dir(&compilation).unwrap();
        let elf_root = elf_root.canonicalize().unwrap();

        fs::write(elf_root.join("notes.txt"), "not source").unwrap();
        assert!(read_source(&elf_root, "notes.txt", None, 32).is_err());
        fs::write(elf_root.join("main.C"), "local source").unwrap();
        assert_eq!(
            read_source(&elf_root, "dir/../main.C", None, 32).unwrap(),
            "local source"
        );

        let header = compilation.join("main.HpP");
        fs::write(&header, "build header").unwrap();
        assert_eq!(
            read_source(
                &elf_root,
                header.to_str().unwrap(),
                compilation.to_str(),
                32
            )
            .unwrap(),
            "build header"
        );
    }

    #[cfg(unix)]
    #[test]
    fn source_paths_fall_back_after_a_permission_error() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = tempfile::tempdir().unwrap();
        let elf_root = scratch.path().canonicalize().unwrap();
        let subdir = elf_root.join("src");
        fs::create_dir(&subdir).unwrap();
        fs::write(elf_root.join("source.h"), "fallback").unwrap();
        let primary = subdir.join("source.h");
        fs::write(&primary, "primary").unwrap();
        fs::set_permissions(&primary, fs::Permissions::from_mode(0o000)).unwrap();

        // Privileged test runners can read permissionless files.
        match fs::read(&primary) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                assert_eq!(
                    read_source(&elf_root, "src/source.h", None, 32).unwrap(),
                    "fallback"
                );
            }
            Ok(_) => {}
            Err(error) => panic!("checking primary fixture permissions failed ({error})"),
        }
    }

    #[test]
    fn source_paths_fall_back_after_missing_directory_oversized_and_invalid_reads() {
        let scratch = tempfile::tempdir().unwrap();
        let elf_root = scratch.path().canonicalize().unwrap();
        let subdir = elf_root.join("src");
        fs::create_dir(&subdir).unwrap();
        let fallback = elf_root.join("source.c");
        let primary = subdir.join("source.c");
        let read = || read_source(&elf_root, "src/source.c", None, 8);
        fs::write(&fallback, "fallback").unwrap();
        assert_eq!(read().unwrap(), "fallback");

        fs::create_dir(&primary).unwrap();
        assert_eq!(read().unwrap(), "fallback");
        fs::remove_dir(&primary).unwrap();

        fs::write(&primary, [b'x'; 9]).unwrap();
        assert_eq!(read().unwrap(), "fallback");
        fs::write(&primary, [0xff]).unwrap();
        assert_eq!(read().unwrap(), "fallback");
        fs::write(&primary, "primary").unwrap();
        assert_eq!(read().unwrap(), "primary");

        fs::remove_file(fallback).unwrap();
        fs::write(primary, [b'x'; 9]).unwrap();
        assert!(read().is_err());
    }
}
