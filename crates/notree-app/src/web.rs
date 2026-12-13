//! 无浏览器引擎的网页抓取：使用浏览器 UA 拉取 HTML，再做轻量文本提取。

use std::collections::HashMap;
use std::thread;
use std::time::Duration;

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_CSS_CHARS: usize = 512 * 1024;
const MAX_TEXT_CHARS: usize = 6_000;
const MAX_ATTEMPTS: usize = 3;
const MAX_STYLESHEETS: usize = 2;

#[derive(Debug, Clone, Default)]
pub struct WebPage {
    pub title: String,
    pub text: String,
    /// 轻量 HTML/CSS 解析后的块级内容；为空时画布回退到 `text`。
    pub blocks: Vec<WebBlock>,
    pub page_style: WebStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebBlockKind {
    Heading(u8),
    Paragraph,
    ListItem,
    Quote,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WebAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Default)]
pub struct WebStyle {
    pub color: Option<(u8, u8, u8)>,
    pub background: Option<(u8, u8, u8)>,
    pub font_family: Option<String>,
    pub font_size_px: Option<f32>,
    pub bold: Option<bool>,
    pub align: Option<WebAlign>,
}

#[derive(Debug, Clone)]
pub struct WebBlock {
    pub text: String,
    pub kind: WebBlockKind,
    pub style: WebStyle,
}

/// 同步抓取网页；调用方应放在后台线程中运行。
pub fn fetch(url: &str) -> Result<WebPage, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("网页地址必须以 http:// 或 https:// 开头".to_string());
    }

    let client = reqwest::blocking::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8))
        .build()
        .map_err(|error| format!("无法创建 HTTP 客户端：{error}"))?;

    // 某些网络或 CDN 会偶发重置连接；重试同一请求通常能恢复。
    // 错误链会保留最后一次失败的 DNS / 代理 / TLS / 连接原因。
    let mut failures = Vec::new();
    let mut response = None;
    for attempt in 1..=MAX_ATTEMPTS {
        match client.get(url).send() {
            Ok(received) => {
                response = Some(received);
                break;
            }
            Err(error) => {
                failures.push(format!("第 {attempt} 次：{}", error_chain(&error)));
                if attempt < MAX_ATTEMPTS {
                    thread::sleep(Duration::from_millis(250 * attempt as u64));
                }
            }
        }
    }
    let response = response.ok_or_else(|| {
        format!(
            "无法获取网页 {url}（已重试 {MAX_ATTEMPTS} 次）：{}",
            failures.join("；")
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("网页返回 HTTP {status}"));
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let bytes = response
        .bytes()
        .map_err(|error| format!("无法读取网页内容：{}", error_chain(&error)))?;
    let bytes = &bytes[..bytes.len().min(MAX_BYTES)];
    let body = String::from_utf8_lossy(bytes);

    if content_type.contains("text/html") || content_type.contains("xhtml") {
        let css = collect_css(&client, url, &body);
        let parsed = parse_html_page(&body, &css);
        let title = if parsed.title.is_empty() {
            url.to_string()
        } else {
            parsed.title
        };
        let text = if parsed.text.is_empty() {
            html_to_text(&body).1
        } else {
            parsed.text
        };
        return Ok(WebPage {
            title,
            text: truncate_text(text),
            blocks: parsed.blocks,
            page_style: parsed.page_style,
        });
    }

    if content_type.is_empty()
        || content_type.starts_with("text/")
        || content_type.contains("json")
        || content_type.contains("xml")
    {
        let title = first_heading(&body).unwrap_or_else(|| url.to_string());
        return Ok(WebPage {
            title,
            text: truncate_text(normalize_plain(&body)),
            ..Default::default()
        });
    }

    Err(format!("该地址不是可读取的文本内容（{content_type}）"))
}

/// reqwest 顶层错误常常只显示 "error sending request for url"；
/// 把 source 链一并展示，才能区分 DNS、代理、TLS 与连接超时。
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut parts = vec![error.to_string()];
    let mut source = error.source();
    while let Some(current) = source {
        let message = current.to_string();
        if !parts.iter().any(|part| part == &message) {
            parts.push(message);
        }
        source = current.source();
    }
    parts.join("：")
}

