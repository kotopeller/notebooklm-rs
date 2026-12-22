# notebooklm-rs

This is an MCP server for Google NotebookLM (personal account), written in Rust. The server never opens a browser window.
It needs no Playwright and no Python.

**Unofficial.** Not affiliated with Google. The server calls the private web API of NotebookLM, which can change at any
time, and it reads the Google session cookies of the profile that you sign in to. `session.json` gives access to that
account: keep it private. Never share it or attach it to an issue. Use at your own risk.

## Platforms

| System | Release archive | Data folder | Status |
|---|---|---|---|
| Windows x64 | `windows-x64` | `%USERPROFILE%\.local\share\notebooklm-rs` | Tested on a real account |
| macOS (Apple silicon, Intel) | `macos-arm64`, `macos-x64` | `~/Library/Application Support/notebooklm-rs` | Builds and unit tests only |
| Linux x64 (glibc 2.35+) | `linux-x64` | `$XDG_DATA_HOME/notebooklm-rs` or `~/.local/share/notebooklm-rs` | Builds and unit tests only |

## Browser

You need one of these browsers. Brave is not required.

| `NOTEBOOKLM_BROWSER` | Browser | Windows program | macOS application | Linux command | Tested (Windows) |
|---|---|---|---|---|---|
| `brave` | Brave | `brave` | `Brave Browser` | `brave-browser` | yes |
| `chrome` | Google Chrome | `chrome` | `Google Chrome` | `google-chrome` | yes |
| `edge` | Microsoft Edge | `msedge` | `Microsoft Edge` | `microsoft-edge` | no |
| `chromium` | Chromium | full path of `chrome.exe` | `Chromium` | `chromium` | no |

Without the variable, the server takes the first installed browser in the order of the table. To choose another one, set
the variable for the server:

```
claude mcp add --scope user notebooklm -e NOTEBOOKLM_BROWSER=chrome -- /path/to/notebooklm-rs
```

In Claude Desktop, add `"env": { "NOTEBOOKLM_BROWSER": "chrome" }` to the server entry. Each browser has its own profile
folder (`brave-profile`, `chrome-profile`, ...), so sign in again after a change. Safari and Firefox are not supported.

## Install

Download the archive for your system from [Releases](https://github.com/kotopeller/notebooklm-rs/releases) and unpack it
with `tar -xzf notebooklm-rs-<system>.tar.gz`. The binaries are not signed. On macOS, remove the quarantine mark:
`xattr -d com.apple.quarantine notebooklm-rs`.

Or build from source with [Rust](https://rustup.rs/) (the binary is `target/release/notebooklm-rs`, with `.exe` on
Windows):

```
cargo build --release
```

## Sign in

The server reads the cookies of a dedicated browser profile ("Automation"). This profile is not your main profile.
Sign in once, and again when Google ends the session.

1. Open the profile of your browser. Set the first two lines from the table in "Browser". The "Not signed in" message
   of the server also shows the exact command.

   Windows (PowerShell):
   ```powershell
   $browser = "chrome"        # NOTEBOOKLM_BROWSER value
   $program = "chrome"        # Windows program
   Start-Process $program "--user-data-dir=`"$env:USERPROFILE\.local\share\notebooklm-rs\$browser-profile`"",https://notebook.google.com/
   ```
   macOS:
   ```sh
   browser=chrome             # NOTEBOOKLM_BROWSER value
   app="Google Chrome"        # macOS application
   open -na "$app" --args --user-data-dir="$HOME/Library/Application Support/notebooklm-rs/$browser-profile" https://notebook.google.com/
   ```
   Linux:
   ```sh
   browser=chrome             # NOTEBOOKLM_BROWSER value
   program=google-chrome      # Linux command
   "$program" --user-data-dir="${XDG_DATA_HOME:-$HOME/.local/share}/notebooklm-rs/$browser-profile" https://notebook.google.com/
   ```
2. Sign in to Google in the new window.
3. Close that browser instance (macOS: Cmd+Q).

The server saves the cookies in `session.json` in the data folder. If a call fails with "Not signed in", repeat the steps.

- **Windows:** Google binds the session to the browser, so the server renews it itself: it opens NotebookLM headless
  on the Automation profile for about 15 seconds, then closes it. Keep the Automation window closed when you do not sign in.
- **macOS:** on the first run, allow access to the "<browser> Safe Storage" key in the Keychain. See
  [docs/INSTALL-MACOS.md](docs/INSTALL-MACOS.md).
- **Linux:** the key of the cookies comes from the system keyring.

## Add to Claude

Claude Code (all systems; use the full path of the binary):

```
claude mcp add --scope user notebooklm -- /path/to/notebooklm-rs
```

Claude Desktop: close the app, add the server under `mcpServers` in `claude_desktop_config.json`, then open the app.
The file is in `%APPDATA%\Claude\` on Windows and in `~/Library/Application Support/Claude/` on macOS.

```json
"notebooklm": { "command": "/path/to/notebooklm-rs", "args": [] }
```

In JSON on Windows, write the path with `/` or `\\`.

WSL: the Windows `.exe` runs in WSL through interop and uses the same session as Windows:

```sh
claude mcp add --scope user notebooklm -- /mnt/c/path/to/notebooklm-rs.exe
```

To update on Windows while a client runs the old `.exe`, rename the old file first. Windows lets you rename a file that
is in use.

## Tools

The server has 61 tools: notebooks, sources, chat, notes, studio (generate, status, download, export), research,
sharing, labels, collections and account information. [docs/FEATURES.md](docs/FEATURES.md) compares them with the other
NotebookLM MCP projects and shows what was tested on a real account.
Notebooks, sources, artifacts, notes and labels accept a title (a part of it) or an id (the full id or its start).
Tools that delete data or give access to other people only show a preview. To run them, set `confirm=true`.

## Checks

```
cargo test                                               # logic that needs no network
node tests/smoke.mjs target/release/notebooklm-rs        # real account: creates and deletes a temporary notebook
# With STUDIO=1 and RESEARCH=1 in the environment, the smoke test also makes one report (uses studio quota) and runs one fast research
```

## Notes

- `vendor/rookie-cookies` is `rookie-cookies` 0.6.0 (MIT, its own license file) without the reader for Internet Explorer and Edge. The C code of that
  reader does not build here. On Windows, `rookie-cookies` can get the app-bound key from a browser process that it starts.
- Debug commands: `notebooklm-rs raw <rpc_id> '<params json>' [source_path] [max_chars]`, `notebooklm-rs refresh`
  and `notebooklm-rs chat-raw <notebook_id> <question> <source_id>...`.

## License

[MIT](LICENSE)
