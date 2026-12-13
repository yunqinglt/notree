//! 画布场景渲染：区域、连线、宏面、网页面与覆盖层。

use gtk::prelude::*;
use gtk::{cairo, gdk, graphene, pango};
use libadwaita as adw;
use notree_core::{Face, FaceKind, ImageFit, Notebook, Point, Rect};

use super::SceneSelection;
use super::geometry::*;
use super::text::*;
use crate::{markdown, web};

pub(crate) fn append_texture_with_fit(
    snapshot: &gtk::Snapshot,
    texture: &gdk::Texture,
    fit: ImageFit,
    area: Rect,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
) {
    let image_width = texture.width().max(1) as f64;
    let image_height = texture.height().max(1) as f64;
    let scale = match fit {
        ImageFit::Cover => (area.width / image_width).max(area.height / image_height),
        ImageFit::Contain => (area.width / image_width).min(area.height / image_height),
        ImageFit::Actual => 1.0,
    };
    let width = image_width * scale;
    let height = image_height * scale;
    let x = area.x + (area.width - width) / 2.0;
    let y = area.y + (area.height - height) / 2.0;

    let clip = scene_rect_to_screen(area, pan_x, pan_y, zoom);
    if clip.width() <= 0.0 || clip.height() <= 0.0 {
        return;
    }
    let bounds = scene_rect_to_screen(Rect::new(x, y, width, height), pan_x, pan_y, zoom);
    snapshot.push_clip(&clip);
    snapshot.append_texture(texture, &bounds);
    snapshot.pop();
}

pub(crate) struct Palette {
    pub(crate) dark: bool,
    pub(crate) background: gdk::RGBA,
    pub(crate) grid: gdk::RGBA,
    pub(crate) frame_fill: gdk::RGBA,
    pub(crate) frame_border: gdk::RGBA,
    pub(crate) frame_text: gdk::RGBA,
    pub(crate) card: gdk::RGBA,
    pub(crate) card_border: gdk::RGBA,
    pub(crate) separator: gdk::RGBA,
    pub(crate) title: gdk::RGBA,
    pub(crate) text: gdk::RGBA,
    pub(crate) dim: gdk::RGBA,
    pub(crate) accent: gdk::RGBA,
    pub(crate) code: gdk::RGBA,
    pub(crate) code_bg: gdk::RGBA,
    pub(crate) code_gutter: gdk::RGBA,
    pub(crate) code_gutter_text: gdk::RGBA,
    pub(crate) code_border: gdk::RGBA,
    pub(crate) error: gdk::RGBA,
    pub(crate) label_background: gdk::RGBA,
    pub(crate) hud_background: gdk::RGBA,
}

