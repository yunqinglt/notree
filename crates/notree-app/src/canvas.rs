//! 自绘无限画布：场景渲染、平移缩放、面的选择与拖动。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::path::PathBuf;
use std::rc::Rc;

use gdk::prelude::TextureExtManual;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk, glib, graphene, pango};
use libadwaita as adw;
use notree_core::{ConnectorKind, Face, FaceKind, ImageFit, Notebook, Point, Rect, paths};

use crate::markdown;

type SelectionHandler = Rc<dyn Fn(Option<Face>)>;
type DirtyHandler = Rc<dyn Fn(bool)>;
type ActivateHandler = Rc<dyn Fn(Face)>;

pub(crate) struct DragState {
    mode: DragMode,
}

pub(crate) enum DragMode {
    Pan { start_pan: (f64, f64) },
    MoveFace { id: String, origin: Rect },
    ResizeFace { id: String, origin: Rect },
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct NotreeCanvas {
        pub(crate) notebook: RefCell<Option<Notebook>>,
        pub(crate) workspace_root: RefCell<Option<PathBuf>>,
        pub(crate) pan_x: Cell<f64>,
        pub(crate) pan_y: Cell<f64>,
        pub(crate) zoom: Cell<f64>,
        pub(crate) selected: RefCell<Option<String>>,
        pub(crate) drag: RefCell<Option<DragState>>,
        pub(crate) pointer: Cell<(f64, f64)>,
        pub(crate) needs_fit: Cell<bool>,
        pub(crate) dirty: Cell<bool>,
        pub(crate) images: RefCell<HashMap<String, Rc<cairo::ImageSurface>>>,
        pub(crate) code_cache: RefCell<HashMap<String, String>>,
        pub(crate) selection_changed: RefCell<Option<SelectionHandler>>,
        pub(crate) dirty_changed: RefCell<Option<DirtyHandler>>,
        pub(crate) face_activated: RefCell<Option<ActivateHandler>>,
        pub(crate) space_pressed: Cell<bool>,
        pub(crate) undo_stack: RefCell<Vec<Notebook>>,
        pub(crate) redo_stack: RefCell<Vec<Notebook>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NotreeCanvas {
        const NAME: &'static str = "NotreeCanvas";
        type Type = super::NotreeCanvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for NotreeCanvas {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(true);
            obj.set_vexpand(true);
            obj.set_focusable(true);
        }
    }

    impl WidgetImpl for NotreeCanvas {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.snapshot_scene(snapshot);
        }
    }

