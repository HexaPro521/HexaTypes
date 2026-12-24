//! Line-based syntax highlighting. Every line is lexed from the state the
//! previous line ended in, so only visible lines need tokens.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    Text,
    Keyword,
    Type,
    Function,
    Str,
    Number,
    Comment,
    Meta,
    Constant,
    Tag,
    Attr,
    Heading,
    Punct,
    Added,
    Removed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    /// Block comment, with nesting depth.
    Comment(u8),
    /// Multi-line string: index into `Syntax::strings`.
    Str(u8),
    /// Rust raw string with this many hashes.
    Raw(u8),
    /// Inside a markup tag; the flag tells which raw element it opens.
    Tag(Embed),
    /// Inside a quoted attribute value.
    AttrStr(char, Embed),
    /// Markdown code fence.
    Fence(char),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Embed {
    #[default]
    None,
    Script,
    Style,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LexState {
    pub mode: Mode,
    /// Set while inside <script> or <style>.
    embed: Embed,
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Plain,
    Code,
    Markup,
    Markdown,
    Css,
    /// key = value formats
    Data,
    Diff,
}

pub struct StrDef {
    open: &'static str,
    close: &'static str,
    esc: Option<char>,
    multi: bool,
}

pub struct Syntax {
    pub name: &'static str,
    /// Extensions or whole file names, lower case.
    files: &'static [&'static str],
    family: Family,
    pub line_comment: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    nested: bool,
    strings: &'static [StrDef],
    keywords: &'static str,
    types: &'static str,
    constants: &'static str,
    nocase: bool,
    /// Lines starting with '#' are preprocessor directives.
    preproc: bool,
    /// Sigil that starts variables.
    var: Option<char>,
    pub colon_indents: bool,
}

const fn st(open: &'static str, esc: Option<char>, multi: bool) -> StrDef {
    StrDef { open, close: open, esc, multi }
}
const DQ: StrDef = st("\"", Some('\\'), false);
const SQ: StrDef = st("'", Some('\\'), false);
const C_STR: &[StrDef] = &[DQ, SQ];
const JS_STR: &[StrDef] = &[DQ, SQ, st("`", Some('\\'), true)];
const TRIPLE: &[StrDef] = &[st("\"\"\"", Some('\\'), true), DQ, SQ];

const BASE: Syntax = Syntax {
    name: "Plain Text",
    files: &["txt", "log", "text"],
    family: Family::Plain,
    line_comment: &[],
    block_comment: None,
    nested: false,
    strings: &[],
    keywords: "",
    types: "",
    constants: "",
    nocase: false,
    preproc: false,
    var: None,
    colon_indents: false,
};
const CLIKE: Syntax = Syntax {
    family: Family::Code,
    line_comment: &["//"],
    block_comment: Some(("/*", "*/")),
    strings: C_STR,
    constants: "true false null",
    ..BASE
};
const C_KW: &str = "auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static struct switch typedef union volatile while _Alignas _Alignof _Atomic _Generic _Noreturn _Static_assert _Thread_local";
const C_TY: &str = "bool char double float int long short signed unsigned void size_t ssize_t ptrdiff_t int8_t int16_t int32_t int64_t uint8_t uint16_t uint32_t uint64_t wchar_t FILE BOOL DWORD WORD BYTE HANDLE HWND LPCWSTR LPWSTR UINT";
const JS_KW: &str = "as async await break case catch class const continue debugger default delete do else export extends finally for from function get if import in instanceof let new of return set static super switch this throw try typeof var void while with yield";
const JS_CONST: &str = "true false null undefined NaN Infinity";

