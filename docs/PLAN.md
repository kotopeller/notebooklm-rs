# notebooklm-rs: plan and decisions

Goal: one MCP server for Google NotebookLM (personal account), written in Rust. The server does not open a browser window.
It needs no Playwright and no Python.

## Facts (2026-11-02)

- `google-notebooks1` is the AI Platform Notebooks API (Jupyter virtual machines). It is not NotebookLM. We do not use it.
- NotebookLM has no public API for personal accounts. All clients call the private `batchexecute` RPC with Google session cookies.
- The product host is now `notebook.google.com`. The old host `notebooklm.google.com` redirects to it.
  `reqwest` removes a manual `Cookie` header on a redirect to another host, so the client calls the new host directly.
- Google ends the cookie session on its own side. A change of language does not stop this.
  The Python setup lost its session about 2 hours after the sign-in.

## Sign-in design

- The server reads the cookies of a dedicated Brave profile named "Automation". The profile is in its own user-data folder:
  `%USERPROFILE%\.local\share\notebooklm-rs\brave-profile` on Windows (not `%LOCALAPPDATA%`: an MSIX host redirects it), `~/Library/Application Support/notebooklm-rs/brave-profile` on macOS.
  It is a separate browser instance, so your main Brave never locks it.
- Sign in once with the command in the README. Then close the window.
- `rookie-cookies` 0.6.0 reads the cookie file (`direct_path::extract_from_path`). Brave encrypts the cookies on Windows with an
  app-bound key (`v20`). `rookie-cookies` gets this key from a Brave process that it starts (policy `InjectionOnly`).
  Test result: 27 Google cookies were read while the main Brave was running.
- The server keeps its own cookie jar in `session.json` and checks it every 15 minutes. If the session fails, the server
  reads the Automation profile again. If that fails too, it tells the user how to sign in.
- Measured 2026-11-19: on Windows, Google binds the session to Brave (Device Bound Session Credentials). `__Secure-1PSIDRTS`
  lives 10 minutes, and `RotateCookies` from the server answers 200 but changes nothing, so a copied session ends after
  about 3 hours. When the profile cookies do not work, the server opens NotebookLM in a headless Brave on the Automation
  folder for 15 seconds. Brave renews the cookies. Then the server closes Brave with `Browser.close` (DevTools Protocol) and
  reads the profile again. A lock file (`browser.lock`) lets only one process do this at a time. If the user has the
  profile open, the server does not start Brave.
- The server never starts a visible browser window.
- We rejected these options:
  - Cloudflare Browser Run: the sign-in comes from a data center and the password goes to a third party.
  - The Enterprise API: it needs a Workspace licence.
  - Reading the main Brave while it runs: the cookie file is locked and the app-bound key blocks the read.

## Build

- Crates: `rmcp` (the official Rust MCP SDK), `tokio`, `reqwest` (rustls), `serde_json`, `rookie-cookies` (a copy in `vendor/`).
- The copy of `rookie-cookies` has no reader for Internet Explorer and Edge. The C code of that reader (`libesedb-sys`) does
  not build with MinGW, and the MSVC build tools on this PC are incomplete. Apply the same change again when you update the crate.
- Toolchain on Windows: `stable-x86_64-pc-windows-gnu`.
- The code also builds on Linux (checked in WSL, 19 tests pass). The macOS code path is the same as the Linux path and was not run.

## Milestones

1. DONE. Cookies of the Automation profile, homepage, `SNlM0e` token.
2. DONE. RPC client (`src/rpc.rs`). `notebook_list` returns the same 25 notebooks as the Python client.
3. DONE. 61 MCP tools (`src/tools.rs` and `src/tools/`). `tests/smoke.mjs` tests them on a real account.
4. PARTLY DONE. Sign-in recovery and cookie rotation work. We do not know yet if the session lasts for weeks.
   Compare the time of the first sign-out with the Python setup (about 2 hours).
5. DONE. `scripts/switch-config.ps1` changed the config of Claude Desktop on 2026-11-02. `-Rollback` restores the Python server.
   The WSL profile of Claude Code uses the Windows `.exe` through interop.
6. DONE. Review by `gpt-6.1-sol` (Codex, read-only): 18 findings, all fixed or reduced.

## Open points

- Cookie expiry uses `Max-Age` only. The jar ignores `Expires` and the cookie path.
- The client keeps downloads in memory. The limit is 1 GB for a download and 200 MB for an upload.
- Several Google accounts are not supported.
- The code paths in `docs/FEATURES.md` marked "shape-only" have not run on a real account.

## Out of scope

The Enterprise NotebookLM API, and several accounts.

## Acceptance

The server starts without a browser window. It lists notebooks, adds a URL source and answers a chat question.
It continues to work after you restart your main Brave.
