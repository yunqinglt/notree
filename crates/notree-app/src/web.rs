//! 无浏览器引擎的网页抓取：使用浏览器 UA 拉取 HTML，再做轻量文本提取。

use std::thread;
use std::time::Duration;

const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 6_000;
const MAX_ATTEMPTS: usize = 3;

#[derive(Debug, Clone)]
pub struct WebPage {
    pub title: String,
    pub text: String,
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
        let (title, text) = html_to_text(&body);
        return Ok(WebPage {
            title: if title.is_empty() {
                url.to_string()
            } else {
                title
            },
            text: truncate_text(text),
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
