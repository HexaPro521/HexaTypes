//! Finds what differs between two texts, by line and within a line.

use std::collections::HashMap;
use std::ops::Range;

/// Lines of the first text that stand where lines of the second one do. One side can be empty.
#[derive(Clone, PartialEq, Debug)]
pub struct Hunk {
    pub a: Range<usize>,
    pub b: Range<usize>,
}

/// More steps than this and two stretches count as entirely different.
const STEPS: usize = 1200;

/// Differences between two lists of anything that was numbered with `number`.
pub fn diff(a: &[u32], b: &[u32]) -> Vec<Hunk> {
    let mut out = vec![];
    // Stretches still to do, the first on top.
    let mut todo = vec![(0..a.len(), 0..b.len())];
    while let Some((mut x, mut y)) = todo.pop() {
        while !x.is_empty() && !y.is_empty() && a[x.start] == b[y.start] {
            (x.start, y.start) = (x.start + 1, y.start + 1);
        }
        while !x.is_empty() && !y.is_empty() && a[x.end - 1] == b[y.end - 1] {
            (x.end, y.end) = (x.end - 1, y.end - 1);
        }
        if x.is_empty() || y.is_empty() {
            push(&mut out, x, y);
            continue;
        }
        let anchors = anchors(&a[x.clone()], &b[y.clone()]);
        if anchors.is_empty() {
            steps(a, b, x, y, &mut out);
            continue;
        }
        let mut parts = vec![];
        let (mut i, mut j) = (x.start, y.start);
        for (p, q) in anchors {
            let (p, q) = (x.start + p, y.start + q);
            parts.push((i..p, j..q));
            (i, j) = (p + 1, q + 1);
        }
        parts.push((i..x.end, j..y.end));
        todo.extend(parts.into_iter().rev());
    }
    out
}

fn push(out: &mut Vec<Hunk>, a: Range<usize>, b: Range<usize>) {
    if a.is_empty() && b.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(h) if h.a.end == a.start && h.b.end == b.start => (h.a.end, h.b.end) = (a.end, b.end),
        _ => out.push(Hunk { a, b }),
    }
}

/// Lines that occur once in both, as the longest list that is in order in both.
fn anchors(a: &[u32], b: &[u32]) -> Vec<(usize, usize)> {
    let mut seen: HashMap<u32, (u8, u8, usize, usize)> = HashMap::new();
    for (i, v) in a.iter().enumerate() {
        let s = seen.entry(*v).or_default();
        (s.0, s.2) = (s.0.saturating_add(1), i);
    }
    for (i, v) in b.iter().enumerate() {
        if let Some(s) = seen.get_mut(v) {
            (s.1, s.3) = (s.1.saturating_add(1), i);
        }
    }
    let mut once: Vec<(usize, usize)> = seen.into_values().filter(|s| s.0 == 1 && s.1 == 1).map(|s| (s.2, s.3)).collect();
    once.sort_unstable();
    // The longest rising row of second numbers.
    let (mut ends, mut back) = (Vec::<usize>::new(), vec![usize::MAX; once.len()]);
    for (i, p) in once.iter().enumerate() {
        let k = ends.partition_point(|e| once[*e].1 < p.1);
        if k > 0 {
            back[i] = ends[k - 1];
        }
        if k == ends.len() { ends.push(i) } else { ends[k] = i }
    }
    let mut out = vec![];
    let mut at = ends.last().copied();
    while let Some(i) = at {
        out.push(once[i]);
        at = (back[i] != usize::MAX).then_some(back[i]);
    }
    out.reverse();
    out
}

/// The fewest changes, after Myers: every round allows one more.
fn steps(a: &[u32], b: &[u32], x: Range<usize>, y: Range<usize>, out: &mut Vec<Hunk>) {
    let (n, m) = (x.len() as isize, y.len() as isize);
    let max = ((n + m) as usize).min(STEPS);
    let mut v = vec![0isize; 2 * max + 3];
    let mid = max as isize + 1;
    let mut rounds: Vec<Vec<isize>> = vec![];
    let mut found = false;
    'all: for d in 0..=max as isize {
        rounds.push(v[(mid - d - 1) as usize..=(mid + d + 1) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let at = (mid + k) as usize;
            let mut i = if k == -d || (k != d && v[at - 1] < v[at + 1]) { v[at + 1] } else { v[at - 1] + 1 };
            let mut j = i - k;
            while i < n && j < m && a[x.start + i as usize] == b[y.start + j as usize] {
                (i, j) = (i + 1, j + 1);
            }
            v[at] = i;
            if i >= n && j >= m {
                found = true;
                break 'all;
            }
        }
    }
    if !found {
        return push(out, x, y);
    }
    // Back from the end to the start.
    let (mut i, mut j, mut edits) = (n, m, vec![]);
    for d in (0..rounds.len() as isize).rev() {
        let v = &rounds[d as usize];
        let at = |k: isize| v[(k + d + 1) as usize];
        let k = i - j;
        let down = k == -d || (k != d && at(k - 1) < at(k + 1));
        let k0 = if down { k + 1 } else { k - 1 };
        if d == 0 {
            break;
        }
        let i0 = at(k0);
        let j0 = i0 - k0;
        edits.push(if down { (i0..i0, j0..j0 + 1) } else { (i0..i0 + 1, j0..j0) });
        (i, j) = (i0, j0);
    }
    let on = |r: Range<isize>, from: usize| from + r.start as usize..from + r.end as usize;
    for (p, q) in edits.into_iter().rev() {
        push(out, on(p, x.start), on(q, y.start));
    }
}

