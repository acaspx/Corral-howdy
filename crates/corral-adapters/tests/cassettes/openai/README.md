# OpenAI API cassettes

Hand-written exchanges with OpenAI's Responses API on an API key (`POST https://api.openai.com/v1/responses`),
replayed by `CassetteTransport` so tests never call the network (AGENTS.md rule 7). They follow OpenAI's
Responses event format. OpenAI reports usage as tokens with no billed cost, so these carry none. The ChatGPT
plan's exchanges are in `../openai-plan/`.

Request headers are never stored, so a key can't end up here.

`recorded/` holds real exchanges captured on a Mac with `cargo run -p corral-adapters --example record -- openai`,
checked by `tests/recorded.rs`.
