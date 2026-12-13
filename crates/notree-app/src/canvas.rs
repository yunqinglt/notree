//! 自绘无限画布：场景渲染、平移缩放、面的选择与拖动。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, PI};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk, glib, graphene, pango};
use libadwaita as adw;
use notree_core::{
    Anchor, Connector, ConnectorKind, Endpoint, Face, FaceKind, ImageFit, LineNumberMode, Notebook,
    Point, Rect, paths, xml,
};

use crate::{markdown, source, web};

type SelectionHandler = Rc<dyn Fn(Option<SelectedNode>)>;
type DirtyHandler = Rc<dyn Fn(bool)>;
type ActivateHandler = Rc<dyn Fn(SelectedNode)>;
type StatusHandler = Rc<dyn Fn(&str)>;
type MacroHandler = Rc<dyn Fn(String, String)>;
type LinePickHandler = Rc<dyn Fn(String, u32)>;
type HistoryHandler = Rc<dyn Fn()>;

/// 画布上的选中对象类别。面、区域、连线共用一套选择与检查器。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneSelection {
    Face(String),
    Frame(String),
    Connector(String),
}

impl SceneSelection {
    pub fn id(&self) -> &str {
        match self {
            SceneSelection::Face(id)
            | SceneSelection::Frame(id)
            | SceneSelection::Connector(id) => id,
        }
    }

    pub fn kind_key(&self) -> &'static str {
        match self {
            SceneSelection::Face(_) => "face",
            SceneSelection::Frame(_) => "frame",
            SceneSelection::Connector(_) => "connector",
        }
    }
}

/// 传给检查器的选中对象快照。
#[derive(Clone, Debug)]
pub enum SelectedNode {
    Face(Face),
    Frame(notree_core::Frame),
    Connector(Connector),
}

impl SelectedNode {
    pub fn selection(&self) -> SceneSelection {
        match self {
            SelectedNode::Face(face) => SceneSelection::Face(face.id.clone()),
            SelectedNode::Frame(frame) => SceneSelection::Frame(frame.id.clone()),
            SelectedNode::Connector(connector) => SceneSelection::Connector(connector.id.clone()),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            SelectedNode::Face(face) => &face.id,
            SelectedNode::Frame(frame) => &frame.id,
            SelectedNode::Connector(connector) => &connector.id,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            SelectedNode::Face(face) => &face.title,
            SelectedNode::Frame(frame) => &frame.title,
            SelectedNode::Connector(connector) => connector.label.as_deref().unwrap_or("连线"),
        }
    }
}

pub(crate) struct DragState {
    mode: DragMode,
}

pub(crate) enum DragMode {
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
}

#[derive(Clone)]
pub(crate) struct CodeTextSelection {
    face_id: String,
    start_line: u32,
    end_line: u32,
}

#[derive(Clone)]
pub(crate) struct CodeSlice {
    first_line: u32,
    text: String,
}

#[derive(Clone)]
pub(crate) struct PendingConnector {
    from: String,
    anchor: Option<u32>,
}

#[derive(Clone)]
pub(crate) struct LineRefInfo {
    target_id: String,
    tooltip: String,
}

#[derive(Clone)]
pub(crate) struct SourceLinkInfo {
    source_face: String,
    path: String,
    line: u32,
}

#[derive(Clone)]
pub(crate) enum WebFetchState {
    Loading,
    Ready(Rc<web::WebPage>),
    Failed(String),
}

enum FaceMedia {
    None,
    Image {
        texture: std::result::Result<gdk::Texture, String>,
        fit: ImageFit,
    },
    Pdf {
        texture: std::result::Result<gdk::Texture, String>,
    },
    Web {
        url: String,
        snapshot: Option<std::result::Result<gdk::Texture, String>>,
        fetch: WebFetchState,
    },
}

fn scene_rect_to_screen(rect: Rect, pan_x: f64, pan_y: f64, zoom: f64) -> graphene::Rect {
    graphene::Rect::new(
        (rect.x * zoom + pan_x) as f32,
        (rect.y * zoom + pan_y) as f32,
        (rect.width * zoom) as f32,
        (rect.height * zoom) as f32,
    )
}

