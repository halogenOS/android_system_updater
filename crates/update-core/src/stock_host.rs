// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::BTreeSet;
use std::fmt;

/// A normalized host name for a stock firmware source: trimmed of surrounding whitespace, ASCII
/// lowercased, and validated as a host name or IP literal.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StockHost(String);

impl StockHost {
    /// Parses and normalizes `raw` as a host name or IP literal, stripping a single trailing dot
    /// on domain names. Returns `None` when `raw` is empty or not a valid host syntax (for example
    /// containing whitespace, a scheme, a port, a path, or empty labels).
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().to_ascii_lowercase();
        if is_ipv6_literal(&trimmed) {
            return Some(Self(trimmed));
        }
        let normalized = trimmed.strip_suffix('.').unwrap_or(&trimmed);
        is_valid_domain_or_ipv4(normalized).then(|| Self(normalized.to_owned()))
    }

    /// Parses every entry in `hosts` with [`Self::parse`], dropping invalid or empty entries and
    /// deduplicating the remaining hosts in sorted order.
    #[must_use]
    pub fn parse_set<'a>(hosts: impl IntoIterator<Item = &'a str>) -> BTreeSet<Self> {
        hosts.into_iter().filter_map(Self::parse).collect()
    }

    /// The normalized host name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for StockHost {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StockHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_ipv6_literal(host: &str) -> bool {
    let Some(ipv6) = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    !ipv6.is_empty()
        && ipv6.contains(':')
        && ipv6
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || matches!(byte, b':' | b'.'))
}

fn is_valid_domain_or_ipv4(host: &str) -> bool {
    if host.is_empty() {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_normalizes_valid_hosts() {
        let parsed = |raw| StockHost::parse(raw).map(|host| host.as_str().to_owned());
        assert_eq!(
            parsed("  CDN.Example.COM ").as_deref(),
            Some("cdn.example.com")
        );
        assert_eq!(parsed("cdn.example.").as_deref(), Some("cdn.example"));
        assert_eq!(
            parsed("CDN.Example.COM.").as_deref(),
            Some("cdn.example.com")
        );
        assert_eq!(
            parsed("_cdn.example.com").as_deref(),
            Some("_cdn.example.com")
        );
        assert_eq!(
            parsed("my_cdn.example.com.").as_deref(),
            Some("my_cdn.example.com")
        );
        assert_eq!(parsed("localhost").as_deref(), Some("localhost"));
        assert_eq!(parsed("127.0.0.1").as_deref(), Some("127.0.0.1"));
        assert_eq!(parsed("[::1]").as_deref(), Some("[::1]"));
        assert_eq!(
            parsed("my-cdn-1.example.org").as_deref(),
            Some("my-cdn-1.example.org")
        );
    }

    #[test]
    fn parse_rejects_empty_and_non_host_strings() {
        for invalid in [
            "",
            "   ",
            ".",
            "..",
            "https://example.com",
            "example.com/path",
            "example.com:443",
            "user@example.com",
            "bad host",
            ".example.com",
            "example.com..",
            "a..b",
            "-bad.example",
            "bad-.example",
            "[]",
            "[not-ipv6]",
            "[::1].",
        ] {
            assert_eq!(
                StockHost::parse(invalid),
                None,
                "expected rejection for {invalid:?}"
            );
        }
    }

    #[test]
    fn parse_set_deduplicates_sorts_and_drops_invalid() {
        let parsed = StockHost::parse_set([
            "  CDN.Example.COM ",
            "cdn.example.com.",
            "",
            "   ",
            "https://bad.example/file",
            "alpha.example",
            "cdn.example.com",
        ]);
        let texts: Vec<&str> = parsed.iter().map(StockHost::as_str).collect();
        assert_eq!(texts, ["alpha.example", "cdn.example.com"]);
    }
}
