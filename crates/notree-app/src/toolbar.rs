//! 画布工具栏：在视口中心添加各种面、区域和连线，或删除选中项。

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use gtk::{Orientation, gdk};
use libadwaita as adw;
use libadwaita::prelude::*;
use notree_core::{FaceKind, ImageFit};

use crate::canvas::NotreeCanvas;

const IMAGE_SUFFIXES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "tiff"];
const PDF_SUFFIXES: &[&str] = &["pdf"];

pub fn build(
    canvas: &NotreeCanvas,
    workspace_root: &Path,
    window: &gtk::Window,
    toast_overlay: &adw::ToastOverlay,
    on_add_source: &Rc<dyn Fn(PathBuf)>,
) -> gtk::Box {
    let bar = gtk::Box::new(Orientation::Horizontal, 2);
    bar.add_css_class("canvas-toolbar");
    bar.set_halign(gtk::Align::Center);
    bar.set_valign(gtk::Align::End);
    bar.set_margin_bottom(56);

    let note = tool_button("text-x-generic-symbolic", "添加笔记面");
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        note.connect_clicked(move |_| {
            if canvas
                .add_face(
                    "新笔记",
                    FaceKind::Note {
                        markdown: "# 新笔记\n\n在这里写下想法；双击面打开编辑器。".to_string(),
                    },
                    380.0,
                    260.0,
                )
                .is_none()
            {
                toast(&toast_overlay, "还没有打开的笔记本");
            }
        });
    }

    let code = tool_button("text-editor-symbolic", "引用工作区源码并选择行范围");
    {
        let root = workspace_root.to_path_buf();
        let window = window.clone();
        let on_add_source = on_add_source.clone();
        code.connect_clicked(move |_| {
            let on_add_source = on_add_source.clone();
            choose_file(&window, &root, "选择源码文件", None, move |path| {
                on_add_source(path);
            });
        });
    }

    let image = tool_button("image-x-generic-symbolic", "导入图片并添加图片面");
    {
        let canvas = canvas.clone();
        let root = workspace_root.to_path_buf();
        let window = window.clone();
        let toast_overlay = toast_overlay.clone();
        image.connect_clicked(move |_| {
            let canvas = canvas.clone();
            let root = root.clone();
            let root_for_copy = root.clone();
            let toast_overlay = toast_overlay.clone();
            choose_file(
                &window,
                &root,
                "选择图片",
                Some(("图片", IMAGE_SUFFIXES)),
                move |path| match copy_asset(&root_for_copy, &path, "images") {
                    Ok(relative) => {
                        let title = file_stem(&path);
                        canvas.add_face(
                            title,
                            FaceKind::Image {
                                path: relative,
                                fit: ImageFit::Contain,
                            },
                            440.0,
                            320.0,
                        );
                    }
                    Err(error) => toast(&toast_overlay, &format!("导入图片失败：{error}")),
                },
            );
        });
    }

    let pdf = tool_button("view-paged-symbolic", "导入 PDF 并添加 PDF 页面");
    {
        let canvas = canvas.clone();
        let root = workspace_root.to_path_buf();
        let window = window.clone();
        let toast_overlay = toast_overlay.clone();
        pdf.connect_clicked(move |_| {
            let canvas = canvas.clone();
            let root = root.clone();
            let root_for_copy = root.clone();
            let toast_overlay = toast_overlay.clone();
            choose_file(
                &window,
                &root,
                "选择 PDF",
                Some(("PDF", PDF_SUFFIXES)),
                move |path| match copy_asset(&root_for_copy, &path, "pdf") {
                    Ok(relative) => {
                        let title = file_stem(&path);
                        canvas.add_face(
                            title,
                            FaceKind::Pdf {
                                path: relative,
                                page: 1,
                            },
                            500.0,
                            620.0,
                        );
                    }
                    Err(error) => toast(&toast_overlay, &format!("导入 PDF 失败：{error}")),
                },
            );
        });
    }

    let web = tool_button(
        "web-browser-symbolic",
        "添加直连网页（浏览器 UA 抓取标题与正文）",
    );
    {
        let canvas = canvas.clone();
        let window = window.clone();
        let toast_overlay = toast_overlay.clone();
        web.connect_clicked(move |_| {
            let canvas = canvas.clone();
            let toast_overlay = toast_overlay.clone();
            prompt_url(&window, move |url| {
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    toast(&toast_overlay, "网页地址必须以 http:// 或 https:// 开头");
                    return;
                }
                let title = format!("网页 · {}", url_host(&url));
                canvas.add_face(
                    title,
                    FaceKind::Web {
                        url,
                        snapshot: None,
                    },
                    540.0,
                    400.0,
                );
            });
        });
    }

    let macro_button = tool_button(
        "utilities-terminal-symbolic",
        "添加宏命令按钮；双击面在检查器中开启并填写命令",
    );
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        macro_button.connect_clicked(move |_| {
            if canvas
                .add_face(
                    "宏命令",
                    FaceKind::Macro {
                        enabled: false,
                        command: String::new(),
                    },
                    340.0,
                    220.0,
                )
                .is_none()
            {
                toast(&toast_overlay, "还没有打开的笔记本");
            }
        });
    }

    let frame = tool_button(
        "window-new-symbolic",
        "添加区域；双击区域设置标题并勾选吸收的节点",
    );
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        frame.connect_clicked(move |_| {
            if canvas.add_frame("新区域", 520.0, 360.0).is_none() {
                toast(&toast_overlay, "还没有打开的笔记本");
            }
        });
    }

    let connector = tool_button(
        "insert-link-symbolic",
        "从选中面或区域开始连线；先点源码行可锚定该行",
    );
    {
        let canvas = canvas.clone();
        connector.connect_clicked(move |_| {
            canvas.begin_connector();
        });
    }

    let delete = tool_button("edit-delete-symbolic", "删除选中的面、区域或连线");
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        delete.connect_clicked(move |_| {
            if canvas.delete_selected() {
                toast(&toast_overlay, "已删除选中项");
            } else {
                toast(&toast_overlay, "没有选中的项");
            }
        });
    }

    for button in [
        &note,
        &code,
        &image,
        &pdf,
        &web,
        &macro_button,
        &frame,
        &connector,
    ] {
        bar.append(button);
    }

    let separator = gtk::Separator::new(Orientation::Vertical);
    separator.set_margin_top(6);
    separator.set_margin_bottom(6);
    separator.set_margin_start(4);
    separator.set_margin_end(4);
    bar.append(&separator);
    bar.append(&delete);

    bar
}