    impl NotreeCanvas {
        pub(crate) fn selected_face(&self) -> Option<Face> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(id), Some(notebook)) => notebook.face(id).cloned(),
                _ => None,
            }
        }

        pub(crate) fn notify_selection(&self) {
            let face = self.selected_face();
            if let Some(handler) = self.selection_changed.borrow().clone() {
                handler(face);
            }
        }

        pub(crate) fn mark_dirty(&self) {
            if !self.dirty.replace(true)
                && let Some(handler) = self.dirty_changed.borrow().clone()
            {
                handler(true);
            }
        }

        fn snapshot_scene(&self, snapshot: &gtk::Snapshot) {
            let width = self.obj().width() as f64;
            let height = self.obj().height() as f64;
            if width < 1.0 || height < 1.0 {
                return;
            }

            let palette = Palette::current();
            snapshot.append_color(
                &palette.background,
                &graphene::Rect::new(0.0, 0.0, width as f32, height as f32),
            );

            let context = self.obj().create_pango_context();

            if self.notebook.borrow().is_none() {
                draw_empty(snapshot, &context, width, height, &palette);
                return;
            }

            if self.needs_fit.get() {
                self.fit_to_bounds(width, height);
            }

            let zoom = self.zoom.get().clamp(0.05, 4.0);
            let pan_x = self.pan_x.get();
            let pan_y = self.pan_y.get();
            let visible = Rect::new(-pan_x / zoom, -pan_y / zoom, width / zoom, height / zoom);

            draw_grid(snapshot, width, height, zoom, pan_x, pan_y, &palette);

            let notebook_binding = self.notebook.borrow();
            let Some(notebook) = notebook_binding.as_ref() else {
                return;
            };

            snapshot.save();
            snapshot.translate(&graphene::Point::new(pan_x as f32, pan_y as f32));
            snapshot.scale(zoom as f32, zoom as f32);

            let cairo_bounds = scene_cairo_bounds(notebook);
            self.draw_scene(
                snapshot,
                notebook,
                &context,
                &palette,
                zoom,
                visible,
                &cairo_bounds,
            );

            snapshot.restore();

            let status = format!(
                "{}{} 个面 · {:.0}% · 拖动标题栏移动 · 双击编辑 · 空格/中键平移 · Ctrl+Z 撤销 · Ctrl+S 保存",
                if self.dirty.get() {
                    "未保存 · "
                } else {
                    ""
                },
                notebook.faces.len(),
                zoom * 100.0
            );
            draw_hud(snapshot, &context, width, height, &status, &palette);
        }

        #[allow(clippy::too_many_arguments)]
        fn draw_scene(
            &self,
            snapshot: &gtk::Snapshot,
            notebook: &Notebook,
            context: &pango::Context,
            palette: &Palette,
            zoom: f64,
            visible: Rect,
            cairo_bounds: &graphene::Rect,
        ) {
            // 全部场景内容 —— 图形、文本、图片 —— 进入同一个 Cairo 记录层，
            // 保证它们在缩放/平移时共享完全一致的变换。
            let cr = snapshot.append_cairo(cairo_bounds);

            draw_frames(&cr, notebook, context, palette, visible);
            draw_connectors(&cr, notebook, context, palette);
            self.draw_faces(&cr, notebook, context, palette, visible);

            if let Some(face) = self.selected_face() {
                draw_resize_handle(&cr, face.rect, zoom, palette);
            }
        }

        fn draw_faces(
            &self,
            cr: &cairo::Context,
            notebook: &Notebook,
            context: &pango::Context,
            palette: &Palette,
            visible: Rect,
        ) {
            let selected = self.selected.borrow();
            for face in &notebook.faces {
                if !rects_intersect(face.rect, visible) {
                    continue;
                }
                let is_selected = selected.as_deref() == Some(face.id.as_str());

                let _ = cr.save();
                rounded_rect(cr, face.rect, 12.0);
                set_color(cr, &palette.card);
                let _ = cr.fill_preserve();
                cr.set_line_width(if is_selected { 3.0 } else { 1.4 });
                set_color(
                    cr,
                    if is_selected {
                        &palette.accent
                    } else {
                        &palette.card_border
                    },
                );
                let _ = cr.stroke();

                let separator_y = face.rect.y + 52.0;
                cr.move_to(face.rect.x + 16.0, separator_y);
                cr.line_to(face.rect.right() - 16.0, separator_y);
                cr.set_line_width(1.4);
                set_color(cr, &palette.separator);
                let _ = cr.stroke();

                cr.rectangle(face.rect.x, face.rect.y, face.rect.width, face.rect.height);
                cr.clip();

                let type_text = type_label(face);
                let type_layout = markdown::one_line_layout(
                    context,
                    &type_text,
                    face.rect.width - 32.0,
                    9.0,
                    false,
                );
                show_layout(
                    cr,
                    &type_layout,
                    face.rect.x + 16.0,
                    face.rect.y + 10.0,
                    &palette.dim,
                );

                let title_layout = markdown::one_line_layout(
                    context,
                    &face.title,
                    face.rect.width - 32.0,
                    12.0,
                    true,
                );
                show_layout(
                    cr,
                    &title_layout,
                    face.rect.x + 16.0,
                    face.rect.y + 27.0,
                    &palette.title,
                );

                let body_x = face.rect.x + 16.0;
                let body_y = face.rect.y + 60.0;
                let body_width = face.rect.width - 32.0;
                let body_height = face.rect.height - 76.0;

                if body_width > 1.0 && body_height > 1.0 {
                    match &face.kind {
                        FaceKind::Note { markdown } => {
                            let layout =
                                markdown::note_layout(context, markdown, body_width, body_height);
                            show_layout(cr, &layout, body_x, body_y, &palette.text);
                        }
                        FaceKind::Code {
                            path, start, end, ..
                        } => match self.code_text(path, *start, *end) {
                            Ok(text) => {
                                let layout =
                                    markdown::code_layout(context, &text, body_width, body_height);
                                show_layout(cr, &layout, body_x, body_y, &palette.code);
                            }
                            Err(message) => {
                                let layout = markdown::plain_layout(
                                    context, &message, body_width, 10.0, false, false,
                                );
                                show_layout(cr, &layout, body_x, body_y, &palette.error);
                            }
                        },
                        FaceKind::Image { path, fit } => {
                            self.draw_image(
                                cr,
                                context,
                                path,
                                *fit,
                                Rect::new(body_x, body_y, body_width, body_height),
                                palette,
                            );
                        }
                    }
                }

                let _ = cr.restore();
            }
        }

        fn code_text(
            &self,
            path: &str,
            start: Option<u32>,
            end: Option<u32>,
        ) -> std::result::Result<String, String> {
            let key = format!("{path}:{start:?}:{end:?}");
            if let Some(cached) = self.code_cache.borrow().get(&key) {
                return Ok(cached.clone());
            }

            let root = self
                .workspace_root
                .borrow()
                .clone()
                .ok_or_else(|| "没有工作区根目录".to_string())?;
            let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
            let source = std::fs::read_to_string(&full)
                .map_err(|error| format!("无法读取 {path}：{error}"))?;

            let first = start.unwrap_or(1).max(1) as usize;
            let last = end.map(|value| value as usize).unwrap_or(usize::MAX);
            let mut text = String::new();
            for (index, line) in source.lines().enumerate() {
                let number = index + 1;
                if number < first {
                    continue;
                }
                if number > last {
                    break;
                }
                text.push_str(&format!("{number:>4}  {line}\n"));
            }
            if text.is_empty() {
                text.push_str("（行区间为空）");
            }

            self.code_cache.borrow_mut().insert(key, text.clone());
            Ok(text)
        }

        fn image_surface(
            &self,
            path: &str,
        ) -> std::result::Result<Rc<cairo::ImageSurface>, String> {
            let root = self
                .workspace_root
                .borrow()
                .clone()
                .ok_or_else(|| "没有工作区根目录".to_string())?;
            let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
            let key = full.to_string_lossy().into_owned();

            if let Some(cached) = self.images.borrow().get(&key) {
                return Ok(cached.clone());
            }

            let texture = gdk::Texture::from_filename(&full)
                .map_err(|error| format!("无法加载图片 {path}：{error}"))?;
            let width = texture.width().max(1);
            let height = texture.height().max(1);
            let stride = width as usize * 4;
            let mut data = vec![0u8; stride * height as usize];
            texture.download(&mut data, stride);

            let surface = cairo::ImageSurface::create_for_data(
                data,
                cairo::Format::ARgb32,
                width,
                height,
                stride as i32,
            )
            .map_err(|error| format!("无法创建图片表面 {path}：{error}"))?;

            let surface = Rc::new(surface);
            self.images.borrow_mut().insert(key, surface.clone());
            Ok(surface)
        }

        fn draw_image(
            &self,
            cr: &cairo::Context,
            context: &pango::Context,
            path: &str,
            fit: ImageFit,
            area: Rect,
            palette: &Palette,
        ) {
            let surface = match self.image_surface(path) {
                Ok(surface) => surface,
                Err(message) => {
                    let layout =
                        markdown::plain_layout(context, &message, area.width, 10.0, false, false);
                    show_layout(cr, &layout, area.x, area.y, &palette.error);
                    return;
                }
            };

            let image_width = surface.width().max(1) as f64;
            let image_height = surface.height().max(1) as f64;
            let scale = match fit {
                ImageFit::Cover => (area.width / image_width).max(area.height / image_height),
                ImageFit::Contain => (area.width / image_width).min(area.height / image_height),
                ImageFit::Actual => 1.0,
            };
            let width = image_width * scale;
            let height = image_height * scale;
            let x = area.x + (area.width - width) / 2.0;
            let y = area.y + (area.height - height) / 2.0;

            let _ = cr.save();
            cr.rectangle(area.x, area.y, area.width, area.height);
            cr.clip();
            cr.translate(x, y);
            cr.scale(scale, scale);
            let _ = cr.set_source_surface(surface.as_ref(), 0.0, 0.0);
            let _ = cr.paint();
            let _ = cr.restore();
        }

        fn fit_to_bounds(&self, width: f64, height: f64) {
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
}

