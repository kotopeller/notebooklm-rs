//! Tools for research, sharing, labels and collections. A label groups sources in one notebook. A collection groups notebooks in the account.
use super::*;

fn opts() -> Value {
    json!([2, null, null, [1, null, null, null, null, null, null, null, null, null, [1]]])
}

fn collection_opts() -> Value {
    json!([2, null, null, [1, null, null, null, null, null, null, null, null, null, [1, 3]]])
}

// ---- research

#[derive(Deserialize, schemars::JsonSchema)]
struct ResearchStartArg {
    notebook: String,
    query: String,
    /// web (default) or drive.
    source: Option<String>,
    /// fast (default) or deep. Deep works only with web.
    mode: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ResearchTaskArg {
    notebook: String,
    /// Id of the research task. Default: the newest task.
    task: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ResearchImportArg {
    notebook: String,
    task: Option<String>,
    /// Import only these result URLs. Default: all web results.
    urls: Option<Vec<String>>,
}

fn research_tasks(v: &Value) -> Vec<Value> {
    v[0].as_array()
        .map(|a| {
            a.iter()
                .filter(|t| t[0].is_string())
                .map(|t| {
                    let results: Vec<Value> = t[1][3][0]
                        .as_array()
                        .map(|r| r.iter().map(|x| json!({"url": x[0], "title": x[1], "description": x[2]})).collect())
                        .unwrap_or_default();
                    json!({
                        "task_id": t[0],
                        "query": t[1][1][0],
                        "source": if t[1][1][1] == 2 { "drive" } else { "web" },
                        "status": match t[1][4].as_i64() { Some(2) => "completed", Some(6) => "completed", Some(1) => "running", _ => "unknown" },
                        "summary": t[1][3][1],
                        "results": results,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// ---- sharing

#[derive(Deserialize, schemars::JsonSchema)]
struct PublicArg {
    notebook: String,
    /// true turns the public link on. false turns it off.
    public: bool,
    /// Set to true to turn the public link on.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ShareUserArg {
    notebook: String,
    email: String,
    /// editor or viewer.
    permission: Option<String>,
    /// Send the invitation email. Default true.
    notify: Option<bool>,
    message: Option<String>,
    /// Set to true. The invitation gives the person access to the notebook.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ShareRemoveArg {
    notebook: String,
    email: String,
    confirm: Option<bool>,
}

fn share_params(nb: &str, email: &str, permission: i64, notify: bool, block: Value) -> Value {
    json!([[[nb, [[email, null, permission]], null, block]], if notify { 1 } else { 0 }, null, [2]])
}

fn share_json(v: &Value) -> Value {
    let users: Vec<Value> = v[0]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|u| {
                    let perm = match u[1].as_i64() { Some(1) => "owner", Some(2) => "editor", Some(3) => "viewer", _ => "unknown" };
                    json!({"email": u[0], "permission": perm, "name": u[3][0]})
                })
                .collect()
        })
        .unwrap_or_default();
    json!({"public_link": v[1][0].as_bool().unwrap_or(false), "users": users})
}

// ---- labels and collections

#[derive(Deserialize, schemars::JsonSchema)]
struct LabelCreateArg {
    notebook: String,
    name: String,
    emoji: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LabelGenerateArg {
    notebook: String,
    /// unlabeled (default) labels only the sources that have no label. all replaces every label.
    scope: Option<String>,
    /// Set to true for scope=all.
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LabelEditArg {
    notebook: String,
    /// Label name or id.
    label: String,
    new_name: Option<String>,
    emoji: Option<String>,
    /// Sources (titles or ids) to put under this label.
    add_sources: Option<Vec<String>>,
    /// Sources to remove from this label. The sources stay in the notebook.
    remove_sources: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LabelDeleteArg {
    notebook: String,
    label: String,
    confirm: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CollectionCreateArg {
    name: String,
    /// Notebooks (titles or ids) to put in the new collection.
    notebooks: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CollectionEditArg {
    /// Collection name or id.
    collection: String,
    new_name: Option<String>,
    add_notebooks: Option<Vec<String>>,
    remove_notebooks: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CollectionDeleteArg {
    collection: String,
    confirm: Option<bool>,
}

fn named_rows(v: &Value, list: &Value) -> Vec<Value> {
    let _ = v;
    list.as_array()
        .map(|a| {
            a.iter()
                .filter(|r| r[2].is_string())
                .map(|r| json!({"name": r[0], "id": r[2], "emoji": r[3], "members": r[1]}))
                .collect()
        })
        .unwrap_or_default()
}

impl Server {
    async fn labels(&self, nb: &str) -> Result<Vec<Value>, String> {
        let v = self.client.call("I3xc3c", &json!([opts(), nb]), &format!("/notebook/{nb}")).await.map_err(err)?;
        Ok(v[0]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|r| r[2].is_string())
                    .map(|r| {
                        let ids: Vec<Value> = r[1].as_array().map(|s| s.iter().map(|x| x[0].clone()).collect()).unwrap_or_default();
                        json!({"name": r[0], "id": r[2], "emoji": r[3], "source_ids": ids})
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn collections(&self) -> Result<Vec<Value>, String> {
        let v = self.client.call("I3xc3c", &json!([collection_opts(), null, 3]), "/").await.map_err(err)?;
        Ok(named_rows(&v, &v[1]))
    }

    async fn latest_research(&self, notebook_id: &str, task: &Option<String>) -> Result<Value, String> {
        let v = self.client.call("e3bVqc", &json!([null, null, notebook_id]), &format!("/notebook/{notebook_id}")).await.map_err(err)?;
        let tasks = research_tasks(&v);
        match task {
            Some(id) => {
                let hits: Vec<Value> = tasks
                    .into_iter()
                    .filter(|t| t["task_id"].as_str().is_some_and(|x| x == id.as_str() || (!id.is_empty() && x.starts_with(id.as_str()))))
                    .collect();
                match hits.iter().find(|t| t["task_id"] == id.as_str()) {
                    Some(exact) => Ok(exact.clone()),
                    None if hits.len() == 1 => Ok(hits[0].clone()),
                    None if hits.is_empty() => Err(format!("research task '{id}' not found")),
                    None => Err(format!("research task '{id}' is ambiguous")),
                }
            }
            None => tasks.into_iter().next().ok_or_else(|| "this notebook has no research tasks".to_string()),
        }
    }
}

#[tool_router(router = manage_tools, vis = "pub(crate)")]
impl Server {
    #[tool(description = "Start web or Drive research in a notebook (fast or deep). Poll with research_status, then research_import.")]
    async fn research_start(&self, Parameters(a): Parameters<ResearchStartArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let source = match a.source.as_deref().unwrap_or("web") {
            "web" => 1,
            "drive" => 2,
            other => return Err(format!("unknown source '{other}'; use web or drive")),
        };
        let path = format!("/notebook/{}", n.id);
        let v = match a.mode.as_deref().unwrap_or("fast") {
            "fast" => self.client.call("Ljjv0c", &json!([[a.query, source], null, 1, n.id]), &path).await,
            "deep" if source == 1 => self.client.call("QA9ei", &json!([null, [1], [a.query, source], 5, n.id]), &path).await,
            "deep" => return Err("deep research supports web only".into()),
            other => return Err(format!("unknown mode '{other}'; use fast or deep")),
        }
        .map_err(err)?;
        json_text(json!({"started": true, "task_id": v[0], "response": v}))
    }

    #[tool(description = "Show research tasks of a notebook: status, summary and found sources.")]
    async fn research_status(&self, Parameters(a): Parameters<ResearchTaskArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        json_text(self.latest_research(&n.id, &a.task).await?)
    }

    #[tool(description = "Cancel a running research task.")]
    async fn research_cancel(&self, Parameters(a): Parameters<ResearchTaskArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let t = self.latest_research(&n.id, &a.task).await?;
        let id = t["task_id"].as_str().unwrap_or("").to_string();
        self.client.call("Zbrupe", &json!([null, null, id]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("cancelled research {}", short(&id)))
    }

    #[tool(description = "Import the web results of a finished research task as notebook sources.")]
    async fn research_import(&self, Parameters(a): Parameters<ResearchImportArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let t = self.latest_research(&n.id, &a.task).await?;
        if t["status"] != "completed" {
            return Err("the research task is not completed yet".into());
        }
        let entries: Vec<Value> = t["results"]
            .as_array()
            .map(|r| {
                r.iter()
                    .filter(|x| x["url"].is_string())
                    .filter(|x| a.urls.as_ref().is_none_or(|u| u.iter().any(|w| x["url"].as_str() == Some(w.as_str()))))
                    .map(|x| json!([null, null, [x["url"], x["title"]], null, null, null, null, null, null, null, 2]))
                    .collect()
            })
            .unwrap_or_default();
        if entries.is_empty() {
            return Err("no importable web results".into());
        }
        let count = entries.len();
        let v = self
            .client
            .call("LBwxtb", &json!([null, [1], t["task_id"], n.id, entries]), &format!("/notebook/{}", n.id))
            .await
            .map_err(err)?;
        json_text(json!({"requested": count, "response_rows": v[0].as_array().map(|r| r.len())}))
    }

    #[tool(description = "Show who has access to a notebook and whether the public link is on.")]
    async fn share_status(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let v = self.client.call("JFMDGd", &json!([n.id, [2]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(share_json(&v))
    }

    #[tool(description = "Turn the public link of a notebook on or off. Enabling requires confirm=true.")]
    async fn share_set_public(&self, Parameters(a): Parameters<PublicArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        if a.public && a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: anyone with the link would be able to open '{}'. Call again with confirm=true.", n.title));
        }
        let flag = if a.public { 1 } else { 0 };
        let params = json!([[[n.id, null, [flag], [flag, ""]]], 1, null, [2]]);
        self.client.call("QDyure", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("public link for '{}' is now {}", n.title, if a.public { "on" } else { "off" }))
    }

    #[tool(description = "Give a person access to a notebook (editor or viewer); sends an invitation. Requires confirm=true.")]
    async fn share_set_user(&self, Parameters(a): Parameters<ShareUserArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let permission = match a.permission.as_deref().unwrap_or("viewer") {
            "editor" => 2,
            "viewer" => 3,
            other => return Err(format!("unknown permission '{other}'; use editor or viewer")),
        };
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would give {} {} access to '{}'. Call again with confirm=true.", a.email, a.permission.as_deref().unwrap_or("viewer"), n.title));
        }
        let msg = a.message.unwrap_or_default();
        let block = json!([if msg.is_empty() { 1 } else { 0 }, msg]);
        let params = share_params(&n.id, &a.email, permission, a.notify.unwrap_or(true), block);
        self.client.call("QDyure", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("{} can now access '{}'", a.email, n.title))
    }

    #[tool(description = "Remove a person's access to a notebook. Requires confirm=true.")]
    async fn share_remove_user(&self, Parameters(a): Parameters<ShareRemoveArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would remove {} from '{}'. Call again with confirm=true.", a.email, n.title));
        }
        let params = share_params(&n.id, &a.email, 4, false, json!([0, ""]));
        self.client.call("QDyure", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("removed {} from '{}'", a.email, n.title))
    }

    #[tool(description = "List the labels (topic groups) of a notebook with the sources under each.")]
    async fn label_list(&self, Parameters(a): Parameters<NotebookArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        json_text(Value::Array(self.labels(&n.id).await?))
    }

    #[tool(description = "Create a label in a notebook.")]
    async fn label_create(&self, Parameters(a): Parameters<LabelCreateArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let params = json!([opts(), n.id, null, null, null, [[a.name, a.emoji.unwrap_or_default()]]]);
        let v = self.client.call("agX4Bc", &params, &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(v[1][0].clone())
    }

    #[tool(description = "Let NotebookLM group sources into labels automatically. scope=all replaces every label and requires confirm=true.")]
    async fn label_generate(&self, Parameters(a): Parameters<LabelGenerateArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let all = match a.scope.as_deref().unwrap_or("unlabeled") {
            "unlabeled" => false,
            "all" => true,
            other => return Err(format!("unknown scope '{other}'")),
        };
        if all && a.confirm != Some(true) {
            return Ok("needs_confirmation: scope=all replaces every existing label with new ones. Call again with confirm=true.".into());
        }
        self.client.call("agX4Bc", &json!([opts(), n.id, null, null, [all]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        json_text(Value::Array(self.labels(&n.id).await?))
    }

    #[tool(description = "Rename a label, set its emoji, or move sources into or out of it.")]
    async fn label_edit(&self, Parameters(a): Parameters<LabelEditArg>) -> Res {
        let n = self.notebook_full(&a.notebook).await?;
        let labels = self.labels(&n.id).await?;
        let label = pick(&labels, &a.label, |l| l["id"].as_str().unwrap_or(""), |l| l["name"].as_str().unwrap_or(""), "label")?.clone();
        let id = label["id"].as_str().unwrap_or("").to_string();
        let path = format!("/notebook/{}", n.id);
        if a.new_name.is_some() || a.emoji.is_some() {
            let name = a.new_name.clone().unwrap_or_else(|| label["name"].as_str().unwrap_or("").to_string());
            let emoji = a.emoji.clone().unwrap_or_else(|| label["emoji"].as_str().unwrap_or("").to_string());
            self.client.call("le8sX", &json!([opts(), n.id, id, [[[name, emoji]]]]), &path).await.map_err(err)?;
        }
        for key in a.add_sources.iter().flatten() {
            let s = self.source_of(&n, key).await?;
            self.client.call("le8sX", &json!([opts(), n.id, id, [[null, [[s.id]]]]]), &path).await.map_err(err)?;
        }
        for key in a.remove_sources.iter().flatten() {
            let s = self.source_of(&n, key).await?;
            self.client.call("le8sX", &json!([opts(), n.id, id, [[null, null, [[s.id]]]]]), &path).await.map_err(err)?;
        }
        json_text(Value::Array(self.labels(&n.id).await?))
    }

    #[tool(description = "Delete a label (its sources stay in the notebook). Requires confirm=true.")]
    async fn label_delete(&self, Parameters(a): Parameters<LabelDeleteArg>) -> Res {
        let n = self.notebook(&a.notebook).await?;
        let labels = self.labels(&n.id).await?;
        let label = pick(&labels, &a.label, |l| l["id"].as_str().unwrap_or(""), |l| l["name"].as_str().unwrap_or(""), "label")?.clone();
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete label '{}'. Call again with confirm=true.", label["name"].as_str().unwrap_or("")));
        }
        self.client.call("GyzE7e", &json!([opts(), n.id, [label["id"]]]), &format!("/notebook/{}", n.id)).await.map_err(err)?;
        Ok(format!("deleted label '{}'", label["name"].as_str().unwrap_or("")))
    }

    #[tool(description = "List collections (account-level groups of notebooks).")]
    async fn collection_list(&self) -> Res {
        json_text(Value::Array(self.collections().await?))
    }

    #[tool(description = "Create a collection, optionally with notebooks.")]
    async fn collection_create(&self, Parameters(a): Parameters<CollectionCreateArg>) -> Res {
        let before: Vec<String> = self.collections().await?.iter().filter_map(|c| c["id"].as_str().map(str::to_string)).collect();
        let opts_create = json!([2, null, [1], [1, null, null, null, null, null, null, null, null, null, [1, 3]]]);
        self.client.call("agX4Bc", &json!([opts_create, null, null, null, null, [[a.name]], 3]), "/").await.map_err(err)?;
        let created = self
            .collections()
            .await?
            .into_iter()
            .find(|c| c["name"] == a.name.as_str() && c["id"].as_str().is_some_and(|id| !before.iter().any(|b| b == id)))
            .ok_or("the collection was not found after creation")?;
        let id = created["id"].as_str().unwrap_or("").to_string();
        for key in a.notebooks.iter().flatten() {
            let n = self.notebook(key).await?;
            self.client.call("le8sX", &json!([collection_opts(), null, id, [[null, null, null, [[n.id]]], []], 3]), "/").await.map_err(err)?;
        }
        json_text(created)
    }

    #[tool(description = "Rename a collection or add and remove notebooks.")]
    async fn collection_edit(&self, Parameters(a): Parameters<CollectionEditArg>) -> Res {
        let cols = self.collections().await?;
        let col = pick(&cols, &a.collection, |c| c["id"].as_str().unwrap_or(""), |c| c["name"].as_str().unwrap_or(""), "collection")?.clone();
        let id = col["id"].as_str().unwrap_or("").to_string();
        if let Some(name) = &a.new_name {
            self.client.call("le8sX", &json!([collection_opts(), null, id, [[[name]]], 3]), "/").await.map_err(err)?;
        }
        for key in a.add_notebooks.iter().flatten() {
            let n = self.notebook(key).await?;
            self.client.call("le8sX", &json!([collection_opts(), null, id, [[null, null, null, [[n.id]]], []], 3]), "/").await.map_err(err)?;
        }
        for key in a.remove_notebooks.iter().flatten() {
            let n = self.notebook(key).await?;
            self.client.call("le8sX", &json!([collection_opts(), null, id, [[null, null, null, null, [[n.id]]], []], 3]), "/").await.map_err(err)?;
        }
        let after = self.collections().await?;
        json_text(after.into_iter().find(|c| c["id"] == id.as_str()).unwrap_or(Value::Null))
    }

    #[tool(description = "Delete a collection (notebooks are kept). Requires confirm=true.")]
    async fn collection_delete(&self, Parameters(a): Parameters<CollectionDeleteArg>) -> Res {
        let cols = self.collections().await?;
        let col = pick(&cols, &a.collection, |c| c["id"].as_str().unwrap_or(""), |c| c["name"].as_str().unwrap_or(""), "collection")?.clone();
        if a.confirm != Some(true) {
            return Ok(format!("needs_confirmation: would delete collection '{}'. Call again with confirm=true.", col["name"].as_str().unwrap_or("")));
        }
        self.client.call("GyzE7e", &json!([collection_opts(), null, [col["id"]], 3]), "/").await.map_err(err)?;
        Ok(format!("deleted collection '{}'", col["name"].as_str().unwrap_or("")))
    }
}
