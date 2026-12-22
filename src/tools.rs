//! MCP tools.
use crate::rpc::Client;
use rmcp::{handler::server::tool::ToolRouter, handler::server::wrapper::Parameters, schemars, tool, tool_handler, tool_router, ServerHandler};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

mod chat_async;
mod content;
mod manage;
mod studio_extra;

#[derive(Clone)]
pub struct Server {
    client: Arc<Client>,
    tasks: Arc<std::sync::Mutex<std::collections::HashMap<String, chat_async::ChatTask>>>,
}

fn template() -> Value {
    json!([2, null, null, [1, null, null, null, null, null, null, null, null, null, [1]]])
}

type Res = Result<String, String>;

/// Largest local file that `source_add_file` reads into memory, in bytes.
const MAX_UPLOAD: u64 = 200 << 20;

fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

fn short(id: &str) -> String {
    id.chars().take(8).collect()
}

#[derive(Debug, Clone)]
struct NotebookRow {
    id: String,
    title: String,
    emoji: String,
    sources: Vec<SourceRow>,
}

#[derive(Debug, Clone)]
struct SourceRow {
    id: String,
    title: String,
    url: Option<String>,
    status: i64,
}

fn parse_source(v: &Value) -> Option<SourceRow> {
    Some(SourceRow {
        id: v[0][0].as_str()?.to_string(),
        title: v[1].as_str().unwrap_or("").to_string(),
        url: v[2][7][0].as_str().map(str::to_string),
        status: v[3][1].as_i64().unwrap_or(0),
    })
}

fn parse_notebook(v: &Value) -> Option<NotebookRow> {
    Some(NotebookRow {
        id: v[2].as_str()?.to_string(),
        title: v[0].as_str().unwrap_or("").to_string(),
        emoji: v[3].as_str().unwrap_or("").to_string(),
        sources: v[1].as_array().map(|a| a.iter().filter_map(parse_source).collect()).unwrap_or_default(),
    })
}

fn status_name(s: i64) -> &'static str {
    match s {
        1 => "processing",
        2 => "ready",
        3 => "error",
        _ => "unknown",
    }
}

fn source_json(s: &SourceRow) -> Value {
    json!({"id": s.id, "title": s.title, "url": s.url, "status": status_name(s.status)})
}

fn notebook_json(n: &NotebookRow, with_sources: bool) -> Value {
    let mut v = json!({"id": n.id, "title": n.title, "emoji": n.emoji, "source_count": n.sources.len()});
    if with_sources {
        v["sources"] = Value::Array(n.sources.iter().map(source_json).collect());
    }
    v
}

/// Find an item. Try these matches in order: exact id, id prefix, exact title, part of the title (case does not matter).
fn pick<'a, T>(items: &'a [T], key: &str, id: impl Fn(&T) -> &str, title: impl Fn(&T) -> &str, what: &str) -> Result<&'a T, String> {
    let k = key.to_lowercase();
    for pass in 0..4 {
        let hits: Vec<&T> = items
            .iter()
            .filter(|t| match pass {
                0 => id(t) == key,
                1 => key.len() >= 4 && id(t).starts_with(key),
                2 => title(t).to_lowercase() == k,
                _ => title(t).to_lowercase().contains(&k),
            })
            .collect();
        match hits.len() {
            0 => continue,
            1 => return Ok(hits[0]),
            _ => {
                let names: Vec<String> = hits.iter().map(|t| format!("{} ({})", title(t), short(id(t)))).collect();
                return Err(format!("{what} '{key}' is ambiguous: {}", names.join("; ")));
            }
        }
    }
    Err(format!("{what} '{key}' not found"))
}

impl Server {
    fn all_tools() -> ToolRouter<Server> {
        Self::core_tools() + Self::chat_async_tools() + Self::content_tools() + Self::manage_tools() + Self::studio_extra_tools()
    }

    pub fn new(client: Arc<Client>) -> Self {
        Server { client, tasks: Arc::default() }
    }

    async fn notebooks(&self) -> Result<Vec<NotebookRow>, String> {
        let v = self.client.call("wXbhsf", &json!([null, 1, null, [2]]), "/").await.map_err(err)?;
        Ok(v[0].as_array().map(|a| a.iter().filter_map(parse_notebook).collect()).unwrap_or_default())
    }

