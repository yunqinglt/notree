use std::fs;
use std::process::Command;

use notree_core::git;
use tempfile::tempdir;

fn run_git(directory: &std::path::Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .status()
        .expect("run git");
    assert!(status.success(), "git {args:?} failed");
}

#[test]
fn reports_status_and_commits_all_changes() {
    let temp = tempdir().expect("tempdir");
    let root = temp.path();

    run_git(root, &["init", "-q"]);
    run_git(root, &["config", "user.name", "Notree Test"]);
    run_git(root, &["config", "user.email", "notree@example.invalid"]);

    fs::write(root.join("notes.txt"), "hello").unwrap();
    let status = git::status(root).expect("status");
    assert_eq!(status.entries.len(), 1);
    assert_eq!(status.entries[0].status, "??");
    assert_eq!(status.entries[0].path, "notes.txt");

    git::commit_all(root, "first commit").expect("commit");
    let status = git::status(root).expect("status after commit");
    assert!(status.is_clean(), "{status:?}");
    assert!(!status.branch.is_empty());
}

#[test]
fn non_repository_is_an_error() {
    let temp = tempdir().expect("tempdir");
    let error = git::status(temp.path()).expect_err("not a repo");
    assert!(error.to_string().contains("Git"));
}

#[test]
fn rejects_empty_commit_message() {
    let temp = tempdir().expect("tempdir");
    let error = git::commit_all(temp.path(), "   ").expect_err("empty message");
    assert!(error.to_string().contains("提交信息"));
}
