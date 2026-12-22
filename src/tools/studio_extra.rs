//! More studio tools: rename, retry, slide revision, export, report suggestions and the download of every artifact kind.
use super::*;

#[derive(Deserialize, schemars::JsonSchema)]
struct StudioRenameArg {
    notebook: String,
    artifact: String,
    title: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StudioRefArg {
    notebook: String,
    /// Artifact title (part of it) or id.
    artifact: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ReviseArg {
    notebook: String,
    /// Title or id of the slide deck.
    artifact: String,
    /// Slide number. The first slide is 1.
    slide: u32,
    /// The change to make on that slide.
    prompt: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ExportArg {
    notebook: String,
    artifact: String,
    /// docs (for reports) or sheets (for data tables).
    to: String,
    /// Title of the new Google file. Default: the artifact title.
    title: Option<String>,
    /// Set to true. This action creates a file in your Google Drive.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct DownloadAllArg {
    notebook: String,
    /// Folder for the files. The tool creates the folder if it does not exist.
    directory: String,
}

fn html_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "quot" => Some('"'),
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Read the JSON in the `data-app-data` attribute of a quiz page or a flashcards page.
fn app_data(html: &str) -> Result<Value, String> {
    let start = html.find("data-app-data=\"").ok_or("no data-app-data in the artifact page")? + "data-app-data=\"".len();
    let end = html[start..].find('"').ok_or("unterminated data-app-data")? + start;
    serde_json::from_str(&html_unescape(&html[start..end])).map_err(err)
}

fn quiz_markdown(title: &str, questions: &[Value]) -> String {
    let mut out = format!("# {title}\n");
    for (i, q) in questions.iter().enumerate() {
        out.push_str(&format!("\n## Question {}\n{}\n\n", i + 1, q["question"].as_str().unwrap_or("")));
        for o in q["answerOptions"].as_array().into_iter().flatten() {
            let mark = if o["isCorrect"].as_bool().unwrap_or(false) { "[x]" } else { "[ ]" };
            out.push_str(&format!("- {mark} {}\n", o["text"].as_str().unwrap_or("")));
        }
        if let Some(h) = q["hint"].as_str().filter(|h| !h.is_empty()) {
            out.push_str(&format!("\n**Hint:** {h}\n"));
        }
    }
    out
}

fn cards_markdown(title: &str, cards: &[Value]) -> String {
    let mut out = format!("# {title}\n");
    for (i, c) in cards.iter().enumerate() {
        out.push_str(&format!("\n## Card {}\n\n**Front:** {}\n\n**Back:** {}\n", i + 1, c["f"].as_str().unwrap_or(""), c["b"].as_str().unwrap_or("")));
    }
    out
}

fn cell_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(cell_text).collect(),
        _ => String::new(),
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn table_csv(row: &Value) -> Result<String, String> {
    let rows = row[18][0][0][0][0][4][2].as_array().ok_or("the data table has no rows yet")?;
    let lines: Vec<String> = rows
        .iter()
        .filter_map(|r| r[2].as_array())
        .map(|cells| cells.iter().map(|c| csv_field(&cell_text(c))).collect::<Vec<_>>().join(","))
        .collect();
    if lines.is_empty() {
        return Err("the data table is empty".into());
    }
    Ok(lines.join("\n") + "\n")
}

fn mind_outline(node: &Value, depth: usize, out: &mut String) {
    out.push_str(&format!("{}- {}\n", "  ".repeat(depth), node["name"].as_str().unwrap_or("")));
    for c in node["children"].as_array().into_iter().flatten() {
        mind_outline(c, depth + 1, out);
    }
}

impl Server {
    /// Get the content of an artifact and write it to `path`. `path` is a file or a folder. An empty `path` means the current folder.
    pub(super) async fn save_artifact(&self, notebook_id: &str, row: &Value, path: Option<String>, fmt: Option<&str>, overwrite: bool) -> Res {
        if artifact_status(row) != "completed" {
            return Err(format!("artifact is {}, not completed", artifact_status(row)));
        }
        let title = row[1].as_str().unwrap_or("artifact");
        let kind = type_name(row);
        let (bytes, ext): (Vec<u8>, &str) = match kind {
            "report" => (row[7][0].as_str().ok_or("the report has no text yet")?.as_bytes().to_vec(), "md"),
            "data_table" => (table_csv(row)?.into_bytes(), "csv"),
            "quiz" | "flashcards" | "mind_map" => {
                let id = row[0].as_str().unwrap_or("");
                let v = self.client.call("v9rmvd", &json!([id]), &format!("/notebook/{notebook_id}")).await.map_err(err)?;
                if kind == "mind_map" {
                    let tree: Value = serde_json::from_str(v[0][9][3].as_str().ok_or("the mind map is not ready")?).map_err(err)?;
                    if fmt == Some("json") {
                        (serde_json::to_vec_pretty(&tree).map_err(err)?, "json")
                    } else {
                        let mut out = String::new();
                        mind_outline(&tree, 0, &mut out);
                        (out.into_bytes(), "md")
                    }
                } else {
                    let html = v[0][9][0].as_str().ok_or("the artifact page is not ready")?;
                    let data = app_data(html)?;
                    let items: Vec<Value> = data[if kind == "quiz" { "quiz" } else { "flashcards" }].as_array().cloned().unwrap_or_default();
                    if fmt == Some("json") {
                        (serde_json::to_vec_pretty(&json!({"title": title, "items": items})).map_err(err)?, "json")
                    } else if kind == "quiz" {
                        (quiz_markdown(title, &items).into_bytes(), "md")
                    } else {
                        (cards_markdown(title, &items).into_bytes(), "md")
                    }
                }
            }
            _ => {
                let (url, ext) = download_target(row, fmt)?;
                (self.client.download(&url).await.map_err(err)?, ext)
            }
        };
        let safe: String = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' }).collect();
        let mut target = std::path::PathBuf::from(path.unwrap_or_default());
        let into_folder = target.as_os_str().is_empty() || target.is_dir() || path_is_dirlike(&target);
        if into_folder {
            std::fs::create_dir_all(&target).map_err(err)?;
            target = unique_path(&target, &safe, ext);
        } else if target.exists() && !overwrite {
            return Err(format!("{} already exists; pass overwrite=true to replace it", target.display()));
        }
        use std::io::Write;
        let mut file = if into_folder || !overwrite {
            std::fs::OpenOptions::new().write(true).create_new(true).open(&target).map_err(err)?
        } else {
            std::fs::File::create(&target).map_err(err)?
        };
        file.write_all(&bytes).map_err(err)?;
        Ok(format!("saved {} bytes to {}", bytes.len(), target.display()))
    }
}

/// Return `<dir>/<name>.<ext>`. If that file exists, return `<name> (2).<ext>`, then `<name> (3).<ext>`, and so on.
fn unique_path(dir: &std::path::Path, name: &str, ext: &str) -> std::path::PathBuf {
    let first = dir.join(format!("{name}.{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|i| dir.join(format!("{name} ({i}).{ext}")))
        .find(|p| !p.exists())
        .expect("unbounded range")
}

fn path_is_dirlike(p: &std::path::Path) -> bool {
    let s = p.to_string_lossy();
    s.ends_with('/') || s.ends_with('\\')
}

#[tool_router(router = studio_extra_tools, vis = "pub(crate)")]
impl Server {
    #[tool(description = "Rename a studio artifact.")]
    async fn studio_rename(&self, Parameters(a): Parameters<StudioRenameArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        self.client
            .call("rc3d8d", &json!([[row[0], a.title], [["title"]]]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        Ok(format!("renamed to '{}'", a.title))
    }

    #[tool(description = "Retry a failed studio artifact in place.")]
    async fn studio_retry(&self, Parameters(a): Parameters<StudioRefArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        if artifact_status(&row) != "failed" {
            return Err(format!("only failed artifacts can be retried; this one is {}", artifact_status(&row)));
        }
        self.client.call("Rytqqe", &json!([client_options(), row[0]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok("retry started; poll studio_status".to_string())
    }

    #[tool(description = "Revise one slide of an existing slide deck with a prompt (creates a revised deck).")]
    async fn studio_revise_slide(&self, Parameters(a): Parameters<ReviseArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        if type_name(&row) != "slide_deck" {
            return Err("this artifact is not a slide deck".into());
        }
        if a.slide == 0 {
            return Err("slide numbers start at 1".into());
        }
        let params = json!([[2], row[0], [[[a.slide - 1, a.prompt]]]]);
        let v = self.client.call("KmcKPe", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(json!({"started": true, "response": v}))
    }

    #[tool(description = "Export a report to Google Docs or a data table to Google Sheets. Creates a file in Drive, so it requires confirm=true.")]
    async fn studio_export(&self, Parameters(a): Parameters<ExportArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        let kind = match a.to.as_str() {
            "docs" => 1,
            "sheets" => 2,
            other => return Err(format!("unknown target '{other}'; use docs or sheets")),
        };
        let title = a.title.unwrap_or_else(|| row[1].as_str().unwrap_or("Export").to_string());
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would create the Google {} file '{title}' in your Drive. Call again with confirm=true.", a.to));
        }
        let v = self
            .client
            .call("Krh3pd", &json!([null, row[0], null, title, kind]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        json_text(json!({"exported": title, "response": v}))
    }

    #[tool(description = "AI-suggested report formats for the notebook sources (title, description, prompt).")]
    async fn studio_suggest_reports(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let v = self.client.call("ciyUvf", &json!([[2], n.id]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        let rows: Vec<Value> = v[0]
            .as_array()
            .map(|a| a.iter().map(|r| json!({"title": r[0], "description": r[1], "prompt": r[4]})).collect())
            .unwrap_or_default();
        json_text(Value::Array(rows))
    }

    #[tool(description = "Download every completed artifact of a notebook into a folder (kinds that cannot be downloaded are skipped).")]
    async fn studio_download_all(&self, Parameters(a): Parameters<DownloadAllArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let mut saved = Vec::new();
        let mut skipped = Vec::new();
        for row in rows.iter().filter(|r| artifact_status(r) == "completed") {
            let label = format!("{} ({})", row[1].as_str().unwrap_or(""), type_name(row));
            match self.save_artifact(&n.id, row, Some(format!("{}/", a.directory.trim_end_matches(['/', '\\']))), None, false).await {
                Ok(msg) => saved.push(msg),
                Err(e) => skipped.push(format!("{label}: {e}")),
            }
        }
        json_text(json!({"saved": saved, "skipped": skipped}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_unescape_handles_named_and_numeric_entities() {
        assert_eq!(html_unescape("a &quot;b&quot; &amp; c &lt;d&gt; &#39;e&#x41;"), "a \"b\" & c <d> 'eA");
        assert_eq!(html_unescape("fish & chips; a&b"), "fish & chips; a&b");
    }

    #[test]
    fn app_data_reads_the_embedded_json() {
        let html = r#"<div data-app-data="{&quot;quiz&quot;:[{&quot;question&quot;:&quot;2+2?&quot;,&quot;answerOptions&quot;:[{&quot;text&quot;:&quot;4&quot;,&quot;isCorrect&quot;:true}]}]}"></div>"#;
        let data = app_data(html).unwrap();
        let md = quiz_markdown("T", data["quiz"].as_array().unwrap());
        assert!(md.contains("## Question 1\n2+2?") && md.contains("- [x] 4"));
        assert!(app_data("<p>nothing</p>").is_err());
    }

    #[test]
    fn data_table_rows_become_csv_with_quoting() {
        let cell = |t: &str| json!([0, 5, [[0, 5, [[t]]]]]);
        let row = |a: &str, b: &str| json!([0, 9, [cell(a), cell(b)]]);
        let mut r = vec![Value::Null; 19];
        // the rows are at [18][0][0][0][0][4][2]
        r[18] = json!([[[[[null, null, null, null, [1, 2, [row("Name", "Note"), row("A", "x, \"y\"")]]]]]]]);
        let csv = table_csv(&Value::Array(r)).unwrap();
        assert_eq!(csv, "Name,Note\nA,\"x, \"\"y\"\"\"\n");
    }

    #[test]
    fn mind_map_tree_becomes_an_outline() {
        let tree = json!({"name": "Root", "children": [{"name": "A", "children": [{"name": "A1"}]}, {"name": "B"}]});
        let mut out = String::new();
        mind_outline(&tree, 0, &mut out);
        assert_eq!(out, "- Root\n  - A\n    - A1\n  - B\n");
    }
}
