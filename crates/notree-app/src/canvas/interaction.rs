use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use notree_core::{FaceKind, Point};

use super::geometry::{
    DETAIL_ZOOM, connector_geometry, distance_to_segment, face_body_rect, in_title_bar,
};
use super::{CodeTextSelection, NotreeCanvas, SceneSelection, imp};

impl imp::NotreeCanvas {
    pub(super) fn macro_at(&self, point: Point) -> Option<(String, String, String)> {
        if self.zoom.get() < DETAIL_ZOOM {
            return None;
        }
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        let face = notebook
            .faces
            .iter()
            .rev()
            .find(|face| face.rect.contains(point))?;
        let FaceKind::Macro { enabled, command } = &face.kind else {
            return None;
        };
        face_body_rect(face).contains(point).then(|| {
            (
                face.id.clone(),
                face.title.clone(),
                if *enabled {
                    command.clone()
                } else {
                    String::new()
                },
            )
        })
    }

    pub(super) fn frame_at(&self, point: Point) -> Option<String> {
        let notebook = self.notebook.borrow();
        notebook
            .as_ref()?
            .frames
            .iter()
            .rev()
            .find_map(|frame| frame.rect.contains(point).then(|| frame.id.clone()))
    }

    fn node_at(&self, point: Point) -> Option<SceneSelection> {
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        if let Some(face) = notebook
            .faces
            .iter()
            .rev()
            .find(|face| face.rect.contains(point))
        {
            return Some(SceneSelection::Face(face.id.clone()));
        }
        notebook
            .frames
            .iter()
            .rev()
            .find(|frame| frame.rect.contains(point))
            .map(|frame| SceneSelection::Frame(frame.id.clone()))
    }

    pub(super) fn connector_at(&self, point: Point) -> Option<String> {
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        let zoom = self.zoom.get().max(0.0001);
        let tolerance = (9.0 / zoom).max(5.0);
        notebook.connectors.iter().rev().find_map(|connector| {
            let (start, end) = connector_geometry(notebook, connector)?;
            (distance_to_segment(point, start, end) <= tolerance).then(|| connector.id.clone())
        })
    }
}

