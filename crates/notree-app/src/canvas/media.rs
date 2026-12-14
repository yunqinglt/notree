use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, gdk, glib, pango};
use notree_core::{Face, FaceKind, ImageFit, Rect, paths};

use super::geometry::set_color;
use super::imp;
use super::render::{Palette, append_texture_with_fit, draw_web_page};
use super::text::show_layout;
use crate::{markdown, web};

#[derive(Clone)]
pub(super) enum WebFetchState {
    Loading,
    Ready(Rc<web::WebPage>),
    Failed(String),
}

pub(super) enum FaceMedia {
    None,
    Image {
        texture: std::result::Result<gdk::Texture, String>,
        fit: ImageFit,
    },
    Pdf {
        texture: std::result::Result<gdk::Texture, String>,
    },
    Web {
        url: String,
        snapshot: Option<std::result::Result<gdk::Texture, String>>,
        fetch: WebFetchState,
    },
}

impl FaceMedia {
    pub(super) fn reference_ok(&self) -> Option<bool> {
        match self {
            Self::None => None,
            Self::Image { texture, .. } | Self::Pdf { texture } => Some(texture.is_ok()),
            Self::Web {
                fetch, snapshot, ..
            } => Some(
                !matches!(fetch, WebFetchState::Failed(_)) && !matches!(snapshot, Some(Err(_))),
            ),
        }
    }
}

