use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) struct Output {
    pub(crate) path: PathBuf,
    original_permissions: Option<fs::Permissions>,
}

impl Output {
    pub(crate) fn new_file(path: PathBuf) -> io::Result<Self> {
        if path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("output already exists: {}", path.display()),
            ));
        }
        Ok(Self {
            path,
            original_permissions: None,
        })
    }

    pub(crate) fn in_place(path: PathBuf) -> io::Result<Self> {
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "--in-place requires a regular file; pass the actual file path instead of a symlink",
            ));
        }
        Ok(Self {
            path,
            original_permissions: Some(metadata.permissions()),
        })
    }

    pub(crate) fn write(&self, data: &[u8]) -> io::Result<()> {
        let parent = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        temporary.write_all(data)?;
        if let Some(permissions) = &self.original_permissions {
            temporary.as_file().set_permissions(permissions.clone())?;
            temporary.as_file().sync_all()?;
            temporary.persist(&self.path)?;
        } else {
            temporary.persist_noclobber(&self.path)?;
        }
        Ok(())
    }
}
