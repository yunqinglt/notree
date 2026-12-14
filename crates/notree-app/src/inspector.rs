//! 浮层检查器：编辑面、区域与连线。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::Orientation;
use gtk::prelude::*;
use notree_core::{ConnectorKind, Face, FaceKind, Frame};

use crate::canvas::{NotreeCanvas, SceneSelection, SelectedNode};
use crate::source;

pub struct Inspector {
    widget: gtk::Box,
    canvas: NotreeCanvas,
    heading: gtk::Label,
    title_label: gtk::Label,
    title_entry: gtk::Entry,
    language_row: gtk::Box,
    language_dropdown: gtk::DropDown,
    relative_row: gtk::Box,
    relative_switch: gtk::Switch,
    web_row: gtk::Box,
    web_url_entry: gtk::Entry,
    macro_row: gtk::Box,
    macro_switch: gtk::Switch,
    connector_row: gtk::Box,
    connector_kind: gtk::DropDown,
    connector_label: gtk::Entry,
    members_row: gtk::Box,
    members_box: gtk::Box,
    body_view: gtk::TextView,
    body_scroller: gtk::ScrolledWindow,
    body_label: gtk::Label,
    kind_label: gtk::Label,
    info_label: gtk::Label,
    current: Rc<RefCell<Option<SceneSelection>>>,
    members_state: Rc<RefCell<Vec<String>>>,
    languages: Rc<Vec<String>>,
    is_note: Rc<Cell<bool>>,
    is_code: Rc<Cell<bool>>,
    is_web: Rc<Cell<bool>>,
    is_macro: Rc<Cell<bool>>,
    is_frame: Rc<Cell<bool>>,
    is_connector: Rc<Cell<bool>>,
    populating: Rc<Cell<bool>>,
}

