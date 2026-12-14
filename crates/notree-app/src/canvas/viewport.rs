use gtk::prelude::*;
use gtk::subclass::prelude::*;
use notree_core::{FaceKind, Point};

use super::geometry::{CODE_TOP_PADDING, face_body_rect};
use super::relationships::{LineRefInfo, SourceLinkInfo};
use super::{NotreeCanvas, SceneSelection, imp};

impl imp::NotreeCanvas {
    pub(super) fn fit_to_bounds(&self, width: f64, height: f64) {
        let notebook_binding = self.notebook.borrow();
        let Some(notebook) = notebook_binding.as_ref() else {
            return;
        };
        let Some(bounds) = notebook.scene_bounds() else {
            self.zoom.set(1.0);
            self.pan_x.set(0.0);
            self.pan_y.set(0.0);
            self.needs_fit.set(false);
            return;
        };

        let margin = 60.0;
        let available_width = (width - margin * 2.0).max(120.0);
        let available_height = (height - margin * 2.0).max(120.0);
        let zoom = (available_width / bounds.width.max(1.0))
            .min(available_height / bounds.height.max(1.0))
            .clamp(0.08, 1.2);

        self.zoom.set(zoom);
        self.pan_x
            .set(width / 2.0 - (bounds.x + bounds.width / 2.0) * zoom);
        self.pan_y
            .set(height / 2.0 - (bounds.y + bounds.height / 2.0) * zoom);
        self.needs_fit.set(false);
    }
}

impl NotreeCanvas {
    /// 画布中心对应的场景坐标；工具栏在当前位置插入新控件。
    pub fn viewport_center(&self) -> Point {
        let width = self.width() as f64;
        let height = self.height() as f64;
        self.to_scene(width / 2.0, height / 2.0)
    }

