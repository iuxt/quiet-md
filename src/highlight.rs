//! Code block syntax colouring: a small lexer for common languages with
//! colours from the document theme. Unknown languages and Plain Text stay uncoloured.

use crate::theme::c;
use gpui::Hsla;
use std::ops::Range;

/// A coloured range; `true` = italic (comments).
pub type Span = (Range<usize>, Hsla, bool);

pub(crate) struct CodeHighlight {
    pub spans: Vec<Span>,
    restarts: Vec<usize>,
}

impl CodeHighlight {
    pub fn bytes(&self) -> usize {
        self.spans.capacity() * std::mem::size_of::<Span>() + self.restarts.capacity() * std::mem::size_of::<usize>()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tok {
    Comment,
    Keyword,
    Literal,
    String,
    Number,
    BuiltIn,
    Type,
    Title,
    Tag,
    Attr,
}

/// The theme's `.token.*` colours.
fn color(t: Tok) -> Hsla {
    let key = match t {
        Tok::Comment => "syntax.comment",
        Tok::Keyword => "syntax.keyword",
        Tok::Tag => "syntax.tag",
        Tok::Literal => "syntax.literal",
        Tok::Number => "syntax.number",
        Tok::String => "syntax.string",
        Tok::Type => "syntax.type",
        Tok::Attr => "syntax.attr",
        Tok::BuiltIn | Tok::Title => "syntax.function",
    };
    crate::editor_theme::style().color(key).unwrap_or_else(|| c(0x8d9096))
}

#[derive(Default)]
struct Syntax {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    keywords: &'static [&'static str],
    literals: &'static [&'static str],
    builtins: &'static [&'static str],
    types: &'static [&'static str],
    /// Keywords whose following identifier is a definition name (title).
    defs: &'static [&'static str],
    /// `name!` is a macro (Rust).
    bang_macros: bool,
    /// `$var` / `@var` style variables.
    sigil_vars: &'static str,
    /// Capitalised identifiers are types.
    caps_types: bool,
    case_insensitive: bool,
    /// Python-style `f"…"` prefixes and `"""…"""` strings.
    py_strings: bool,
    shell_words: bool,
}

const C_LIKE_LITERALS: &[&str] = &["true", "false", "null", "nullptr", "NULL", "undefined", "nil", "None", "True", "False"];

