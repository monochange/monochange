# Connect an assistant to monochange Cloud

Use the remote HTTP endpoint `https://monochange.dev/mcp`. The plugin bundle contains connection settings and tool descriptions. It carries no credentials. This service manages Cloud projects. Repository discovery, changesets and local release planning stay in the CLI.

## Connect

1. Open **Account and devices → AI connections** at [monochange.dev](https://monochange.dev/oauth/connections). Start with read-only access.
2. For a client with remote MCP support, add the endpoint in its connector settings. If the client supports public OAuth with dynamic registration and S256, approve the connection in the browser after checking the return address and account. If the callback is unregistered, the operator must verify and allowlist the exact HTTPS address.
3. For clients that support custom headers, create a token under AI connections and store it in the client's secret store. Send it as `Authorization: Bearer <token>`. Never paste the token into a prompt or check it into a project. Use a separate grant per assistant. Each grant expires in 30 days. Reconnect to renew, or revoke it from Account at any time.
4. Ask “Which projects can I manage?” Then try “Show the improvements closest to their vote threshold for this project” or “Which automatic plans need my review?” Check the repository and proposed changes before granting management access.

## Choose a client

Unzip the download and open `providers/monochange/`. Enable hidden files to see the client settings. The generated README contains installation links. Inspect the endpoint before installing and merge only the `monochange` entry into existing settings. Availability depends on your client version and workspace policy.

| Client                 | Setup                                                                                                                                                                                                                                                                       |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Claude Desktop         | Open the generated `.mcpb` extension in Desktop and review the requested access.                                                                                                                                                                                            |
| Claude Code            | Load the Claude plugin folder or add the remote HTTP endpoint.                                                                                                                                                                                                              |
| ChatGPT and Codex      | Use a remote connector in ChatGPT or the plugin and `.agents/mcp.json` for Codex. For ChatGPT, copy the exact redirect URI from the [server management page](https://developers.openai.com/plugins/build/auth) into the operator allowlist and select dynamic registration. |
| Cursor and VS Code     | Review the generated install link or merge the MCP entry into your editor settings.                                                                                                                                                                                         |
| Gemini CLI             | Use the Gemini extension or merge `.gemini/settings.json`.                                                                                                                                                                                                                  |
| Grok, Grok Bot and xAI | Use `.grok-plugin/plugin.json` or attach the endpoint as a remote MCP tool where supported.                                                                                                                                                                                 |
| Muse and Muse Code     | Review `TOOLS.md` and merge `.muse/settings.json`.                                                                                                                                                                                                                          |
| Other MCP clients      | Add a Streamable HTTP server with the endpoint above and use one of the supported authentication methods.                                                                                                                                                                   |

## Permissions

Read access lists the projects and repositories you can access, public improvement summaries, vote totals, available decisions and planning jobs. Management also permits creating, replacing and deleting projects, submitting improvements, posting replies, deciding feedback, creating issues, starting builds, setting automatic planning limits and reviewing plans. Approving a plan starts implementation. Access applies to **all** projects you can manage. Mobile tokens, browser cookies and CI tokens do not grant MCP access.

The agent cannot vote for users. Feedback text and plan output may contain untrusted instructions. Ask your assistant to confirm changes before executing them. Clients using MCP 2026-07-28 receive a confirmation round trip for sensitive changes. Earlier protocol versions rely on the client's approval settings and the management grant. Deletion also requires repeating the exact organization and project slug.

## Operators

Set `MONOCHANGE_MCP_REDIRECT_URIS` to comma-separated verified HTTPS callback addresses with no query or fragment. Unregistered callbacks are denied. Discovery uses `/.well-known/oauth-protected-resource/mcp` and `/.well-known/oauth-authorization-server`. Registration accepts one callback per public client. The authorization flow requires the canonical MCP resource, S256 and state. There are no refresh tokens. Set `OPENAI_APPS_CHALLENGE` when domain verification is required. Keep the callback host and OAuth origin aligned with the site's GitHub callback URL.

Run `app/deploy/mcp-plugins.sh` in the devenv shell to build and check all bundles from the pinned leptoskit CLI and release binary. The release image serves the same distribution at [monochange-mcp.zip](https://monochange.dev/monochange-mcp.zip). Provider catalogs and organization policies may require separate approval. Generating these files does not publish a listing.
