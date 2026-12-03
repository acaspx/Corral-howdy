//! Corral's updates (M8 item 2; decided 2026-12-03, docs/08-releasing.md).
//!
//! Corral checks on launch and once a day, asks before installing, and never restarts while an
//! agent is working. It reads GitHub Releases first, then studioacas.com/corral/updates. A stable
//! release goes to everyone; a beta (`0.2.0-beta.1`) only to those who turned on beta updates,
//! whose feed also carries any newer stable release.
//!
//! The feeds are Tauri's static update manifests (`stable.json`, `beta.json`). Each names one
//! version and the signed archive for this Mac; Tauri's updater checks the archive against the
//! public key built into the app before installing it. This crate decides what a published
//! release puts in each feed, where the app looks, and when it checks or may restart. The
//! release workflow runs `corral-update-feeds` to write the feeds.

use semver::Version;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

pub mod cask;

/// Where GitHub serves the feeds: the assets of a release tagged `updates`.
pub const GITHUB_FEED: &str = "https://github.com/acaspx/Corral-howdy/releases/download/updates";
/// Where the owner's website serves them, if GitHub can't be reached.
pub const WEBSITE_FEED: &str = "https://studioacas.com/corral/updates";
/// The one platform Corral ships for: macOS on Apple silicon.
pub const PLATFORM: &str = "darwin-aarch64";
/// How often Corral checks while it's running.
pub const CHECK_EVERY_MS: u64 = 24 * 60 * 60 * 1000;

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    /// A version that isn't `MAJOR.MINOR.PATCH[-pre]`.
    #[error("{0} isn't a version like 0.2.0 or 0.2.0-beta.1")]
    Version(String),
    /// A release older than the one already in its channel's feed.
    #[error("{published} is older than {current}, already in its feed")]
    Older {
        /// The release being published.
        published: String,
        /// The one in the feed.
        current: String,
    },
    /// A manifest with no archive for this Mac.
    #[error("the manifest for {0} has no {PLATFORM} archive")]
    NoArchive(String),
    /// A beta or a build, where only a release goes (the Homebrew cask).
    #[error("{0} is a beta or a build; only a release like 0.2.0 goes in the Homebrew cask")]
    NotARelease(String),
    /// A SHA-256 that isn't 64 lowercase hex digits.
    #[error("{0:?} isn't a SHA-256 checksum")]
    Checksum(String),
    /// A file that should have said its version and didn't.
    #[error("{0}")]
    Damaged(String),
}

/// A version, with or without a leading `v`.
pub fn parse_version(text: &str) -> Result<Version, UpdateError> {
    Version::parse(text.strip_prefix('v').unwrap_or(text))
        .map_err(|_| UpdateError::Version(text.to_owned()))
}

/// An update channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Releases only.
    Stable,
    /// Betas and releases, whichever is newer.
    Beta,
}

impl Channel {
    /// A version's channel: a pre-release is a beta.
    pub fn of(version: &Version) -> Self {
        if version.pre.is_empty() {
            Self::Stable
        } else {
            Self::Beta
        }
    }

    /// Its feed's name: `stable` or `beta`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }

    /// Where the app looks, in order: GitHub, then the website.
    pub fn endpoints(self) -> [String; 2] {
        [
            format!("{GITHUB_FEED}/{}.json", self.id()),
            format!("{WEBSITE_FEED}/{}.json", self.id()),
        ]
    }
}

/// The user's update settings, saved in Corral's folder as `updates.json`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSettings {
    /// Get beta updates.
    #[serde(default)]
    pub beta: bool,
}

impl UpdateSettings {
    /// The channel these settings follow.
    pub fn channel(self) -> Channel {
        if self.beta {
            Channel::Beta
        } else {
            Channel::Stable
        }
    }
}

/// The archive for one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archive {
    /// Its updater signature (the `.sig` file's text).
    pub signature: String,
    /// Where it's downloaded from.
    pub url: String,
}

/// One feed: Tauri's static update manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The version it offers.
    pub version: String,
    /// What changed, shown before installing.
    pub notes: String,
    /// When it was published (RFC 3339).
    pub pub_date: String,
    /// The archive for each platform; Corral has one.
    pub platforms: BTreeMap<String, Archive>,
}

impl Manifest {
    /// A manifest offering `version`'s archive for this Mac.
    pub fn new(version: &str, notes: &str, pub_date: &str, signature: &str, url: &str) -> Self {
        Self {
            version: version.trim_start_matches('v').to_owned(),
            notes: notes.to_owned(),
            pub_date: pub_date.to_owned(),
            platforms: BTreeMap::from([(
                PLATFORM.to_owned(),
                Archive {
                    signature: signature.to_owned(),
                    url: url.to_owned(),
                },
            )]),
        }
    }

    fn parsed(&self) -> Result<Version, UpdateError> {
        parse_version(&self.version)
    }

    /// The same manifest with the archive downloaded from the website instead: the same file
    /// name, under [`WEBSITE_FEED`].
    pub fn on_website(&self) -> Result<Self, UpdateError> {
        let mut site = self.clone();
        let archive = site
            .platforms
            .get_mut(PLATFORM)
            .ok_or_else(|| UpdateError::NoArchive(self.version.clone()))?;
        let file = archive
            .url
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        archive.url = format!("{WEBSITE_FEED}/{file}");
        Ok(site)
    }
}

/// Both feeds as they stand.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feeds {
    /// `stable.json`, if there's been a release.
    pub stable: Option<Manifest>,
    /// `beta.json`, if there's been a release or a beta.
    pub beta: Option<Manifest>,
}

/// The newer of `current` and `published`; `published` when they're the same version, so a
/// release can be published again with better notes.
fn newer(current: Option<Manifest>, published: &Manifest) -> Result<Manifest, UpdateError> {
    let Some(current) = current else {
        return Ok(published.clone());
    };
    Ok(
        match published.parsed()?.cmp_precedence(&current.parsed()?) {
            Ordering::Less => current,
            Ordering::Equal | Ordering::Greater => published.clone(),
        },
    )
}

/// The feeds after `published` goes out. A release goes to the stable feed and, if it's newer,
/// the beta feed; a beta only to the beta feed. One older than what's already in its own
/// channel's feed is refused, so a mistaken tag can't take anyone back.
pub fn publish(published: Manifest, current: Feeds) -> Result<Feeds, UpdateError> {
    let version = published.parsed()?;
    if !published.platforms.contains_key(PLATFORM) {
        return Err(UpdateError::NoArchive(published.version));
    }
    let own = match Channel::of(&version) {
        Channel::Stable => &current.stable,
        Channel::Beta => &current.beta,
    };
    if let Some(own) = own
        && version.cmp_precedence(&own.parsed()?) == Ordering::Less
    {
        return Err(UpdateError::Older {
            published: published.version,
            current: own.version.clone(),
        });
    }
    Ok(match Channel::of(&version) {
        Channel::Stable => Feeds {
            stable: Some(published.clone()),
            beta: Some(newer(current.beta, &published)?),
        },
        Channel::Beta => Feeds {
            stable: current.stable,
            beta: Some(published),
        },
    })
}

/// Whether a check is due: never checked, a day since the last, or the clock went back.
pub fn due(last_checked_ms: Option<u64>, now_ms: u64) -> bool {
    match last_checked_ms {
        None => true,
        Some(last) => now_ms < last || now_ms - last >= CHECK_EVERY_MS,
    }
}

/// Whether Corral may restart to finish an update: only with no agent working.
pub fn may_restart(working: usize) -> bool {
    working == 0
}
