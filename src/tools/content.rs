//! Tools for notebook and source content, notes, chat settings, chat history and server information.
use super::*;

#[derive(Deserialize, schemars::JsonSchema)]
struct UrlsArg {
    notebook: String,
    /// Web pages or YouTube videos. The tool adds all of them in one request.
    urls: Vec<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ReadArg {
    notebook: String,
    source: String,
    /// Cut the text to this number of characters. Default: no limit.
    max_chars: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct AppendArg {
    notebook: String,
    source: String,
    /// Text to add at the end of the source.
    text: String,
    /// Heading for the added block. This field is optional.
    header: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SearchArg {
    notebook: String,
    query: String,
    /// Search only in these sources (titles or ids).
    sources: Option<Vec<String>>,
    /// Number of passages to return. Default 10.
    limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct DriveArg {
    notebook: String,
    /// Id of the Google Drive file.
    file_id: String,
    title: String,
    /// document (default), slides, sheets or pdf.
    kind: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CopyArg {
    notebook: String,
    /// Title of the copy. Default: "Copy of <title>".
    title: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct WaitArg {
    notebook: String,
    /// Stop after this number of seconds. Default 120.
    timeout_s: Option<u64>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct NoteSaveArg {
    notebook: String,
    /// Title and text of the note. If `note` is set, the new text replaces the old note.
    title: Option<String>,
    content: String,
    /// Title or id of the note to update. Leave empty to create a new note.
    note: Option<String>,
    /// Set to true to replace an existing note.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct NoteArg {
    notebook: String,
    /// Note title (part of it) or id.
    note: String,
    /// Set to true to delete. Only note_delete uses this field.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ChatConfigArg {
    notebook: String,
    /// default, learning_guide or custom. Custom needs custom_prompt.
    goal: Option<String>,
    /// default, longer or shorter.
    response_length: Option<String>,
    custom_prompt: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct HistoryArg {
    notebook: String,
    /// Number of the newest turns to return. Default 20.
    limit: Option<usize>,
    /// markdown (default) or json.
    format: Option<String>,
}

/// Collect all text values in order. This is the old flat form of a source body.
fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if !s.is_empty() => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// A row in the notes list has the form `[id, [id, content, meta, null, title]]`. Mind maps are in the same list, but they hold JSON trees.
fn parse_note(row: &Value) -> Option<Value> {
    let id = row[0].as_str()?;
    row[1].as_array()?; // deleted notes keep their id but lose the body
    let content = row[1][1].as_str().unwrap_or("");
    let kind = if content.trim_start().starts_with('{') && content.contains("\"children\"") { "mind_map" } else { "note" };
    Some(json!({"id": id, "title": row[1][4], "content": content, "kind": kind}))
}

impl Server {
    async fn note_rows(&self, notebook_id: &str) -> Result<Vec<Value>, String> {
        let v = self.client.call("cFji9", &json!([notebook_id]), &format!("/notebook/{notebook_id}")).await.map_err(err)?;
        Ok(v[0].as_array().map(|a| a.iter().filter_map(parse_note).collect()).unwrap_or_default())
    }

    async fn conversation_turns(&self, notebook_id: &str, limit: usize) -> Result<Vec<(String, String)>, String> {
        let path = format!("/notebook/{notebook_id}");
        let conv = self.client.call("hPTbtc", &json!([[], null, notebook_id, 1]), &path).await.map_err(err)?;
        let Some(cid) = conv[0][0][0].as_str() else { return Ok(vec![]) };
        let v = self.client.call("khqZz", &json!([[], null, null, cid, 100]), &path).await.map_err(err)?;
        let mut turns: Vec<(String, String)> = v[0]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| match t[2].as_i64() {
                        Some(1) => Some(("question".to_string(), t[3].as_str()?.to_string())),
                        Some(2) => Some(("answer".to_string(), t[4][0][0].as_str()?.to_string())),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        turns.reverse(); // the server lists newest first
        let skip = turns.len().saturating_sub(limit);
        Ok(turns.split_off(skip))
    }
}

#[tool_router(router = content_tools, vis = "pub(crate)")]
impl Server {
    #[tool(description = "Check the NotebookLM session; returns account limits, output language and quota usage.")]
    async fn server_info(&self) -> Res {
        let n = self.notebooks().await?;
        let s = self.client.call("SatQRc", &json!([]), "/").await.map_err(err)?;
        let limits = &s[0][1];
        let q = self.client.call("EylDcb", &json!([null]), "/").await.unwrap_or(Value::Null);
        json_text(json!({
            "server": "notebooklm-rs",
            "version": env!("CARGO_PKG_VERSION"),
            "authenticated": true,
            "notebooks": n.len(),
            "notebook_limit": limits[1],
            "source_limit": limits[2],
            "words_per_source": limits[3],
            "output_language": s[0][2][4][0],
            "quota_windows": q[1].as_array().map(|w| w.iter().map(|x| json!({"window": x[4], "resets_at_unix": x[5][0], "used_percent": x[6], "remaining_percent": x[7]})).collect::<Vec<_>>()),
        }))
    }

    #[tool(description = "AI summary of a notebook with suggested questions.")]
    async fn notebook_describe(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let v = self.client.call("VfAZjd", &json!([n.id, [2]]), "/").await.map_err(err)?;
        let suggested: Vec<Value> = v[0][1][0]
            .as_array()
            .map(|a| a.iter().map(|q| json!({"question": q[0], "prompt": q[1]})).collect())
            .unwrap_or_default();
        json_text(json!({"notebook": n.title, "summary": v[0][0][0], "suggested": suggested}))
    }

    #[tool(description = "Suggested ready-to-send prompts for generating studio content from the notebook sources.")]
    async fn notebook_suggest_prompts(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let ids: Vec<Value> = n.sources.iter().filter(|s| s.status == 2).map(|s| json!([s.id])).collect();
        let v = self
            .client
            .call("otmP3b", &json!([template(), n.id, ids, 4, null, null]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        json_text(v[0].clone())
    }

    #[tool(description = "AI summary and keywords of one source.")]
    async fn source_describe(&self, Parameters(a): Parameters<SourceArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        let v = self.client.call("tr032e", &json!([[[[s.id]]]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(json!({"source": s.title, "summary": v[0][0][1][0], "keywords": v[0][0][2][0]}))
    }

    #[tool(description = "Read the indexed text of a source.")]
    async fn source_read(&self, Parameters(a): Parameters<ReadArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        let v = self.client.call("hizoJc", &json!([[s.id], [2], [2]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        let mut parts = Vec::new();
        strings(&v[3][0], &mut parts);
        let mut text = parts.join("\n");
        let total = text.chars().count();
        if let Some(max) = a.max_chars {
            text = text.chars().take(max).collect();
        }
        json_text(json!({"source": s.title, "chars": total, "text": text}))
    }

    #[tool(description = "Check whether a Drive or web source is up to date (fresh or stale).")]
    async fn source_freshness(&self, Parameters(a): Parameters<SourceArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        let v = self.client.call("yR9Yof", &json!([null, [s.id], [2]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        let fresh = match &v {
            Value::Bool(b) => *b,
            Value::Array(a) if a.is_empty() => true,
            other => other[0][1].as_bool().unwrap_or(true),
        };
        json_text(json!({"source": s.title, "fresh": fresh}))
    }

    #[tool(description = "Re-fetch a Drive source so it matches the current file (only Drive sources can be refreshed).")]
    async fn source_refresh(&self, Parameters(a): Parameters<SourceArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        self.client.call("FLmJqe", &json!([null, [s.id], [2]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("refresh requested for '{}'", s.title))
    }

    #[tool(description = "Append text to an existing pasted-text source.")]
    async fn source_append(&self, Parameters(a): Parameters<AppendArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        let params = json!([null, [s.id], null, [null, [a.header.unwrap_or_default(), a.text]]]);
        self.client.call("QsNTEd", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("appended to '{}'", s.title))
    }

    #[tool(description = "Add several web pages or YouTube videos in one request.")]
    async fn source_add_urls(&self, Parameters(a): Parameters<UrlsArg>) -> Res {
        if a.urls.is_empty() {
            return Err("urls is empty".into());
        }
        let n = self.notebook(&a.notebook).await?;
        let specs: Vec<Value> = a
            .urls
            .iter()
            .map(|u| {
                if u.contains("youtube.com/") || u.contains("youtu.be/") {
                    json!([null, null, null, null, null, null, null, [u], null, null, 1])
                } else {
                    json!([null, null, [u], null, null, null, null, null, null, null, 1])
                }
            })
            .collect();
        let v = self
            .client
            .call("izAoDd", &json!([specs, n.id, template()]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        let rows: Vec<Value> = v[0].as_array().map(|a| a.iter().filter_map(parse_source).map(|s| source_json(&s)).collect()).unwrap_or_default();
        json_text(Value::Array(rows))
    }

    #[tool(description = "Search the passages of a notebook's sources for a query; returns the best-matching excerpts with their source.")]
    async fn source_search(&self, Parameters(a): Parameters<SearchArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let mut params = json!([n.id, a.query, null, [1]]);
        if let Some(keys) = &a.sources {
            let mut ids = Vec::new();
            for k in keys {
                ids.push(json!([self.source_of(&n, k).await?.id]));
            }
            params.as_array_mut().unwrap().push(json!([ids]));
        }
        let v = self.client.call("ASU5Oe", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        let mut hits: Vec<(i64, Value)> = Vec::new();
        for entry in v[0].as_array().into_iter().flatten() {
            let id = entry[0].as_str().unwrap_or("");
            let title = n.sources.iter().find(|s| s.id == id).map(|s| s.title.as_str()).unwrap_or("?");
            for chunk in entry[1].as_array().into_iter().flatten() {
                let text = chunk[0][0][0][0].as_str().unwrap_or("").trim().to_string();
                hits.push((chunk[1].as_i64().unwrap_or(i64::MAX), json!({"source": title, "text": text})));
            }
        }
        hits.sort_by_key(|h| h.0);
        json_text(Value::Array(hits.into_iter().take(a.limit.unwrap_or(10)).map(|h| h.1).collect()))
    }

    #[tool(description = "Add a Google Drive file (Doc, Slides, Sheet or PDF) as a source. Not verified against a live Drive file.")]
    async fn source_add_drive(&self, Parameters(a): Parameters<DriveArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let mime = match a.kind.as_deref().unwrap_or("document") {
            "document" => "application/vnd.google-apps.document",
            "slides" => "application/vnd.google-apps.presentation",
            "sheets" => "application/vnd.google-apps.spreadsheet",
            "pdf" => "application/pdf",
            other => return Err(format!("unknown kind '{other}'")),
        };
        let spec = json!([[a.file_id, mime, 1, a.title], null, null, null, null, null, null, null, null, null, 1]);
        let params = json!([[spec], n.id, [2], [1, null, null, null, null, null, null, null, null, null, [1]]]);
        let v = self.client.call("izAoDd", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(parse_source(&v[0][0]).map(|s| source_json(&s)).unwrap_or(v))
    }

    #[tool(description = "Copy a notebook with all its sources.")]
    async fn notebook_copy(&self, Parameters(a): Parameters<CopyArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let title = a.title.unwrap_or_else(|| format!("Copy of {}", n.title));
        let v = self.client.call("te3DCe", &json!([template(), n.id, title]), "/").await.map_err(err)?;
        json_text(parse_notebook(&v).map(|n| notebook_json(&n, false)).unwrap_or(v))
    }

    #[tool(description = "Wait until all sources of a notebook finished processing (or the timeout passes).")]
    async fn source_wait(&self, Parameters(a): Parameters<WaitArg>) -> Res {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(a.timeout_s.unwrap_or(120));
        loop {
            let n = self.notebook_full(&a.notebook).await?;
            let pending = n.sources.iter().filter(|s| s.status == 1).count();
            if pending == 0 {
                return json_text(json!({"ready": n.sources.iter().filter(|s| s.status == 2).count(), "failed": n.sources.iter().filter(|s| s.status == 3).count()}));
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("{pending} source(s) still processing after the timeout"));
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
    }

    #[tool(description = "List the notes (and mind maps) saved in a notebook.")]
    async fn note_list(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        json_text(Value::Array(self.note_rows(&n.id).await?))
    }

    #[tool(description = "Create a note, or replace the title and text of an existing one (set `note`).")]
    async fn note_save(&self, Parameters(a): Parameters<NoteSaveArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let path = format!("/notebook/{}", n.id);
        let (id, title) = match &a.note {
            Some(key) => {
                let rows = self.note_rows(&n.id).await?;
                let row = pick(&rows, key, |r| r["id"].as_str().unwrap_or(""), |r| r["title"].as_str().unwrap_or(""), "note")?.clone();
                if a.confirm != Some(true) {
                    return Ok(format!("needs_confirmation: would replace the text of note '{}'. Call again with confirm=true.", row["title"].as_str().unwrap_or("")));
                }
                let title = a.title.clone().or_else(|| row["title"].as_str().map(str::to_string)).unwrap_or_default();
                (row["id"].as_str().unwrap_or("").to_string(), title)
            }
            None => {
                let title = a.title.clone().unwrap_or_else(|| "New Note".into());
                let v = self.client.call("CYK0Xb", &json!([n.id, "", [1], null, title]), &path).await.map_err(err)?;
                (v[0][0].as_str().ok_or("note creation returned no id")?.to_string(), title)
            }
        };
        self.client.call("cYAfTb", &json!([n.id, id, [[[a.content, title, [], 0]]]]), &path).await.map_err(err)?;
        json_text(json!({"id": id, "title": title}))
    }

    #[tool(description = "Delete a note permanently. Requires confirm=true; without it only a preview is returned.")]
    async fn note_delete(&self, Parameters(a): Parameters<NoteArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.note_rows(&n.id).await?;
        let row = pick(&rows, &a.note, |r| r["id"].as_str().unwrap_or(""), |r| r["title"].as_str().unwrap_or(""), "note")?.clone();
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete note '{}'. Call again with confirm=true.", row["title"].as_str().unwrap_or("")));
        }
        self.client
            .call("AH0mwd", &json!([n.id, null, [row["id"]]]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        Ok(format!("deleted note '{}'", row["title"].as_str().unwrap_or("")))
    }

    #[tool(description = "Set the notebook chat goal (default, learning_guide, custom) and answer length (default, longer, shorter).")]
    async fn chat_configure(&self, Parameters(a): Parameters<ChatConfigArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let goal = match a.goal.as_deref().unwrap_or("default") {
            "default" => json!([1]),
            "learning_guide" => json!([3]),
            "custom" => json!([2, a.custom_prompt.ok_or("goal=custom needs custom_prompt")?]),
            other => return Err(format!("unknown goal '{other}'")),
        };
        let length = match a.response_length.as_deref().unwrap_or("default") {
            "default" => 1,
            "longer" => 4,
            "shorter" => 5,
            other => return Err(format!("unknown response_length '{other}'")),
        };
        let params = json!([n.id, [[null, null, null, null, null, null, null, [goal, [length]]]]]);
        self.client.call("s0tc2d", &params, "/").await.map_err(err)?;
        Ok(format!("chat configured for '{}'", n.title))
    }

    #[tool(description = "Show the latest chat conversation of a notebook as markdown or json.")]
    async fn chat_history(&self, Parameters(a): Parameters<HistoryArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let turns = self.conversation_turns(&n.id, a.limit.unwrap_or(20)).await?;
        if a.format.as_deref() == Some("json") {
            return json_text(Value::Array(turns.iter().map(|(r, t)| json!({"role": r, "text": t})).collect()));
        }
        Ok(turns
            .iter()
            .map(|(r, t)| if r == "question" { format!("**Q:** {t}") } else { format!("**A:** {t}") })
            .collect::<Vec<_>>()
            .join("\n\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_collects_every_text_leaf_in_order() {
        let mut out = Vec::new();
        strings(&json!([["a", [1, "b", null]], "", ["c"]]), &mut out);
        assert_eq!(out, ["a", "b", "c"]);
    }

    #[test]
    fn notes_skip_deleted_rows_and_flag_mind_maps() {
        let note = json!(["n1", ["n1", "body", [1], null, "Title"]]);
        assert_eq!(parse_note(&note).unwrap()["kind"], "note");
        let map = json!(["n2", ["n2", "{\"name\":\"R\",\"children\":[]}", [1], null, "Map"]]);
        assert_eq!(parse_note(&map).unwrap()["kind"], "mind_map");
        assert!(parse_note(&json!(["n3", null, 2])).is_none());
    }
}