static LANGS: &[Syntax] = &[
    BASE,
    Syntax {
        name: "Batch",
        files: &["bat", "cmd"],
        family: Family::Code,
        line_comment: &["rem ", "::"],
        strings: &[st("\"", None, false)],
        keywords: "call cd choice cls copy del dir do echo else endlocal erase exist exit for goto if in md mkdir move not pause popd pushd rd ren rename rmdir set setlocal shift start title type xcopy defined errorlevel equ neq lss leq gtr geq",
        constants: "on off nul con",
        nocase: true,
        var: Some('%'),
        ..BASE
    },
    Syntax {
        name: "C",
        files: &["c", "h"],
        keywords: C_KW,
        types: C_TY,
        constants: "true false NULL",
        preproc: true,
        ..CLIKE
    },
    Syntax {
        name: "C#",
        files: &["cs", "csx"],
        keywords: "abstract as async await base break case catch checked class const continue default delegate do else enum event explicit extern finally fixed for foreach get goto if implicit in init interface internal is lock namespace new operator out override params partial private protected public readonly record ref required return sealed set sizeof stackalloc static struct switch this throw try typeof unchecked unsafe using virtual volatile when where while with yield",
        types: "bool byte char decimal double dynamic float int long nint nuint object sbyte short string uint ulong ushort var void",
        preproc: true,
        ..CLIKE
    },
    Syntax {
        name: "C++",
        files: &["cpp", "cc", "cxx", "hpp", "hh", "hxx", "inl", "ino"],
        keywords: "alignas alignof and asm auto break case catch class co_await co_return co_yield concept const consteval constexpr constinit const_cast continue decltype default delete do dynamic_cast else enum explicit export extern final for friend goto if inline mutable namespace new noexcept not operator or override private protected public register reinterpret_cast requires return sizeof static static_assert static_cast struct switch template this thread_local throw try typedef typeid typename union using virtual volatile while",
        types: C_TY,
        constants: "true false nullptr NULL",
        preproc: true,
        ..CLIKE
    },
    Syntax {
        name: "CSS",
        files: &["css", "scss", "less"],
        family: Family::Css,
        block_comment: Some(("/*", "*/")),
        strings: C_STR,
        ..BASE
    },
    Syntax { name: "Diff", files: &["diff", "patch"], family: Family::Diff, ..BASE },
    Syntax {
        name: "Go",
        files: &["go"],
        strings: &[DQ, SQ, st("`", None, true)],
        keywords: "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var",
        types: "any bool byte comparable complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr",
        constants: "true false nil iota",
        ..CLIKE
    },
    Syntax {
        name: "HTML",
        files: &["html", "htm", "xhtml", "vue", "svelte"],
        family: Family::Markup,
        block_comment: Some(("<!--", "-->")),
        ..BASE
    },
    Syntax {
        name: "INI",
        files: &["ini", "cfg", "conf", "inf", "reg", "properties", "editorconfig", ".editorconfig", ".gitconfig"],
        family: Family::Data,
        line_comment: &[";", "#"],
        strings: &[st("\"", None, false)],
        constants: "true false yes no on off",
        nocase: true,
        ..BASE
    },
    Syntax {
        name: "Java",
        files: &["java"],
        strings: TRIPLE,
        keywords: "abstract assert break case catch class const continue default do else enum exports extends final finally for goto if implements import instanceof interface module native new non-sealed package permits private protected public record requires return sealed static strictfp super switch synchronized this throw throws transient try var volatile when while yield",
        types: "boolean byte char double float int long short void",
        ..CLIKE
    },
    Syntax {
        name: "JavaScript",
        files: &["js", "mjs", "cjs", "jsx"],
        strings: JS_STR,
        keywords: JS_KW,
        constants: JS_CONST,
        ..CLIKE
    },
    Syntax {
        name: "JSON",
        files: &["json", "jsonc", "json5", "webmanifest", "ipynb", ".prettierrc", ".babelrc"],
        family: Family::Data,
        line_comment: &["//"],
        block_comment: Some(("/*", "*/")),
        strings: &[DQ],
        constants: "true false null",
        ..BASE
    },
    Syntax {
        name: "Kotlin",
        files: &["kt", "kts"],
        nested: true,
        strings: TRIPLE,
        keywords: "abstract actual annotation as break by catch class companion const constructor continue crossinline data do else enum expect external final finally for fun get if import in infix init inline inner interface internal is lateinit noinline object open operator out override package private protected public reified return sealed set super suspend tailrec this throw try typealias val var vararg when where while",
        types: "Any Boolean Byte Char Double Float Int Long Nothing Short String Unit",
        ..CLIKE
    },
    Syntax {
        name: "Lua",
        files: &["lua"],
        family: Family::Code,
        line_comment: &["--"],
        block_comment: Some(("--[[", "]]")),
        strings: &[DQ, SQ, StrDef { open: "[[", close: "]]", esc: None, multi: true }],
        keywords: "and break do else elseif end for function goto if in local not or repeat return then until while",
        constants: "true false nil",
        ..BASE
    },
    Syntax {
        name: "Makefile",
        files: &["makefile", "gnumakefile", "mk", "mak"],
        family: Family::Code,
        line_comment: &["#"],
        strings: C_STR,
        keywords: "define else endef endif export ifdef ifeq ifndef ifneq include override unexport vpath",
        var: Some('$'),
        ..BASE
    },
    Syntax {
        name: "Markdown",
        files: &["md", "markdown", "mdx"],
        family: Family::Markdown,
        block_comment: Some(("<!--", "-->")),
        ..BASE
    },
    Syntax {
        name: "PHP",
        files: &["php"],
        line_comment: &["//", "#"],
        strings: &[st("\"", Some('\\'), true), st("'", Some('\\'), true)],
        keywords: "abstract and as break callable case catch class clone const continue declare default do echo else elseif empty endfor endforeach endif endswitch endwhile enum extends final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new or print private protected public readonly require require_once return static switch throw trait try unset use var while xor yield",
        types: "array bool float int iterable mixed never object string void",
        constants: "true false null TRUE FALSE NULL",
        var: Some('$'),
        ..CLIKE
    },
    Syntax {
        name: "PowerShell",
        files: &["ps1", "psm1", "psd1"],
        family: Family::Code,
        line_comment: &["#"],
        block_comment: Some(("<#", "#>")),
        strings: &[
            StrDef { open: "@\"", close: "\"@", esc: None, multi: true },
            StrDef { open: "@'", close: "'@", esc: None, multi: true },
            st("\"", Some('`'), true),
            st("'", None, true),
        ],
        keywords: "begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for foreach from function hidden if in param process return static switch throw trap try until using while",
        nocase: true,
        var: Some('$'),
        ..BASE
    },
    Syntax {
        name: "Python",
        files: &["py", "pyw", "pyi"],
        family: Family::Code,
        line_comment: &["#"],
        strings: &[st("\"\"\"", Some('\\'), true), st("'''", Some('\\'), true), DQ, SQ],
        keywords: "and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return try type while with yield",
        types: "bool bytes bytearray complex dict float frozenset int list object set str tuple",
        constants: "True False None self cls NotImplemented",
        colon_indents: true,
        ..BASE
    },
    Syntax {
        name: "Ruby",
        files: &["rb", "rake", "gemspec", "gemfile", "rakefile"],
        family: Family::Code,
        line_comment: &["#"],
        strings: C_STR,
        keywords: "alias and begin break case class def defined do else elsif end ensure for if in module next not or redo rescue retry return self super then undef unless until when while yield require require_relative attr_accessor attr_reader attr_writer",
        constants: "true false nil",
        var: Some('@'),
        ..BASE
    },
    Syntax {
        name: "Rust",
        files: &["rs"],
        nested: true,
        strings: &[st("\"", Some('\\'), true)],
        keywords: "as async await break const continue crate dyn else enum extern fn for gen if impl in let loop match mod move mut pub ref return self static struct super trait type union unsafe use where while macro_rules",
        types: "bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize Self",
        constants: "true false",
        ..CLIKE
    },
    Syntax {
        name: "Shell",
        files: &["sh", "bash", "zsh", "ksh", ".bashrc", ".zshrc", ".profile", ".bash_profile", "env", ".env", "dockerfile"],
        family: Family::Code,
        line_comment: &["#"],
        strings: &[st("\"", Some('\\'), true), st("'", None, true)],
        keywords: "alias break case cd continue declare do done echo elif else esac eval exec exit export fi for function if in local read readonly return select set shift source then trap unset until while FROM RUN CMD COPY ADD WORKDIR ENV EXPOSE ENTRYPOINT ARG VOLUME USER LABEL",
        constants: "true false",
        var: Some('$'),
        ..BASE
    },
    Syntax {
        name: "SQL",
        files: &["sql"],
        family: Family::Code,
        line_comment: &["--"],
        block_comment: Some(("/*", "*/")),
        strings: &[st("'", None, true), st("\"", None, false)],
        keywords: "add all alter and as asc begin between by case cast check column commit constraint create cross database declare default delete desc distinct drop else end exec exists foreign from full function grant group having if in index inner insert intersect into is join key left like limit not offset on or order outer over partition primary procedure references returning revoke right rollback select set table then top transaction trigger truncate union unique update using values view when where while with",
        types: "bigint binary bit blob boolean char date datetime decimal double float int integer json money nchar numeric nvarchar real serial smallint text time timestamp tinyint uuid varbinary varchar",
        constants: "true false null",
        nocase: true,
        ..BASE
    },
    Syntax {
        name: "Swift",
        files: &["swift"],
        nested: true,
        strings: TRIPLE,
        keywords: "actor any as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough fileprivate final for func get guard if import in indirect init inout internal is lazy let mutating nonisolated open operator override private protocol public repeat rethrows return self set some static struct subscript super switch throw throws try typealias var weak where while",
        types: "Any Bool Character Double Float Int Self String UInt Void",
        constants: "true false nil",
        ..CLIKE
    },
    Syntax {
        name: "TOML",
        files: &["toml", "cargo.lock"],
        family: Family::Data,
        line_comment: &["#"],
        strings: &[st("\"\"\"", Some('\\'), true), st("'''", None, true), DQ, st("'", None, false)],
        constants: "true false",
        ..BASE
    },
    Syntax {
        name: "TypeScript",
        files: &["ts", "tsx", "mts", "cts"],
        strings: JS_STR,
        keywords: "abstract as asserts async await break case catch class const continue debugger declare default delete do else enum export extends finally for from function get if implements import in infer instanceof interface is keyof let namespace new of override private protected public readonly return satisfies set static super switch this throw try type typeof var void while with yield",
        types: "any bigint boolean never number object string symbol unknown",
        constants: JS_CONST,
        ..CLIKE
    },
    Syntax {
        name: "XML",
        files: &["xml", "svg", "xaml", "xsd", "xsl", "csproj", "vcxproj", "props", "targets", "resx", "config", "manifest", "plist", "rss"],
        family: Family::Markup,
        block_comment: Some(("<!--", "-->")),
        ..BASE
    },
    Syntax {
        name: "YAML",
        files: &["yml", "yaml", ".clang-format"],
        family: Family::Data,
        line_comment: &["#"],
        strings: &[DQ, st("'", None, false)],
        constants: "true false null yes no on off",
        colon_indents: true,
        ..BASE
    },
];

