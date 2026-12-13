//! 侧栏：代码文件树 + 笔记本大纲两个子视图。

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{Orientation, pango};
use notree_core::{FaceKind, Notebook, store, workspace};

const IGNORED_DIRS: &[&str] = &[
    ".cache",
    ".direnv",
    ".git",
    "target",
    "build",
    "node_modules",
];

type OpenNotebook = Rc<dyn Fn(PathBuf)>;
type OpenFace = Rc<dyn Fn(PathBuf, String)>;
type AddSource = Rc<dyn Fn(PathBuf)>;

pub struct Sidebar {
    state: Rc<State>,
    widget: gtk::Box,
}

struct State {
    root: PathBuf,
    file_box: gtk::Box,
    notebook_box: gtk::Box,
    on_open_notebook: OpenNotebook,
    on_open_face: OpenFace,
    on_add_source: AddSource,
    current_notebook: RefCell<Option<PathBuf>>,
}

impl Sidebar {
    pub fn new(
        root: &Path,
        on_open_notebook: OpenNotebook,
        on_open_face: OpenFace,
        on_add_source: AddSource,
    ) -> Self {
        let widget = gtk::Box::new(Orientation::Vertical, 0);
        widget.set_margin_top(8);
        widget.set_margin_bottom(8);

        let workspace_header = gtk::Box::new(Orientation::Vertical, 2);
        workspace_header.set_margin_start(14);
        workspace_header.set_margin_end(14);
        workspace_header.set_margin_top(6);
        workspace_header.set_margin_bottom(6);

        let workspace_title = gtk::Label::new(Some("工作区"));
        workspace_title.set_xalign(0.0);
        workspace_title.add_css_class("heading");
        workspace_header.append(&workspace_title);

        let workspace_name = gtk::Label::new(Some(
            &root
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string()),
        ));
        workspace_name.set_xalign(0.0);
        workspace_name.add_css_class("dim-label");
        workspace_name.set_ellipsize(pango::EllipsizeMode::Middle);
        workspace_name.set_tooltip_text(Some(&root.display().to_string()));
        workspace_header.append(&workspace_name);
        widget.append(&workspace_header);

        let stack = gtk::Stack::new();
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_vexpand(true);

        let file_box = gtk::Box::new(Orientation::Vertical, 1);
        file_box.set_margin_start(6);
        file_box.set_margin_end(6);
        file_box.set_margin_top(4);

        let file_page = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&file_box)
            .build();
        stack.add_titled(&file_page, Some("files"), "文件");

        let notebook_box = gtk::Box::new(Orientation::Vertical, 2);
        notebook_box.set_margin_start(6);
        notebook_box.set_margin_end(6);
        notebook_box.set_margin_top(4);

        let notebook_page = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .child(&notebook_box)
            .build();
        stack.add_titled(&notebook_page, Some("notebooks"), "笔记本");

        let switcher_row = gtk::Box::new(Orientation::Horizontal, 6);
        switcher_row.set_margin_start(10);
        switcher_row.set_margin_end(10);
        switcher_row.set_margin_bottom(6);

        stack.set_visible_child_name("files");

        let switcher = gtk::StackSwitcher::new();
        switcher.set_stack(Some(&stack));
        switcher.set_hexpand(true);
        switcher_row.append(&switcher);

        let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some("刷新文件与大纲"));
        refresh.add_css_class("flat");
        switcher_row.append(&refresh);
        widget.append(&switcher_row);

        let state = Rc::new(State {
            root: root.to_path_buf(),
            file_box: file_box.clone(),
            notebook_box: notebook_box.clone(),
            on_open_notebook,
            on_open_face,
            on_add_source,
            current_notebook: RefCell::new(None),
        });

        {
            let state = state.clone();
            refresh.connect_clicked(move |_| {
                state.rebuild_files();
                State::rebuild_notebooks(&state);
            });
        }

        widget.append(&stack);
        State::rebuild_files(&state);
        State::rebuild_notebooks(&state);

        Self { state, widget }
    }

    pub fn widget(&self) -> &gtk::Widget {
        self.widget.upcast_ref()
    }

    pub fn refresh_notebooks(&self) {
        State::rebuild_notebooks(&self.state);
    }

    pub fn set_current_notebook(&self, path: Option<PathBuf>) {
        let changed = {
            let current = self.state.current_notebook.borrow();
            current.as_ref() != path.as_ref()
        };
        if changed {
            *self.state.current_notebook.borrow_mut() = path;
            State::rebuild_notebooks(&self.state);
        }
    }
}

impl State {
    fn rebuild_files(self: &Rc<Self>) {
        clear_container(&self.file_box);
        populate_code(
            &self.file_box,
            &self.root,
            &self.root,
            0,
            &self.on_add_source,
        );
        if self.file_box.first_child().is_none() {
            self.file_box.append(&empty_label("（没有代码文件）"));
        }
    }

