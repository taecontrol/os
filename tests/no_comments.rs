use std::fs;
use std::path::{Path, PathBuf};

fn find_rust_comment_lines(source: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut line = 1usize;
    let mut comment_lines = Vec::new();

    while i < len {
        let b = bytes[i];

        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }

        if let Some(after_raw) = skip_raw_string(bytes, i, &mut line) {
            i = after_raw;
            continue;
        }

        if b == b'"' {
            i = skip_quoted(bytes, i + 1, b'"', &mut line);
            continue;
        }

        if b == b'\''
            && let Some(after_char) = skip_char_literal(bytes, i)
        {
            i = after_char;
            continue;
        }

        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            comment_lines.push(line);
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            comment_lines.push(line);
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'\n' {
                    line += 1;
                    i += 1;
                } else if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < len && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        i += 1;
    }

    comment_lines
}

fn skip_raw_string(bytes: &[u8], start: usize, line: &mut usize) -> Option<usize> {
    let len = bytes.len();
    let prev_is_ident = start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
    if prev_is_ident {
        return None;
    }

    let r_pos = match bytes[start] {
        b'r' => start,
        b'b' | b'c' if start + 1 < len && bytes[start + 1] == b'r' => start + 1,
        _ => return None,
    };

    let mut pos = r_pos + 1;
    let mut hashes = 0usize;
    while pos < len && bytes[pos] == b'#' {
        hashes += 1;
        pos += 1;
    }

    if pos >= len || bytes[pos] != b'"' {
        return None;
    }
    pos += 1;

    while pos < len {
        if bytes[pos] == b'\n' {
            *line += 1;
            pos += 1;
            continue;
        }
        if bytes[pos] == b'"' {
            let mut end = pos + 1;
            let mut matched = 0usize;
            while matched < hashes && end < len && bytes[end] == b'#' {
                matched += 1;
                end += 1;
            }
            if matched == hashes {
                return Some(end);
            }
        }
        pos += 1;
    }

    Some(len)
}

fn skip_quoted(bytes: &[u8], mut i: usize, quote: u8, line: &mut usize) -> usize {
    let len = bytes.len();
    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if b == b'\n' {
            *line += 1;
        }
        if b == quote {
            return i + 1;
        }
        i += 1;
    }
    len
}

fn skip_char_literal(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    if start + 2 >= len {
        return None;
    }
    if bytes[start + 1] == b'\\' {
        let mut i = start + 2;
        while i < len && bytes[i] != b'\n' {
            if bytes[i] == b'\'' {
                return Some(i + 1);
            }
            i += 1;
        }
        return None;
    }
    let slice = std::str::from_utf8(&bytes[start + 1..]).ok()?;
    let ch = slice.chars().next()?;
    if ch == '\n' || ch == '\'' {
        return None;
    }
    let closing = start + 1 + ch.len_utf8();
    if closing < len && bytes[closing] == b'\'' {
        return Some(closing + 1);
    }
    None
}

fn collect_rust_files(root: &Path, out: &mut Vec<PathBuf>) {
    if !root.exists() {
        return;
    }
    if root.is_file() {
        if root.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(root.to_path_buf());
        }
        return;
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(root)
        .expect("read directory")
        .map(|entry| entry.expect("read dir entry").path())
        .collect();
    entries.sort();
    for entry in entries {
        collect_rust_files(&entry, out);
    }
}

#[test]
fn rust_sources_contain_no_comments() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for target in ["build.rs", "src", "database", "tests", "examples"] {
        collect_rust_files(&manifest_dir.join(target), &mut files);
    }

    let mut violations = Vec::new();
    for path in files {
        let source = fs::read_to_string(&path).expect("read rust source");
        let lines = find_rust_comment_lines(&source);
        for line in lines {
            let relative = path.strip_prefix(manifest_dir).unwrap_or(&path);
            violations.push(format!("{}:{line}", relative.display()));
        }
    }

    assert!(
        violations.is_empty(),
        "Comments are not allowed in Rust source files:\n{}",
        violations.join("\n"),
    );
}

#[test]
fn rust_comment_scanner_detects_comments_and_ignores_literals() {
    let clean = concat!(
        "fn f<'a>(s: &'a str) -> &'static str {\n",
        "    let _ = \"https://example.com/*not*/\";\n",
        "    let _ = r#\"// not a comment /* either */\"#;\n",
        "    let _ = '/';\n",
        "    s\n",
        "}\n",
    );
    assert!(find_rust_comment_lines(clean).is_empty());

    let line_comment = concat!("fn a() {}\n", "//", " forbidden\n");
    assert_eq!(find_rust_comment_lines(line_comment), vec![2]);

    let doc_comment = concat!("///", " forbidden\n", "fn a() {}\n");
    assert_eq!(find_rust_comment_lines(doc_comment), vec![1]);

    let nested_block = concat!(
        "fn a() {\n",
        "/*",
        " outer ",
        "/*",
        " inner ",
        "*/",
        " end ",
        "*/",
        "\n}\n"
    );
    assert_eq!(find_rust_comment_lines(nested_block), vec![2]);
}
