//! A small XML tree for TTML documents.

use au_contracts::error::CoreError;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::reader::Reader;

use super::invalid;

const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 128;
const MAX_ELEMENTS: usize = 100_000;

pub(super) enum Node {
    Element(Element),
    Text(String),
}

pub(super) struct Element {
    pub(super) name: String,
    pub(super) attrs: Attrs,
    pub(super) children: Vec<Node>,
}

#[derive(Default)]
pub(super) struct Attrs {
    pub(super) begin: Option<String>,
    pub(super) end: Option<String>,
    pub(super) dur: Option<String>,
    pub(super) role: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) lang: Option<String>,
    pub(super) id: Option<String>,
    pub(super) key: Option<String>,
    pub(super) type_name: Option<String>,
    pub(super) target: Option<String>,
    pub(super) ruby: Option<String>,
}

pub(super) fn build_tree(body: &str) -> Result<Element, CoreError> {
    if body.len() > MAX_INPUT_BYTES {
        return Err(invalid("TTML is too large"));
    }
    let mut reader = Reader::from_str(body);
    reader.config_mut().allow_dangling_amp = true;
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let mut element_count = 0usize;
    loop {
        let event = reader.read_event().map_err(|_| invalid("invalid TTML"))?;
        match event {
            Event::Start(start) => {
                let element = make_element(&start, &mut element_count)?;
                if stack.len() >= MAX_DEPTH {
                    return Err(invalid("TTML is nested too deeply"));
                }
                stack.push(element);
            }
            Event::Empty(start) => {
                let element = make_element(&start, &mut element_count)?;
                attach(&mut stack, &mut root, Node::Element(element))?;
            }
            Event::End(_) => {
                let element = stack.pop().ok_or_else(|| invalid("invalid TTML"))?;
                attach(&mut stack, &mut root, Node::Element(element))?;
            }
            Event::Text(text) => {
                if !stack.is_empty() {
                    let content = text.xml10_content();
                    attach_text(&mut stack, &content);
                }
            }
            Event::CData(data) => {
                if !stack.is_empty() {
                    let content = data.xml10_content();
                    attach_text(&mut stack, &content);
                }
            }
            Event::GeneralRef(reference) => {
                if !stack.is_empty() {
                    let character = resolve_reference(&reference)?;
                    let mut buffer = [0u8; 4];
                    let encoded: &str = character.encode_utf8(&mut buffer);
                    attach_text(&mut stack, encoded);
                }
            }
            Event::DocType(_) => {
                return Err(invalid("TTML document type declarations are not allowed"));
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
            Event::Eof => {
                if stack.is_empty() {
                    break;
                }
                return Err(invalid("unexpected end of TTML"));
            }
        }
    }
    root.ok_or_else(|| invalid("TTML has no root element"))
}

fn make_element(start: &BytesStart<'_>, count: &mut usize) -> Result<Element, CoreError> {
    *count += 1;
    if *count > MAX_ELEMENTS {
        return Err(invalid("TTML has too many elements"));
    }
    let name = start.local_name().into_inner().to_ascii_lowercase();
    let attrs = parse_attrs(start)?;
    Ok(Element {
        name,
        attrs,
        children: Vec::new(),
    })
}

fn parse_attrs(start: &BytesStart<'_>) -> Result<Attrs, CoreError> {
    let mut attrs = Attrs::default();
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| invalid("invalid TTML attribute"))?;
        if attribute.key.as_namespace_binding().is_some() {
            continue;
        }
        let name = attribute.key.local_name();
        let slot = match name.into_inner() {
            "begin" => &mut attrs.begin,
            "end" => &mut attrs.end,
            "dur" => &mut attrs.dur,
            "role" => &mut attrs.role,
            "agent" => &mut attrs.agent,
            "lang" => &mut attrs.lang,
            "id" => &mut attrs.id,
            "key" => &mut attrs.key,
            "type" => &mut attrs.type_name,
            "for" => &mut attrs.target,
            "ruby" => &mut attrs.ruby,
            _ => continue,
        };
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| invalid("invalid TTML attribute value"))?;
        *slot = Some(value.into_owned());
    }
    Ok(attrs)
}

fn attach(stack: &mut [Element], root: &mut Option<Element>, node: Node) -> Result<(), CoreError> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
        return Ok(());
    }
    if root.is_some() {
        return Err(invalid("invalid TTML"));
    }
    if let Node::Element(element) = node {
        *root = Some(element);
    }
    Ok(())
}

fn attach_text(stack: &mut [Element], text: &str) {
    if text.is_empty() {
        return;
    }
    let Some(parent) = stack.last_mut() else {
        return;
    };
    if let Some(Node::Text(existing)) = parent.children.last_mut() {
        existing.push_str(text);
    } else {
        parent.children.push(Node::Text(text.to_owned()));
    }
}

fn resolve_reference(reference: &BytesRef<'_>) -> Result<char, CoreError> {
    if let Some(character) = reference
        .resolve_char_ref()
        .map_err(|_| invalid("invalid TTML character reference"))?
    {
        return Ok(character);
    }
    let name: &str = reference.as_ref();
    match name {
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "amp" => Ok('&'),
        "apos" => Ok('\''),
        "quot" => Ok('"'),
        _ => Err(invalid("unknown TTML entity reference")),
    }
}