pub fn all() -> &'static [Syntax] {
    LANGS
}

pub fn by_name(name: &str) -> &'static Syntax {
    LANGS.iter().find(|l| l.name == name).unwrap_or(&LANGS[0])
}

pub fn detect(file_name: &str, first_line: &str) -> &'static Syntax {
    let name = file_name.to_lowercase();
    let ext = name.rsplit_once('.').map(|p| p.1);
    let by_file = LANGS.iter().find(|l| l.files.contains(&name.as_str()));
    if let Some(l) = by_file.or_else(|| LANGS.iter().find(|l| ext.is_some_and(|e| l.files.contains(&e)))) {
        return l;
    }
    if first_line.starts_with("#!") {
        for (key, lang) in [("python", "Python"), ("node", "JavaScript"), ("ruby", "Ruby"), ("sh", "Shell")] {
            if first_line.contains(key) {
                return by_name(lang);
            }
        }
    }
    if first_line.starts_with("<?xml") {
        return by_name("XML");
    }
    &LANGS[0]
}

pub type Spans = Vec<(usize, Tok)>;

/// Collects tokens as (end byte, kind), merging equal neighbours.
struct Out<'a>(Option<&'a mut Spans>);

impl Out<'_> {
    fn put(&mut self, end: usize, tok: Tok) {
        if let Some(v) = &mut self.0 {
            match v.last_mut() {
                Some(l) if l.0 >= end => {}
                Some(l) if l.1 == tok => l.0 = end,
                _ => v.push((end, tok)),
            }
        }
    }
}