fn syntax(lang: &str) -> Option<Syntax> {
    let s = match lang {
        "Rust" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"",
            keywords: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if",
                "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static",
                "struct", "super", "trait", "type", "unsafe", "use", "where", "while", "union", "macro_rules",
            ],
            literals: &["true", "false", "Some", "None", "Ok", "Err"],
            types: &[
                "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "str",
                "char", "bool", "Box", "Option", "Result", "String", "Vec",
            ],
            defs: &["fn", "struct", "enum", "trait", "mod", "type", "union"],
            bang_macros: true,
            ..Default::default()
        },
        "JavaScript" | "TypeScript" | "CoffeeScript" | "JSON" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'`",
            keywords: &[
                "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete",
                "do", "else", "enum", "export", "extends", "finally", "for", "from", "function", "get", "if", "implements",
                "import", "in", "instanceof", "interface", "let", "new", "of", "private", "protected", "public", "readonly",
                "return", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while",
                "with", "yield", "declare", "namespace", "abstract", "keyof",
            ],
            literals: &["true", "false", "null", "undefined", "NaN", "Infinity"],
            builtins: &[
                "console", "window", "document", "Math", "JSON", "Promise", "Object", "Array", "String", "Number", "Boolean",
                "Symbol", "Map", "Set", "Date", "Error", "RegExp", "require", "module", "exports", "parseInt", "parseFloat",
            ],
            types: &["string", "number", "boolean", "any", "unknown", "never", "object", "bigint"],
            defs: &["function", "class", "interface"],
            ..Default::default()
        },
        "Python" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
                "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass",
                "raise", "return", "try", "while", "with", "yield", "match", "case",
            ],
            literals: &["True", "False", "None"],
            builtins: &[
                "print", "len", "range", "int", "str", "float", "list", "dict", "set", "tuple", "open", "super", "isinstance",
                "enumerate", "zip", "map", "filter", "sorted", "sum", "min", "max", "abs", "type", "object", "self",
            ],
            defs: &["def", "class"],
            py_strings: true,
            ..Default::default()
        },
        "Go" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'`",
            keywords: &[
                "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go",
                "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type",
                "var",
            ],
            literals: &["true", "false", "nil", "iota"],
            builtins: &["append", "cap", "close", "copy", "delete", "len", "make", "new", "panic", "print", "println", "recover"],
            types: &[
                "bool", "byte", "error", "float32", "float64", "int", "int8", "int16", "int32", "int64", "rune", "string",
                "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "any",
            ],
            defs: &["func"],
            ..Default::default()
        },
        "Java" | "Kotlin" | "C#" | "C" | "C++" | "Objective-C" | "Swift" | "Dart" | "Scala" | "Groovy" | "D" | "Apex"
        | "Solidity" | "OpenGL Shading Language" | "ProtoBuf" | "Thrift" | "PHP" => Syntax {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: "\"'",
            keywords: &[
                "abstract", "auto", "break", "case", "catch", "class", "const", "continue", "default", "delete", "do", "else",
                "enum", "explicit", "export", "extends", "extern", "final", "finally", "for", "fun", "func", "function", "goto",
                "if", "implements", "import", "include", "inline", "interface", "internal", "let", "namespace", "new",
                "object", "operator", "override", "package", "private", "protected", "public", "return", "sealed", "sizeof",
                "static", "struct", "switch", "template", "this", "throw", "throws", "try", "typedef", "typename", "union",
                "using", "val", "var", "virtual", "volatile", "while", "when", "yield", "async", "await", "guard", "in", "is",
                "as", "self", "super", "message", "service", "rpc", "returns", "contract", "pragma", "echo",
            ],
            literals: C_LIKE_LITERALS,
            types: &[
                "int", "long", "short", "char", "float", "double", "void", "bool", "boolean", "byte", "unsigned", "signed",
                "string", "String", "Int", "Double", "Float", "Bool", "Unit", "size_t", "uint8_t", "uint32_t", "int32_t",
                "int64_t", "uint64_t", "vec2", "vec3", "vec4", "mat4", "int32", "int64", "uint32", "uint64",
            ],
            defs: &["class", "struct", "interface", "enum", "fun", "func", "function", "message", "service", "contract"],
            sigil_vars: if lang == "PHP" { "$" } else { "" },
            ..Default::default()
        },
        "Bash" | "Shell" | "PowerShell" | "Dockerfile" | "Makefile" | "CMake" | "Nginx" | "Apache" | "Perl" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "in", "function",
                "return", "local", "export", "select", "FROM", "RUN", "CMD", "COPY", "ADD", "ENV", "ARG", "WORKDIR",
                "EXPOSE", "ENTRYPOINT", "USER", "VOLUME", "LABEL", "sub", "my", "use",
            ],
            literals: &["true", "false"],
            builtins: &[
                "echo", "cd", "ls", "cat", "grep", "sed", "awk", "rm", "cp", "mv", "mkdir", "export", "source", "set", "unset",
                "printf", "read", "exit", "sudo", "chmod", "chown", "git", "npm", "curl",
            ],
            sigil_vars: "$",
            shell_words: matches!(lang, "Bash" | "Shell"),
            ..Default::default()
        },
        "SQL" => Syntax {
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            quotes: "'\"`",
            keywords: &[
                "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create",
                "table", "drop", "alter", "add", "index", "join", "left", "right", "inner", "outer", "on", "group", "by", "order",
                "having", "limit", "offset", "as", "distinct", "union", "all", "case", "when", "then", "else", "end", "in",
                "is", "like", "between", "exists", "primary", "key", "foreign", "references", "default", "asc", "desc", "with",
            ],
            literals: &["null", "true", "false"],
            builtins: &["count", "sum", "avg", "min", "max", "coalesce", "now", "concat"],
            types: &["int", "integer", "varchar", "text", "char", "date", "datetime", "timestamp", "boolean", "decimal", "float", "bigint"],
            case_insensitive: true,
            ..Default::default()
        },
        "Ruby" => Syntax {
            line_comments: &["#"],
            quotes: "\"'",
            keywords: &[
                "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure",
                "for", "if", "in", "module", "next", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then",
                "undef", "unless", "until", "when", "while", "yield", "require", "attr_accessor",
            ],
            literals: &["true", "false", "nil"],
            builtins: &["puts", "print", "p"],
            defs: &["def", "class", "module"],
            sigil_vars: "@$",
            caps_types: true,
            ..Default::default()
        },
        "Lua" => Syntax {
            line_comments: &["--"],
            quotes: "\"'",
            keywords: &[
                "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or",
                "repeat", "return", "then", "until", "while",
            ],
            literals: &["true", "false", "nil"],
            builtins: &["print", "pairs", "ipairs", "require", "table", "string", "math", "type", "tostring", "tonumber"],
            defs: &["function"],
            ..Default::default()
        },
        "YAML" | "TOML" | "Properties" => Syntax { line_comments: &["#"], quotes: "\"'", literals: &["true", "false", "null", "yes", "no", "~"], ..Default::default() },
        "R" | "Julia" | "MATLAB" | "Haskell" | "Erlang" | "Elixir" | "Lisp" | "Scheme" | "Fortran" | "SAS" | "VBScript"
        | "Visual Basic" | "Delphi" | "Ada" | "COBOL" | "Prolog" | "VHDL" | "Verilog" | "GraphQL" | "ABAP" => Syntax {
            line_comments: match lang {
                "MATLAB" | "Erlang" | "Prolog" => &["%"],
                "Haskell" | "Ada" | "VHDL" => &["--"],
                "Lisp" | "Scheme" => &[";"],
                "Fortran" => &["!"],
                "VBScript" | "Visual Basic" => &["'"],
                "Verilog" | "Delphi" => &["//"],
                _ => &["#"],
            },
            quotes: "\"",
            keywords: &[
                "function", "end", "if", "else", "elseif", "for", "while", "return", "in", "do", "then", "module", "let", "where",
                "case", "of", "import", "begin", "procedure", "program", "var", "const", "type", "begin", "query", "mutation",
                "fragment", "Dim", "Sub", "Function", "End", "If", "Then", "Else", "For", "Next", "entity", "architecture",
                "signal", "process", "always", "assign", "wire", "reg", "input", "output", "define", "lambda",
            ],
            literals: &["true", "false", "TRUE", "FALSE", "NULL", "nothing", "Nothing", "nil", "#t", "#f"],
            ..Default::default()
        },
        _ => return None,
    };
    Some(s)
}

