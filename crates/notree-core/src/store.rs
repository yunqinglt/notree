use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result, io_error};
use crate::model::Notebook;
use crate::xml;

/// 读取并校验一个笔记本文件。
pub fn load(path: impl AsRef<Path>) -> Result<Notebook> {
    let path = path.as_ref();
    let text = fs::read_to_string(path).map_err(|error| io_error(path, error))?;
    xml::from_str(&text)
}

/// 以“校验 → 临时文件 → fsync → 原子重命名”的方式保存笔记本。
///
/// 失败时保留目标文件原内容，并清理临时文件。
pub fn save_atomic(path: impl AsRef<Path>, notebook: &Notebook) -> Result<()> {
    let path = path.as_ref();
    let xml = xml::to_string(notebook)?;

    // 写出后再读回，确保磁盘上的文本一定能被本版本解析。
    xml::from_str(&xml)?;

    write_atomic_bytes(path, xml.as_bytes())
}

pub(crate) fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if path.file_name().is_none() {
        return Err(Error::Invalid(format!("保存路径没有文件名：{path:?}")));
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;

    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "notebook".to_string());
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);

    let mut last_error = None;
    for attempt in 0..8 {
        let temp_path = parent.join(format!(".{file_name}.tmp.{pid}.{nanos}.{attempt}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(mut file) => {
                let write_result = (|| -> Result<()> {
                    file.write_all(bytes)
                        .map_err(|error| io_error(&temp_path, error))?;
                    file.sync_all()
                        .map_err(|error| io_error(&temp_path, error))?;
                    drop(file);
                    fs::rename(&temp_path, path).map_err(|error| io_error(path, error))?;
                    #[cfg(unix)]
                    if let Ok(directory) = File::open(parent) {
                        let _ = directory.sync_all();
                    }
                    Ok(())
                })();

                if write_result.is_err() {
                    let _ = fs::remove_file(&temp_path);
                }
                return write_result;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
                continue;
            }
            Err(error) => return Err(io_error(&temp_path, error)),
        }
    }

    Err(io_error(
        path,
        last_error.unwrap_or_else(|| std::io::Error::other("无法创建临时文件")),
    ))
}
