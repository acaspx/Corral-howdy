# Corral's OAuth client metadata

`client.json` is Corral's Client ID Metadata Document (ADR-019). Servers that support such
documents fetch it to learn who Corral is before showing their consent page.

- **Where:** it must be served at exactly the address in its `client_id`,
  `https://studioacas.com/corral/oauth/client.json`, as `application/json`, over HTTPS. That
  address is `CLIENT_ID_METADATA` in `crates/corral-tools/src/mcp/oauth/flow.rs`; change both
  together.
- **Redirect:** Corral listens on `127.0.0.1` on a port chosen for each sign-in. OAuth 2.1 and
  RFC 8252 §7.3 have authorization servers allow any port for a loopback redirect, so the
  document lists the address without one.
- **No secret:** Corral is a public client (`token_endpoint_auth_method: none`) and always uses
  PKCE.