fn first_heading(body: &str) -> Option<String> {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(120).collect())
}

fn truncate_text(mut text: String) -> String {
    if text.chars().count() > MAX_TEXT_CHARS {
        text = text.chars().take(MAX_TEXT_CHARS).collect();
        text.push_str("\n…（网页文本已截断）");
    }
    text
}

fn normalize_plain(body: &str) -> String {
    let mut lines = Vec::new();
    let mut previous_blank = true;
    for line in body.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if !previous_blank && !lines.is_empty() {
                lines.push(String::new());
            }
            previous_blank = true;
        } else {
            lines.push(collapsed);
            previous_blank = false;
        }
    }
    lines.join("\n").trim().to_string()
}

#[derive(Debug, Clone)]
struct ParsedTag {
    name: String,
    attrs: HashMap<String, String>,
    closing: bool,
    self_closing: bool,
}

impl ParsedTag {
    fn classes(&self) -> Vec<String> {
        self.attrs
            .get("class")
            .map(|value| value.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default()
    }

    fn id(&self) -> Option<&str> {
        self.attrs.get("id").map(String::as_str)
    }
}

fn parse_tag(raw: &str) -> Option<ParsedTag> {
    let mut text = raw.trim();
    if text.is_empty() || text.starts_with('!') || text.starts_with('?') {
        return None;
    }
    let closing = text.starts_with('/');
    if closing {
        text = &text[1..];
    }
    let self_closing = text.trim_end().ends_with('/');
    if self_closing {
        text = text.trim_end().trim_end_matches('/').trim_end();
    }
    let start = text.len() - text.trim_start().len();
    let mut name_end = start;
    for (index, ch) in text.char_indices().skip_while(|(index, _)| *index < start) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            name_end = index + ch.len_utf8();
        } else {
            break;
        }
    }
    if name_end == start {
        return None;
    }
    let name = text[start..name_end].to_ascii_lowercase();
    let mut attrs = HashMap::new();
    let bytes = text.as_bytes();
    let mut index = name_end;
    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'/' {
            break;
        }
        let attr_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && !matches!(bytes[index], b'=' | b'/' | b'>')
        {
            index += 1;
        }
        if index == attr_start {
            index += 1;
            continue;
        }
        let attr_name = text[attr_start..index].to_ascii_lowercase();
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && (bytes[index] == b'"' || bytes[index] == b'\'') {
                let quote = bytes[index];
                index += 1;
                let value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value = text[value_start..index].to_string();
                if index < bytes.len() {
                    index += 1;
                }
            } else {
                let value_start = index;
                while index < bytes.len()
                    && !bytes[index].is_ascii_whitespace()
                    && bytes[index] != b'>'
                {
                    index += 1;
                }
                value = text[value_start..index].trim_end_matches('/').to_string();
            }
        }
        attrs.entry(attr_name).or_insert(value);
    }
    Some(ParsedTag {
        name,
        attrs,
        closing,
        self_closing,
    })
}

#[derive(Debug, Clone, Default)]
struct WebStyleDecl {
    color: Option<(u8, u8, u8)>,
    background: Option<(u8, u8, u8)>,
    font_family: Option<String>,
    font_size_px: Option<f32>,
    bold: Option<bool>,
    align: Option<WebAlign>,
}

#[derive(Debug, Clone)]
struct CssSelector {
    tag: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
    specificity: u16,
}

#[derive(Debug, Clone)]
struct CssRule {
    selectors: Vec<CssSelector>,
    style: WebStyleDecl,
    order: usize,
}

#[derive(Debug, Clone)]
struct ParsedHtml {
    title: String,
    text: String,
    blocks: Vec<WebBlock>,
    page_style: WebStyle,
}

#[derive(Debug, Clone)]
struct OpenBlock {
    tag: String,
    kind: WebBlockKind,
    style: WebStyle,
    text: String,
}

