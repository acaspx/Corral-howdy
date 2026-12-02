# Meta Model API cassettes

Hand-written exchanges with the Meta Model API's Responses endpoint (`POST https://api.meta.ai/v1/responses`),
replayed by `CassetteTransport` so tests never call the network (AGENTS.md rule 7). They follow Meta's docs
for the Responses API and the OpenAI Responses event format. Meta reports usage as tokens only, with no billed
cost, so these carry none.

Request headers are never stored, so a key can't end up here. No exchange has been recorded from the live API
yet: a live run with a real key is still to do.
