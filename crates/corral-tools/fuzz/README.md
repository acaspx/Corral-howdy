# FZ-02: fuzzing the file sandbox

`corral_tools::fuzz::check_paths` reads its input as lines, each a read, write or delete (the
line's first byte) and a path (the rest). It runs each through the file sandbox in a folder tree
with every door out a sandbox has had to close: a relative link out, absolute links in and out,
a link to itself, a hard link to a file outside, names that differ only in case or accents, a
second root, and a folder beside the roots holding secrets. In a path, `@root`, `@given`,
`@root2`, `@out` and `@base` stand for those folders by name, so the fuzzer can build absolute
paths to them. It panics if the sandbox panics, reads anything from outside its folders, or
changes anything outside them. This crate runs it under libFuzzer. It's its own workspace, so the
main build never touches it.

Needs nightly Rust and `cargo-fuzz` (`cargo install cargo-fuzz`). From this folder:

```
cargo +nightly fuzz run paths corpus/paths seeds/paths -- -max_total_time=3600
```

An hour with no crash is the bar, as for FZ-01. New inputs libFuzzer finds go to `corpus/` (not
committed). A crash leaves its input in `artifacts/paths/`; add it to `tests/fs_fuzz.rs` as a
test before fixing it. A fix to the sandbox itself (`src/fs`) is a protected path and needs the
owner's review.

The same checks run on stable in CI on every push, over 20,000 deterministic paths
(`tests/fs_fuzz.rs`).