impl NotreeCanvas {
    pub(super) fn setup_controllers(&self) {
        let click = gtk::GestureClick::new();
        click.set_button(1);
        let this = self.clone();
        click.connect_pressed(move |controller, presses, x, y| {
            this.handle_click(presses, x, y, controller.current_event_state());
        });
        self.add_controller(click);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let this = self.clone();
        drag.connect_drag_begin(move |gesture, x, y| {
            this.begin_drag(x, y, gesture.current_event_state());
        });
        let this = self.clone();
        drag.connect_drag_update(move |_, offset_x, offset_y| {
            this.update_drag(offset_x, offset_y);
        });
        let this = self.clone();
        drag.connect_drag_end(move |_, _offset_x, _offset_y| this.end_drag());
        self.add_controller(drag);

        let middle_drag = gtk::GestureDrag::new();
        middle_drag.set_button(2);
        let this = self.clone();
        middle_drag.connect_drag_begin(move |_, _x, _y| this.begin_pan_drag());
        let this = self.clone();
        middle_drag.connect_drag_update(move |_, offset_x, offset_y| {
            this.update_drag(offset_x, offset_y);
        });
        let this = self.clone();
        middle_drag.connect_drag_end(move |_, _offset_x, _offset_y| this.end_drag());
        self.add_controller(middle_drag);

        let key_controller = gtk::EventControllerKey::new();
        let this = self.clone();
        key_controller.connect_key_pressed(move |_, key, _keycode, _state| {
            if key == gdk::Key::space {
                this.imp().space_pressed.set(true);
                this.set_cursor_from_name(Some("grab"));
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let this = self.clone();
        key_controller.connect_key_released(move |_, key, _keycode, _state| {
            if key == gdk::Key::space {
                this.imp().space_pressed.set(false);
                let (x, y) = this.imp().pointer.get();
                this.update_cursor(x, y);
            }
        });
        self.add_controller(key_controller);

        let focus = gtk::EventControllerFocus::new();
        let this = self.clone();
        focus.connect_leave(move |_| {
            this.imp().space_pressed.set(false);
        });
        self.add_controller(focus);

        let motion = gtk::EventControllerMotion::new();
        let this = self.clone();
        motion.connect_motion(move |_, x, y| {
            this.imp().pointer.set((x, y));
            this.imp().pointer_valid.set(true);
            this.update_cursor(x, y);
        });
        self.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let this = self.clone();
        scroll.connect_scroll(move |controller, delta_x, delta_y| {
            let control = controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            if control {
                let (pointer_x, pointer_y) = this.imp().pointer.get();
                let width = this.width() as f64;
                let height = this.height() as f64;
                let (anchor_x, anchor_y) = if pointer_x > 0.0
                    && pointer_x < width
                    && pointer_y > 0.0
                    && pointer_y < height
                {
                    (pointer_x, pointer_y)
                } else {
                    (width / 2.0, height / 2.0)
                };
                let factor = (1.0 - delta_y * 0.12).clamp(0.5, 2.0);
                this.zoom_at(factor, anchor_x, anchor_y);
            } else {
                this.pan_by(-delta_x * 40.0, -delta_y * 40.0);
            }
            glib::Propagation::Stop
        });
        self.add_controller(scroll);
    }

    fn clear_marquee_selection(&self) -> bool {
        let imp = self.imp();
        let had = {
            let mut marquee = imp.marquee_selected.borrow_mut();
            let had = !marquee.is_empty();
            marquee.clear();
            had
        };
        let had_rect = imp.marquee_rect.borrow_mut().take().is_some();
        if had || had_rect {
            self.queue_draw();
        }
        had
    }

    fn handle_click(&self, presses: i32, x: f64, y: f64, state: gdk::ModifierType) {
        self.grab_focus();
        if self.imp().space_pressed.get() {
            return;
        }
        self.imp().pointer.set((x, y));
        self.imp().pointer_valid.set(true);

        let point = self.to_scene(x, y);
        let control = state.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);

        let pending = self.imp().pending_connector.borrow().clone();
        if let Some(source) = pending {
            if let Some(target) = self.imp().node_at(point) {
                if target.id() == source.from.as_str() {
                    self.notify_status("请选择起点之外的另一个节点");
                } else {
                    let to_anchor = match &target {
                        SceneSelection::Face(id) => self.source_line_at_point(id.as_str(), point),
                        SceneSelection::Frame(_) | SceneSelection::Connector(_) => None,
                    };
                    self.finish_connector(&source, target.id(), to_anchor);
                }
            } else {
                *self.imp().pending_connector.borrow_mut() = None;
                self.notify_status("已取消连线");
            }
            return;
        }

        // Shift+拖动从按下位置开始框选；不在此处改动单选状态。
        if shift {
            return;
        }

        self.clear_marquee_selection();

        if let Some(link) = self.imp().source_link_button_at(point) {
            self.jump_to_source_link(&link);
            return;
        }

        if let Some(face_id) = self.imp().code_copy_button_at(point) {
            self.set_selected(Some(SceneSelection::Face(face_id.clone())));
            if !self.copy_code_face(&face_id) {
                self.notify_status("没有可复制的源码");
            }
            return;
        }

        if let Some((face_id, title, command)) = self.imp().macro_at(point) {
            self.set_selected(Some(SceneSelection::Face(face_id.clone())));
            if command.trim().is_empty() {
                self.notify_status("宏未启用或命令为空；双击标题在检查器中配置");
            } else if let Some(handler) = self.imp().macro_activated.borrow().clone() {
                handler(self.imp().macro_request(face_id, title, command));
            }
            return;
        }

        if control && let Some(info) = self.imp().line_ref_at(point) {
            self.jump_to_line_ref(&info);
            return;
        }

        if let Some((face_id, line)) = self.imp().code_gutter_line_at(point) {
            self.set_selected(Some(SceneSelection::Face(face_id.clone())));
            *self.imp().active_line.borrow_mut() = Some((face_id.clone(), line));
            *self.imp().focused_line.borrow_mut() = Some((face_id.clone(), line));
            *self.imp().code_selection.borrow_mut() = None;
            if presses == 2 {
                if let Some(handler) = self.imp().source_line_pick.borrow().clone() {
                    handler(face_id, line);
                } else {
                    self.notify_status("没有可选的资源面");
                }
            } else {
                self.notify_status(&format!("已选择第 {line} 行；双击行号可建立源码高亮引用"));
            }
            self.queue_draw();
            return;
        }

        *self.imp().focused_line.borrow_mut() = None;
        let face_hit = self.face_at(point);
        let selection = if let Some(id) = &face_hit {
            Some(SceneSelection::Face(id.clone()))
        } else if let Some(id) = self.imp().connector_at(point) {
            Some(SceneSelection::Connector(id))
        } else {
            self.imp().frame_at(point).map(SceneSelection::Frame)
        };

        *self.imp().active_line.borrow_mut() = match &selection {
            Some(SceneSelection::Face(id)) => self
                .imp()
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| self.imp().source_line_at(notebook, point))
                .filter(|(face_id, _)| face_id == id.as_str()),
            _ => None,
        };

        if let Some(SceneSelection::Face(face_id)) = &selection {
            let line = self
                .imp()
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.face(face_id))
                .and_then(|face| self.imp().code_line_in_face(face, point, false));
            if let Some(line) = line {
                *self.imp().code_selection.borrow_mut() = Some(CodeTextSelection {
                    face_id: face_id.clone(),
                    start_line: line,
                    end_line: line,
                });
            } else {
                *self.imp().code_selection.borrow_mut() = None;
            }
        } else {
            *self.imp().code_selection.borrow_mut() = None;
        }

        self.set_selected(selection.clone());

        if presses == 2
            && let Some(node) = self.imp().selected_node()
            && let Some(handler) = self.imp().node_activated.borrow().clone()
        {
            handler(node);
        }
    }