/// 以 GSK 纹理节点绘制图片：缩放由 GPU 完成，不再逐帧在 CPU 上重采样。
fn append_texture_with_fit(
    snapshot: &gtk::Snapshot,
    texture: &gdk::Texture,
    fit: ImageFit,
    area: Rect,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
) {
    let image_width = texture.width().max(1) as f64;
    let image_height = texture.height().max(1) as f64;
    let scale = match fit {
        ImageFit::Cover => (area.width / image_width).max(area.height / image_height),
        ImageFit::Contain => (area.width / image_width).min(area.height / image_height),
        ImageFit::Actual => 1.0,
    };
    let width = image_width * scale;
    let height = image_height * scale;
    let x = area.x + (area.width - width) / 2.0;
    let y = area.y + (area.height - height) / 2.0;

    let clip = scene_rect_to_screen(area, pan_x, pan_y, zoom);
    if clip.width() <= 0.0 || clip.height() <= 0.0 {
        return;
    }
    let bounds = scene_rect_to_screen(Rect::new(x, y, width, height), pan_x, pan_y, zoom);
    snapshot.push_clip(&clip);
    snapshot.append_texture(texture, &bounds);
    snapshot.pop();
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
        pub(crate) selected: RefCell<Option<SceneSelection>>,
        pub(crate) drag: RefCell<Option<DragState>>,
        pub(crate) pointer: Cell<(f64, f64)>,
        pub(crate) needs_fit: Cell<bool>,
        pub(crate) dirty: Cell<bool>,
        pub(crate) textures: RefCell<HashMap<String, gdk::Texture>>,
        pub(crate) web_pages: RefCell<HashMap<String, WebFetchState>>,
        pub(crate) code_cache: RefCell<HashMap<String, CodeSlice>>,
        pub(crate) highlight_cache: RefCell<HashMap<String, Rc<Vec<source::StyledLine>>>>,
        pub(crate) code_selection: RefCell<Option<CodeTextSelection>>,
        pub(crate) selection_changed: RefCell<Option<SelectionHandler>>,
        pub(crate) dirty_changed: RefCell<Option<DirtyHandler>>,
        pub(crate) node_activated: RefCell<Option<ActivateHandler>>,
        pub(crate) macro_activated: RefCell<Option<MacroHandler>>,
        pub(crate) source_line_pick: RefCell<Option<LinePickHandler>>,
        pub(crate) history_changed: RefCell<Option<HistoryHandler>>,
        pub(crate) status_message: RefCell<Option<StatusHandler>>,
        pub(crate) pending_connector: RefCell<Option<PendingConnector>>,
        pub(crate) active_line: RefCell<Option<(String, u32)>>,
        pub(crate) focused_line: RefCell<Option<(String, u32)>>,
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
            obj.set_has_tooltip(true);
        }
    }

    impl WidgetImpl for NotreeCanvas {
        fn query_tooltip(
            &self,
            x: i32,
            y: i32,
            _keyboard_tooltip: bool,
            tooltip: &gtk::Tooltip,
        ) -> bool {
            let point = self.obj().to_scene(x as f64, y as f64);
            if let Some(link) = self.source_link_button_at(point) {
                tooltip.set_text(Some(&format!("链接到文件{}: {}行", link.path, link.line)));
                return true;
            }
            if let Some(info) = self.line_ref_at(point) {
                tooltip.set_text(Some(&info.tooltip));
                return true;
            }
            if self.code_copy_button_at(point).is_some() {
                tooltip.set_text(Some("复制选中的源码行；未选择时复制整段源码"));
                return true;
            }
            if let Some((title, command)) = self.macro_at(point) {
                let text = if command.trim().is_empty() {
                    format!("宏「{title}」未启用或命令为空；双击标题编辑")
                } else {
                    format!("宏「{title}」：{command}\n点击运行，执行前会确认")
                };
                tooltip.set_text(Some(&text));
                return true;
            }
            let over_face = self.notebook.borrow().as_ref().is_some_and(|notebook| {
                notebook.faces.iter().any(|face| face.rect.contains(point))
            });
            if !over_face && let Some(id) = self.frame_at(point) {
                let summary = {
                    let notebook = self.notebook.borrow();
                    notebook
                        .as_ref()
                        .and_then(|notebook| notebook.frame(&id))
                        .map(|frame| {
                            if frame.members.is_empty() {
                                format!("区域「{}」：双击或按 Enter 编辑", frame.title)
                            } else {
                                format!(
                                    "区域「{}」：吸收 {} 个节点；双击或按 Enter 编辑",
                                    frame.title,
                                    frame.members.len()
                                )
                            }
                        })
                };
                if let Some(summary) = summary {
                    tooltip.set_text(Some(&summary));
                    return true;
                }
            }
            if !over_face && let Some(id) = self.connector_at(point) {
                let label = {
                    let notebook = self.notebook.borrow();
                    notebook.as_ref().and_then(|notebook| {
                        notebook
                            .connectors
                            .iter()
                            .find(|connector| connector.id == id)
                            .and_then(|connector| connector.label.clone())
                    })
                };
                let text = if let Some(label) = label {
                    format!("连线：{label}；双击编辑")
                } else {
                    "连线：双击编辑文本与样式".to_string()
                };
                tooltip.set_text(Some(&text));
                return true;
            }
            false
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.snapshot_scene(snapshot);
        }
    }

    impl NotreeCanvas {
        pub(crate) fn selected_face(&self) -> Option<Face> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(SceneSelection::Face(id)), Some(notebook)) => notebook.face(id).cloned(),
                _ => None,
            }
        }

        pub(crate) fn selected_frame(&self) -> Option<notree_core::Frame> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(SceneSelection::Frame(id)), Some(notebook)) => notebook.frame(id).cloned(),
                _ => None,
            }
        }

        pub(crate) fn selected_connector(&self) -> Option<Connector> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(SceneSelection::Connector(id)), Some(notebook)) => notebook
                    .connectors
                    .iter()
                    .find(|connector| &connector.id == id)
                    .cloned(),
                _ => None,
            }
        }

        pub(crate) fn selected_node(&self) -> Option<SelectedNode> {
            if let Some(face) = self.selected_face() {
                return Some(SelectedNode::Face(face));
            }
            if let Some(frame) = self.selected_frame() {
                return Some(SelectedNode::Frame(frame));
            }
            self.selected_connector().map(SelectedNode::Connector)
        }

        pub(crate) fn notify_selection(&self) {
            let node = self.selected_node();
            if let Some(handler) = self.selection_changed.borrow().clone() {
                handler(node);
            }
        }

        pub(crate) fn notify_history(&self) {
            if let Some(handler) = self.history_changed.borrow().clone() {
                handler();
            }
        }

        fn code_selection_range_for(&self, face_id: &str) -> Option<(u32, u32)> {
            let selection = self.code_selection.borrow();
            let selection = selection.as_ref()?;
            (selection.face_id == face_id).then_some((selection.start_line, selection.end_line))
        }

        pub(crate) fn mark_dirty(&self) {
            if !self.dirty.replace(true)
                && let Some(handler) = self.dirty_changed.borrow().clone()
            {
                handler(true);
            }
        }

        pub(crate) fn source_row_height(&self) -> f64 {
            let context = self.obj().create_pango_context();
            let font = markdown::code_font_description();
            let metrics = context.metrics(Some(&font), None);
            ((metrics.ascent() + metrics.descent()) as f64 / pango::SCALE as f64 + 3.0).max(10.0)
        }

        pub(crate) fn source_line_at(
            &self,
            notebook: &Notebook,
            point: Point,
        ) -> Option<(String, u32)> {
            if self.zoom.get() < 0.35 {
                return None;
            }
            let face = notebook
                .faces
                .iter()
                .rev()
                .find(|face| face.rect.contains(point))?;
            self.code_line_in_face(face, point, true)
                .map(|line| (face.id.clone(), line))
        }

        pub(crate) fn code_line_in_face(
            &self,
            face: &Face,
            point: Point,
            include_gutter: bool,
        ) -> Option<u32> {
            let FaceKind::Code {
                path,
                start,
                end,
                line_numbers,
                ..
            } = &face.kind
            else {
                return None;
            };
            let body = code_body_rect(face);
            if !body.contains(point) {
                return None;
            }
            let row_height = self.source_row_height();
            let slice = self.code_slice(path, *start, *end).ok()?;
            if row_height <= 0.0 {
                return None;
            }
            let offset = point.y - body.y - 4.0;
            if offset < 0.0 {
                return None;
            }
            let row = (offset / row_height).floor() as usize;
            if row >= slice.text.lines().count() {
                return None;
            }
            if !include_gutter {
                let context = self.obj().create_pango_context();
                let font = markdown::code_font_description();
                let gutter = code_gutter_width(&context, &font, &slice, *line_numbers)?;
                if point.x < body.x + gutter + 10.0 {
                    return None;
                }
            }
            Some(slice.first_line + row as u32)
        }

        pub(crate) fn code_gutter_line_at(&self, point: Point) -> Option<(String, u32)> {
            if self.zoom.get() < 0.35 {
                return None;
            }
            let notebook = self.notebook.borrow();
            let notebook = notebook.as_ref()?;
            let face = notebook
                .faces
                .iter()
                .rev()
                .find(|face| face.rect.contains(point))?;
            let FaceKind::Code {
                path,
                start,
                end,
                line_numbers,
                ..
            } = &face.kind
            else {
                return None;
            };
            let body = code_body_rect(face);
            if !body.contains(point) {
                return None;
            }
            let context = self.obj().create_pango_context();
            let font = markdown::code_font_description();
            let slice = self.code_slice(path, *start, *end).ok()?;
            let gutter = code_gutter_width(&context, &font, &slice, *line_numbers)?;
            if point.x > body.x + gutter {
                return None;
            }
            let row_height = self.source_row_height();
            let offset = point.y - body.y - 4.0;
            if offset < 0.0 {
                return None;
            }
            let row = (offset / row_height).floor() as usize;
            if row >= slice.text.lines().count() {
                return None;
            }
            Some((face.id.clone(), slice.first_line + row as u32))
        }

        /// 拖选时把指针限制到最近的有效行，允许拖到源码面之外继续扩展。
        pub(crate) fn code_line_clamped(&self, face: &Face, point: Point) -> Option<u32> {
            let FaceKind::Code {
                path, start, end, ..
            } = &face.kind
            else {
                return None;
            };
            let slice = self.code_slice(path, *start, *end).ok()?;
            let line_count = slice.text.lines().count();
            if line_count == 0 {
                return None;
            }
            let body = code_body_rect(face);
            let row_height = self.source_row_height();
            let row = (((point.y - body.y - 4.0) / row_height).floor() as i64)
                .clamp(0, line_count as i64 - 1) as u32;
            Some(slice.first_line + row)
        }

        pub(crate) fn line_ref_at(&self, point: Point) -> Option<LineRefInfo> {
            let notebook = self.notebook.borrow();
            let notebook = notebook.as_ref()?;
            let (face_id, line) = self.source_line_at(notebook, point)?;
            line_refs_for_face(notebook, &face_id).remove(&line)
        }

        pub(crate) fn ensure_web_fetch(&self, url: &str) -> WebFetchState {
            if let Some(state) = self.web_pages.borrow().get(url).cloned() {
                return state;
            }
            self.web_pages
                .borrow_mut()
                .insert(url.to_string(), WebFetchState::Loading);

            let url_for_thread = url.to_string();
            let url_for_cache = url.to_string();
            let weak = self.obj().downgrade();
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(web::fetch(&url_for_thread));
            });

            glib::timeout_add_local(std::time::Duration::from_millis(80), move || match receiver
                .try_recv()
            {
                Ok(result) => {
                    if let Some(canvas) = weak.upgrade() {
                        let state = match result {
                            Ok(page) => WebFetchState::Ready(Rc::new(page)),
                            Err(error) => WebFetchState::Failed(error),
                        };
                        canvas
                            .imp()
                            .web_pages
                            .borrow_mut()
                            .insert(url_for_cache.clone(), state);
                        canvas.queue_draw();
                    }
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if let Some(canvas) = weak.upgrade() {
                        canvas.imp().web_pages.borrow_mut().insert(
                            url_for_cache.clone(),
                            WebFetchState::Failed("网页抓取线程意外结束".to_string()),
                        );
                        canvas.queue_draw();
                    }
                    glib::ControlFlow::Break
                }
            });

            WebFetchState::Loading
        }

        pub(crate) fn source_link_button_at(&self, point: Point) -> Option<SourceLinkInfo> {
            let notebook = self.notebook.borrow();
            let notebook = notebook.as_ref()?;
            for face in notebook.faces.iter().rev() {
                let links = source_links_for_face(notebook, &face.id);
                if links.is_empty() {
                    continue;
                }
                if jump_button_rect(face).contains(point) {
                    return links.into_iter().next();
                }
            }
            None
        }

        pub(crate) fn code_copy_button_at(&self, point: Point) -> Option<String> {
            let notebook = self.notebook.borrow();
            let notebook = notebook.as_ref()?;
            notebook.faces.iter().rev().find_map(|face| {
                (matches!(face.kind, FaceKind::Code { .. })
                    && code_copy_button_rect(face).contains(point))
                .then(|| face.id.clone())
            })
        }

        pub(crate) fn macro_at(&self, point: Point) -> Option<(String, String)> {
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
            macro_button_rect(face).contains(point).then(|| {
                (
                    face.title.clone(),
                    if *enabled {
                        command.clone()
                    } else {
                        String::new()
                    },
                )
            })
        }

        pub(crate) fn frame_at(&self, point: Point) -> Option<String> {
            let notebook = self.notebook.borrow();
            notebook
                .as_ref()?
                .frames
                .iter()
                .rev()
                .find_map(|frame| frame.rect.contains(point).then(|| frame.id.clone()))
        }

        pub(crate) fn node_at(&self, point: Point) -> Option<SceneSelection> {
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

        pub(crate) fn connector_at(&self, point: Point) -> Option<String> {
            let notebook = self.notebook.borrow();
            let notebook = notebook.as_ref()?;
            let zoom = self.zoom.get().max(0.0001);
            let tolerance = (9.0 / zoom).max(5.0);
            notebook.connectors.iter().rev().find_map(|connector| {
                let (start, end) = connector_geometry(notebook, connector)?;
                (distance_to_segment(point, start, end) <= tolerance).then(|| connector.id.clone())
            })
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

            self.draw_scene(
                snapshot, notebook, &context, &palette, zoom, visible, pan_x, pan_y, width, height,
            );

            let status = format!(
                "{}{} 个面 · {:.0}% · 拖动标题栏移动 · 双击/Enter 编辑 · 空格/中键平移 · Ctrl+Z 撤销 · Ctrl+S 保存",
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
            pan_x: f64,
            pan_y: f64,
            width: f64,
            height: f64,
        ) {
            let detailed = zoom >= 0.35;
            // 放宽裁剪边界，避免部分可见的元素在边界处突然消失。
            let cull = expand_rect(visible, 400.0);

            // 背景网络与连线共用一个视口大小的 Cairo 层。
            let cr =
                snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
            let _ = cr.save();
            cr.translate(pan_x, pan_y);
            cr.scale(zoom, zoom);
            let selected = self.selected.borrow();
            draw_frames(&cr, notebook, context, palette, cull, selected.as_ref());
            draw_connectors(
                &cr,
                notebook,
                context,
                palette,
                cull,
                detailed,
                selected.as_ref(),
            );
            drop(selected);
            let _ = cr.restore();

            self.draw_faces(
                snapshot, notebook, context, palette, cull, detailed, zoom, pan_x, pan_y, width,
                height,
            );
        }

        #[allow(clippy::too_many_arguments)]
        fn draw_faces(
            &self,
            snapshot: &gtk::Snapshot,
            notebook: &Notebook,
            context: &pango::Context,
            palette: &Palette,
            visible: Rect,
            detailed: bool,
            zoom: f64,
            pan_x: f64,
            pan_y: f64,
            viewport_width: f64,
            viewport_height: f64,
        ) {
            let selected = self.selected.borrow();
            let viewport = Rect::new(0.0, 0.0, viewport_width, viewport_height);
            for face in &notebook.faces {
                if !rects_intersect(face.rect, visible) {
                    continue;
                }
                let is_selected = matches!(
                    selected.as_ref(),
                    Some(SceneSelection::Face(id)) if id == &face.id
                );
                let line_refs = line_refs_for_face(notebook, &face.id);
                let source_links = source_links_for_face(notebook, &face.id);
                let has_jump = !source_links.is_empty();
                let has_copy = matches!(face.kind, FaceKind::Code { .. });
                let has_action = has_jump || has_copy;
                let header_width = face.rect.width - 32.0 - if has_action { 30.0 } else { 0.0 };

                let face_screen = Rect::new(
                    face.rect.x * zoom + pan_x,
                    face.rect.y * zoom + pan_y,
                    face.rect.width * zoom,
                    face.rect.height * zoom,
                );
                let Some(node_bounds) = intersect_rect(face_screen, viewport) else {
                    continue;
                };
                let media = if detailed {
                    self.face_media(face)
                } else {
                    FaceMedia::None
                };

                let node_margin = 12.0 + 3.0 * zoom;
                let node_rect = graphene::Rect::new(
                    (node_bounds.x - node_margin) as f32,
                    (node_bounds.y - node_margin) as f32,
                    (node_bounds.width + node_margin * 2.0) as f32,
                    (node_bounds.height + node_margin * 2.0) as f32,
                );
                let cr_owned = snapshot.append_cairo(&node_rect);
                let cr = &cr_owned;
                let _ = cr.save();
                cr.translate(pan_x, pan_y);
                cr.scale(zoom, zoom);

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
                let type_layout =
                    markdown::one_line_layout(context, &type_text, header_width, 9.0, false);
                show_layout(
                    cr,
                    &type_layout,
                    face.rect.x + 16.0,
                    face.rect.y + 10.0,
                    &palette.dim,
                );

                let title_layout =
                    markdown::one_line_layout(context, &face.title, header_width, 12.0, true);
                show_layout(
                    cr,
                    &title_layout,
                    face.rect.x + 16.0,
                    face.rect.y + 27.0,
                    &palette.title,
                );

                if has_jump {
                    draw_source_link_button(cr, context, face, palette);
                } else if has_copy {
                    draw_copy_button(cr, context, face, palette);
                }

                let body_x = face.rect.x + 16.0;
                let body_y = face.rect.y + 60.0;
                let body_width = face.rect.width - 32.0;
                let body_height = face.rect.height - 76.0;

                if detailed && body_width > 1.0 && body_height > 1.0 {
                    match &face.kind {
                        FaceKind::Note { markdown } => {
                            let layout =
                                markdown::note_layout(context, markdown, body_width, body_height);
                            show_layout(cr, &layout, body_x, body_y, &palette.text);
                        }
                        FaceKind::Code {
                            path,
                            start,
                            end,
                            language,
                            line_numbers,
                            ..
                        } => self.draw_source(
                            cr,
                            context,
                            path,
                            *start,
                            *end,
                            language.as_deref(),
                            *line_numbers,
                            Rect::new(body_x, body_y, body_width, body_height),
                            &line_refs,
                            self.focused_line
                                .borrow()
                                .as_ref()
                                .filter(|(focused_face, _)| focused_face == &face.id)
                                .map(|(_, line)| *line),
                            self.code_selection_range_for(&face.id),
                            palette,
                        ),
                        FaceKind::Image { .. } | FaceKind::Pdf { .. } | FaceKind::Web { .. } => {
                            self.draw_media_cairo(
                                cr,
                                context,
                                &media,
                                Rect::new(body_x, body_y, body_width, body_height),
                                palette,
                            );
                        }
                        FaceKind::Macro { enabled, command } => draw_macro_button(
                            cr,
                            context,
                            face,
                            *enabled,
                            command,
                            Rect::new(body_x, body_y, body_width, body_height),
                            palette,
                        ),
                    }
                }

                let _ = cr.restore();

                if is_selected {
                    draw_resize_handle(cr, face.rect, zoom, palette);
                }
                let _ = cr.restore();

                if detailed && body_width > 1.0 && body_height > 1.0 {
                    self.append_media(
                        snapshot,
                        &media,
                        Rect::new(body_x, body_y, body_width, body_height),
                        pan_x,
                        pan_y,
                        zoom,
                    );
                }
            }
        }

        pub(crate) fn code_slice(
            &self,
            path: &str,
            start: Option<u32>,
            end: Option<u32>,
        ) -> std::result::Result<CodeSlice, String> {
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

            let first = start.unwrap_or(1).max(1);
            let last = end.unwrap_or(u32::MAX);
            let mut text = String::new();
            for (index, line) in source.lines().enumerate() {
                let number = index as u64 + 1;
                if number < first as u64 {
                    continue;
                }
                if number > last as u64 {
                    break;
                }
                text.push_str(line);
                text.push('\n');
            }
            if text.is_empty() {
                text.push_str("（行区间为空）\n");
            }

            let slice = CodeSlice {
                first_line: first,
                text,
            };
            self.code_cache.borrow_mut().insert(key, slice.clone());
            Ok(slice)
        }

        #[allow(clippy::too_many_arguments)]
        fn draw_source(
            &self,
            cr: &cairo::Context,
            context: &pango::Context,
            path: &str,
            start: Option<u32>,
            end: Option<u32>,
            language: Option<&str>,
            line_numbers: LineNumberMode,
            area: Rect,
            line_refs: &HashMap<u32, LineRefInfo>,
            focused_line: Option<u32>,
            selection: Option<(u32, u32)>,
            palette: &Palette,
        ) {
            let slice = match self.code_slice(path, start, end) {
                Ok(slice) => slice,
                Err(message) => {
                    let layout =
                        markdown::plain_layout(context, &message, area.width, 10.0, false, false);
                    show_layout(cr, &layout, area.x, area.y, &palette.error);
                    return;
                }
            };

            let highlight_key = format!(
                "{path}\u{1f}{start:?}\u{1f}{end:?}\u{1f}{language:?}\u{1f}{}",
                palette.dark
            );
            let lines = if let Some(cached) = self.highlight_cache.borrow().get(&highlight_key) {
                cached.clone()
            } else {
                let lines = Rc::new(source::highlight(&slice.text, path, language, palette.dark));
                self.highlight_cache
                    .borrow_mut()
                    .insert(highlight_key, lines.clone());
                lines
            };

            // 源码面使用独立样式：固定行高的代码区 + 行号在单独一栏，
            // 不换行、只裁切，避免长行把行号挤错位。
            let font = markdown::code_font_description();
            let metrics = context.metrics(Some(&font), None);
            let row_height = ((metrics.ascent() + metrics.descent()) as f64 / pango::SCALE as f64
                + 3.0)
                .max(10.0);
            let gutter_width =
                code_gutter_width(context, &font, &slice, line_numbers).unwrap_or(46.0);
            let code_x = area.x + gutter_width + 10.0;
            let selection = selection
                .map(|(start, end)| (start.min(end), start.max(end)))
                .filter(|(start, end)| {
                    let first = slice.first_line;
                    let last = slice.first_line + lines.len().saturating_sub(1) as u32;
                    *end >= first && *start <= last
                });

            let _ = cr.save();
            cr.rectangle(area.x, area.y, area.width, area.height);
            cr.clip();

            set_color(cr, &palette.code_bg);
            cr.rectangle(area.x, area.y, area.width, area.height);
            let _ = cr.fill();

            set_color(cr, &palette.code_gutter);
            cr.rectangle(area.x, area.y, gutter_width, area.height);
            let _ = cr.fill();

            set_color(cr, &palette.code_border);
            cr.set_line_width(1.0);
            cr.move_to(area.x + gutter_width + 0.5, area.y);
            cr.line_to(area.x + gutter_width + 0.5, area.bottom());
            let _ = cr.stroke();

            let top_padding = 4.0;
            let rows = ((area.height - top_padding) / row_height).floor().max(0.0) as usize;
            for (index, line) in lines.iter().take(rows).enumerate() {
                let y = area.y + top_padding + index as f64 * row_height;
                let absolute_line = slice.first_line + index as u32;
                let is_ref = line_refs.contains_key(&absolute_line);
                let is_selected = selection
                    .is_some_and(|(start, end)| absolute_line >= start && absolute_line <= end);
                if is_selected {
                    set_color(cr, &with_alpha(&palette.accent, 0.32));
                    cr.rectangle(area.x, y, area.width, row_height);
                    let _ = cr.fill();
                }
                if is_ref || focused_line == Some(absolute_line) {
                    let alpha = if focused_line == Some(absolute_line) {
                        0.24
                    } else {
                        0.13
                    };
                    set_color(cr, &with_alpha(&palette.accent, alpha));
                    cr.rectangle(area.x, y, area.width, row_height);
                    let _ = cr.fill();

                    set_color(cr, &with_alpha(&palette.accent, 0.75));
                    cr.rectangle(area.x + gutter_width, y, 2.0, row_height);
                    let _ = cr.fill();

                    if is_ref {
                        cr.arc(area.x + 9.0, y + row_height / 2.0, 2.4, 0.0, PI * 2.0);
                        let _ = cr.fill();
                    }
                }

                let number = match line_numbers {
                    LineNumberMode::Absolute => absolute_line,
                    LineNumberMode::Relative => index as u32 + 1,
                };
                let number_layout = mono_layout(context, &number.to_string(), &font);
                let number_width = number_layout.pixel_size().0 as f64;
                show_layout(
                    cr,
                    &number_layout,
                    area.x + gutter_width - 8.0 - number_width,
                    y,
                    &palette.code_gutter_text,
                );

                if line.segments.is_empty() {
                    continue;
                }
                let line_layout = styled_line_layout(context, line, &font);
                show_layout(cr, &line_layout, code_x, y, &palette.code);
            }

            set_color(cr, &palette.code_border);
            cr.set_line_width(1.0);
            cr.rectangle(
                area.x + 0.5,
                area.y + 0.5,
                area.width - 1.0,
                area.height - 1.0,
            );
            let _ = cr.stroke();

            let _ = cr.restore();
        }

        fn load_texture(
            &self,
            full: &Path,
            key: String,
            label: &str,
        ) -> std::result::Result<gdk::Texture, String> {
            if let Some(cached) = self.textures.borrow().get(&key).cloned() {
                return Ok(cached);
            }
            let texture = gdk::Texture::from_filename(full)
                .map_err(|error| format!("无法加载 {label}：{error}"))?;
            self.textures.borrow_mut().insert(key, texture.clone());
            Ok(texture)
        }

        fn image_texture(&self, path: &str) -> std::result::Result<gdk::Texture, String> {
            let root = self
                .workspace_root
                .borrow()
                .clone()
                .ok_or_else(|| "没有工作区根目录".to_string())?;
            let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
            let key = format!("image:{}", full.to_string_lossy());
            self.load_texture(&full, key, path)
        }

        fn pdf_texture(&self, path: &str, page: u32) -> std::result::Result<gdk::Texture, String> {
            let root = self
                .workspace_root
                .borrow()
                .clone()
                .ok_or_else(|| "没有工作区根目录".to_string())?;
            let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
            let modified = std::fs::metadata(&full)
                .and_then(|metadata| metadata.modified())
                .map(|time| {
                    time.duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_nanos())
                        .unwrap_or(0)
                })
                .unwrap_or(0);
            let key = format!("pdf:{}:{page}:{modified}", full.to_string_lossy());

            let cache_dir = glib::user_cache_dir().join("notree").join("pdf");
            std::fs::create_dir_all(&cache_dir)
                .map_err(|error| format!("无法创建 PDF 缓存目录：{error}"))?;

            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut hasher);
            let prefix = cache_dir.join(format!("{:016x}-p{page}", hasher.finish()));
            let rendered = prefix.with_extension("png");
            if !rendered.exists() {
                let output = Command::new("pdftoppm")
                    .arg("-png")
                    .arg("-r")
                    .arg("110")
                    .arg("-f")
                    .arg(page.to_string())
                    .arg("-l")
                    .arg(page.to_string())
                    .arg("-singlefile")
                    .arg(&full)
                    .arg(&prefix)
                    .output()
                    .map_err(|error| format!("无法运行 pdftoppm：{error}（请安装 poppler）"))?;
                if !output.status.success() || !rendered.exists() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    return Err(format!("无法渲染 {path} 第 {page} 页：{}", stderr.trim()));
                }
            }

            self.load_texture(&rendered, key, &format!("{path} 第 {page} 页"))
        }

        fn face_media(&self, face: &Face) -> FaceMedia {
            match &face.kind {
                FaceKind::Image { path, fit } => FaceMedia::Image {
                    texture: self.image_texture(path),
                    fit: *fit,
                },
                FaceKind::Pdf { path, page } => FaceMedia::Pdf {
                    texture: self.pdf_texture(path, *page),
                },
                FaceKind::Web { url, snapshot } => FaceMedia::Web {
                    url: url.clone(),
                    snapshot: snapshot
                        .as_deref()
                        .map(|snapshot| self.image_texture(snapshot)),
                    fetch: self.ensure_web_fetch(url),
                },
                FaceKind::Note { .. } | FaceKind::Code { .. } | FaceKind::Macro { .. } => {
                    FaceMedia::None
                }
            }
        }

        fn draw_media_cairo(
            &self,
            cr: &cairo::Context,
            context: &pango::Context,
            media: &FaceMedia,
            area: Rect,
            palette: &Palette,
        ) {
            match media {
                FaceMedia::Image {
                    texture: Err(message),
                    ..
                }
                | FaceMedia::Pdf {
                    texture: Err(message),
                } => {
                    let layout =
                        markdown::plain_layout(context, message, area.width, 10.0, false, false);
                    show_layout(cr, &layout, area.x, area.y, &palette.error);
                }
                FaceMedia::Pdf { texture: Ok(_) } => {
                    set_color(cr, &gdk::RGBA::new(1.0, 1.0, 1.0, 1.0));
                    cr.rectangle(area.x, area.y, area.width, area.height);
                    let _ = cr.fill();
                }
                FaceMedia::Web {
                    url,
                    snapshot,
                    fetch,
                } => {
                    let chrome_height = 26.0;
                    let _ = cr.save();
                    cr.rectangle(area.x, area.y, area.width, area.height);
                    cr.clip();

                    set_color(cr, &palette.code_bg);
                    cr.rectangle(area.x, area.y, area.width, area.height);
                    let _ = cr.fill();

                    set_color(cr, &palette.code_gutter);
                    cr.rectangle(area.x, area.y, area.width, chrome_height);
                    let _ = cr.fill();

                    set_color(cr, &palette.code_border);
                    cr.set_line_width(1.0);
                    cr.move_to(area.x, area.y + chrome_height + 0.5);
                    cr.line_to(area.right(), area.y + chrome_height + 0.5);
                    let _ = cr.stroke();

                    let url_layout =
                        markdown::one_line_layout(context, url, area.width - 24.0, 9.0, false);
                    show_layout(
                        cr,
                        &url_layout,
                        area.x + 12.0,
                        area.y + 6.0,
                        &palette.code_gutter_text,
                    );

                    let page_area = Rect::new(
                        area.x,
                        area.y + chrome_height + 1.0,
                        area.width,
                        area.height - chrome_height - 1.0,
                    );
                    let _ = cr.save();
                    cr.rectangle(page_area.x, page_area.y, page_area.width, page_area.height);
                    cr.clip();

                    match fetch {
                        WebFetchState::Ready(page) => {
                            set_color(cr, &palette.code_bg);
                            cr.rectangle(
                                page_area.x,
                                page_area.y,
                                page_area.width,
                                page_area.height,
                            );
                            let _ = cr.fill();

                            let title_layout = markdown::one_line_layout(
                                context,
                                &page.title,
                                page_area.width - 24.0,
                                12.0,
                                true,
                            );
                            show_layout(
                                cr,
                                &title_layout,
                                page_area.x + 12.0,
                                page_area.y + 10.0,
                                &palette.title,
                            );

                            if !page.text.is_empty() {
                                let body_layout = markdown::plain_layout(
                                    context,
                                    &page.text,
                                    page_area.width - 24.0,
                                    10.0,
                                    false,
                                    false,
                                );
                                show_layout(
                                    cr,
                                    &body_layout,
                                    page_area.x + 12.0,
                                    page_area.y + 34.0,
                                    &palette.text,
                                );
                            }
                        }
                        WebFetchState::Loading => {
                            let hint = format!("正在获取网页…\n{url}");
                            let layout = markdown::plain_layout(
                                context,
                                &hint,
                                page_area.width - 32.0,
                                10.5,
                                false,
                                true,
                            );
                            show_layout(
                                cr,
                                &layout,
                                page_area.x + 16.0,
                                page_area.y + page_area.height / 2.0 - 22.0,
                                &palette.dim,
                            );
                        }
                        WebFetchState::Failed(message) => {
                            if matches!(snapshot, Some(Ok(_))) {
                                set_color(cr, &gdk::RGBA::new(1.0, 1.0, 1.0, 1.0));
                                cr.rectangle(
                                    page_area.x,
                                    page_area.y,
                                    page_area.width,
                                    page_area.height,
                                );
                                let _ = cr.fill();
                            } else {
                                let hint = format!("实时抓取失败：{message}");
                                let layout = markdown::plain_layout(
                                    context,
                                    &hint,
                                    page_area.width - 32.0,
                                    10.5,
                                    false,
                                    true,
                                );
                                show_layout(
                                    cr,
                                    &layout,
                                    page_area.x + 16.0,
                                    page_area.y + 14.0,
                                    &palette.error,
                                );
                            }
                        }
                    }

                    let _ = cr.restore();

                    set_color(cr, &palette.code_border);
                    cr.set_line_width(1.0);
                    cr.rectangle(
                        area.x + 0.5,
                        area.y + 0.5,
                        area.width - 1.0,
                        area.height - 1.0,
                    );
                    let _ = cr.stroke();

                    let _ = cr.restore();
                }
                FaceMedia::Image { texture: Ok(_), .. } | FaceMedia::None => {}
            }
        }

        fn append_media(
            &self,
            snapshot: &gtk::Snapshot,
            media: &FaceMedia,
            area: Rect,
            pan_x: f64,
            pan_y: f64,
            zoom: f64,
        ) {
            match media {
                FaceMedia::Image {
                    texture: Ok(texture),
                    fit,
                } => append_texture_with_fit(snapshot, texture, *fit, area, pan_x, pan_y, zoom),
                FaceMedia::Pdf {
                    texture: Ok(texture),
                } => append_texture_with_fit(
                    snapshot,
                    texture,
                    ImageFit::Contain,
                    area,
                    pan_x,
                    pan_y,
                    zoom,
                ),
                FaceMedia::Web {
                    snapshot: Some(Ok(texture)),
                    fetch,
                    ..
                } => {
                    if matches!(fetch, WebFetchState::Failed(_)) {
                        let chrome_height = 26.0;
                        let page_area = Rect::new(
                            area.x,
                            area.y + chrome_height + 1.0,
                            area.width,
                            area.height - chrome_height - 1.0,
                        );
                        append_texture_with_fit(
                            snapshot,
                            texture,
                            ImageFit::Contain,
                            page_area,
                            pan_x,
                            pan_y,
                            zoom,
                        );
                    }
                }
                _ => {}
            }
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
        *imp.pending_connector.borrow_mut() = None;
        *imp.active_line.borrow_mut() = None;
        *imp.focused_line.borrow_mut() = None;
        *imp.code_selection.borrow_mut() = None;
        imp.textures.borrow_mut().clear();
        imp.code_cache.borrow_mut().clear();
        imp.highlight_cache.borrow_mut().clear();
        imp.undo_stack.borrow_mut().clear();
        imp.redo_stack.borrow_mut().clear();
        imp.dirty.set(false);
        imp.needs_fit.set(true);
        imp.notify_selection();
        imp.notify_history();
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

    pub fn selected_node(&self) -> Option<SelectedNode> {
        self.imp().selected_node()
    }

    pub fn set_selection_changed_handler(&self, handler: impl Fn(Option<SelectedNode>) + 'static) {
        let handler: Rc<dyn Fn(Option<SelectedNode>)> = Rc::new(handler);
        handler(self.imp().selected_node());
        *self.imp().selection_changed.borrow_mut() = Some(handler);
    }

    pub fn set_dirty_changed_handler(&self, handler: impl Fn(bool) + 'static) {
        let handler: Rc<dyn Fn(bool)> = Rc::new(handler);
        handler(self.imp().dirty.get());
        *self.imp().dirty_changed.borrow_mut() = Some(handler);
    }

    pub fn set_node_activated_handler(&self, handler: impl Fn(SelectedNode) + 'static) {
        *self.imp().node_activated.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_macro_handler(&self, handler: impl Fn(String, String) + 'static) {
        *self.imp().macro_activated.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_source_line_pick_handler(&self, handler: impl Fn(String, u32) + 'static) {
        *self.imp().source_line_pick.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_history_changed_handler(&self, handler: impl Fn() + 'static) {
        let handler: Rc<dyn Fn()> = Rc::new(handler);
        handler();
        *self.imp().history_changed.borrow_mut() = Some(handler);
    }

    pub fn set_status_handler(&self, handler: impl Fn(&str) + 'static) {
        *self.imp().status_message.borrow_mut() = Some(Rc::new(handler));
    }

    /// 用键盘打开当前选中对象的检查器；返回是否有可编辑对象。
    pub fn activate_selected(&self) -> bool {
        let Some(node) = self.imp().selected_node() else {
            return false;
        };
        let Some(handler) = self.imp().node_activated.borrow().clone() else {
            return false;
        };
        handler(node);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.imp().undo_stack.borrow().is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.imp().redo_stack.borrow().is_empty()
    }

    fn notify_status(&self, message: &str) {
        if let Some(handler) = self.imp().status_message.borrow().clone() {
            handler(message);
        }
    }

    /// 画布中心对应的场景坐标；工具栏在当前位置插入新控件。
    pub fn viewport_center(&self) -> Point {
        let width = self.width() as f64;
        let height = self.height() as f64;
        self.to_scene(width / 2.0, height / 2.0)
    }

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

    pub fn selected_face_fragment(&self) -> Option<String> {
        self.selected_face()
            .and_then(|face| xml::face_fragment(&face).ok())
    }

    pub fn copy_selected(&self) -> bool {
        let Some(fragment) = self.selected_face_fragment() else {
            return false;
        };
        self.display().clipboard().set_text(&fragment);
        true
    }

    /// 复制源码面的整段代码，或当前拖选的行；供标题栏复制按钮使用。
    pub fn copy_code_face(&self, face_id: &str) -> bool {
        let selection = self
            .imp()
            .code_selection
            .borrow()
            .clone()
            .filter(|selection| selection.face_id == face_id)
            .map(|selection| (selection.start_line, selection.end_line));
        let Some(notebook) = self.imp().notebook.borrow().clone() else {
            return false;
        };
        let Some(face) = notebook.face(face_id).cloned() else {
            return false;
        };
        let FaceKind::Code {
            path, start, end, ..
        } = &face.kind
        else {
            return false;
        };
        let Ok(slice) = self.imp().code_slice(path, *start, *end) else {
            return false;
        };
        let lines: Vec<&str> = slice.text.lines().collect();
        let first_absolute = slice.first_line;
        let last_absolute = slice.first_line + lines.len().saturating_sub(1) as u32;
        let (from, to) = selection
            .map(|(a, b)| (a.min(b), a.max(b)))
            .unwrap_or((first_absolute, last_absolute));
        let from = from.max(first_absolute);
        let to = to.min(last_absolute);
        if from > to {
            return false;
        }
        let start_index = (from - first_absolute) as usize;
        let end_index = (to - first_absolute) as usize;
        if start_index >= lines.len() || end_index >= lines.len() {
            return false;
        }
        let mut text = lines[start_index..=end_index].join("\n");
        text.push('\n');
        self.display().clipboard().set_text(&text);
        let count = end_index - start_index + 1;
        self.notify_status(&format!("已复制 {count} 行源码"));
        true
    }

    /// 优先复制源码拖选，否则复制当前选中的面 XML。
    pub fn copy_code_selection(&self) -> Option<usize> {
        let selection = self.imp().code_selection.borrow().clone()?;
        let from = selection.start_line.min(selection.end_line);
        let to = selection.start_line.max(selection.end_line);
        let notebook = self.imp().notebook.borrow().clone()?;
        let face = notebook.face(&selection.face_id)?;
        let FaceKind::Code {
            path, start, end, ..
        } = &face.kind
        else {
            return None;
        };
        let slice = self.imp().code_slice(path, *start, *end).ok()?;
        let lines: Vec<&str> = slice.text.lines().collect();
        let first = slice.first_line;
        let last = slice.first_line + lines.len().saturating_sub(1) as u32;
        let from = from.max(first);
        let to = to.min(last);
        if from > to {
            return None;
        }
        let start_index = (from - first) as usize;
        let end_index = (to - first) as usize;
        if start_index >= lines.len() || end_index >= lines.len() {
            return None;
        }
        let mut text = lines[start_index..=end_index].join("\n");
        text.push('\n');
        self.display().clipboard().set_text(&text);
        Some(end_index - start_index + 1)
    }

    pub fn delete_selected(&self) -> bool {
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

    pub fn duplicate_selected(&self) -> Option<String> {
        let face = self.selected_face()?;
        let notebook = self.imp().notebook.borrow().clone()?;
        let id = unique_id(&notebook, "f");

        self.push_undo_checkpoint();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            let mut copy = face;
            copy.id = id.clone();
            copy.rect.x += 24.0;
            copy.rect.y += 24.0;
            notebook.faces.push(copy);
        }

        self.imp().highlight_cache.borrow_mut().clear();
        self.set_selected(Some(SceneSelection::Face(id.clone())));
        self.imp().mark_dirty();
        self.queue_draw();
        Some(id)
    }

    /// 解析 XML 片段并在视口中心粘贴，返回粘贴的面数。
    pub fn paste_fragment(&self, fragment: &str) -> Result<usize, String> {
        let faces = xml::parse_face_fragment(fragment).map_err(|error| error.to_string())?;
        let center = self.viewport_center();
        let notebook_probe = self.imp().notebook.borrow().clone();
        if notebook_probe.is_none() {
            return Err("还没有打开的笔记本".to_string());
        }

        self.push_undo_checkpoint();
        let mut first_id = None;
        let pasted = faces.len();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            for (index, mut face) in faces.into_iter().enumerate() {
                let id = unique_id(notebook, "f");
                face.id = id.clone();
                face.rect.x = center.x - face.rect.width / 2.0 + (index as f64 + 1.0) * 28.0;
                face.rect.y = center.y - face.rect.height / 2.0 + (index as f64 + 1.0) * 28.0;
                notebook.faces.push(face);
                if first_id.is_none() {
                    first_id = Some(id);
                }
            }
        }

        if let Some(id) = first_id {
            self.imp().highlight_cache.borrow_mut().clear();
            self.set_selected(Some(SceneSelection::Face(id)));
            self.imp().mark_dirty();
            self.queue_draw();
            self.notify_status(&format!("已粘贴 {pasted} 个面"));
        }
        Ok(pasted)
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

    pub fn clear_selection(&self) -> bool {
        let had_selection = self.imp().selected.borrow().is_some()
            || self.imp().pending_connector.borrow().is_some()
            || self.imp().focused_line.borrow().is_some()
            || self.imp().code_selection.borrow().is_some();
        *self.imp().pending_connector.borrow_mut() = None;
        *self.imp().active_line.borrow_mut() = None;
        *self.imp().focused_line.borrow_mut() = None;
        *self.imp().code_selection.borrow_mut() = None;
        self.set_selected(None);
        had_selection
    }

    pub fn zoom_percent(&self) -> f64 {
        self.imp().zoom.get() * 100.0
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

    /// 在当前状态进入一次可撤销的编辑操作前调用。
    pub fn push_undo_checkpoint(&self) {
        let imp = self.imp();
        let Some(notebook) = imp.notebook.borrow().clone() else {
            return;
        };

        {
            let mut undo = imp.undo_stack.borrow_mut();
            undo.push(notebook);
            if undo.len() > 60 {
                undo.remove(0);
            }
            imp.redo_stack.borrow_mut().clear();
        }
        imp.notify_history();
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
        *imp.pending_connector.borrow_mut() = None;
        *imp.active_line.borrow_mut() = None;
        *imp.focused_line.borrow_mut() = None;
        *imp.code_selection.borrow_mut() = None;
        imp.textures.borrow_mut().clear();
        imp.code_cache.borrow_mut().clear();
        imp.highlight_cache.borrow_mut().clear();
        imp.mark_dirty();
        imp.notify_selection();
        imp.notify_history();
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
        let target_y = face.rect.y + 60.0 + 4.0 + (index + 0.5) * row_height;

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

    fn jump_to_source_link(&self, link: &SourceLinkInfo) {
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

    fn jump_to_line_ref(&self, info: &LineRefInfo) {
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
        click.connect_pressed(move |controller, presses, x, y| {
            this.handle_click(presses, x, y, controller.current_event_state());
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

    fn set_selected(&self, selection: Option<SceneSelection>) {
        let imp = self.imp();
        let changed = {
            let current = imp.selected.borrow();
            current.as_ref() != selection.as_ref()
        };
        if changed {
            *imp.selected.borrow_mut() = selection;
            imp.notify_selection();
            self.queue_draw();
        }
    }

    fn handle_click(&self, presses: i32, x: f64, y: f64, state: gdk::ModifierType) {
        self.grab_focus();
        if self.imp().space_pressed.get() {
            return;
        }

        let point = self.to_scene(x, y);
        let control = state.contains(gdk::ModifierType::CONTROL_MASK);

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

        if let Some((title, command)) = self.imp().macro_at(point) {
            let face_id = self.face_at(point);
            if let Some(face_id) = face_id {
                self.set_selected(Some(SceneSelection::Face(face_id)));
            }
            if command.trim().is_empty() {
                self.notify_status("宏未启用或命令为空；双击标题在检查器中配置");
            } else if let Some(handler) = self.imp().macro_activated.borrow().clone() {
                handler(title, command);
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

    fn finish_connector(&self, source: &PendingConnector, to: &str, to_anchor: Option<u32>) {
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
                if point.y <= face.rect.y + 52.0 {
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

    fn resize_handle_at(&self, point: Point) -> Option<(String, Rect)> {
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
                if point.y <= face.rect.y + 52.0 {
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
    dark: bool,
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
    code_bg: gdk::RGBA,
    code_gutter: gdk::RGBA,
    code_gutter_text: gdk::RGBA,
    code_border: gdk::RGBA,
    error: gdk::RGBA,
    label_background: gdk::RGBA,
    hud_background: gdk::RGBA,
}

impl Palette {
    fn current() -> Self {
        if adw::StyleManager::default().is_dark() {
            Self {
                dark: true,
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
                code_bg: gdk::RGBA::new(0.105, 0.108, 0.122, 1.0),
                code_gutter: gdk::RGBA::new(0.088, 0.09, 0.103, 1.0),
                code_gutter_text: gdk::RGBA::new(1.0, 1.0, 1.0, 0.32),
                code_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.07),
                error: gdk::RGBA::new(0.95, 0.55, 0.5, 1.0),
                label_background: gdk::RGBA::new(0.12, 0.12, 0.13, 0.94),
                hud_background: gdk::RGBA::new(0.08, 0.08, 0.09, 0.82),
            }
        } else {
            Self {
                dark: false,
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
                code_bg: gdk::RGBA::new(0.975, 0.976, 0.982, 1.0),
                code_gutter: gdk::RGBA::new(0.945, 0.948, 0.958, 1.0),
                code_gutter_text: gdk::RGBA::new(0.0, 0.0, 0.0, 0.34),
                code_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.07),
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
    selected: Option<&SceneSelection>,
) {
    for frame in &notebook.frames {
        if !rects_intersect(frame.rect, visible) {
            continue;
        }
        let is_selected = matches!(
            selected,
            Some(SceneSelection::Frame(id)) if id == &frame.id
        );

        let _ = cr.save();
        rounded_rect(cr, frame.rect, 14.0);
        set_color(
            cr,
            &if is_selected {
                with_alpha(&palette.accent, 0.09)
            } else {
                palette.frame_fill
            },
        );
        let _ = cr.fill_preserve();
        set_color(
            cr,
            if is_selected {
                &palette.accent
            } else {
                &palette.frame_border
            },
        );
        cr.set_line_width(if is_selected { 2.5 } else { 1.5 });
        cr.set_dash(&[8.0, 5.0], 0.0);
        let _ = cr.stroke();
        let _ = cr.restore();

        let title = if frame.members.is_empty() {
            frame.title.clone()
        } else {
            format!("{} · 吸收 {} 个节点", frame.title, frame.members.len())
        };
        let layout =
            markdown::one_line_layout(context, &title, frame.rect.width - 28.0, 10.5, true);
        show_layout(
            cr,
            &layout,
            frame.rect.x + 14.0,
            frame.rect.y + 10.0,
            if is_selected {
                &palette.accent
            } else {
                &palette.frame_text
            },
        );
    }
}

fn draw_connectors(
    cr: &cairo::Context,
    notebook: &Notebook,
    context: &pango::Context,
    palette: &Palette,
    visible: Rect,
    detailed: bool,
    selected: Option<&SceneSelection>,
) {
    for connector in &notebook.connectors {
        let Some(from_rect) = notebook.node_rect(&connector.from.face) else {
            continue;
        };
        let Some(to_rect) = notebook.node_rect(&connector.to.face) else {
            continue;
        };

        let start = border_point(from_rect, to_rect.center());
        let end = border_point(to_rect, from_rect.center());
        let label = detailed.then_some(connector.label.as_deref()).flatten();
        let bounds = line_bounds(start, end, if label.is_some() { 180.0 } else { 32.0 });
        if !rects_intersect(bounds, visible) {
            continue;
        }
        let is_selected = matches!(
            selected,
            Some(SceneSelection::Connector(id)) if id == &connector.id
        );

        let _ = cr.save();
        if is_selected {
            set_color(cr, &with_alpha(&palette.accent, 0.24));
            cr.set_line_width(7.0);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(start.x, start.y);
            cr.line_to(end.x, end.y);
            let _ = cr.stroke();
        }

        set_color(cr, &palette.accent);
        cr.set_line_width(if is_selected { 3.0 } else { 2.2 });
        cr.set_line_cap(cairo::LineCap::Round);
        if connector.kind.is_dashed() {
            cr.set_dash(&[10.0, 7.0], 0.0);
        } else {
            cr.set_dash(&[], 0.0);
        }
        cr.move_to(start.x, start.y);
        cr.line_to(end.x, end.y);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);

        if connector.kind.has_arrow() {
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

        if let Some(label) = label {
            let layout = markdown::one_line_layout(context, label, 260.0, 9.5, false);
            let (pixel_width, pixel_height) = layout.pixel_size();
            let width = pixel_width as f64;
            let height = pixel_height as f64;
            let midpoint = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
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
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

fn expand_rect(rect: Rect, margin: f64) -> Rect {
    Rect::new(
        rect.x - margin,
        rect.y - margin,
        rect.width + margin * 2.0,
        rect.height + margin * 2.0,
    )
}

fn line_bounds(start: Point, end: Point, margin: f64) -> Rect {
    let x = start.x.min(end.x) - margin;
    let y = start.y.min(end.y) - margin;
    let width = (start.x - end.x).abs() + margin * 2.0;
    let height = (start.y - end.y).abs() + margin * 2.0;
    Rect::new(x, y, width, height)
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
        FaceKind::Code {
            start,
            end,
            language,
            ..
        } => {
            let language = language.as_deref().unwrap_or("自动检测");
            match (start, end) {
                (Some(start), Some(end)) => format!("源码 · {language} · L{start}–{end}"),
                (Some(start), None) => format!("源码 · {language} · 从第 {start} 行"),
                _ => format!("源码 · {language}"),
            }
        }
        FaceKind::Image { .. } => "图片".to_string(),
        FaceKind::Pdf { page, .. } => format!("PDF · 第 {page} 页"),
        FaceKind::Web { .. } => "网页 · 直连抓取".to_string(),
        FaceKind::Macro { enabled, .. } => {
            if *enabled {
                "宏 · 命令按钮".to_string()
            } else {
                "宏 · 未启用".to_string()
            }
        }
    }
}

fn line_refs_for_face(notebook: &Notebook, face_id: &str) -> HashMap<u32, LineRefInfo> {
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

fn source_links_for_face(notebook: &Notebook, face_id: &str) -> Vec<SourceLinkInfo> {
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

fn jump_button_rect(face: &Face) -> Rect {
    Rect::new(face.rect.right() - 38.0, face.rect.y + 15.0, 24.0, 24.0)
}

fn code_copy_button_rect(face: &Face) -> Rect {
    Rect::new(face.rect.right() - 38.0, face.rect.y + 15.0, 24.0, 24.0)
}

fn code_body_rect(face: &Face) -> Rect {
    Rect::new(
        face.rect.x + 16.0,
        face.rect.y + 60.0,
        face.rect.width - 32.0,
        face.rect.height - 76.0,
    )
}

fn macro_button_rect(face: &Face) -> Rect {
    code_body_rect(face)
}

fn code_gutter_width(
    context: &pango::Context,
    font: &pango::FontDescription,
    slice: &CodeSlice,
    line_numbers: LineNumberMode,
) -> Option<f64> {
    let line_count = slice.text.lines().count().max(1);
    let last_number = match line_numbers {
        LineNumberMode::Absolute => slice.first_line as usize + line_count.saturating_sub(1),
        LineNumberMode::Relative => line_count,
    };
    let digits = last_number.max(1).to_string().len().max(3);
    let layout = mono_layout(context, "0", font);
    let digit_width = layout.pixel_size().0 as f64;
    (digit_width > 0.0).then(|| (digit_width * digits as f64 + 20.0).clamp(46.0, 110.0))
}

fn connector_geometry(notebook: &Notebook, connector: &Connector) -> Option<(Point, Point)> {
    let from = notebook.node_rect(&connector.from.face)?;
    let to = notebook.node_rect(&connector.to.face)?;
    Some((
        border_point(from, to.center()),
        border_point(to, from.center()),
    ))
}

fn distance_to_segment(point: Point, start: Point, end: Point) -> f64 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= f64::EPSILON {
        return ((point.x - start.x).powi(2) + (point.y - start.y).powi(2)).sqrt();
    }
    let t =
        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0);
    let nearest_x = start.x + t * dx;
    let nearest_y = start.y + t * dy;
    ((point.x - nearest_x).powi(2) + (point.y - nearest_y).powi(2)).sqrt()
}

/// 吸收动作发生时，对区域成员做一次网格平铺；这是单次布局，不是持续自动排版。
fn tile_frame_members(notebook: &mut Notebook, frame_id: &str) {
    let Some(index) = notebook
        .frames
        .iter()
        .position(|frame| frame.id == frame_id)
    else {
        return;
    };
    let members = notebook.frames[index].members.clone();
    let Some(count) = std::num::NonZeroUsize::new(members.len()) else {
        return;
    };
    let columns = (count.get() as f64).sqrt().ceil() as usize;
    let rows = count.get().div_ceil(columns);

    let sizes: Vec<(String, f64, f64)> = members
        .iter()
        .filter_map(|member| {
            notebook
                .face(member)
                .map(|face| (face.id.clone(), face.rect.width, face.rect.height))
        })
        .collect();
    if sizes.is_empty() {
        return;
    }

    let gap = 28.0;
    let padding = 28.0;
    let header = 48.0;
    let cell_width = sizes.iter().map(|(_, width, _)| *width).fold(0.0, f64::max);
    let cell_height = sizes
        .iter()
        .map(|(_, _, height)| *height)
        .fold(0.0, f64::max);
    let grid_width = columns as f64 * cell_width + (columns.saturating_sub(1)) as f64 * gap;
    let grid_height = rows as f64 * cell_height + (rows.saturating_sub(1)) as f64 * gap;

    {
        let frame = &mut notebook.frames[index];
        frame.rect.width = frame.rect.width.max(grid_width + padding * 2.0);
        frame.rect.height = frame.rect.height.max(grid_height + header + padding * 2.0);
    }
    let frame = &notebook.frames[index];
    let origin_x = frame.rect.x + ((frame.rect.width - grid_width) / 2.0).max(padding);
    let origin_y =
        frame.rect.y + header + ((frame.rect.height - header - grid_height) / 2.0).max(padding);

    for (position, (member, width, height)) in sizes.iter().enumerate() {
        let column = position % columns;
        let row = position / columns;
        if let Some(face) = notebook.face_mut(member) {
            face.rect.x =
                origin_x + column as f64 * (cell_width + gap) + (cell_width - width) / 2.0;
            face.rect.y =
                origin_y + row as f64 * (cell_height + gap) + (cell_height - height) / 2.0;
        }
    }
}

fn unique_id(notebook: &Notebook, prefix: &str) -> String {
    let mut index = 1u32;
    loop {
        let candidate = format!("{prefix}_{index}");
        let taken = notebook.face(&candidate).is_some()
            || notebook.frames.iter().any(|frame| frame.id == candidate)
            || notebook
                .connectors
                .iter()
                .any(|connector| connector.id == candidate);
        if !taken {
            return candidate;
        }
        index += 1;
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

fn draw_source_link_button(
    cr: &cairo::Context,
    context: &pango::Context,
    face: &Face,
    palette: &Palette,
) {
    let rect = jump_button_rect(face);
    let _ = cr.save();
    rounded_rect(cr, rect, 7.0);
    set_color(cr, &with_alpha(&palette.accent, 0.16));
    let _ = cr.fill_preserve();
    set_color(cr, &with_alpha(&palette.accent, 0.55));
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let layout = markdown::one_line_layout(context, "↗", rect.width - 4.0, 11.0, true);
    let (width, height) = layout.pixel_size();
    show_layout(
        cr,
        &layout,
        rect.x + (rect.width - width as f64) / 2.0,
        rect.y + (rect.height - height as f64) / 2.0,
        &palette.accent,
    );
    let _ = cr.restore();
}

fn draw_copy_button(
    cr: &cairo::Context,
    _context: &pango::Context,
    face: &Face,
    palette: &Palette,
) {
    let rect = code_copy_button_rect(face);
    let _ = cr.save();
    rounded_rect(cr, rect, 7.0);
    set_color(cr, &with_alpha(&palette.accent, 0.16));
    let _ = cr.fill_preserve();
    set_color(cr, &with_alpha(&palette.accent, 0.55));
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    // 两个错位小方框表示“复制”。
    let back = Rect::new(rect.x + 6.0, rect.y + 5.0, 8.0, 9.0);
    let front = Rect::new(rect.x + 9.0, rect.y + 8.0, 8.0, 9.0);
    set_color(cr, &palette.accent);
    cr.set_line_width(1.3);
    rounded_rect(cr, back, 1.5);
    let _ = cr.stroke();
    rounded_rect(cr, front, 1.5);
    set_color(cr, &palette.card);
    let _ = cr.fill_preserve();
    set_color(cr, &palette.accent);
    let _ = cr.stroke();
    let _ = cr.restore();
}

fn draw_macro_button(
    cr: &cairo::Context,
    context: &pango::Context,
    face: &Face,
    enabled: bool,
    command: &str,
    area: Rect,
    palette: &Palette,
) {
    let button = macro_button_rect(face);
    if button.width <= 2.0 || button.height <= 2.0 {
        return;
    }
    let _ = cr.save();
    cr.rectangle(area.x, area.y, area.width, area.height);
    cr.clip();

    rounded_rect(cr, button, 10.0);
    set_color(
        cr,
        &if enabled {
            with_alpha(&palette.accent, 0.13)
        } else {
            with_alpha(&palette.dim, 0.05)
        },
    );
    let _ = cr.fill_preserve();
    set_color(
        cr,
        &if enabled {
            with_alpha(&palette.accent, 0.55)
        } else {
            with_alpha(&palette.code_border, 1.0)
        },
    );
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    let label = if !enabled {
        "宏未启用 · 在检查器中打开开关"
    } else if command.trim().is_empty() {
        "宏已启用 · 尚未填写命令"
    } else {
        "▶ 运行宏"
    };
    let label_layout =
        markdown::plain_layout(context, label, button.width - 32.0, 13.0, true, true);
    let (label_width, label_height) = label_layout.pixel_size();
    let command_line = command.lines().next().unwrap_or_default().trim();
    let hint = if enabled && !command_line.is_empty() {
        command_line
    } else {
        "执行前会显示完整命令并要求确认"
    };
    let hint_layout = markdown::one_line_layout(context, hint, button.width - 32.0, 9.5, false);
    let hint_height = hint_layout.pixel_size().1 as f64;

    let total_height = label_height as f64 + 10.0 + hint_height;
    let top = button.y + (button.height - total_height).max(8.0) / 2.0;
    show_layout(
        cr,
        &label_layout,
        button.x + 16.0,
        top,
        if enabled {
            &palette.accent
        } else {
            &palette.dim
        },
    );
    let _ = label_width;
    show_layout(
        cr,
        &hint_layout,
        button.x + 16.0,
        top + label_height as f64 + 10.0,
        &palette.dim,
    );
    let _ = cr.restore();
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

fn mono_layout(
    context: &pango::Context,
    text: &str,
    font: &pango::FontDescription,
) -> pango::Layout {
    let layout = pango::Layout::new(context);
    layout.set_text(text);
    layout.set_font_description(Some(font));
    layout.set_single_paragraph_mode(true);
    layout
}

fn styled_line_layout(
    context: &pango::Context,
    line: &source::StyledLine,
    font: &pango::FontDescription,
) -> pango::Layout {
    let mut text = String::new();
    let attrs = pango::AttrList::new();

    for segment in &line.segments {
        let start = text.len();
        text.push_str(&segment.text);
        let end = text.len();
        if end <= start {
            continue;
        }
        let mut attr: pango::Attribute = pango::AttrColor::new_foreground(
            segment.red as u16 * 257,
            segment.green as u16 * 257,
            segment.blue as u16 * 257,
        )
        .into();
        attr.set_start_index(start as u32);
        attr.set_end_index(end as u32);
        attrs.insert(attr);
    }

    let layout = pango::Layout::new(context);
    layout.set_text(&text);
    layout.set_font_description(Some(font));
    layout.set_attributes(Some(&attrs));
    layout.set_single_paragraph_mode(true);
    layout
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

fn with_alpha(color: &gdk::RGBA, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        alpha * color.alpha(),
    )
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