/// Lexes one line and returns the state for the next one.
pub fn lex(syn: &Syntax, line: &str, state: LexState, spans: Option<&mut Spans>) -> LexState {
    let mut out = Out(spans);
    let mut st = state;
    match syn.family {
        Family::Plain => {}
        Family::Diff => {
            let t = match line.as_bytes().first() {
                _ if line.starts_with("+++") || line.starts_with("---") || line.starts_with("diff ") => Tok::Heading,
                Some(b'+') => Tok::Added,
                Some(b'-') => Tok::Removed,
                Some(b'@') => Tok::Meta,
                _ => Tok::Text,
            };
            out.put(line.len(), t);
        }
        Family::Markdown => st.mode = markdown(syn, line, state.mode, &mut out),
        Family::Markup => markup(syn, line, &mut st, &mut out),
        _ => st.mode = code(syn, line, 0, line.len(), state.mode, &mut out),
    }
    out.put(line.len(), Tok::Text);
    st
}

fn has(list: &str, word: &str, nocase: bool) -> bool {
    !list.is_empty()
        && list.split(' ').any(|k| if nocase { k.eq_ignore_ascii_case(word) } else { k == word })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_len(s: &str, extra: &str) -> usize {
    s.char_indices().find(|(_, c)| !is_word(*c) && !extra.contains(*c)).map_or(s.len(), |p| p.0)
}

/// End of a string body starting at `i`, and whether it was closed.
fn string_end(s: &str, mut i: usize, close: &str, esc: Option<char>) -> (usize, bool) {
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        if Some(c) == esc {
            i += c.len_utf8();
            i += s[i..].chars().next().map_or(0, char::len_utf8);
        } else if rest.starts_with(close) {
            return (i + close.len(), true);
        } else {
            i += c.len_utf8();
        }
    }
    (s.len(), false)
}

fn comment_end(syn: &Syntax, s: &str, mut i: usize, mut depth: u8) -> (usize, u8) {
    let Some((o, c)) = syn.block_comment else { return (s.len(), 0) };
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with(c) {
            i += c.len();
            depth -= 1;
            if depth == 0 {
                return (i, 0);
            }
        } else if syn.nested && rest.starts_with(o) {
            i += o.len();
            depth = depth.saturating_add(1);
        } else {
            i += rest.chars().next().unwrap().len_utf8();
        }
    }
    (s.len(), depth)
}

