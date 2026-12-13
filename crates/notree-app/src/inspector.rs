//! 右侧浮层检查器：实时编辑面的标题与备注正文。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::Orientation;
use gtk::prelude::*;
use notree_core::{Face, FaceKind};

use crate::canvas::NotreeCanvas;

pub struct Inspector {
    widget: gtk::Box,
    title_entry: gtk::Entry,
    body_view: gtk::TextView,
    body_scroller: gtk::ScrolledWindow,
    body_label: gtk::Label,
    kind_label: gtk::Label,
    info_label: gtk::Label,
    current_face: Rc<RefCell<Option<String>>>,
    is_note: Rc<Cell<bool>>,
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
        kind_label.add_css_class("dim-label");
        content.append(&kind_label);

        let title_label = gtk::Label::new(Some("标题"));
        title_label.set_xalign(0.0);
        title_label.add_css_class("dim-label");
        content.append(&title_label);

        let title_entry = gtk::Entry::new();
        title_entry.set_placeholder_text(Some("面的标题"));
        content.append(&title_entry);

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
        let is_note = Rc::new(Cell::new(false));
        let populating = Rc::new(Cell::new(false));

        let push: Rc<dyn Fn()> = {
            let canvas = canvas.clone();
            let title_entry = title_entry.clone();
            let body_view = body_view.clone();
            let current_face = current_face.clone();
            let is_note = is_note.clone();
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
            body_view,
            body_scroller,
            body_label,
            kind_label,
            info_label,
            current_face,
            is_note,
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
        self.is_note.set(note);

        match &face.kind {
            FaceKind::Note { markdown } => {
                self.kind_label.set_text("笔记 · Markdown");
                self.info_label
                    .set_text("支持 Markdown；内联预览由画布渲染");
                self.body_view.buffer().set_text(markdown);
                self.body_scroller.set_visible(true);
            }
            FaceKind::Code {
                path, start, end, ..
            } => {
                let range = match (start, end) {
                    (Some(start), Some(end)) => format!("L{start}–{end}"),
                    (Some(start), None) => format!("从第 {start} 行"),
                    _ => "整份文件".to_string(),
                };
                self.kind_label.set_text(&format!("源码 · {range}"));
                self.info_label.set_text(path);
                self.body_scroller.set_visible(false);
            }
            FaceKind::Image { path, .. } => {
                self.kind_label.set_text("图片");
                self.info_label.set_text(path);
                self.body_scroller.set_visible(false);
            }
        }

        self.body_label.set_visible(note);
        self.populating.set(false);
        self.widget.set_visible(true);
    }
}
