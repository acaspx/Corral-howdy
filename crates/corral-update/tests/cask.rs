//! TP-BREW-01..03: Corral's Homebrew cask (M8 item 3; decided 2026-12-03, docs/08-releasing.md).
//! It lives in its own tap, acaspx/homebrew-corral, and publishing a release rewrites it:
//! `brew install --cask acaspx/corral/corral`. Only releases go in it, never betas; Corral updates
//! itself after that, so the cask says `auto_updates`.

use corral_update::cask::{cask, cask_version, next_cask};
use corral_update::{UpdateError, parse_version};

const SUM: &str = "4f6b0c7d9e1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4"; // gitleaks:allow

#[test]
fn tp_brew_01_the_cask_installs_the_notarized_disk_image() {
    let text = cask("0.2.0", SUM).expect("cask");
    for line in [
        "cask \"corral\" do",
        "  version \"0.2.0\"",
        &format!("  sha256 \"{SUM}\""),
        "  url \"https://github.com/acaspx/Corral-howdy/releases/download/v#{version}/Corral-#{version}-macos-arm64.dmg\"",
        "  name \"Corral\"",
        "  homepage \"https://github.com/acaspx/Corral-howdy\"",
        "  depends_on arch: :arm64",
        "  depends_on macos: \">= :tahoe\"",
        "  auto_updates true",
        "  app \"Corral.app\"",
        "    \"~/Library/Application Support/com.studioacas.corral\",",
        "end",
    ] {
        assert!(
            text.lines().any(|l| l == line),
            "no line {line:?} in\n{text}"
        );
    }
    // Homebrew's rule: a description doesn't start with an article or name the app.
    let desc = text
        .lines()
        .find(|l| l.starts_with("  desc "))
        .expect("desc");
    assert!(
        !desc.contains("Corral") && !desc.starts_with("  desc \"A"),
        "{desc}"
    );
    assert!(desc.len() < 90, "{desc}");
    assert_eq!(cask_version(&text), Ok(parse_version("0.2.0").expect("v")));
}

#[test]
fn tp_brew_02_only_a_release_with_a_real_checksum_goes_in() {
    assert!(matches!(
        cask("0.2.0-beta.1", SUM),
        Err(UpdateError::NotARelease(_))
    ));
    assert!(matches!(
        cask("0.2.0+build.5", SUM),
        Err(UpdateError::NotARelease(_))
    ));
    assert!(matches!(
        cask("0.2.0\"; system \"x", SUM),
        Err(UpdateError::Version(_))
    ));
    for bad in [
        "",
        "abc",
        &SUM[..63],
        &SUM.to_uppercase(),
        &format!("{SUM}0"),
        &format!("{}\"", &SUM[..63]),
    ] {
        assert!(
            matches!(cask("0.2.0", bad), Err(UpdateError::Checksum(_))),
            "{bad:?}"
        );
    }
    // A leading v is the tag's, not the version's.
    assert!(
        cask("v0.2.0", SUM)
            .expect("cask")
            .contains("  version \"0.2.0\"\n")
    );
}

#[test]
fn tp_brew_03_the_cask_never_goes_back_a_version() {
    let now = cask("0.3.0", SUM).expect("cask");
    assert_eq!(next_cask("0.2.0", SUM, None), cask("0.2.0", SUM));
    assert!(matches!(
        next_cask("0.2.0", SUM, Some(&now)),
        Err(UpdateError::Older { .. })
    ));
    assert_eq!(next_cask("0.3.0", SUM, Some(&now)), cask("0.3.0", SUM));
    assert_eq!(next_cask("0.4.0", SUM, Some(&now)), cask("0.4.0", SUM));
    // A cask with no version line is damaged, not a first release.
    assert!(matches!(
        next_cask("0.4.0", SUM, Some("cask \"corral\" do\nend\n")),
        Err(UpdateError::Damaged(_))
    ));
    assert!(matches!(
        cask_version("  version \"nope\"\n"),
        Err(UpdateError::Version(_))
    ));
}