/// Lexes `line[start..end]` as program text.
fn code(syn: &Syntax, line: &str, start: usize, end: usize, mode: Mode, out: &mut Out) -> Mode {
    let s = &line[..end];
    let mut i = start;
    match mode {
        Mode::Comment(d) => {
            let (e, d) = comment_end(syn, s, i, d);
            out.put(e, Tok::Comment);
            if d > 0 {
                return Mode::Comment(d);
            }
            i = e;
        }
        Mode::Str(k) => {
            let Some(d) = syn.strings.get(k as usize) else { return Mode::Normal };
            let (e, closed) = string_end(s, i, d.close, d.esc);
            out.put(e, Tok::Str);
            if !closed {
                return mode;
            }
            i = e;
        }
        Mode::Raw(h) => {
            let (e, closed) = string_end(s, i, &format!("\"{}", "#".repeat(h as usize)), None);
            out.put(e, Tok::Str);
            if !closed {
                return mode;
            }
            i = e;
        }
        _ => {}
    }
    let rust = syn.name == "Rust";
    let data = syn.family == Family::Data;
    let css = syn.family == Family::Css;
    let shell = syn.name == "Shell" || syn.name == "YAML";
    let mut key = data && syn.name != "JSON";
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let prev = s[start..i].chars().next_back();
        let at_start = s[start..i].trim().is_empty();
        if c.is_whitespace() {
            i += c.len_utf8();
            out.put(i, Tok::Text);
            continue;
        }
        // Comments. Block first: Lua's "--[[" begins like a line comment.
        if let Some((o, _)) = syn.block_comment {
            if rest.starts_with(o) {
                let (e, d) = comment_end(syn, s, i + o.len(), 1);
                out.put(e, Tok::Comment);
                if d > 0 {
                    return Mode::Comment(d);
                }
                i = e;
                continue;
            }
        }
        let is_comment = syn.line_comment.iter().any(|t| {
            if syn.name == "Batch" {
                at_start && rest.get(..t.len()).is_some_and(|r| r.eq_ignore_ascii_case(t))
            } else if syn.name == "INI" {
                at_start && rest.starts_with(t)
            } else {
                rest.starts_with(t) && !(shell && prev.is_some_and(|p| !p.is_whitespace()))
            }
        });
        if is_comment {
            out.put(s.len(), Tok::Comment);
            return Mode::Normal;
        }
        if at_start && c == '#' && (syn.preproc || rust) {
            if rust {
                let e = string_end(s, i, "]", None).0;
                out.put(e, Tok::Meta);
                i = e;
            } else {
                let sp = rest[1..].len() - rest[1..].trim_start().len();
                i += 1 + sp + word_len(&rest[1 + sp..], "");
                out.put(i, Tok::Meta);
            }
            continue;
        }
        if data && at_start && c == '[' && matches!(syn.name, "INI" | "TOML") {
            let e = s.rfind(']').map_or(s.len(), |e| e + 1).max(i + 1);
            out.put(e, Tok::Heading);
            i = e;
            continue;
        }
        if rust {
            // r"..", br#".."#, and lifetimes versus char literals.
            let body = rest.strip_prefix('b').or(rest.strip_prefix('c')).unwrap_or(rest);
            if let Some(r) = body.strip_prefix('r') {
                let h = r.bytes().take_while(|b| *b == b'#').count();
                if r[h..].starts_with('"') && !prev.is_some_and(is_word) && h < 256 {
                    let from = i + (rest.len() - r.len()) + h + 1;
                    let (e, closed) = string_end(s, from, &format!("\"{}", "#".repeat(h)), None);
                    out.put(e, Tok::Str);
                    if !closed {
                        return Mode::Raw(h as u8);
                    }
                    i = e;
                    continue;
                }
            }
            if c == '\'' {
                let mut it = rest[1..].chars();
                let (a, b) = (it.next(), it.next());
                if a == Some('\\') || b == Some('\'') {
                    i = string_end(s, i + 1, "'", Some('\\')).0;
                    out.put(i, Tok::Str);
                } else {
                    i += 1 + word_len(&rest[1..], "");
                    out.put(i, Tok::Meta);
                }
                continue;
            }
        }
        if let Some(k) = syn.strings.iter().position(|d| rest.starts_with(d.open)) {
            let d = &syn.strings[k];
            let (e, closed) = string_end(s, i + d.open.len(), d.close, d.esc);
            // In data files a quoted string before ':' or '=' is a key.
            let next = s[e..].trim_start();
            let is_key = data && (next.starts_with(':') || (key && next.starts_with('=')));
            out.put(e, if is_key { Tok::Attr } else { Tok::Str });
            if !closed && d.multi {
                return Mode::Str(k as u8);
            }
            i = e;
            continue;
        }
        if let Some(v) = syn.var {
            if c == v {
                let r = &rest[1..];
                let n = if r.starts_with('{') {
                    r.find('}').map_or(r.len(), |e| e + 1)
                } else if v == '%' {
                    match r.find('%') {
                        Some(e) if e > 0 && !r[..e].contains(' ') => e + 1,
                        _ => word_len(r, "~%"),
                    }
                } else {
                    word_len(r, if v == '@' { "@" } else { ":?" })
                };
                i += 1 + n;
                out.put(i, Tok::Attr);
                continue;
            }
        }
        if css {
            i = css_token(s, i, c, out);
            continue;
        }
        if key && (is_word(c) || "-.\"".contains(c)) {
            // key = value / key: value
            let sep = if syn.name == "YAML" {
                rest.find(": ").or(rest.ends_with(':').then(|| rest.len() - 1))
            } else {
                rest.find('=')
            };
            if syn.name == "YAML" && rest.starts_with("- ") {
                i += 1;
                out.put(i, Tok::Punct);
                continue;
            }
            key = syn.name == "TOML";
            if let Some(n) = sep.filter(|n| *n > 0 && (at_start || prev == Some(' '))) {
                if !rest[..n].contains(['"', '\'', '#']) {
                    i += n;
                    out.put(i, Tok::Attr);
                    continue;
                }
            }
        }
        if c.is_ascii_digit() && !prev.is_some_and(is_word) {
            let mut n = 0;
            let b = rest.as_bytes();
            while n < b.len() {
                let ok = b[n].is_ascii_alphanumeric()
                    || b[n] == b'_'
                    || (b[n] == b'.' && b.get(n + 1).is_some_and(u8::is_ascii_digit))
                    || ((b[n] == b'-' || b[n] == b'+')
                        && matches!(b[n - 1], b'e' | b'E')
                        && !rest.starts_with("0x"));
                if !ok {
                    break;
                }
                n += 1;
            }
            i += n;
            out.put(i, Tok::Number);
            continue;
        }
        if is_word(c) {
            let n = word_len(rest, if syn.name == "PowerShell" { "-" } else { "" });
            let w = &rest[..n];
            i += n;
            let after = &s[i..];
            let member = prev == Some('.');
            let tok = if has(syn.constants, w, syn.nocase) {
                Tok::Constant
            } else if data {
                Tok::Text
            } else if !member && has(syn.keywords, w, syn.nocase) {
                Tok::Keyword
            } else if has(syn.types, w, syn.nocase) {
                Tok::Type
            } else if rust && after.starts_with('!') && !after.starts_with("!=") {
                i += 1;
                Tok::Function
            } else if after.trim_start().starts_with('(') {
                Tok::Function
            } else if !syn.nocase && w.len() > 1 && c.is_uppercase() {
                if w.chars().any(char::is_lowercase) { Tok::Type } else { Tok::Constant }
            } else {
                Tok::Text
            };
            out.put(i, tok);
            continue;
        }
        i += c.len_utf8();
        let meta = c == '@' && matches!(syn.name, "Python" | "Java" | "Kotlin" | "TypeScript" | "Swift");
        if meta {
            i += word_len(&s[i..], ".");
        }
        out.put(i, if meta { Tok::Meta } else { Tok::Punct });
    }
    Mode::Normal
}

