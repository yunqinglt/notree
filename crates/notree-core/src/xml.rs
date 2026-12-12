use std::fmt::Write as _;

use roxmltree::{Document, Node};

use crate::error::{Error, Result};
use crate::model::{
    Anchor, Connector, ConnectorKind, Endpoint, FORMAT_VERSION, Face, FaceKind, Frame, ImageFit,
    Notebook, Rect,
};

/// 解析并校验一个 `.notree.xml` 文档。
pub fn from_str(text: &str) -> Result<Notebook> {
    let document = Document::parse(text)?;
    let root = document.root_element();

    if root.tag_name().name() != "notebook" {
        return Err(Error::Invalid(format!(
            "根元素应为 <notebook>，实际为 <{}>",
            root.tag_name().name()
        )));
    }

    let version = required_u32(root, "version")?;
    if version != FORMAT_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let id = required_attr(root, "id")?;
    let title = required_attr(root, "title")?;

    let mut faces = Vec::new();
    let mut frames = Vec::new();
    let mut connectors = Vec::new();

    for section in root.children().filter(Node::is_element) {
        match section.tag_name().name() {
            "faces" => {
                for node in section
                    .children()
                    .filter(|node| node.is_element() && node.tag_name().name() == "face")
                {
                    faces.push(parse_face(node)?);
                }
            }
            "frames" => {
                for node in section
                    .children()
                    .filter(|node| node.is_element() && node.tag_name().name() == "frame")
                {
                    frames.push(parse_frame(node)?);
                }
            }
            "connectors" => {
                for node in section
                    .children()
                    .filter(|node| node.is_element() && node.tag_name().name() == "connector")
                {
                    connectors.push(parse_connector(node)?);
                }
            }
            _ => {}
        }
    }

    let notebook = Notebook {
        version,
        id,
        title,
        faces,
        frames,
        connectors,
    };
    notebook.validate()?;
    Ok(notebook)
}

/// 把笔记本确定为稳定的 XML 文本。
pub fn to_string(notebook: &Notebook) -> Result<String> {
    notebook.validate()?;

    let mut output = String::new();
    output.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    writeln!(
        output,
        "<notebook version=\"{}\" id=\"{}\" title=\"{}\">",
        notebook.version,
        escape(&notebook.id),
        escape(&notebook.title)
    )
    .expect("writing to String cannot fail");

    output.push_str("  <faces>\n");
    for face in &notebook.faces {
        let rect = face.rect;
        writeln!(
            output,
            "    <face id=\"{}\" type=\"{}\" title=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\">",
            escape(&face.id),
            face.kind.type_name(),
            escape(&face.title),
            num(rect.x),
            num(rect.y),
            num(rect.width),
            num(rect.height)
        )
        .expect("writing to String cannot fail");

        match &face.kind {
            FaceKind::Note { markdown } => {
                output.push_str("      <note format=\"markdown\"><![CDATA[\n");
                // 若正文包含 CDATA 结束序列，拆成多个 CDATA 区段。解析时会按顺序拼接。
                output.push_str(&markdown.replace("]]>", "]]]]><![CDATA[>"));
                output.push_str("]]></note>\n");
            }
            FaceKind::Code {
                path,
                start,
                end,
                revision,
            } => {
                write!(output, "      <code path=\"{}\"", escape(path))
                    .expect("writing to String cannot fail");
                if let Some(start) = start {
                    write!(output, " start=\"{start}\"").expect("writing to String cannot fail");
                }
                if let Some(end) = end {
                    write!(output, " end=\"{end}\"").expect("writing to String cannot fail");
                }
                if let Some(revision) = revision {
                    write!(output, " revision=\"{}\"", escape(revision))
                        .expect("writing to String cannot fail");
                }
                output.push_str("/>\n");
            }
            FaceKind::Image { path, fit } => {
                writeln!(
                    output,
                    "      <image path=\"{}\" fit=\"{}\"/>",
                    escape(path),
                    fit.as_str()
                )
                .expect("writing to String cannot fail");
            }
        }
        output.push_str("    </face>\n");
    }
    output.push_str("  </faces>\n");

    output.push_str("  <frames>\n");
    for frame in &notebook.frames {
        let rect = frame.rect;
        writeln!(
            output,
            "    <frame id=\"{}\" title=\"{}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
            escape(&frame.id),
            escape(&frame.title),
            num(rect.x),
            num(rect.y),
            num(rect.width),
            num(rect.height)
        )
        .expect("writing to String cannot fail");
    }
    output.push_str("  </frames>\n");

    output.push_str("  <connectors>\n");
    for connector in &notebook.connectors {
        writeln!(
            output,
            "    <connector id=\"{}\" type=\"{}\">",
            escape(&connector.id),
            connector.kind.as_str()
        )
        .expect("writing to String cannot fail");
        write_endpoint(&mut output, "from", &connector.from);
        write_endpoint(&mut output, "to", &connector.to);
        if let Some(label) = &connector.label {
            writeln!(output, "      <label>{}</label>", escape(label))
                .expect("writing to String cannot fail");
        }
        output.push_str("    </connector>\n");
    }
    output.push_str("  </connectors>\n");

    output.push_str("</notebook>\n");
    Ok(output)
}

fn write_endpoint(output: &mut String, tag: &str, endpoint: &Endpoint) {
    write!(output, "      <{tag} face=\"{}\"", escape(&endpoint.face))
        .expect("writing to String cannot fail");
    match endpoint.anchor {
        Some(Anchor::Line(line)) => {
            write!(output, " line=\"{line}\"").expect("writing to String cannot fail");
        }
        Some(Anchor::Page(page)) => {
            write!(output, " page=\"{page}\"").expect("writing to String cannot fail");
        }
        None => {}
    }
    output.push_str("/>\n");
}

