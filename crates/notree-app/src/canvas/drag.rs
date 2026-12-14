use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use notree_core::{Point, Rect};

use super::geometry::{in_title_bar, rects_intersect};
use super::{CodeTextSelection, NotreeCanvas, SceneSelection};

pub(super) struct DragState {
    mode: DragMode,
}

enum DragMode {
    Pan {
        start_pan: (f64, f64),
    },
    MoveFace {
        id: String,
        origin: Rect,
    },
    MoveFrame {
        id: String,
        origin: Rect,
        members: Vec<(String, Rect)>,
    },
    ResizeFace {
        id: String,
        origin: Rect,
    },
    SelectCode {
        face_id: String,
        start_point: Point,
        anchor_line: u32,
    },
    Marquee {
        start: Point,
    },
}

impl NotreeCanvas {
    pub(super) fn begin_pan_drag(&self) {
        let imp = self.imp();
        *imp.drag.borrow_mut() = Some(DragState {
            mode: DragMode::Pan {
                start_pan: (imp.pan_x.get(), imp.pan_y.get()),
            },
        });
    }

    pub(super) fn begin_drag(&self, x: f64, y: f64, state: gdk::ModifierType) {
        self.grab_focus();

        if self.imp().space_pressed.get() {
            self.begin_pan_drag();
            return;
        }

        let point = self.to_scene(x, y);
        let imp = self.imp();

        if state.contains(gdk::ModifierType::SHIFT_MASK) {
            self.set_selected(None);
            *imp.marquee_rect.borrow_mut() = Some(Rect::new(point.x, point.y, 0.0, 0.0));
            *imp.drag.borrow_mut() = Some(DragState {
                mode: DragMode::Marquee { start: point },
            });
            self.queue_draw();
            return;
        }

        if let Some((id, origin)) = self.resize_handle_at(point) {
            self.push_undo_checkpoint();
            self.set_selected(Some(SceneSelection::Face(id.clone())));
            *imp.drag.borrow_mut() = Some(DragState {
                mode: DragMode::ResizeFace { id, origin },
            });
            self.queue_draw();
            return;
        }

        let hit = self.face_at(point);
        if let Some(id) = hit {
            let face = imp
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.face(&id))
                .cloned();

            if let Some(face) = face {
                // 标题栏是移动抓取区。源码面正文还支持拖选行；其他面的
                // 正文拖动继续用于浏览画布，避免意外改变布局。
                if in_title_bar(&face, point) {
                    let origin = face.rect;
                    self.push_undo_checkpoint();
                    self.set_selected(Some(SceneSelection::Face(id.clone())));
                    *imp.drag.borrow_mut() = Some(DragState {
                        mode: DragMode::MoveFace { id, origin },
                    });
                    self.queue_draw();
                    return;
                }

                if let Some(line) = imp.code_line_in_face(&face, point, false) {
                    *imp.code_selection.borrow_mut() = Some(CodeTextSelection {
                        face_id: face.id.clone(),
                        start_line: line,
                        end_line: line,
                    });
                    *imp.active_line.borrow_mut() = Some((face.id.clone(), line));
                    *imp.focused_line.borrow_mut() = None;
                    self.set_selected(Some(SceneSelection::Face(face.id.clone())));
                    *imp.drag.borrow_mut() = Some(DragState {
                        mode: DragMode::SelectCode {
                            face_id: face.id,
                            start_point: point,
                            anchor_line: line,
                        },
                    });
                    self.queue_draw();
                    return;
                }

                self.set_selected(Some(SceneSelection::Face(id)));
                self.begin_pan_drag();
                self.queue_draw();
                return;
            }
        }

