//! Pure-Rust Streaming XML Tokenizer & Escaper (for OOXML `.docx` & ODF `.odt`)

use super::CodecError;

#[derive(Debug, Clone)]
pub enum XmlEvent {
    Start {
        name: String,
        attrs: Vec<(String, String)>,
    },
    Empty {
        name: String,
        attrs: Vec<(String, String)>,
    },
    End {
        name: String,
    },
    Text(String),
}

pub fn attr_val<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

pub fn local_name(qname: &str) -> &str {
    match qname.rsplit_once(':') {
        Some((_, local)) => local,
        None => qname,
    }
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

pub fn unescape_xml(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{00A0}'),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn parse_xml(xml: &str) -> Result<Vec<XmlEvent>, CodecError> {
    let bytes = xml.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut events = Vec::with_capacity(256);

    while i < len {
        if bytes[i] != b'<' {
            let start = i;
            while i < len && bytes[i] != b'<' {
                i += 1;
            }
            let text = unescape_xml(&xml[start..i]);
            if !text.is_empty() {
                events.push(XmlEvent::Text(text));
            }
            continue;
        }

        if xml[i..].starts_with("<!--") {
            let end = xml[i + 4..]
                .find("-->")
                .map(|p| i + 4 + p + 3)
                .ok_or(CodecError::Xml("Unterminated XML comment"))?;
            i = end;
            continue;
        }
        if xml[i..].starts_with("<?") {
            let end = xml[i + 2..]
                .find("?>")
                .map(|p| i + 2 + p + 2)
                .ok_or(CodecError::Xml("Unterminated XML PI"))?;
            i = end;
            continue;
        }
        if xml[i..].starts_with("<![CDATA[") {
            let end_rel = xml[i + 9..]
                .find("]]>")
                .ok_or(CodecError::Xml("Unterminated CDATA"))?;
            events.push(XmlEvent::Text(xml[i + 9..i + 9 + end_rel].to_string()));
            i = i + 9 + end_rel + 3;
            continue;
        }
        if xml[i..].starts_with("<!") {
            let end = xml[i + 2..]
                .find('>')
                .map(|p| i + 2 + p + 1)
                .ok_or(CodecError::Xml("Unterminated XML declaration"))?;
            i = end;
            continue;
        }

        i += 1; // skip '<'
        if i < len && bytes[i] == b'/' {
            i += 1;
            let start = i;
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            let name = xml[start..i].trim().to_string();
            if i < len {
                i += 1;
            }
            events.push(XmlEvent::End { name });
            continue;
        }

        // Start or Empty element
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < len
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let name = xml[name_start..i].to_string();
        let mut attrs = Vec::new();
        let mut is_empty = false;

        loop {
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i >= len {
                return Err(CodecError::Xml("Unexpected EOF inside tag"));
            }
            if bytes[i] == b'>' {
                i += 1;
                break;
            }
            if bytes[i] == b'/' {
                is_empty = true;
                i += 1;
                if i < len && bytes[i] == b'>' {
                    i += 1;
                }
                break;
            }

            let attr_start = i;
            while i < len
                && bytes[i] != b'='
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'>'
                && bytes[i] != b'/'
            {
                i += 1;
            }
            let attr_key = xml[attr_start..i].to_string();
            while i < len && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut attr_value = String::new();
            if i < len && bytes[i] == b'=' {
                i += 1;
                while i < len && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < len && (bytes[i] == b'"' || bytes[i] == b'\'') {
                    let quote = bytes[i];
                    i += 1;
                    let val_start = i;
                    while i < len && bytes[i] != quote {
                        i += 1;
                    }
                    attr_value = unescape_xml(&xml[val_start..i]);
                    if i < len {
                        i += 1;
                    }
                }
            }
            if !attr_key.is_empty() {
                attrs.push((attr_key, attr_value));
            }
        }

        if is_empty {
            events.push(XmlEvent::Empty { name, attrs });
        } else {
            events.push(XmlEvent::Start { name, attrs });
        }
    }

    Ok(events)
}