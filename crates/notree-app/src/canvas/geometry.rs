//! 画布几何、矩形与节点命中相关的纯函数。

use std::f64::consts::{FRAC_PI_2, PI};

use gtk::{cairo, gdk, graphene};
use notree_core::{Connector, Face, Notebook, Point, Rect};

pub(super) const TITLE_HEIGHT: f64 = 20.0;
pub(super) const FACE_PADDING: f64 = 5.0;
pub(super) const FACE_RADIUS: f64 = 2.0;
pub(super) const CODE_TOP_PADDING: f64 = 4.0;
pub(super) const DETAIL_ZOOM: f64 = 0.35;

pub(super) fn stroke_width(selected: bool, zoom: f64) -> f64 {
    if selected { 2.0 / zoom } else { 1.0 / zoom }
}

pub(crate) fn scene_rect_to_screen(
    rect: Rect,
    pan_x: f64,
    pan_y: f64,
    zoom: f64,
) -> graphene::Rect {
    graphene::Rect::new(
        (rect.x * zoom + pan_x) as f32,
        (rect.y * zoom + pan_y) as f32,
        (rect.width * zoom) as f32,
        (rect.height * zoom) as f32,
    )
}

pub(crate) fn set_color(cr: &cairo::Context, color: &gdk::RGBA) {
    cr.set_source_rgba(
        color.red() as f64,
        color.green() as f64,
        color.blue() as f64,
        color.alpha() as f64,
    );
}

pub(crate) fn with_alpha(color: &gdk::RGBA, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        alpha * color.alpha(),
    )
}

pub(crate) fn rounded_rect(cr: &cairo::Context, rect: Rect, radius: f64) {
    let radius = radius.max(0.0).min(rect.width / 2.0).min(rect.height / 2.0);
    let x = rect.x;
    let y = rect.y;
    let right = rect.right();
    let bottom = rect.bottom();

    cr.new_sub_path();
    cr.arc(right - radius, y + radius, radius, -FRAC_PI_2, 0.0);
    cr.arc(right - radius, bottom - radius, radius, 0.0, FRAC_PI_2);
    cr.arc(x + radius, bottom - radius, radius, FRAC_PI_2, PI);
    cr.arc(x + radius, y + radius, radius, PI, PI + FRAC_PI_2);
    cr.close_path();
}

pub(crate) fn border_point(rect: Rect, target: Point) -> Point {
    let center = rect.center();
    let dx = target.x - center.x;
    let dy = target.y - center.y;
    if dx.abs() < 1e-6 && dy.abs() < 1e-6 {
        return center;
    }

    let half_width = rect.width / 2.0;
    let half_height = rect.height / 2.0;
    let tx = if dx.abs() > 1e-6 {
        half_width / dx.abs()
    } else {
        f64::INFINITY
    };
    let ty = if dy.abs() > 1e-6 {
        half_height / dy.abs()
    } else {
        f64::INFINITY
    };
    let t = tx.min(ty);
    Point::new(center.x + dx * t, center.y + dy * t)
}

pub(crate) fn distance_to_segment(point: Point, start: Point, end: Point) -> f64 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= f64::EPSILON {
        return ((point.x - start.x).powi(2) + (point.y - start.y).powi(2)).sqrt();
    }
    let t =
        (((point.x - start.x) * dx + (point.y - start.y) * dy) / length_squared).clamp(0.0, 1.0);
    let nearest_x = start.x + t * dx;
    let nearest_y = start.y + t * dy;
    ((point.x - nearest_x).powi(2) + (point.y - nearest_y).powi(2)).sqrt()
}

pub(crate) fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

pub(crate) fn expand_rect(rect: Rect, margin: f64) -> Rect {
    Rect::new(
        rect.x - margin,
        rect.y - margin,
        rect.width + margin * 2.0,
        rect.height + margin * 2.0,
    )
}

pub(crate) fn line_bounds(start: Point, end: Point, margin: f64) -> Rect {
    let x = start.x.min(end.x) - margin;
    let y = start.y.min(end.y) - margin;
    let width = (start.x - end.x).abs() + margin * 2.0;
    let height = (start.y - end.y).abs() + margin * 2.0;
    Rect::new(x, y, width, height)
}