impl Inspector {
    pub fn new(canvas: &NotreeCanvas) -> Self {
        let widget = gtk::Box::new(Orientation::Vertical, 0);
        widget.add_css_class("canvas-inspector");
        widget.set_halign(gtk::Align::End);
        widget.set_valign(gtk::Align::Start);
        widget.set_margin_top(12);
        widget.set_margin_end(12);
        widget.set_size_request(420, -1);
        widget.set_visible(false);

        let content = gtk::Box::new(Orientation::Vertical, 10);
        content.set_margin_top(14);
        content.set_margin_bottom(14);
        content.set_margin_start(14);
        content.set_margin_end(14);
        widget.append(&content);

        let header = gtk::Box::new(Orientation::Horizontal, 8);
        let heading = gtk::Label::new(Some("编辑面"));
        heading.set_xalign(0.0);
        heading.add_css_class("heading");
        header.append(&heading);

        let spacer = gtk::Box::new(Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        header.append(&spacer);

        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.set_tooltip_text(Some("关闭检查器"));
        close.add_css_class("flat");
        header.append(&close);
        content.append(&header);

        let kind_label = gtk::Label::new(None);
        kind_label.set_xalign(0.0);
        kind_label.set_wrap(true);
        kind_label.add_css_class("dim-label");
        content.append(&kind_label);

        let title_label = gtk::Label::new(Some("标题"));
        title_label.set_xalign(0.0);
        title_label.add_css_class("dim-label");
        content.append(&title_label);

        let title_entry = gtk::Entry::new();
        title_entry.set_placeholder_text(Some("标题（可被其他节点引用）"));
        title_entry.set_hexpand(true);
        content.append(&title_entry);

        // 源码语言：0 = 自动检测，其余与 syntect 的语法名称一一对应。
        let language_row = gtk::Box::new(Orientation::Vertical, 4);
        let language_label = gtk::Label::new(Some("编程语言"));
        language_label.set_xalign(0.0);
        language_label.add_css_class("dim-label");
        language_row.append(&language_label);

        let languages: Vec<String> = source::syntax_names();
        let mut options: Vec<String> = Vec::with_capacity(languages.len() + 1);
        options.push("自动检测（按扩展名）".to_string());
        options.extend(languages.iter().cloned());
        let option_refs: Vec<&str> = options.iter().map(String::as_str).collect();
        let language_dropdown = gtk::DropDown::from_strings(&option_refs);
        language_dropdown.set_enable_search(true);
        language_dropdown.set_hexpand(true);
        language_dropdown.set_tooltip_text(Some("选择语法高亮语言；自动检测按文件扩展名匹配"));
        language_row.append(&language_dropdown);
        content.append(&language_row);

        let relative_row = gtk::Box::new(Orientation::Horizontal, 8);
        let relative_switch = gtk::Switch::new();
        relative_switch.set_valign(gtk::Align::Center);
        let relative_label = gtk::Label::new(Some("相对行号（从区间首行显示 1）"));
        relative_label.set_xalign(0.0);
        relative_label.add_css_class("dim-label");
        relative_row.append(&relative_switch);
        relative_row.append(&relative_label);
        content.append(&relative_row);

        // 宏：开关未启用时命令编辑器不可输入。
        let macro_row = gtk::Box::new(Orientation::Horizontal, 8);
        let macro_switch = gtk::Switch::new();
        macro_switch.set_valign(gtk::Align::Center);
        let macro_label = gtk::Label::new(Some("启用命令执行"));
        macro_label.set_xalign(0.0);
        macro_label.add_css_class("dim-label");
        macro_row.append(&macro_switch);
        macro_row.append(&macro_label);
        content.append(&macro_row);

        let web_row = gtk::Box::new(Orientation::Vertical, 4);
        let web_label = gtk::Label::new(Some("网页地址"));
        web_label.set_xalign(0.0);
        web_label.add_css_class("dim-label");
        web_row.append(&web_label);

        let web_url_entry = gtk::Entry::new();
        web_url_entry.set_placeholder_text(Some("https://…"));
        web_url_entry.set_hexpand(true);
        web_row.append(&web_url_entry);
        content.append(&web_row);

        let body_label = gtk::Label::new(Some("Markdown 正文"));
        body_label.set_xalign(0.0);
        body_label.add_css_class("dim-label");
        content.append(&body_label);

        let body_view = gtk::TextView::new();
        body_view.set_wrap_mode(gtk::WrapMode::WordChar);
        body_view.set_monospace(true);
        body_view.set_left_margin(10);
        body_view.set_right_margin(10);
        body_view.set_top_margin(8);
        body_view.set_bottom_margin(8);
        body_view.set_accepts_tab(false);

        let body_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .min_content_height(220)
            .child(&body_view)
            .build();
        body_scroller.add_css_class("frame");
        content.append(&body_scroller);

        let members_row = gtk::Box::new(Orientation::Vertical, 4);
        let members_label = gtk::Label::new(Some("吸收节点"));
        members_label.set_xalign(0.0);
        members_label.add_css_class("dim-label");
        members_row.append(&members_label);
        let members_box = gtk::Box::new(Orientation::Vertical, 2);
        let members_scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .min_content_height(100)
            .max_content_height(220)
            .propagate_natural_height(true)
            .child(&members_box)
            .build();
        members_scroller.add_css_class("frame");
        members_row.append(&members_scroller);
        content.append(&members_row);

        let connector_row = gtk::Box::new(Orientation::Vertical, 6);
        let connector_kind_label = gtk::Label::new(Some("线条样式"));
        connector_kind_label.set_xalign(0.0);
        connector_kind_label.add_css_class("dim-label");
        connector_row.append(&connector_kind_label);
        let connector_kind = gtk::DropDown::from_strings(&["箭头", "直线", "虚线箭头", "虚线"]);
        connector_kind.set_hexpand(true);
        connector_row.append(&connector_kind);
        let connector_label_label = gtk::Label::new(Some("线条文本"));
        connector_label_label.set_xalign(0.0);
        connector_label_label.add_css_class("dim-label");
        connector_row.append(&connector_label_label);
        let connector_label = gtk::Entry::new();
        connector_label.set_placeholder_text(Some("为这条连线添加说明"));
        connector_row.append(&connector_label);
        content.append(&connector_row);

        let info_label = gtk::Label::new(None);
        info_label.set_xalign(0.0);
        info_label.set_wrap(true);
        info_label.add_css_class("dim-label");
        content.append(&info_label);

        let tip = gtk::Label::new(Some("改动会立即写回画布；Ctrl+S 保存到磁盘"));
        tip.set_xalign(0.0);
        tip.set_wrap(true);
        tip.add_css_class("dim-label");
        content.append(&tip);

        let current = Rc::new(RefCell::new(None::<SceneSelection>));
        let members_state = Rc::new(RefCell::new(Vec::<String>::new()));
        let languages = Rc::new(languages);
        let is_note = Rc::new(Cell::new(false));
        let is_code = Rc::new(Cell::new(false));
        let is_web = Rc::new(Cell::new(false));
        let is_macro = Rc::new(Cell::new(false));
        let is_frame = Rc::new(Cell::new(false));
        let is_connector = Rc::new(Cell::new(false));
        let populating = Rc::new(Cell::new(false));

        let push: Rc<dyn Fn()> = {
            let canvas = canvas.clone();
            let title_entry = title_entry.clone();
            let body_view = body_view.clone();
            let language_dropdown = language_dropdown.clone();
            let relative_switch = relative_switch.clone();
            let web_url_entry = web_url_entry.clone();
            let macro_switch = macro_switch.clone();
            let connector_kind = connector_kind.clone();
            let connector_label = connector_label.clone();
            let current = current.clone();
            let members_state = members_state.clone();
            let languages = languages.clone();
            let is_note = is_note.clone();
            let is_code = is_code.clone();
            let is_web = is_web.clone();
            let is_macro = is_macro.clone();
            let populating = populating.clone();

            Rc::new(move || {
                if populating.get() {
                    return;
                }
                let Some(selection) = current.borrow().clone() else {
                    return;
                };
                let title = title_entry.text().to_string();
                let connector_kind_value = connector_kind_from_index(connector_kind.selected());
                match selection {
                    SceneSelection::Face(face_id) => {
                        let markdown = if is_note.get() {
                            let buffer = body_view.buffer();
                            Some(
                                buffer
                                    .text(&buffer.start_iter(), &buffer.end_iter(), false)
                                    .to_string(),
                            )
                        } else {
                            None
                        };
                        canvas.update_face(&face_id, &title, markdown.as_deref());

                        if is_code.get() {
                            let selected = language_dropdown.selected();
                            let language = if selected == 0 {
                                None
                            } else {
                                languages.get(selected as usize - 1).map(String::as_str)
                            };
                            canvas.set_face_language(&face_id, language);
                            canvas.set_face_line_numbers(&face_id, relative_switch.is_active());
                        }

                        if is_web.get() {
                            canvas.update_web_url(&face_id, &web_url_entry.text());
                        }

                        if is_macro.get() {
                            let buffer = body_view.buffer();
                            let command =
                                buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                            canvas.update_macro(
                                &face_id,
                                macro_switch.is_active(),
                                command.as_str(),
                            );
                        }
                    }
                    SceneSelection::Frame(frame_id) => {
                        canvas.update_frame_title(&frame_id, &title);
                        let members = members_state.borrow().clone();
                        canvas.set_frame_members(&frame_id, members);
                    }
                    SceneSelection::Connector(connector_id) => {
                        canvas.update_connector(
                            &connector_id,
                            &connector_label.text(),
                            connector_kind_value,
                        );
                    }
                }
            })
        };

        {
            let push = push.clone();
            title_entry.connect_changed(move |_| push());
        }
        {
            let push = push.clone();
            body_view.buffer().connect_changed(move |_| push());
        }
        {
            let push = push.clone();
            language_dropdown.connect_selected_notify(move |_| push());
        }
        {
            let push = push.clone();
            relative_switch.connect_active_notify(move |_| push());
        }
        {
            let push = push.clone();
            web_url_entry.connect_changed(move |_| push());
        }
        {
            let push = push.clone();
            connector_kind.connect_selected_notify(move |_| push());
        }
        {
            let push = push.clone();
            connector_label.connect_changed(move |_| push());
        }
        {
            let push = push.clone();
            let body_view = body_view.clone();
            macro_switch.connect_active_notify(move |switch| {
                // 关闭开关只禁止编辑，保留脚本的可读预览。
                body_view.set_editable(switch.is_active());
                push();
            });
        }

        {
            let widget = widget.clone();
            let current = current.clone();
            close.connect_clicked(move |_| {
                widget.set_visible(false);
                *current.borrow_mut() = None;
            });
        }

        Self {
            widget,
            canvas: canvas.clone(),
            heading,
            title_label,
            title_entry,
            language_row,
            language_dropdown,
            relative_row,
            relative_switch,
            web_row,
            web_url_entry,
            macro_row,
            macro_switch,
            connector_row,
            connector_kind,
            connector_label,
            members_row,
            members_box,
            body_view,
            body_scroller,
            body_label,
            kind_label,
            info_label,
            current,
            members_state,
            languages,
            is_note,
            is_code,
            is_web,
            is_macro,
            is_frame,
            is_connector,
            populating,
        }
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    pub fn current_selection(&self) -> Option<SceneSelection> {
        self.current.borrow().clone()
    }

    pub fn show_node(&self, node: Option<SelectedNode>) {
        let Some(node) = node else {
            *self.current.borrow_mut() = None;
            self.widget.set_visible(false);
            return;
        };

        self.populating.set(true);
        *self.current.borrow_mut() = Some(node.selection());
        self.members_state.borrow_mut().clear();

        self.title_label.set_visible(true);
        self.title_entry.set_visible(true);
        self.language_row.set_visible(false);
        self.relative_row.set_visible(false);
        self.web_row.set_visible(false);
        self.macro_row.set_visible(false);
        self.connector_row.set_visible(false);
        self.members_row.set_visible(false);
        self.body_label.set_visible(false);
        self.body_scroller.set_visible(false);
        self.body_view.set_editable(true);
        self.body_view.set_sensitive(true);
        self.is_note.set(false);
        self.is_code.set(false);
        self.is_web.set(false);
        self.is_macro.set(false);
        self.is_frame.set(false);
        self.is_connector.set(false);

        match node {
            SelectedNode::Face(face) => {
                self.heading.set_text("编辑面");
                self.populate_face(&face);
            }
            SelectedNode::Frame(frame) => {
                self.heading.set_text("编辑区域");
                self.populate_frame(&frame);
            }
            SelectedNode::Connector(connector) => {
                self.heading.set_text("编辑连线");
                self.populate_connector(&connector.id, connector.label.as_deref(), connector.kind);
            }
        }

        self.populating.set(false);
        self.widget.set_visible(true);
    }

    fn populate_face(&self, face: &Face) {
        self.title_entry.set_text(&face.title);
        self.body_view.remove_css_class("notree-note");
        self.body_view.remove_css_class("notree-code");
        match &face.kind {
            FaceKind::Note { markdown } => {
                self.body_view.add_css_class("notree-note");
                self.is_note.set(true);
                self.kind_label.set_text("笔记 · Markdown");
                self.info_label
                    .set_text("支持 Markdown；内联预览由画布渲染");
                self.body_label.set_text("Markdown 正文");
                self.body_label.set_visible(true);
                self.body_scroller.set_visible(true);
                self.body_view.buffer().set_text(markdown);
            }
            FaceKind::Code {
                path,
                start,
                end,
                language,
                line_numbers,
                ..
            } => {
                self.is_code.set(true);
                let range = match (start, end) {
                    (Some(start), Some(end)) => format!("L{start}–{end}"),
                    (Some(start), None) => format!("从第 {start} 行"),
                    _ => "整份文件".to_string(),
                };
                let language_text = language.as_deref().unwrap_or("自动检测");
                self.kind_label
                    .set_text(&format!("源码 · {language_text} · {range}"));
                self.info_label.set_text(path);

                let index = language
                    .as_ref()
                    .and_then(|language| {
                        self.languages
                            .iter()
                            .position(|candidate| candidate == language)
                    })
                    .map(|position| position as u32 + 1)
                    .unwrap_or(0);
                self.language_dropdown.set_selected(index);
                self.relative_switch
                    .set_active(*line_numbers == notree_core::LineNumberMode::Relative);
                self.language_row.set_visible(true);
                self.relative_row.set_visible(true);
            }
            FaceKind::Image { path, .. } => {
                self.kind_label.set_text("图片");
                self.info_label.set_text(path);
            }
            FaceKind::Pdf { path, page } => {
                self.kind_label.set_text(&format!("PDF · 第 {page} 页"));
                self.info_label.set_text(path);
            }
            FaceKind::Web { url, snapshot } => {
                self.is_web.set(true);
                self.kind_label.set_text("网页 · 直连抓取");
                self.web_url_entry.set_text(url);
                let info = match snapshot {
                    Some(snapshot) => {
                        format!("浏览器 UA 直连抓取；失败时回退到快照：{snapshot}")
                    }
                    None => "使用浏览器 UA 抓取标题与正文；不加载 WebKit".to_string(),
                };
                self.info_label.set_text(&info);
                self.web_row.set_visible(true);
            }
            FaceKind::Macro { enabled, command } => {
                self.body_view.add_css_class("notree-code");
                self.is_macro.set(true);
                self.kind_label.set_text("宏 · 命令按钮");
                self.info_label.set_text(
                    "支持多行脚本与 # 注释；未启用时仍可预览。点击画布上的按钮执行前会弹窗展示完整命令并请求确认。",
                );
                self.macro_switch.set_active(*enabled);
                self.macro_row.set_visible(true);
                self.body_label
                    .set_text("命令（开启开关后可编辑，关闭时只读预览）");
                self.body_label.set_visible(true);
                self.body_scroller.set_visible(true);
                self.body_view.buffer().set_text(command);
                self.body_view.set_editable(*enabled);
                self.body_view.set_sensitive(true);
            }
        }
    }

    fn populate_frame(&self, frame: &Frame) {
        self.is_frame.set(true);
        self.title_entry.set_text(&frame.title);
        self.kind_label
            .set_text(&format!("区域 · 吸收 {} 个节点", frame.members.len()));
        self.info_label.set_text(
            "勾选面可将节点吸收到区域；拖动区域空白处会整体移动吸收的节点。区域标题可作为连线端点与源码行引用目标。",
        );
        *self.members_state.borrow_mut() = frame.members.clone();
        self.rebuild_members(&frame.id);
        self.members_row.set_visible(true);
    }

    fn populate_connector(&self, _connector_id: &str, label: Option<&str>, kind: ConnectorKind) {
        self.is_connector.set(true);
        self.title_label.set_visible(false);
        self.title_entry.set_visible(false);
        self.kind_label.set_text("连线");
        self.connector_label.set_text(label.unwrap_or_default());
        self.connector_kind.set_selected(connector_kind_index(kind));
        self.connector_row.set_visible(true);
        self.info_label
            .set_text("编辑线条文本与样式；按 Delete 删除选中的连线");
    }

    fn rebuild_members(&self, frame_id: &str) {
        while let Some(child) = self.members_box.first_child() {
            self.members_box.remove(&child);
        }

        let Some(notebook) = self.canvas.notebook() else {
            return;
        };
        let Some(frame) = notebook.frame(frame_id) else {
            return;
        };
        let member_set: std::collections::HashSet<&str> =
            frame.members.iter().map(String::as_str).collect();

        if notebook.faces.is_empty() {
            let label = gtk::Label::new(Some("（没有可吸收的面）"));
            label.set_xalign(0.0);
            label.add_css_class("dim-label");
            self.members_box.append(&label);
            return;
        }

        let state = self.members_state.clone();
        let populating = self.populating.clone();
        for face in &notebook.faces {
            let row = gtk::Box::new(Orientation::Horizontal, 8);
            let check = gtk::CheckButton::new();
            check.set_active(member_set.contains(face.id.as_str()));
            let label = gtk::Label::new(Some(&face.title));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            row.append(&check);
            row.append(&label);
            let kind = gtk::Label::new(Some(face_component_label(&face.kind)));
            kind.add_css_class("dim-label");
            row.append(&kind);
            self.members_box.append(&row);

            let face_id = face.id.clone();
            let frame_id = frame_id.to_string();
            let state = state.clone();
            let populating = populating.clone();
            let canvas = self.canvas.clone();
            let kind_label = self.kind_label.clone();
            check.connect_toggled(move |check| {
                if populating.get() {
                    return;
                }
                let mut members = state.borrow_mut();
                if check.is_active() {
                    if !members.iter().any(|member| member == &face_id) {
                        members.push(face_id.clone());
                    }
                } else {
                    members.retain(|member| member != &face_id);
                }
                let members = members.clone();
                kind_label.set_text(&format!("区域 · 吸收 {} 个节点", members.len()));
                canvas.set_frame_members(&frame_id, members);
            });
        }
    }
}

fn connector_kind_index(kind: ConnectorKind) -> u32 {
    match kind {
        ConnectorKind::Arrow => 0,
        ConnectorKind::Line => 1,
        ConnectorKind::DashedArrow => 2,
        ConnectorKind::DashedLine => 3,
    }
}

fn connector_kind_from_index(index: u32) -> ConnectorKind {
    match index {
        1 => ConnectorKind::Line,
        2 => ConnectorKind::DashedArrow,
        3 => ConnectorKind::DashedLine,
        _ => ConnectorKind::Arrow,
    }
}

fn face_component_label(kind: &FaceKind) -> &'static str {
    match kind {
        FaceKind::Note { .. } => "笔记",
        FaceKind::Code { .. } => "源码",
        FaceKind::Image { .. } => "图片",
        FaceKind::Pdf { .. } => "PDF",
        FaceKind::Web { .. } => "网页",
        FaceKind::Macro { .. } => "宏",
    }
}