    async fn notebook(&self, key: &str) -> Result<NotebookRow, String> {
        let all = self.notebooks().await?;
        pick(&all, key, |n| &n.id, |n| &n.title, "notebook").cloned()
    }

    async fn notebook_full(&self, key: &str) -> Result<NotebookRow, String> {
        let n = self.notebook(key).await?;
        let v = self
            .client
            .call("rLM1Ne", &json!([n.id, null, template(), null, 0]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        parse_notebook(&v[0]).ok_or_else(|| "unexpected get-notebook response".to_string())
    }

    async fn artifact_rows(&self, notebook_id: &str) -> Result<Vec<Value>, String> {
        let params = json!([[2], notebook_id, "NOT artifact.status = \"ARTIFACT_STATUS_SUGGESTED\""]);
        let v = self.client.call("gArtLc", &params, &format!("/notebook/{notebook_id}")).await.map_err(err)?;
        let rows = if v[0][0].is_array() { &v[0] } else { &v };
        Ok(rows.as_array().map(|a| a.iter().filter(|r| r[0].is_string()).cloned().collect()).unwrap_or_default())
    }

    /// Run one chat question. Return the formatted answer and the notebook title.
    async fn ask(&self, a: &ChatArg) -> Result<(String, String), String> {
        let n = self.notebook_full(&a.notebook).await?;
        let ids: Vec<String> = match &a.sources {
            Some(keys) => {
                let mut v = Vec::new();
                for k in keys {
                    v.push(self.source_of(&n, k).await?.id);
                }
                v
            }
            None => n.sources.iter().filter(|s| s.status == 2).map(|s| s.id.clone()).collect(),
        };
        if ids.is_empty() {
            return Err("the notebook has no ready sources".into());
        }
        let body = self.client.chat_raw(&n.id, &a.question, &ids).await.map_err(err)?;
        let (mut text, cites) = chat_answer_full(&body).ok_or_else(|| "the chat returned no answer text".to_string())?;
        if a.citations != Some(false) && !cites.is_empty() {
            text.push_str("\n\nSources:");
            for (i, c) in cites.iter().enumerate() {
                let title = n.sources.iter().find(|s| s.id == c.source_id).map(|s| s.title.as_str()).unwrap_or("?");
                let quote: String = c.quote.chars().take(200).collect();
                text.push_str(&format!("\n[{}] {title}: \"{}\"", i + 1, quote.replace('\n', " ")));
            }
        }
        Ok((text, n.title))
    }

    async fn source_of(&self, notebook: &NotebookRow, key: &str) -> Result<SourceRow, String> {
        pick(&notebook.sources, key, |s| &s.id, |s| &s.title, "source").cloned()
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct NotebookArg {
    /// Notebook title (part of it) or id (full id or its start).
    notebook: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CreateArg {
    title: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct RenameArg {
    notebook: String,
    title: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct DeleteArg {
    notebook: String,
    /// Set to true to delete.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct UrlArg {
    notebook: String,
    url: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct FileArg {
    notebook: String,
    /// Absolute path of a local file (pdf, txt, md, docx, pptx, audio or image).
    path: String,
}

fn content_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(str::to_lowercase).as_deref() {
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("md") => "text/markdown",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("m4a") => "audio/mp4",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        _ => "application/octet-stream",
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct TextArg {
    notebook: String,
    title: String,
    text: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SourceArg {
    notebook: String,
    /// Source title (part of it) or id (full id or its start).
    source: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SourceDeleteArg {
    notebook: String,
    source: String,
    /// Must be true to delete.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SourceRenameArg {
    notebook: String,
    source: String,
    title: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ChatArg {
    notebook: String,
    question: String,
    /// Source titles or ids. The answer uses only these sources. Default: all ready sources.
    sources: Option<Vec<String>>,
    /// Add the cited passages to the answer. Default true.
    citations: Option<bool>,
}

fn client_options() -> Value {
    json!([2, null, null, [1, null, null, null, null, null, null, null, null, null, [1]], [[1, 25, 4, 8, 10, 14, 2, 3, 6]]])
}

fn type_name(row: &Value) -> &'static str {
    match row[2].as_i64() {
        Some(1) => "audio",
        Some(2) => "report",
        Some(3) => "video",
        Some(4) => match row[9][1][0].as_i64() {
            Some(1) => "flashcards",
            Some(2) => "quiz",
            Some(4) => "mind_map",
            _ => "app",
        },
        Some(7) => "infographic",
        Some(8) => "slide_deck",
        Some(9) => "data_table",
        // Confirmed on live rows 2026-12-22.
        Some(10) => "sites",
        Some(12) => "comics",
        _ => "other",
    }
}

fn artifact_status(row: &Value) -> &'static str {
    match row[4].as_i64() {
        Some(1) => "pending",
        Some(2) => "in_progress",
        Some(3) => "completed",
        Some(4) => "failed",
        _ => "unknown",
    }
}

fn artifact_json(row: &Value) -> Value {
    json!({"id": row[0], "title": row[1], "type": type_name(row), "status": artifact_status(row)})
}

const BRIEFING: &str = "Create a comprehensive briefing document that includes an Executive Summary, detailed analysis of key themes, important quotes with context, and actionable insights.";
const STUDY_GUIDE: &str = "Create a comprehensive study guide that includes key concepts, short-answer practice questions, essay prompts for deeper exploration, and a glossary of important terms.";
const BLOG_POST: &str = "Write an engaging blog post that presents the key insights in an accessible, reader-friendly format. Include an attention-grabbing introduction, well-organized sections, and a compelling conclusion with takeaways.";

/// Build the CREATE_ARTIFACT payload for one artifact kind.
fn creation_params(a: &GenerateArg, notebook_id: &str, ids: &[String]) -> Result<Value, String> {
    let nested: Vec<Value> = ids.iter().map(|i| json!([[i]])).collect();
    let flat: Vec<Value> = ids.iter().map(|i| json!([i])).collect();
    let lang = a.language.clone().unwrap_or_else(|| "en".into());
    let instr = a.instructions.clone();
    let spec = match a.kind.as_str() {
        "audio" => {
            let opts = match a.audio_format.as_deref().unwrap_or("deep_dive") {
                "deep_dive" => json!([instr, 2, null, flat, lang, null, 1]),
                "brief" => json!([instr, null, null, flat, lang, null, 2]),
                "immersive" => {
                    let minutes = a.minutes.unwrap_or(5);
                    if ![5, 10, 20, 30, 40].contains(&minutes) {
                        return Err("minutes must be 5, 10, 20, 30 or 40".into());
                    }
                    json!([instr, null, null, flat, lang, null, 6, null, minutes])
                }
                other => return Err(format!("unknown audio_format '{other}'; use deep_dive, brief or immersive")),
            };
            json!([null, null, 1, nested, null, null, [null, opts]])
        }
        "video" => json!([null, null, 3, nested, null, null, null, null, [null, null, [flat, lang, instr, null, 1, 1]]]),
        "report" => {
            let format = a.report_format.as_deref().unwrap_or("briefing_doc");
            let (title, desc, base) = match format {
                "briefing_doc" => ("Briefing Doc", "Key insights and important quotes", BRIEFING),
                "study_guide" => ("Study Guide", "Short-answer quiz, essay questions, glossary", STUDY_GUIDE),
                "blog_post" => ("Blog Post", "Insightful takeaways in readable article format", BLOG_POST),
                "custom" => ("Custom Report", "Custom format", ""),
                other => return Err(format!("unknown report_format '{other}'")),
            };
            let prompt = match (format, &instr) {
                ("custom", Some(i)) => i.clone(),
                ("custom", None) => return Err("report_format=custom needs instructions".into()),
                (_, Some(i)) => format!("{base}\n\n{i}"),
                (_, None) => base.to_string(),
            };
            json!([null, null, 2, nested, null, null, null, [null, [title, desc, null, flat, lang, prompt, null, true]]])
        }
        "cinematic_video" => json!([null, null, 3, nested, null, null, null, null, [null, null, [flat, lang, instr, null, 3]]]),
        "data_table" => return Err("NotebookLM Studio no longer creates data tables; existing ones can still be downloaded".into()),
        "quiz" => json!([null, null, 4, nested, null, null, null, null, null, [null, [2, null, instr, null, null, null, null, [2, 2]]]]),
        "flashcards" => json!([null, null, 4, nested, null, null, null, null, null, [null, [1, null, instr, null, null, null, [2, 2]]]]),
        "mind_map" => json!([null, null, 4, nested, null, null, null, null, null, [null, [4, null, instr]]]),
        "infographic" => json!([null, null, 7, nested, null, null, null, null, null, null, null, null, null, null, [[instr, lang, null, 1, 2, 1]]]),
        "slide_deck" => json!([null, null, 8, nested, null, null, null, null, null, null, null, null, null, null, null, null, [[instr, lang, 1, 1]]]),
        "sites" => {
            let mut spec = vec![Value::Null; 25];
            spec[2] = json!(10);
            spec[3] = json!(nested);
            spec[24] = json!([null, null, null, null, null, [1, instr, lang]]);
            Value::Array(spec)
        }
        "comics" => {
            let style = match a.comic_style.as_deref().unwrap_or("default") {
                "default" => 6,
                "watercolor" => 1,
                "kawaii" => 2,
                "fantasy" => 3,
                other => return Err(format!("unknown comic_style '{other}'; use default, watercolor, kawaii or fantasy")),
            };
            let portrait = match a.orientation.as_deref().unwrap_or("landscape") {
                "landscape" => 0,
                "portrait" => 1,
                other => return Err(format!("unknown orientation '{other}'; use landscape or portrait")),
            };
            let length = match a.length.as_deref().unwrap_or("medium") {
                "one_page" => 1,
                "medium" => 2,
                "long" => 3,
                other => return Err(format!("unknown length '{other}'; use one_page, medium or long")),
            };
            let mut spec = vec![Value::Null; 39];
            spec[2] = json!(12);
            spec[3] = json!(nested);
            spec[38] = json!([[instr, lang, style, null, null, null, portrait, length]]);
            Value::Array(spec)
        }
        other => return Err(format!("unknown kind '{other}'; use audio, video, cinematic_video, report, quiz, flashcards, mind_map, infographic, slide_deck, sites or comics")),
    };
    Ok(json!([client_options(), notebook_id, spec]))
}

/// Return the download URL and the file extension of a finished artifact.
fn download_target(row: &Value, fmt: Option<&str>) -> Result<(String, &'static str), String> {
    let media = |list: &Value| {
        list.as_array().and_then(|l| {
            l.iter()
                .find(|m| m[1].as_i64() == Some(4))
                .or_else(|| l.first())
                .and_then(|m| m[0].as_str())
                .map(str::to_string)
        })
    };
    match type_name(row) {
        "audio" => media(&row[6][5]).map(|u| (u, "m4a")).ok_or_else(|| "no audio URL yet".into()),
        "video" => media(&row[8][4]).map(|u| (u, "mp4")).ok_or_else(|| "no video URL yet".into()),
        "infographic" => row[14][2][0][1][0].as_str().map(|u| (u.to_string(), "png")).ok_or_else(|| "no image URL yet".into()),
        "slide_deck" => {
            let (pos, ext) = if fmt == Some("pptx") { (4, "pptx") } else { (3, "pdf") };
            row[16][pos].as_str().map(|u| (u.to_string(), ext)).ok_or_else(|| "no slide deck URL yet".into())
        }
        "sites" => row[24][3].as_str().map(|u| (u.to_string(), "html")).ok_or_else(|| "no site URL yet".into()),
        "comics" => row[38][3].as_str().map(|u| (u.to_string(), "pdf")).ok_or_else(|| "no comic URL yet".into()),
        other => Err(format!("download is not supported for '{other}'")),
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct GenerateArg {
    notebook: String,
    /// audio, video, cinematic_video, report, quiz, flashcards, mind_map, infographic, slide_deck, sites or comics.
    kind: String,
    /// More instructions, or the topic of the artifact.
    instructions: Option<String>,
    /// Language code of the output. Default "en". Example: "uk".
    language: Option<String>,
    /// For kind=report: briefing_doc (default), study_guide, blog_post or custom. Custom needs instructions.
    report_format: Option<String>,
    /// Source titles or ids to use. Default: all ready sources.
    sources: Option<Vec<String>>,
    /// For kind=audio: deep_dive (default), brief or immersive (music and soundscapes, beta).
    audio_format: Option<String>,
    /// For audio_format=immersive: 5 (default), 10, 20, 30 or 40.
    minutes: Option<u8>,
    /// For kind=comics: default, watercolor, kawaii or fantasy.
    comic_style: Option<String>,
    /// For kind=comics: landscape (default) or portrait.
    orientation: Option<String>,
    /// For kind=comics: one_page, medium (default) or long.
    length: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StudioListArg {
    notebook: String,
    /// Artifact title or id. If set, the tool shows only that artifact.
    artifact: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StudioDownloadArg {
    notebook: String,
    /// Artifact title (substring) or id.
    artifact: String,
    /// Path of the output file. For a folder or an empty value, the tool uses the artifact title as the file name.
    path: Option<String>,
    /// slide_deck: pdf (default) or pptx. quiz, flashcards and mind_map: md (default) or json.
    format: Option<String>,
    /// Replace a file that already exists at `path`. Default false.
    overwrite: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct StudioDeleteArg {
    notebook: String,
    artifact: String,
    /// Must be true to delete.
    confirm: Option<bool>,
}

fn json_text(v: Value) -> Res {
    serde_json::to_string_pretty(&v).map_err(err)
}

/// A passage that supports the answer.
#[derive(Debug, Clone)]
struct Citation {
    source_id: String,
    quote: String,
}

fn first_string(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s),
        Value::Array(a) => a.iter().find_map(first_string),
        _ => None,
    }
}

/// Return the last non-empty answer text of a chat response, with the cited passages of the same chunk.
fn chat_answer_full(body: &str) -> Option<(String, Vec<Citation>)> {
    let mut best = None;
    for line in body.lines() {
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(line) else { continue };
        for it in &items {
            if it[0] == "wrb.fr" {
                if let Some(inner) = it[2].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) {
                    if let Some(t) = inner[0][0].as_str().filter(|t| !t.is_empty()) {
                        let cites = inner[0][4][3]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|c| {
                                        Some(Citation {
                                            source_id: c[1][5][0][0][0].as_str()?.to_string(),
                                            quote: first_string(&c[1][4]).unwrap_or("").to_string(),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        best = Some((t.to_string(), cites));
                    }
                }
            }
        }
    }
    best
}

fn chat_answer(body: &str) -> Option<String> {
    chat_answer_full(body).map(|(a, _)| a)
}

#[tool_router(router = core_tools, vis = "pub(crate)")]
impl Server {
    #[tool(description = "List notebooks (most recently viewed first).")]
    async fn notebook_list(&self) -> Res {
        let n = self.notebooks().await?;
        json_text(Value::Array(n.iter().map(|n| notebook_json(n, false)).collect()))
    }

    #[tool(description = "Get one notebook with its sources.")]
    async fn notebook_get(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        json_text(notebook_json(&self.notebook_full(&a.notebook).await?, true))
    }

    #[tool(description = "Create an empty notebook.")]
    async fn notebook_create(&self, Parameters(a): Parameters<CreateArg>) -> Res {
        let v = self.client.call("CCqFvf", &json!([a.title, null, null, template()]), "/").await.map_err(err)?;
        json_text(notebook_json(&parse_notebook(&v).ok_or("unexpected create response")?, false))
    }

    #[tool(description = "Rename a notebook.")]
    async fn notebook_rename(&self, Parameters(a): Parameters<RenameArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        self.client
            .call("s0tc2d", &json!([n.id, [[null, null, null, [null, a.title]]]]), "/")
            .await
            .map_err(err)?;
        Ok(format!("renamed {} to '{}'", short(&n.id), a.title))
    }

    #[tool(description = "Delete a notebook permanently. Requires confirm=true; without it only a preview is returned.")]
    async fn notebook_delete(&self, Parameters(a): Parameters<DeleteArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete '{}' ({}, {} sources). Call again with confirm=true.", n.title, short(&n.id), n.sources.len()));
        }
        self.client.call("WWINqb", &json!([[n.id], [2]]), "/").await.map_err(err)?;
        Ok(format!("deleted '{}'", n.title))
    }

    #[tool(description = "List the sources of a notebook with their processing status.")]
    async fn source_list(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        json_text(Value::Array(n.sources.iter().map(source_json).collect()))
    }

    #[tool(description = "Add a web page or YouTube video as a source.")]
    async fn source_add_url(&self, Parameters(a): Parameters<UrlArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let youtube = a.url.contains("youtube.com/") || a.url.contains("youtu.be/");
        let spec = if youtube {
            json!([null, null, null, null, null, null, null, [a.url], null, null, 1])
        } else {
            json!([null, null, [a.url], null, null, null, null, null, null, null, 1])
        };
        let v = self
            .client
            .call("izAoDd", &json!([[spec], n.id, template()]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        json_text(parse_source(&v[0][0]).map(|s| source_json(&s)).unwrap_or(v))
    }

    #[tool(description = "Upload a local file as a source.")]
    async fn source_add_file(&self, Parameters(a): Parameters<FileArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let path = std::path::PathBuf::from(&a.path);
        let name = path.file_name().and_then(|f| f.to_str()).ok_or("invalid file path")?.to_string();
        let canonical = path.canonicalize().map_err(err)?;
        if canonical.starts_with(crate::session::data_dir().canonicalize().unwrap_or_default()) {
            return Err("refusing to upload files from the notebooklm-rs data folder (it holds the session cookies)".into());
        }
        let size = std::fs::metadata(&canonical).map_err(err)?.len();
        if size > MAX_UPLOAD {
            return Err(format!("the file is {} MB; the upload limit is {} MB", size >> 20, MAX_UPLOAD >> 20));
        }
        let bytes = std::fs::read(&canonical).map_err(err)?;
        let id = self.client.upload_file(&n.id, &name, content_type(&path), bytes).await.map_err(err)?;
        Ok(format!("uploaded '{name}' as source {}; it is processed in the background (check source_list)", short(&id)))
    }

    #[tool(description = "Add pasted text as a source.")]
    async fn source_add_text(&self, Parameters(a): Parameters<TextArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let spec = json!([null, [a.title, a.text], null, 2, null, null, null, null, null, null, 1]);
        let v = self
            .client
            .call("izAoDd", &json!([[spec], n.id, template()]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        json_text(parse_source(&v[0][0]).map(|s| source_json(&s)).unwrap_or(v))
    }

    #[tool(description = "Rename a source.")]
    async fn source_rename(&self, Parameters(a): Parameters<SourceRenameArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        self.client
            .call("b7Wfje", &json!([null, [s.id], [[[a.title]]]]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        Ok(format!("renamed source {} to '{}'", short(&s.id), a.title))
    }

    #[tool(description = "Delete a source permanently. Requires confirm=true; without it only a preview is returned.")]
    async fn source_delete(&self, Parameters(a): Parameters<SourceDeleteArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let s = self.source_of(&n, &a.source).await?;
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete source '{}' ({}). Call again with confirm=true.", s.title, short(&s.id)));
        }
        self.client
            .call("tGMBJ", &json!([[[s.id]]]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        Ok(format!("deleted source '{}'", s.title))
    }

    #[tool(description = "Ask a question about the notebook sources. Returns the answer followed by the cited passages (set citations=false to omit them).")]
    async fn chat_ask(&self, Parameters(a): Parameters<ChatArg>) -> Res {
        let (text, _) = self.ask(&a).await?;
        Ok(text)
    }

    #[tool(description = "Generate a studio artifact (audio, video, report, quiz, flashcards, mind_map, infographic, slide_deck, sites, comics). Returns immediately; poll studio_status.")]
    async fn studio_generate(&self, Parameters(a): Parameters<GenerateArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let ids: Vec<String> = match &a.sources {
            Some(keys) => {
                let mut v = Vec::new();
                for k in keys {
                    v.push(self.source_of(&n, k).await?.id);
                }
                v
            }
            None => n.sources.iter().filter(|s| s.status == 2).map(|s| s.id.clone()).collect(),
        };
        if ids.is_empty() {
            return Err("the notebook has no ready sources".into());
        }
        let params = creation_params(&a, &n.id, &ids)?;
        let v = self.client.call("R7cb6c", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(json!({"started": a.kind, "response": v}))
    }

    #[tool(description = "List studio artifacts of a notebook with their status (pending, in_progress, completed, failed).")]
    async fn studio_status(&self, Parameters(a): Parameters<StudioListArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let rows: Vec<Value> = match &a.artifact {
            Some(k) => vec![pick(&rows, k, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone()],
            None => rows,
        };
        json_text(Value::Array(rows.iter().map(artifact_json).collect()))
    }

    #[tool(description = "Download a finished artifact: audio (m4a), video (mp4), infographic (png), slide_deck (pdf or pptx), sites (html), comics (pdf), report (md), data_table (csv), quiz/flashcards/mind_map (md or json).")]
    async fn studio_download(&self, Parameters(a): Parameters<StudioDownloadArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        self.save_artifact(&n.id, &row, a.path, a.format.as_deref(), a.overwrite == Some(true)).await
    }

    #[tool(description = "Delete a studio artifact permanently. Requires confirm=true; without it only a preview is returned.")]
    async fn studio_delete(&self, Parameters(a): Parameters<StudioDeleteArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let rows = self.artifact_rows(&n.id).await?;
        let row = pick(&rows, &a.artifact, |r| r[0].as_str().unwrap_or(""), |r| r[1].as_str().unwrap_or(""), "artifact")?.clone();
        let id = row[0].as_str().unwrap_or("");
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete {} '{}'. Call again with confirm=true.", type_name(&row), row[1].as_str().unwrap_or("")));
        }
        self.client.call("V5N4be", &json!([[2], id]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("deleted '{}'", row[1].as_str().unwrap_or("")))
    }
}

#[tool_handler(router = Self::all_tools(), instructions = r#"Rules for this NotebookLM server.
Find: tools take a title substring or an id prefix. Call notebook_list only when the title is unknown; on an "ambiguous" error, pick from the names it lists. Unknown notebook: notebook_describe first; source_describe before source_read.
Ask, cheapest first:
1. source_search (limit, sources): facts, quotes, "where is X". It generates nothing.
2. chat_ask: grounded answer. Narrow `sources`; set citations=false when passages are not needed. Every call is a new conversation, so make each question self-contained.
3. chat_start + chat_status: many sources or long answers. Poll with gaps, not in a tight loop.
4. cross_notebook_query: always pass `notebooks` (the default is the 5 most recent).
source_read: set max_chars unless the full text is required.
Answers cover only the sources: name them, do not present them as verified beyond that.
Add sources: several URLs in one source_add_urls, then source_wait before the first question.
Studio and research use quota: generate only what the user asked for; set `language` to the user's language code; server_info shows quota. Poll studio_status minutes apart. research_start is fast by default, deep only on request; show research_status results before research_import.
Tools marked shape-only in docs/FEATURES.md (Drive, audio, video, slides, deep research, invite, export, retry, label_generate, source_refresh) never ran on a live account: say so and check the result.
Safety: *_delete, share_*, studio_export and label_generate scope=all first run without confirm and return a preview; set confirm=true only after the user explicitly agrees. chat_configure and note_save persist in the notebook: use them only on request and reset chat_configure to default afterwards.
"Not signed in": do not retry; give the user the sign-in steps from the error message."#)]
impl ServerHandler for Server {}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<(String, String)> {
        vec![("aaaa1111".into(), "Rust docs".into()), ("bbbb2222".into(), "Rust & Rig docs".into()), ("cccc3333".into(), "Cooking".into())]
    }

    #[test]
    fn pick_prefers_exact_then_unique_substring_and_reports_ambiguity() {
        let it = items();
        let by = |k: &str| pick(&it, k, |t| &t.0, |t| &t.1, "notebook").map(|t| t.0.clone());
        assert_eq!(by("bbbb2222").unwrap(), "bbbb2222");
        assert_eq!(by("cccc").unwrap(), "cccc3333");
        assert_eq!(by("rust docs").unwrap(), "aaaa1111");
        assert_eq!(by("cook").unwrap(), "cccc3333");
        assert!(by("rust").unwrap_err().contains("ambiguous"));
        assert!(by("nothing").unwrap_err().contains("not found"));
    }

    #[test]
    fn chat_answer_takes_the_last_non_empty_text() {
        let a = r#"[["wrb.fr",null,"[[\"\",null,[\"c\"]]]"]]"#;
        let b = r#"[["wrb.fr",null,"[[\"The word is pineapple.\",null,[\"c\"]]]"]]"#;
        let body = format!("{a}\n{b}\n[[\"e\",1]]\n");
        assert_eq!(chat_answer(&body).as_deref(), Some("The word is pineapple."));
        assert_eq!(chat_answer(&format!("{a}\n")), None);
    }

    fn gen_arg(kind: &str, instr: Option<&str>, fmt: Option<&str>) -> GenerateArg {
        GenerateArg { notebook: "n".into(), kind: kind.into(), instructions: instr.map(Into::into), language: None, report_format: fmt.map(Into::into), sources: None, audio_format: None, minutes: None, comic_style: None, orientation: None, length: None }
    }

    #[test]
    fn creation_params_match_the_recorded_wire_shapes() {
        let ids = vec!["S1".to_string()];
        let audio = creation_params(&gen_arg("audio", None, None), "NB", &ids).unwrap();
        assert_eq!(audio[2], json!([null, null, 1, [[["S1"]]], null, null, [null, [null, 2, null, [["S1"]], "en", null, 1]]]));
        let slides = creation_params(&gen_arg("slide_deck", Some("I"), None), "NB", &ids).unwrap();
        assert_eq!(slides[2][16], json!([["I", "en", 1, 1]]));
        let custom = creation_params(&gen_arg("report", None, Some("custom")), "NB", &ids);
        assert!(custom.unwrap_err().contains("needs instructions"));
        assert!(creation_params(&gen_arg("podcast", None, None), "NB", &ids).is_err());
        assert!(creation_params(&gen_arg("data_table", None, None), "NB", &ids).is_err());

        let mut immersive = gen_arg("audio", None, None);
        immersive.audio_format = Some("immersive".into());
        immersive.minutes = Some(20);
        let p = creation_params(&immersive, "NB", &ids).unwrap();
        assert_eq!(p[2][6], json!([null, [null, null, null, [["S1"]], "en", null, 6, null, 20]]));

        let sites = creation_params(&gen_arg("sites", Some("I"), None), "NB", &ids).unwrap();
        assert_eq!((sites[2].as_array().unwrap().len(), &sites[2][2]), (25, &json!(10)));
        assert_eq!(sites[2][24], json!([null, null, null, null, null, [1, "I", "en"]]));

        let comics = creation_params(&gen_arg("comics", None, None), "NB", &ids).unwrap();
        assert_eq!((comics[2].as_array().unwrap().len(), &comics[2][2]), (39, &json!(12)));
        assert_eq!(comics[2][38], json!([[null, "en", 6, null, null, null, 0, 2]]));
    }

    #[test]
    fn artifact_rows_are_classified() {
        let quiz = json!(["id", "t", 4, null, 3, null, null, null, null, [null, [2]]]);
        assert_eq!(type_name(&quiz), "quiz");
        assert_eq!(artifact_status(&quiz), "completed");
        for (code, pos, kind, ext) in [(10, 24, "sites", "html"), (12, 38, "comics", "pdf")] {
            let mut row = vec![Value::Null; 39];
            row[2] = json!(code);
            row[pos] = json!([null, null, null, "https://x.test/f"]);
            let row = Value::Array(row);
            assert_eq!(type_name(&row), kind);
            assert_eq!(download_target(&row, None).unwrap(), ("https://x.test/f".to_string(), ext));
        }
        let source = json!([["sid"], "Colors", [null, 15, null, null, 4, null, 1, [ "https://x.test" ]], [null, 2]]);
        let s = parse_source(&source).unwrap();
        assert_eq!((s.status, s.url.as_deref()), (2, Some("https://x.test")));
    }
}
