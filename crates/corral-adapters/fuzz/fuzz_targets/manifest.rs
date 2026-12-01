//! FZ-01: any bytes as a `corral-agent.toml` (M5 item 5). `check_any` panics if the reader
//! breaks a promise; libFuzzer reports that, and any other panic or hang, as a crash.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        corral_adapters::manifest::check_any(text);
    }
});
