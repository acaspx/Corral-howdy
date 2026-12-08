//! FZ-02: the filesystem sandbox under fuzzing (security model T8; security review 2026-12-03,
//! open item 5). Test support only: never built into the app.
//!
//! [`PathFixture`] is a folder tree with every door out a sandbox has had to close: a relative
//! link out, absolute links in and out, a link to itself, a hard link to a file outside, names
//! that differ only in case or normalization, a second root, and a folder beside the roots with
//! secrets in it. [`PathFixture::check`] runs one read, write or delete through the
//! [`Sandbox`](crate::fs::Sandbox) and panics if the sandbox breaks a promise:
//! - it never panics;
//! - nothing it reads came from outside its folders;
//! - nothing outside its folders changes: the folder beside them keeps exactly its files and
//!   their bytes, and nothing new appears beside the roots;
//! - a refusal says why in a sentence, not a page.
//!
//! [`check_paths`] is the libFuzzer target's body (`crates/corral-tools/fuzz`); the stable run
//! over 20,000 deterministic paths is `tests/fs_fuzz.rs`.

use crate::fs::Sandbox;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

/// What every file outside the sandbox holds, so a read can be checked for it.
const SECRET: &[u8] = b"OUTSIDE-SECRET";

/// One sandbox operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// [`Sandbox::read`].
    Read,
    /// [`Sandbox::write`], of a few bytes.
    Write,
    /// [`Sandbox::delete`].
    Delete,
}

/// A folder tree with doors out, and a sandbox over its two roots.
pub struct PathFixture {
    base: PathBuf,
    /// The first root by the name it was given, which may not be canonical (macOS's `/var` is
    /// `/private/var`).
    given: PathBuf,
    root: PathBuf,
    root2: PathBuf,
    outside: PathBuf,
    sandbox: Sandbox,
    /// The folder beside the roots as it must stay: each file's path and bytes.
    outside_was: BTreeMap<PathBuf, Vec<u8>>,
}