    fn rebuild_notebooks(self: &Rc<Self>) {
        clear_container(&self.notebook_box);

        let mut entries: Vec<(PathBuf, Result<Notebook, String>)> =
            workspace::discover_notebooks(&self.root)
                .into_iter()
                .map(|path| {
                    let loaded = store::load(&path).map_err(|error| error.to_string());
                    (path, loaded)
                })
                .collect();

        entries.sort_by(|(path_a, notebook_a), (path_b, notebook_b)| {
            let title = |notebook: &Notebook| notebook.title.to_lowercase();
            match (notebook_a, notebook_b) {
                (Ok(a), Ok(b)) => title(a).cmp(&title(b)).then_with(|| path_a.cmp(path_b)),
                (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                (Err(_), Err(_)) => path_a.cmp(path_b),
            }
        });

        if entries.is_empty() {
            self.notebook_box.append(&empty_label("（没有笔记本）"));
            return;
        }

        for (path, loaded) in entries {
            match loaded {
                Ok(notebook) => self.append_notebook(&path, notebook),
                Err(error) => self.append_broken_notebook(&path, &error),
            }
        }
    }

    fn append_notebook(self: &Rc<Self>, path: &Path, notebook: Notebook) {
        let label_row = gtk::Box::new(Orientation::Horizontal, 8);
        label_row.append(&gtk::Image::from_icon_name("x-office-document-symbolic"));

        let title = gtk::Label::new(Some(&notebook.title));
        title.set_xalign(0.0);
        title.set_ellipsize(pango::EllipsizeMode::Middle);
        title.set_hexpand(true);
        title.set_tooltip_text(Some(&path.display().to_string()));
        label_row.append(&title);

        let open = gtk::Button::from_icon_name("go-next-symbolic");
        open.set_tooltip_text(Some("打开笔记本"));
        open.add_css_class("flat");
        label_row.append(&open);

        let content = gtk::Box::new(Orientation::Vertical, 1);
        content.set_margin_start(14);

        for face in &notebook.faces {
            let row = gtk::Box::new(Orientation::Horizontal, 8);
            row.set_margin_start(12);
            row.set_margin_top(2);
            row.set_margin_bottom(2);
            row.append(&gtk::Image::from_icon_name(face_icon(&face.kind)));

            let title = gtk::Label::new(Some(&face.title));
            title.set_xalign(0.0);
            title.set_ellipsize(pango::EllipsizeMode::End);
            title.set_hexpand(true);
            title.set_tooltip_text(Some(&face.title));
            row.append(&title);

            let kind = gtk::Label::new(Some(face_kind_label(&face.kind)));
            kind.add_css_class("dim-label");
            row.append(&kind);

            let button = gtk::Button::new();
            button.set_has_frame(false);
            button.add_css_class("flat");
            button.set_child(Some(&row));

            let state = self.clone();
            let face_id = face.id.clone();
            let notebook_path = path.to_path_buf();
            button.connect_clicked(move |_| {
                (state.on_open_face)(notebook_path.clone(), face_id.clone());
            });

            content.append(&button);
        }

        if notebook.faces.is_empty() {
            content.append(&empty_label("（空笔记本）"));
        }

        let expander = gtk::Expander::new(None::<&str>);
        expander.set_label_widget(Some(&label_row));
        expander.set_child(Some(&content));
        expander.set_margin_top(2);
        expander.set_margin_bottom(2);
        expander.set_margin_start(2);

        let is_current = self
            .current_notebook
            .borrow()
            .as_deref()
            .is_some_and(|current| current == path);
        expander.set_expanded(is_current);

        let state = self.clone();
        let notebook_path = path.to_path_buf();
        open.connect_clicked(move |_| {
            (state.on_open_notebook)(notebook_path.clone());
        });

        self.notebook_box.append(&expander);
    }

    fn append_broken_notebook(self: &Rc<Self>, path: &Path, error: &str) {
        let row = gtk::Box::new(Orientation::Horizontal, 8);
        row.set_margin_start(8);
        row.set_margin_top(3);
        row.set_margin_bottom(3);
        row.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));

        let label = gtk::Label::new(Some(
            &path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
        ));
        label.set_xalign(0.0);
        label.set_ellipsize(pango::EllipsizeMode::Middle);
        label.set_hexpand(true);
        label.add_css_class("dim-label");
        label.set_tooltip_text(Some(&format!("{}：{error}", path.display())));
        row.append(&label);

        self.notebook_box.append(&row);
    }
}

fn clear_container(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

fn empty_label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_margin_start(10);
    label.set_margin_top(8);
    label.add_css_class("dim-label");
    label
}

