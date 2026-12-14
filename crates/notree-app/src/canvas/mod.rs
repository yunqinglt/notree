//! 自绘无限画布：场景渲染、平移缩放、面的选择与拖动。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use libadwaita as adw;
use notree_core::{Connector, Face, Notebook, Rect};

use self::drag::DragState;
use self::media::WebFetchState;
use crate::source;

mod clipboard;
mod code;
mod drag;
mod edit;
mod geometry;
mod interaction;
mod media;
mod relationships;
mod render;
mod scene;
mod status;
mod text;
mod viewport;

pub use self::status::MacroRequest;

type SelectionHandler = Rc<dyn Fn(Option<SelectedNode>)>;
type DirtyHandler = Rc<dyn Fn(bool)>;
type ActivateHandler = Rc<dyn Fn(SelectedNode)>;
type StatusHandler = Rc<dyn Fn(&str)>;
type MacroHandler = Rc<dyn Fn(MacroRequest)>;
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

#[derive(Clone)]
struct CodeTextSelection {
    face_id: String,
    start_line: u32,
    end_line: u32,
}

#[derive(Clone)]
struct CodeSlice {
    first_line: u32,
    last_line: u32,
    text: String,
}

#[derive(Clone)]
struct PendingConnector {
    from: String,
    anchor: Option<u32>,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct NotreeCanvas {
        pub(super) notebook: RefCell<Option<Notebook>>,
        pub(super) workspace_root: RefCell<Option<PathBuf>>,
        pub(super) pan_x: Cell<f64>,
        pub(super) pan_y: Cell<f64>,
        pub(super) zoom: Cell<f64>,
        pub(super) selected: RefCell<Option<SceneSelection>>,
        pub(super) marquee_selected: RefCell<Vec<String>>,
        pub(super) marquee_rect: RefCell<Option<Rect>>,
        pub(super) drag: RefCell<Option<DragState>>,
        pub(super) pointer: Cell<(f64, f64)>,
        pub(super) pointer_valid: Cell<bool>,
        pub(super) needs_fit: Cell<bool>,
        pub(super) dirty: Cell<bool>,
        pub(super) textures: RefCell<HashMap<String, gdk::Texture>>,
        pub(super) web_pages: RefCell<HashMap<String, WebFetchState>>,
        pub(super) code_cache: RefCell<HashMap<String, CodeSlice>>,
        pub(super) highlight_cache: RefCell<HashMap<String, Rc<Vec<source::StyledLine>>>>,
        pub(super) code_selection: RefCell<Option<CodeTextSelection>>,
        pub(super) selection_changed: RefCell<Option<SelectionHandler>>,
        pub(super) dirty_changed: RefCell<Option<DirtyHandler>>,
        pub(super) node_activated: RefCell<Option<ActivateHandler>>,
        pub(super) macro_activated: RefCell<Option<MacroHandler>>,
        pub(super) face_states: RefCell<HashMap<String, Rc<Cell<status::FaceStatus>>>>,
        pub(super) source_line_pick: RefCell<Option<LinePickHandler>>,
        pub(super) history_changed: RefCell<Option<HistoryHandler>>,
        pub(super) status_message: RefCell<Option<StatusHandler>>,
        pub(super) pending_connector: RefCell<Option<PendingConnector>>,
        pub(super) active_line: RefCell<Option<(String, u32)>>,
        pub(super) focused_line: RefCell<Option<(String, u32)>>,
        pub(super) space_pressed: Cell<bool>,
        pub(super) undo_stack: RefCell<Vec<Notebook>>,
        pub(super) redo_stack: RefCell<Vec<Notebook>>,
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
            if let Some((_, title, command)) = self.macro_at(point) {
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
        pub(super) fn selected_face(&self) -> Option<Face> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(SceneSelection::Face(id)), Some(notebook)) => notebook.face(id).cloned(),
                _ => None,
            }
        }

        pub(super) fn selected_frame(&self) -> Option<notree_core::Frame> {
            let selected = self.selected.borrow();
            let notebook = self.notebook.borrow();
            match (selected.as_ref(), notebook.as_ref()) {
                (Some(SceneSelection::Frame(id)), Some(notebook)) => notebook.frame(id).cloned(),
                _ => None,
            }
        }

        pub(super) fn selected_connector(&self) -> Option<Connector> {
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

        pub(super) fn selected_node(&self) -> Option<SelectedNode> {
            if let Some(face) = self.selected_face() {
                return Some(SelectedNode::Face(face));
            }
            if let Some(frame) = self.selected_frame() {
                return Some(SelectedNode::Frame(frame));
            }
            self.selected_connector().map(SelectedNode::Connector)
        }

        pub(super) fn notify_selection(&self) {
            let node = self.selected_node();
            if let Some(handler) = self.selection_changed.borrow().clone() {
                handler(node);
            }
        }

        pub(super) fn notify_history(&self) {
            if let Some(handler) = self.history_changed.borrow().clone() {
                handler();
            }
        }

        pub(super) fn mark_dirty(&self) {
            if !self.dirty.replace(true)
                && let Some(handler) = self.dirty_changed.borrow().clone()
            {
                handler(true);
            }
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
        *imp.marquee_selected.borrow_mut() = Vec::new();
        *imp.marquee_rect.borrow_mut() = None;
        *imp.drag.borrow_mut() = None;
        *imp.pending_connector.borrow_mut() = None;
        *imp.active_line.borrow_mut() = None;
        *imp.focused_line.borrow_mut() = None;
        *imp.code_selection.borrow_mut() = None;
        imp.textures.borrow_mut().clear();
        imp.face_states.borrow_mut().clear();
        imp.web_pages.borrow_mut().clear();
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

    pub fn set_macro_handler(&self, handler: impl Fn(MacroRequest) + 'static) {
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

    pub fn clear_selection(&self) -> bool {
        let had_selection = self.imp().selected.borrow().is_some()
            || !self.imp().marquee_selected.borrow().is_empty()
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

    fn set_selected(&self, selection: Option<SceneSelection>) {
        let imp = self.imp();
        let had_marquee = {
            let mut marquee = imp.marquee_selected.borrow_mut();
            let had = !marquee.is_empty();
            marquee.clear();
            had
        };
        *imp.marquee_rect.borrow_mut() = None;
        let changed = {
            let current = imp.selected.borrow();
            current.as_ref() != selection.as_ref()
        };
        if changed {
            *imp.selected.borrow_mut() = selection;
            imp.notify_selection();
            self.queue_draw();
        } else if had_marquee {
            self.queue_draw();
        }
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
            imp.face_states.borrow_mut().retain(|id, _| {
                current
                    .face(id)
                    .zip(snapshot.face(id))
                    .is_some_and(|(before, after)| before.kind == after.kind)
            });
            if from_undo {
                imp.redo_stack.borrow_mut().push(current);
            } else {
                imp.undo_stack.borrow_mut().push(current);
            }
        }

        *imp.notebook.borrow_mut() = Some(snapshot);
        *imp.selected.borrow_mut() = None;
        *imp.marquee_selected.borrow_mut() = Vec::new();
        *imp.marquee_rect.borrow_mut() = None;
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

    fn setup_theme(&self) {
        let weak = self.downgrade();
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(canvas) = weak.upgrade() {
                canvas.queue_draw();
            }
        });
    }
}

impl Default for NotreeCanvas {
    fn default() -> Self {
        Self::new()
    }
}
