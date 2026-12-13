//! 浮层检查器：实时编辑面的标题、Markdown、源码语言与网页地址。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::Orientation;
use gtk::prelude::*;
use notree_core::{Face, FaceKind};

use crate::canvas::NotreeCanvas;
use crate::source;

pub struct Inspector {
    widget: gtk::Box,
    title_entry: gtk::Entry,
    language_row: gtk::Box,
    language_dropdown: gtk::DropDown,
    relative_row: gtk::Box,
    relative_switch: gtk::Switch,
    web_row: gtk::Box,
    web_url_entry: gtk::Entry,
    body_view: gtk::TextView,
    body_scroller: gtk::ScrolledWindow,
    body_label: gtk::Label,
    kind_label: gtk::Label,
    info_label: gtk::Label,
    current_face: Rc<RefCell<Option<String>>>,
    languages: Rc<Vec<String>>,
    is_note: Rc<Cell<bool>>,
    is_code: Rc<Cell<bool>>,
    is_web: Rc<Cell<bool>>,
    populating: Rc<Cell<bool>>,
}

impl Inspector {
    pub fn new(canvas: &NotreeCanvas) -> Self {
        let widget = gtk::Box::new(Orientation::Vertical, 0);
        widget.add_css_class("card");
        widget.set_halign(gtk::Align::End);
        widget.set_valign(gtk::Align::Start);
        widget.set_margin_top(12);
        widget.set_margin_end(12);
        widget.set_size_request(400, -1);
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
        title_entry.set_placeholder_text(Some("面的标题"));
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
            .min_content_height(260)
            .child(&body_view)
            .build();
        body_scroller.add_css_class("frame");
        content.append(&body_scroller);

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

        let current_face = Rc::new(RefCell::new(None::<String>));
        let languages = Rc::new(languages);
        let is_note = Rc::new(Cell::new(false));
        let is_code = Rc::new(Cell::new(false));
        let is_web = Rc::new(Cell::new(false));
        let populating = Rc::new(Cell::new(false));

        let push: Rc<dyn Fn()> = {
            let canvas = canvas.clone();
            let title_entry = title_entry.clone();
            let body_view = body_view.clone();
            let language_dropdown = language_dropdown.clone();
            let relative_switch = relative_switch.clone();
            let web_url_entry = web_url_entry.clone();
            let current_face = current_face.clone();
            let languages = languages.clone();
            let is_note = is_note.clone();
            let is_code = is_code.clone();
            let is_web = is_web.clone();
            let populating = populating.clone();

            Rc::new(move || {
                if populating.get() {
                    return;
                }
                let Some(face_id) = current_face.borrow().clone() else {
                    return;
                };
                let title = title_entry.text().to_string();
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
            let widget = widget.clone();
            let current_face = current_face.clone();
            close.connect_clicked(move |_| {
                widget.set_visible(false);
                *current_face.borrow_mut() = None;
            });
        }

        Self {
            widget,
            title_entry,
            language_row,
            language_dropdown,
            relative_row,
            relative_switch,
            web_row,
            web_url_entry,
            body_view,
            body_scroller,
            body_label,
            kind_label,
            info_label,
            current_face,
            languages,
            is_note,
            is_code,
            is_web,
            populating,
        }
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    pub fn current_face_id(&self) -> Option<String> {
        self.current_face.borrow().clone()
    }

    pub fn show_face(&self, face: Option<Face>) {
        let Some(face) = face else {
            *self.current_face.borrow_mut() = None;
            self.widget.set_visible(false);
            return;
        };

        self.populating.set(true);
        *self.current_face.borrow_mut() = Some(face.id.clone());

        self.title_entry.set_text(&face.title);

        let note = matches!(face.kind, FaceKind::Note { .. });
        let code = matches!(face.kind, FaceKind::Code { .. });
        let web = matches!(face.kind, FaceKind::Web { .. });
        self.is_note.set(note);
        self.is_code.set(code);
        self.is_web.set(web);

        match &face.kind {
            FaceKind::Note { markdown } => {
                self.kind_label.set_text("笔记 · Markdown");
                self.info_label
                    .set_text("支持 Markdown；内联预览由画布渲染");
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
                self.kind_label.set_text("网页 · 直连抓取");
                self.web_url_entry.set_text(url);
                let info = match snapshot {
                    Some(snapshot) => {
                        format!("浏览器 UA 直连抓取；失败时回退到快照：{snapshot}")
                    }
                    None => "使用浏览器 UA 抓取标题与正文；不加载 WebKit".to_string(),
                };
                self.info_label.set_text(&info);
            }
        }

        self.body_label.set_visible(note);
        self.body_scroller.set_visible(note);
        self.language_row.set_visible(code);
        self.relative_row.set_visible(code);
        self.web_row.set_visible(web);
        self.populating.set(false);
        self.widget.set_visible(true);
    }
}
