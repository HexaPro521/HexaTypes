//! Formats JSON without touching its order, numbers or texts.

/// With `indent`, one item per line; without, as short as possible. The error says where the JSON is wrong.
pub fn format(text: &str, indent: Option<&str>) -> Result<String, String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).map_err(|e| e.to_string())?;
    let mut out = String::with_capacity(text.len());
    let mut depth = 0;
    let line = |out: &mut String, depth: usize| {
        if let Some(unit) = indent {
            out.push('\n');
            for _ in 0..depth {
                out.push_str(unit);
            }
        }
    };
    let mut chars = text.chars().filter({
        // White space counts only inside of texts.
        let (mut quoted, mut escaped) = (false, false);
        move |c| {
            if quoted {
                quoted = escaped || *c != '"';
                escaped = !escaped && *c == '\\';
                return true;
            }
            quoted = *c == '"';
            !c.is_ascii_whitespace()
        }
    }).peekable();
    let (mut quoted, mut escaped) = (false, false);
    while let Some(c) = chars.next() {
        if quoted {
            out.push(c);
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '{' | '[' => {
                out.push(c);
                if let Some(end) = chars.next_if(|n| matches!(n, '}' | ']')) {
                    out.push(end);
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth -= 1;
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(if indent.is_some() { ": " } else { ":" }),
            _ => {
                quoted = c == '"';
                out.push(c);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn keeps_everything_but_the_spaces() {
        let t = r#" {"b" : 1.50e3, "a":[ ],"c":[1, {"x y":"a, \\\" : {"}],"d":{ }, "e":12345678901234567890123 } "#;
        let short = r#"{"b":1.50e3,"a":[],"c":[1,{"x y":"a, \\\" : {"}],"d":{},"e":12345678901234567890123}"#;
        assert_eq!(format(t, None).unwrap(), short);
        let long = format(t, Some("  ")).unwrap();
        assert!(long.starts_with("{\n  \"b\": 1.50e3,\n  \"a\": [],\n  \"c\": [\n    1,\n    {\n"), "{long}");
        assert!(long.ends_with("\n}"));
        assert_eq!(format(&long, None).unwrap(), short);
        assert_eq!(format("\"\\\\\"", Some(" ")).unwrap(), "\"\\\\\"");
        assert!(format("{\"a\": 1,}", None).unwrap_err().contains("line 1"));
    }
}
