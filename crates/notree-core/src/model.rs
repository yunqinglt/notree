use std::collections::{HashMap, HashSet};

use crate::error::{Error, Result};
use crate::paths;

/// 当前支持的笔记本格式主版本。
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// 场景坐标中的轴对齐矩形，单位为 100% 缩放下的逻辑像素。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect::new(x, y, right - x, bottom - y)
    }

    pub fn is_finite(&self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notebook {
    pub version: u32,
    pub id: String,
    pub title: String,
    /// 面的顺序即绘制顺序（后者在上）。
    pub faces: Vec<Face>,
    pub frames: Vec<Frame>,
    pub connectors: Vec<Connector>,
}

impl Notebook {
    pub fn face(&self, id: &str) -> Option<&Face> {
        self.faces.iter().find(|face| face.id == id)
    }

    pub fn face_mut(&mut self, id: &str) -> Option<&mut Face> {
        self.faces.iter_mut().find(|face| face.id == id)
    }

    pub fn frame(&self, id: &str) -> Option<&Frame> {
        self.frames.iter().find(|frame| frame.id == id)
    }

    /// 连线端点可以引用面，也可以引用区域（区域标题因此可被其他节点引用）。
    pub fn node_title(&self, id: &str) -> Option<&str> {
        self.face(id)
            .map(|face| face.title.as_str())
            .or_else(|| self.frame(id).map(|frame| frame.title.as_str()))
    }

    pub fn node_rect(&self, id: &str) -> Option<Rect> {
        self.face(id)
            .map(|face| face.rect)
            .or_else(|| self.frame(id).map(|frame| frame.rect))
    }

    pub fn is_node(&self, id: &str) -> bool {
        self.node_title(id).is_some()
    }

    pub fn scene_bounds(&self) -> Option<Rect> {
        let mut rects = self
            .frames
            .iter()
            .map(|frame| frame.rect)
            .chain(self.faces.iter().map(|face| face.rect));
        let first = rects.next()?;
        Some(rects.fold(first, |acc, rect| acc.union(&rect)))
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != FORMAT_VERSION {
            return Err(Error::UnsupportedVersion(self.version));
        }
        if !is_valid_id(&self.id) {
            return Err(Error::Invalid(format!("笔记本 id 非法：{}", self.id)));
        }
        if self.title.trim().is_empty() {
            return Err(Error::Invalid(format!("笔记本 {} 缺少标题", self.id)));
        }

        let mut seen: HashSet<&str> = HashSet::new();

        for face in &self.faces {
            if !is_valid_id(&face.id) {
                return Err(Error::Invalid(format!("面的 id 非法：{}", face.id)));
            }
            if !seen.insert(face.id.as_str()) {
                return Err(Error::Invalid(format!("重复的 id：{}", face.id)));
            }
            if face.title.trim().is_empty() {
                return Err(Error::Invalid(format!("面 {} 缺少标题", face.id)));
            }
            validate_rect("面", &face.id, face.rect)?;

            match &face.kind {
                FaceKind::Note { .. } => {}
                FaceKind::Code {
                    path,
                    start,
                    end,
                    revision: _,
                    language,
                    line_numbers: _,
                } => {
                    paths::validate_repo_path(path)?;
                    if let Some(language) = language
                        && (language.trim().is_empty()
                            || language.len() > 80
                            || language.chars().any(char::is_control))
                    {
                        return Err(Error::Invalid(format!("面 {} 的编程语言标记非法", face.id)));
                    }
                    match (start, end) {
                        (Some(start), Some(end)) if *start >= 1 && end >= start => {}
                        (Some(start), None) if *start >= 1 => {}
                        (None, None) => {}
                        (None, Some(_)) => {
                            return Err(Error::Invalid(format!(
                                "面 {} 有 end 却没有 start",
                                face.id
                            )));
                        }
                        _ => {
                            return Err(Error::Invalid(format!(
                                "面 {} 的行区间非法：{}..{}",
                                face.id,
                                start.unwrap_or(0),
                                end.unwrap_or(0)
                            )));
                        }
                    }
                }
                FaceKind::Image { path, .. } => {
                    paths::validate_repo_path(path)?;
                }
                FaceKind::Pdf { path, page } => {
                    paths::validate_repo_path(path)?;
                    if *page == 0 {
                        return Err(Error::Invalid(format!(
                            "面 {} 的 PDF 页码必须从 1 开始",
                            face.id
                        )));
                    }
                }
                FaceKind::Web { url, snapshot } => {
                    if url.trim().is_empty()
                        || url.len() > 2048
                        || url.chars().any(char::is_control)
                    {
                        return Err(Error::Invalid(format!("面 {} 的网页地址非法", face.id)));
                    }
                    if let Some(snapshot) = snapshot {
                        paths::validate_repo_path(snapshot)?;
                    }
                }
                FaceKind::Macro { command, .. } => {
                    if command.len() > 16 * 1024 {
                        return Err(Error::Invalid(format!(
                            "面 {} 的宏命令超过 16 KiB",
                            face.id
                        )));
                    }
                }
            }
        }

        let mut member_owner: HashMap<&str, &str> = HashMap::new();
        for frame in &self.frames {
            if !is_valid_id(&frame.id) {
                return Err(Error::Invalid(format!("区域的 id 非法：{}", frame.id)));
            }
            if !seen.insert(frame.id.as_str()) {
                return Err(Error::Invalid(format!("重复的 id：{}", frame.id)));
            }
            if frame.title.trim().is_empty() {
                return Err(Error::Invalid(format!("区域 {} 缺少标题", frame.id)));
            }
            validate_rect("区域", &frame.id, frame.rect)?;

            let mut frame_members: HashSet<&str> = HashSet::new();
            for member in &frame.members {
                if self.face(member).is_none() {
                    return Err(Error::Invalid(format!(
                        "区域 {} 吸收了不存在的面：{}",
                        frame.id, member
                    )));
                }
                if !frame_members.insert(member.as_str()) {
                    return Err(Error::Invalid(format!(
                        "区域 {} 重复吸收面：{}",
                        frame.id, member
                    )));
                }
                if let Some(owner) = member_owner.insert(member.as_str(), frame.id.as_str()) {
                    return Err(Error::Invalid(format!(
                        "面 {member} 同属两个区域：{owner} 与 {}",
                        frame.id
                    )));
                }
            }
        }

        for connector in &self.connectors {
            if !is_valid_id(&connector.id) {
                return Err(Error::Invalid(format!("连线的 id 非法：{}", connector.id)));
            }
            if !seen.insert(connector.id.as_str()) {
                return Err(Error::Invalid(format!("重复的 id：{}", connector.id)));
            }
            for (label, endpoint) in [("起点", &connector.from), ("终点", &connector.to)] {
                if self.node_title(&endpoint.face).is_none() {
                    return Err(Error::Invalid(format!(
                        "连线 {} 的{label}引用了不存在的面或区域：{}",
                        connector.id, endpoint.face
                    )));
                }
                if endpoint.anchor.is_some() && self.face(&endpoint.face).is_none() {
                    return Err(Error::Invalid(format!(
                        "连线 {} 的{label}把源码/页码锚点指向了区域：{}",
                        connector.id, endpoint.face
                    )));
                }
                if let Some(anchor) = endpoint.anchor {
                    match anchor {
                        Anchor::Line(0) => {
                            return Err(Error::Invalid(format!(
                                "连线 {} 的源码行锚点必须从 1 开始",
                                connector.id
                            )));
                        }
                        Anchor::Page(0) => {
                            return Err(Error::Invalid(format!(
                                "连线 {} 的 PDF 页锚点必须从 1 开始",
                                connector.id
                            )));
                        }
                        Anchor::Line(_) | Anchor::Page(_) => {}
                    }
                }
            }
        }

        Ok(())
    }
}

fn validate_rect(kind: &str, id: &str, rect: Rect) -> Result<()> {
    if !rect.is_finite() {
        return Err(Error::Invalid(format!("{kind} {id} 的坐标不是有限数值")));
    }
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return Err(Error::Invalid(format!("{kind} {id} 的宽高必须为正")));
    }
    Ok(())
}