glib::wrapper! {
    pub struct NotreeCanvas(ObjectSubclass<imp::NotreeCanvas>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl NotreeCanvas {
    pub fn new() -> Self {
        let canvas: Self = glib::Object::new();
        canvas.imp().needs_fit.set(true);
        canvas.imp().zoom.set(1.0);
        canvas.setup_controllers();
        canvas.setup_theme();
        canvas
    }

    pub fn set_notebook(&self, notebook: Option<Notebook>, workspace_root: Option<PathBuf>) {
        let imp = self.imp();
        *imp.notebook.borrow_mut() = notebook;
        *imp.workspace_root.borrow_mut() = workspace_root;
        *imp.selected.borrow_mut() = None;
        *imp.drag.borrow_mut() = None;
        imp.images.borrow_mut().clear();
        imp.code_cache.borrow_mut().clear();
        imp.dirty.set(false);
        imp.needs_fit.set(true);
        imp.notify_selection();
        if let Some(handler) = imp.dirty_changed.borrow().clone() {
            handler(false);
        }
        self.queue_draw();
    }

    pub fn notebook(&self) -> Option<Notebook> {
        self.imp().notebook.borrow().clone()
    }

    pub fn is_dirty(&self) -> bool {
        self.imp().dirty.get()
    }

    pub fn selected_face(&self) -> Option<Face> {
        self.imp().selected_face()
    }

    pub fn set_selection_changed_handler(&self, handler: impl Fn(Option<Face>) + 'static) {
        let handler: Rc<dyn Fn(Option<Face>)> = Rc::new(handler);
        handler(self.imp().selected_face());
        *self.imp().selection_changed.borrow_mut() = Some(handler);
    }

    pub fn set_dirty_changed_handler(&self, handler: impl Fn(bool) + 'static) {
        let handler: Rc<dyn Fn(bool)> = Rc::new(handler);
        handler(self.imp().dirty.get());
        *self.imp().dirty_changed.borrow_mut() = Some(handler);
    }

    pub fn set_face_activated_handler(&self, handler: impl Fn(Face) + 'static) {
        *self.imp().face_activated.borrow_mut() = Some(Rc::new(handler));
    }

    /// 在当前状态进入一次可撤销的编辑操作前调用。
    pub fn push_undo_checkpoint(&self) {
        let imp = self.imp();
        let Some(notebook) = imp.notebook.borrow().clone() else {
            return;
        };

        let mut undo = imp.undo_stack.borrow_mut();
        undo.push(notebook);
        if undo.len() > 60 {
            undo.remove(0);
        }
        imp.redo_stack.borrow_mut().clear();
    }

    pub fn undo(&self) -> bool {
        self.restore_history(true)
    }

    pub fn redo(&self) -> bool {
        self.restore_history(false)
    }

    fn restore_history(&self, from_undo: bool) -> bool {
        let imp = self.imp();
        let snapshot = if from_undo {
            imp.undo_stack.borrow_mut().pop()
        } else {
            imp.redo_stack.borrow_mut().pop()
        };
        let Some(snapshot) = snapshot else {
            return false;
        };

        if let Some(current) = imp.notebook.borrow().clone() {
            if from_undo {
                imp.redo_stack.borrow_mut().push(current);
            } else {
                imp.undo_stack.borrow_mut().push(current);
            }
        }

        *imp.notebook.borrow_mut() = Some(snapshot);
        *imp.selected.borrow_mut() = None;
        *imp.drag.borrow_mut() = None;
        imp.images.borrow_mut().clear();
        imp.code_cache.borrow_mut().clear();
        imp.mark_dirty();
        imp.notify_selection();
        self.queue_draw();
        true
    }

    pub fn mark_clean(&self) {
        let imp = self.imp();
        if imp.dirty.replace(false)
            && let Some(handler) = imp.dirty_changed.borrow().clone()
        {
            handler(false);
        }
        self.queue_draw();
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

        self.set_selected(Some(face.id.clone()));
        self.queue_draw();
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

    fn setup_theme(&self) {
        let weak = self.downgrade();
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(canvas) = weak.upgrade() {
                canvas.queue_draw();
            }
        });
    }

    fn setup_controllers(&self) {
        let click = gtk::GestureClick::new();
        click.set_button(1);
        let this = self.clone();
        click.connect_pressed(move |_, presses, x, y| {
            this.handle_click(presses, x, y);
        });
        self.add_controller(click);

        let drag = gtk::GestureDrag::new();
        drag.set_button(1);
        let this = self.clone();
        drag.connect_drag_begin(move |_, x, y| this.begin_drag(x, y));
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

    fn set_selected(&self, id: Option<String>) {
        let imp = self.imp();
        let changed = {
            let current = imp.selected.borrow();
            current.as_deref() != id.as_deref()
        };
        if changed {
            *imp.selected.borrow_mut() = id;
            imp.notify_selection();
            self.queue_draw();
        }
    }

    fn handle_click(&self, presses: i32, x: f64, y: f64) {
        self.grab_focus();
        if self.imp().space_pressed.get() {
            return;
        }

        let point = self.to_scene(x, y);
        let hit = self.face_at(point);
        self.set_selected(hit.clone());

        if presses == 2
            && let Some(id) = hit
            && let Some(face) = self
                .imp()
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.face(&id))
                .cloned()
            && let Some(handler) = self.imp().face_activated.borrow().clone()
        {
            handler(face);
        }
    }

    fn begin_pan_drag(&self) {
        let imp = self.imp();
        *imp.drag.borrow_mut() = Some(DragState {
            mode: DragMode::Pan {
                start_pan: (imp.pan_x.get(), imp.pan_y.get()),
            },
        });
    }

    fn begin_drag(&self, x: f64, y: f64) {
        self.grab_focus();

        if self.imp().space_pressed.get() {
            self.begin_pan_drag();
            return;
        }

        let point = self.to_scene(x, y);
        let imp = self.imp();

        if let Some((id, origin)) = self.resize_handle_at(point) {
            self.push_undo_checkpoint();
            self.set_selected(Some(id.clone()));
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
                // 只有标题栏是“移动面”的抓取区；拖动正文按平移处理，
                // 避免浏览画布时意外改变布局。
                if point.y <= face.rect.y + 52.0 {
                    let origin = face.rect;
                    self.push_undo_checkpoint();
                    self.set_selected(Some(id.clone()));
                    *imp.drag.borrow_mut() = Some(DragState {
                        mode: DragMode::MoveFace { id, origin },
                    });
                    self.queue_draw();
                    return;
                }

                self.set_selected(Some(id));
                self.begin_pan_drag();
                self.queue_draw();
                return;
            }
        }

        self.set_selected(None);
        self.begin_pan_drag();
        self.queue_draw();
    }

    fn resize_handle_at(&self, point: Point) -> Option<(String, Rect)> {
        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.0001);
        let selected = imp.selected.borrow().clone()?;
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

    fn update_drag(&self, offset_x: f64, offset_y: f64) {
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
        }

        self.queue_draw();
    }

    fn end_drag(&self) {
        *self.imp().drag.borrow_mut() = None;
        self.queue_draw();
    }

    fn pan_by(&self, delta_x: f64, delta_y: f64) {
        if self.imp().notebook.borrow().is_none() {
            return;
        }
        self.imp().pan_x.set(self.imp().pan_x.get() + delta_x);
        self.imp().pan_y.set(self.imp().pan_y.get() + delta_y);
        self.queue_draw();
    }

    fn zoom_at(&self, factor: f64, screen_x: f64, screen_y: f64) {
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

    fn update_cursor(&self, x: f64, y: f64) {
        if self.imp().space_pressed.get() {
            self.set_cursor_from_name(Some("grab"));
            return;
        }

        let point = self.to_scene(x, y);
        if self.resize_handle_at(point).is_some() {
            self.set_cursor_from_name(Some("nwse-resize"));
            return;
        }

        if let Some(id) = self.face_at(point) {
            let in_header = self
                .imp()
                .notebook
                .borrow()
                .as_ref()
                .and_then(|notebook| notebook.face(&id))
                .map(|face| point.y <= face.rect.y + 52.0)
                .unwrap_or(false);
            self.set_cursor_from_name(Some(if in_header { "grab" } else { "default" }));
        } else {
            self.set_cursor_from_name(Some("grab"));
        }
    }

    fn to_scene(&self, x: f64, y: f64) -> Point {
        let imp = self.imp();
        let zoom = imp.zoom.get().max(0.0001);
        Point::new((x - imp.pan_x.get()) / zoom, (y - imp.pan_y.get()) / zoom)
    }

    fn face_at(&self, point: Point) -> Option<String> {
        let notebook = self.imp().notebook.borrow();
        notebook
            .as_ref()?
            .faces
            .iter()
            .rev()
            .find_map(|face| face.rect.contains(point).then(|| face.id.clone()))
    }
}

