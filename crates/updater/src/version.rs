use std::fmt;

/// A CI build: `v<major>.<minor>.<patch>-build.<N>`. Ordered by semver, then build number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReleaseVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub build: u64,
}

impl ReleaseVersion {
    /// Parse a release tag such as `v0.1.0-build.12`.
    pub fn parse_tag(tag: &str) -> Option<Self> {
        let rest = tag.trim().strip_prefix('v')?;
        let (semver, build) = rest.split_once("-build.")?;
        Self::from_parts(semver, build)
    }

    /// From `CARGO_PKG_VERSION` and the CI-provided `BOOKIFY_BUILD`.
    pub fn from_parts(semver: &str, build: &str) -> Option<Self> {
        let mut it = semver.split('.').map(|p| p.parse::<u64>());
        let (major, minor, patch) = (it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?);
        if it.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            build: build.trim().parse().ok()?,
        })
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "v{}.{}.{}-build.{}",
            self.major, self.minor, self.patch, self.build
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_orders() {
        let a = ReleaseVersion::parse_tag("v0.1.0-build.9").unwrap();
        let b = ReleaseVersion::parse_tag("v0.1.0-build.10").unwrap();
        let c = ReleaseVersion::parse_tag("v0.2.0-build.1").unwrap();
        assert!(a < b && b < c);
        assert_eq!(b.to_string(), "v0.1.0-build.10");
        assert_eq!(ReleaseVersion::from_parts("0.1.0", "10"), Some(b));
    }

    #[test]
    fn rejects_other_tags() {
        for t in [
            "0.1.0-build.1",
            "v0.1-build.1",
            "v0.1.0",
            "v0.1.0-build.x",
            "v0.1.0.1-build.2",
        ] {
            assert_eq!(ReleaseVersion::parse_tag(t), None, "{t}");
        }
    }
}
