//! java.util.HashMap iteration order for String keys. Java sorts some lists with a stable sort
//! over a HashMap's entries, so ties come out in that order; reproducing it keeps the JSON equal.

/// String.hashCode over UTF-16 code units.
fn string_hash(s: &str) -> i32 {
    s.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

/// The table size a default HashMap has after n insertions (resized past 0.75 load).
fn capacity(n: usize) -> usize {
    let mut cap = 16;
    while n * 4 > cap * 3 {
        cap *= 2;
    }
    cap
}

/// Entries given in insertion order, returned in the order a HashMap holding them iterates.
pub fn hash_order<T>(entries: Vec<(String, T)>) -> Vec<(String, T)> {
    let mask = u32::try_from(capacity(entries.len()) - 1).unwrap_or(u32::MAX);
    let mut keyed: Vec<(u32, (String, T))> = entries
        .into_iter()
        .map(|e| {
            let h = string_hash(&e.0).cast_unsigned();
            ((h ^ (h >> 16)) & mask, e)
        })
        .collect();
    keyed.sort_by_key(|(bucket, _)| *bucket);
    keyed.into_iter().map(|(_, e)| e).collect()
}