fn is_ident_start(ch: char) -> bool {
    ch.is_alphabetic() || ch == '_'
}

fn is_ident(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

pub fn spans(lang: &str, text: &str) -> Vec<Span> {
    match lang {
        "HTML" | "XML" | "HTMLBars" | "Django" => markup(text),
        "CSS" | "SCSS" => css(text),
        "Diff" => diff(text),
        "Markdown" => markdown(text),
        _ => match syntax(lang) {
            Some(s) => code(&s, text, 0, |_| false),
            None => vec![],
        },
    }
}

pub(crate) fn incremental(lang: &str, text: &str, previous: Option<(&str, &CodeHighlight)>) -> Option<CodeHighlight> {
    let s = syntax(lang)?;
    let mut restarts = vec![];
    let Some((old_text, old)) = previous else {
        let spans = code(&s, text, 0, |at| { restarts.push(at); false });
        return Some(CodeHighlight { spans, restarts });
    };
    let prefix = old_text.bytes().zip(text.bytes()).take_while(|(a, b)| a == b).count();
    let suffix = old_text.as_bytes()[prefix..].iter().rev().zip(text.as_bytes()[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_suffix, new_suffix) = (old_text.len() - suffix, text.len() - suffix);
    // Start before the affected line: a token just before its newline can
    // look ahead into the line (e.g. the Rust lifetime check).
    let changed_line = old_text.as_bytes()[..prefix].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let begin = old.restarts.partition_point(|&at| at < changed_line);
    let start = begin.checked_sub(1).map_or(0, |i| old.restarts[i]);
    restarts.extend_from_slice(&old.restarts[..begin]);
    let mut reused = None;
    let changed = code(&s, text, start, |at| {
        restarts.push(at);
        if at >= new_suffix {
            let old_at = old_suffix + (at - new_suffix);
            if old.restarts.binary_search(&old_at).is_ok() {
                reused = Some((old_at, at));
                return true;
            }
        }
        false
    });
    let mut spans = old.spans[..old.spans.partition_point(|(r, _, _)| r.end <= start)].to_vec();
    spans.extend(changed);
    if let Some((old_at, at)) = reused {
        let shift = |offset| at + (offset - old_at);
        spans.extend(old.spans[old.spans.partition_point(|(r, _, _)| r.start < old_at)..].iter().map(|(r, c, it)| (shift(r.start)..shift(r.end), *c, *it)));
        restarts.extend(old.restarts[old.restarts.partition_point(|&i| i <= old_at)..].iter().map(|&i| shift(i)));
    }
    Some(CodeHighlight { spans, restarts })
}

fn push(out: &mut Vec<Span>, r: Range<usize>, t: Tok) {
    if r.start < r.end {
        out.push((r, color(t), t == Tok::Comment));
    }
}

/// End of a quoted string starting at `i`, with backslash escapes.
fn string_end(text: &str, i: usize, q: char, multiline: bool) -> usize {
    let mut esc = false;
    for (k, ch) in text[i + q.len_utf8()..].char_indices() {
        let at = i + q.len_utf8() + k;
        if esc {
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == q {
            return at + ch.len_utf8();
        } else if ch == '\n' && !multiline && q != '`' {
            return at;
        }
    }
    text.len()
}

fn number_end(text: &str, i: usize) -> usize {
    let b = text.as_bytes();
    let mut j = i;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || (b[j] == b'.' && j + 1 < b.len() && b[j + 1].is_ascii_digit())) {
        j += 1;
    }
    j
}

fn code(s: &Syntax, text: &str, start: usize, mut restart: impl FnMut(usize) -> bool) -> Vec<Span> {
    if s.shell_words { return shell(s, text, start, restart) }
    let mut out = vec![];
    let mut i = start;
    let mut prev_word: Option<&str> = None;
    let has = |list: &[&str], w: &str| {
        if s.case_insensitive { list.iter().any(|k| k.eq_ignore_ascii_case(w)) } else { list.contains(&w) }
    };
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if let Some(lc) = s.line_comments.iter().find(|lc| rest.starts_with(**lc)) {
            let _ = lc;
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if let Some((open, close)) = s.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..].find(close).map_or(text.len(), |k| i + open.len() + k + close.len());
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if s.py_strings && s.quotes.contains(ch) {
            let triple: String = std::iter::repeat_n(ch, 3).collect();
            if rest.starts_with(&triple) {
                let end = rest[3..].find(&triple).map_or(text.len(), |k| i + 3 + k + 3);
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
        }
        if s.quotes.contains(ch) {
            // Rust lifetimes ('a) are not strings.
            let lifetime = ch == '\'' && s.bang_macros && !rest[1..].chars().nth(1).is_some_and(|c| c == '\'') && !rest[1..].starts_with('\\');
            if !lifetime {
                let end = string_end(text, i, ch, false);
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
        }
        if !s.sigil_vars.is_empty() && s.sigil_vars.contains(ch) {
            let j = sigil_end(text, i + ch.len_utf8());
            if j > i + 1 {
                push(&mut out, i..j, Tok::Type);
                i = j;
                continue;
            }
        }
        if ch.is_ascii_digit() {
            let end = number_end(text, i);
            push(&mut out, i..end, Tok::Number);
            i = end;
            prev_word = None;
            continue;
        }
        if is_ident_start(ch) {
            let mut j = i;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c)) {
                j += c2.len_utf8();
            }
            let w = &text[i..j];
            let next = text[j..].chars().next();
            if s.py_strings
                && w.len() <= 2
                && w.chars().all(|c| "fFrRbBuU".contains(c))
                && let Some(q) = next.filter(|q| s.quotes.contains(*q))
            {
                let end = string_end(text, j, q, false);
                push(&mut out, i..end, Tok::String);
                i = end;
                prev_word = None;
                continue;
            }
            let tok = if prev_word.is_some_and(|p| has(s.defs, p)) {
                Some(Tok::Title)
            } else if s.bang_macros && next == Some('!') {
                j += 1;
                Some(Tok::BuiltIn)
            } else if has(s.keywords, w) {
                Some(Tok::Keyword)
            } else if has(s.literals, w) {
                Some(Tok::Literal)
            } else if has(s.types, w) {
                Some(Tok::Type)
            } else if has(s.builtins, w) {
                Some(Tok::BuiltIn)
            } else if s.caps_types && w.chars().next().is_some_and(|c| c.is_uppercase()) {
                Some(Tok::Type)
            } else {
                None
            };
            if let Some(t) = tok {
                push(&mut out, i..j, t);
            }
            prev_word = Some(w);
            i = j;
            continue;
        }
        if !ch.is_whitespace() {
            prev_word = None;
        }
        i += ch.len_utf8();
        // At a line break between tokens, only a preceding declaration
        // keyword can affect the lexer state carried into the next line.
        if ch == '\n' && !prev_word.is_some_and(|p| has(s.defs, p)) && restart(i) { break; }
    }
    out
}

fn sigil_end(text: &str, start: usize) -> usize {
    let rest = &text[start..];
    if rest.starts_with('{') {
        rest.find('}').map_or(text.len(), |i| start + i + 1)
    } else {
        rest.find(|ch| !is_ident(ch)).map_or(text.len(), |i| start + i)
    }
}

fn shell(s: &Syntax, text: &str, start: usize, mut restart: impl FnMut(usize) -> bool) -> Vec<Span> {
    let mut out = vec![];
    let mut i = start;
    let (mut command, mut word_start, mut options) = (true, true, true);
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        match ch {
            '\\' if rest.starts_with("\\\n") || rest.starts_with("\\\r\n") => {
                // A continued line keeps the current command and its argument position.
                i += if rest.starts_with("\\\r") { 3 } else { 2 };
            }
            '\n' | ';' | '|' | '&' | '(' | ')' => {
                (command, word_start, options) = (true, true, true);
                i += 1;
                if ch == '\n' && restart(i) { break }
            }
            '<' | '>' => { word_start = true; i += 1; }
            ch if ch.is_whitespace() => { word_start = true; i += ch.len_utf8(); }
            '#' if word_start => {
                let end = rest.find('\n').map_or(text.len(), |n| i + n);
                push(&mut out, i..end, Tok::Comment);
                i = end;
            }
            '\'' | '"' | '`' | '$' | '\\' => {
                let end = match ch {
                    '\'' => rest[1..].find('\'').map_or(text.len(), |n| i + n + 2),
                    '$' => sigil_end(text, i + 1),
                    '\\' => i + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                    _ => string_end(text, i, ch, true),
                };
                if ch != '\\' && (ch != '$' || end > i + 1) {
                    push(&mut out, i..end, if ch == '$' { Tok::Type } else { Tok::String });
                }
                if word_start { command = false; }
                word_start = false;
                i = end;
            }
            _ => {
                let end = rest.find(|c: char| c.is_whitespace() || "\\'\"`$;|&()<>".contains(c)).unwrap_or(rest.len());
                let word = &rest[..end];
                if word_start {
                    let name = word.split_once('=').map_or(word, |(name, _)| name);
                    if command && name.len() < word.len() && name.starts_with(is_ident_start) && name.chars().all(is_ident) {
                        push(&mut out, i..i + name.len(), Tok::Type);
                    } else if command && s.keywords.contains(&word) {
                        push(&mut out, i..i + end, Tok::Keyword);
                        command = matches!(word, "if" | "then" | "elif" | "else" | "while" | "until" | "do");
                    } else if !command && options && word == "--" {
                        options = false;
                    } else if !command && options && shell_option(name) {
                        push(&mut out, i..i + name.len(), Tok::Attr);
                    } else {
                        let token = if s.literals.contains(&word) {
                            Some(Tok::Literal)
                        } else if word.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit()) && word.parse::<f64>().is_ok() {
                            Some(Tok::Number)
                        } else if command || s.builtins.contains(&word) {
                            Some(Tok::BuiltIn)
                        } else {
                            None
                        };
                        if let Some(token) = token { push(&mut out, i..i + end, token); }
                        command = false;
                    }
                }
                word_start = false;
                i += end;
            }
        }
    }
    out
}

