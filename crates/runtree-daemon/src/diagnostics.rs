use runtree_protocol::RuntreeError;

const BYTE_LIMIT: usize = 8192;
pub const FAILURE_LINES: usize = 25;

/// Bound the excerpt *after* stripping terminal formatting and redacting
/// credentials. Cutting the text first can expose a fragment of a secret.
pub(crate) fn tail(text: &str, lines: usize) -> (&str, bool) {
    let text = text.trim_end();
    let mut start = text
        .rmatch_indices('\n')
        .nth(lines.saturating_sub(1))
        .map_or(0, |(i, _)| i + 1)
        .max(text.len().saturating_sub(BYTE_LIMIT));
    while !text.is_char_boundary(start) {
        start += 1;
    }
    (&text[start..], start != 0)
}

pub(crate) fn task_output(err: RuntreeError, text: &str) -> RuntreeError {
    let (excerpt, truncated) = tail(text, FAILURE_LINES);
    let err = err.with_detail("output", excerpt.into());
    if truncated {
        err.with_detail("outputTruncated", true.into())
    } else {
        err
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpt_limits_lines_and_bytes_at_character_boundaries() {
        assert_eq!(tail("old\none\ntwo\n", 2), ("one\ntwo", true));
        assert_eq!(tail("one\ntwo\n", 2), ("one\ntwo", false));
        let large = format!("{}end", "界".repeat(BYTE_LIMIT));
        let (excerpt, truncated) = tail(&large, 2);
        assert!(truncated && excerpt.len() <= BYTE_LIMIT && excerpt.ends_with("end"));
    }
}
