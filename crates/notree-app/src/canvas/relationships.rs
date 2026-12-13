//! 面/区域之间的连线引用关系。

use std::collections::HashMap;

use notree_core::{Anchor, FaceKind, Notebook};

#[derive(Clone)]
pub(crate) struct LineRefInfo {
    pub(crate) target_id: String,
    pub(crate) tooltip: String,
}

#[derive(Clone)]
pub(crate) struct SourceLinkInfo {
    pub(crate) source_face: String,
    pub(crate) path: String,
    pub(crate) line: u32,
}

pub(crate) fn line_refs_for_face(notebook: &Notebook, face_id: &str) -> HashMap<u32, LineRefInfo> {
    let mut refs = HashMap::new();
    for connector in &notebook.connectors {
        let endpoints = [&connector.from, &connector.to];
        for (index, endpoint) in endpoints.iter().enumerate() {
            if endpoint.face != face_id {
                continue;
            }
            let other = endpoints[1 - index];
            let Some(Anchor::Line(line)) = endpoint.anchor else {
                continue;
            };
            let Some(title) = notebook.node_title(&other.face) else {
                continue;
            };
            if other.face == face_id {
                continue;
            }
            refs.entry(line).or_insert_with(|| LineRefInfo {
                target_id: other.face.clone(),
                tooltip: format!("此行参考了{title}"),
            });
        }
    }
    refs
}

pub(crate) fn source_links_for_face(notebook: &Notebook, face_id: &str) -> Vec<SourceLinkInfo> {
    let Some(face) = notebook.face(face_id) else {
        return Vec::new();
    };
    if matches!(face.kind, FaceKind::Code { .. }) {
        return Vec::new();
    }

    let mut links: Vec<SourceLinkInfo> = Vec::new();
    for connector in &notebook.connectors {
        let endpoints = [&connector.from, &connector.to];
        for (index, endpoint) in endpoints.iter().enumerate() {
            if endpoint.face != face_id {
                continue;
            }
            let other = endpoints[1 - index];
            let Some(other_face) = notebook.face(&other.face) else {
                continue;
            };
            let FaceKind::Code { path, .. } = &other_face.kind else {
                continue;
            };
            let Some(Anchor::Line(line)) = other.anchor else {
                continue;
            };
            if !links
                .iter()
                .any(|link| link.source_face == other_face.id && link.line == line)
            {
                links.push(SourceLinkInfo {
                    source_face: other_face.id.clone(),
                    path: path.clone(),
                    line,
                });
            }
        }
    }
    links
}
