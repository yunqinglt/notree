use std::fs;
use std::path::PathBuf;

use notree_core::model::{
    Anchor, Connector, ConnectorKind, Endpoint, Face, FaceKind, Frame, ImageFit, LineNumberMode,
    Notebook, Rect,
};
use notree_core::{Workspace, store, xml};

fn sample_notebook() -> Notebook {
    Notebook {
        version: notree_core::model::FORMAT_VERSION,
        id: "nb_test".to_string(),
        title: "测试笔记本".to_string(),
        faces: vec![
            Face {
                id: "f_note".to_string(),
                title: "设计说明".to_string(),
                rect: Rect::new(10.5, -20.0, 400.0, 300.0),
                kind: FaceKind::Note {
                    markdown:
                        "# 标题\n\n包含 ]]> 片段，以及 & 和 <tag>。\n\n```rust\nfn main() {}\n```\n"
                            .to_string(),
                },
            },
            Face {
                id: "f_code".to_string(),
                title: "入口".to_string(),
                rect: Rect::new(460.0, 10.0, 480.0, 320.0),
                kind: FaceKind::Code {
                    path: "src/main.rs".to_string(),
                    start: Some(1),
                    end: Some(10),
                    revision: Some("HEAD".to_string()),
                    language: Some("Rust".to_string()),
                    line_numbers: LineNumberMode::Relative,
                },
            },
            Face {
                id: "f_image".to_string(),
                title: "截图".to_string(),
                rect: Rect::new(460.0, 360.0, 320.0, 200.0),
                kind: FaceKind::Image {
                    path: "docs/assets/images/f_image__shot.png".to_string(),
                    fit: ImageFit::Cover,
                },
            },
            Face {
                id: "f_pdf".to_string(),
                title: "规格书".to_string(),
                rect: Rect::new(820.0, 10.0, 460.0, 560.0),
                kind: FaceKind::Pdf {
                    path: "docs/assets/pdf/spec.pdf".to_string(),
                    page: 2,
                },
            },
            Face {
                id: "f_web".to_string(),
                title: "项目主页".to_string(),
                rect: Rect::new(820.0, 600.0, 520.0, 360.0),
                kind: FaceKind::Web {
                    url: "https://github.com/yunqinglt/notree".to_string(),
                    snapshot: Some("docs/assets/web/preview.png".to_string()),
                },
            },
        ],
        frames: vec![Frame {
            id: "fr_design".to_string(),
            title: "设计".to_string(),
            rect: Rect::new(0.0, 0.0, 960.0, 600.0),
        }],
        connectors: vec![Connector {
            id: "c_code_note".to_string(),
            kind: ConnectorKind::Arrow,
            from: Endpoint {
                face: "f_code".to_string(),
                anchor: Some(Anchor::Line(3)),
            },
            to: Endpoint {
                face: "f_note".to_string(),
                anchor: None,
            },
            label: Some("实现说明".to_string()),
        }],
    }
}

#[test]
fn round_trips_all_supported_fields() {
    let notebook = sample_notebook();
    let text = xml::to_string(&notebook).expect("serialize");
    let parsed = xml::from_str(&text).expect("parse");
    assert_eq!(notebook, parsed);
}

#[test]
fn writes_stable_output() {
    let notebook = sample_notebook();
    let first = xml::to_string(&notebook).expect("serialize");
    let second = xml::to_string(&notebook).expect("serialize");
    assert_eq!(first, second);
    assert!(first.ends_with("</notebook>\n"));
}

#[test]
fn rejects_dangling_connector() {
    let mut notebook = sample_notebook();
    notebook.connectors[0].to.face = "f_missing".to_string();
    let error = xml::to_string(&notebook).expect_err("must reject dangling connector");
    assert!(error.to_string().contains("f_missing"), "{error}");
}

#[test]
fn rejects_path_escape() {
    let mut notebook = sample_notebook();
    notebook.faces[1].kind = FaceKind::Code {
        path: "../outside.rs".to_string(),
        start: None,
        end: None,
        revision: None,
        language: None,
        line_numbers: LineNumberMode::Absolute,
    };
    let error = xml::to_string(&notebook).expect_err("must reject path escape");
    assert!(error.to_string().contains("路径非法"), "{error}");
}

#[test]
fn self_hosted_notebook_is_valid_and_round_trips() {
    let notebook_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/notree-architecture.notree.xml");
    let notebook = store::load(&notebook_path).expect("load self-hosted notebook");

    assert_eq!(notebook.title, "Notree 架构设计");
    assert!(notebook.face("f_vision").is_some());
    assert!(notebook.face("f_format_schema").is_some());

    let text = xml::to_string(&notebook).expect("serialize self-hosted notebook");
    let reparsed = xml::from_str(&text).expect("reparse self-hosted notebook");
    assert_eq!(notebook, reparsed);

    let root = notebook_path
        .parent()
        .and_then(|docs| docs.parent())
        .expect("repository root");
    let workspace = Workspace::open(root).expect("open workspace");
    for face in &notebook.faces {
        let referenced = match &face.kind {
            FaceKind::Code { path, .. } => Some(path.clone()),
            FaceKind::Image { path, .. } => Some(path.clone()),
            FaceKind::Pdf { path, .. } => Some(path.clone()),
            FaceKind::Web { snapshot, .. } => snapshot.clone(),
            FaceKind::Note { .. } => None,
        };
        if let Some(path) = referenced {
            let resolved = workspace.resolve(&path).expect("resolve asset path");
            assert!(
                resolved.is_file(),
                "face {} references missing file {}",
                face.id,
                resolved.display()
            );
        }
    }
}

#[test]
fn face_fragments_round_trip() {
    let notebook = sample_notebook();
    for face in &notebook.faces {
        let fragment = xml::face_fragment(face).expect("serialize face fragment");
        assert!(fragment.starts_with("<face "), "{fragment}");
        assert!(!fragment.contains("<notebook"), "{fragment}");
        let parsed = xml::parse_face_fragment(&fragment).expect("parse face fragment");
        assert_eq!(parsed, vec![face.clone()]);
    }
}

#[test]
fn rejects_unknown_fragment_root() {
    let error = xml::parse_face_fragment("<notebook/>").expect_err("must reject notebook");
    assert!(error.to_string().contains("face"), "{error}");
}

#[test]
fn self_hosted_notebook_is_in_canonical_form() {
    let notebook_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/notree-architecture.notree.xml");
    let original = fs::read_to_string(&notebook_path).expect("read self-hosted notebook");
    let notebook = xml::from_str(&original).expect("parse self-hosted notebook");
    let serialized = xml::to_string(&notebook).expect("serialize self-hosted notebook");

    assert_eq!(
        original, serialized,
        "docs/notree-architecture.notree.xml 应与写出器的规范形式一致"
    );
}