impl Default for NotreeCanvas {
    fn default() -> Self {
        Self::new()
    }
}

struct Palette {
    background: gdk::RGBA,
    grid: gdk::RGBA,
    frame_fill: gdk::RGBA,
    frame_border: gdk::RGBA,
    frame_text: gdk::RGBA,
    card: gdk::RGBA,
    card_border: gdk::RGBA,
    separator: gdk::RGBA,
    title: gdk::RGBA,
    text: gdk::RGBA,
    dim: gdk::RGBA,
    accent: gdk::RGBA,
    code: gdk::RGBA,
    error: gdk::RGBA,
    label_background: gdk::RGBA,
    hud_background: gdk::RGBA,
}

impl Palette {
    fn current() -> Self {
        if adw::StyleManager::default().is_dark() {
            Self {
                background: gdk::RGBA::new(0.118, 0.118, 0.125, 1.0),
                grid: gdk::RGBA::new(1.0, 1.0, 1.0, 0.055),
                frame_fill: gdk::RGBA::new(1.0, 1.0, 1.0, 0.025),
                frame_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.14),
                frame_text: gdk::RGBA::new(1.0, 1.0, 1.0, 0.55),
                card: gdk::RGBA::new(0.165, 0.165, 0.175, 1.0),
                card_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.12),
                separator: gdk::RGBA::new(1.0, 1.0, 1.0, 0.08),
                title: gdk::RGBA::new(0.96, 0.96, 0.97, 1.0),
                text: gdk::RGBA::new(0.88, 0.88, 0.9, 1.0),
                dim: gdk::RGBA::new(1.0, 1.0, 1.0, 0.55),
                accent: gdk::RGBA::new(0.47, 0.68, 0.93, 1.0),
                code: gdk::RGBA::new(0.82, 0.85, 0.88, 1.0),
                error: gdk::RGBA::new(0.95, 0.55, 0.5, 1.0),
                label_background: gdk::RGBA::new(0.12, 0.12, 0.13, 0.94),
                hud_background: gdk::RGBA::new(0.08, 0.08, 0.09, 0.82),
            }
        } else {
            Self {
                background: gdk::RGBA::new(0.965, 0.96, 0.95, 1.0),
                grid: gdk::RGBA::new(0.0, 0.0, 0.0, 0.06),
                frame_fill: gdk::RGBA::new(0.0, 0.0, 0.0, 0.018),
                frame_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.13),
                frame_text: gdk::RGBA::new(0.0, 0.0, 0.0, 0.5),
                card: gdk::RGBA::new(1.0, 1.0, 1.0, 1.0),
                card_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.10),
                separator: gdk::RGBA::new(0.0, 0.0, 0.0, 0.07),
                title: gdk::RGBA::new(0.10, 0.10, 0.11, 1.0),
                text: gdk::RGBA::new(0.17, 0.17, 0.18, 1.0),
                dim: gdk::RGBA::new(0.0, 0.0, 0.0, 0.52),
                accent: gdk::RGBA::new(0.21, 0.52, 0.89, 1.0),
                code: gdk::RGBA::new(0.20, 0.20, 0.22, 1.0),
                error: gdk::RGBA::new(0.76, 0.18, 0.14, 1.0),
                label_background: gdk::RGBA::new(0.98, 0.98, 0.97, 0.96),
                hud_background: gdk::RGBA::new(1.0, 1.0, 1.0, 0.85),
            }
        }
    }
}

