use semver::Version;
use thiserror::Error;

pub const BETA_SUFFIX: &str = "-beta";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VersionError {
    #[error("не удалось разобрать версию '{0}'")]
    Invalid(String),
}

pub fn normalize_tag(tag: &str) -> String {
    tag.trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_string()
}

pub fn parse(value: &str) -> Result<Version, VersionError> {
    let normalized = normalize_tag(value);
    Version::parse(&normalized).map_err(|_| VersionError::Invalid(value.to_string()))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Ok(candidate), Ok(current)) => candidate > current,
        _ => false,
    }
}

pub fn is_beta(value: &str) -> bool {
    let normalized = normalize_tag(value);
    normalized.contains(BETA_SUFFIX) || normalized.contains("-rc") || normalized.contains("-alpha")
}

pub fn is_prerelease(value: &str) -> bool {
    parse(value)
        .map(|version| !version.pre.is_empty())
        .unwrap_or_else(|_| is_beta(value))
}

pub fn compare(left: &str, right: &str) -> std::cmp::Ordering {
    match (parse(left), parse(right)) {
        (Ok(left), Ok(right)) => left.cmp(&right),
        _ => left.cmp(right),
    }
}

pub fn is_acceptable(candidate: &str, current: &str, include_beta: bool) -> bool {
    is_newer(candidate, current) && (include_beta || !is_prerelease(candidate))
}

pub fn default_include_beta(version: &str) -> bool {
    is_prerelease(version)
}

pub fn format_release(version: &Version) -> String {
    if version.build.is_empty() {
        version.to_string()
    } else {
        format!(
            "{}.{}.{}-{}+{}",
            version.major, version.minor, version.patch, version.pre, version.build
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn parses_tags_with_optional_prefix() {
        assert_eq!(parse("v0.1.0").expect("parse").to_string(), "0.1.0");
        assert_eq!(parse("V1.2.3").expect("parse").to_string(), "1.2.3");
        assert_eq!(
            parse(" 0.1.0-beta.8 ").expect("parse").to_string(),
            "0.1.0-beta.8"
        );
        assert!(matches!(parse("not-a-version"), Err(VersionError::Invalid(_))));
    }

    #[test]
    fn detects_beta_versions_like_legacy_default() {
        assert!(is_beta("0.1.0-beta.8"));
        assert!(is_beta("v1.0.0-rc.1"));
        assert!(is_beta("2.0.0-alpha"));
        assert!(!is_beta("0.1.0"));
        assert!(default_include_beta("0.1.0-beta.8"));
        assert!(!default_include_beta("0.1.0"));
    }

    #[test]
    fn compares_versions_including_prereleases() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(is_newer("0.1.0-beta.9", "0.1.0-beta.8"));
        assert!(!is_newer("0.1.0-beta.8", "0.1.0"));
        assert_eq!(compare("0.1.0", "0.1.0-beta.8"), Ordering::Greater);
        assert_eq!(compare("1.0.0", "v1.0.0"), Ordering::Equal);
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert!(!is_newer("1.0.0", "garbage"));
    }

    #[test]
    fn stable_channel_ignores_prereleases() {
        assert!(!is_acceptable("0.2.0-beta.1", "0.1.0", false));
        assert!(is_acceptable("0.2.0-beta.1", "0.1.0", true));
        assert!(is_acceptable("0.2.0", "0.1.0", false));
        assert!(!is_acceptable("0.1.0", "0.1.0", true));
        assert!(!is_acceptable("0.0.9", "0.1.0", true));
    }

    #[test]
    fn prerelease_detection_uses_semver_when_possible() {
        assert!(is_prerelease("1.0.0-beta.1"));
        assert!(!is_prerelease("1.0.0"));
        assert!(is_prerelease("garbage-beta"));
    }

    #[test]
    fn current_package_version_parses_and_roundtrips() {
        let raw = env!("CARGO_PKG_VERSION");
        let version = parse(raw).expect("cargo version");
        assert_eq!(version.to_string(), raw);
        assert_eq!(default_include_beta(raw), is_prerelease(raw));
    }

    #[test]
    fn formats_release_with_build_metadata() {
        let version = Version::parse("1.2.3-beta.1+sha.abc").expect("version");
        assert_eq!(format_release(&version), "1.2.3-beta.1+sha.abc");
        let plain = Version::parse("1.2.3").expect("version");
        assert_eq!(format_release(&plain), "1.2.3");
    }
}
