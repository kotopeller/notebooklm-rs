# notebooklm-rs

This is an MCP server for Google NotebookLM (personal account), written in Rust. The server never opens a browser window.
It needs no Playwright and no Python. The design is in [docs/PLAN.md](docs/PLAN.md).

**Unofficial.** Not affiliated with Google. The server calls the private web API of NotebookLM, which can change at any
time, and it reads the Google session cookies of the profile that you sign in to. `session.json` gives access to that
account: keep it private. Use at your own risk.

## Sign in

The server reads the cookies of a dedicated Brave profile ("Automation"). This profile is not your main Brave profile.
Sign in once, and again when Google ends the session:

1. Run the command that matches your system. Windows (PowerShell):
   ```
   Start-Process brave "--user-data-dir=`"$env:USERPROFILE\.local\share\notebooklm-rs\brave-profile`"",https://notebook.google.com/
   ```
   macOS: see [docs/INSTALL-MACOS.md](docs/INSTALL-MACOS.md).
2. Sign in to Google in the new window.
3. Close that window.

The server saves the cookies in `session.json` in the data folder (Windows: `%USERPROFILE%\.local\share\notebooklm-rs`).
On Windows, Google binds the session to Brave, so the server renews it itself: it opens NotebookLM in a headless Brave on
the Automation profile for about 15 seconds, then closes it. Keep the Automation window closed when you do not sign in.
If a call fails with "Not signed in", repeat the steps above.

## Build and install

```
cargo build --release
powershell -File scripts\switch-config.ps1            # Claude Desktop must be fully closed
powershell -File scripts\switch-config.ps1 -Rollback  # go back to the Python server
```

If Claude Desktop runs the old `.exe`, Windows blocks the build. Rename the old file first:
`ren target\release\notebooklm-rs.exe notebooklm-rs.exe.old`. Windows lets you rename a file that is in use.

WSL: the Windows `.exe` runs in WSL through interop. It uses the same session as Claude Desktop.
```
claude mcp add --scope user notebooklm -- /mnt/d/Projects/notebooklm-rs/target/release/notebooklm-rs.exe
```

## Tools

The server has 61 tools: notebooks, sources, chat, notes, studio (generate, status, download, export), research,
sharing, labels, collections and account information. [docs/FEATURES.md](docs/FEATURES.md) compares them with the other
NotebookLM MCP projects and shows what was tested on a real account.
Notebooks, sources, artifacts, notes and labels accept a title (a part of it) or an id (the full id or its start).
Tools that delete data or give access to other people only show a preview. To run them, set `confirm=true`.

## Checks

```
cargo test                                               # logic that needs no network
node tests/smoke.mjs target/release/notebooklm-rs.exe    # real account: creates and deletes a temporary notebook
STUDIO=1 RESEARCH=1 node tests/smoke.mjs ...             # also makes one report (uses studio quota) and runs one fast research
```

## Notes

- `vendor/rookie-cookies` is `rookie-cookies` 0.6.0 (MIT, its own license file) without the reader for Internet Explorer and Edge. The C code of that
  reader does not build here. On Windows, `rookie-cookies` gets the app-bound key of Brave from a Brave process that it starts.
- Debug commands: `notebooklm-rs raw <rpc_id> '<params json>' [source_path] [max_chars]`, `notebooklm-rs refresh`
  and `notebooklm-rs chat-raw <notebook_id> <question> <source_id>...`.

## License

[MIT](LICENSE)