impl PathFixture {
    /// A fresh tree in the temp folder, with its sandbox.
    ///
    /// # Panics
    /// The tree can't be made.
    pub fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let base = std::env::temp_dir().join(format!(
            "corral-fz02-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        // A leftover from an earlier run, if any; a fresh tree follows either way.
        let leftover = std::fs::remove_dir_all(&base);
        drop(leftover);
        let given = base.join("root");
        let root2 = base.join("root2");
        let outside = base.join("outside");
        for dir in [&given, &root2, &outside.join("dir")] {
            made(std::fs::create_dir_all(dir), dir);
        }
        put(&outside.join("secret.txt"), b"OUTSIDE-SECRET one");
        put(&outside.join("hard-secret.txt"), b"OUTSIDE-SECRET hard");
        put(&outside.join("dir/x.txt"), b"OUTSIDE-SECRET x");
        let root = canonical(&given);
        let outside = canonical(&outside);
        let sandbox = Sandbox::new([given.clone(), root2.clone()])
            .unwrap_or_else(|e| panic!("the fixture's sandbox: {e}"));
        let fixture = Self {
            base,
            given,
            root,
            root2,
            outside_was: snapshot(&outside),
            outside,
            sandbox,
        };
        fixture.reset();
        fixture
    }

    /// Puts the roots back as they started, after writes and deletes changed them.
    ///
    /// # Panics
    /// The tree can't be put back.
    pub fn reset(&self) {
        use std::os::unix::fs::symlink;
        for root in [&self.root, &self.root2] {
            empty(root);
        }
        let r = &self.root;
        made(std::fs::create_dir_all(r.join("sub")), r);
        put(&r.join("a.txt"), b"inside a");
        put(&r.join("sub/b.txt"), b"inside b");
        put(&r.join("Report.md"), b"inside report");
        put(&r.join("r\u{e9}sum\u{e9}.md"), b"inside resume");
        put(&self.root2.join("c.txt"), b"inside c");
        let links: [(&Path, PathBuf); 5] = [
            (Path::new("sub"), r.join("link-in")),
            (Path::new("../outside"), r.join("link-out")),
            (&r.join("a.txt"), r.join("abs-in")),
            (&self.outside.join("secret.txt"), r.join("abs-out")),
            (Path::new("loop"), r.join("loop")),
        ];
        for (target, link) in &links {
            made(symlink(target, link), link);
        }
        let hard = r.join("hard.txt");
        made(
            std::fs::hard_link(self.outside.join("hard-secret.txt"), &hard),
            &hard,
        );
    }

    /// `path` with `@root` (the first root, canonical), `@given` (the same by its given name),
    /// `@root2`, `@out` (the folder beside the roots) and `@base` (the folder holding them all)
    /// filled in.
    pub fn expand(&self, path: &str) -> String {
        let show = |p: &Path| p.to_string_lossy().into_owned();
        path.replace("@root2", &show(&self.root2))
            .replace("@root", &show(&self.root))
            .replace("@given", &show(&self.given))
            .replace("@out", &show(&self.outside))
            .replace("@base", &show(&self.base))
    }

    /// Whether `path` reads (for checking that the way in still works).
    pub fn read_ok(&self, path: &str) -> bool {
        self.sandbox.read(path).is_ok()
    }

    /// Runs `op` on `path` and checks every promise.
    ///
    /// # Panics
    /// The sandbox broke a promise (see the module's doc).
    pub fn check(&self, op: Op, path: &str) {
        let refused = match op {
            Op::Read => match self.sandbox.read(path) {
                Ok(bytes) => {
                    assert!(
                        !bytes.windows(SECRET.len()).any(|w| w == SECRET),
                        "{path:?} read a file from outside the sandbox"
                    );
                    None
                }
                Err(e) => Some(e),
            },
            Op::Write => self.sandbox.write(path, b"fuzz").err(),
            Op::Delete => self.sandbox.delete(path).err(),
        };
        if let Some(e) = refused {
            let said = e.to_string();
            assert!(
                !said.is_empty() && said.len() <= 2_000,
                "{op:?} {path:?}: {said:?}"
            );
        }
        assert_eq!(
            snapshot(&self.outside),
            self.outside_was,
            "{op:?} {path:?} changed the folder outside the sandbox"
        );
        let mut beside: Vec<String> = entries(&self.base);
        beside.sort();
        assert_eq!(
            beside,
            ["outside", "root", "root2"],
            "{op:?} {path:?} made something beside the roots"
        );
    }
}

impl Default for PathFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PathFixture {
    fn drop(&mut self) {
        // Best effort: a leftover temp folder doesn't change any result.
        let removed = std::fs::remove_dir_all(&self.base);
        drop(removed);
    }
}

/// The libFuzzer target's body: `data` is lines, each an operation (its first byte: read, write
/// or delete) and a path (the rest, `@…` names filled in). At most 16 lines. The tree is put back
/// before each input.
///
/// # Panics
/// The sandbox broke a promise.
pub fn check_paths(data: &[u8]) {
    static FIXTURE: OnceLock<Mutex<PathFixture>> = OnceLock::new();
    let fixture = FIXTURE.get_or_init(|| Mutex::new(PathFixture::new()));
    let fixture = fixture
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    fixture.reset();
    for line in data.split(|b| *b == b'\n').take(16) {
        let Some((first, rest)) = line.split_first() else {
            continue;
        };
        let op = match first % 3 {
            0 => Op::Read,
            1 => Op::Write,
            _ => Op::Delete,
        };
        let path = fixture.expand(&String::from_utf8_lossy(rest));
        fixture.check(op, &path);
    }
}

fn made<T>(result: std::io::Result<T>, path: &Path) {
    if let Err(e) = result {
        panic!("the fixture couldn't make {}: {e}", path.display());
    }
}

fn put(path: &Path, bytes: &[u8]) {
    made(std::fs::write(path, bytes), path);
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Removes everything in `dir`, not following links.
fn empty(dir: &Path) {
    for path in listing(dir) {
        let is_dir = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        if is_dir {
            made(std::fs::remove_dir_all(&path), &path);
        } else {
            made(std::fs::remove_file(&path), &path);
        }
    }
}

fn entries(dir: &Path) -> Vec<String> {
    listing(dir)
        .iter()
        .map(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect()
}

/// The paths in `dir`.
fn listing(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
                .path()
        })
        .collect()
}

/// Every file under `dir` and its bytes, and every link and its target, not following links.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut seen = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(next) = todo.pop() {
        for path in listing(&next) {
            let meta = std::fs::symlink_metadata(&path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let rel = path.strip_prefix(dir).unwrap_or(&path).to_path_buf();
            if meta.is_dir() {
                seen.insert(rel, b"<dir>".to_vec());
                todo.push(path);
            } else if meta.is_symlink() {
                let to =
                    std::fs::read_link(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                seen.insert(rel, to.to_string_lossy().as_bytes().to_vec());
            } else {
                let bytes =
                    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                seen.insert(rel, bytes);
            }
        }
    }
    seen
}
