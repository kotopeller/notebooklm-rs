//! Chat questions that run in the background, and questions to several notebooks.
use super::*;

#[derive(Clone)]
pub(crate) enum TaskState {
    Running,
    Done(String),
    Failed(String),
    Cancelled,
}

pub(crate) struct ChatTask {
    notebook: String,
    question: String,
    state: TaskState,
    handle: Option<tokio::task::AbortHandle>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct TaskArg {
    /// Task id from chat_start. Default: the newest task.
    task: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CrossArg {
    question: String,
    /// Notebooks (titles or ids) to ask. Default: the notebooks that you opened last.
    notebooks: Option<Vec<String>>,
    /// If `notebooks` is empty: the number of recent notebooks to ask. Default 5. Maximum 10.
    limit: Option<usize>,
}

impl Server {
    fn set_state(&self, id: &str, state: TaskState) {
        if let Some(t) = self.tasks.lock().unwrap().get_mut(id) {
            if !matches!(t.state, TaskState::Cancelled) {
                t.state = state;
            }
        }
    }

    fn latest_task(&self, wanted: &Option<String>) -> Result<String, String> {
        let tasks = self.tasks.lock().unwrap();
        match wanted {
            Some(id) if tasks.contains_key(id.as_str()) => Ok(id.clone()),
            Some(id) => {
                let hits: Vec<&String> = tasks.keys().filter(|k| !id.is_empty() && k.starts_with(id.as_str())).collect();
                match hits.len() {
                    1 => Ok(hits[0].clone()),
                    0 => Err(format!("chat task '{id}' not found")),
                    _ => Err(format!("chat task '{id}' is ambiguous")),
                }
            }
            None => tasks.keys().max().cloned().ok_or_else(|| "there are no chat tasks".to_string()),
        }
    }
}

#[tool_router(router = chat_async_tools, vis = "pub(crate)")]
impl Server {
    #[tool(description = "Start a chat question in the background and return a task id at once. Poll with chat_status. Use for notebooks with many sources.")]
    async fn chat_start(&self, Parameters(a): Parameters<ChatArg>) -> Res {
        let id = format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        {
            let mut tasks = self.tasks.lock().unwrap();
            if tasks.values().filter(|t| matches!(t.state, TaskState::Running)).count() >= 8 {
                return Err("8 chat questions are already running; wait for one to finish".into());
            }
            if tasks.len() >= 50 {
                let mut finished: Vec<String> = tasks.iter().filter(|(_, t)| !matches!(t.state, TaskState::Running)).map(|(k, _)| k.clone()).collect();
                finished.sort();
                for k in finished.into_iter().take(tasks.len() - 49) {
                    tasks.remove(&k);
                }
            }
        }
        self.tasks.lock().unwrap().insert(
            id.clone(),
            ChatTask { notebook: a.notebook.clone(), question: a.question.clone(), state: TaskState::Running, handle: None },
        );
        let me = self.clone();
        let task_id = id.clone();
        let join = tokio::spawn(async move {
            match me.ask(&a).await {
                Ok((text, _)) => me.set_state(&task_id, TaskState::Done(text)),
                Err(e) => me.set_state(&task_id, TaskState::Failed(e)),
            }
        });
        if let Some(t) = self.tasks.lock().unwrap().get_mut(&id) {
            t.handle = Some(join.abort_handle());
        }
        json_text(json!({"task_id": id, "status": "running"}))
    }

    #[tool(description = "Status of a background chat question; returns the answer when it is done.")]
    async fn chat_status(&self, Parameters(a): Parameters<TaskArg>) -> Res {
        let id = self.latest_task(&a.task)?;
        let tasks = self.tasks.lock().unwrap();
        let t = &tasks[&id];
        let (status, answer, error) = match &t.state {
            TaskState::Running => ("running", None, None),
            TaskState::Done(text) => ("done", Some(text.clone()), None),
            TaskState::Failed(e) => ("failed", None, Some(e.clone())),
            TaskState::Cancelled => ("cancelled", None, None),
        };
        json_text(json!({"task_id": id, "notebook": t.notebook, "question": t.question, "status": status, "answer": answer, "error": error}))
    }

    #[tool(description = "Cancel a background chat question (stops waiting for the answer).")]
    async fn chat_cancel(&self, Parameters(a): Parameters<TaskArg>) -> Res {
        let id = self.latest_task(&a.task)?;
        let mut tasks = self.tasks.lock().unwrap();
        let t = tasks.get_mut(&id).ok_or("task vanished")?;
        if !matches!(t.state, TaskState::Running) {
            return Ok("the task is already finished".into());
        }
        if let Some(h) = &t.handle {
            h.abort();
        }
        t.state = TaskState::Cancelled;
        Ok(format!("cancelled task {}", short(&id)))
    }

    #[tool(description = "Ask the same question in several notebooks at once and collect one answer per notebook.")]
    async fn cross_notebook_query(&self, Parameters(a): Parameters<CrossArg>) -> Res {
        let names: Vec<String> = match a.notebooks {
            Some(n) if !n.is_empty() => n,
            _ => self.notebooks().await?.into_iter().take(a.limit.unwrap_or(5).clamp(1, 10)).map(|n| n.id).collect(),
        };
        let mut joins = Vec::new();
        for name in names {
            let me = self.clone();
            let question = a.question.clone();
            joins.push(tokio::spawn(async move {
                let arg = ChatArg { notebook: name.clone(), question, sources: None, citations: Some(true) };
                match me.ask(&arg).await {
                    Ok((text, title)) => json!({"notebook": title, "answer": text}),
                    Err(e) => json!({"notebook": name, "error": e}),
                }
            }));
        }
        let mut out = Vec::new();
        for j in joins {
            out.push(j.await.unwrap_or_else(|e| json!({"error": e.to_string()})));
        }
        json_text(Value::Array(out))
    }
}
