//! 顶栏查找条：按面标题过滤，点击预选项直接跳转。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{Orientation, pango};

#[derive(Debug, Clone)]
pub struct FindItem {
    pub id: String,
    pub title: String,
    pub kind: String,
}

type Provider = Rc<dyn Fn(&str) -> Vec<FindItem>>;
type JumpHandler = Rc<dyn Fn(&str)>;
type CloseHandler = Rc<dyn Fn()>;

pub struct FindBar {
    root: gtk::Revealer,
    entry: gtk::Entry,
    suggestions: gtk::ScrolledWindow,
    suggestions_box: gtk::Box,
    rows: RefCell<Vec<gtk::Button>>,
    selected: Cell<usize>,
    self_weak: RefCell<Weak<FindBar>>,
    matches: RefCell<Vec<FindItem>>,
    provider: Provider,
    on_jump: JumpHandler,
    on_close: CloseHandler,
}

impl FindBar {
    pub fn new(
        provider: impl Fn(&str) -> Vec<FindItem> + 'static,
        on_jump: impl Fn(&str) + 'static,
        on_close: impl Fn() + 'static,
    ) -> Rc<Self> {
        let provider: Provider = Rc::new(provider);
        let on_jump: JumpHandler = Rc::new(on_jump);
        let on_close: CloseHandler = Rc::new(on_close);
        let root = gtk::Revealer::new();
        root.set_transition_type(gtk::RevealerTransitionType::SlideDown);
        root.set_transition_duration(160);
        root.set_reveal_child(false);
        root.set_halign(gtk::Align::Fill);
        root.set_valign(gtk::Align::Start);

        let outer = gtk::Box::new(Orientation::Vertical, 0);
        outer.add_css_class("find-bar");

        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        row.set_margin_start(12);
        row.set_margin_end(12);

        let icon = gtk::Image::from_icon_name("system-search-symbolic");
        icon.add_css_class("dim-label");
        row.append(&icon);

        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("查找面标题…（Ctrl+F）"));
        entry.set_hexpand(true);
        entry.set_width_chars(36);
        row.append(&entry);

        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.set_tooltip_text(Some("关闭查找（Esc）"));
        close.add_css_class("flat");
        row.append(&close);
        outer.append(&row);

        let suggestions_box = gtk::Box::new(Orientation::Vertical, 2);
        suggestions_box.set_margin_start(12);
        suggestions_box.set_margin_end(12);
        suggestions_box.set_margin_bottom(8);

        let suggestions = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .max_content_height(280)
            .propagate_natural_height(true)
            .child(&suggestions_box)
            .build();
        suggestions.add_css_class("frame");
        suggestions.set_visible(false);
        outer.append(&suggestions);
        root.set_child(Some(&outer));
        root.set_visible(false);

        let bar = Rc::new(Self {
            root,
            entry: entry.clone(),
            suggestions,
            suggestions_box,
            rows: RefCell::new(Vec::new()),
            selected: Cell::new(0),
            self_weak: RefCell::new(Weak::new()),
            matches: RefCell::new(Vec::new()),
            provider,
            on_jump,
            on_close,
        });

        *bar.self_weak.borrow_mut() = Rc::downgrade(&bar);
        let weak = Rc::downgrade(&bar);
        entry.connect_changed(move |_| {
            if let Some(bar) = weak.upgrade() {
                bar.refresh();
            }
        });

        let weak = Rc::downgrade(&bar);
        close.connect_clicked(move |_| {
            if let Some(bar) = weak.upgrade() {
                bar.close();
            }
        });

