//! Maps text to a grid of character cells: tabs, wide characters and word wrap.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// One grapheme placed on the grid. Offsets are relative to the walked string.
pub struct Cell<'a> {
    pub ch: usize,
    pub byte: usize,
    pub s: &'a str,
    pub col: usize,
    pub w: usize,
}

/// Visits graphemes left to right until `f` returns false.
pub fn walk<'a>(s: &'a str, tab: usize, mut f: impl FnMut(Cell<'a>) -> bool) {
    let mut col = 0;
    if s.is_ascii() {
        for (i, b) in s.bytes().enumerate() {
            let w = if b == b'\t' { tab - col % tab } else { 1 };
            if !f(Cell { ch: i, byte: i, s: &s[i..i + 1], col, w }) {
                return;
            }
            col += w;
        }
        return;
    }
    let mut ch = 0;
    for (byte, g) in s.grapheme_indices(true) {
        let w = if g == "\t" { tab - col % tab } else { g.width().max(1) };
        if !f(Cell { ch, byte, s: g, col, w }) {
            return;
        }
        col += w;
        ch += g.chars().count();
    }
}

/// Column of the char offset `at` within `s`.
pub fn col_of(s: &str, tab: usize, at: usize) -> usize {
    let mut end = 0;
    walk(s, tab, |c| {
        if c.ch >= at {
            return false;
        }
        end = c.col + c.w;
        true
    });
    end
}

/// Char offset closest to the (fractional) column `x`.
pub fn char_at(s: &str, tab: usize, x: f32) -> usize {
    let mut res = None;
    walk(s, tab, |c| {
        if x < c.col as f32 + c.w as f32 / 2.0 {
            res = Some(c.ch);
            return false;
        }
        true
    });
    res.unwrap_or_else(|| s.chars().count())
}

/// One visual row of a line, as char and byte ranges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub cs: usize,
    pub ce: usize,
    pub bs: usize,
    pub be: usize,
}

pub fn rows(s: &str, tab: usize, wrap: Option<usize>) -> Vec<Row> {
    let mut out = Vec::with_capacity(1);
    each_row(s, tab, wrap, |r| out.push(r));
    out
}

pub fn count_rows(s: &str, tab: usize, wrap: usize) -> u32 {
    if s.len() <= wrap && s.is_ascii() && !s.contains('\t') {
        return 1;
    }
    let mut n = 0;
    each_row(s, tab, Some(wrap), |_| n += 1);
    n
}

fn each_row(s: &str, tab: usize, wrap: Option<usize>, mut f: impl FnMut(Row)) {
    let ascii = s.is_ascii();
    let chars = |t: &str| if ascii { t.len() } else { t.chars().count() };
    let Some(width) = wrap else {
        f(Row { cs: 0, ce: chars(s), bs: 0, be: s.len() });
        return;
    };
    let (mut bs, mut cs) = (0, 0);
    loop {
        let rest = &s[bs..];
        // Position after the last whitespace seen, and the forced break point.
        let mut soft: Option<usize> = None;
        let mut brk: Option<usize> = None;
        let mut visit = |byte: usize, g: &str, col: usize, w: usize| {
            let space = g == " " || g == "\t";
            if !space && col > 0 && col + w > width {
                brk = Some(soft.unwrap_or(byte));
                return false;
            }
            if space {
                soft = Some(byte + g.len());
            }
            true
        };
        if ascii {
            let mut col = 0;
            for (i, b) in rest.bytes().enumerate() {
                let w = if b == b'\t' { tab - col % tab } else { 1 };
                if !visit(i, &rest[i..i + 1], col, w) {
                    break;
                }
                col += w;
            }
        } else {
            let mut col = 0;
            for (i, g) in rest.grapheme_indices(true) {
                let w = if g == "\t" { tab - col % tab } else { g.width().max(1) };
                if !visit(i, g, col, w) {
                    break;
                }
                col += w;
            }
        }
        match brk {
            Some(b) => {
                let n = chars(&rest[..b]);
                f(Row { cs, ce: cs + n, bs, be: bs + b });
                bs += b;
                cs += n;
            }
            None => {
                f(Row { cs, ce: cs + chars(rest), bs, be: s.len() });
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns() {
        assert_eq!(col_of("\tab", 4, 1), 4);
        assert_eq!(col_of("a\tb", 4, 2), 4);
        assert_eq!(col_of("日本", 4, 1), 2);
        assert_eq!(char_at("日本", 4, 2.4), 1);
        assert_eq!(char_at("ab", 4, 99.0), 2);
        // A combining sequence is one cell but several chars.
        assert_eq!(col_of("e\u{301}x", 4, 2), 1);
    }

    #[test]
    fn wrapping() {
        let r = rows("hello big world", 4, Some(10));
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].cs, r[0].ce, r[1].ce), (0, 10, 15));
        assert_eq!(rows("abcdefgh", 4, Some(3)).len(), 3);
        assert_eq!(rows("", 4, Some(3)).len(), 1);
        assert_eq!(rows("日本語日本語", 4, Some(5)).len(), 3);
        for w in 1..20 {
            let s = "a\tbb ccc 日本 dddd  eeeee\tf";
            let r = rows(s, 4, Some(w));
            assert_eq!(r.len() as u32, count_rows(s, 4, w));
            assert_eq!(r.iter().map(|r| &s[r.bs..r.be]).collect::<String>(), s);
        }
    }
}
