use gtk::prelude::*;
use gtk::subclass::prelude::*;
use notree_core::{
    Anchor, Connector, ConnectorKind, Endpoint, Face, FaceKind, LineNumberMode, Rect,
};

use super::geometry::{tile_frame_members, unique_id};
use super::{NotreeCanvas, PendingConnector, SceneSelection};

impl NotreeCanvas {
    pub fn next_id(&self, prefix: &str) -> Option<String> {
        let notebook = self.imp().notebook.borrow();
        notebook
            .as_ref()
            .map(|notebook| unique_id(notebook, prefix))
    }

    /// 在视口中心新增一个面，并选中它。
    pub fn add_face(
        &self,
        title: impl Into<String>,
        kind: FaceKind,
        width: f64,
        height: f64,
    ) -> Option<String> {
        let center = self.viewport_center();
        let notebook = self.imp().notebook.borrow().clone()?;
        let id = unique_id(&notebook, "f");
        let offset = (notebook.faces.len() % 5) as f64 * 24.0;

        self.push_undo_checkpoint();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            notebook.faces.push(Face {
                id: id.clone(),
                title: title.into(),
                rect: Rect::new(
                    center.x - width / 2.0 + offset,
                    center.y - height / 2.0 + offset,
                    width.max(180.0),
                    height.max(120.0),
                ),
                kind,
            });
        }

