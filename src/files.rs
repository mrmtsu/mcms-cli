//! Local exports may include drafts or complete records. Write a private file
//! beside its destination and replace the old entry only after a successful save.

use crate::{Error, Result};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::Path,
};

pub(crate) fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    replace(path, |file| Ok(file.write_all(data.as_ref())?))
}

pub(crate) fn write_json(path: &Path, value: &Value) -> Result<()> {
    replace(path, |file| {
        let mut writer = BufWriter::new(file);
        // A `Value` always serializes, so a failure here is a failed write
        // (a full disk, for example) and is reported as one.
        serde_json::to_writer_pretty(&mut writer, value).map_err(std::io::Error::from)?;
        writer.flush()?;
        Ok(())
    })
}

fn replace(path: &Path, encode: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if dir.is_symlink() || path.is_symlink() {
        return Err(Error::invalid(
            "Refusing a symbolic link in the output path.",
        ));
    }
    if path.try_exists()? && !path.is_file() {
        return Err(Error::invalid(format!(
            "Output must be a regular file: {}",
            path.display()
        )));
    }
    let mut dirs = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.recursive(true).create(dir)?;
    // NamedTempFile creates a new file with mode 0600 on Unix. Renaming avoids
    // writing through existing hard links or inheriting broader permissions.
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    encode(tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_write_keeps_the_previous_file_and_removes_partial_data() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested/file");
        write(&path, "previous").unwrap();
        let failed = replace(&path, |file| {
            file.write_all(b"partial")?;
            Err(std::io::Error::other("simulated failure").into())
        });
        assert!(failed.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "previous");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_hard_link_leaves_the_other_name_and_permissions_alone() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let original = tmp.path().join("original");
        let output = tmp.path().join("export");
        fs::write(&original, "existing").unwrap();
        fs::set_permissions(&original, fs::Permissions::from_mode(0o644)).unwrap();
        fs::hard_link(&original, &output).unwrap();
        write(&output, "sensitive").unwrap();
        assert_eq!(fs::read_to_string(&original).unwrap(), "existing");
        assert_eq!(fs::read_to_string(&output).unwrap(), "sensitive");
        let mode = |p| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&original), 0o644);
        assert_eq!(mode(&output), 0o600);
    }
}