fn parse_face(node: Node<'_, '_>) -> Result<Face> {
    let id = required_attr(node, "id")?;
    let title = required_attr(node, "title")?;
    let type_name = required_attr(node, "type")?;
    let rect = parse_rect(node)?;

    let kind = match type_name.as_str() {
        "note" => {
            let note = child_element(node, "note")
                .ok_or_else(|| Error::Invalid(format!("面 {id} 缺少 <note> 子元素")))?;
            if let Some(format) = note.attribute("format")
                && format != "markdown"
            {
                return Err(Error::Invalid(format!(
                    "面 {id} 的备注格式不受支持：{format}"
                )));
            }

            let mut markdown = String::new();
            for child in note.children().filter(Node::is_text) {
                if let Some(text) = child.text() {
                    markdown.push_str(text);
                }
            }
            // 写出器在 CDATA 开始后放置一个换行；约定只剥离这一个换行。
            if markdown.starts_with('\n') {
                markdown.remove(0);
            }

            FaceKind::Note { markdown }
        }
        "code" => {
            let code = child_element(node, "code")
                .ok_or_else(|| Error::Invalid(format!("面 {id} 缺少 <code> 子元素")))?;
            let path = required_attr(code, "path")?;
            let start = optional_u32(code, "start")?;
            let end = optional_u32(code, "end")?;
            let revision = code.attribute("revision").map(str::to_owned);
            FaceKind::Code {
                path,
                start,
                end,
                revision,
            }
        }
        "image" => {
            let image = child_element(node, "image")
                .ok_or_else(|| Error::Invalid(format!("面 {id} 缺少 <image> 子元素")))?;
            let path = required_attr(image, "path")?;
            let fit = match image.attribute("fit") {
                Some(value) => ImageFit::parse(value)?,
                None => ImageFit::default(),
            };
            FaceKind::Image { path, fit }
        }
        other => return Err(Error::UnsupportedFaceType(other.to_string())),
    };

    Ok(Face {
        id,
        title,
        rect,
        kind,
    })
}

fn parse_frame(node: Node<'_, '_>) -> Result<Frame> {
    Ok(Frame {
        id: required_attr(node, "id")?,
        title: required_attr(node, "title")?,
        rect: parse_rect(node)?,
    })
}

fn parse_connector(node: Node<'_, '_>) -> Result<Connector> {
    let id = required_attr(node, "id")?;
    let kind = match node.attribute("type") {
        Some(value) => ConnectorKind::parse(value)?,
        None => ConnectorKind::default(),
    };
    let from = parse_endpoint(node, "from", &id)?;
    let to = parse_endpoint(node, "to", &id)?;
    let label = child_element(node, "label")
        .and_then(|label| label.text())
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_owned);

    Ok(Connector {
        id,
        kind,
        from,
        to,
        label,
    })
}

fn parse_endpoint(node: Node<'_, '_>, tag: &str, connector_id: &str) -> Result<Endpoint> {
    let element = child_element(node, tag)
        .ok_or_else(|| Error::Invalid(format!("连线 {connector_id} 缺少 <{tag}> 子元素")))?;
    let face = required_attr(element, "face")?;
    let line = optional_u32(element, "line")?;
    let page = optional_u32(element, "page")?;
    let anchor = match (line, page) {
        (Some(_), Some(_)) => {
            return Err(Error::Invalid(format!(
                "连线 {connector_id} 的 <{tag}> 同时指定了 line 与 page"
            )));
        }
        (Some(line), None) => Some(Anchor::Line(line)),
        (None, Some(page)) => Some(Anchor::Page(page)),
        (None, None) => None,
    };
    Ok(Endpoint { face, anchor })
}

fn parse_rect(node: Node<'_, '_>) -> Result<Rect> {
    Ok(Rect::new(
        required_f64(node, "x")?,
        required_f64(node, "y")?,
        required_f64(node, "width")?,
        required_f64(node, "height")?,
    ))
}

fn child_element<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

fn required_attr(node: Node<'_, '_>, name: &str) -> Result<String> {
    node.attribute(name)
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid(format!("<{}> 缺少属性 {name}", node.tag_name().name())))
}

fn required_u32(node: Node<'_, '_>, name: &str) -> Result<u32> {
    let raw = required_attr(node, name)?;
    raw.parse::<u32>().map_err(|_| {
        Error::Invalid(format!(
            "<{}> 的属性 {name} 不是合法整数：{raw}",
            node.tag_name().name()
        ))
    })
}

fn optional_u32(node: Node<'_, '_>, name: &str) -> Result<Option<u32>> {
    let Some(raw) = node.attribute(name) else {
        return Ok(None);
    };
    raw.parse::<u32>().map(Some).map_err(|_| {
        Error::Invalid(format!(
            "<{}> 的属性 {name} 不是合法整数：{raw}",
            node.tag_name().name()
        ))
    })
}

fn required_f64(node: Node<'_, '_>, name: &str) -> Result<f64> {
    let raw = required_attr(node, name)?;
    raw.parse::<f64>().map_err(|_| {
        Error::Invalid(format!(
            "<{}> 的属性 {name} 不是合法数值：{raw}",
            node.tag_name().name()
        ))
    })
}

fn num(value: f64) -> String {
    let mut text = format!("{value}");
    if text == "-0" {
        text = "0".to_string();
    }
    text
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
