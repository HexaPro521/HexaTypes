//! Turns text into Base64 or parts of web addresses, and back.

const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(t: &str) -> String {
    let mut out = String::with_capacity(t.len().div_ceil(3) * 4);
    for c in t.as_bytes().chunks(3) {
        let n = c.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i > c.len() { '=' } else { SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char });
        }
    }
    out
}

/// Also takes the form that is used in web addresses, and text in several lines.
pub fn from_base64(t: &str) -> Result<String, String> {
    let (mut out, mut n, mut bits) = (vec![], 0u32, 0);
    let all: Vec<u8> = t.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let body = all.strip_suffix(b"==").or(all.strip_suffix(b"=")).unwrap_or(&all);
    for b in body {
        let b = match b {
            b'-' => b'+',
            b'_' => b'/',
            b => *b,
        };
        let v = SIGNS.iter().position(|s| *s == b).ok_or("This is not Base64.")?;
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    if body.len() % 4 == 1 {
        return Err("This is not complete Base64.".into());
    }
    String::from_utf8(out).map_err(|_| "This Base64 holds something other than text.".into())
}

pub fn url(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    for b in t.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

pub fn from_url(t: &str) -> Result<String, String> {
    let b = t.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(x), Some(y)) => {
                out.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "This does not become text.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for (t, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy"), ("日本 ä\n", "5pel5pysIMOkCg==")] {
            assert_eq!(base64(t), b);
            assert_eq!(from_base64(b).unwrap(), t);
            assert_eq!(from_base64(b.trim_end_matches('=')).unwrap(), t);
            assert_eq!(from_url(&url(t)).unwrap(), t);
        }
        assert_eq!(from_base64("Zm9v\r\nYmFy").unwrap(), "foobar");
        assert!(from_base64("a").is_err() && from_base64("Zm9*").is_err() && from_base64("//79").is_err());
        assert_eq!(url("a b/ä?"), "a%20b%2F%C3%A4%3F");
        assert_eq!(from_url("100% %zz %41").unwrap(), "100% %zz A");
    }
}