        self.imp().highlight_cache.borrow_mut().clear();
        self.set_selected(Some(SceneSelection::Face(id.clone())));
        self.imp().mark_dirty();
        self.notify_status("已添加面");
        self.queue_draw();
        Some(id)
    }

    /// 在视口中心新增一个区域；双击区域可设置标题并吸收面。
    pub fn add_frame(&self, title: impl Into<String>, width: f64, height: f64) -> Option<String> {
        let center = self.viewport_center();
        let notebook = self.imp().notebook.borrow().clone()?;
        let id = unique_id(&notebook, "r");
        let offset = (notebook.frames.len() % 4) as f64 * 28.0;

        self.push_undo_checkpoint();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            notebook.frames.push(notree_core::Frame {
                id: id.clone(),
                title: title.into(),
                rect: Rect::new(
                    center.x - width / 2.0 + offset,
                    center.y - height / 2.0 + offset,
                    width.max(240.0),
                    height.max(160.0),
                ),
                members: Vec::new(),
            });
        }

        self.imp().mark_dirty();
        self.set_selected(Some(SceneSelection::Frame(id.clone())));
        self.notify_status("已添加区域");
        self.queue_draw();
        Some(id)
    }

    pub fn delete_selected(&self) -> bool {
        let marquee = self.imp().marquee_selected.borrow().clone();
        if !marquee.is_empty() {
            let notebook = self.imp().notebook.borrow().clone();
            let Some(notebook) = notebook else {
                return false;
            };
            if !notebook.faces.iter().any(|face| marquee.contains(&face.id)) {
                return false;
            }

            self.push_undo_checkpoint();
            if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
                notebook.faces.retain(|face| !marquee.contains(&face.id));
                self.imp()
                    .face_states
                    .borrow_mut()
                    .retain(|id, _| !marquee.contains(id));
                notebook.connectors.retain(|connector| {
                    !marquee.contains(&connector.from.face) && !marquee.contains(&connector.to.face)
                });
                for frame in &mut notebook.frames {
                    frame.members.retain(|member| !marquee.contains(member));
                }
            }

            *self.imp().selected.borrow_mut() = None;
            *self.imp().marquee_selected.borrow_mut() = Vec::new();
            *self.imp().marquee_rect.borrow_mut() = None;
            *self.imp().pending_connector.borrow_mut() = None;
            *self.imp().active_line.borrow_mut() = None;
            *self.imp().focused_line.borrow_mut() = None;
            *self.imp().code_selection.borrow_mut() = None;
            self.imp().highlight_cache.borrow_mut().clear();
            self.imp().mark_dirty();
            self.imp().notify_selection();
            self.queue_draw();
            return true;
        }

        let Some(selection) = self.imp().selected.borrow().clone() else {
            return false;
        };
        let notebook = self.imp().notebook.borrow().clone();
        let Some(notebook) = notebook else {
            return false;
        };
        let exists = match &selection {
            SceneSelection::Face(id) => notebook.face(id).is_some(),
            SceneSelection::Frame(id) => notebook.frame(id).is_some(),
            SceneSelection::Connector(id) => notebook
                .connectors
                .iter()
                .any(|connector| &connector.id == id),
        };
        if !exists {
            return false;
        }

        self.push_undo_checkpoint();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            match &selection {
                SceneSelection::Face(id) => {
                    self.imp().face_states.borrow_mut().remove(id);
                    notebook.faces.retain(|face| &face.id != id);
                    notebook
                        .connectors
                        .retain(|connector| &connector.from.face != id && &connector.to.face != id);
                    for frame in &mut notebook.frames {
                        frame.members.retain(|member| member != id);
                    }
                }
                SceneSelection::Frame(id) => {
                    notebook.frames.retain(|frame| &frame.id != id);
                    notebook
                        .connectors
                        .retain(|connector| &connector.from.face != id && &connector.to.face != id);
                }
                SceneSelection::Connector(id) => {
                    notebook.connectors.retain(|connector| &connector.id != id);
                }
            }
        }

        *self.imp().selected.borrow_mut() = None;
        *self.imp().pending_connector.borrow_mut() = None;
        *self.imp().active_line.borrow_mut() = None;
        *self.imp().focused_line.borrow_mut() = None;
        *self.imp().code_selection.borrow_mut() = None;
        self.imp().highlight_cache.borrow_mut().clear();
        self.imp().mark_dirty();
        self.imp().notify_selection();
        self.queue_draw();
        true
    }

    /// 从检查器写回一个面的标题；备注面还可以写回 Markdown 正文。
    pub fn update_face(&self, face_id: &str, title: &str, markdown: Option<&str>) -> bool {
        let imp = self.imp();
        let mut changed = false;

        if let Some(notebook) = imp.notebook.borrow_mut().as_mut()
            && let Some(face) = notebook.face_mut(face_id)
        {
            let title = title.trim();
            if !title.is_empty() && face.title != title {
                face.title = title.to_string();
                changed = true;
            }

            if let (FaceKind::Note { markdown: body }, Some(markdown)) = (&mut face.kind, markdown)
                && body != markdown
            {
                *body = markdown.to_string();
                changed = true;
            }
        }

        if changed {
            imp.mark_dirty();
            self.queue_draw();
        }
        changed
    }

    pub fn update_macro(&self, face_id: &str, enabled: bool, command: &str) -> bool {
        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(face) = notebook.face_mut(face_id)
            && let FaceKind::Macro {
                enabled: current_enabled,
                command: current_command,
            } = &mut face.kind
            && (*current_enabled != enabled || current_command != command)
        {
            *current_enabled = enabled;
            *current_command = command.to_string();
            self.imp().face_states.borrow_mut().remove(face_id);
            changed = true;
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    pub fn update_frame_title(&self, frame_id: &str, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(frame) = notebook
                .frames
                .iter_mut()
                .find(|frame| frame.id == frame_id)
            && frame.title != title
        {
            frame.title = title.to_string();
            changed = true;
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    /// 设置区域的吸收面列表；同一个面只会属于一个区域。
    pub fn set_frame_members(&self, frame_id: &str, members: Vec<String>) -> bool {
        let notebook_snapshot = self.imp().notebook.borrow().clone();
        let Some(notebook) = notebook_snapshot.as_ref() else {
            return false;
        };
        if notebook.frame(frame_id).is_none() {
            return false;
        }
        let mut requested = Vec::new();
        for member in members {
            if member == frame_id
                || notebook.face(&member).is_none()
                || requested.iter().any(|existing| existing == &member)
            {
                continue;
            }
            requested.push(member);
        }

        let current = notebook
            .frame(frame_id)
            .map(|frame| frame.members.clone())
            .unwrap_or_default();
        if current == requested {
            return false;
        }
        // 只有“新增吸收”触发一次平铺；之后用户拖动节点不会被强制回位。
        let absorbed_new = requested
            .iter()
            .any(|member| !current.iter().any(|existing| existing == member));

        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            for frame in &mut notebook.frames {
                if frame.id == frame_id {
                    frame.members = requested.clone();
                    changed = true;
                } else {
                    let before = frame.members.len();
                    frame.members.retain(|member| !requested.contains(member));
                    changed |= frame.members.len() != before;
                }
            }
            if changed && absorbed_new {
                tile_frame_members(notebook, frame_id);
            }
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
            self.notify_status(&format!(
                "区域「{}」吸收了 {} 个节点",
                notebook_snapshot
                    .as_ref()
                    .and_then(|notebook| notebook.frame(frame_id))
                    .map(|frame| frame.title.clone())
                    .unwrap_or_default(),
                requested.len()
            ));
        }
        changed
    }

    pub fn update_connector(&self, connector_id: &str, label: &str, kind: ConnectorKind) -> bool {
        let label = label.trim();
        let label = (!label.is_empty()).then(|| label.to_string());
        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(connector) = notebook
                .connectors
                .iter_mut()
                .find(|connector| connector.id == connector_id)
            && (connector.label != label || connector.kind != kind)
        {
            connector.label = label;
            connector.kind = kind;
            changed = true;
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    /// 从源码行建立一条到资源面或区域的高亮引用。
    pub fn create_line_reference(&self, source_id: &str, line: u32, target_id: &str) -> bool {
        if source_id == target_id {
            return false;
        }
        let snapshot = self.imp().notebook.borrow().clone();
        let Some(notebook) = snapshot.as_ref() else {
            return false;
        };
        let Some(source_face) = notebook.face(source_id) else {
            return false;
        };
        let FaceKind::Code { start, end, .. } = &source_face.kind else {
            return false;
        };
        if notebook.node_title(target_id).is_none() {
            return false;
        }
        let line = line.clamp(start.unwrap_or(1), end.unwrap_or(u32::MAX).max(1));

        self.push_undo_checkpoint();
        let id = unique_id(notebook, "c");
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            notebook.connectors.push(Connector {
                id,
                kind: ConnectorKind::Arrow,
                from: Endpoint {
                    face: source_id.to_string(),
                    anchor: Some(Anchor::Line(line)),
                },
                to: Endpoint {
                    face: target_id.to_string(),
                    anchor: None,
                },
                label: None,
            });
        }
        *self.imp().focused_line.borrow_mut() = Some((source_id.to_string(), line));
        self.imp().mark_dirty();
        self.queue_draw();
        let title = notebook
            .node_title(target_id)
            .unwrap_or(target_id)
            .to_string();
        self.notify_status(&format!("已建立第 {line} 行到「{title}」的引用"));
        true
    }

    pub fn update_web_url(&self, face_id: &str, url: &str) -> bool {
        let url = url.trim();
        if url.is_empty() {
            return false;
        }
        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(face) = notebook.face_mut(face_id)
            && let FaceKind::Web {
                url: current_url, ..
            } = &mut face.kind
            && current_url != url
        {
            *current_url = url.to_string();
            self.imp().face_states.borrow_mut().remove(face_id);
            changed = true;
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    pub fn set_face_line_numbers(&self, face_id: &str, relative: bool) -> bool {
        let mode = if relative {
            LineNumberMode::Relative
        } else {
            LineNumberMode::Absolute
        };
        let mut changed = false;
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(face) = notebook.face_mut(face_id)
            && let FaceKind::Code { line_numbers, .. } = &mut face.kind
            && *line_numbers != mode
        {
            *line_numbers = mode;
            changed = true;
        }
        if changed {
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    pub fn set_face_language(&self, face_id: &str, language: Option<&str>) -> bool {
        let requested = language
            .map(str::trim)
            .filter(|language| !language.is_empty())
            .map(str::to_owned);
        let mut changed = false;

        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut()
            && let Some(face) = notebook.face_mut(face_id)
            && let FaceKind::Code { language, .. } = &mut face.kind
            && *language != requested
        {
            *language = requested;
            changed = true;
        }

        if changed {
            self.imp().highlight_cache.borrow_mut().clear();
            self.imp().mark_dirty();
            self.queue_draw();
        }
        changed
    }

    /// 进入连线模式：先选中的面或区域作为起点，下一次点击另一个节点完成连线。
    pub fn begin_connector(&self) -> bool {
        let Some(selection) = self.imp().selected.borrow().clone() else {
            self.notify_status("请先选择一个起点面或区域");
            return false;
        };
        let id = selection.id().to_string();
        let anchor = if matches!(selection, SceneSelection::Face(_)) {
            self.imp()
                .active_line
                .borrow()
                .clone()
                .filter(|(face_id, _)| face_id == &id)
                .map(|(_, line)| line)
        } else {
            None
        };
        *self.imp().pending_connector.borrow_mut() = Some(PendingConnector {
            from: id.clone(),
            anchor,
        });
        if let Some(line) = anchor {
            *self.imp().focused_line.borrow_mut() = Some((id, line));
            self.queue_draw();
            self.notify_status(&format!(
                "连线模式：已锚定第 {line} 行；点击另一个面或区域作为终点（Esc 取消）"
            ));
        } else {
            self.notify_status("连线模式：点击另一个面或区域作为终点（Esc 取消）");
        }
        true
    }

    pub(super) fn finish_connector(
        &self,
        source: &PendingConnector,
        to: &str,
        to_anchor: Option<u32>,
    ) {
        let Some(notebook) = self.imp().notebook.borrow().clone() else {
            return;
        };
        let id = unique_id(&notebook, "c");
        let anchored = source.anchor.is_some() || to_anchor.is_some();

        self.push_undo_checkpoint();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            notebook.connectors.push(Connector {
                id,
                kind: ConnectorKind::Arrow,
                from: Endpoint {
                    face: source.from.clone(),
                    anchor: source.anchor.map(Anchor::Line),
                },
                to: Endpoint {
                    face: to.to_string(),
                    anchor: to_anchor.map(Anchor::Line),
                },
                label: None,
            });
        }

        *self.imp().pending_connector.borrow_mut() = None;
        *self.imp().focused_line.borrow_mut() = None;
        self.imp().mark_dirty();
        let selection = if notebook.frame(to).is_some() {
            SceneSelection::Frame(to.to_string())
        } else {
            SceneSelection::Face(to.to_string())
        };
        self.set_selected(Some(selection));
        self.queue_draw();
        self.notify_status(if anchored {
            "已添加带行锚点的连线"
        } else {
            "已添加连线"
        });
    }
}