fn shell_option(word: &str) -> bool {
    word.strip_prefix("--").or_else(|| word.strip_prefix('-')).is_some_and(|name| {
        name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    })
}

fn markup(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(text.len(), |k| i + k + 3);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if rest.starts_with('<') {
            let mut j = i + 1;
            if text[j..].starts_with('/') || text[j..].starts_with('!') || text[j..].starts_with('?') {
                j += 1;
            }
            let name_start = j;
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-' || *c == ':' || *c == '.') {
                j += c2.len_utf8();
            }
            push(&mut out, name_start..j, Tok::Tag);
            // Attributes until the closing '>'.
            while j < text.len() && !text[j..].starts_with('>') {
                let c2 = text[j..].chars().next().unwrap();
                if c2 == '"' || c2 == '\'' {
                    let end = string_end(text, j, c2, false);
                    push(&mut out, j..end, Tok::String);
                    j = end;
                } else if is_ident_start(c2) {
                    let a = j;
                    while let Some(c3) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-' || *c == ':') {
                        j += c3.len_utf8();
                    }
                    push(&mut out, a..j, Tok::Attr);
                } else {
                    j += c2.len_utf8();
                }
            }
            i = j;
            continue;
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    out
}

fn css(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut i = 0;
    let mut depth = 0;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().unwrap();
        if let Some(body) = rest.strip_prefix("/*") {
            let end = body.find("*/").map_or(text.len(), |k| i + 2 + k + 2);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        if rest.starts_with("//") {
            let end = rest.find('\n').map_or(text.len(), |k| i + k);
            push(&mut out, i..end, Tok::Comment);
            i = end;
            continue;
        }
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            '"' | '\'' => {
                let end = string_end(text, i, ch, false);
                push(&mut out, i..end, Tok::String);
                i = end;
                continue;
            }
            _ => {}
        }
        if ch.is_ascii_digit() || (ch == '#' && depth > 0) {
            let mut j = i + 1;
            while j < text.len() && (text.as_bytes()[j].is_ascii_alphanumeric() || text.as_bytes()[j] == b'.' || text.as_bytes()[j] == b'%') {
                j += 1;
            }
            push(&mut out, i..j, Tok::Number);
            i = j;
            continue;
        }
        if is_ident_start(ch) || ch == '-' || ch == '.' || ch == '#' || ch == '@' || ch == '$' {
            let mut j = i + ch.len_utf8();
            while let Some(c2) = text[j..].chars().next().filter(|c| is_ident(*c) || *c == '-') {
                j += c2.len_utf8();
            }
            let after = text[j..].trim_start_matches([' ', '\t']).chars().next();
            let tok = if ch == '@' {
                Tok::Keyword
            } else if ch == '$' {
                Tok::Type
            } else if depth > 0 && after == Some(':') {
                Tok::Attr
            } else if depth > 0 && after == Some('(') {
                // `url(…)` and friends colour like property names.
                Tok::Attr
            } else if depth == 0 {
                match ch {
                    '.' => Tok::Type,
                    '#' => Tok::Title,
                    _ => Tok::Tag,
                }
            } else {
                i = j;
                continue;
            };
            // The palette: property names in olive.
            let tok = if tok == Tok::Attr { Tok::BuiltIn } else { tok };
            push(&mut out, i..j, tok);
            i = j;
            continue;
        }
        i += ch.len_utf8();
    }
    out
}

