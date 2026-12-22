# Install on macOS

Status: the macOS code path compiles for Linux and shares its code with macOS. Nobody has run it on a Mac yet.
Test each step and report the first one that fails.

## What you need

- A Mac with Homebrew.
- Brave, Google Chrome, Microsoft Edge or Chromium. The server uses a separate profile, not your main profile.
  The steps below use Brave. For another browser, see "Browser" in the README.
- Rust: `brew install rustup && rustup-init`, then open a new terminal.
- Claude Code or Claude Desktop.

## 1. Get the code and build it

```
git clone https://github.com/kotopeller/notebooklm-rs ~/Projects/notebooklm-rs     # or copy the folder from the PC
cd ~/Projects/notebooklm-rs
cargo build --release
```

The binary is `target/release/notebooklm-rs`. The first build takes several minutes.
`vendor/rookie-cookies` is in the repository, so you do not need to patch anything.

## 2. Sign in to Google in the dedicated profile

```
open -na "Brave Browser" --args --user-data-dir="$HOME/Library/Application Support/notebooklm-rs/brave-profile" https://notebook.google.com/
```

1. Sign in to Google in the new Brave window.
2. Quit that Brave instance with Cmd+Q. Your main Brave can stay open.

Use a Google account that has NotebookLM. The data folder is `~/Library/Application Support/notebooklm-rs`.

## 3. Allow access to the Keychain

Brave encrypts cookies with a key in the macOS Keychain ("Brave Safe Storage"). The first run of the server asks
for permission to read this key. Click **Always Allow**. If you click Deny, the server cannot read the cookies.
Then you must run the server again and allow the access.

## 4. Check the server

```
cd ~/Projects/notebooklm-rs
node tests/smoke.mjs target/release/notebooklm-rs
```

The test creates one temporary notebook and deletes it. All lines must start with `PASS`.
For a shorter check, run `target/release/notebooklm-rs refresh`. The answer is `signed in`.

## 5. Add the server to Claude

Claude Code:
```
claude mcp add --scope user notebooklm -- "$HOME/Projects/notebooklm-rs/target/release/notebooklm-rs"
```

Claude Desktop: close the app, then add this block to `~/Library/Application Support/Claude/claude_desktop_config.json`
under `mcpServers`. Replace `<you>` with your user name. Open the app again.
```json
"notebooklm": { "command": "/Users/<you>/Projects/notebooklm-rs/target/release/notebooklm-rs", "args": [] }
```

Then call `server_info`. It must return `"authenticated": true`.

## If something fails

| Symptom | Cause and action |
|---|---|
| "Not signed in" | The profile has no valid Google session. Repeat step 2. |
| "cannot read the Automation profile" | Brave still runs on the dedicated profile, or the Keychain access was denied. Quit that Brave instance and repeat step 3. |
| The build fails in a C library | Run `xcode-select --install`, then build again. |
| The session ends after a few hours | Google revoked it. Sign in again (step 2) and write down the time. |

The session on the Mac is separate from the session on the PC. Both can run at the same time.
