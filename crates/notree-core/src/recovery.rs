use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Error, Result, io_error};
use crate::model::Notebook;
use crate::store;
use crate::xml;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryManifest {
    pub canonical_path: String,
    pub notebook_id: String,
    pub saved_at_unix: u64,
    pub digest: String,
}

#[derive(Debug)]
pub struct RecoverySnapshot {
    pub manifest: RecoveryManifest,
    pub notebook: Notebook,
}

/// 把未保存的笔记本写到仓库之外的恢复目录。
///
/// 默认位置为 `$XDG_STATE_HOME/notree/recovery`，并支持
/// `NOTREE_STATE_DIR` 覆盖以便测试。
#[derive(Debug, Clone)]
pub struct RecoveryStore {
    root: PathBuf,
}

impl RecoveryStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_root() -> PathBuf {
        if let Some(root) = env::var_os("NOTREE_STATE_DIR") {
            return PathBuf::from(root).join("recovery");
        }

        let state_home = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".local/state"))
            })
            .unwrap_or_else(|| PathBuf::from(".notree-state"));

        state_home.join("notree").join("recovery")
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn key_dir(&self, canonical: &Path) -> PathBuf {
        let absolute = absolute_path(canonical);
        let hash = hash_hex(absolute.to_string_lossy().as_bytes());
        self.root.join(&hash[..16])
    }

    fn snapshot_path(&self, canonical: &Path, notebook_id: &str) -> PathBuf {
        self.key_dir(canonical)
            .join(format!("{notebook_id}.notree.xml"))
    }

    fn manifest_path(&self, canonical: &Path, notebook_id: &str) -> PathBuf {
        self.key_dir(canonical)
            .join(format!("{notebook_id}.manifest.json"))
    }

    pub fn write(&self, canonical: &Path, notebook: &Notebook) -> Result<()> {
        let directory = self.key_dir(canonical);
        fs::create_dir_all(&directory).map_err(|error| io_error(&directory, error))?;

        let xml = xml::to_string(notebook)?;
        let digest = hash_hex(xml.as_bytes());
        store::write_atomic_bytes(&self.snapshot_path(canonical, &notebook.id), xml.as_bytes())?;

        let manifest = RecoveryManifest {
            canonical_path: absolute_path(canonical).to_string_lossy().into_owned(),
            notebook_id: notebook.id.clone(),
            saved_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
            digest,
        };
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;
        store::write_atomic_bytes(
            &self.manifest_path(canonical, &notebook.id),
            &manifest_bytes,
        )?;
        Ok(())
    }

    pub fn read(&self, canonical: &Path, notebook_id: &str) -> Result<Option<RecoverySnapshot>> {
        let manifest_path = self.manifest_path(canonical, notebook_id);
        if !manifest_path.is_file() {
            return Ok(None);
        }

        let manifest_bytes =
            fs::read(&manifest_path).map_err(|error| io_error(&manifest_path, error))?;
        let manifest: RecoveryManifest = serde_json::from_slice(&manifest_bytes)?;
        if manifest.notebook_id != notebook_id {
            return Err(Error::Recovery(format!(
                "恢复日志的笔记本 id 不匹配：期望 {notebook_id}，实际 {}",
                manifest.notebook_id
            )));
        }

        let snapshot_path = self.snapshot_path(canonical, notebook_id);
        let text = match fs::read_to_string(&snapshot_path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(&snapshot_path, error)),
        };
        let notebook = xml::from_str(&text)?;
        if notebook.id != notebook_id {
            return Err(Error::Recovery(format!(
                "恢复日志内容与清单的笔记本 id 不一致：{notebook_id}"
            )));
        }

        Ok(Some(RecoverySnapshot { manifest, notebook }))
    }

    /// 如果恢复内容与磁盘上的规范文件不同（或规范文件不可读），返回快照。
    pub fn pending(&self, canonical: &Path, notebook_id: &str) -> Result<Option<RecoverySnapshot>> {
        let Some(snapshot) = self.read(canonical, notebook_id)? else {
            return Ok(None);
        };

        match store::load(canonical) {
            Ok(current) if current == snapshot.notebook => Ok(None),
            _ => Ok(Some(snapshot)),
        }
    }

    pub fn discard(&self, canonical: &Path, notebook_id: &str) -> Result<()> {
        for path in [
            self.snapshot_path(canonical, notebook_id),
            self.manifest_path(canonical, notebook_id),
        ] {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(io_error(&path, error)),
            }
        }

        let directory = self.key_dir(canonical);
        let _ = fs::remove_dir(&directory);
        Ok(())
    }
}

fn absolute_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            env::current_dir()
                .map(|current| current.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    })
}

fn hash_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
