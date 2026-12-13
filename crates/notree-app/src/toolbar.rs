//! 画布工具栏：在视口中心添加各种面、区域和连线，或删除选中项。

use std::path::{Component, Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;
use gtk::{Orientation, gdk};
use libadwaita as adw;
use notree_core::{FaceKind, ImageFit};

use crate::canvas::NotreeCanvas;

const IMAGE_SUFFIXES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "tiff"];
const PDF_SUFFIXES: &[&str] = &["pdf"];

pub fn build(
    canvas: &NotreeCanvas,
    workspace_root: &Path,
    window: &gtk::Window,
    toast_overlay: &adw::ToastOverlay,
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

    let code = tool_button("text-x-script-symbolic", "引用工作区里的源码文件");
    {
        let canvas = canvas.clone();
        let root = workspace_root.to_path_buf();
        let window = window.clone();
        let toast_overlay = toast_overlay.clone();
        code.connect_clicked(move |_| {
            let canvas = canvas.clone();
            let root_for_pick = root.clone();
            let toast_overlay = toast_overlay.clone();
            choose_file(&window, &root, "选择源码文件", None, move |path| {
                let Some(relative) = repo_relative(&root_for_pick, &path) else {
                    toast(&toast_overlay, "源码面只能引用工作区内的文件");
                    return;
                };
                let title = file_stem(&path);
                if canvas
                    .add_face(
                        title,
                        FaceKind::Code {
                            path: relative,
                            start: None,
                            end: None,
                            revision: None,
                            language: None,
                        },
                        480.0,
                        340.0,
                    )
                    .is_none()
                {
                    toast(&toast_overlay, "还没有打开的笔记本");
                }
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

    let pdf = tool_button("application-pdf-symbolic", "导入 PDF 并添加 PDF 页面");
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

    let web = tool_button("web-browser-symbolic", "导入网页静态快照");
    {
        let canvas = canvas.clone();
        let root = workspace_root.to_path_buf();
        let window = window.clone();
        let toast_overlay = toast_overlay.clone();
        web.connect_clicked(move |_| {
            let canvas = canvas.clone();
            let root = root.clone();
            let root_for_copy = root.clone();
            let toast_overlay = toast_overlay.clone();
            choose_file(
                &window,
                &root,
                "选择网页快照图片",
                Some(("图片快照", IMAGE_SUFFIXES)),
                move |path| match copy_asset(&root_for_copy, &path, "web") {
                    Ok(relative) => {
                        let title = format!("网页快照 · {}", file_name(&path));
                        canvas.add_face(
                            title,
                            FaceKind::Web {
                                url: "https://example.com".to_string(),
                                snapshot: Some(relative),
                            },
                            540.0,
                            400.0,
                        );
                    }
                    Err(error) => toast(&toast_overlay, &format!("导入网页快照失败：{error}")),
                },
            );
        });
    }

    let frame = tool_button("window-new-symbolic", "添加区域");
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        frame.connect_clicked(move |_| {
            if canvas.add_frame("新区域", 520.0, 360.0).is_none() {
                toast(&toast_overlay, "还没有打开的笔记本");
            }
        });
    }

    let connector = tool_button("insert-link-symbolic", "从选中面开始连线：再点击另一个面");
    {
        let canvas = canvas.clone();
        connector.connect_clicked(move |_| {
            canvas.begin_connector();
        });
    }

    let delete = tool_button("edit-delete-symbolic", "删除选中的面");
    {
        let canvas = canvas.clone();
        let toast_overlay = toast_overlay.clone();
        delete.connect_clicked(move |_| {
            if canvas.delete_selected() {
                toast(&toast_overlay, "已删除选中的面");
            } else {
                toast(&toast_overlay, "没有选中的面");
            }
        });
    }

    for button in [&note, &code, &image, &pdf, &web, &frame, &connector] {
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

fn repo_relative(root: &Path, path: &Path) -> Option<String> {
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
             background: alpha(@headerbar_bg_color, 0.94); \
             border: 1px solid alpha(@borders, 0.9); \
             border-radius: 12px; \
             padding: 4px; \
             box-shadow: 0 2px 8px alpha(black, 0.22); \
         } \
         .canvas-toolbar button { \
             min-width: 30px; \
             min-height: 30px; \
             padding: 2px; \
         } \
         .inspector-language dropdown { min-height: 30px; }",
    );
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().expect("GTK 初始化后应有显示器"),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
