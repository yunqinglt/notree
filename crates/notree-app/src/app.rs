//! 应用窗口与全局交互。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gtk::prelude::*;
use gtk::{Orientation, gdk, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use notree_core::model::{FORMAT_VERSION, Notebook};
use notree_core::{FaceKind, Workspace, git, store, workspace};

use crate::canvas::{MacroRequest, NotreeCanvas};
use crate::find::{FindBar, FindItem};
use crate::git_ui;
use crate::inspector::Inspector;
use crate::settings;
use crate::sidebar::Sidebar;
use crate::source_dialog;
use crate::toolbar;

const APP_ID: &str = "io.github.yunqinglt.Notree";

type SaveFn = Rc<dyn Fn() -> bool>;
type RefreshFn = Rc<dyn Fn()>;
type OpenObserver = Rc<RefCell<Option<Rc<dyn Fn(PathBuf)>>>>;

pub fn run(workspace_path: Option<PathBuf>) -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_startup(|_| {
        gtk::Window::set_default_icon_name(APP_ID);
        toolbar::install_css();
        settings::install_font_styles();
        settings::apply_color_scheme();
    });
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else if let Some(path) = &workspace_path {
            build_window(app, path.clone());
        } else {
            choose_workspace(app);
        }
    });

    app.run_with_args(&["notree"])
}

fn choose_workspace(app: &adw::Application) {
    let dialog = gtk::FileDialog::builder().title("选择工作区目录").build();
    let app = app.clone();
    let hold = app.hold();
    dialog.select_folder(
        None::<&gtk::Window>,
        None::<&gtk::gio::Cancellable>,
        move |result| {
            match result {
                Ok(folder) => match folder.path() {
                    Some(path) => build_window(&app, path),
                    None => show_error_window(&app, "请选择本地目录"),
                },
                Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
                Err(error) => show_error_window(&app, &error.to_string()),
            }
            drop(hold);
        },
    );
}