impl Palette {
    pub(crate) fn current() -> Self {
        if adw::StyleManager::default().is_dark() {
            Self {
                dark: true,
                background: gdk::RGBA::new(0.118, 0.118, 0.125, 1.0),
                grid: gdk::RGBA::new(1.0, 1.0, 1.0, 0.055),
                frame_fill: gdk::RGBA::new(1.0, 1.0, 1.0, 0.025),
                frame_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.14),
                frame_text: gdk::RGBA::new(1.0, 1.0, 1.0, 0.55),
                card: gdk::RGBA::new(0.165, 0.165, 0.175, 1.0),
                card_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.12),
                separator: gdk::RGBA::new(1.0, 1.0, 1.0, 0.08),
                title: gdk::RGBA::new(0.96, 0.96, 0.97, 1.0),
                text: gdk::RGBA::new(0.88, 0.88, 0.9, 1.0),
                dim: gdk::RGBA::new(1.0, 1.0, 1.0, 0.55),
                accent: gdk::RGBA::new(0.47, 0.68, 0.93, 1.0),
                code: gdk::RGBA::new(0.82, 0.85, 0.88, 1.0),
                code_bg: gdk::RGBA::new(0.105, 0.108, 0.122, 1.0),
                code_gutter: gdk::RGBA::new(0.088, 0.09, 0.103, 1.0),
                code_gutter_text: gdk::RGBA::new(1.0, 1.0, 1.0, 0.32),
                code_border: gdk::RGBA::new(1.0, 1.0, 1.0, 0.07),
                error: gdk::RGBA::new(0.95, 0.55, 0.5, 1.0),
                label_background: gdk::RGBA::new(0.12, 0.12, 0.13, 0.94),
                hud_background: gdk::RGBA::new(0.08, 0.08, 0.09, 0.82),
            }
        } else {
            Self {
                dark: false,
                background: gdk::RGBA::new(0.965, 0.96, 0.95, 1.0),
                grid: gdk::RGBA::new(0.0, 0.0, 0.0, 0.06),
                frame_fill: gdk::RGBA::new(0.0, 0.0, 0.0, 0.018),
                frame_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.13),
                frame_text: gdk::RGBA::new(0.0, 0.0, 0.0, 0.5),
                card: gdk::RGBA::new(1.0, 1.0, 1.0, 1.0),
                card_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.10),
                separator: gdk::RGBA::new(0.0, 0.0, 0.0, 0.07),
                title: gdk::RGBA::new(0.10, 0.10, 0.11, 1.0),
                text: gdk::RGBA::new(0.17, 0.17, 0.18, 1.0),
                dim: gdk::RGBA::new(0.0, 0.0, 0.0, 0.52),
                accent: gdk::RGBA::new(0.21, 0.52, 0.89, 1.0),
                code: gdk::RGBA::new(0.20, 0.20, 0.22, 1.0),
                code_bg: gdk::RGBA::new(0.975, 0.976, 0.982, 1.0),
                code_gutter: gdk::RGBA::new(0.945, 0.948, 0.958, 1.0),
                code_gutter_text: gdk::RGBA::new(0.0, 0.0, 0.0, 0.34),
                code_border: gdk::RGBA::new(0.0, 0.0, 0.0, 0.07),
                error: gdk::RGBA::new(0.76, 0.18, 0.14, 1.0),
                label_background: gdk::RGBA::new(0.98, 0.98, 0.97, 0.96),
                hud_background: gdk::RGBA::new(1.0, 1.0, 1.0, 0.85),
            }
        }
    }
}

pub(crate) fn draw_empty(
    snapshot: &gtk::Snapshot,
    context: &pango::Context,
    width: f64,
    height: f64,
    palette: &Palette,
) {
    let title = markdown::plain_layout(context, "Notree", width - 64.0, 26.0, true, true);
    let hint = markdown::plain_layout(
        context,
        "从左侧文件树打开一个 .notree.xml 笔记本。",
        width - 120.0,
        11.5,
        false,
        true,
    );

    append_layout(snapshot, &title, 32.0, height / 2.0 - 72.0, &palette.title);
    append_layout(snapshot, &hint, 60.0, height / 2.0 - 18.0, &palette.dim);
}

pub(crate) fn draw_grid(
    snapshot: &gtk::Snapshot,
    width: f64,
    height: f64,
    zoom: f64,
    pan_x: f64,
    pan_y: f64,
    palette: &Palette,
) {
    let cr = snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
    set_color(&cr, &palette.grid);

    let mut step = 100.0;
    while step * zoom < 24.0 {
        step *= 2.0;
    }
    while step * zoom > 160.0 {
        step /= 2.0;
    }

    let left = -pan_x / zoom;
    let top = -pan_y / zoom;
    let right = (width - pan_x) / zoom;
    let bottom = (height - pan_y) / zoom;
    let start_x = (left / step).floor() * step;
    let start_y = (top / step).floor() * step;

    let mut x = start_x;
    while x <= right {
        let screen_x = x * zoom + pan_x;
        let mut y = start_y;
        while y <= bottom {
            let screen_y = y * zoom + pan_y;
            cr.rectangle(screen_x - 1.0, screen_y - 1.0, 2.0, 2.0);
            y += step;
        }
        x += step;
    }
    let _ = cr.fill();
}