        let selected_frame = match self.imp().selected.borrow().clone() {
            Some(SceneSelection::Frame(id)) => Some(id),
            _ => None,
        };
        if let Some(frame_id) = selected_frame {
            let frame = imp
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.frame(&frame_id))
                .cloned();
            if let Some(frame) = frame {
                let members = imp
                    .notebook
                    .borrow()
                    .as_ref()
                    .map(|notebook| {
                        frame
                            .members
                            .iter()
                            .filter_map(|member| {
                                notebook
                                    .face(member)
                                    .map(|face| (face.id.clone(), face.rect))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.push_undo_checkpoint();
                *imp.drag.borrow_mut() = Some(DragState {
                    mode: DragMode::MoveFrame {
                        id: frame_id,
                        origin: frame.rect,
                        members,
                    },
                });
                self.queue_draw();
                return;
            }
        }

        if let Some(connector) = imp.connector_at(point) {
            self.set_selected(Some(SceneSelection::Connector(connector)));
            self.begin_pan_drag();
            self.queue_draw();
            return;
        }

        self.set_selected(None);
        *imp.code_selection.borrow_mut() = None;
        self.begin_pan_drag();
        self.queue_draw();
    }

    pub(super) fn resize_handle_at(&self, point: Point) -> Option<(String, Rect)> {
        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.0001);
        let selected = imp.selected.borrow().clone()?;
        let SceneSelection::Face(selected) = selected else {
            return None;
        };
        let notebook = imp.notebook.borrow();
        let face = notebook.as_ref()?.face(&selected)?;
        let rect = face.rect;
        let tolerance = 16.0 / zoom;

        let near = point.x >= rect.right() - tolerance
            && point.x <= rect.right() + tolerance
            && point.y >= rect.bottom() - tolerance
            && point.y <= rect.bottom() + tolerance;
        near.then(|| (face.id.clone(), rect))
    }

    pub(super) fn update_drag(&self, offset_x: f64, offset_y: f64) {
        let imp = self.imp();
        let drag_binding = imp.drag.borrow();
        let Some(drag) = drag_binding.as_ref() else {
            return;
        };

        match &drag.mode {
            DragMode::Pan { start_pan } => {
                imp.pan_x.set(start_pan.0 + offset_x);
                imp.pan_y.set(start_pan.1 + offset_y);
            }
            DragMode::MoveFace { id, origin } => {
                let zoom = imp.zoom.get().max(0.0001);
                if let Some(notebook) = imp.notebook.borrow_mut().as_mut()
                    && let Some(face) = notebook.face_mut(id)
                {
                    face.rect.x = origin.x + offset_x / zoom;
                    face.rect.y = origin.y + offset_y / zoom;
                    imp.mark_dirty();
                }
            }
            DragMode::MoveFrame {
                id,
                origin,
                members,
            } => {
                let zoom = imp.zoom.get().max(0.0001);
                let dx = offset_x / zoom;
                let dy = offset_y / zoom;
                if let Some(notebook) = imp.notebook.borrow_mut().as_mut() {
                    if let Some(frame) = notebook.frames.iter_mut().find(|frame| &frame.id == id) {
                        frame.rect.x = origin.x + dx;
                        frame.rect.y = origin.y + dy;
                    }
                    for (member_id, member_origin) in members {
                        if let Some(face) = notebook.face_mut(member_id) {
                            face.rect.x = member_origin.x + dx;
                            face.rect.y = member_origin.y + dy;
                        }
                    }
                    imp.mark_dirty();
                }
            }
            DragMode::ResizeFace { id, origin } => {
                let zoom = imp.zoom.get().max(0.0001);
                if let Some(notebook) = imp.notebook.borrow_mut().as_mut()
                    && let Some(face) = notebook.face_mut(id)
                {
                    face.rect.width = (origin.width + offset_x / zoom).max(180.0);
                    face.rect.height = (origin.height + offset_y / zoom).max(120.0);
                    imp.mark_dirty();
                }
            }
            DragMode::SelectCode {
                face_id,
                start_point,
                anchor_line,
            } => {
                let zoom = imp.zoom.get().max(0.0001);
                let current = Point::new(
                    start_point.x + offset_x / zoom,
                    start_point.y + offset_y / zoom,
                );
                let line = imp
                    .notebook
                    .borrow()
                    .as_ref()
                    .and_then(|notebook| notebook.face(face_id))
                    .and_then(|face| imp.code_line_clamped(face, current))
                    .unwrap_or(*anchor_line);
                if let Some(selection) = imp.code_selection.borrow_mut().as_mut()
                    && selection.face_id == *face_id
                {
                    selection.start_line = *anchor_line;
                    selection.end_line = line;
                } else {
                    *imp.code_selection.borrow_mut() = Some(CodeTextSelection {
                        face_id: face_id.clone(),
                        start_line: *anchor_line,
                        end_line: line,
                    });
                }
            }
            DragMode::Marquee { start } => {
                let zoom = imp.zoom.get().max(0.0001);
                let current = Point::new(start.x + offset_x / zoom, start.y + offset_y / zoom);
                let left = start.x.min(current.x);
                let top = start.y.min(current.y);
                let rect = Rect::new(
                    left,
                    top,
                    (start.x - current.x).abs(),
                    (start.y - current.y).abs(),
                );
                *imp.marquee_rect.borrow_mut() = Some(rect);
                let selected: Vec<String> = imp
                    .notebook
                    .borrow()
                    .as_ref()
                    .map(|notebook| {
                        notebook
                            .faces
                            .iter()
                            .filter(|face| rects_intersect(face.rect, rect))
                            .map(|face| face.id.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                *imp.marquee_selected.borrow_mut() = selected;
            }
        }

        self.queue_draw();
    }

    pub(super) fn end_drag(&self) {
        let imp = self.imp();
        let was_marquee = matches!(
            imp.drag.borrow().as_ref().map(|drag| &drag.mode),
            Some(DragMode::Marquee { .. })
        );
        *imp.drag.borrow_mut() = None;
        if was_marquee {
            *imp.marquee_rect.borrow_mut() = None;
            let count = imp.marquee_selected.borrow().len();
            if count == 0 {
                self.notify_status("框选未命中任何面");
            } else {
                self.notify_status(&format!(
                    "已框选 {count} 个面；Ctrl+C 复制，Ctrl+V 粘贴到鼠标位置"
                ));
            }
        }
        self.queue_draw();
    }
}
