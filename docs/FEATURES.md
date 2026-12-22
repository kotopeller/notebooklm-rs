# Feature coverage

We compared these projects on 2026-11-02:

- jacob-bd/gemini-notebook-mcp-cli (53 tools)
- teng-lin/notebooklm-py MCP (38 tools)
- roomi-fields/notebooklm-mcp
- Pantheon-Security/notebooklm-mcp-secure
- PleasePrompto/notebooklm-mcp

notebooklm-rs has 61 tools.

Status words:

- **live**: the tool ran on a real account (`tests/smoke.mjs` or by hand).
- **shape-only**: the request comes from notebooklm-py, but the tool did not run. A run has side effects, or no test data exists.
- **no**: not implemented.

| Capability | Tools | Status |
|---|---|---|
| Notebooks: list, get, create, rename, delete, copy | `notebook_*` | live |
| AI summary, suggested questions and prompts | `notebook_describe`, `notebook_suggest_prompts` | live |
| Sources: url, YouTube, text, file upload, several urls | `source_add_url/text/file/urls` | live |
| Source: Google Drive file | `source_add_drive` | shape-only |
| Source: Google Play Books | none | no (depends on the region, cannot be tested) |
| Sources: list, rename, delete, wait, append | `source_list/rename/delete/wait/append` | live |
| Source text, AI summary and keywords, passage search | `source_read`, `source_describe`, `source_search` | live |
| Check if a source is up to date, refresh a source | `source_freshness`, `source_refresh` | freshness: live. refresh: shape-only |
| Chat: answer with cited passages, use only some sources | `chat_ask` | live |
| Chat: background question, status, cancel | `chat_start`, `chat_status`, `chat_cancel` | live |
| Chat: goal and answer length, history (md or json) | `chat_configure`, `chat_history` | live |
| Ask several notebooks at once | `cross_notebook_query` | live |
| Notes: list, save (new or replace), delete | `note_*` | live |
| Studio: make audio, video, report, quiz, flashcards, mind map, infographic, slide deck | `studio_generate` | report: live. Others: shape-only |
| Studio: immersive/brief audio, Sites, Comics | `studio_generate` | Sites and Comics: live (make and download). Immersive audio: live. Brief: shape-only |
| Studio: data table | — | Studio no longer creates them; existing ones can be downloaded |
| Studio: cinematic video | `studio_generate kind=cinematic_video` | shape-only |
| Studio: status, rename, delete | `studio_status`, `studio_rename`, `studio_delete` | live |
| Studio: retry, revise one slide | `studio_retry`, `studio_revise_slide` | shape-only |
| Studio: download audio, infographic, slides, Sites, Comics, report, quiz, flashcards, mind map, data table | `studio_download`, `studio_download_all` | live (video: not tried, the account has no video) |
| Studio: export to Google Docs or Sheets | `studio_export` | shape-only |
| Studio: AI-suggested report formats | `studio_suggest_reports` | live |
| Research: fast and deep, status, cancel, import | `research_*` | fast: live. Deep and Drive: shape-only |
| Sharing: status, public link, invite, remove | `share_*` | status and public link: live. Invite and remove: shape-only |
| Labels: list, create, generate, edit, delete | `label_*` | live (generate: shape-only) |
| Collections: list, create, edit, delete | `collection_*` | live |
| Account: limits, language, quota windows | `server_info` | live |
| Sign-in recovery and cookie rotation | built in, no tool | live |

## Not implemented on purpose

| Feature | Found in | Reason |
|---|---|---|
| Several Google accounts, profile aliases, `save_auth_tokens` | jacob-bd | The server uses one dedicated profile. Add this if you need a second account. |
| Pipelines, tags, smart select | jacob-bd | These tools only combine the other tools. The client can do this. |
| Local library of notebooks with descriptions | PleasePrompto, Pantheon, roomi | `notebook_list` and the titles are enough. A second list becomes old. |
| Export to an Obsidian vault | roomi | It is only for one note application. |
| Webhooks, Gemini API upload and query | Pantheon | This is a different API. It needs an API key and is not NotebookLM. |
| Browser session tools (`show_browser`, `re_auth`, `cleanup_data`) | roomi, PleasePrompto, Pantheon | This server never controls a browser. |
| Save a chat answer as a note (own tool) | jacob-bd | Call `chat_ask`, then `note_save`. |
