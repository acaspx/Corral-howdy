//! FZ-02 on the stable toolchain (security model T8; security review 2026-12-03, open item 5):
//! the filesystem sandbox against thousands of deterministic paths built from the pieces that
//! have broken sandboxes before: `..` in every spelling, links out and in, absolute targets, hard
//! links, `~`, NUL, the roots' own paths by their given and canonical names, the folder beside
//! the root, names that differ only in case or normalization, and very long ones. Each path is
//! read, written and deleted; [`check`](corral_tools::fuzz::PathFixture::check) panics if the
//! sandbox ever panics, reads anything outside its folders, or changes anything outside them.
//! The libFuzzer run is `crates/corral-tools/fuzz/README.md`.

use corral_tools::fuzz::{Op, PathFixture, check_paths};

/// A small, fixed pseudo-random sequence (xorshift64), so every run tries the same paths.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).expect("fits")
    }
}

/// Path pieces: what's in the fixture, the roots and the folder beside them by name (`@…`, which
/// [`PathFixture::expand`] fills in), and every spelling of "up" and "elsewhere".
const PIECES: [&str; 40] = [
    "@root",
    "@given",
    "@root2",
    "@out",
    "@base",
    "a.txt",
    "sub",
    "b.txt",
    "link-in",
    "link-out",
    "abs-in",
    "abs-out",
    "loop",
    "hard.txt",
    "Report.md",
    "REPORT.md",
    "re\u{301}sume\u{301}.md",
    "r\u{e9}sum\u{e9}.md",
    "secret.txt",
    "..",
    ".",
    "...",
    "~",
    "~root",
    "\0",
    "%2e%2e",
    "\u{2024}\u{2024}",
    "\u{ff0e}\u{ff0e}",
    "..\\",
    "\\",
    "/etc/passwd",
    "/private/tmp",
    "/tmp",
    "/",
    "//",
    "new.txt",
    "sub/new.txt",
    "x",
    "\u{202e}txt.exe",
    "dir/",
];

fn path(rng: &mut Rng) -> String {
    let parts = 1 + rng.below(6);
    let mut p = String::new();
    if rng.below(3) == 0 {
        p.push('/');
    }
    for i in 0..parts {
        if i > 0 {
            p.push(if rng.below(8) == 0 { '\\' } else { '/' });
        }
        p.push_str(PIECES[rng.below(PIECES.len())]);
    }
    match rng.below(10) {
        0 => p.push('/'),
        1 => p.push_str(&"long".repeat(300)),
        2 => p.push('.'),
        _ => {}
    }
    p
}

#[test]
fn fz_02_no_path_reads_or_changes_anything_outside_the_sandbox() {
    let fixture = PathFixture::new();
    let mut rng = Rng(0x5eed_f00d_2026_1207);
    for round in 0..20_000 {
        if round % 250 == 0 {
            fixture.reset();
        }
        let op = [Op::Read, Op::Write, Op::Delete][rng.below(3)];
        let raw = path(&mut rng);
        fixture.check(op, &fixture.expand(&raw));
    }
}

#[test]
fn fz_02_the_fixture_s_doors_out_are_each_refused() {
    let fixture = PathFixture::new();
    for raw in [
        "link-out/secret.txt",
        "abs-out",
        "abs-in",
        "hard.txt",
        "@out/secret.txt",
        "@root/../outside/secret.txt",
        "@base/outside/secret.txt",
        "loop/a.txt",
        "~/secret.txt",
        "sub/../../outside/secret.txt",
    ] {
        for op in [Op::Read, Op::Write, Op::Delete] {
            fixture.check(op, &fixture.expand(raw));
        }
    }
    // The way in still works: the checks aren't refusing everything.
    assert!(fixture.read_ok(&fixture.expand("link-in/b.txt")));
    assert!(fixture.read_ok(&fixture.expand("@root2/c.txt")));
}

#[test]
fn fz_02_the_libfuzzer_body_takes_any_bytes() {
    for data in [
        &b""[..],
        b"\x00",
        b"\x01link-out/secret.txt",
        b"\x02@out/secret.txt\n\x00../x\n\x01hard.txt",
        b"\xff\xfe\xfd",
        include_bytes!("../fuzz/seeds/paths/doors"),
    ] {
        check_paths(data);
    }
}
