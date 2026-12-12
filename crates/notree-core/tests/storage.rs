use std::fs;

use notree_core::model::{Face, FaceKind, Notebook, Rect};
use notree_core::recovery::RecoveryStore;
use notree_core::{Workspace, store};
use tempfile::tempdir;

fn notebook(id: &str, title: &str) -> Notebook {
    Notebook {
        version: notree_core::model::FORMAT_VERSION,
        id: id.to_string(),
        title: title.to_string(),
        faces: vec![Face {
            id: "f_note".to_string(),
            title: "备注".to_string(),
            rect: Rect::new(0.0, 0.0, 320.0, 200.0),
            kind: FaceKind::Note {
                markdown: format!("# {title}\n"),
            },
        }],
        frames: Vec::new(),
        connectors: Vec::new(),
    }
}

#[test]
fn atomic_save_load_and_no_temp_leftovers() {
    let temp = tempdir().expect("tempdir");
    let path = temp.path().join("docs/测试笔记.notree.xml");
    let original = notebook("nb_save", "保存测试");

    store::save_atomic(&path, &original).expect("save");
    assert!(path.is_file());
    assert_eq!(store::load(&path).expect("load"), original);

    let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
        .collect();
    assert!(leftovers.is_empty(), "temporary files left behind");
}

#[test]
fn recovery_snapshot_tracks_pending_changes() {
    let temp = tempdir().expect("tempdir");
    let canonical = temp.path().join("docs/note.notree.xml");
    let recovery = RecoveryStore::new(temp.path().join("state/recovery"));
    let saved = notebook("nb_recovery", "恢复测试");

    assert!(
        recovery
            .read(&canonical, "nb_recovery")
            .expect("read empty")
            .is_none()
    );

    recovery.write(&canonical, &saved).expect("write snapshot");
    let snapshot = recovery
        .read(&canonical, "nb_recovery")
        .expect("read snapshot")
        .expect("snapshot exists");
    assert_eq!(snapshot.notebook, saved);
    assert!(
        recovery
            .pending(&canonical, "nb_recovery")
            .expect("pending")
            .is_some()
    );

    store::save_atomic(&canonical, &saved).expect("save canonical");
    assert!(
        recovery
            .pending(&canonical, "nb_recovery")
            .expect("pending equal")
            .is_none()
    );

    let mut changed = saved.clone();
    changed.title = "恢复测试（变更）".to_string();
    recovery.write(&canonical, &changed).expect("write changed");
    assert!(
        recovery
            .pending(&canonical, "nb_recovery")
            .expect("pending changed")
            .is_some()
    );

    recovery
        .discard(&canonical, "nb_recovery")
        .expect("discard");
    assert!(
        recovery
            .read(&canonical, "nb_recovery")
            .expect("read discarded")
            .is_none()
    );
}

#[test]
fn workspace_discovers_notebooks_and_creates_docs() {
    let temp = tempdir().expect("tempdir");
    let root = temp.path();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("docs/a.notree.xml"), "<notebook/>").unwrap();
    fs::write(root.join("src/b.notree.xml"), "<notebook/>").unwrap();
    fs::write(root.join(".git/c.notree.xml"), "<notebook/>").unwrap();
    fs::write(root.join("target/d.notree.xml"), "<notebook/>").unwrap();

    let workspace = Workspace::open(root).expect("open workspace");
    let found = workspace.notebook_files();
    let relative: Vec<String> = found
        .iter()
        .map(|path| {
            path.strip_prefix(workspace.root())
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(relative, vec!["docs/a.notree.xml", "src/b.notree.xml"]);

    fs::remove_dir_all(root.join("docs")).unwrap();
    let docs = workspace.ensure_docs_dir().expect("ensure docs");
    assert!(docs.is_dir());
}
