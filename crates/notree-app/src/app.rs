//! 应用窗口与全局交互。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{Orientation, gdk, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use notree_core::{Workspace, git, store};

use crate::canvas::NotreeCanvas;
use crate::git_ui;
use crate::inspector::Inspector;
use crate::sidebar::Sidebar;
use crate::toolbar;

const APP_ID: &str = "io.github.yunqinglt.Notree";

type SaveFn = Rc<dyn Fn() -> bool>;
type RefreshFn = Rc<dyn Fn()>;

pub fn run(workspace_path: PathBuf) -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_activate(move |app| {
        build_window(app, workspace_path.clone());
    });

    app.run_with_args(&["notree"])
}

fn build_window(app: &adw::Application, workspace_path: PathBuf) {
    toolbar::install_css();

    let workspace = match Workspace::open(&workspace_path) {
        Ok(workspace) => workspace,
        Err(error) => {
            eprintln!("无法打开工作区 {}：{error}", workspace_path.display());
            show_error_window(app, &error.to_string());
            return;
        }
    };

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Notree")
        .default_width(1440)
        .default_height(900)
        .build();

    let header = adw::HeaderBar::new();
    let window_title = adw::WindowTitle::new("Notree", &workspace.display_name());
    header.set_title_widget(Some(&window_title));

    let sidebar_toggle = gtk::ToggleButton::new();
    sidebar_toggle.set_icon_name("sidebar-show-symbolic");
    sidebar_toggle.set_active(true);
    sidebar_toggle.set_tooltip_text(Some("侧栏"));
    sidebar_toggle.add_css_class("flat");
    header.pack_start(&sidebar_toggle);

    let undo_button = gtk::Button::from_icon_name("edit-undo-symbolic");
    undo_button.set_tooltip_text(Some("撤销（Ctrl+Z）"));
    undo_button.add_css_class("flat");
    header.pack_start(&undo_button);

    let redo_button = gtk::Button::from_icon_name("edit-redo-symbolic");
    redo_button.set_tooltip_text(Some("重做（Ctrl+Shift+Z / Ctrl+Y）"));
    redo_button.add_css_class("flat");
    header.pack_start(&redo_button);

    let git_button = gtk::Button::new();
    git_button.add_css_class("flat");
    git_button.set_tooltip_text(Some("Git 管理器"));
    let git_box = gtk::Box::new(Orientation::Horizontal, 6);
    git_box.append(&gtk::Image::from_icon_name("vcs-branch-symbolic"));
    let git_branch_label = gtk::Label::new(Some("Git"));
    git_branch_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    git_branch_label.set_max_width_chars(24);
    git_box.append(&git_branch_label);
    let git_changes_label = gtk::Label::new(None);
    git_changes_label.add_css_class("dim-label");
    git_box.append(&git_changes_label);
    git_button.set_child(Some(&git_box));
    header.pack_start(&git_button);

    let zoom_in = gtk::Button::from_icon_name("zoom-in-symbolic");
    zoom_in.set_tooltip_text(Some("放大"));
    zoom_in.add_css_class("flat");

    let zoom_out = gtk::Button::from_icon_name("zoom-out-symbolic");
    zoom_out.set_tooltip_text(Some("缩小"));
    zoom_out.add_css_class("flat");

    let fit = gtk::Button::from_icon_name("zoom-fit-best-symbolic");
    fit.set_tooltip_text(Some("适应画布"));
    fit.add_css_class("flat");

    let save_button = gtk::Button::from_icon_name("document-save-symbolic");
    save_button.set_tooltip_text(Some("保存（Ctrl+S）"));
    save_button.add_css_class("flat");

    header.pack_end(&save_button);
    header.pack_end(&fit);
    header.pack_end(&zoom_out);
    header.pack_end(&zoom_in);

    let canvas = NotreeCanvas::new();
    let inspector = Rc::new(Inspector::new(&canvas));
    {
        let inspector = inspector.clone();
        canvas.set_selection_changed_handler(move |face| {
            let keep = match (&face, inspector.current_face_id()) {
                (Some(face), Some(editing)) => face.id == editing,
                _ => false,
            };
            if !keep {
                inspector.show_face(None);
            }
        });
    }
    {
        let inspector = inspector.clone();
        let canvas_for_checkpoint = canvas.clone();
        canvas.set_face_activated_handler(move |face| {
            canvas_for_checkpoint.push_undo_checkpoint();
            inspector.show_face(Some(face));
        });
    }

    let canvas_overlay = gtk::Overlay::new();
    canvas_overlay.set_child(Some(&canvas));
    canvas_overlay.add_overlay(inspector.widget());

    let split = adw::OverlaySplitView::new();
    split.set_show_sidebar(true);
    split.set_sidebar_position(gtk::PackType::Start);
    split.set_sidebar_width_fraction(0.23);
    split.set_content(Some(&canvas_overlay.clone()));

    let toolbar_view = adw::ToolbarView::new();
    toolbar_view.add_top_bar(&header);
    toolbar_view.set_content(Some(&split));

    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_child(Some(&toolbar_view));
    window.set_content(Some(&toast_overlay));

    {
        let bar = toolbar::build(
            &canvas,
            workspace.root(),
            window.upcast_ref::<gtk::Window>(),
            &toast_overlay,
        );
        canvas_overlay.add_overlay(&bar);
    }

    {
        let toast_overlay = toast_overlay.clone();
        canvas.set_status_handler(move |message| toast(&toast_overlay, message));
    }

    let undo_action: Rc<dyn Fn()> = {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        Rc::new(move || {
            if canvas.undo() {
                toast(&toast_overlay, "已撤销上一步操作");
            } else {
                toast(&toast_overlay, "没有可撤销的操作");
            }
        })
    };
    let redo_action: Rc<dyn Fn()> = {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        Rc::new(move || {
            if canvas.redo() {
                toast(&toast_overlay, "已重做");
            } else {
                toast(&toast_overlay, "没有可重做的操作");
            }
        })
    };

    {
        let undo_action = undo_action.clone();
        undo_button.connect_clicked(move |_| undo_action());
    }
    {
        let redo_action = redo_action.clone();
        redo_button.connect_clicked(move |_| redo_action());
    }

    let current_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
    let base_title: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sidebar_refresh: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
    let git_window_slot: Rc<RefCell<Option<gtk::Window>>> = Rc::new(RefCell::new(None));

    let refresh_git: Rc<dyn Fn()> = {
        let root = workspace.root().to_path_buf();
        let git_button = git_button.clone();
        let git_branch_label = git_branch_label.clone();
        let git_changes_label = git_changes_label.clone();

        Rc::new(move || match git::status(&root) {
            Ok(status) => {
                git_branch_label.set_text(&status.branch);
                if status.is_clean() {
                    git_changes_label.set_text("· 干净");
                    git_button
                        .set_tooltip_text(Some(&format!("Git · {} · 工作区干净", status.branch)));
                } else {
                    git_changes_label.set_text(&format!("· {} 个更改", status.entries.len()));
                    git_button.set_tooltip_text(Some(&format!(
                        "Git · {} · {} 个更改",
                        status.branch,
                        status.entries.len()
                    )));
                }
            }
            Err(_) => {
                git_branch_label.set_text("Git");
                git_changes_label.set_text("· 不可用");
                git_button.set_tooltip_text(Some("无法读取 Git 状态"));
            }
        })
    };

    let save_current: SaveFn = {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        let current_path = current_path.clone();
        let refresh_git = refresh_git.clone();
        let sidebar_refresh = sidebar_refresh.clone();

        Rc::new(move || {
            let Some(path) = current_path.borrow().clone() else {
                toast(&toast_overlay, "还没有打开的笔记本");
                return false;
            };
            let Some(notebook) = canvas.notebook() else {
                toast(&toast_overlay, "没有可保存的内容");
                return false;
            };

            match store::save_atomic(&path, &notebook) {
                Ok(()) => {
                    canvas.mark_clean();
                    refresh_git();
                    if let Some(refresh) = sidebar_refresh.borrow().clone() {
                        refresh();
                    }
                    toast(&toast_overlay, "已保存");
                    true
                }
                Err(error) => {
                    eprintln!("保存 {} 失败：{error}", path.display());
                    toast(&toast_overlay, format!("保存失败：{error}"));
                    false
                }
            }
        })
    };

    let ensure_saved: Rc<dyn Fn() -> bool> = {
        let canvas = canvas.clone();
        let save_current = save_current.clone();
        Rc::new(move || {
            if canvas.is_dirty() {
                save_current()
            } else {
                true
            }
        })
    };

    let open_notebook: Rc<dyn Fn(PathBuf)> = {
        let canvas = canvas.clone();
        let window_title = window_title.clone();
        let toast_overlay = toast_overlay.clone();
        let current_path = current_path.clone();
        let base_title = base_title.clone();
        let workspace_root = workspace.root().to_path_buf();
        let workspace_name = workspace.display_name();
        let save_before_open = save_current.clone();

        Rc::new(move |path: PathBuf| {
            if canvas.is_dirty() {
                let _ = save_before_open();
            }

            match store::load(&path) {
                Ok(notebook) => {
                    let relative = path
                        .strip_prefix(&workspace_root)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    *base_title.borrow_mut() = Some(notebook.title.clone());
                    window_title.set_title(&notebook.title);
                    window_title.set_subtitle(&format!("{workspace_name} · {relative}"));
                    canvas.set_notebook(Some(notebook), Some(workspace_root.clone()));
                    *current_path.borrow_mut() = Some(path);
                }
                Err(error) => {
                    eprintln!("打开 {} 失败：{error}", path.display());
                    toast(&toast_overlay, format!("打开失败：{error}"));
                }
            }
        })
    };

    let open_face: Rc<dyn Fn(PathBuf, String)> = {
        let open_notebook = open_notebook.clone();
        let canvas = canvas.clone();
        let current_path = current_path.clone();

        Rc::new(move |path: PathBuf, face_id: String| {
            if current_path.borrow().as_deref() != Some(path.as_path()) {
                open_notebook(path.clone());
            }
            if current_path.borrow().as_deref() == Some(path.as_path()) {
                canvas.focus_face(&face_id);
            }
        })
    };

    let sidebar = Rc::new(Sidebar::new(
        workspace.root(),
        open_notebook.clone(),
        open_face.clone(),
    ));
    split.set_sidebar(Some(sidebar.widget()));
    *sidebar_refresh.borrow_mut() = Some(Rc::new({
        let sidebar = sidebar.clone();
        move || sidebar.refresh_notebooks()
    }));

    {
        let canvas = canvas.clone();
        let window_title = window_title.clone();
        let base_title = base_title.clone();
        let toast_overlay = toast_overlay.clone();

        canvas.set_dirty_changed_handler(move |dirty| {
            if let Some(title) = base_title.borrow().as_deref() {
                window_title.set_title(&format!("{}{title}", if dirty { "● " } else { "" }));
            }
            if dirty {
                toast(&toast_overlay, "有未保存的更改 · Ctrl+S 保存");
            }
        });
    }

    {
        let split = split.clone();
        sidebar_toggle.connect_toggled(move |button| {
            split.set_show_sidebar(button.is_active());
        });
    }
    {
        let sidebar_toggle = sidebar_toggle.clone();
        split.connect_show_sidebar_notify(move |split| {
            sidebar_toggle.set_active(split.shows_sidebar());
        });
    }

    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        zoom_in.connect_clicked(move |_| {
            canvas.zoom_in();
            toast(
                &toast_overlay,
                format!("已放大到 {:.0}%", canvas.zoom_percent()),
            );
        });
    }
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        zoom_out.connect_clicked(move |_| {
            canvas.zoom_out();
            toast(
                &toast_overlay,
                format!("已缩小到 {:.0}%", canvas.zoom_percent()),
            );
        });
    }
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        fit.connect_clicked(move |_| {
            canvas.fit_view();
            toast(&toast_overlay, "已适应画布");
        });
    }
    {
        let save_current = save_current.clone();
        save_button.connect_clicked(move |_| {
            let _ = save_current();
        });
    }

    {
        let window = window.clone();
        let save_for_git = ensure_saved.clone();
        let refresh_for_git = refresh_git.clone();
        let root = workspace.root().to_path_buf();
        let slot = git_window_slot.clone();

        git_button.connect_clicked(move |_| {
            git_ui::present(
                window.upcast_ref::<gtk::Window>(),
                root.clone(),
                save_for_git.clone(),
                refresh_for_git.clone(),
                slot.clone(),
            );
        });
    }

    {
        let save_current = save_current.clone();
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        let undo_action = undo_action.clone();
        let redo_action = redo_action.clone();
        let key_controller = gtk::EventControllerKey::new();
        key_controller.connect_key_pressed(move |_, key, _keycode, state| {
            let control = state.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);

            if !control {
                if key == gdk::Key::Delete && canvas.has_focus() {
                    if canvas.delete_selected() {
                        toast(&toast_overlay, "已删除选中的面");
                    } else {
                        toast(&toast_overlay, "没有选中的面");
                    }
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    if canvas.clear_selection() {
                        toast(&toast_overlay, "已取消选择");
                    }
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Proceed;
            }

            match key {
                gdk::Key::s => {
                    let _ = save_current();
                    glib::Propagation::Stop
                }
                gdk::Key::plus | gdk::Key::equal => {
                    canvas.zoom_in();
                    toast(
                        &toast_overlay,
                        format!("已放大到 {:.0}%", canvas.zoom_percent()),
                    );
                    glib::Propagation::Stop
                }
                gdk::Key::minus => {
                    canvas.zoom_out();
                    toast(
                        &toast_overlay,
                        format!("已缩小到 {:.0}%", canvas.zoom_percent()),
                    );
                    glib::Propagation::Stop
                }
                gdk::Key::_0 => {
                    canvas.fit_view();
                    toast(&toast_overlay, "已适应画布");
                    glib::Propagation::Stop
                }
                gdk::Key::z | gdk::Key::Z => {
                    if shift {
                        redo_action();
                    } else {
                        undo_action();
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::y | gdk::Key::Y => {
                    redo_action();
                    glib::Propagation::Stop
                }
                // 只有画布拥有焦点时才接管剪贴板，避免抢走检查器输入框的原生编辑行为。
                gdk::Key::c | gdk::Key::C if canvas.has_focus() => {
                    if canvas.copy_selected() {
                        toast(&toast_overlay, "已复制面的 XML 片段");
                    } else {
                        toast(&toast_overlay, "没有选中的面");
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::x | gdk::Key::X if canvas.has_focus() => {
                    if canvas.copy_selected() {
                        canvas.delete_selected();
                        toast(&toast_overlay, "已剪切选中的面");
                    } else {
                        toast(&toast_overlay, "没有选中的面");
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::v | gdk::Key::V if canvas.has_focus() => {
                    paste_from_clipboard(&canvas, &toast_overlay);
                    glib::Propagation::Stop
                }
                gdk::Key::d | gdk::Key::D if canvas.has_focus() => {
                    if canvas.duplicate_selected().is_some() {
                        toast(&toast_overlay, "已创建面的副本");
                    } else {
                        toast(&toast_overlay, "没有选中的面");
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(key_controller);
    }

    {
        let allow_close = Rc::new(Cell::new(false));
        let canvas = canvas.clone();
        let save_current = save_current.clone();

        window.connect_close_request(move |window| {
            if allow_close.get() || !canvas.is_dirty() {
                return glib::Propagation::Proceed;
            }

            let dialog = adw::AlertDialog::new(
                Some("保存未保存的更改？"),
                Some("关闭窗口前，要把当前笔记本保存到磁盘吗？"),
            );
            dialog.add_response("cancel", "取消");
            dialog.add_response("discard", "放弃更改");
            dialog.add_response("save", "保存并退出");
            dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
            dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("save"));
            dialog.set_close_response("cancel");

            let parent_for_dialog = window.clone();
            let window_to_close = window.clone();
            let save_current = save_current.clone();
            let allow_close = allow_close.clone();
            dialog.connect_response(None, move |_, response| match response {
                "save" => {
                    if save_current() {
                        allow_close.set(true);
                        window_to_close.destroy();
                    }
                }
                "discard" => {
                    allow_close.set(true);
                    window_to_close.destroy();
                }
                _ => {}
            });
            dialog.present(Some(parent_for_dialog.upcast_ref::<gtk::Widget>()));
            glib::Propagation::Stop
        });
    }

    refresh_git();

    let notebooks = workspace.notebook_files();
    if let Some(path) = notebooks
        .iter()
        .find(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().contains("architecture"))
                .unwrap_or(false)
        })
        .or_else(|| notebooks.first())
        .cloned()
    {
        open_notebook(path.clone());
        if current_path.borrow().as_deref() == Some(path.as_path()) {
            sidebar.set_current_notebook(Some(path));
        }
    } else {
        window_title.set_subtitle(&format!("{} · 没有笔记本", workspace.display_name()));
    }

    window.present();

    // 首次绘制时的分配尺寸可能尚未稳定；映射后再强制适应一次，
    // 避免窗口以偶然的缩放级别打开。
    let canvas = canvas.clone();
    glib::idle_add_local_once(move || canvas.fit_view());
}

fn show_error_window(app: &adw::Application, message: &str) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Notree")
        .default_width(640)
        .default_height(360)
        .build();

    let header = adw::HeaderBar::new();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);

    let status = adw::StatusPage::builder()
        .title("无法打开工作区")
        .description(message)
        .build();
    toolbar.set_content(Some(&status));
    window.set_content(Some(&toolbar));
    window.present();
}

fn toast(overlay: &adw::ToastOverlay, message: impl AsRef<str>) {
    let toast = adw::Toast::new(message.as_ref());
    toast.set_timeout(4);
    overlay.add_toast(toast);
}

fn paste_from_clipboard(canvas: &NotreeCanvas, toast_overlay: &adw::ToastOverlay) {
    let clipboard = canvas.display().clipboard();
    let canvas = canvas.clone();
    let toast_overlay = toast_overlay.clone();

    clipboard.read_text_async(None::<&gtk::gio::Cancellable>, move |result| match result {
        Ok(Some(text)) => {
            if let Err(error) = canvas.paste_fragment(text.as_str()) {
                toast(&toast_overlay, format!("粘贴失败：{error}"));
            }
        }
        Ok(None) => toast(&toast_overlay, "剪贴板为空"),
        Err(error) => toast(&toast_overlay, format!("无法读取剪贴板：{error}")),
    });
}