fn tool_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(tooltip));
    button.add_css_class("flat");
    button
}

fn prompt_url(parent: &gtk::Window, on_url: impl Fn(String) + 'static) {
    let dialog = adw::AlertDialog::new(
        Some("添加网页"),
        Some("使用浏览器 UA 抓取标题与正文文本，不加载浏览器引擎。"),
    );
    let entry = gtk::Entry::new();
    entry.set_text("https://example.com");
    entry.set_margin_top(8);
    entry.set_margin_bottom(8);
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "取消");
    dialog.add_response("add", "添加");
    dialog.set_response_appearance("add", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("add"));
    dialog.set_close_response("cancel");

    let entry_for_dialog = entry.clone();
    dialog.connect_response(None, move |_, response| {
        if response == "add" {
            on_url(entry_for_dialog.text().trim().to_string());
        }
    });

    dialog.present(Some(parent.upcast_ref::<gtk::Widget>()));
    entry.grab_focus();
    entry.select_region(0, -1);
}

fn url_host(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .trim_start_matches("www.");
    if host.is_empty() {
        "网页".to_string()
    } else {
        host.to_string()
    }
}

fn choose_file<F>(
    parent: &gtk::Window,
    root: &Path,
    title: &str,
    filter: Option<(&str, &[&str])>,
    callback: F,
) where
    F: Fn(PathBuf) + 'static,
{
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();

    if let Some((filter_name, suffixes)) = filter {
        let file_filter = gtk::FileFilter::new();
        file_filter.set_name(Some(filter_name));
        for suffix in suffixes {
            file_filter.add_suffix(suffix);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&file_filter);
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&file_filter));
    }

    dialog.set_initial_folder(Some(&gio::File::for_path(root)));
    let parent = parent.clone();
    dialog.open(Some(&parent), None::<&gio::Cancellable>, move |result| {
        if let Ok(file) = result
            && let Some(path) = file.path()
        {
            callback(path);
        }
    });
}

fn copy_asset(root: &Path, source: &Path, category: &str) -> Result<String, String> {
    if !source.is_file() {
        return Err("所选路径不是文件".to_string());
    }

    let directory = root.join("docs").join("assets").join(category);
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("无法创建 {}：{error}", directory.display()))?;

    let raw_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "asset".to_string());
    let safe_name = sanitize_name(&raw_name);
    let (stem, extension) = match safe_name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => {
            (stem.to_string(), Some(extension.to_string()))
        }
        _ => (safe_name, None),
    };

    let mut candidate = directory.join(match &extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.clone(),
    });
    let mut index = 1u32;
    while candidate.exists() {
        let name = match &extension {
            Some(extension) => format!("{stem}-{index}.{extension}"),
            None => format!("{stem}-{index}"),
        };
        candidate = directory.join(name);
        index += 1;
    }

    std::fs::copy(source, &candidate).map_err(|error| {
        format!(
            "无法复制 {} 到 {}：{error}",
            source.display(),
            candidate.display()
        )
    })?;

    let name = candidate
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "asset".to_string());
    Ok(format!("docs/assets/{category}/{name}"))
}

fn sanitize_name(name: &str) -> String {
    let mut sanitized: String = name
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect();
    if sanitized.trim_matches('.').is_empty() {
        sanitized = "asset".to_string();
    }
    sanitized
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "资源".to_string())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| file_name(path))
}

fn toast(overlay: &adw::ToastOverlay, message: &str) {
    let toast = adw::Toast::new(message);
    toast.set_timeout(4);
    overlay.add_toast(toast);
}

/// 工具栏和检查器共用的轻量样式。
pub fn install_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(
        ".canvas-toolbar { \
             background-color: alpha(@window_bg_color, 0.72); \
             background-image: linear-gradient(to bottom, alpha(@window_fg_color, 0.11), alpha(@window_fg_color, 0.02) 38%, alpha(@window_fg_color, 0.055)); \
             border: 1px solid alpha(@window_fg_color, 0.17); \
             border-radius: 14px; \
             padding: 5px; \
             backdrop-filter: blur(24px) saturate(1.15); \
             box-shadow: 0 8px 24px alpha(black, 0.26), inset 0 1px alpha(white, 0.14); \
         } \
         .canvas-toolbar button { \
             min-width: 30px; \
             min-height: 30px; \
             padding: 2px; \
             border-radius: 8px; \
         } \
         .canvas-toolbar separator { \
             background: alpha(@window_fg_color, 0.12); \
         } \
         .find-bar { \
             background-color: alpha(@headerbar_bg_color, 0.97); \
             border-bottom: 1px solid alpha(@window_fg_color, 0.10); \
         } \
         .find-bar list { background: transparent; } \
         .find-bar button.find-selected { background-color: alpha(@accent_bg_color, 0.18); } \
         .inspector-language dropdown { min-height: 30px; }",
    );
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("GTK 初始化后应有显示器"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