    pub(super) fn to_scene(&self, x: f64, y: f64) -> Point {
        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.0001);
        Point::new((x - imp.pan_x.get()) / zoom, (y - imp.pan_y.get()) / zoom)
    }

    pub fn zoom_percent(&self) -> f64 {
        self.imp().zoom.get() * 100.0
    }

    /// 把选中的面居中显示，并在需要时拉到可读的缩放级别。
    pub fn focus_face(&self, face_id: &str) {
        let face = {
            let notebook = self.imp().notebook.borrow();
            notebook
                .as_ref()
                .and_then(|notebook| notebook.face(face_id).cloned())
        };
        let Some(face) = face else {
            return;
        };

        let width = self.width() as f64;
        let height = self.height() as f64;
        if width < 1.0 || height < 1.0 {
            return;
        }

        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.9).clamp(0.06, 2.0);
        let center = face.rect.center();
        imp.zoom.set(zoom);
        imp.pan_x.set(width / 2.0 - center.x * zoom);
        imp.pan_y.set(height / 2.0 - center.y * zoom);
        *imp.focused_line.borrow_mut() = None;
        *imp.code_selection.borrow_mut() = None;

        self.set_selected(Some(SceneSelection::Face(face.id.clone())));
        self.queue_draw();
    }

    /// 跳转到源码面的某一行，并把该行放到视口中心。
    pub fn focus_face_line(&self, face_id: &str, line: u32) {
        let face = {
            let notebook = self.imp().notebook.borrow();
            notebook
                .as_ref()
                .and_then(|notebook| notebook.face(face_id).cloned())
        };
        let Some(face) = face else {
            return;
        };
        let FaceKind::Code { start, end, .. } = &face.kind else {
            self.focus_face(face_id);
            return;
        };

        let width = self.width() as f64;
        let height = self.height() as f64;
        if width < 1.0 || height < 1.0 {
            return;
        }

        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.9).clamp(0.06, 2.0);
        let row_height = imp.source_row_height();
        let start = start.unwrap_or(1);
        let end = end.unwrap_or(u32::MAX).max(start);
        let line = line.clamp(start, end);
        let index = line.saturating_sub(start) as f64;
        let target_y = face_body_rect(&face).y + CODE_TOP_PADDING + (index + 0.5) * row_height;

        imp.zoom.set(zoom);
        imp.pan_x.set(width / 2.0 - face.rect.center().x * zoom);
        imp.pan_y.set(height / 2.0 - target_y * zoom);
        *imp.focused_line.borrow_mut() = Some((face.id.clone(), line));
        self.set_selected(Some(SceneSelection::Face(face.id)));
        self.queue_draw();
    }

    /// 把区域或其标题居中显示，并选中区域。
    pub fn focus_frame(&self, frame_id: &str) {
        let frame = {
            let notebook = self.imp().notebook.borrow();
            notebook
                .as_ref()
                .and_then(|notebook| notebook.frame(frame_id).cloned())
        };
        let Some(frame) = frame else {
            return;
        };
        let width = self.width() as f64;
        let height = self.height() as f64;
        if width < 1.0 || height < 1.0 {
            return;
        }
        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.9).clamp(0.06, 2.0);
        let center = frame.rect.center();
        imp.zoom.set(zoom);
        imp.pan_x.set(width / 2.0 - center.x * zoom);
        imp.pan_y.set(height / 2.0 - center.y * zoom);
        *imp.focused_line.borrow_mut() = None;
        *imp.code_selection.borrow_mut() = None;
        self.set_selected(Some(SceneSelection::Frame(frame.id)));
        self.queue_draw();
    }

    /// 跳转到面或区域（区域标题可作为源码行引用的目标）。
    pub fn focus_node(&self, node_id: &str) {
        let kind = {
            let notebook = self.imp().notebook.borrow();
            notebook.as_ref().map(|notebook| {
                if notebook.face(node_id).is_some() {
                    Some(true)
                } else {
                    notebook.frame(node_id).is_some().then_some(false)
                }
            })
        };
        match kind.flatten() {
            Some(true) => self.focus_face(node_id),
            Some(false) => self.focus_frame(node_id),
            None => {}
        }
    }

    pub(super) fn jump_to_source_link(&self, link: &SourceLinkInfo) {
        self.focus_face_line(&link.source_face, link.line);
        let title = {
            let notebook = self.imp().notebook.borrow();
            notebook
                .as_ref()
                .and_then(|notebook| {
                    notebook
                        .face(&link.source_face)
                        .map(|face| face.title.clone())
                })
                .unwrap_or_else(|| link.path.clone())
        };
        self.notify_status(&format!("已跳转到{title} 第{}行", link.line));
    }

    pub(super) fn jump_to_line_ref(&self, info: &LineRefInfo) {
        let title = {
            let notebook = self.imp().notebook.borrow();
            notebook
                .as_ref()
                .and_then(|notebook| notebook.node_title(&info.target_id))
                .map(str::to_owned)
        };
        self.focus_node(&info.target_id);
        if let Some(title) = title {
            self.notify_status(&format!("已跳转到参考资料：{title}"));
        }
    }

    pub fn zoom_in(&self) {
        self.zoom_at_center(1.2);
    }

    pub fn zoom_out(&self) {
        self.zoom_at_center(1.0 / 1.2);
    }

    pub fn fit_view(&self) {
        self.imp().needs_fit.set(true);
        self.queue_draw();
    }

    fn zoom_at_center(&self, factor: f64) {
        let width = self.width() as f64;
        let height = self.height() as f64;
        if width < 1.0 || height < 1.0 {
            return;
        }
        self.zoom_at(factor, width / 2.0, height / 2.0);
    }

    pub(super) fn pan_by(&self, delta_x: f64, delta_y: f64) {
        if self.imp().notebook.borrow().is_none() {
            return;
        }
        self.imp().pan_x.set(self.imp().pan_x.get() + delta_x);
        self.imp().pan_y.set(self.imp().pan_y.get() + delta_y);
        self.queue_draw();
    }

    pub(super) fn zoom_at(&self, factor: f64, screen_x: f64, screen_y: f64) {
        let imp = self.imp();
        if imp.notebook.borrow().is_none() {
            return;
        }
        let old_zoom = imp.zoom.get().max(0.0001);
        let new_zoom = (old_zoom * factor).clamp(0.06, 4.0);
        let scene_x = (screen_x - imp.pan_x.get()) / old_zoom;
        let scene_y = (screen_y - imp.pan_y.get()) / old_zoom;

        imp.zoom.set(new_zoom);
        imp.pan_x.set(screen_x - scene_x * new_zoom);
        imp.pan_y.set(screen_y - scene_y * new_zoom);
        self.queue_draw();
    }
}
