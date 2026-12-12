use std::path::{Component, Path, PathBuf};

use crate::error::{Error, Result};

/// 校验一个仓库根相对路径。
///
/// 规则：非空、使用 `/`、不是绝对路径、不含 `.`/`..` 等会改变语义的组件。
pub fn validate_repo_path(path: &str) -> Result<()> {
    if path.trim().is_empty() {
        return Err(Error::InvalidPath(path.to_string()));
    }
    if path.contains('\\') {
        return Err(Error::InvalidPath(path.to_string()));
    }

    let candidate = Path::new(path);
    if candidate.is_absolute() {
        return Err(Error::InvalidPath(path.to_string()));
    }

    let mut has_normal_component = false;
    for component in candidate.components() {
        match component {
            Component::Normal(_) => has_normal_component = true,
            _ => return Err(Error::InvalidPath(path.to_string())),
        }
    }
    if !has_normal_component {
        return Err(Error::InvalidPath(path.to_string()));
    }

    Ok(())
}

/// 把仓库根相对路径安全地拼接为绝对路径。
pub fn safe_join(root: &Path, relative: &str) -> Result<PathBuf> {
    validate_repo_path(relative)?;
    Ok(root.join(relative))
}
