use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("XML 解析失败：{0}")]
    Xml(#[from] roxmltree::Error),

    #[error("笔记本无效：{0}")]
    Invalid(String),

    #[error("不支持的笔记本格式版本：{0}")]
    UnsupportedVersion(u32),

    #[error("不支持的面的类型：{0}")]
    UnsupportedFaceType(String),

    #[error("路径非法：{0}")]
    InvalidPath(String),

    #[error("I/O 失败：{source}（{path:?}）")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("恢复日志无效：{0}")]
    Recovery(String),

    #[error("Git 操作失败：{0}")]
    Git(String),

    #[error("JSON 序列化失败：{0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn io_error(path: impl AsRef<Path>, source: std::io::Error) -> Error {
    Error::Io {
        path: path.as_ref().to_path_buf(),
        source,
    }
}