fn apply_declaration_style(target: &mut WebStyle, source: &WebStyleDecl) {
    if source.color.is_some() {
        target.color = source.color;
    }
    if source.background.is_some() {
        target.background = source.background;
    }
    if source.font_family.is_some() {
        target.font_family = source.font_family.clone();
    }
    if source.font_size_px.is_some() {
        target.font_size_px = source.font_size_px;
    }
    if source.bold.is_some() {
        target.bold = source.bold;
    }
    if source.align.is_some() {
        target.align = source.align;
    }
}

fn parse_color(value: &str) -> Option<(u8, u8, u8)> {
    let value = value.trim().to_ascii_lowercase();
    if value.is_empty() || value == "transparent" || value.contains("url(") {
        return None;
    }
    if let Some(hex) = value.strip_prefix('#') {
        match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()?;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()?;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()?;
                return Some((r * 17, g * 17, b * 17));
            }
            6 => {
                return Some((
                    u8::from_str_radix(&hex[0..2], 16).ok()?,
                    u8::from_str_radix(&hex[2..4], 16).ok()?,
                    u8::from_str_radix(&hex[4..6], 16).ok()?,
                ));
            }
            _ => return None,
        }
    }
    if let Some(inner) = value
        .strip_prefix("rgb(")
        .or_else(|| value.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let mut parts = inner.split(',').map(str::trim);
        let r = parts.next()?.parse::<u8>().ok()?;
        let g = parts.next()?.parse::<u8>().ok()?;
        let b = parts.next()?.parse::<u8>().ok()?;
        return Some((r, g, b));
    }
    Some(match value.as_str() {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (220, 50, 50),
        "green" => (40, 160, 70),
        "blue" => (50, 90, 220),
        "gray" | "grey" => (128, 128, 128),
        "orange" => (230, 140, 30),
        "purple" => (140, 70, 180),
        "yellow" => (220, 200, 40),
        "teal" => (30, 140, 140),
        "navy" => (30, 50, 120),
        "magenta" => (200, 50, 180),
        "cyan" => (40, 170, 200),
        "brown" => (140, 90, 50),
        _ => return None,
    })
}

fn parse_font_size_px(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    let number = |suffix: &str| -> Option<f32> {
        value
            .strip_suffix(suffix)
            .and_then(|number| number.parse::<f32>().ok())
    };
    let px = if value.ends_with("px") {
        number("px")?
    } else if value.ends_with("rem") {
        number("rem")? * 16.0
    } else if value.ends_with("em") {
        number("em")? * 16.0
    } else if value.ends_with("pt") {
        number("pt")? * 4.0 / 3.0
    } else if value.ends_with('%') {
        number("%")? * 0.16
    } else {
        value.parse::<f32>().ok()?
    };
    (6.0..=48.0).contains(&px).then_some(px)
}

fn parse_declarations(input: &str) -> WebStyleDecl {
    let mut style = WebStyleDecl::default();
    for declaration in input.split(';') {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let property = property.trim().to_ascii_lowercase();
        let value = value
            .trim()
            .trim_end_matches("!important")
            .trim()
            .to_string();
        match property.as_str() {
            "color" => style.color = parse_color(&value),
            "background-color" => style.background = parse_color(&value),
            "background" => {
                if let Some(color) = parse_color(&value) {
                    style.background = Some(color);
                }
            }
            "font-family" => {
                if let Some(family) = value.split(',').next().map(str::trim)
                    && !family.is_empty()
                {
                    style.font_family = Some(family.trim_matches(['"', '\'']).to_string());
                }
            }
            "font" => {
                // 常见简写：`16px/1.6 system-ui, sans-serif` 或 `bold 14px serif`。
                let parts: Vec<&str> = value.split_whitespace().collect();
                for (index, part) in parts.iter().enumerate() {
                    if *part == "bold" || *part == "bolder" {
                        style.bold = Some(true);
                    }
                    let size_part = part.split('/').next().unwrap_or(part);
                    if let Some(size) = parse_font_size_px(size_part) {
                        style.font_size_px = Some(size);
                        let family = parts[index + 1..].join(" ");
                        if let Some(family) = family.split(',').next().map(str::trim)
                            && !family.is_empty()
                        {
                            style.font_family = Some(family.trim_matches(['"', '\'']).to_string());
                        }
                        break;
                    }
                }
            }
            "font-size" => style.font_size_px = parse_font_size_px(&value),
            "font-weight" => {
                let weight = value.to_ascii_lowercase();
                style.bold = Some(
                    weight == "bold"
                        || weight == "bolder"
                        || weight.parse::<u32>().is_ok_and(|weight| weight >= 600),
                );
            }
            "text-align" => {
                style.align = Some(match value.to_ascii_lowercase().as_str() {
                    "center" => WebAlign::Center,
                    "right" => WebAlign::Right,
                    _ => WebAlign::Left,
                })
            }
            _ => {}
        }
    }
    style
}

