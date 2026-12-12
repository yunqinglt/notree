//! 仓库文件树。目录懒加载；笔记本文件可点击打开，其余文件只读展示。

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{Orientation, pango};

const IGNORED_DIRS: &[&str] = &[
    ".cache",
    ".direnv",
    ".git",
    "target",
    "build",
    "node_modules",
];

type OpenCallback = Rc<dyn Fn(PathBuf)>;

pub fn build(root: &Path, on_open: OpenCallback) -> gtk::Widget {
    let outer = gtk::Box::new(Orientation::Vertical, 0);
    outer.set_margin_top(8);
    outer.set_margin_bottom(8);

    let header = gtk::Box::new(Orientation::Vertical, 2);
    header.set_margin_start(14);
    header.set_margin_end(14);
    header.set_margin_top(6);
    header.set_margin_bottom(8);

    let title = gtk::Label::new(Some("工作区"));
    title.set_xalign(0.0);
    title.add_css_class("heading");
    header.append(&title);

    let name = gtk::Label::new(Some(
        &root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string()),
    ));
    name.set_xalign(0.0);
    name.add_css_class("dim-label");
    name.set_ellipsize(pango::EllipsizeMode::Middle);
    name.set_tooltip_text(Some(&root.display().to_string()));
    header.append(&name);

    outer.append(&header);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .vexpand(true)
        .build();
    scroller.set_size_request(290, -1);

    let tree = gtk::Box::new(Orientation::Vertical, 1);
    tree.set_margin_start(6);
    tree.set_margin_end(6);
    tree.set_margin_bottom(6);

    populate(&tree, root, 0, on_open);
    scroller.set_child(Some(&tree));
    outer.append(&scroller);

    outer.upcast()
}

fn populate(container: &gtk::Box, directory: &Path, depth: usize, on_open: OpenCallback) {
    let mut entries: Vec<_> = match fs::read_dir(directory) {
        Ok(entries) => entries.flatten().collect(),
        Err(_) => return,
    };

    entries.sort_by(|a, b| {
        let a_is_dir = a.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        let b_is_dir = b.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        b_is_dir
            .cmp(&a_is_dir)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });

    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }

        if file_type.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            append_directory(container, &path, &name, depth, &on_open);
        } else if file_type.is_file() {
            if notree_core::workspace::is_notebook_file(&path) {
                append_notebook(container, &path, &name, depth, &on_open);
            } else {
                append_file(container, &path, &name, depth);
            }
        }
    }
}

fn append_directory(
    container: &gtk::Box,
    path: &Path,
    name: &str,
    depth: usize,
    on_open: &OpenCallback,
) {
    let label_row = gtk::Box::new(Orientation::Horizontal, 8);
    label_row.append(&gtk::Image::from_icon_name("folder-symbolic"));
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label_row.append(&label);

    let expander = gtk::Expander::new(None::<&str>);
    expander.set_label_widget(Some(&label_row));
    expander.set_margin_start((depth * 14) as i32 + 4);
    expander.set_tooltip_text(Some(&path.display().to_string()));

    let children = gtk::Box::new(Orientation::Vertical, 1);
    children.set_margin_start(14);
    expander.set_child(Some(&children));

    let loaded = Rc::new(Cell::new(false));
    {
        let children = children.clone();
        let path = path.to_path_buf();
        let loaded = loaded.clone();
        let on_open = on_open.clone();
        expander.connect_expanded_notify(move |expander| {
            if !expander.is_expanded() || loaded.get() {
                return;
            }
            loaded.set(true);
            populate(&children, &path, depth + 1, on_open.clone());
        });
    }

    container.append(&expander);

    if depth == 0 && name == "docs" {
        expander.set_expanded(true);
    }
}

fn append_notebook(
    container: &gtk::Box,
    path: &Path,
    name: &str,
    depth: usize,
    on_open: &OpenCallback,
) {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    row.set_margin_start((depth * 14) as i32 + 22);
    row.set_margin_top(3);
    row.set_margin_bottom(3);
    row.append(&gtk::Image::from_icon_name("x-office-document-symbolic"));

    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_hexpand(true);
    row.append(&label);

    let button = gtk::Button::new();
    button.set_has_frame(false);
    button.add_css_class("flat");
    button.set_child(Some(&row));
    button.set_tooltip_text(Some(&path.display().to_string()));

    let path = path.to_path_buf();
    let on_open = on_open.clone();
    button.connect_clicked(move |_| on_open(path.clone()));

    container.append(&button);
}

fn append_file(container: &gtk::Box, path: &Path, name: &str, depth: usize) {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    row.set_margin_start((depth * 14) as i32 + 22);
    row.set_margin_top(2);
    row.set_margin_bottom(2);
    row.set_tooltip_text(Some(&path.display().to_string()));
    row.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));

    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.add_css_class("dim-label");
    row.append(&label);

    container.append(&row);
}