fn css_token(s: &str, i: usize, c: char, out: &mut Out) -> usize {
    let rest = &s[i..];
    let body = &rest[c.len_utf8()..];
    let decl = {
        let (colon, semi, brace) = (rest.find(':'), rest.find(';'), rest.find('{'));
        colon.is_some_and(|k| semi.is_none_or(|x| k < x) && brace.is_none())
    };
    let (n, tok) = match c {
        '@' => (1 + word_len(body, "-"), Tok::Keyword),
        '$' => (1 + word_len(body, "-"), Tok::Attr),
        '#' if !s[..i].contains(':') || s.contains('{') && s[i..].contains('{') => (1 + word_len(body, "-"), Tok::Function),
        '#' => (1 + word_len(body, ""), Tok::Number),
        '.' if !body.starts_with(|c: char| c.is_ascii_digit()) => (1 + word_len(body, "-"), Tok::Type),
        '0'..='9' | '.' => (word_len(rest, ".%").max(1), Tok::Number),
        '!' => (1 + word_len(body, ""), Tok::Keyword),
        _ if is_word(c) || (c == '-' && !body.starts_with(' ')) => {
            let n = word_len(rest, "-").max(1);
            let after = &rest[n..];
            let tok = if after.starts_with('(') {
                Tok::Function
            } else if decl {
                Tok::Attr
            } else if s[..i].contains(':') || !s[i..].contains(['{', ',']) {
                Tok::Text
            } else {
                Tok::Tag
            };
            (n, tok)
        }
        _ => (c.len_utf8(), Tok::Punct),
    };
    out.put(i + n, tok);
    i + n
}

