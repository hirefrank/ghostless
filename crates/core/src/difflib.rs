//! Faithful port of Python's `difflib.SequenceMatcher` (supporting both
//! `autojunk=False` for token/paragraph alignment and `autojunk=True` for
//! sentence similarity ratios).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opcode {
    Equal,
    Replace,
    Delete,
    Insert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchBlock {
    pub a: usize,
    pub b: usize,
    pub size: usize,
}

pub struct SequenceMatcher<'a, T: Eq + Hash> {
    a: &'a [T],
    b: &'a [T],
    b2j: HashMap<&'a T, Vec<usize>>,
    bpopular: HashSet<&'a T>,
}

impl<'a, T: Eq + Hash> SequenceMatcher<'a, T> {
    /// Construct a `SequenceMatcher` with `isjunk=None` and configurable `autojunk`.
    pub fn new(a: &'a [T], b: &'a [T], autojunk: bool) -> Self {
        let mut b2j: HashMap<&'a T, Vec<usize>> = HashMap::new();
        for (i, elt) in b.iter().enumerate() {
            b2j.entry(elt).or_default().push(i);
        }

        let mut bpopular: HashSet<&'a T> = HashSet::new();
        let n = b.len();
        if autojunk && n >= 200 {
            let ntest = n / 100 + 1;
            for (&elt, idxs) in &b2j {
                if idxs.len() > ntest {
                    bpopular.insert(elt);
                }
            }
            for elt in &bpopular {
                b2j.remove(elt);
            }
        }

        Self {
            a,
            b,
            b2j,
            bpopular,
        }
    }

    pub fn find_longest_match(&self, alo: usize, ahi: usize, blo: usize, bhi: usize) -> MatchBlock {
        let mut besti = alo;
        let mut bestj = blo;
        let mut bestsize = 0usize;
        let mut j2len: HashMap<usize, usize> = HashMap::new();

        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(indices) = self.b2j.get(&self.a[i]) {
                for &j in indices {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = if j > 0 {
                        j2len.get(&(j - 1)).copied().unwrap_or(0) + 1
                    } else {
                        1
                    };
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }

        // Extend matching block to include adjacent non-junk equal elements skipped due to bpopular.
        while besti > alo
            && bestj > blo
            && !self.bpopular.contains(&self.b[bestj - 1])
            && self.a[besti - 1] == self.b[bestj - 1]
        {
            besti -= 1;
            bestj -= 1;
            bestsize += 1;
        }
        while besti + bestsize < ahi
            && bestj + bestsize < bhi
            && !self.bpopular.contains(&self.b[bestj + bestsize])
            && self.a[besti + bestsize] == self.b[bestj + bestsize]
        {
            bestsize += 1;
        }

        MatchBlock {
            a: besti,
            b: bestj,
            size: bestsize,
        }
    }

    pub fn get_matching_blocks(&self) -> Vec<MatchBlock> {
        let la = self.a.len();
        let lb = self.b.len();
        let mut queue: Vec<(usize, usize, usize, usize)> = vec![(0, la, 0, lb)];
        let mut matching_blocks: Vec<MatchBlock> = Vec::new();

        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let x = self.find_longest_match(alo, ahi, blo, bhi);
            if x.size > 0 {
                matching_blocks.push(x);
                if alo < x.a && blo < x.b {
                    queue.push((alo, x.a, blo, x.b));
                }
                if x.a + x.size < ahi && x.b + x.size < bhi {
                    queue.push((x.a + x.size, ahi, x.b + x.size, bhi));
                }
            }
        }

        matching_blocks.sort_by_key(|m| (m.a, m.b, m.size));

        let mut non_adjacent: Vec<MatchBlock> = Vec::new();
        let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
        for m in matching_blocks {
            if i1 + k1 == m.a && j1 + k1 == m.b {
                k1 += m.size;
            } else {
                if k1 > 0 {
                    non_adjacent.push(MatchBlock {
                        a: i1,
                        b: j1,
                        size: k1,
                    });
                }
                i1 = m.a;
                j1 = m.b;
                k1 = m.size;
            }
        }
        if k1 > 0 {
            non_adjacent.push(MatchBlock {
                a: i1,
                b: j1,
                size: k1,
            });
        }
        non_adjacent.push(MatchBlock {
            a: la,
            b: lb,
            size: 0,
        });
        non_adjacent
    }

    pub fn get_opcodes(&self) -> Vec<(Opcode, usize, usize, usize, usize)> {
        let mut i = 0usize;
        let mut j = 0usize;
        let mut answer = Vec::new();
        for m in self.get_matching_blocks() {
            let tag = if i < m.a && j < m.b {
                Some(Opcode::Replace)
            } else if i < m.a {
                Some(Opcode::Delete)
            } else if j < m.b {
                Some(Opcode::Insert)
            } else {
                None
            };
            if let Some(op) = tag {
                answer.push((op, i, m.a, j, m.b));
            }
            i = m.a + m.size;
            j = m.b + m.size;
            if m.size > 0 {
                answer.push((Opcode::Equal, m.a, i, m.b, j));
            }
        }
        answer
    }

    pub fn ratio(&self) -> f64 {
        let matches: usize = self.get_matching_blocks().iter().map(|m| m.size).sum();
        let total = self.a.len() + self.b.len();
        if total == 0 {
            1.0
        } else {
            2.0 * (matches as f64) / (total as f64)
        }
    }
}

/// Compute `difflib.SequenceMatcher(None, a, b).ratio()` on two strings (Unicode scalar slices).
pub fn string_similarity_ratio(a: &str, b: &str) -> f64 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    SequenceMatcher::new(&a_chars, &b_chars, true).ratio()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_matcher_matches_python_difflib_opcodes() {
        let a = ["q", "a", "b", "x", "c", "d"];
        let b = ["a", "b", "y", "c", "d", "f"];
        let matcher = SequenceMatcher::new(&a, &b, false);
        assert_eq!(
            matcher.get_opcodes(),
            vec![
                (Opcode::Delete, 0, 1, 0, 0),
                (Opcode::Equal, 1, 3, 0, 2),
                (Opcode::Replace, 3, 4, 2, 3),
                (Opcode::Equal, 4, 6, 3, 5),
                (Opcode::Insert, 6, 6, 5, 6),
            ]
        );
    }

    #[test]
    fn string_ratio_matches_python() {
        let r = string_similarity_ratio("abcd", "bcde");
        assert!((r - 0.75).abs() < 1e-12);
        assert_eq!(string_similarity_ratio("", ""), 1.0);
    }
}
