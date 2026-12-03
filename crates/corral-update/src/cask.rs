//! Corral's Homebrew cask (M8 item 3; decided 2026-12-03, docs/08-releasing.md). It lives in its
//! own tap, `acaspx/homebrew-corral`, so `brew install --cask acaspx/corral/corral` installs the
//! notarized disk image. Publishing a release rewrites it (`corral-cask`); betas never go in it.
//! Corral updates itself after that, so the cask says `auto_updates` and Homebrew leaves it be.

use crate::{UpdateError, parse_version};
use semver::Version;

/// The cask for a release: its version (a tag's `v` is dropped) and the disk image's SHA-256.
///
/// # Errors
/// A version that isn't one, a beta or a build ([`UpdateError::NotARelease`]), or a checksum that
/// isn't 64 lowercase hex digits.
pub fn cask(version: &str, sha256: &str) -> Result<String, UpdateError> {
    let version = release(version)?;
    let sha256 = checksum(sha256)?;
    Ok(format!(
        r#"# Written by Corral's publish-updates workflow (github.com/acaspx/Corral-howdy) each
# time a release is published. Edits here are replaced at the next release.
cask "corral" do
  version "{version}"
  sha256 "{sha256}"

  url "https://github.com/acaspx/Corral-howdy/releases/download/v#{{version}}/Corral-#{{version}}-macos-arm64.dmg"
  name "Corral"
  desc "Desktop harness to deploy and supervise AI agents"
  homepage "https://github.com/acaspx/Corral-howdy"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: ">= :tahoe"

  app "Corral.app"

  zap trash: [
    "~/Library/Application Support/com.studioacas.corral",
    "~/Library/Caches/com.studioacas.corral",
    "~/Library/HTTPStorages/com.studioacas.corral",
    "~/Library/Logs/com.studioacas.corral",
    "~/Library/Preferences/com.studioacas.corral.plist",
    "~/Library/Saved Application State/com.studioacas.corral.savedState",
    "~/Library/WebKit/com.studioacas.corral",
  ]
end
"#
    ))
}

/// The version a cask names, from its `version "…"` line.
///
/// # Errors
/// No version line ([`UpdateError::Damaged`]), or one that isn't a version.
pub fn cask_version(text: &str) -> Result<Version, UpdateError> {
    let line = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("version "))
        .ok_or_else(|| UpdateError::Damaged("the cask has no version line".to_owned()))?;
    let quoted = line
        .trim()
        .strip_prefix('"')
        .and_then(|l| l.strip_suffix('"'))
        .ok_or_else(|| UpdateError::Version(line.trim().to_owned()))?;
    parse_version(quoted)
}

/// The cask after publishing this release, given the cask as it stands (none the first time):
/// the same version replaces it, a newer one follows it, an older one is refused.
///
/// # Errors
/// As [`cask`]; a damaged current cask; or a release older than it ([`UpdateError::Older`]).
pub fn next_cask(
    version: &str,
    sha256: &str,
    current: Option<&str>,
) -> Result<String, UpdateError> {
    let published = release(version)?;
    if let Some(current) = current {
        let now = cask_version(current)?;
        if published < now {
            return Err(UpdateError::Older {
                published: published.to_string(),
                current: now.to_string(),
            });
        }
    }
    cask(version, sha256)
}

/// A release's version: no pre-release part and no build part.
fn release(version: &str) -> Result<Version, UpdateError> {
    let parsed = parse_version(version)?;
    if !parsed.pre.is_empty() || !parsed.build.is_empty() {
        return Err(UpdateError::NotARelease(version.to_owned()));
    }
    Ok(parsed)
}

fn checksum(sha256: &str) -> Result<&str, UpdateError> {
    let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
    if sha256.len() == 64 && sha256.chars().all(hex) {
        Ok(sha256)
    } else {
        Err(UpdateError::Checksum(sha256.to_owned()))
    }
}