fn find_nocase(hay: &str, needle: &str) -> Option<usize> {
    hay.as_bytes().windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn markup(syn: &Syntax, s: &str, st: &mut LexState, out: &mut Out) {
    let mut i = 0;
    while i < s.len() || i == 0 {
        // Script and style bodies use their own language.
        if st.embed != Embed::None {
            let (lang, close) = match st.embed {
                Embed::Script => ("JavaScript", "</script"),
                _ => ("CSS", "</style"),
            };
            let end = find_nocase(&s[i..], close).map(|p| p + i);
            let m = code(by_name(lang), s, i, end.unwrap_or(s.len()), st.mode, out);
            match end {
                Some(e) => {
                    *st = LexState::default();
                    i = e;
                }
                None => {
                    st.mode = m;
                    return;
                }
            }
        }
        if i >= s.len() {
            return;
        }
        let rest = &s[i..];
        match st.mode {
            Mode::Comment(d) => {
                let (e, d) = comment_end(syn, s, i, d);
                out.put(e, Tok::Comment);
                st.mode = if d > 0 { Mode::Comment(d) } else { Mode::Normal };
                i = e;
            }
            Mode::AttrStr(q, e) => {
                let n = rest.find(q);
                i += n.map_or(rest.len(), |n| n + 1);
                out.put(i, Tok::Str);
                if n.is_some() {
                    st.mode = Mode::Tag(e);
                }
            }
            Mode::Tag(e) => {
                let c = rest.chars().next().unwrap();
                if c == '>' {
                    i += 1;
                    out.put(i, Tok::Tag);
                    st.mode = Mode::Normal;
                    st.embed = e;
                } else if rest.starts_with("/>") || rest.starts_with("?>") {
                    i += 2;
                    out.put(i, Tok::Tag);
                    st.mode = Mode::Normal;
                } else if c == '"' || c == '\'' {
                    i += 1;
                    out.put(i, Tok::Str);
                    st.mode = Mode::AttrStr(c, e);
                } else if is_word(c) || ":@#-".contains(c) {
                    i += word_len(rest, ":-.@#");
                    out.put(i, Tok::Attr);
                } else {
                    i += c.len_utf8();
                    out.put(i, Tok::Punct);
                }
            }
            _ => {
                if rest.starts_with("<!--") {
                    out.put(i + 4, Tok::Comment);
                    st.mode = Mode::Comment(1);
                    i += 4;
                } else if rest.starts_with('<')
                    && rest[1..].starts_with(|c: char| c.is_alphabetic() || "/!?_".contains(c))
                {
                    let n = 1 + rest[1..].starts_with(['/', '!', '?']) as usize;
                    let w = word_len(&rest[n..], ":-.");
                    let name = &rest[n..n + w];
                    let e = match () {
                        _ if n > 1 || syn.name != "HTML" => Embed::None,
                        _ if name.eq_ignore_ascii_case("script") => Embed::Script,
                        _ if name.eq_ignore_ascii_case("style") => Embed::Style,
                        _ => Embed::None,
                    };
                    i += n + w;
                    out.put(i, Tok::Tag);
                    st.mode = Mode::Tag(e);
                } else if rest.starts_with('&') {
                    let n = rest.find(';').filter(|n| *n < 12).map_or(1, |n| n + 1);
                    i += n;
                    out.put(i, Tok::Constant);
                } else {
                    // The first char may be multi-byte.
                    let first = rest.chars().next().unwrap().len_utf8();
                    i += rest[first..].find(['<', '&']).map_or(rest.len(), |n| n + first);
                    out.put(i, Tok::Text);
                }
            }
        }
    }
}

fn markdown(syn: &Syntax, s: &str, mode: Mode, out: &mut Out) -> Mode {
    let t = s.trim_start();
    if let Mode::Fence(c) = mode {
        let done = t.trim_end().len() >= 3 && t.trim_end().chars().all(|x| x == c);
        out.put(s.len(), if done { Tok::Meta } else { Tok::Str });
        return if done { Mode::Normal } else { mode };
    }
    let mut i = 0;
    if let Mode::Comment(d) = mode {
        let (e, d) = comment_end(syn, s, 0, d);
        out.put(e, Tok::Comment);
        if d > 0 {
            return mode;
        }
        i = e;
    }
    for f in ["```", "~~~"] {
        if t.starts_with(f) && !t[3..].contains('`') {
            out.put(s.len(), Tok::Meta);
            return Mode::Fence(f.chars().next().unwrap());
        }
    }
    let hashes = t.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
        out.put(s.len(), Tok::Heading);
        return Mode::Normal;
    }
    if t.starts_with('>') {
        out.put(s.len() - t.len() + 1, Tok::Meta);
        i = s.len() - t.len() + 1;
    } else {
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        let marker = if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
            1
        } else if digits > 0 && t[digits..].starts_with(". ") {
            digits + 1
        } else {
            0
        };
        if marker > 0 && i == 0 {
            i = s.len() - t.len() + marker;
            out.put(i, Tok::Keyword);
        }
    }
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let span = |d: &str| rest[d.len()..].find(d).filter(|n| *n > 0).map(|n| n + 2 * d.len());
        if rest.starts_with("<!--") {
            let (e, d) = comment_end(syn, s, i + 4, 1);
            out.put(e, Tok::Comment);
            if d > 0 {
                return Mode::Comment(d);
            }
            i = e;
            continue;
        }
        let hit = match c {
            '\\' => Some((1 + rest[1..].chars().next().map_or(0, char::len_utf8), Tok::Text)),
            '`' => span("`").map(|n| (n, Tok::Str)),
            '*' if rest.starts_with("**") => span("**").map(|n| (n, Tok::Type)),
            '*' if !rest[1..].starts_with(' ') => span("*").map(|n| (n, Tok::Type)),
            '[' => rest.find("](").and_then(|m| rest[m..].find(')').map(|e| (m + e + 1, Tok::Function))),
            'h' if rest.starts_with("http://") || rest.starts_with("https://") => Some((
                rest.find(|c: char| c.is_whitespace() || ")>\"".contains(c)).unwrap_or(rest.len()),
                Tok::Function,
            )),
            _ => None,
        };
        let (n, tok) = hit.unwrap_or((c.len_utf8(), Tok::Text));
        i += n;
        out.put(i, tok);
    }
    Mode::Normal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(lang: &str, text: &str) -> Vec<(String, Tok)> {
        let mut st = LexState::default();
        let mut res = vec![];
        for line in text.split('\n') {
            let mut v = vec![];
            st = lex(by_name(lang), line, st, Some(&mut v));
            let mut a = 0;
            for (e, t) in v {
                res.push((line[a..e].to_owned(), t));
                a = e;
            }
            assert_eq!(a, line.len());
        }
        res
    }
    fn is(lang: &str, text: &str, part: &str, tok: Tok) {
        let t = toks(lang, text);
        assert!(t.iter().any(|(s, k)| s.trim() == part && *k == tok), "{part} {tok:?} in {t:?}");
    }

    #[test]
    fn languages() {
        is("Rust", "let x: &'a str = r#\"a\"b\"#;", "r#\"a\"b\"#", Tok::Str);
        is("Rust", "let x: &'a str", "'a", Tok::Meta);
        is("Rust", "/* a /* b */\nc */ fn", "c */", Tok::Comment);
        is("Rust", "/* a /* b */\nc */ fn", "fn", Tok::Keyword);
        is("Python", "x = \"\"\"a\nb\"\"\" if", "if", Tok::Keyword);
        is("Lua", "--[[ a\nb ]] local", "local", Tok::Keyword);
        is("JSON", "{\"a\": \"b\", \"c\": 1.5e-3}", "\"a\"", Tok::Attr);
        is("JSON", "{\"a\": \"b\", \"c\": 1.5e-3}", "\"b\"", Tok::Str);
        is("JSON", "{\"a\": \"b\", \"c\": 1.5e-3}", "1.5e-3", Tok::Number);
        is("TOML", "[a]\nkey = true", "key", Tok::Attr);
        is("YAML", "- name: \"x\" # hi", "name", Tok::Attr);
        is("YAML", "- name: \"x\" # hi", "# hi", Tok::Comment);
        is("HTML", "<script>\nlet a = 1; // x\n</script><b>", "let", Tok::Keyword);
        is("HTML", "<script>\nlet a = 1; // x\n</script><b>", "// x", Tok::Comment);
        is("HTML", "<a href=\"x\ny\">t</a>", "y\"", Tok::Str);
        is("SQL", "SELECT * FROM t", "SELECT", Tok::Keyword);
        is("Batch", "REM hello", "REM hello", Tok::Comment);
        is("C", "#include <a>", "#include", Tok::Meta);
        is("CSS", "  color: #fff;", "color", Tok::Attr);
        is("CSS", "  color: #fff;", "#fff", Tok::Number);
        is("Markdown", "# T\n```rs\ncode\n```\n`x`", "code", Tok::Str);
        is("Markdown", "# T\n```rs\ncode\n```\n`x`", "`x`", Tok::Str);
        assert_eq!(detect("Cargo.toml", "").name, "TOML");
        assert_eq!(detect("Makefile", "").name, "Makefile");
        assert_eq!(detect("run", "#!/usr/bin/env python3").name, "Python");
    }

    /// No input may panic, stall, or leave text without a token.
    #[test]
    fn random_input() {
        let bits = [
            "<", ">", "/", "*", "\"", "'", "`", "#", "-", "--", "[[", "]]", "é", "日", " ", "a", "r#\"", "</script",
            "<script>", "<!--", "-->", "%", "$", "{", "}", "\\", ":", "=", "1", ".", "e", "@", "&", ";", "\n", "\t", "```", "(", "[", "](",
        ];
        let mut seed = 99u64;
        for l in all() {
            for _ in 0..300 {
                let mut t = String::new();
                for _ in 0..25 {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    t.push_str(bits[(seed >> 33) as usize % bits.len()]);
                }
                toks(l.name, &t);
            }
        }
    }
}