/// Gives equal texts equal numbers.
#[derive(Default)]
pub struct Numbers(HashMap<String, u32>);

impl Numbers {
    pub fn of(&mut self, s: &str) -> u32 {
        if let Some(n) = self.0.get(s) {
            return *n;
        }
        let n = self.0.len() as u32;
        self.0.insert(s.into(), n);
        n
    }
}

/// Byte ranges.
pub type Marks = Vec<Range<usize>>;

/// The words that changed between two versions of a line. Nothing if the lines have little in common.
pub fn words(a: &str, b: &str) -> [Marks; 2] {
    if a.len() + b.len() > 8000 {
        return Default::default();
    }
    let mut names = Numbers::default();
    let mut split = |s: &str| {
        let (mut ends, mut ids, mut from) = (vec![0], vec![], 0);
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut chars = s.char_indices().peekable();
        while let Some((_, c)) = chars.next() {
            if word(c) && chars.peek().is_some_and(|n| word(n.1)) {
                continue;
            }
            let end = chars.peek().map_or(s.len(), |n| n.0);
            ids.push(names.of(&s[from..end]));
            ends.push(end);
            from = end;
        }
        (ends, ids)
    };
    let ((ea, ia), (eb, ib)) = (split(a), split(b));
    let hunks = diff(&ia, &ib);
    let marks = |ends: &[usize], side: fn(&Hunk) -> &Range<usize>| -> Marks {
        hunks.iter().map(side).filter(|r| !r.is_empty()).map(|r| ends[r.start]..ends[r.end]).collect()
    };
    let out = [marks(&ea, |h| &h.a), marks(&eb, |h| &h.b)];
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).count();
    let changed: usize = out[0].iter().map(|r| visible(&a[r.clone()])).sum::<usize>() + out[1].iter().map(|r| visible(&b[r.clone()])).sum::<usize>();
    if changed * 10 > (visible(a) + visible(b)) * 7 { Default::default() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(a: &str, b: &str) -> Vec<Hunk> {
        let mut n = Numbers::default();
        let mut ids = |s: &str| s.split('\n').map(|l| n.of(l)).collect::<Vec<_>>();
        let (a, b) = (ids(a), ids(b));
        diff(&a, &b)
    }

    #[test]
    fn small_changes() {
        assert!(lines("a\nb\nc", "a\nb\nc").is_empty());
        assert_eq!(lines("a\nb\nc", "a\nx\nc"), [Hunk { a: 1..2, b: 1..2 }]);
        assert_eq!(lines("a\nc", "a\nb\nc"), [Hunk { a: 1..1, b: 1..2 }]);
        assert_eq!(lines("a\nb\nc\nd", "b\nc\nd\ne"), [Hunk { a: 0..1, b: 0..0 }, Hunk { a: 4..4, b: 3..4 }]);
        // Lines that occur more than once.
        assert_eq!(lines("x\nx\ny\nx", "x\ny\nx\nx"), [Hunk { a: 1..2, b: 1..1 }, Hunk { a: 3..3, b: 2..3 }]);
    }

    /// Changes carried out on the first list give the second one.
    #[test]
    fn random_lists() {
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        for round in 0..3000 {
            let kinds = 2 + round % 40;
            let a: Vec<u32> = (0..next(30)).map(|_| next(kinds) as u32).collect();
            let mut b = a.clone();
            for _ in 0..next(8) {
                let at = next(b.len() as u64 + 1) as usize;
                if next(2) == 0 { b.insert(at, next(kinds) as u32) } else if at < b.len() { let _ = b.remove(at); }
            }
            let (mut out, mut i, mut j) = (Vec::<u32>::new(), 0, 0);
            for h in diff(&a, &b) {
                assert!(h.a.start - i == h.b.start - j && !(h.a.is_empty() && h.b.is_empty()));
                out.extend(&a[i..h.a.start]);
                out.extend(&b[h.b.clone()]);
                (i, j) = (h.a.end, h.b.end);
            }
            out.extend(&a[i..]);
            assert_eq!(out, b, "from {a:?}");
        }
    }

    #[test]
    fn changed_words() {
        let [a, b] = words("let total = 5;", "let sum = 5;");
        assert_eq!((a, b), (vec![4..9], vec![4..7]));
        let [a, b] = words("die größe zählt", "die größte zählt");
        assert_eq!((a.len(), b.len()), (1, 1));
        assert!(words("something", "else entirely").iter().all(Vec::is_empty));
    }

    #[test]
    fn long_files_are_quick() {
        let a: Vec<u32> = (0..200_000).collect();
        let b: Vec<u32> = a.iter().map(|v| if v % 1000 == 0 { v + 1_000_000 } else { *v }).collect();
        let t = std::time::Instant::now();
        assert_eq!(diff(&a, &b).len(), 200);
        // Nothing in common, and nothing unique.
        let (a, b): (Vec<u32>, Vec<u32>) = ((0..60_000).map(|i| i % 50).collect(), (0..60_000).map(|i| 50 + i % 50).collect());
        assert_eq!(diff(&a, &b).len(), 1);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}
