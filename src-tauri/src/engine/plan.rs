//! Chunk math: initial split and dynamic re-split (implementation-plan §3.1 steps 2 and 4).

use serde::Serialize;

/// End of the only chunk when the server can't do ranges: read until the stream ends.
/// i64::MAX so it fits the SQLite INTEGER column.
pub const UNKNOWN_END: u64 = i64::MAX as u64;

/// One part file: bytes `start..=end` of the final file, stored in `part-<idx>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Range {
    pub idx: u32,
    pub start: u64,
    pub end: u64,
}

impl Range {
    pub fn len(&self) -> u64 {
        self.end - self.start + 1
    }
}

/// `min(connections, ceil(total / min_chunk))` equal chunks; the last one takes the remainder.
pub fn split(total: u64, connections: usize, min_chunk: u64) -> Vec<Range> {
    if total == 0 {
        return Vec::new();
    }
    let n = (connections.clamp(1, 32) as u64).min(total.div_ceil(min_chunk.max(1)));
    let size = total / n;
    (0..n)
        .map(|i| Range { idx: i as u32, start: i * size, end: if i == n - 1 { total - 1 } else { (i + 1) * size - 1 } })
        .collect()
}

/// A connection is free: take the running chunk with the most bytes left and, if more than
/// `2 × min_chunk` is left, cut its remainder in half. Returns the victim's idx and the new chunk;
/// the victim's new end is `new.start - 1`.
/// `running` holds each running chunk with its bytes written so far.
pub fn resplit(running: &[(Range, u64)], next_idx: u32, min_chunk: u64) -> Option<(u32, Range)> {
    let left = |(r, done): &(Range, u64)| (r.end + 1).saturating_sub(r.start + done);
    let victim = running.iter().filter(|(r, _)| r.end != UNKNOWN_END).max_by_key(|c| left(c))?;
    let left = left(victim);
    if left <= 2 * min_chunk {
        return None;
    }
    let (r, done) = victim;
    let start = r.start + done + left / 2;
    Some((r.idx, Range { idx: next_idx, start, end: r.end }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    fn tiles(chunks: &[Range], total: u64) -> bool {
        let mut next = 0;
        chunks.iter().all(|c| {
            let ok = c.start == next && c.end >= c.start;
            next = c.end + 1;
            ok
        }) && next == total
    }

    #[test]
    fn split_math() {
        let c = split(800 * MIB, 8, MIB);
        assert_eq!(c.len(), 8);
        assert_eq!(c[0], Range { idx: 0, start: 0, end: 100 * MIB - 1 });
        assert_eq!(c[7], Range { idx: 7, start: 700 * MIB, end: 800 * MIB - 1 });
        assert!(tiles(&c, 800 * MIB));

        // remainder goes to the last chunk
        let c = split(10 * MIB + 7, 3, MIB);
        assert_eq!(c.len(), 3);
        assert!(tiles(&c, 10 * MIB + 7));
        assert_eq!(c[2].len(), c[0].len() + (10 * MIB + 7) % 3);

        // min chunk size caps the count: 2.5 MiB -> 3 chunks, not 8
        assert_eq!(split(5 * MIB / 2, 8, MIB).len(), 3);
        assert_eq!(split(100, 8, MIB), vec![Range { idx: 0, start: 0, end: 99 }]);
        // connections clamped to 1..=32
        assert_eq!(split(100 * MIB, 64, MIB).len(), 32);
        assert_eq!(split(100 * MIB, 0, MIB).len(), 1);
        assert!(split(0, 8, MIB).is_empty());
    }

    #[test]
    fn resplit_takes_half_of_biggest() {
        let a = Range { idx: 0, start: 0, end: 10 * MIB - 1 };
        let b = Range { idx: 1, start: 10 * MIB, end: 20 * MIB - 1 };
        // a has 8 MiB left, b has 2 MiB left
        let (victim, new) = resplit(&[(a, 2 * MIB), (b, 8 * MIB)], 2, MIB).unwrap();
        assert_eq!(victim, 0);
        assert_eq!(new, Range { idx: 2, start: 6 * MIB, end: 10 * MIB - 1 });

        // victim keeps [2 MiB, 6 MiB), new chunk gets [6 MiB, 10 MiB): together they cover the rest
        assert_eq!((new.start - 1) - (a.start + 2 * MIB) + 1, new.len());

        // too little left: no split
        assert!(resplit(&[(a, 8 * MIB)], 2, MIB).is_none());
        assert!(resplit(&[], 2, MIB).is_none());
        // a single-connection download never splits
        assert!(resplit(&[(Range { idx: 0, start: 0, end: UNKNOWN_END }, 0)], 1, MIB).is_none());
    }
}