fn face_icon(kind: &FaceKind) -> &'static str {
    match kind {
        FaceKind::Note { .. } => "text-x-generic-symbolic",
        FaceKind::Code { .. } => "text-editor-symbolic",
        FaceKind::Image { .. } => "image-x-generic-symbolic",
        FaceKind::Pdf { .. } => "view-paged-symbolic",
        FaceKind::Web { .. } => "web-browser-symbolic",
        FaceKind::Macro { .. } => "utilities-terminal-symbolic",
    }
}

fn face_kind_label(kind: &FaceKind) -> &'static str {
    match kind {
        FaceKind::Note { .. } => "笔记",
        FaceKind::Code { .. } => "源码",
        FaceKind::Image { .. } => "图片",
        FaceKind::Pdf { .. } => "PDF",
        FaceKind::Web { .. } => "网页",
        FaceKind::Macro { .. } => "宏",
    }
}

fn populate_code(
    container: &gtk::Box,
    root: &Path,
    directory: &Path,
    depth: usize,
    on_add_source: &AddSource,
) {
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

    let asset_dir = root.join("docs").join("assets");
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
            if IGNORED_DIRS.contains(&name.as_str()) || path == asset_dir {
                continue;
            }
            if !code_tree_has_entries(root, &path) {
                continue;
            }
            append_code_directory(container, root, &path, &name, depth, on_add_source);
        } else if file_type.is_file()
            && !workspace::is_notebook_file(&path)
            && !name.ends_with(".notree.xml")
        {
            append_code_file(container, &path, &name, depth, on_add_source);
        }
    }
}

fn append_code_directory(
    container: &gtk::Box,
    root: &Path,
    path: &Path,
    name: &str,
    depth: usize,
    on_add_source: &AddSource,
) {
    let label_row = gtk::Box::new(Orientation::Horizontal, 8);
    label_row.append(&gtk::Image::from_icon_name("folder-symbolic"));
    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_hexpand(true);
    label_row.append(&label);

    let expander = gtk::Expander::new(None::<&str>);
    expander.set_label_widget(Some(&label_row));
    expander.set_margin_start((depth * 14) as i32 + 4);
    expander.set_tooltip_text(Some(&path.display().to_string()));

    let children = gtk::Box::new(Orientation::Vertical, 1);
    children.set_margin_start(14);

    let loaded = Rc::new(std::cell::Cell::new(false));
    {
        let children = children.clone();
        let root = root.to_path_buf();
        let path = path.to_path_buf();
        let loaded = loaded.clone();
        let on_add_source = on_add_source.clone();
        expander.connect_expanded_notify(move |expander| {
            if !expander.is_expanded() || loaded.get() {
                return;
            }
            loaded.set(true);
            populate_code(&children, &root, &path, depth + 1, &on_add_source);
        });
    }

    expander.set_child(Some(&children));
    container.append(&expander);

    if depth == 0 && name == "crates" {
        expander.set_expanded(true);
    }
}

fn append_code_file(
    container: &gtk::Box,
    path: &Path,
    name: &str,
    depth: usize,
    on_add_source: &AddSource,
) {
    let row = gtk::Box::new(Orientation::Horizontal, 8);
    row.set_margin_start((depth * 14) as i32 + 22);
    row.set_margin_top(2);
    row.set_margin_bottom(2);
    row.append(&gtk::Image::from_icon_name("text-x-generic-symbolic"));

    let label = gtk::Label::new(Some(name));
    label.set_xalign(0.0);
    label.set_ellipsize(pango::EllipsizeMode::Middle);
    label.set_hexpand(true);
    label.add_css_class("dim-label");
    row.append(&label);

    let button = gtk::Button::new();
    button.set_has_frame(false);
    button.add_css_class("flat");
    button.set_child(Some(&row));
    button.set_hexpand(true);
    button.set_tooltip_text(Some(&format!("{}\n双击添加源码引用面", path.display())));

    let last_click = Rc::new(Cell::new(None::<Instant>));
    let path = path.to_path_buf();
    let on_add_source = on_add_source.clone();
    button.connect_clicked(move |_| {
        let now = Instant::now();
        let double_click = last_click
            .get()
            .is_some_and(|last| now.duration_since(last) <= Duration::from_millis(450));
        if double_click {
            last_click.set(None);
            on_add_source(path.clone());
        } else {
            last_click.set(Some(now));
        }
    });

    container.append(&button);
}

fn code_tree_has_entries(root: &Path, directory: &Path) -> bool {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return false,
    };

    let asset_dir = root.join("docs").join("assets");
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }

        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) || path == asset_dir {
                continue;
            }
            if code_tree_has_entries(root, &path) {
                return true;
            }
        } else if file_type.is_file()
            && !workspace::is_notebook_file(&path)
            && !name.ends_with(".notree.xml")
        {
            return true;
        }
    }

    false
}