pub(crate) fn draw_frames(
    cr: &cairo::Context,
    notebook: &Notebook,
    context: &pango::Context,
    palette: &Palette,
    visible: Rect,
    selected: Option<&SceneSelection>,
) {
    for frame in &notebook.frames {
        if !rects_intersect(frame.rect, visible) {
            continue;
        }
        let is_selected = matches!(
            selected,
            Some(SceneSelection::Frame(id)) if id == &frame.id
        );

        let _ = cr.save();
        rounded_rect(cr, frame.rect, 14.0);
        set_color(
            cr,
            &if is_selected {
                with_alpha(&palette.accent, 0.09)
            } else {
                palette.frame_fill
            },
        );
        let _ = cr.fill_preserve();
        set_color(
            cr,
            if is_selected {
                &palette.accent
            } else {
                &palette.frame_border
            },
        );
        cr.set_line_width(if is_selected { 2.5 } else { 1.5 });
        cr.set_dash(&[8.0, 5.0], 0.0);
        let _ = cr.stroke();
        let _ = cr.restore();

        let title = if frame.members.is_empty() {
            frame.title.clone()
        } else {
            format!("{} · 吸收 {} 个节点", frame.title, frame.members.len())
        };
        let layout =
            markdown::one_line_layout(context, &title, frame.rect.width - 28.0, 10.5, true);
        show_layout(
            cr,
            &layout,
            frame.rect.x + 14.0,
            frame.rect.y + 10.0,
            if is_selected {
                &palette.accent
            } else {
                &palette.frame_text
            },
        );
    }
}

pub(crate) fn draw_connectors(
    cr: &cairo::Context,
    notebook: &Notebook,
    context: &pango::Context,
    palette: &Palette,
    visible: Rect,
    detailed: bool,
    selected: Option<&SceneSelection>,
) {
    for connector in &notebook.connectors {
        let Some(from_rect) = notebook.node_rect(&connector.from.face) else {
            continue;
        };
        let Some(to_rect) = notebook.node_rect(&connector.to.face) else {
            continue;
        };

        let start = border_point(from_rect, to_rect.center());
        let end = border_point(to_rect, from_rect.center());
        let label = detailed.then_some(connector.label.as_deref()).flatten();
        let bounds = line_bounds(start, end, if label.is_some() { 180.0 } else { 32.0 });
        if !rects_intersect(bounds, visible) {
            continue;
        }
        let is_selected = matches!(
            selected,
            Some(SceneSelection::Connector(id)) if id == &connector.id
        );

        let _ = cr.save();
        if is_selected {
            set_color(cr, &with_alpha(&palette.accent, 0.24));
            cr.set_line_width(7.0);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(start.x, start.y);
            cr.line_to(end.x, end.y);
            let _ = cr.stroke();
        }

        set_color(cr, &palette.accent);
        cr.set_line_width(if is_selected { 3.0 } else { 2.2 });
        cr.set_line_cap(cairo::LineCap::Round);
        if connector.kind.is_dashed() {
            cr.set_dash(&[10.0, 7.0], 0.0);
        } else {
            cr.set_dash(&[], 0.0);
        }
        cr.move_to(start.x, start.y);
        cr.line_to(end.x, end.y);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);

        if connector.kind.has_arrow() {
            let angle = (end.y - start.y).atan2(end.x - start.x);
            let size = 9.0;
            let (dir_x, dir_y) = (angle.cos(), angle.sin());
            let (perp_x, perp_y) = (-angle.sin(), angle.cos());
            let base_x = end.x - dir_x * size;
            let base_y = end.y - dir_y * size;
            let p1 = Point::new(base_x + perp_x * size * 0.45, base_y + perp_y * size * 0.45);
            let p2 = Point::new(base_x - perp_x * size * 0.45, base_y - perp_y * size * 0.45);
            cr.move_to(end.x, end.y);
            cr.line_to(p1.x, p1.y);
            cr.line_to(p2.x, p2.y);
            cr.close_path();
            let _ = cr.fill();
        }
        let _ = cr.restore();

        if let Some(label) = label {
            let layout = markdown::one_line_layout(context, label, 260.0, 9.5, false);
            let (pixel_width, pixel_height) = layout.pixel_size();
            let width = pixel_width as f64;
            let height = pixel_height as f64;
            let midpoint = Point::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0);
            let x = midpoint.x - width / 2.0;
            let y = midpoint.y - height - 8.0;

            let background = Rect::new(x - 7.0, y - 3.0, width + 14.0, height + 6.0);
            let _ = cr.save();
            rounded_rect(cr, background, 8.0);
            set_color(cr, &palette.label_background);
            let _ = cr.fill();
            let _ = cr.restore();

            show_layout(cr, &layout, x, y, &palette.dim);
        }
    }
}