pub fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic())
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    pub id: String,
    pub title: String,
    pub rect: Rect,
    pub kind: FaceKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FaceKind {
    Note {
        markdown: String,
    },
    Code {
        /// 仓库根相对路径，使用 `/` 分隔。
        path: String,
        start: Option<u32>,
        end: Option<u32>,
        revision: Option<String>,
        /// 显式指定的语法高亮语言；`None` 表示按文件扩展名自动检测。
        language: Option<String>,
        /// 行号显示方式；链接与锚点始终使用文件的绝对行号。
        line_numbers: LineNumberMode,
    },
    Image {
        path: String,
        fit: ImageFit,
    },
    Pdf {
        path: String,
        /// 从 1 开始的页码。
        page: u32,
    },
    Web {
        url: String,
        /// 预渲染的静态快照，仓库根相对路径。
        snapshot: Option<String>,
    },
    /// 命令按钮：只有在启用并由用户确认后才在仓库根目录执行。
    Macro {
        enabled: bool,
        command: String,
    },
}

impl FaceKind {
    pub fn type_name(&self) -> &'static str {
        match self {
            FaceKind::Note { .. } => "note",
            FaceKind::Code { .. } => "code",
            FaceKind::Image { .. } => "image",
            FaceKind::Pdf { .. } => "pdf",
            FaceKind::Web { .. } => "web",
            FaceKind::Macro { .. } => "macro",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineNumberMode {
    #[default]
    Absolute,
    /// 从引用区间第一行开始显示 1..N。
    Relative,
}

impl LineNumberMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LineNumberMode::Absolute => "absolute",
            LineNumberMode::Relative => "relative",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "absolute" => Ok(LineNumberMode::Absolute),
            "relative" => Ok(LineNumberMode::Relative),
            other => Err(Error::Invalid(format!("未知的行号模式：{other}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ImageFit {
    #[default]
    Contain,
    Cover,
    Actual,
}

impl ImageFit {
    pub fn as_str(self) -> &'static str {
        match self {
            ImageFit::Contain => "contain",
            ImageFit::Cover => "cover",
            ImageFit::Actual => "actual",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "contain" => Ok(ImageFit::Contain),
            "cover" => Ok(ImageFit::Cover),
            "actual" => Ok(ImageFit::Actual),
            other => Err(Error::Invalid(format!("未知的图片适配方式：{other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub id: String,
    pub title: String,
    pub rect: Rect,
    /// 被区域吸收的面 id。区域整体拖动时会一起移动这些面。
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connector {
    pub id: String,
    pub kind: ConnectorKind,
    /// 端点 id 可以是面，也可以是区域标题引用。
    pub from: Endpoint,
    pub to: Endpoint,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectorKind {
    #[default]
    Arrow,
    Line,
    DashedArrow,
    DashedLine,
}

impl ConnectorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectorKind::Arrow => "arrow",
            ConnectorKind::Line => "line",
            ConnectorKind::DashedArrow => "dashed-arrow",
            ConnectorKind::DashedLine => "dashed-line",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "arrow" => Ok(ConnectorKind::Arrow),
            "line" => Ok(ConnectorKind::Line),
            "dashed-arrow" => Ok(ConnectorKind::DashedArrow),
            "dashed-line" => Ok(ConnectorKind::DashedLine),
            other => Err(Error::Invalid(format!("未知的连线类型：{other}"))),
        }
    }

    pub fn is_dashed(self) -> bool {
        matches!(self, ConnectorKind::DashedArrow | ConnectorKind::DashedLine)
    }

    pub fn has_arrow(self) -> bool {
        matches!(self, ConnectorKind::Arrow | ConnectorKind::DashedArrow)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub face: String,
    pub anchor: Option<Anchor>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Line(u32),
    Page(u32),
}