fn build_window(app: &adw::Application, workspace_path: PathBuf) {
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

    let open_notebook_button = gtk::Button::new();
    open_notebook_button.add_css_class("flat");
    open_notebook_button.set_tooltip_text(Some("打开已有笔记本"));
    let open_box = gtk::Box::new(Orientation::Horizontal, 6);
    open_box.append(&gtk::Image::from_icon_name("document-open-symbolic"));
    let open_label = gtk::Label::new(Some("打开"));
    open_box.append(&open_label);
    open_notebook_button.set_child(Some(&open_box));
    header.pack_start(&open_notebook_button);

    let new_notebook_button = gtk::Button::new();
    new_notebook_button.add_css_class("flat");
    new_notebook_button.set_tooltip_text(Some("新建空白笔记本"));
    let new_box = gtk::Box::new(Orientation::Horizontal, 6);
    new_box.append(&gtk::Image::from_icon_name("document-new-symbolic"));
    let new_label = gtk::Label::new(Some("新建"));
    new_box.append(&new_label);
    new_notebook_button.set_child(Some(&new_box));
    header.pack_start(&new_notebook_button);

    let git_button = gtk::Button::new();
    git_button.add_css_class("flat");
    git_button.set_tooltip_text(Some("Git 管理器"));
    let git_box = gtk::Box::new(Orientation::Horizontal, 6);
    git_box.append(&gtk::Image::from_icon_name("view-list-symbolic"));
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

    let settings_button = gtk::Button::from_icon_name("preferences-system-symbolic");
    settings_button.set_tooltip_text(Some("设置"));
    settings_button.add_css_class("flat");
    header.pack_end(&settings_button);

    header.pack_end(&save_button);
    header.pack_end(&fit);
    header.pack_end(&zoom_out);
    header.pack_end(&zoom_in);

    let canvas = NotreeCanvas::new();
    let inspector = Rc::new(Inspector::new(&canvas));
    {
        let inspector = inspector.clone();
        canvas.set_selection_changed_handler(move |node| {
            let keep = match (&node, inspector.current_selection()) {
                (Some(node), Some(editing)) => node.selection() == editing,
                _ => false,
            };
            if !keep {
                inspector.show_node(None);
            }
        });
    }
    {
        let inspector = inspector.clone();
        let canvas_for_checkpoint = canvas.clone();
        canvas.set_node_activated_handler(move |node| {
            canvas_for_checkpoint.push_undo_checkpoint();
            inspector.show_node(Some(node));
        });
    }

    let find_bar = {
        let provider_canvas = canvas.clone();
        let jump_canvas = canvas.clone();
        let close_canvas = canvas.clone();
        FindBar::new(
            move |query| {
                let query = query.to_lowercase();
                let Some(notebook) = provider_canvas.notebook() else {
                    return Vec::new();
                };
                notebook
                    .faces
                    .iter()
                    .filter(|face| face.title.to_lowercase().contains(&query))
                    .take(20)
                    .map(|face| FindItem {
                        id: face.id.clone(),
                        title: face.title.clone(),
                        kind: face_type_label(&face.kind).to_string(),
                    })
                    .collect()
            },
            move |id| {
                jump_canvas.focus_node(id);
                jump_canvas.grab_focus();
            },
            move || {
                close_canvas.grab_focus();
            },
        )
    };

    let canvas_overlay = gtk::Overlay::new();
    canvas_overlay.set_child(Some(&canvas));
    canvas_overlay.add_overlay(inspector.widget());
    canvas_overlay.add_overlay(find_bar.widget());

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

    let add_source_face: Rc<dyn Fn(PathBuf)> = {
        let canvas = canvas.clone();
        let root = workspace.root().to_path_buf();
        let toast_overlay = toast_overlay.clone();
        let window = window.clone();

        Rc::new(move |path: PathBuf| {
            let canvas = canvas.clone();
            let root = root.clone();
            let root_for_dialog = root.clone();
            let toast_overlay = toast_overlay.clone();
            source_dialog::present(
                window.upcast_ref::<gtk::Window>(),
                &root_for_dialog,
                &path,
                Rc::new(move |path, from, to, line_numbers| {
                    let Some(relative) = repo_relative(&root, &path) else {
                        toast(&toast_overlay, "源码引用只能指向工作区内的文件");
                        return;
                    };
                    let title = format!("{} · L{from}–{to}", file_stem(&path));
                    let rows = to.saturating_sub(from) + 1;
                    let height = canvas.source_face_height(rows);
                    canvas.add_face(
                        title,
                        FaceKind::Code {
                            path: relative,
                            start: Some(from),
                            end: Some(to),
                            revision: None,
                            language: None,
                            line_numbers,
                        },
                        560.0,
                        height,
                    );
                }),
            );
        })
    };

    {
        let bar = toolbar::build(
            &canvas,
            workspace.root(),
            window.upcast_ref::<gtk::Window>(),
            &toast_overlay,
            &add_source_face,
        );
        canvas_overlay.add_overlay(&bar);
    }

    {
        let toast_overlay = toast_overlay.clone();
        canvas.set_status_handler(move |message| toast(&toast_overlay, message));
    }

    {
        let window = window.clone();
        let root = workspace.root().to_path_buf();
        let toast_overlay = toast_overlay.clone();
        canvas.set_macro_handler(move |request| {
            present_macro_confirmation(
                window.upcast_ref::<gtk::Window>(),
                &root,
                request,
                &toast_overlay,
            );
        });
    }

    {
        let window = window.clone();
        let handler_canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        canvas.set_source_line_pick_handler(move |source_id, line| {
            present_source_line_picker(
                window.upcast_ref::<gtk::Window>(),
                &handler_canvas,
                &toast_overlay,
                &source_id,
                line,
            );
        });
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
    {
        let history_canvas = canvas.clone();
        let undo_button = undo_button.clone();
        let redo_button = redo_button.clone();
        canvas.set_history_changed_handler(move || {
            let can_undo = history_canvas.can_undo();
            let can_redo = history_canvas.can_redo();
            undo_button.set_sensitive(can_undo);
            redo_button.set_sensitive(can_redo);
        });
    }

    let current_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
    let base_title: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sidebar_refresh: Rc<RefCell<Option<RefreshFn>>> = Rc::new(RefCell::new(None));
    let git_window_slot: Rc<RefCell<Option<gtk::Window>>> = Rc::new(RefCell::new(None));
    let opened_observer: OpenObserver = Rc::new(RefCell::new(None));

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
        let opened_observer = opened_observer.clone();
        let workspace_root = workspace.root().to_path_buf();
        let workspace_name = workspace.display_name();

        Rc::new(move |path: PathBuf| match store::load(&path) {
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
                *current_path.borrow_mut() = Some(path.clone());
                if let Some(observer) = opened_observer.borrow().clone() {
                    observer(path);
                }
            }
            Err(error) => {
                eprintln!("打开 {} 失败：{error}", path.display());
                toast(&toast_overlay, format!("打开失败：{error}"));
            }
        })
    };

    let request_open_notebook: Rc<dyn Fn(PathBuf)> = {
        let window = window.clone();
        let canvas = canvas.clone();
        let save_current = save_current.clone();
        let open_notebook = open_notebook.clone();

        Rc::new(move |path: PathBuf| {
            let open_notebook = open_notebook.clone();
            let path_for_open = path.clone();
            with_unsaved_guard(
                window.upcast_ref::<gtk::Window>(),
                &canvas,
                save_current.clone(),
                Rc::new(move || open_notebook(path_for_open.clone())),
            );
        })
    };

    let open_face: Rc<dyn Fn(PathBuf, String)> = {
        let open_notebook = open_notebook.clone();
        let canvas = canvas.clone();
        let current_path = current_path.clone();
        let window = window.clone();
        let save_current = save_current.clone();

        Rc::new(move |path: PathBuf, face_id: String| {
            if current_path.borrow().as_deref() == Some(path.as_path()) {
                canvas.focus_face(&face_id);
                return;
            }

            let open_notebook = open_notebook.clone();
            let canvas_for_open = canvas.clone();
            let current_path = current_path.clone();
            let path_for_open = path.clone();
            let face_to_focus = face_id.clone();
            with_unsaved_guard(
                window.upcast_ref::<gtk::Window>(),
                &canvas,
                save_current.clone(),
                Rc::new(move || {
                    open_notebook(path_for_open.clone());
                    if current_path.borrow().as_deref() == Some(path_for_open.as_path()) {
                        canvas_for_open.focus_face(&face_to_focus);
                    }
                }),
            );
        })
    };

    let sidebar = Rc::new(Sidebar::new(
        workspace.root(),
        request_open_notebook.clone(),
        open_face.clone(),
        add_source_face.clone(),
    ));
    split.set_sidebar(Some(sidebar.widget()));
    *sidebar_refresh.borrow_mut() = Some(Rc::new({
        let sidebar = sidebar.clone();
        move || sidebar.refresh_notebooks()
    }));
    {
        let sidebar = sidebar.clone();
        *opened_observer.borrow_mut() = Some(Rc::new(move |path| {
            sidebar.set_current_notebook(Some(path));
        }));
    }

    {
        let window = window.clone();
        let root = workspace.root().to_path_buf();
        let toast_overlay = toast_overlay.clone();
        let request_open_notebook = request_open_notebook.clone();

        open_notebook_button.connect_clicked(move |_| {
            let request_open_notebook = request_open_notebook.clone();
            let toast_overlay = toast_overlay.clone();
            choose_notebook(window.upcast_ref::<gtk::Window>(), &root, move |path| {
                if !workspace::is_notebook_file(&path) {
                    toast(&toast_overlay, "请选择 .notree.xml 笔记本文件");
                    return;
                }
                request_open_notebook(path);
            });
        });
    }

    {
        let window = window.clone();
        let canvas = canvas.clone();
        let save_current = save_current.clone();
        let toast_overlay = toast_overlay.clone();
        let workspace = workspace.clone();
        let open_notebook = open_notebook.clone();
        let refresh_git = refresh_git.clone();

        new_notebook_button.connect_clicked(move |_| {
            let window_for_dialog = window.clone();
            let workspace = workspace.clone();
            let open_notebook = open_notebook.clone();
            let toast_overlay = toast_overlay.clone();
            let refresh_git = refresh_git.clone();
            let on_create: Rc<dyn Fn(String)> =
                Rc::new(
                    move |title: String| match create_notebook_file(&workspace, &title) {
                        Ok(path) => {
                            open_notebook(path);
                            refresh_git();
                            toast(&toast_overlay, "已新建笔记本");
                        }
                        Err(error) => toast(&toast_overlay, format!("新建失败：{error}")),
                    },
                );
            with_unsaved_guard(
                window.upcast_ref::<gtk::Window>(),
                &canvas,
                save_current.clone(),
                Rc::new(move || {
                    present_new_notebook(
                        window_for_dialog.upcast_ref::<gtk::Window>(),
                        on_create.clone(),
                    );
                }),
            );
        });
    }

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
        let settings_button = settings_button.clone();
        let canvas = canvas.clone();
        settings_button.connect_clicked(move |_| {
            let canvas = canvas.clone();
            settings::present(
                window.upcast_ref::<gtk::Window>(),
                Rc::new(move || canvas.queue_draw()),
            );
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
        let find_bar = find_bar.clone();
        let key_controller = gtk::EventControllerKey::new();
        key_controller.connect_key_pressed(move |_, key, _keycode, state| {
            let control = state.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gdk::ModifierType::SHIFT_MASK);

            if control && key == gdk::Key::f {
                find_bar.toggle();
                return glib::Propagation::Stop;
            }

            if !control {
                if key == gdk::Key::Delete && canvas.has_focus() {
                    if canvas.delete_selected() {
                        toast(&toast_overlay, "已删除选中项");
                    } else {
                        toast(&toast_overlay, "没有选中的项");
                    }
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    if find_bar.is_open() {
                        find_bar.close();
                    } else if canvas.clear_selection() {
                        toast(&toast_overlay, "已取消选择");
                    }
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Return && canvas.has_focus() {
                    if canvas.activate_selected() {
                        toast(&toast_overlay, "已打开检查器");
                    } else {
                        toast(&toast_overlay, "没有选中的项");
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
                    if let Some(count) = canvas.copy_code_selection() {
                        toast(&toast_overlay, format!("已复制 {count} 行源码"));
                    } else {
                        let count = canvas.selected_face_count();
                        if canvas.copy_selected() {
                            toast(&toast_overlay, format!("已复制 {count} 个面的 XML 片段"));
                        } else {
                            toast(&toast_overlay, "没有可复制的选中项");
                        }
                    }
                    glib::Propagation::Stop
                }
                gdk::Key::x | gdk::Key::X if canvas.has_focus() => {
                    let count = canvas.selected_face_count();
                    if canvas.copy_selected() {
                        canvas.delete_selected();
                        toast(&toast_overlay, format!("已剪切 {count} 个面"));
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

fn with_unsaved_guard(
    parent: &gtk::Window,
    canvas: &NotreeCanvas,
    save_current: SaveFn,
    on_proceed: Rc<dyn Fn()>,
) {
    if !canvas.is_dirty() {
        on_proceed();
        return;
    }

    let dialog = adw::AlertDialog::new(
        Some("有未保存的更改"),
        Some("打开或新建其他笔记本前，要保存当前笔记本的更改吗？"),
    );
    dialog.add_response("cancel", "取消");
    dialog.add_response("discard", "放弃更改");
    dialog.add_response("save", "保存并继续");
    dialog.set_response_appearance("discard", adw::ResponseAppearance::Destructive);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");

    let save_for_dialog = save_current.clone();
    let proceed_for_save = on_proceed.clone();
    let proceed_for_discard = on_proceed;
    dialog.connect_response(None, move |_, response| match response {
        "save" => {
            if save_for_dialog() {
                proceed_for_save();
            }
        }
        "discard" => proceed_for_discard(),
        _ => {}
    });
    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
}

fn choose_notebook(parent: &gtk::Window, root: &Path, callback: impl Fn(PathBuf) + 'static) {
    let dialog = gtk::FileDialog::builder()
        .title("打开笔记本")
        .modal(true)
        .build();
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Notree 笔记本"));
    filter.add_suffix("xml");
    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));
    dialog.set_default_filter(Some(&filter));
    dialog.set_initial_folder(Some(&gtk::gio::File::for_path(root)));

    let parent = parent.clone();
    dialog.open(
        Some(&parent),
        None::<&gtk::gio::Cancellable>,
        move |result| {
            if let Ok(file) = result
                && let Some(path) = file.path()
            {
                callback(path);
            }
        },
    );
}

fn present_new_notebook(parent: &gtk::Window, on_create: Rc<dyn Fn(String)>) {
    let dialog = adw::AlertDialog::new(
        Some("新建笔记本"),
        Some("空白笔记本将保存在当前仓库的 docs/ 目录中。"),
    );
    let entry = gtk::Entry::new();
    entry.set_text("新笔记本");
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "取消");
    dialog.add_response("create", "创建");
    dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("create"));
    dialog.set_close_response("cancel");

    let on_create = on_create.clone();
    let entry_for_dialog = entry.clone();
    dialog.connect_response(None, move |_, response| {
        if response == "create" {
            let title = entry_for_dialog.text().trim().to_string();
            on_create(if title.is_empty() {
                "新笔记本".to_string()
            } else {
                title
            });
        }
    });

    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
    entry.grab_focus();
    entry.select_region(0, -1);
}

fn create_notebook_file(workspace: &Workspace, title: &str) -> Result<PathBuf, String> {
    let docs = workspace
        .ensure_docs_dir()
        .map_err(|error| format!("无法创建 docs/：{error}"))?;
    let title = title.trim();
    let title = if title.is_empty() {
        "新笔记本"
    } else {
        title
    };
    let stem = sanitize_file_stem(title);
    let mut candidate = docs.join(format!("{stem}.notree.xml"));
    let mut index = 2u32;
    while candidate.exists() {
        candidate = docs.join(format!("{stem}-{index}.notree.xml"));
        index += 1;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let notebook = Notebook {
        version: FORMAT_VERSION,
        id: format!("nb_{}_{}", now.as_secs(), now.subsec_millis()),
        title: title.to_string(),
        faces: Vec::new(),
        frames: Vec::new(),
        connectors: Vec::new(),
    };
    store::save_atomic(&candidate, &notebook).map_err(|error| error.to_string())?;
    Ok(candidate)
}

fn sanitize_file_stem(title: &str) -> String {
    let mut stem: String = title
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    stem = stem.trim_matches('-').to_string();
    let stem: String = stem.chars().take(48).collect();
    if stem.is_empty() {
        "notebook".to_string()
    } else {
        stem
    }
}

fn repo_relative(root: &std::path::Path, path: &std::path::Path) -> Option<String> {
    use std::path::Component;
    let relative = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?.to_string()),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn file_stem(path: &std::path::Path) -> String {
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "源码".to_string())
}

fn present_macro_confirmation(
    parent: &gtk::Window,
    root: &Path,
    request: MacroRequest,
    toast_overlay: &adw::ToastOverlay,
) {
    let title = &request.title;
    let dialog = adw::AlertDialog::new(
        Some("确认执行宏命令"),
        Some(&format!(
            "宏「{title}」将在工作区根目录\n{}\n执行以下命令：",
            root.display()
        )),
    );
    let command_view = gtk::TextView::new();
    command_view.set_editable(false);
    command_view.set_monospace(true);
    command_view.add_css_class("notree-code");
    command_view.set_wrap_mode(gtk::WrapMode::WordChar);
    command_view.set_left_margin(10);
    command_view.set_right_margin(10);
    command_view.set_top_margin(8);
    command_view.set_bottom_margin(8);
    command_view.buffer().set_text(&request.command);
    let command_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(120)
        .max_content_height(240)
        .child(&command_view)
        .build();
    command_scroller.add_css_class("frame");
    dialog.set_extra_child(Some(&command_scroller));
    dialog.add_response("cancel", "取消");
    dialog.add_response("run", "执行命令");
    dialog.set_response_appearance("run", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let parent_for_response = parent.clone();
    let root = root.to_path_buf();
    let toast_overlay = toast_overlay.clone();
    dialog.connect_response(None, move |_, response| {
        if response == "run" {
            run_macro_command(&parent_for_response, &root, request.clone(), &toast_overlay);
        }
    });
    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
}

fn run_macro_command(
    parent: &gtk::Window,
    root: &Path,
    request: MacroRequest,
    toast_overlay: &adw::ToastOverlay,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let root_for_thread = root.to_path_buf();
    let command_for_thread = request.command.clone();
    std::thread::spawn(move || {
        let result = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command_for_thread)
            .current_dir(&root_for_thread)
            .output();
        let _ = sender.send(result);
    });

    let toast_message = adw::Toast::new("正在执行宏命令…");
    toast_message.set_timeout(2);
    toast_overlay.add_toast(toast_message);

    let parent = parent.clone();
    let toast_overlay = toast_overlay.clone();
    glib::timeout_add_local(
        std::time::Duration::from_millis(100),
        move || match receiver.try_recv() {
            Ok(result) => {
                show_macro_result(&parent, &request, result, &toast_overlay);
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                show_macro_result(
                    &parent,
                    &request,
                    Err(std::io::Error::other("命令执行线程意外结束")),
                    &toast_overlay,
                );
                glib::ControlFlow::Break
            }
        },
    );
}

fn show_macro_result(
    parent: &gtk::Window,
    request: &MacroRequest,
    result: std::io::Result<std::process::Output>,
    toast_overlay: &adw::ToastOverlay,
) {
    let (success, detail, output) = match result {
        Ok(output) => {
            let mut combined = String::new();
            combined.push_str(&String::from_utf8_lossy(&output.stdout));
            if !output.stderr.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(&String::from_utf8_lossy(&output.stderr));
            }
            if combined.chars().count() > 12_000 {
                combined = combined.chars().take(12_000).collect();
                combined.push_str("\n…（输出已截断）");
            }
            if combined.trim().is_empty() {
                combined.push_str("（命令没有输出）");
            }
            let success = output.status.success();
            let detail = match output.status.code() {
                Some(code) => format!("退出码：{code}"),
                None => output.status.to_string(),
            };
            (success, detail, combined)
        }
        Err(error) => (false, error.to_string(), String::new()),
    };

    request.finish(success);
    let title = &request.title;
    let dialog = adw::AlertDialog::new(
        Some(if success {
            "宏执行完成"
        } else {
            "宏执行失败"
        }),
        Some(&format!("{title}\n{detail}")),
    );
    if !output.is_empty() {
        let output_view = gtk::TextView::new();
        output_view.set_editable(false);
        output_view.set_monospace(true);
        output_view.add_css_class("notree-code");
        output_view.set_wrap_mode(gtk::WrapMode::WordChar);
        output_view.set_left_margin(10);
        output_view.set_right_margin(10);
        output_view.set_top_margin(8);
        output_view.set_bottom_margin(8);
        output_view.buffer().set_text(&output);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .min_content_height(140)
            .max_content_height(360)
            .child(&output_view)
            .build();
        scroller.add_css_class("frame");
        dialog.set_extra_child(Some(&scroller));
    }
    dialog.add_response("close", "关闭");
    dialog.set_default_response(Some("close"));
    dialog.set_close_response("close");
    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
    toast(
        toast_overlay,
        if success {
            "宏执行完成"
        } else {
            "宏执行失败，请查看输出"
        },
    );
}

fn present_source_line_picker(
    parent: &gtk::Window,
    canvas: &NotreeCanvas,
    toast_overlay: &adw::ToastOverlay,
    source_id: &str,
    line: u32,
) {
    let Some(notebook) = canvas.notebook() else {
        return;
    };
    let mut targets: Vec<(String, String)> = Vec::new();
    for face in &notebook.faces {
        if face.id == source_id {
            continue;
        }
        targets.push((
            face.id.clone(),
            format!("{} · {}", face.title, face_type_label(&face.kind)),
        ));
    }
    for frame in &notebook.frames {
        let members = if frame.members.is_empty() {
            String::new()
        } else {
            format!(" · {} 个节点", frame.members.len())
        };
        targets.push((frame.id.clone(), format!("{} · 区域{members}", frame.title)));
    }

    if targets.is_empty() {
        toast(toast_overlay, "没有可建立引用的资源面或区域");
        return;
    }

    let labels: Vec<&str> = targets.iter().map(|(_, label)| label.as_str()).collect();
    let dropdown = gtk::DropDown::from_strings(&labels);
    dropdown.set_selected(0);
    dropdown.set_hexpand(true);

    let dialog = adw::AlertDialog::new(
        Some("建立源码高亮引用"),
        Some(&format!(
            "选择第 {line} 行要引用的资源面或区域。建立后行号会高亮，Ctrl+左键可跳转。"
        )),
    );
    dialog.set_extra_child(Some(&dropdown));
    dialog.add_response("cancel", "取消");
    dialog.add_response("link", "建立引用");
    dialog.set_response_appearance("link", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("link"));
    dialog.set_close_response("cancel");

    let canvas = canvas.clone();
    let toast_overlay = toast_overlay.clone();
    let source_id = source_id.to_string();
    dialog.connect_response(None, move |_, response| {
        if response == "link" {
            let index = dropdown.selected() as usize;
            let Some((target_id, _)) = targets.get(index) else {
                return;
            };
            if canvas.create_line_reference(&source_id, line, target_id) {
                toast(&toast_overlay, "已建立源码行引用");
            } else {
                toast(&toast_overlay, "无法建立引用");
            }
        }
    });
    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
}

fn face_type_label(kind: &notree_core::FaceKind) -> &'static str {
    match kind {
        notree_core::FaceKind::Note { .. } => "笔记",
        notree_core::FaceKind::Code { .. } => "源码",
        notree_core::FaceKind::Image { .. } => "图片",
        notree_core::FaceKind::Pdf { .. } => "PDF",
        notree_core::FaceKind::Web { .. } => "网页",
        notree_core::FaceKind::Macro { .. } => "宏",
    }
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
