//! Shortest edit script (Myers 1986, greedy forward search with trace).

/// One step of an edit script; `a` and `b` index the old and the new sequence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Edit {
    Equal { a: usize, b: usize },
    Delete { a: usize },
    Insert { b: usize },
}

impl Edit {
    pub(crate) fn is_equal(&self) -> bool {
        matches!(self, Edit::Equal { .. })
    }

    // Moves a step of the trimmed middle back to positions in the full sequences.
    fn shifted(self, by: usize) -> Edit {
        match self {
            Edit::Equal { a, b } => Edit::Equal {
                a: a + by,
                b: b + by,
            },
            Edit::Delete { a } => Edit::Delete { a: a + by },
            Edit::Insert { b } => Edit::Insert { b: b + by },
        }
    }
}

/// The edit script from `a` to `b`.
pub(crate) fn myers<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Edit> {
    let (n, m) = (a.len(), b.len());

    // Trim the common prefix and suffix first; most note edits are local.
    let pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();

    let mut out: Vec<Edit> = (0..pre).map(|i| Edit::Equal { a: i, b: i }).collect();
    let middle = search(&a[pre..n - suf], &b[pre..m - suf]);
    out.extend(middle.into_iter().map(|e| e.shifted(pre)));
    out.extend((0..suf).map(|i| Edit::Equal {
        a: n - suf + i,
        b: m - suf + i,
    }));
    out
}

/// Furthest x per diagonal k = x - y, stored with an offset so k may be negative.
#[derive(Clone)]
struct Frontier {
    x: Vec<usize>,
    offset: isize,
}

impl Frontier {
    fn new(max: usize) -> Self {
        Frontier {
            x: vec![0; 2 * max + 2],
            offset: max as isize,
        }
    }

    fn get(&self, k: isize) -> usize {
        self.x[(self.offset + k) as usize]
    }

    fn set(&mut self, k: isize, x: usize) {
        self.x[(self.offset + k) as usize] = x;
    }

    // The neighbouring diagonal a path of d edits on k comes from: k+1 inserts, k-1 deletes.
    fn previous(&self, k: isize, d: isize) -> isize {
        if k == -d || (k != d && self.get(k - 1) < self.get(k + 1)) {
            return k + 1;
        }
        k - 1
    }
}

/// The plain Myers search on the trimmed middle part.
fn search<T: PartialEq>(a: &[T], b: &[T]) -> Vec<Edit> {
    let (n, m) = (a.len(), b.len());
    if n == 0 {
        return (0..m).map(|b| Edit::Insert { b }).collect();
    }
    if m == 0 {
        return (0..n).map(|a| Edit::Delete { a }).collect();
    }

    let max = n + m;
    let mut v = Frontier::new(max);
    let mut trace = Vec::new();

    // Forward search: after d edits, v holds the furthest x on each diagonal.
    for d in 0..=max as isize {
        trace.push(v.clone());
        for k in (-d..=d).step_by(2) {
            let prev = v.previous(k, d);
            let mut x = v.get(prev) + usize::from(prev < k);
            let mut y = (x as isize - k) as usize;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v.set(k, x);
            if x >= n && y >= m {
                return backtrack(&trace, n, m);
            }
        }
    }
    Vec::new()
}

/// Walks the trace from the end to rebuild the edit script.
fn backtrack(trace: &[Frontier], n: usize, m: usize) -> Vec<Edit> {
    let (mut x, mut y) = (n as isize, m as isize);
    let mut out = Vec::new();

    for (d, v) in trace.iter().enumerate().skip(1).rev() {
        let k = x - y;
        let prev_k = v.previous(k, d as isize);
        let prev_x = v.get(prev_k) as isize;
        let prev_y = prev_x - prev_k;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            out.push(Edit::Equal {
                a: x as usize,
                b: y as usize,
            });
        }

        if x == prev_x {
            y -= 1;
            out.push(Edit::Insert { b: y as usize });
        } else {
            x -= 1;
            out.push(Edit::Delete { a: x as usize });
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        out.push(Edit::Equal {
            a: x as usize,
            b: y as usize,
        });
    }
    out.reverse();
    out
}