fn draw_empty(
    snapshot: &gtk::Snapshot,
    context: &pango::Context,
    width: f64,
    height: f64,
    palette: &Palette,
) {
    let title = markdown::plain_layout(context, "Notree", width - 64.0, 26.0, true, true);
    let hint = markdown::plain_layout(
        context,
        "从左侧文件树打开一个 .notree.xml 笔记本。",
        width - 120.0,
        11.5,
        false,
        true,
    );

    append_layout(snapshot, &title, 32.0, height / 2.0 - 72.0, &palette.title);
    append_layout(snapshot, &hint, 60.0, height / 2.0 - 18.0, &palette.dim);
}

fn draw_grid(
    snapshot: &gtk::Snapshot,
    width: f64,
    height: f64,
    zoom: f64,
    pan_x: f64,
    pan_y: f64,
    palette: &Palette,
) {
    let cr = snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
    set_color(&cr, &palette.grid);

    let mut step = 100.0;
    while step * zoom < 24.0 {
        step *= 2.0;
    }
    while step * zoom > 160.0 {
        step /= 2.0;
    }

    let left = -pan_x / zoom;
    let top = -pan_y / zoom;
    let right = (width - pan_x) / zoom;
    let bottom = (height - pan_y) / zoom;
    let start_x = (left / step).floor() * step;
    let start_y = (top / step).floor() * step;

    let mut x = start_x;
    while x <= right {
        let screen_x = x * zoom + pan_x;
        let mut y = start_y;
        while y <= bottom {
            let screen_y = y * zoom + pan_y;
            cr.rectangle(screen_x - 1.0, screen_y - 1.0, 2.0, 2.0);
            y += step;
        }
        x += step;
    }
    let _ = cr.fill();
}

