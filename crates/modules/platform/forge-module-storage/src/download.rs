//! Download helpers: Range parsing and RFC 5987 Content-Disposition.

use http::HeaderValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeRequest {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

pub(crate) fn parse_range(value: Option<&str>, size: u64) -> RangeRequest {
    let Some(raw) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return RangeRequest::Full;
    };
    let Some(spec) = raw.strip_prefix("bytes=") else {
        return RangeRequest::Full;
    };
    if spec.contains(',') {
        return RangeRequest::Full;
    }
    let Some((start_raw, end_raw)) = spec.split_once('-') else {
        return RangeRequest::Full;
    };
    if start_raw.is_empty() {
        let Ok(suffix_len) = end_raw.parse::<u64>() else {
            return RangeRequest::Full;
        };
        if size == 0 || suffix_len == 0 {
            return RangeRequest::Unsatisfiable;
        }
        let start = size.saturating_sub(suffix_len);
        return RangeRequest::Partial {
            start,
            end: size - 1,
        };
    }
    let Ok(start) = start_raw.parse::<u64>() else {
        return RangeRequest::Full;
    };
    if size == 0 || start >= size {
        return RangeRequest::Unsatisfiable;
    }
    let end = if end_raw.is_empty() {
        size - 1
    } else {
        let Ok(parsed) = end_raw.parse::<u64>() else {
            return RangeRequest::Full;
        };
        parsed.min(size - 1)
    };
    if start > end {
        return RangeRequest::Full;
    }
    RangeRequest::Partial { start, end }
}

pub(crate) fn attachment_disposition(name: &str) -> HeaderValue {
    let cleaned: String = name.chars().filter(|ch| !ch.is_control()).collect();
    let fallback = ascii_filename(&cleaned);
    let encoded = percent_encode_attr(&cleaned);
    let value = format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}");
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("attachment"))
}

fn ascii_filename(name: &str) -> String {
    let mapped: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_graphic() && character != '"' && character != '\\' {
                character
            } else {
                '_'
            }
        })
        .collect();
    if mapped.is_empty() {
        "download".into()
    } else {
        mapped
    }
}

fn percent_encode_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if matches!(
            *byte,
            b'0'..=b'9'
                | b'A'..=b'Z'
                | b'a'..=b'z'
                | b'!'
                | b'#'
                | b'$'
                | b'&'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        ) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn etag_for(sha256: &str) -> String {
    format!("\"{sha256}\"")
}

pub(crate) fn if_none_match_hits(header: Option<&str>, etag: &str) -> bool {
    let Some(header) = header.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    if header == "*" {
        return true;
    }
    header.split(',').any(|candidate| {
        let candidate = candidate.trim();
        let candidate = candidate.strip_prefix("W/").unwrap_or(candidate);
        candidate == etag
    })
}

#[cfg(test)]
mod tests {
    use super::{attachment_disposition, if_none_match_hits, parse_range, RangeRequest};

    #[test]
    fn range_parsing_covers_open_ended_and_invalid() {
        assert!(matches!(
            parse_range(Some("bytes=2-4"), 10),
            RangeRequest::Partial { start: 2, end: 4 }
        ));
        assert!(matches!(
            parse_range(Some("bytes=5-"), 10),
            RangeRequest::Partial { start: 5, end: 9 }
        ));
        assert!(matches!(
            parse_range(Some("bytes=20-"), 10),
            RangeRequest::Unsatisfiable
        ));
        assert!(matches!(parse_range(None, 10), RangeRequest::Full));
    }

    #[test]
    fn disposition_encodes_utf8_and_strips_controls() {
        let value = attachment_disposition("报告\r\n.pdf")
            .to_str()
            .unwrap()
            .to_string();
        assert!(value.contains("filename*=UTF-8''"));
        assert!(!value.contains('\r') && !value.contains('\n'));
    }

    #[test]
    fn range_parsing_ignores_invalid_and_supports_suffix() {
        assert!(matches!(
            parse_range(Some("bytes=5-3"), 10),
            RangeRequest::Full
        ));
        assert!(matches!(
            parse_range(Some("bytes=-4"), 10),
            RangeRequest::Partial { start: 6, end: 9 }
        ));
        assert!(matches!(
            parse_range(Some("bytes=-0"), 10),
            RangeRequest::Unsatisfiable
        ));
    }

    #[test]
    fn weak_etag_matches_strong_candidate() {
        assert!(if_none_match_hits(Some("W/\"abc\""), "\"abc\""));
        assert!(!if_none_match_hits(Some("W/\"def\""), "\"abc\""));
    }
}