fn diff(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let r = at..at + line.len();
        if line.starts_with('+') {
            push(&mut out, r, Tok::Number);
        } else if line.starts_with('-') {
            push(&mut out, r, Tok::String);
        } else if line.starts_with("@@") {
            push(&mut out, r, Tok::Title);
        }
        at += line.len() + 1;
    }
    out
}

fn markdown(text: &str) -> Vec<Span> {
    let mut out = vec![];
    let mut at = 0;
    for line in text.split('\n') {
        let r = at..at + line.len();
        let t = line.trim_start();
        if t.starts_with('#') {
            push(&mut out, r, Tok::Tag);
        } else if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("> ") {
            let lead = line.len() - t.len();
            push(&mut out, at + lead..at + lead + 1, Tok::Title);
        }
        at += line.len() + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: &str, text: &str) -> Vec<(String, u32)> {
        spans(lang, text)
            .into_iter()
            .map(|(r, h, _)| {
                let rgb: gpui::Rgba = h.into();
                let v = ((rgb.r * 255.).round() as u32) << 16 | ((rgb.g * 255.).round() as u32) << 8 | (rgb.b * 255.).round() as u32;
                (text[r].to_string(), v)
            })
            .collect()
    }

    #[test]
    fn rust() {
        let k = kinds("Rust", "fn main() {\n    println!(\"hi\"); // x\n    let n: u8 = 3;\n}");
        assert_eq!(
            k,
            vec![
                ("fn".into(), 0x8f269b),
                ("main".into(), 0x795e26),
                ("println!".into(), 0x795e26),
                ("\"hi\"".into(), 0xa31515),
                ("// x".into(), 0x007000),
                ("let".into(), 0x8f269b),
                ("u8".into(), 0x216e83),
                ("3".into(), 0x08794f),
            ]
        );
    }

    #[test]
    fn markup_tags() {
        let k = kinds("HTML", "<a href=\"x\">t</a>");
        assert_eq!(k[0], ("a".into(), 0x800000));
        assert_eq!(k[1], ("href".into(), 0x0451a5));
        assert_eq!(k[2], ("\"x\"".into(), 0xa31515));
        assert_eq!(k[3], ("a".into(), 0x800000));
    }

    #[test]
    fn python_strings() {
        let k = kinds("Python", "x = f\"a{b}\"\n\"\"\"l1\nl2\"\"\"");
        assert_eq!(k, vec![("f\"a{b}\"".into(), 0xa31515), ("\"\"\"l1\nl2\"\"\"".into(), 0xa31515)]);
    }

    #[test]
    fn plain_is_uncoloured() {
        assert!(spans("Plain Text", "fn main() {}").is_empty());
    }

    #[test]
    fn shell_commands_and_options_follow_logical_lines() {
        let text = "source .venv/bin/activate\n\
                    python3 scripts/report.py \\\n  --format=csv -o 'reports/今日.csv' -- --filename\n\
                    MODE=quiet ./generate-report \"$MODE\" && print-report ./dir/echo.py | head -n 3 # preview";
        for lang in ["Bash", "Shell"] {
            let actual: Vec<_> = spans(lang, text).into_iter().map(|(r, c, _)| (&text[r], c)).collect();
            let expected = [
                ("source", Tok::BuiltIn), ("python3", Tok::BuiltIn), ("--format", Tok::Attr), ("-o", Tok::Attr),
                ("'reports/今日.csv'", Tok::String), ("MODE", Tok::Type), ("./generate-report", Tok::BuiltIn),
                ("\"$MODE\"", Tok::String), ("print-report", Tok::BuiltIn), ("head", Tok::BuiltIn),
                ("-n", Tok::Attr), ("3", Tok::Number), ("# preview", Tok::Comment),
            ];
            assert_eq!(actual, expected.map(|(s, t)| (s, color(t))), "{lang}");
        }
    }

    #[test]
    fn edited_highlighting_matches_full_lexer_across_line_boundaries() {
        for (lang, text) in [
            ("Rust", "let 中文 = 1;\nfn\nname() {\n/* a\nb */\nlet x = '\n'a;\n}\nlet done = true;"),
            ("Python", "def\nf():\n    return \"\"\"a\nb\"\"\"\n# x\nprint(f\"{f()}\")\n"),
            ("JavaScript", "function\nf() {\n  let x = `a\nb`;\n}\nlet after = 2;"),
            ("Bash", "report \\\r\n  --format \"a\nb\" \\\n  --output 今日.csv && print-report\n# next\necho $MODE"),
        ] {
            let original = incremental(lang, text, None).unwrap();
            for at in text.char_indices().map(|(i, _)| i).chain(std::iter::once(text.len())) {
                let end = text[at..].chars().next().map_or(at, |c| at + c.len_utf8());
                for replacement in ["", "/*", "\"\n", "'", "\nfoo"] {
                    let mut edited = text.to_string();
                    edited.replace_range(at..end, replacement);
                    let result = incremental(lang, &edited, Some((text, &original))).unwrap();
                    assert_eq!(result.spans, spans(lang, &edited), "{lang} at {at}: {edited:?}");
                    let undo = incremental(lang, text, Some((&edited, &result))).unwrap();
                    assert_eq!(undo.spans, original.spans, "{lang} undo at {at}: {edited:?}");
                }
            }
        }
    }
}
