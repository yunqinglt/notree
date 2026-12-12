//! 应用窗口与全局交互。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use notree_core::{Workspace, store};

use crate::canvas::NotreeCanvas;
use crate::sidebar;

const APP_ID: &str = "io.github.yunqinglt.Notree";

pub fn run(workspace_path: PathBuf) -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();

    app.connect_activate(move |app| {
        build_window(app, workspace_path.clone());
    });

    app.run_with_args(&["notree"])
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

    let canvas = NotreeCanvas::new();

    let zoom_in = gtk::Button::from_icon_name("zoom-in-symbolic");
    zoom_in.set_tooltip_text(Some("放大"));
    zoom_in.add_css_class("flat");

    let zoom_out = gtk::Button::from_icon_name("zoom-out-symbolic");
    zoom_out.set_tooltip_text(Some("缩小"));
    zoom_out.add_css_class("flat");

    let fit = gtk::Button::from_icon_name("zoom-fit-best-symbolic");
    fit.set_tooltip_text(Some("适应画布"));
    fit.add_css_class("flat");

    let save = gtk::Button::from_icon_name("document-save-symbolic");
    save.set_tooltip_text(Some("保存（Ctrl+S）"));
    save.add_css_class("flat");

    header.pack_end(&save);
    header.pack_end(&fit);
    header.pack_end(&zoom_out);
    header.pack_end(&zoom_in);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);

    let split = adw::OverlaySplitView::new();
    split.set_show_sidebar(true);
    split.set_sidebar_position(gtk::PackType::Start);
    split.set_sidebar_width_fraction(0.23);
    split.set_content(Some(&canvas));
    toolbar.set_content(Some(&split));

    let toast_overlay = adw::ToastOverlay::new();
    toast_overlay.set_child(Some(&toolbar));
    window.set_content(Some(&toast_overlay));

    let current_path: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));

    let save_current: Rc<dyn Fn()> = {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        let current_path = current_path.clone();

        Rc::new(move || {
            let Some(path) = current_path.borrow().clone() else {
                toast(&toast_overlay, "还没有打开的笔记本");
                return;
            };
            let Some(notebook) = canvas.notebook() else {
                toast(&toast_overlay, "没有可保存的内容");
                return;
            };

            match store::save_atomic(&path, &notebook) {
                Ok(()) => {
                    canvas.mark_clean();
                    toast(&toast_overlay, "已保存");
                }
                Err(error) => {
                    eprintln!("保存 {} 失败：{error}", path.display());
                    toast(&toast_overlay, format!("保存失败：{error}"));
                }
            }
        })
    };

    let open_notebook: Rc<dyn Fn(PathBuf)> = {
        let canvas = canvas.clone();
        let window_title = window_title.clone();
        let toast_overlay = toast_overlay.clone();
        let current_path = current_path.clone();
        let workspace_root = workspace.root().to_path_buf();
        let workspace_name = workspace.display_name();
        let save_before_open = save_current.clone();

        Rc::new(move |path: PathBuf| {
            if canvas.is_dirty() {
                save_before_open();
            }

            match store::load(&path) {
                Ok(notebook) => {
                    let relative = path
                        .strip_prefix(&workspace_root)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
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

    let sidebar = sidebar::build(workspace.root(), open_notebook.clone());
    split.set_sidebar(Some(&sidebar));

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
        zoom_in.connect_clicked(move |_| canvas.zoom_in());
    }
    {
        let canvas = canvas.clone();
        zoom_out.connect_clicked(move |_| canvas.zoom_out());
    }
    {
        let canvas = canvas.clone();
        fit.connect_clicked(move |_| canvas.fit_view());
    }
    {
        let save_current = save_current.clone();
        save.connect_clicked(move |_| save_current());
    }

    {
        let save_current = save_current.clone();
        let canvas = canvas.clone();
        let key_controller = gtk::EventControllerKey::new();
        key_controller.connect_key_pressed(move |_, key, _keycode, state| {
            if !state.contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }

            match key {
                gdk::Key::s => {
                    save_current();
                    glib::Propagation::Stop
                }
                gdk::Key::plus | gdk::Key::equal => {
                    canvas.zoom_in();
                    glib::Propagation::Stop
                }
                gdk::Key::minus => {
                    canvas.zoom_out();
                    glib::Propagation::Stop
                }
                gdk::Key::_0 => {
                    canvas.fit_view();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(key_controller);
    }

    let notebooks = workspace.notebook_files();
    if let Some(path) = notebooks
        .iter()
        .find(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().contains("architecture"))
                .unwrap_or(false)
        })
        .or_else(|| notebooks.first())
    {
        open_notebook(path.clone());
    } else {
        window_title.set_subtitle(&format!("{} · 没有笔记本", workspace.display_name()));
    }

    window.present();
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