fn draw_frames(
    cr: &cairo::Context,
    notebook: &Notebook,
    context: &pango::Context,
    palette: &Palette,
    visible: Rect,
) {
    for frame in &notebook.frames {
        if !rects_intersect(frame.rect, visible) {
            continue;
        }

        let _ = cr.save();
        rounded_rect(cr, frame.rect, 14.0);
        set_color(cr, &palette.frame_fill);
        let _ = cr.fill_preserve();
        set_color(cr, &palette.frame_border);
        cr.set_line_width(1.5);
        cr.set_dash(&[8.0, 5.0], 0.0);
        let _ = cr.stroke();
        let _ = cr.restore();

        let layout =
            markdown::one_line_layout(context, &frame.title, frame.rect.width - 28.0, 10.5, true);
        show_layout(
            cr,
            &layout,
            frame.rect.x + 14.0,
            frame.rect.y + 10.0,
            &palette.frame_text,
        );
    }
}

fn draw_connectors(
    cr: &cairo::Context,
    notebook: &Notebook,
    context: &pango::Context,
    palette: &Palette,
) {
    let mut labels: Vec<(String, Point)> = Vec::new();

    for connector in &notebook.connectors {
        let Some(from) = notebook.face(&connector.from.face) else {
            continue;
        };
        let Some(to) = notebook.face(&connector.to.face) else {
            continue;
        };

        let start = border_point(from.rect, to.rect.center());
        let end = border_point(to.rect, from.rect.center());

        let _ = cr.save();
        set_color(cr, &palette.accent);
        cr.set_line_width(2.2);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.move_to(start.x, start.y);
        cr.line_to(end.x, end.y);
        let _ = cr.stroke();

        if matches!(connector.kind, ConnectorKind::Arrow) {
            let angle = (end.y - start.y).atan2(end.x - start.x);
            let size = 9.0;
            let (dir_x, dir_y) = (angle.cos(), angle.sin());
            let (perp_x, perp_y) = (-angle.sin(), angle.cos());
            let base_x = end.x - dir_x * size;
            let base_y = end.y - dir_y * size;
            let p1 = Point::new(base_x + perp_x * size * 0.45, base_y + perp_y * size * 0.45);
            let p2 = Point::new(base_x - perp_x * size * 0.45, base_y - perp_y * size * 0.45);
            cr.move_to(end.x, end.y);
            cr.line_to(p1.x, p1.y);
            cr.line_to(p2.x, p2.y);
            cr.close_path();
            let _ = cr.fill();
        }
        let _ = cr.restore();

        if let Some(label) = &connector.label {
            let midpoint = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
            labels.push((label.clone(), midpoint));
        }
    }

    for (label, midpoint) in labels {
        let layout = markdown::one_line_layout(context, &label, 260.0, 9.5, false);
        let (pixel_width, pixel_height) = layout.pixel_size();
        let width = pixel_width as f64;
        let height = pixel_height as f64;
        let x = midpoint.x - width / 2.0;
        let y = midpoint.y - height - 8.0;

        let background = Rect::new(x - 7.0, y - 3.0, width + 14.0, height + 6.0);
        let _ = cr.save();
        rounded_rect(cr, background, 8.0);
        set_color(cr, &palette.label_background);
        let _ = cr.fill();
        let _ = cr.restore();

        show_layout(cr, &layout, x, y, &palette.dim);
    }
}