pub(crate) fn draw_hud(
    snapshot: &gtk::Snapshot,
    context: &pango::Context,
    width: f64,
    height: f64,
    status: &str,
    palette: &Palette,
) {
    let pill_width = (width - 28.0).clamp(260.0, 680.0);
    let layout = markdown::one_line_layout(context, status, pill_width - 24.0, 9.5, false);
    let pill_height = 30.0;
    let x = 14.0;
    let y = height - pill_height - 14.0;
    let pill = Rect::new(x, y, pill_width, pill_height);

    {
        let cr = snapshot.append_cairo(&graphene::Rect::new(
            x as f32,
            y as f32,
            pill_width as f32,
            pill_height as f32,
        ));
        rounded_rect(&cr, pill, 8.0);
        set_color(&cr, &palette.hud_background);
        let _ = cr.fill();
    }

    append_layout(snapshot, &layout, x + 12.0, y + 7.0, &palette.dim);
}

pub(crate) fn type_label(face: &Face) -> String {
    match &face.kind {
        FaceKind::Note { .. } => "笔记 · Markdown".to_string(),
        FaceKind::Code {
            start,
            end,
            language,
            ..
        } => {
            let language = language.as_deref().unwrap_or("自动检测");
            match (start, end) {
                (Some(start), Some(end)) => format!("源码 · {language} · L{start}–{end}"),
                (Some(start), None) => format!("源码 · {language} · 从第 {start} 行"),
                _ => format!("源码 · {language}"),
            }
        }
        FaceKind::Image { .. } => "图片".to_string(),
        FaceKind::Pdf { page, .. } => format!("PDF · 第 {page} 页"),
        FaceKind::Web { .. } => "网页 · 直连抓取".to_string(),
        FaceKind::Macro { enabled, .. } => {
            if *enabled {
                "宏 · 命令按钮".to_string()
            } else {
                "宏 · 未启用".to_string()
            }
        }
    }
}

pub(crate) fn draw_source_link_button(
    cr: &cairo::Context,
    context: &pango::Context,
    face: &Face,
    palette: &Palette,
) {
    let rect = jump_button_rect(face);
    let _ = cr.save();
    rounded_rect(cr, rect, 7.0);
    set_color(cr, &with_alpha(&palette.accent, 0.16));
    let _ = cr.fill_preserve();
    set_color(cr, &with_alpha(&palette.accent, 0.55));
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let layout = markdown::one_line_layout(context, "↗", rect.width - 4.0, 11.0, true);
    let (width, height) = layout.pixel_size();
    show_layout(
        cr,
        &layout,
        rect.x + (rect.width - width as f64) / 2.0,
        rect.y + (rect.height - height as f64) / 2.0,
        &palette.accent,
    );
    let _ = cr.restore();
}

pub(crate) fn draw_copy_button(
    cr: &cairo::Context,
    _context: &pango::Context,
    face: &Face,
    palette: &Palette,
) {
    let rect = code_copy_button_rect(face);
    let _ = cr.save();
    rounded_rect(cr, rect, 7.0);
    set_color(cr, &with_alpha(&palette.accent, 0.16));
    let _ = cr.fill_preserve();
    set_color(cr, &with_alpha(&palette.accent, 0.55));
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    // 两个错位小方框表示“复制”。
    let back = Rect::new(rect.x + 6.0, rect.y + 5.0, 8.0, 9.0);
    let front = Rect::new(rect.x + 9.0, rect.y + 8.0, 8.0, 9.0);
    set_color(cr, &palette.accent);
    cr.set_line_width(1.3);
    rounded_rect(cr, back, 1.5);
    let _ = cr.stroke();
    rounded_rect(cr, front, 1.5);
    set_color(cr, &palette.card);
    let _ = cr.fill_preserve();
    set_color(cr, &palette.accent);
    let _ = cr.stroke();
    let _ = cr.restore();
}

pub(crate) fn rgb_color((red, green, blue): (u8, u8, u8)) -> gdk::RGBA {
    gdk::RGBA::new(
        red as f32 / 255.0,
        green as f32 / 255.0,
        blue as f32 / 255.0,
        1.0,
    )
}

pub(crate) fn color_luminance((red, green, blue): (u8, u8, u8)) -> f32 {
    (0.299 * red as f32 + 0.587 * green as f32 + 0.114 * blue as f32) / 255.0
}