fn parse_selector(text: &str) -> Option<CssSelector> {
    let text = text.trim();
    if text.is_empty() || text.contains([' ', '>', '+', '~', '[', ']', ':', ',']) {
        return None;
    }
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut tag = None;
    if index < bytes.len() && bytes[index] == b'*' {
        index += 1;
    } else if index < bytes.len() && (bytes[index].is_ascii_alphabetic() || bytes[index] == b'_') {
        let start = index;
        while index < bytes.len()
            && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'-' | b'_'))
        {
            index += 1;
        }
        tag = Some(text[start..index].to_ascii_lowercase());
    }
    let mut classes = Vec::new();
    let mut id = None;
    while index < bytes.len() {
        let kind = bytes[index];
        if kind != b'.' && kind != b'#' {
            return None;
        }
        index += 1;
        let start = index;
        while index < bytes.len()
            && (bytes[index].is_ascii_alphanumeric() || matches!(bytes[index], b'-' | b'_'))
        {
            index += 1;
        }
        if start == index {
            return None;
        }
        let identifier = text[start..index].to_string();
        if kind == b'.' {
            classes.push(identifier);
        } else {
            id = Some(identifier);
        }
    }
    let specificity =
        tag.as_ref().map_or(0, |_| 1) + classes.len() as u16 * 10 + id.as_ref().map_or(0, |_| 100);
    Some(CssSelector {
        tag,
        classes,
        id,
        specificity,
    })
}

fn strip_css_comments(css: &str) -> String {
    let mut output = String::with_capacity(css.len());
    let mut index = 0;
    while index < css.len() {
        if css[index..].starts_with("/*") {
            if let Some(close) = css[index + 2..].find("*/") {
                index += 2 + close + 2;
            } else {
                break;
            }
        } else {
            let ch = css[index..].chars().next().expect("index within string");
            output.push(ch);
            index += ch.len_utf8();
        }
    }
    output
}

fn parse_css(css: &str) -> Vec<CssRule> {
    let css = strip_css_comments(css);
    let mut rules = Vec::new();
    let mut index = 0;
    let mut order = 0;
    while let Some(open) = css[index..].find('{') {
        let open = index + open;
        let selector_text = css[index..open].trim();
        let Some(close) = css[open..].find('}') else {
            break;
        };
        let close = open + close;
        index = close + 1;
        if selector_text.starts_with('@') || selector_text.is_empty() {
            continue;
        }
        let style = parse_declarations(&css[open + 1..close]);
        let selectors: Vec<CssSelector> = selector_text
            .split(',')
            .filter_map(parse_selector)
            .collect();
        if selectors.is_empty() {
            continue;
        }
        rules.push(CssRule {
            selectors,
            style,
            order,
        });
        order += 1;
    }
    rules
}

fn selector_matches(
    selector: &CssSelector,
    tag: &str,
    classes: &[String],
    id: Option<&str>,
) -> bool {
    selector
        .tag
        .as_deref()
        .is_none_or(|selector_tag| selector_tag == tag)
        && selector
            .classes
            .iter()
            .all(|class| classes.iter().any(|candidate| candidate == class))
        && selector
            .id
            .as_deref()
            .is_none_or(|selector_id| Some(selector_id) == id)
}

fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn default_heading_px(level: u8) -> f32 {
    match level {
        1 => 26.0,
        2 => 21.0,
        3 => 18.0,
        4 => 16.0,
        5 => 15.0,
        _ => 14.0,
    }
}

fn style_for_tag(tag: &ParsedTag, base: &WebStyle, rules: &[CssRule]) -> WebStyle {
    let mut style = base.clone();
    if let Some(level) = heading_level(&tag.name) {
        style.bold.get_or_insert(true);
        style.font_size_px.get_or_insert(default_heading_px(level));
    }
    if tag.name == "pre" {
        style.font_size_px.get_or_insert(12.0);
    }
    let classes = tag.classes();
    let id = tag.id();
    let mut matching: Vec<(u16, usize, &WebStyleDecl)> = Vec::new();
    for rule in rules {
        if rule
            .selectors
            .iter()
            .any(|selector| selector_matches(selector, &tag.name, &classes, id))
        {
            let specificity = rule
                .selectors
                .iter()
                .filter(|selector| selector_matches(selector, &tag.name, &classes, id))
                .map(|selector| selector.specificity)
                .max()
                .unwrap_or(0);
            matching.push((specificity, rule.order, &rule.style));
        }
    }
    matching.sort_by_key(|(specificity, order, _)| (*specificity, *order));
    for (_, _, declarations) in matching {
        apply_declaration_style(&mut style, declarations);
    }
    if let Some(inline) = tag.attrs.get("style") {
        let declarations = parse_declarations(inline);
        apply_declaration_style(&mut style, &declarations);
    }
    style
}

fn block_kind(name: &str) -> WebBlockKind {
    if let Some(level) = heading_level(name) {
        WebBlockKind::Heading(level)
    } else {
        match name {
            "li" => WebBlockKind::ListItem,
            "blockquote" => WebBlockKind::Quote,
            "pre" => WebBlockKind::Code,
            _ => WebBlockKind::Paragraph,
        }
    }
}

fn append_block_text(block: &mut OpenBlock, text: &str) {
    let decoded = decode_entities(text);
    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return;
    }
    if !block.text.is_empty() && !block.text.ends_with([' ', '\n']) {
        block.text.push(' ');
    }
    block.text.push_str(&collapsed);
}

fn flush_block(stack: &mut Vec<OpenBlock>, blocks: &mut Vec<WebBlock>) {
    let Some(mut block) = stack.pop() else {
        return;
    };
    block.text = block.text.trim().to_string();
    if block.text.is_empty() {
        return;
    }
    blocks.push(WebBlock {
        text: block.text,
        kind: block.kind,
        style: block.style,
    });
}

fn close_block(stack: &mut Vec<OpenBlock>, blocks: &mut Vec<WebBlock>, name: &str) {
    let Some(position) = stack.iter().rposition(|block| block.tag == name) else {
        return;
    };
    while stack.len() > position + 1 {
        flush_block(stack, blocks);
    }
    flush_block(stack, blocks);
}