impl imp::NotreeCanvas {
    fn ensure_web_fetch(&self, url: &str) -> WebFetchState {
        if let Some(state) = self.web_pages.borrow().get(url).cloned() {
            return state;
        }
        self.web_pages
            .borrow_mut()
            .insert(url.to_string(), WebFetchState::Loading);

        let url_for_thread = url.to_string();
        let url_for_cache = url.to_string();
        let weak = self.obj().downgrade();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(web::fetch(&url_for_thread));
        });

        glib::timeout_add_local(std::time::Duration::from_millis(80), move || match receiver
            .try_recv()
        {
            Ok(result) => {
                if let Some(canvas) = weak.upgrade() {
                    let state = match result {
                        Ok(page) => WebFetchState::Ready(Rc::new(page)),
                        Err(error) => WebFetchState::Failed(error),
                    };
                    canvas
                        .imp()
                        .web_pages
                        .borrow_mut()
                        .insert(url_for_cache.clone(), state);
                    canvas.queue_draw();
                }
                glib::ControlFlow::Break
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(canvas) = weak.upgrade() {
                    canvas.imp().web_pages.borrow_mut().insert(
                        url_for_cache.clone(),
                        WebFetchState::Failed("网页抓取线程意外结束".to_string()),
                    );
                    canvas.queue_draw();
                }
                glib::ControlFlow::Break
            }
        });

        WebFetchState::Loading
    }

    fn load_texture(
        &self,
        full: &Path,
        key: String,
        label: &str,
    ) -> std::result::Result<gdk::Texture, String> {
        if let Some(cached) = self.textures.borrow().get(&key).cloned() {
            return Ok(cached);
        }
        let texture = gdk::Texture::from_filename(full)
            .map_err(|error| format!("无法加载 {label}：{error}"))?;
        self.textures.borrow_mut().insert(key, texture.clone());
        Ok(texture)
    }

    fn image_texture(&self, path: &str) -> std::result::Result<gdk::Texture, String> {
        let root = self
            .workspace_root
            .borrow()
            .clone()
            .ok_or_else(|| "没有工作区根目录".to_string())?;
        let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
        let key = format!("image:{}", full.to_string_lossy());
        self.load_texture(&full, key, path)
    }

    fn pdf_texture(&self, path: &str, page: u32) -> std::result::Result<gdk::Texture, String> {
        let root = self
            .workspace_root
            .borrow()
            .clone()
            .ok_or_else(|| "没有工作区根目录".to_string())?;
        let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
        let modified = std::fs::metadata(&full)
            .and_then(|metadata| metadata.modified())
            .map(|time| {
                time.duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_nanos())
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        let key = format!("pdf:{}:{page}:{modified}", full.to_string_lossy());

        let cache_dir = glib::user_cache_dir().join("notree").join("pdf");
        std::fs::create_dir_all(&cache_dir)
            .map_err(|error| format!("无法创建 PDF 缓存目录：{error}"))?;

        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        let prefix = cache_dir.join(format!("{:016x}-p{page}", hasher.finish()));
        let rendered = prefix.with_extension("png");
        if !rendered.exists() {
            let output = Command::new("pdftoppm")
                .arg("-png")
                .arg("-r")
                .arg("110")
                .arg("-f")
                .arg(page.to_string())
                .arg("-l")
                .arg(page.to_string())
                .arg("-singlefile")
                .arg(&full)
                .arg(&prefix)
                .output()
                .map_err(|error| format!("无法运行 pdftoppm：{error}（请安装 poppler）"))?;
            if !output.status.success() || !rendered.exists() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(format!("无法渲染 {path} 第 {page} 页：{}", stderr.trim()));
            }
        }

        self.load_texture(&rendered, key, &format!("{path} 第 {page} 页"))
    }

    pub(super) fn face_media(&self, face: &Face) -> FaceMedia {
        match &face.kind {
            FaceKind::Image { path, fit } => FaceMedia::Image {
                texture: self.image_texture(path),
                fit: *fit,
            },
            FaceKind::Pdf { path, page } => FaceMedia::Pdf {
                texture: self.pdf_texture(path, *page),
            },
            FaceKind::Web { url, snapshot } => FaceMedia::Web {
                url: url.clone(),
                snapshot: snapshot
                    .as_deref()
                    .map(|snapshot| self.image_texture(snapshot)),
                fetch: self.ensure_web_fetch(url),
            },
            FaceKind::Note { .. } | FaceKind::Code { .. } | FaceKind::Macro { .. } => {
                FaceMedia::None
            }
        }
    }

    pub(super) fn draw_media_cairo(
        &self,
        cr: &cairo::Context,
        context: &pango::Context,
        media: &FaceMedia,
        area: Rect,
        palette: &Palette,
    ) {
        match media {
            FaceMedia::Image {
                texture: Err(message),
                ..
            }
            | FaceMedia::Pdf {
                texture: Err(message),
            } => {
                let layout =
                    markdown::plain_layout(context, message, area.width, 10.0, false, false);
                show_layout(cr, &layout, area.x, area.y, &palette.error);
            }
            FaceMedia::Pdf { texture: Ok(_) } => {
                set_color(cr, &gdk::RGBA::new(1.0, 1.0, 1.0, 1.0));
                cr.rectangle(area.x, area.y, area.width, area.height);
                let _ = cr.fill();
            }
            FaceMedia::Web {
                url,
                snapshot,
                fetch,
            } => {
                let chrome_height = 26.0;
                let _ = cr.save();
                cr.rectangle(area.x, area.y, area.width, area.height);
                cr.clip();

                set_color(cr, &palette.code_bg);
                cr.rectangle(area.x, area.y, area.width, area.height);
                let _ = cr.fill();

                set_color(cr, &palette.code_gutter);
                cr.rectangle(area.x, area.y, area.width, chrome_height);
                let _ = cr.fill();

                set_color(cr, &palette.code_border);
                cr.set_line_width(1.0);
                cr.move_to(area.x, area.y + chrome_height + 0.5);
                cr.line_to(area.right(), area.y + chrome_height + 0.5);
                let _ = cr.stroke();

                let url_layout =
                    markdown::one_line_layout(context, url, area.width - 24.0, 9.0, false);
                show_layout(
                    cr,
                    &url_layout,
                    area.x + 12.0,
                    area.y + 6.0,
                    &palette.code_gutter_text,
                );

                let page_area = Rect::new(
                    area.x,
                    area.y + chrome_height + 1.0,
                    area.width,
                    area.height - chrome_height - 1.0,
                );
                let _ = cr.save();
                cr.rectangle(page_area.x, page_area.y, page_area.width, page_area.height);
                cr.clip();

                match fetch {
                    WebFetchState::Ready(page) => {
                        draw_web_page(cr, context, page, page_area, palette);
                    }
                    WebFetchState::Loading => {
                        let hint = format!("正在获取网页…\n{url}");
                        let layout = markdown::plain_layout(
                            context,
                            &hint,
                            page_area.width - 32.0,
                            10.5,
                            false,
                            true,
                        );
                        show_layout(
                            cr,
                            &layout,
                            page_area.x + 16.0,
                            page_area.y + page_area.height / 2.0 - 22.0,
                            &palette.dim,
                        );
                    }
                    WebFetchState::Failed(message) => {
                        if matches!(snapshot, Some(Ok(_))) {
                            set_color(cr, &gdk::RGBA::new(1.0, 1.0, 1.0, 1.0));
                            cr.rectangle(
                                page_area.x,
                                page_area.y,
                                page_area.width,
                                page_area.height,
                            );
                            let _ = cr.fill();
                        } else {
                            let hint = format!("实时抓取失败：{message}");
                            let layout = markdown::plain_layout(
                                context,
                                &hint,
                                page_area.width - 32.0,
                                10.5,
                                false,
                                true,
                            );
                            show_layout(
                                cr,
                                &layout,
                                page_area.x + 16.0,
                                page_area.y + 14.0,
                                &palette.error,
                            );
                        }
                    }
                }

                let _ = cr.restore();

                set_color(cr, &palette.code_border);
                cr.set_line_width(1.0);
                cr.rectangle(
                    area.x + 0.5,
                    area.y + 0.5,
                    area.width - 1.0,
                    area.height - 1.0,
                );
                let _ = cr.stroke();

                let _ = cr.restore();
            }
            FaceMedia::Image { texture: Ok(_), .. } | FaceMedia::None => {}
        }
    }

    pub(super) fn append_media(
        &self,
        snapshot: &gtk::Snapshot,
        media: &FaceMedia,
        area: Rect,
        pan_x: f64,
        pan_y: f64,
        zoom: f64,
    ) {
        match media {
            FaceMedia::Image {
                texture: Ok(texture),
                fit,
            } => append_texture_with_fit(snapshot, texture, *fit, area, pan_x, pan_y, zoom),
            FaceMedia::Pdf {
                texture: Ok(texture),
            } => append_texture_with_fit(
                snapshot,
                texture,
                ImageFit::Contain,
                area,
                pan_x,
                pan_y,
                zoom,
            ),
            FaceMedia::Web {
                snapshot: Some(Ok(texture)),
                fetch,
                ..
            } => {
                if matches!(fetch, WebFetchState::Failed(_)) {
                    let chrome_height = 26.0;
                    let page_area = Rect::new(
                        area.x,
                        area.y + chrome_height + 1.0,
                        area.width,
                        area.height - chrome_height - 1.0,
                    );
                    append_texture_with_fit(
                        snapshot,
                        texture,
                        ImageFit::Contain,
                        page_area,
                        pan_x,
                        pan_y,
                        zoom,
                    );
                }
            }
            _ => {}
        }
    }
}
