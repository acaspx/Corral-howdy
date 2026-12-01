# ADR-019: Signing in to remote MCP servers with OAuth

Status: **Proposed** 2026-11-30 (owner's choices); accepted when the owner merges it.

## Context
Corral reaches remote MCP servers over streamable HTTP with a token the user pastes (TP-MCP-56..58,
70..78). Many servers want a sign-in instead: the MCP authorization spec is OAuth 2.1, with the
server pointing to its authorization server through Protected Resource Metadata (RFC 9728), that
server describing itself (RFC 8414 or OpenID Connect Discovery), PKCE, a `resource` parameter
naming the MCP server (RFC 8707) and the issuer checked on the way back (RFC 9207). For a client
to identify itself, the current spec prefers a Client ID Metadata Document (an HTTPS address
serving a JSON file about the client) and keeps Dynamic Client Registration (RFC 7591) as a
deprecated fallback.

## Decision
- **Client ID.** Corral's client ID is the HTTPS address of its Client ID Metadata Document, a
  JSON file the owner hosts on a site he controls (proposed:
  `https://studioacas.com/corral/oauth/client.json`; a constant, changed in one place). It names
  Corral, lists its loopback redirect addresses and asks for no client secret
  (`token_endpoint_auth_method: none`). Where the authorization server doesn't support such
  documents, Corral registers dynamically as a native app, and keeps that registration per issuer.
- **Redirect.** A loopback address, `http://127.0.0.1:<port>/callback`, on a port chosen for one
  sign-in and closed after it (RFC 8252). The browser is the user's default browser.
- **The flow, client side.** Corral follows the spec's MUSTs: Protected Resource Metadata from the
  401's `WWW-Authenticate` header, else the well-known addresses in order; the resource it names
  must cover the server's address; authorization server metadata from the well-known addresses
  in order, used only when its `issuer` is exactly the issuer asked for; no sign-in without PKCE
  `S256` in that metadata; `state` and the recorded issuer checked on the way back; the
  `resource` parameter in both the authorization and token requests; the scopes the 401 names,
  else the server's `scopes_supported`. Every endpoint is HTTPS (plain HTTP only when the MCP
  server itself is on this Mac). Redirects aren't followed, answers are bounded, and nothing a
  server sends, nor any token, is put in an error or a log.
- **Tokens.** The access token, the refresh token and the dynamic registration, if any, go to the
  Keychain only, per agent, server and issuer. A refresh replaces both tokens (servers rotate
  refresh tokens for public clients). Signing out deletes them.
- **What the user sees.** A remote server that wants a sign-in says so, with a Sign in button;
  signing in opens the browser. Each sign-in is the user's act, never started by an agent.

## Consequences
- The owner hosts one small JSON file. If it's missing or wrong, servers that use metadata
  documents refuse Corral's sign-in; ones that register dynamically still work.
- A server's sign-in grants that server's tools; what each tool may do is still the policy's
  (`mcp.call`, a rule per tool), and its output still taints the run unless trusted.

## Rejected
- **A `corral://` link back.** Another app can claim the same scheme.
- **Dynamic registration only.** Deprecated in the spec, and servers that only take metadata
  documents wouldn't work.
- **Pasting a client ID per server.** Most work for the user; kept possible for later.

## Sources
- MCP authorization: https://modelcontextprotocol.io/specification/latest/basic/authorization
- MCP client registration: https://modelcontextprotocol.io/specification/latest/basic/authorization/client-registration
- MCP authorization server discovery: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/authorization-server-discovery
- MCP authorization security considerations: https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization/security-considerations
