//! FZ-02: any bytes as sandbox operations (security model T8). `check_paths` panics if the
//! sandbox reads or changes anything outside its folders; libFuzzer reports that, and any other
//! panic or hang, as a crash.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    corral_tools::fuzz::check_paths(data);
});