pub(crate) fn rects_intersect(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

pub(super) fn in_title_bar(face: &Face, point: Point) -> bool {
    face.rect.contains(point) && point.y < face.rect.y + TITLE_HEIGHT
}

pub(super) fn title_button_rect(face: &Face) -> Rect {
    let size = TITLE_HEIGHT - 4.0;
    Rect::new(
        face.rect.right() - FACE_PADDING - size,
        face.rect.y + (TITLE_HEIGHT - size) / 2.0,
        size,
        size,
    )
}

pub(super) fn face_body_rect(face: &Face) -> Rect {
    Rect::new(
        face.rect.x + FACE_PADDING,
        face.rect.y + TITLE_HEIGHT + FACE_PADDING,
        (face.rect.width - 2.0 * FACE_PADDING).max(0.0),
        (face.rect.height - TITLE_HEIGHT - 2.0 * FACE_PADDING).max(0.0),
    )
}

pub(crate) fn connector_geometry(
    notebook: &Notebook,
    connector: &Connector,
) -> Option<(Point, Point)> {
    let from = notebook.node_rect(&connector.from.face)?;
    let to = notebook.node_rect(&connector.to.face)?;
    Some((
        border_point(from, to.center()),
        border_point(to, from.center()),
    ))
}

pub(crate) fn unique_id(notebook: &Notebook, prefix: &str) -> String {
    let mut index = 1u32;
    loop {
        let candidate = format!("{prefix}_{index}");
        let taken = notebook.face(&candidate).is_some()
            || notebook.frames.iter().any(|frame| frame.id == candidate)
            || notebook
                .connectors
                .iter()
                .any(|connector| connector.id == candidate);
        if !taken {
            return candidate;
        }
        index += 1;
    }
}

pub(crate) fn tile_frame_members(notebook: &mut Notebook, frame_id: &str) {
    let Some(index) = notebook
        .frames
        .iter()
        .position(|frame| frame.id == frame_id)
    else {
        return;
    };
    let members = notebook.frames[index].members.clone();
    let Some(count) = std::num::NonZeroUsize::new(members.len()) else {
        return;
    };
    let columns = (count.get() as f64).sqrt().ceil() as usize;
    let rows = count.get().div_ceil(columns);

    let sizes: Vec<(String, f64, f64)> = members
        .iter()
        .filter_map(|member| {
            notebook
                .face(member)
                .map(|face| (face.id.clone(), face.rect.width, face.rect.height))
        })
        .collect();
    if sizes.is_empty() {
        return;
    }

    let gap = 28.0;
    let padding = 28.0;
    let header = 48.0;
    let cell_width = sizes.iter().map(|(_, width, _)| *width).fold(0.0, f64::max);
    let cell_height = sizes
        .iter()
        .map(|(_, _, height)| *height)
        .fold(0.0, f64::max);
    let grid_width = columns as f64 * cell_width + (columns.saturating_sub(1)) as f64 * gap;
    let grid_height = rows as f64 * cell_height + (rows.saturating_sub(1)) as f64 * gap;

    {
        let frame = &mut notebook.frames[index];
        frame.rect.width = frame.rect.width.max(grid_width + padding * 2.0);
        frame.rect.height = frame.rect.height.max(grid_height + header + padding * 2.0);
    }
    let frame = &notebook.frames[index];
    let origin_x = frame.rect.x + ((frame.rect.width - grid_width) / 2.0).max(padding);
    let origin_y =
        frame.rect.y + header + ((frame.rect.height - header - grid_height) / 2.0).max(padding);

    for (position, (member, width, height)) in sizes.iter().enumerate() {
        let column = position % columns;
        let row = position / columns;
        if let Some(face) = notebook.face_mut(member) {
            face.rect.x =
                origin_x + column as f64 * (cell_width + gap) + (cell_width - width) / 2.0;
            face.rect.y =
                origin_y + row as f64 * (cell_height + gap) + (cell_height - height) / 2.0;
        }
    }
}