pub(crate) fn web_layout(
    context: &pango::Context,
    text: &str,
    width: f64,
    style: &web::WebStyle,
    kind: Option<web::WebBlockKind>,
) -> pango::Layout {
    let default_px = match kind {
        Some(web::WebBlockKind::Heading(level)) => match level {
            1 => 23.0,
            2 => 19.0,
            3 => 16.5,
            4 => 15.0,
            5 => 14.0,
            _ => 13.0,
        },
        Some(web::WebBlockKind::Code) => 12.0,
        _ => 13.0,
    };
    let size_pt = (style.font_size_px.unwrap_or(default_px) * 0.75).clamp(7.0, 26.0);
    let mut font = pango::FontDescription::new();
    let family = style.font_family.clone().unwrap_or_else(|| {
        if matches!(kind, Some(web::WebBlockKind::Code)) {
            "Monospace".to_string()
        } else {
            "Sans".to_string()
        }
    });
    font.set_family(&family);
    font.set_size((size_pt * pango::SCALE as f32) as i32);
    if style
        .bold
        .unwrap_or(matches!(kind, Some(web::WebBlockKind::Heading(_))))
    {
        font.set_weight(pango::Weight::Bold);
    }

    let layout = pango::Layout::new(context);
    layout.set_text(text);
    layout.set_font_description(Some(&font));
    layout.set_width((width.max(1.0) * pango::SCALE as f64) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    match style.align.unwrap_or_default() {
        web::WebAlign::Left => layout.set_alignment(pango::Alignment::Left),
        web::WebAlign::Center => layout.set_alignment(pango::Alignment::Center),
        web::WebAlign::Right => layout.set_alignment(pango::Alignment::Right),
    }
    layout
}

pub(crate) fn draw_web_page(
    cr: &cairo::Context,
    context: &pango::Context,
    page: &web::WebPage,
    area: Rect,
    palette: &Palette,
) {
    let page_background = page.page_style.background;
    let background = page_background.map(rgb_color).unwrap_or(palette.code_bg);
    set_color(cr, &background);
    cr.rectangle(area.x, area.y, area.width, area.height);
    let _ = cr.fill();

    let default_color = page
        .page_style
        .color
        .or_else(|| {
            page_background.map(|color| {
                if color_luminance(color) < 0.5 {
                    (235, 235, 235)
                } else {
                    (30, 30, 32)
                }
            })
        })
        .unwrap_or((0, 0, 0));
    let text_color = if page_background.is_some() || page.page_style.color.is_some() {
        rgb_color(default_color)
    } else {
        palette.text
    };
    let title_color = page.page_style.color.map(rgb_color).unwrap_or_else(|| {
        if page_background.is_some() {
            rgb_color(default_color)
        } else {
            palette.title
        }
    });

    cr.rectangle(area.x, area.y, area.width, area.height);
    cr.clip();
    let x = area.x + 16.0;
    let width = (area.width - 32.0).max(20.0);
    let mut y = area.y + 12.0;

    let mut title_style = page.page_style.clone();
    title_style.bold = Some(true);
    title_style.font_size_px = Some(16.0);
    let title_layout = web_layout(context, &page.title, width, &title_style, None);
    let (_, title_height) = title_layout.pixel_size();
    show_layout(cr, &title_layout, x, y, &title_color);
    y += title_height as f64 + 8.0;

    if page.blocks.is_empty() {
        if !page.text.is_empty() {
            let layout = web_layout(context, &page.text, width, &page.page_style, None);
            show_layout(cr, &layout, x, y, &text_color);
        }
        return;
    }

    for block in &page.blocks {
        let mut text = block.text.clone();
        let mut indent = 0.0;
        match block.kind {
            web::WebBlockKind::ListItem => text = format!("• {text}"),
            web::WebBlockKind::Quote => {
                indent = 10.0;
                text = text
                    .lines()
                    .map(|line| format!("│ {line}"))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            _ => {}
        }
        let layout = web_layout(
            context,
            &text,
            width - indent,
            &block.style,
            Some(block.kind),
        );
        let (_, height) = layout.pixel_size();
        let height = height as f64;
        if y + height > area.bottom() - 8.0 {
            break;
        }
        if let Some(background) = block.style.background
            && Some(background) != page_background
        {
            set_color(cr, &rgb_color(background));
            cr.rectangle(x - 4.0, y - 2.0, width + 8.0, height + 4.0);
            let _ = cr.fill();
        }
        let color = block.style.color.map(rgb_color).unwrap_or(text_color);
        show_layout(cr, &layout, x + indent, y, &color);
        let spacing = match block.kind {
            web::WebBlockKind::Heading(1) => 11.0,
            web::WebBlockKind::Heading(_) => 8.0,
            web::WebBlockKind::ListItem => 4.0,
            _ => 7.0,
        };
        y += height + spacing;
    }
}

pub(crate) fn draw_macro_button(
    cr: &cairo::Context,
    context: &pango::Context,
    face: &Face,
    enabled: bool,
    command: &str,
    area: Rect,
    palette: &Palette,
) {
    let button = macro_button_rect(face);
    if button.width <= 2.0 || button.height <= 2.0 {
        return;
    }
    let _ = cr.save();
    cr.rectangle(area.x, area.y, area.width, area.height);
    cr.clip();

    rounded_rect(cr, button, 10.0);
    set_color(
        cr,
        &if enabled {
            with_alpha(&palette.accent, 0.13)
        } else {
            with_alpha(&palette.dim, 0.05)
        },
    );
    let _ = cr.fill_preserve();
    set_color(
        cr,
        &if enabled {
            with_alpha(&palette.accent, 0.55)
        } else {
            with_alpha(&palette.code_border, 1.0)
        },
    );
    cr.set_line_width(1.3);
    let _ = cr.stroke();

    let label = if !enabled {
        "宏未启用 · 脚本预览"
    } else if command.trim().is_empty() {
        "宏已启用 · 尚未填写命令"
    } else {
        "▶ 运行宏"
    };
    let label_layout =
        markdown::plain_layout(context, label, button.width - 32.0, 13.0, true, true);
    let (_label_width, label_height) = label_layout.pixel_size();

    // 未启用时仍展示脚本内容（包括注释），只是不能点击执行。
    let hint = if !command.trim().is_empty() {
        let lines: Vec<&str> = command.lines().take(4).collect();
        let truncated = command.lines().count() > lines.len();
        let mut text = lines.join("\n");
        if truncated {
            text.push_str("\n…");
        }
        text
    } else {
        "开启后可在检查器中编辑多行脚本与 # 注释".to_string()
    };
    let hint_layout =
        markdown::plain_layout(context, &hint, button.width - 32.0, 9.5, false, false);
    let hint_height = hint_layout.pixel_size().1 as f64;
    let preview_height = hint_height.min((button.height - label_height as f64 - 32.0).max(0.0));

    let total_height = label_height as f64 + 10.0 + preview_height;
    let top = button.y + (button.height - total_height).max(8.0) / 2.0;
    show_layout(
        cr,
        &label_layout,
        button.x + 16.0,
        top,
        if enabled {
            &palette.accent
        } else {
            &palette.dim
        },
    );

    let _ = cr.save();
    cr.rectangle(
        button.x + 14.0,
        top + label_height as f64 + 8.0,
        button.width - 28.0,
        preview_height.max(1.0),
    );
    cr.clip();
    show_layout(
        cr,
        &hint_layout,
        button.x + 16.0,
        top + label_height as f64 + 10.0,
        &palette.dim,
    );
    let _ = cr.restore();
    let _ = cr.restore();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_marquee(
    snapshot: &gtk::Snapshot,
    rect: Rect,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
    width: f64,
    height: f64,
    palette: &Palette,
) {
    let cr = snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
    let _ = cr.save();
    cr.translate(pan_x, pan_y);
    cr.scale(zoom, zoom);
    set_color(&cr, &with_alpha(&palette.accent, 0.08));
    cr.rectangle(rect.x, rect.y, rect.width, rect.height);
    let _ = cr.fill();
    set_color(&cr, &palette.accent);
    let zoom = zoom.max(0.0001);
    cr.set_line_width(1.5 / zoom);
    cr.set_dash(&[6.0 / zoom, 4.0 / zoom], 0.0);
    cr.rectangle(rect.x, rect.y, rect.width, rect.height);
    let _ = cr.stroke();
    cr.set_dash(&[], 0.0);
    let _ = cr.restore();
}

pub(crate) fn draw_resize_handle(cr: &cairo::Context, face: Rect, zoom: f64, palette: &Palette) {
    let zoom = zoom.max(0.0001);
    let size = 10.0 / zoom;
    let inset = 3.0 / zoom;
    let handle = Rect::new(
        face.right() - size - inset,
        face.bottom() - size - inset,
        size,
        size,
    );

    rounded_rect(cr, handle, 2.5 / zoom);
    set_color(cr, &palette.accent);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.5 / zoom);
    set_color(cr, &palette.card);
    let _ = cr.stroke();
}
