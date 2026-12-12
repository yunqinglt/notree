use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result, io_error};
use crate::paths;

const IGNORED_DIRS: &[&str] = &[
    ".cache",
    ".direnv",
    ".git",
    "target",
    "build",
    "node_modules",
];

#[derive(Debug, Clone)]
pub struct Workspace {
    root: PathBuf,
}

impl Workspace {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let given = root.as_ref();
        let root = fs::canonicalize(given).map_err(|error| io_error(given, error))?;
        if !root.is_dir() {
            return Err(Error::Invalid(format!(
                "工作区不是目录：{}",
                root.display()
            )));
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn display_name(&self) -> String {
        self.root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string())
    }

    pub fn docs_dir(&self) -> PathBuf {
        self.root.join("docs")
    }

    pub fn ensure_docs_dir(&self) -> Result<PathBuf> {
        let docs = self.docs_dir();
        fs::create_dir_all(&docs).map_err(|error| io_error(&docs, error))?;
        Ok(docs)
    }

    /// 把仓库根相对路径解析为绝对路径，拒绝逃逸。
    pub fn resolve(&self, relative: &str) -> Result<PathBuf> {
        paths::safe_join(&self.root, relative)
    }

    pub fn notebook_files(&self) -> Vec<PathBuf> {
        discover_notebooks(&self.root)
    }
}

pub fn is_notebook_file(path: &Path) -> bool {
    path.file_name()
        .map(|name| name.to_string_lossy().ends_with(".notree.xml"))
        .unwrap_or(false)
}

fn is_ignored_dir(name: &str) -> bool {
    name.starts_with('.') || IGNORED_DIRS.contains(&name)
}

/// 在仓库中发现笔记本文件，跳过隐藏目录与常见构建目录。
pub fn discover_notebooks(root: &Path) -> Vec<PathBuf> {
    let mut notebooks = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(directory) = stack.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => continue,
        };

        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }

            let path = entry.path();
            if file_type.is_dir() {
                let name = entry.file_name();
                if !is_ignored_dir(&name.to_string_lossy()) {
                    stack.push(path);
                }
            } else if file_type.is_file() && is_notebook_file(&path) {
                notebooks.push(path);
            }
        }
    }

    notebooks.sort();
    notebooks
}
