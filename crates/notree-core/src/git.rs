//! 轻量 Git 集成：读取工作区状态，提交全部更改。
//!
//! 直接调用系统 `git`，不依赖 libgit2；所有参数都通过 `Command` 传递，
//! 不经过 shell。

use std::path::Path;
use std::process::Command;

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitEntry {
    /// porcelain 状态码，例如 `M `、`??`、`A `。
    pub status: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitStatus {
    pub branch: String,
    pub entries: Vec<GitEntry>,
}

impl GitStatus {
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }
}

pub fn status(root: &Path) -> Result<GitStatus> {
    let stdout = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--branch",
            "--untracked-files=all",
        ],
    )?;
    let mut branch = "HEAD".to_string();
    let mut entries = Vec::new();

    for line in stdout.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            branch = parse_branch(header);
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let status = line[..2].to_string();
        let path = line[3..].to_string();
        entries.push(GitEntry { status, path });
    }

    Ok(GitStatus { branch, entries })
}

/// 暂存全部更改并提交。提交信息不能为空。
pub fn commit_all(root: &Path, message: &str) -> Result<()> {
    let message = message.trim();
    if message.is_empty() {
        return Err(Error::Git("提交信息不能为空".to_string()));
    }

    git(root, &["add", "-A", "--", "."])?;
    git(root, &["commit", "-m", message])?;
    Ok(())
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .map_err(|error| Error::Git(format!("无法执行 git：{error}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let message = if stderr.is_empty() { stdout } else { stderr };
        return Err(Error::Git(if message.is_empty() {
            format!("git {} 失败", args.join(" "))
        } else {
            message
        }));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn parse_branch(header: &str) -> String {
    let header = header.trim();
    if let Some(rest) = header.strip_prefix("No commits yet on ") {
        return rest.to_string();
    }

    let name = header.split("...").next().unwrap_or(header);
    let name = name.split_whitespace().next().unwrap_or(name);
    if name.is_empty() {
        "HEAD".to_string()
    } else if name == "HEAD" {
        "detached HEAD".to_string()
    } else {
        name.to_string()
    }
}
