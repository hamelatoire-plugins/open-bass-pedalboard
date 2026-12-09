//! Test-only prototype for ADR 0051: parsing the release `latest.json`, comparing versions, and
//! the once-a-day throttle and skip rules. Nothing here makes a network call, and nothing here is
//! compiled into the plugin.

use serde_json::Value;

/// A version as the tags are written: `v<major>.<minor>.<patch>`.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let major = parse_part(parts.next()?)?;
    let minor = parse_part(parts.next()?)?;
    let patch = parse_part(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

fn parse_part(part: &str) -> Option<u64> {
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

/// The release the update notice would point at.
#[derive(Debug, PartialEq)]
pub struct Notice {
    pub version: (u64, u64, u64),
    pub tag: String,
    pub url: String,
}

/// Reads a `latest.json` (ADR 0051). Returns `None` for anything malformed, and for a URL that
/// doesn't point at this plugin's releases, so a bad file never opens another site.
pub fn parse_latest(json: &str, repo_prefix: &str) -> Option<Notice> {
    let value: Value = serde_json::from_str(json).ok()?;
    let tag = value.get("tag")?.as_str()?;
    let url = value.get("url")?.as_str()?;
    let version = parse_version(tag)?;
    if !url.starts_with(repo_prefix) {
        return None;
    }
    Some(Notice { version, tag: tag.to_string(), url: url.to_string() })
}

/// Whether to show a notice: the release is newer than the running build and not skipped.
pub fn should_show(notice: &Notice, current: (u64, u64, u64), skipped: Option<&str>) -> bool {
    notice.version > current && skipped != Some(notice.tag.as_str())
}

/// The daily throttle: a check runs when the last attempt was at least 24 hours ago, or never.
/// Failed attempts count too (ADR 0051), so an offline machine doesn't retry on every open.
pub fn check_due(last_attempt_unix: Option<u64>, now_unix: u64) -> bool {
    match last_attempt_unix {
        None => true,
        Some(last) => now_unix.saturating_sub(last) >= 24 * 60 * 60,
    }
}

/// The only User-Agent the check sends: the plugin's name and version.
pub fn user_agent(version: &str) -> String {
    format!("OpenBassPedalboard/{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "https://github.com/hamelatoire-plugins/open-bass-pedalboard/";

    fn latest(tag: &str, url: &str) -> String {
        format!(r#"{{"version":"{}","tag":"{tag}","url":"{url}","published":"2026-12-01T10:00:00Z"}}"#, tag.trim_start_matches('v'))
    }

    #[test]
    fn parses_tags_with_and_without_the_v() {
        assert_eq!(parse_version("v0.6.0"), Some((0, 6, 0)));
        assert_eq!(parse_version("1.2.3"), Some((1, 2, 3)));
    }

    #[test]
    fn rejects_what_is_not_a_plain_three_part_version() {
        for bad in ["", "v", "v1.2", "v1.2.3.4", "v1.2.3-rc1", "v1.x.3", "v.1.2", "v1..2", "v-1.2.3"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn compares_numbers_not_text() {
        // As text, "0.10.0" sorts before "0.9.0"; as versions it is newer.
        assert!(parse_version("v0.10.0") > parse_version("v0.9.0"));
        assert!(parse_version("v0.6.1") > parse_version("v0.6.0"));
        assert!(parse_version("v1.0.0") > parse_version("v0.99.99"));
        assert!(!(parse_version("v0.6.0") > parse_version("v0.6.0")));
    }

    #[test]
    fn parses_a_latest_json_for_this_plugin() {
        let json = latest("v0.6.0", "https://github.com/hamelatoire-plugins/open-bass-pedalboard/releases/tag/v0.6.0");
        let notice = parse_latest(&json, PREFIX).expect("valid file");
        assert_eq!(notice.version, (0, 6, 0));
        assert_eq!(notice.tag, "v0.6.0");
    }

    #[test]
    fn refuses_a_url_outside_this_repository() {
        let json = latest("v0.6.0", "https://example.com/evil");
        assert_eq!(parse_latest(&json, PREFIX), None);
        let other_repo = latest("v0.6.0", "https://github.com/hamelatoire-plugins/open-lofi/releases/tag/v0.6.0");
        assert_eq!(parse_latest(&other_repo, PREFIX), None);
    }

    #[test]
    fn malformed_files_fail_silently() {
        assert_eq!(parse_latest("", PREFIX), None);
        assert_eq!(parse_latest("not json", PREFIX), None);
        assert_eq!(parse_latest(r#"{"tag":"v0.6.0"}"#, PREFIX), None);
        assert_eq!(parse_latest(&latest("latest", &format!("{PREFIX}releases/tag/latest")), PREFIX), None);
    }

    #[test]
    fn shows_only_a_newer_unskipped_release() {
        let json = latest("v0.6.1", &format!("{PREFIX}releases/tag/v0.6.1"));
        let notice = parse_latest(&json, PREFIX).unwrap();
        assert!(should_show(&notice, (0, 6, 0), None));
        assert!(!should_show(&notice, (0, 6, 1), None), "same version");
        assert!(!should_show(&notice, (0, 7, 0), None), "running newer");
        assert!(!should_show(&notice, (0, 6, 0), Some("v0.6.1")), "skipped");
        assert!(should_show(&notice, (0, 6, 0), Some("v0.6.0")), "skipping an older one");
    }

    #[test]
    fn checks_at_most_once_a_day() {
        let day = 24 * 60 * 60;
        assert!(check_due(None, 1_000));
        assert!(!check_due(Some(1_000), 1_000 + day - 1));
        assert!(check_due(Some(1_000), 1_000 + day));
        // A clock that moved backwards doesn't underflow into a check every time.
        assert!(!check_due(Some(2_000), 1_000));
    }

    #[test]
    fn user_agent_carries_no_identifiers() {
        assert_eq!(user_agent("0.6.0"), "OpenBassPedalboard/0.6.0");
    }
}