fn draw_hud(
    snapshot: &gtk::Snapshot,
    context: &pango::Context,
    width: f64,
    height: f64,
    status: &str,
    palette: &Palette,
) {
    let pill_width = (width - 28.0).clamp(260.0, 680.0);
    let layout = markdown::one_line_layout(context, status, pill_width - 24.0, 9.5, false);
    let pill_height = 30.0;
    let x = 14.0;
    let y = height - pill_height - 14.0;
    let pill = Rect::new(x, y, pill_width, pill_height);

    {
        let cr = snapshot.append_cairo(&graphene::Rect::new(
            x as f32,
            y as f32,
            pill_width as f32,
            pill_height as f32,
        ));
        rounded_rect(&cr, pill, 8.0);
        set_color(&cr, &palette.hud_background);
        let _ = cr.fill();
    }

    append_layout(snapshot, &layout, x + 12.0, y + 7.0, &palette.dim);
}

fn type_label(face: &Face) -> String {
    match &face.kind {
        FaceKind::Note { .. } => "笔记 · Markdown".to_string(),
        FaceKind::Code { start, end, .. } => match (start, end) {
            (Some(start), Some(end)) => format!("源码 · L{start}–{end}"),
            (Some(start), None) => format!("源码 · 从第 {start} 行"),
            _ => "源码".to_string(),
        },
        FaceKind::Image { .. } => "图片".to_string(),
    }
}

