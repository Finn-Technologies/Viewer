use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub fn private_dir(parent: &Path) -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .prefix(".viewer-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
}

pub fn same(a: &Path, b: &Path) -> bool {
    matches!((fs::metadata(a),fs::metadata(b)),(Ok(x),Ok(y)) if (x.dev(),x.ino())==(y.dev(),y.ino()))
}

/// Keep partial output private and on the target filesystem until rename.
pub fn publish<T>(
    source: Option<&Path>,
    target: &Path,
    write: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    let validate = || {
        if source.is_some_and(|p| same(p, target))
            || target.is_symlink()
            || (target.exists() && !target.is_file())
        {
            return Err(
                "Choose a different file. The original and symbolic links are protected."
                    .to_string(),
            );
        }
        Ok(())
    };
    validate()?;
    let dir = private_dir(
        target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .map_err(|e| e.to_string())?;
    let stage = dir
        .path()
        .join(target.file_name().ok_or("Missing output filename")?);
    let result = write(&stage)?;
    if !stage.is_file()
        || stage.is_symlink()
        || stage.metadata().map_err(|e| e.to_string())?.len() == 0
    {
        return Err("No output was produced".into());
    }
    fs::set_permissions(&stage, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    fs::File::open(&stage)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    validate()?;
    fs::rename(stage, target).map_err(|e| e.to_string())?;
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protect_and_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("original");
        let b = dir.path().join("copy");
        fs::write(&a, b"source").unwrap();
        fs::hard_link(&a, &b).unwrap();
        assert!(publish(Some(&a), &b, |_| Ok(())).is_err());
        fs::remove_file(&b).unwrap();
        fs::write(&b, b"old").unwrap();
        assert!(publish(Some(&a), &b, |p| {
            fs::write(p, b"partial").unwrap();
            Err::<(), _>("failure".into())
        })
        .is_err());
        assert_eq!(fs::read(&b).unwrap(), b"old");
        publish(Some(&a), &b, |p| {
            fs::write(p, b"complete").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(fs::read(&b).unwrap(), b"complete");
        assert_eq!(fs::read(a).unwrap(), b"source");
    }
}