    /// 点击发生在一个面上时，返回该面源码行；用于在连线模式下生成行锚点。
    fn source_line_at_point(&self, face_id: &str, point: Point) -> Option<u32> {
        let notebook = self.imp().notebook.borrow();
        let notebook = notebook.as_ref()?;
        let (clicked_face, line) = self.imp().source_line_at(notebook, point)?;
        (clicked_face == face_id).then_some(line)
    }

    fn update_cursor(&self, x: f64, y: f64) {
        if self.imp().space_pressed.get() {
            self.set_cursor_from_name(Some("grab"));
            return;
        }

        let point = self.to_scene(x, y);
        if self.imp().source_link_button_at(point).is_some()
            || self.imp().line_ref_at(point).is_some()
            || self.imp().code_copy_button_at(point).is_some()
            || self.imp().macro_at(point).is_some()
            || self.imp().connector_at(point).is_some()
        {
            self.set_cursor_from_name(Some("pointer"));
            return;
        }

        if self.resize_handle_at(point).is_some() {
            self.set_cursor_from_name(Some("nwse-resize"));
            return;
        }

        if let Some(id) = self.face_at(point) {
            let face = self
                .imp()
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.face(&id))
                .cloned();
            if let Some(face) = face {
                if in_title_bar(&face, point) {
                    self.set_cursor_from_name(Some("grab"));
                } else if matches!(face.kind, FaceKind::Code { .. })
                    && self.imp().code_line_in_face(&face, point, false).is_some()
                {
                    self.set_cursor_from_name(Some("text"));
                } else {
                    self.set_cursor_from_name(Some("default"));
                }
            } else {
                self.set_cursor_from_name(Some("default"));
            }
        } else {
            self.set_cursor_from_name(Some("grab"));
        }
    }

    pub(super) fn face_at(&self, point: Point) -> Option<String> {
        let notebook = self.imp().notebook.borrow();
        notebook
            .as_ref()?
            .faces
            .iter()
            .rev()
            .find_map(|face| face.rect.contains(point).then(|| face.id.clone()))
    }
}