fn parse_html_page(html: &str, css: &str) -> ParsedHtml {
    let lower = html.to_ascii_lowercase();
    let title = extract_title(html, &lower);
    let rules = parse_css(css);
    let mut page_style = WebStyle::default();
    let mut stack: Vec<OpenBlock> = Vec::new();
    let mut blocks: Vec<WebBlock> = Vec::new();
    let mut index = 0;

    while index < html.len() {
        if html.as_bytes()[index] == b'<' {
            let Some(relative_end) = lower[index..].find('>') else {
                break;
            };
            let end = index + relative_end;
            let raw = &html[index + 1..end];
            if raw.starts_with("!--") {
                if let Some(close) = lower[end..].find("-->") {
                    index = end + close + 3;
                } else {
                    break;
                }
                continue;
            }
            if let Some(tag) = parse_tag(raw) {
                if matches!(
                    tag.name.as_str(),
                    "script" | "style" | "head" | "noscript" | "template"
                ) && !tag.closing
                {
                    let close_tag = format!("</{}", tag.name);
                    if let Some(relative_close) = lower[end..].find(&close_tag) {
                        let close_start = end + relative_close;
                        if let Some(relative_end) = lower[close_start..].find('>') {
                            index = close_start + relative_end + 1;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                    continue;
                }
                if tag.name == "br" {
                    if let Some(block) = stack.last_mut() {
                        block.text.push('\n');
                    }
                } else if tag.closing {
                    if is_block_tag(&tag.name) {
                        close_block(&mut stack, &mut blocks, &tag.name);
                    }
                } else {
                    if tag.name == "html" || tag.name == "body" {
                        let style = style_for_tag(&tag, &page_style, &rules);
                        page_style = style;
                    }
                    if is_block_tag(&tag.name) && !tag.self_closing {
                        let base = stack
                            .last()
                            .map(|block| block.style.clone())
                            .unwrap_or_else(|| page_style.clone());
                        let style = style_for_tag(&tag, &base, &rules);
                        stack.push(OpenBlock {
                            tag: tag.name.clone(),
                            kind: block_kind(&tag.name),
                            style,
                            text: String::new(),
                        });
                    }
                }
            }
            index = end + 1;
            continue;
        }

        let next = lower[index..]
            .find('<')
            .map(|offset| index + offset)
            .unwrap_or(html.len());
        let text = &html[index..next];
        if !text.trim().is_empty() {
            if stack.is_empty() {
                stack.push(OpenBlock {
                    tag: "p".to_string(),
                    kind: WebBlockKind::Paragraph,
                    style: page_style.clone(),
                    text: String::new(),
                });
            }
            if let Some(block) = stack.last_mut() {
                append_block_text(block, text);
            }
        }
        index = next;
    }

    while !stack.is_empty() {
        flush_block(&mut stack, &mut blocks);
    }
    let text = blocks
        .iter()
        .map(|block| block.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    ParsedHtml {
        title,
        text,
        blocks,
        page_style,
    }
}

fn extract_inline_css(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut output = String::new();
    let mut index = 0;
    while let Some(relative_start) = lower[index..].find("<style") {
        let start = index + relative_start;
        let Some(relative_open_end) = lower[start..].find('>') else {
            break;
        };
        let content_start = start + relative_open_end + 1;
        let Some(relative_close) = lower[content_start..].find("</style") else {
            break;
        };
        let content_end = content_start + relative_close;
        output.push_str(&html[content_start..content_end]);
        output.push('\n');
        let Some(relative_close_end) = lower[content_end..].find('>') else {
            break;
        };
        index = content_end + relative_close_end + 1;
    }
    output
}

fn stylesheet_links(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut links = Vec::new();
    let mut index = 0;
    while let Some(relative_start) = lower[index..].find("<link") {
        let start = index + relative_start;
        let Some(relative_end) = lower[start..].find('>') else {
            break;
        };
        let end = start + relative_end;
        if let Some(tag) = parse_tag(&html[start + 1..end]) {
            let rel = tag.attrs.get("rel").cloned().unwrap_or_default();
            if rel
                .split_whitespace()
                .any(|value| value.eq_ignore_ascii_case("stylesheet"))
                && let Some(href) = tag.attrs.get("href")
            {
                links.push(href.clone());
            }
        }
        index = end + 1;
    }
    links
}

fn collect_css(client: &reqwest::blocking::Client, base_url: &str, html: &str) -> String {
    let mut css = extract_inline_css(html);
    let base = reqwest::Url::parse(base_url).ok();
    if let Some(base) = base {
        for href in stylesheet_links(html).into_iter().take(MAX_STYLESHEETS) {
            let Ok(url) = base.join(&href) else {
                continue;
            };
            // 样式表是增强项；不要让一个慢 CSS 拖住整页文本。
            let Ok(response) = client.get(url).timeout(Duration::from_secs(4)).send() else {
                continue;
            };
            if !response.status().is_success() {
                continue;
            }
            let Ok(text) = response.text() else {
                continue;
            };
            css.extend(text.chars().take(MAX_CSS_CHARS));
            css.push('\n');
        }
    }
    css
}

/// 极简 HTML → 文本：跳过脚本/样式/头部，按块级标签换行并解码常见实体。
pub fn html_to_text(html: &str) -> (String, String) {
    let lower = html.to_ascii_lowercase();
    let title = extract_title(html, &lower);
    let mut text = String::new();
    let mut index = 0usize;

    while index < html.len() {
        if html.as_bytes()[index] == b'<' {
            let Some(relative_end) = lower[index..].find('>') else {
                break;
            };
            let end = index + relative_end;
            let tag = &lower[index + 1..end];

            if tag.starts_with("!--") {
                if let Some(close) = lower[end..].find("-->") {
                    index = end + close + 3;
                } else {
                    break;
                }
                continue;
            }

            let closing = tag.starts_with('/');
            let name = tag
                .trim_start_matches('/')
                .trim_start_matches('!')
                .split(|ch: char| ch.is_whitespace() || ch == '/')
                .next()
                .unwrap_or_default();

            if !closing && matches!(name, "script" | "style" | "head") {
                let close_tag = format!("</{name}");
                if let Some(relative_close) = lower[end..].find(&close_tag) {
                    let close_start = end + relative_close;
                    if let Some(relative_end) = lower[close_start..].find('>') {
                        index = close_start + relative_end + 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
                continue;
            }

            if name == "br" {
                text.push('\n');
            } else if closing && is_block_tag(name) {
                if matches!(
                    name,
                    "p" | "div" | "section" | "article" | "h1" | "h2" | "h3"
                ) {
                    text.push_str("\n\n");
                } else {
                    text.push('\n');
                }
            }
            index = end + 1;
            continue;
        }

        let next = html[index..]
            .find('<')
            .map(|offset| index + offset)
            .unwrap_or(html.len());
        text.push_str(&html[index..next]);
        index = next;
    }

    let decoded = decode_entities(&text);
    let mut lines = Vec::new();
    let mut previous_blank = true;
    for line in decoded.split('\n') {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if !previous_blank && !lines.is_empty() {
                lines.push(String::new());
            }
            previous_blank = true;
        } else {
            lines.push(collapsed);
            previous_blank = false;
        }
    }

    (title, lines.join("\n").trim().to_string())
}

fn extract_title(html: &str, lower: &str) -> String {
    let Some(open) = lower.find("<title") else {
        return String::new();
    };
    let Some(open_end) = lower[open..].find('>').map(|offset| open + offset) else {
        return String::new();
    };
    let Some(close) = lower[open_end..].find("</title") else {
        return String::new();
    };
    let close = open_end + close;
    normalize_plain(&decode_entities(&strip_tags(&html[open_end + 1..close])))
}

fn strip_tags(value: &str) -> String {
    let mut output = String::new();
    let mut in_tag = false;
    for ch in value.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => output.push(ch),
            _ => {}
        }
    }
    output
}

fn is_block_tag(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "li"
            | "ul"
            | "ol"
            | "tr"
            | "td"
            | "th"
            | "table"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "blockquote"
            | "pre"
            | "title"
    )
}

fn decode_entities(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '&' {
            output.push(ch);
            continue;
        }
        let mut entity = String::new();
        let mut closed = false;
        while entity.len() < 10 {
            match chars.peek() {
                Some(';') => {
                    chars.next();
                    closed = true;
                    break;
                }
                Some(next) if next.is_ascii_alphanumeric() || *next == '#' => {
                    entity.push(*next);
                    chars.next();
                }
                _ => break,
            }
        }
        if !closed {
            output.push('&');
            output.push_str(&entity);
            continue;
        }
        match entity.as_str() {
            "amp" => output.push('&'),
            "lt" => output.push('<'),
            "gt" => output.push('>'),
            "quot" => output.push('"'),
            "apos" | "#39" => output.push('\''),
            "nbsp" => output.push(' '),
            "mdash" => output.push('—'),
            "ndash" => output.push('–'),
            "hellip" => output.push('…'),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                if let Ok(code) = u32::from_str_radix(&entity[2..], 16)
                    && let Some(decoded) = char::from_u32(code)
                {
                    output.push(decoded);
                }
            }
            _ if entity.starts_with('#') => {
                if let Ok(code) = entity[1..].parse::<u32>()
                    && let Some(decoded) = char::from_u32(code)
                {
                    output.push(decoded);
                }
            }
            _ => {
                output.push('&');
                output.push_str(&entity);
                output.push(';');
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_and_readable_text() {
        let html = r#"
            <html><head><title> 示例 &amp; 页面 </title>
            <style>.hidden { display: none }</style>
            <script>alert('no')</script></head>
            <body>
              <h1>Hello &lt;World&gt;</h1>
              <p>第一段&nbsp;文字。</p>
              <p>第二段<br>换行</p>
              <script>still ignored</script>
            </body></html>
        "#;
        let (title, text) = html_to_text(html);
        assert_eq!(title, "示例 & 页面");
        assert!(text.contains("Hello <World>"), "{text}");
        assert!(text.contains("第一段 文字。"), "{text}");
        assert!(text.contains("第二段\n换行"), "{text}");
        assert!(!text.contains("alert"), "{text}");
        assert!(!text.contains("display"), "{text}");
    }

    #[test]
    fn decodes_numeric_entities() {
        assert_eq!(decode_entities("&#65;&#x42;"), "AB");
    }

    #[test]
    fn parses_css_aware_blocks() {
        let html = r#"
            <html><head><title>Styled</title>
            <style>
              body { background: #101010; color: #eee; font-family: "DejaVu Sans"; }
              h1 { color: #ff0000; font-size: 24px; }
              p { font-size: 15px; }
              .muted { color: rgb(10, 20, 30); font-weight: bold; }
            </style></head>
            <body><h1>Hello</h1><p class="muted">World</p>
            <ul><li>One</li><li>Two</li></ul></body></html>
        "#;
        let parsed = parse_html_page(html, &extract_inline_css(html));
        assert_eq!(parsed.title, "Styled");
        assert_eq!(parsed.page_style.background, Some((16, 16, 16)));
        assert!(parsed.page_style.font_family.as_deref() == Some("DejaVu Sans"));
        assert!(parsed.blocks.iter().any(|block| {
            matches!(block.kind, WebBlockKind::Heading(1))
                && block.text == "Hello"
                && block.style.color == Some((255, 0, 0))
        }));
        assert!(parsed.blocks.iter().any(|block| {
            block.text == "World"
                && block.style.color == Some((10, 20, 30))
                && block.style.bold == Some(true)
        }));
        assert_eq!(
            parsed
                .blocks
                .iter()
                .filter(|block| matches!(block.kind, WebBlockKind::ListItem))
                .count(),
            2
        );
    }

    #[test]
    fn extracts_stylesheet_links_and_parses_colors() {
        let html = r#"<link rel="stylesheet" href="/site.css"><link rel="icon" href="x.ico">"#;
        assert_eq!(stylesheet_links(html), vec!["/site.css".to_string()]);
        assert_eq!(parse_color("#abc"), Some((170, 187, 204)));
        assert_eq!(parse_color("rgb(1, 2, 3)"), Some((1, 2, 3)));
        assert_eq!(parse_color("transparent"), None);
    }

    #[test]
    fn error_chain_includes_causes() {
        #[derive(Debug)]
        struct Outer(std::io::Error);
        impl std::fmt::Display for Outer {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(formatter, "外层错误")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        let error = Outer(std::io::Error::other("底层原因"));
        let text = error_chain(&error);
        assert!(text.contains("外层错误"), "{text}");
        assert!(text.contains("底层原因"), "{text}");
    }
}