fn append_layout(
    snapshot: &gtk::Snapshot,
    layout: &pango::Layout,
    x: f64,
    y: f64,
    color: &gdk::RGBA,
) {
    snapshot.save();
    snapshot.translate(&graphene::Point::new(x as f32, y as f32));
    snapshot.append_layout(layout, color);
    snapshot.restore();
}

fn draw_resize_handle(cr: &cairo::Context, face: Rect, zoom: f64, palette: &Palette) {
    let zoom = zoom.max(0.0001);
    let size = 10.0 / zoom;
    let inset = 3.0 / zoom;
    let handle = Rect::new(
        face.right() - size - inset,
        face.bottom() - size - inset,
        size,
        size,
    );

    rounded_rect(cr, handle, 2.5 / zoom);
    set_color(cr, &palette.accent);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.5 / zoom);
    set_color(cr, &palette.card);
    let _ = cr.stroke();
}

/// 在 Cairo 中绘制 Pango 布局，与图形共享同一个变换层。
fn show_layout(cr: &cairo::Context, layout: &pango::Layout, x: f64, y: f64, color: &gdk::RGBA) {
    let _ = cr.save();
    cr.translate(x, y);
    set_color(cr, color);
    pangocairo::functions::show_layout(cr, layout);
    let _ = cr.restore();
}

fn set_color(cr: &cairo::Context, color: &gdk::RGBA) {
    cr.set_source_rgba(
        color.red() as f64,
        color.green() as f64,
        color.blue() as f64,
        color.alpha() as f64,
    );
}

fn rounded_rect(cr: &cairo::Context, rect: Rect, radius: f64) {
    let radius = radius.max(0.0).min(rect.width / 2.0).min(rect.height / 2.0);
    let x = rect.x;
    let y = rect.y;
    let right = rect.right();
    let bottom = rect.bottom();

    cr.new_sub_path();
    cr.arc(right - radius, y + radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(right - radius, bottom - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(x + radius, bottom - radius, radius, FRAC_PI_2, PI);
    cr.arc(x + radius, y + radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
}

fn border_point(rect: Rect, target: Point) -> Point {
    let center = rect.center();
    let dx = target.x - center.x;
    let dy = target.y - center.y;
    if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
        return center;
    }

    let half_width = rect.width / 2.0;
    let half_height = rect.height / 2.0;
    let tx = if dx.abs() > 1e-6 {
        half_width / dx.abs()
    } else {
        f64::INFINITY
    };
    let ty = if dy.abs() > 1e-6 {
        half_height / dy.abs()
    } else {
        f64::INFINITY
    };
    let t = tx.min(ty);
    Point::new(center.x + dx * t, center.y + dy * t)
}

fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

fn scene_cairo_bounds(notebook: &Notebook) -> graphene::Rect {
    let bounds = notebook
        .scene_bounds()
        .unwrap_or_else(|| Rect::new(-1000.0, -1000.0, 2000.0, 2000.0));
    graphene::Rect::new(
        (bounds.x - 200.0) as f32,
        (bounds.y - 200.0) as f32,
        (bounds.width + 400.0) as f32,
        (bounds.height + 400.0) as f32,
    )
}
