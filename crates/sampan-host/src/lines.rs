//! Finds the lines of one version of a text in another one, so that what
//! belongs to a line stays with it when the file changes.

use std::collections::HashMap;

pub struct LineMap {
    /// Where each old line is now.
    now: Vec<Option<u32>>,
    count: u32,
}

impl LineMap {
    pub fn new(old: &str, new: &str) -> Self {
        let before: Vec<&str> = old.lines().map(str::trim_end).collect();
        let after: Vec<&str> = new.lines().map(str::trim_end).collect();
        let mut now = vec![None; before.len()];
        for (a, b) in anchors(&before, &after) {
            now[a] = Some(b as u32);
        }
        // Around lines that are the same, more of them can be. The start and the
        // end of the text only count after that.
        let mut taken = vec![false; after.len()];
        for b in now.iter().flatten() {
            taken[*b as usize] = true;
        }
        for edges in [false, true] {
            for a in 0..before.len() {
                let previous = match a.checked_sub(1) {
                    Some(p) => now[p].map(|b| b as usize + 1),
                    None => edges.then_some(0),
                };
                grow(&before, &after, &mut now, &mut taken, a, previous);
            }
            for a in (0..before.len()).rev() {
                let next = match now.get(a + 1) {
                    Some(next) => next.and_then(|b| (b as usize).checked_sub(1)),
                    None => after.len().checked_sub(1).filter(|_| edges),
                };
                grow(&before, &after, &mut now, &mut taken, a, next);
            }
        }
        LineMap {
            now,
            count: after.len() as u32,
        }
    }

    /// Where a line is now, if it is still there.
    pub fn exact(&self, line: u32) -> Option<u32> {
        self.now.get(line as usize).copied().flatten()
    }

    /// Where a line is now, if it is still there or was only edited: as many
    /// lines as before are between those around it that are the same.
    pub fn edited(&self, line: u32) -> Option<u32> {
        if self.exact(line).is_some() || line as usize >= self.now.len() {
            return self.exact(line);
        }
        let at = line as usize;
        let before = (0..at)
            .rev()
            .find_map(|a| Some((a as i64, i64::from(self.now[a]?))));
        let after = (at..self.now.len()).find_map(|a| Some((a as i64, i64::from(self.now[a]?))));
        let (old_start, new_start) = before.unwrap_or((-1, -1));
        let (old_end, new_end) = after.unwrap_or((self.now.len() as i64, i64::from(self.count)));
        (old_end - old_start == new_end - new_start).then(|| (new_start + i64::from(line) - old_start) as u32)
    }

    /// Where a line would be now. For a line that has changed this is its
    /// place between the lines around it.
    pub fn nearest(&self, line: u32) -> u32 {
        if let Some(found) = self.exact(line) {
            return found;
        }
        let at = (line as usize).min(self.now.len());
        let before = (0..at).rev().find_map(|a| Some((a, self.now[a]?)));
        let after = self.now[at..].iter().flatten().next().copied();
        let guess = match before {
            Some((a, b)) => b + (line - a as u32),
            None => line,
        };
        let first = before.map_or(0, |(_, b)| b + 1);
        let last = after.unwrap_or(self.count).saturating_sub(1);
        guess.min(last).max(first).min(self.count.saturating_sub(1))
    }
}

fn grow(
    before: &[&str],
    after: &[&str],
    now: &mut [Option<u32>],
    taken: &mut [bool],
    a: usize,
    b: Option<usize>,
) {
    if let Some(b) = b.filter(|b| *b < after.len())
        && now[a].is_none()
        && !taken[b]
        && after[b] == before[a]
    {
        now[a] = Some(b as u32);
        taken[b] = true;
    }
}

/// Lines that exist once in both versions and come in the same order.
fn anchors(before: &[&str], after: &[&str]) -> Vec<(usize, usize)> {
    let once = |lines: &[&str]| {
        let mut seen: HashMap<String, Option<usize>> = HashMap::new();
        for (i, line) in lines.iter().enumerate() {
            seen.entry((*line).to_owned())
                .and_modify(|at| *at = None)
                .or_insert(Some(i));
        }
        seen
    };
    let (old, new) = (once(before), once(after));
    let mut pairs: Vec<(usize, usize)> = old
        .iter()
        .filter_map(|(line, a)| Some(((*a)?, (*new.get(line)?)?)))
        .collect();
    pairs.sort_unstable();

    // The longest row of pairs that also goes up on the other side.
    let mut ends: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; pairs.len()];
    for i in 0..pairs.len() {
        let at = ends.partition_point(|e| pairs[*e].1 < pairs[i].1);
        previous[i] = at.checked_sub(1).map(|p| ends[p]);
        if at == ends.len() {
            ends.push(i);
        } else {
            ends[at] = i;
        }
    }
    let mut row = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(i) = at {
        row.push(pairs[i]);
        at = previous[i];
    }
    row.reverse();
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(old: &str, new: &str) -> LineMap {
        let split = |t: &str| t.split(' ').collect::<Vec<_>>().join("\n");
        LineMap::new(&split(old), &split(new))
    }

    #[test]
    fn lines_move_along() {
        let m = map("a b c d e", "x y a b c d e");
        assert_eq!(m.exact(2), Some(4));
        let m = map("a b c d e", "a b d e");
        assert_eq!(
            (m.exact(2), m.nearest(2), m.exact(3)),
            (None, 2, Some(2)),
            "the next line"
        );
        let m = map("a b c d e", "a b X d e");
        assert_eq!((m.exact(2), m.nearest(2)), (None, 2), "a line that was edited");
    }

    #[test]
    fn edited_lines_are_told_from_new_ones() {
        assert_eq!(map("a b c d", "0 a X c d").edited(1), Some(2));
        assert_eq!(map("a b c d", "a b c X").edited(3), Some(3));
        assert_eq!(map("a b c d", "X b c d").edited(0), Some(0));
        assert_eq!(map("a b c d", "a X Y c d").edited(1), None);
        assert_eq!(map("a b c d", "a c d").edited(1), None);
        assert_eq!(map("a b", "a b").edited(7), None);
    }

    #[test]
    fn repeated_lines_follow_their_neighbours() {
        let m = map("{ one } { two } { three }", "{ zero } { one } { two } { three }");
        for (old, new) in [(0, 3), (1, 4), (2, 5), (5, 8), (8, 11)] {
            assert_eq!(m.exact(old), Some(new), "{old}");
        }
        // Two blocks have changed places: one of them counts as moved.
        let m = map("a1 a2 a3 b1 b2", "b1 b2 a1 a2 a3");
        assert_eq!(m.exact(1), Some(3));
        assert_eq!(m.exact(3), None);
    }

    #[test]
    fn nothing_is_left() {
        let m = map("a b c", "x");
        assert_eq!((m.exact(1), m.nearest(1), m.nearest(50)), (None, 0, 0));
        let m = LineMap::new("a\nb", "");
        assert_eq!(m.nearest(1), 0);
        let m = LineMap::new("", "a\nb");
        assert_eq!(m.nearest(0), 0);
    }
}
