//! FZ-01 on the stable toolchain (M5 item 5; test plan §Fuzz): the manifest reader against the
//! seed manifests and thousands of deterministic mutations of them. `check_any` is the fuzz
//! target's body (`crates/corral-adapters/fuzz`): reading never panics, an error is short, and an
//! accepted manifest keeps every rule the reader promises (its policy under the ceilings, its
//! folders in ~/Corral, its icon inside its folder, its secrets Keychain references, its caps in
//! order, the same manifest read twice the same, and nothing wider than itself). The hour-long
//! libFuzzer run is `crates/corral-adapters/fuzz/README.md`.

use corral_adapters::manifest::check_any;

const SEEDS: [&str; 3] = [
    include_str!("../fuzz/seeds/manifest/scout.toml"),
    include_str!("../fuzz/seeds/manifest/plain.toml"),
    include_str!("../fuzz/seeds/manifest/defaults-profile.toml"),
];

/// A small, fixed pseudo-random sequence (xorshift64), so every run tries the same inputs.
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

/// Pieces a mutation splices in: keys, values and syntax a manifest might hold.
const PIECES: [&str; 24] = [
    "\n[policy]\nprofile = \"x\"\n",
    "\n[profiles.x]\n",
    "sandbox_roots = [\"~/Corral/../..\"]\n",
    "sandbox_roots = [\"~/Corral/A\", \"~/Corral/A\"]\n",
    "rules = [{ class = \"money.spend\", decision = \"allow\" }]\n",
    "rules = [{ class = \"write.local\", decision = \"allow\" }]\n",
    "mcp_tools = [{ tool = \"a/b\", decision = \"allow\" }]\n",
    "mcp_trusted = [\"a\"]\n",
    "\n[[mcp_servers]]\nname = \"a\"\ncommand = \"/bin/a\"\n",
    "secrets = { TOKEN = \"keychain:a\" }\n",
    "secrets = { TOKEN = \"literal\" }\n",
    "icon = \"a/../b.png\"\n",
    "icon = \"pic.svg\"\n",
    "provider_tools = [\"web_search\"]\n",
    "\n[budget]\nper_run_usd = 1e308\nmonthly_usd = 0.000001\n",
    "per_run_usd = nan\n",
    "persona = \"\u{202e}\u{0000}\"\n",
    "name = \"\u{0130}stanbul\"\n",
    "\"\"\"",
    "= = =",
    "[[",
    "\u{feff}",
    "\r\n",
    "model = \"a/b:c-d.e_f\"\n",
];

fn mutate(rng: &mut Rng, text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    for _ in 0..=rng.below(4) {
        match rng.below(5) {
            0 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes[at] = u8::try_from(rng.below(256)).expect("a byte");
            }
            1 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                let len = rng.below(16).min(bytes.len() - at);
                bytes.drain(at..at + len);
            }
            2 => {
                let at = rng.below(bytes.len() + 1);
                let piece = PIECES[rng.below(PIECES.len())].as_bytes();
                bytes.splice(at..at, piece.iter().copied());
            }
            3 => {
                let other = SEEDS[rng.below(SEEDS.len())].as_bytes();
                let from = rng.below(other.len());
                let len = rng.below(64).min(other.len() - from);
                let at = rng.below(bytes.len() + 1);
                bytes.splice(at..at, other[from..from + len].iter().copied());
            }
            _ => {
                let at = rng.below(bytes.len() + 1);
                bytes.truncate(at);
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn fz_01_the_seeds_are_accepted_and_keep_their_promises() {
    for seed in SEEDS {
        assert!(check_any(seed), "a seed is a good manifest:\n{seed}");
    }
}

#[test]
fn fz_01_mutated_manifests_never_break_the_reader_s_promises() {
    let mut rng = Rng(0x5eed_c0de_1234_u64);
    let mut accepted = 0;
    for _ in 0..20_000 {
        let seed = SEEDS[rng.below(SEEDS.len())];
        let text = mutate(&mut rng, seed);
        if check_any(&text) {
            accepted += 1;
        }
    }
    assert!(
        accepted > 100,
        "the mutations still reach accepted manifests ({accepted})"
    );
}
