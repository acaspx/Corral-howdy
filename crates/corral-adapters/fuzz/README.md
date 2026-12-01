# FZ-01: fuzzing the manifest reader

`corral_adapters::manifest::check_any` reads its input as a `corral-agent.toml` and panics if
the reader breaks one of its promises (see its doc comment). This crate runs it under
libFuzzer. It's its own workspace, so the main build never touches it.

Needs nightly Rust and `cargo-fuzz` (`cargo install cargo-fuzz`). From this folder:

```
cargo +nightly fuzz run manifest corpus/manifest seeds/manifest -- -max_total_time=3600
```

That's M5's exit run: an hour with no crash. New inputs libFuzzer finds go to `corpus/` (not
committed). A crash leaves its input in `artifacts/manifest/`; add it to
`tests/manifest_fuzz.rs` or `tests/manifest.rs` as a test before fixing it.

The same checks run on stable in CI on every push, over the seeds and 20,000 deterministic
mutations (`tests/manifest_fuzz.rs`).