        let key = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(&bar);
        key.connect_key_pressed(move |_, key, _keycode, _state| {
            let Some(bar) = weak.upgrade() else {
                return gtk::glib::Propagation::Proceed;
            };
            match key {
                gtk::gdk::Key::Escape => {
                    bar.close();
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter => {
                    bar.jump_selected();
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Down => {
                    bar.move_selection(1);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Up => {
                    bar.move_selection(-1);
                    gtk::glib::Propagation::Stop
                }
                _ => gtk::glib::Propagation::Proceed,
            }
        });
        entry.add_controller(key);

        bar
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    pub fn is_open(&self) -> bool {
        self.root.reveals_child() && self.root.is_visible()
    }

    pub fn toggle(&self) {
        if self.is_open() {
            self.close();
        } else {
            self.open();
        }
    }

    pub fn open(&self) {
        self.root.set_visible(true);
        self.root.set_reveal_child(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
        self.refresh();
    }

    pub fn close(&self) {
        self.root.set_reveal_child(false);
        self.entry.set_text("");
        self.suggestions.set_visible(false);
        let root = self.root.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(180), move || {
            if !root.reveals_child() {
                root.set_visible(false);
            }
        });
        (self.on_close)();
    }

    fn refresh(&self) {
        while let Some(child) = self.suggestions_box.first_child() {
            self.suggestions_box.remove(&child);
        }
        self.rows.borrow_mut().clear();
        let query = self.entry.text().trim().to_string();
        if query.is_empty() {
            self.matches.borrow_mut().clear();
            self.suggestions.set_visible(false);
            return;
        }

        let matches = (self.provider)(&query);
        let count = matches.len();
        *self.matches.borrow_mut() = matches;

        self.suggestions.set_visible(true);
        if count == 0 {
            let label = gtk::Label::new(Some("没有匹配的面"));
            label.set_xalign(0.0);
            label.set_margin_top(8);
            label.set_margin_bottom(8);
            label.set_margin_start(10);
            label.add_css_class("dim-label");
            self.suggestions_box.append(&label);
            return;
        }

        let weak = self.self_weak.borrow().clone();
        for (index, item) in self.matches.borrow().iter().enumerate() {
            let button = gtk::Button::new();
            button.add_css_class("flat");
            button.set_halign(gtk::Align::Fill);
            button.set_tooltip_text(Some(&item.title));

            let content = gtk::Box::new(Orientation::Horizontal, 10);
            content.set_margin_top(6);
            content.set_margin_bottom(6);
            content.set_margin_start(10);
            content.set_margin_end(10);

            let icon = gtk::Image::from_icon_name("go-next-symbolic");
            icon.add_css_class("dim-label");
            content.append(&icon);

            let label = gtk::Label::new(Some(&item.title));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_ellipsize(pango::EllipsizeMode::End);
            content.append(&label);

            let kind = gtk::Label::new(Some(&item.kind));
            kind.add_css_class("dim-label");
            content.append(&kind);
            button.set_child(Some(&content));
            self.suggestions_box.append(&button);

            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(bar) = weak.upgrade() {
                    bar.jump_row(index as i32);
                }
            });
            self.rows.borrow_mut().push(button);
        }

        self.selected.set(0);
        self.highlight_selected();
    }

    fn highlight_selected(&self) {
        let rows = self.rows.borrow();
        for (index, row) in rows.iter().enumerate() {
            if index == self.selected.get() {
                row.add_css_class("find-selected");
            } else {
                row.remove_css_class("find-selected");
            }
        }
    }

    fn selected_index(&self) -> Option<usize> {
        (!self.matches.borrow().is_empty()).then_some(self.selected.get())
    }

    fn move_selection(&self, delta: i32) {
        let count = self.matches.borrow().len();
        if count == 0 {
            return;
        }
        let current = self.selected.get() as i32;
        let next = (current + delta).clamp(0, count as i32 - 1) as usize;
        self.selected.set(next);
        self.highlight_selected();
    }

    fn jump_selected(&self) {
        if let Some(index) = self.selected_index() {
            self.jump_row(index as i32);
        }
    }

    fn jump_row(&self, index: i32) {
        if index < 0 {
            return;
        }
        let id = self
            .matches
            .borrow()
            .get(index as usize)
            .map(|item| item.id.clone());
        let Some(id) = id else {
            return;
        };
        self.close();
        (self.on_jump)(&id);
    }
}
