//! Client for the batchexecute API. It recovers the session from the Automation profile.
use crate::session::{Jar, HOST, UA};
use anyhow::{anyhow, bail, Result};
use reqwest::header::{COOKIE, SET_COOKIE};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Tell the user how to sign in. The text includes the command for this system.
fn sign_in_hint() -> String {
    format!("Not signed in. Sign in once in the dedicated profile, then close that window: {}", crate::session::sign_in_command())
}

const BUILD_LABEL: &str = "boq_labs-tailwind-frontend_20260802.02_p0";
const API_HOST: &str = "notebook.google.com";
const TRUSTED_SUFFIXES: [&str; 3] = ["google.com", "googleusercontent.com", "googleapis.com"];
/// Largest download that the client accepts, in bytes.
const MAX_DOWNLOAD: u64 = 1 << 30;

struct State {
    jar: Jar,
    csrf: String,
    sid: String,
    /// Increases after each successful sign-in. Concurrent failures then recover the session only once.
    generation: u64,
    /// Bytes of `session.json` that this process last wrote or read. Other bytes mean that another process saved.
    disk: Vec<u8>,
}

pub struct Client {
    http: reqwest::Client,
    state: Mutex<State>,
}

fn between<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.split(key).nth(1)?.split('"').next()
}

pub fn urlenc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Remove the URL from transport errors. The URL can contain `f.sid` or a signed download token.
fn net<T>(r: std::result::Result<T, reqwest::Error>) -> Result<T> {
    r.map_err(|e| anyhow!("network error: {}", e.without_url()))
}

fn absorb(jar: &mut Jar, host: &str, resp: &reqwest::Response) {
    for v in resp.headers().get_all(SET_COOKIE) {
        if let Ok(s) = v.to_str() {
            jar.apply(host, s);
        }
    }
}

/// True for google.com, googleusercontent.com, googleapis.com and their subdomains. The check uses the parsed host.
fn trusted_host(host: &str) -> bool {
    TRUSTED_SUFFIXES.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Parse an https URL. Accept only a trusted Google host.
fn trusted_url(url: &str) -> Result<reqwest::Url> {
    let u = reqwest::Url::parse(url).map_err(|_| anyhow!("invalid URL"))?;
    if u.scheme() != "https" || !u.host_str().is_some_and(trusted_host) || !u.username().is_empty() || u.password().is_some() {
        bail!("refusing to send credentials to {}", u.host_str().unwrap_or("an unknown host"));
    }
    Ok(u)
}

/// Fetch the homepage. Read the CSRF token (`SNlM0e`) and the session token (`FdrFJe`) from it.
async fn bootstrap(http: &reqwest::Client, jar: &mut Jar) -> Result<(String, String)> {
    let resp = net(http.get(format!("{HOST}/")).header(COOKIE, jar.header_for(API_HOST)).send().await)?;
    absorb(jar, API_HOST, &resp);
    let body = net(resp.text().await)?;
    match (between(&body, "\"SNlM0e\":\""), between(&body, "\"FdrFJe\":\"")) {
        (Some(c), Some(s)) => Ok((c.to_string(), s.to_string())),
        _ => bail!("{}", sign_in_hint()),
    }
}

/// Return the payload of the first `wrb.fr` entry for `rpc_id`. `Ok(None)` means the response has no such entry.
/// `Ok(Some(Null))` means the call succeeded without a payload. `Err` means a bad payload or a rejected call.
fn rpc_result(body: &str, rpc_id: &str) -> Result<Option<Value>> {
    for line in body.lines() {
        let Ok(Value::Array(chunk)) = serde_json::from_str::<Value>(line) else { continue };
        for entry in &chunk {
            if entry[0] == "wrb.fr" && entry[1] == rpc_id {
                return match entry[2].as_str() {
                    Some(s) => serde_json::from_str(s).map(Some).map_err(|_| anyhow!("RPC {rpc_id} returned an unreadable payload")),
                    None => match entry[5][0].as_i64() {
                        Some(code) => Err(anyhow!("the server rejected RPC {rpc_id} (status {code})")),
                        None => Ok(Some(Value::Null)),
                    },
                };
            }
        }
    }
    Ok(None)
}

/// True if the server rejected the call with status 16 (UNAUTHENTICATED). It comes inside an HTTP 200 response.
fn unauthenticated(r: &Result<Option<Value>>) -> bool {
    matches!(r, Err(e) if e.to_string().ends_with("(status 16)"))
}

impl Client {
    /// This function never fails. If no session works, the first call tells the user how to sign in.
    pub async fn connect() -> Arc<Client> {
        let http = reqwest::Client::builder()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(90))
            .build()
            .expect("http client");
        let mut found = None;
        if let Some(mut saved) = Jar::load_saved() {
            if let Ok(t) = bootstrap(&http, &mut saved).await {
                found = Some((saved, t));
            }
        }
        if found.is_none() {
            found = Self::from_profile(&http).await.ok();
        }
        // Keep the saved session if no sign-in worked. This happens when the computer is offline.
        let disk = match &found {
            Some((jar, _)) => jar.save().unwrap_or_default(),
            None => Jar::read_saved().unwrap_or_default(),
        };
        let (jar, (csrf, sid)) = found.unwrap_or_default();
        Arc::new(Client { http, state: Mutex::new(State { jar, csrf, sid, generation: 0, disk }) })
    }

    /// Read the Automation profile. If its cookies do not work, let the browser renew them and read the profile again.
    /// The lock comes first: a process that waited for it then reads the cookies that the other process renewed.
    async fn from_profile(http: &reqwest::Client) -> Result<(Jar, (String, String))> {
        let _lock = tokio::task::spawn_blocking(crate::session::profile_lock).await??;
        if let Ok(found) = Self::read_profile(http).await {
            return Ok(found);
        }
        tokio::task::spawn_blocking(crate::session::refresh_profile).await??;
        let found = Self::read_profile(http).await;
        eprintln!("refresh: the browser renewed the profile, sign-in {}", if found.is_ok() { "works" } else { "still fails" });
        found
    }

    async fn read_profile(http: &reqwest::Client) -> Result<(Jar, (String, String))> {
        let mut jar = tokio::task::spawn_blocking(Jar::from_profile).await??;
        let tokens = bootstrap(http, &mut jar).await?;
        Ok((jar, tokens))
    }

    /// Check the session and recover it if it ended. The keepalive and the `refresh` debug command use this.
    pub async fn refresh(&self) -> Result<()> {
        let seen = self.state.lock().await.generation;
        self.reauth(seen).await
    }

    /// Take the cookies that another server process saved. Merge only when the file changed after this process
    /// last wrote or read it, so the newer cookies of this process stay.
    async fn sync_from_disk(&self) {
        let Some(bytes) = Jar::read_saved() else { return };
        let mut st = self.state.lock().await;
        if bytes == st.disk {
            return;
        }
        if let Some(saved) = Jar::parse(&bytes) {
            st.jar.merge_from(&saved);
        }
        st.disk = bytes;
    }

    pub fn spawn_keepalive(self: &Arc<Self>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            let mut lock = None;
            let mut tick = tokio::time::interval(Duration::from_secs(15 * 60));
            loop {
                tick.tick().await;
                me.sync_from_disk().await;
                if lock.is_none() {
                    lock = crate::session::try_rotator_lock();
                }
                if lock.is_some()
                    && let Err(e) = me.refresh().await
                {
                    eprintln!("keepalive: {e:#}");
                }
            }
        });
    }

    /// Get new tokens. Try the current jar first. If that fails, use the Automation profile. Do nothing when another
    /// request recovered the session after `seen` was read.
    async fn reauth(&self, seen: u64) -> Result<()> {
        // Another process can hold a newer session than this one.
        self.sync_from_disk().await;
        let mut jar = {
            let st = self.state.lock().await;
            if st.generation != seen {
                return Ok(());
            }
            st.jar.clone()
        };
        let tokens = match bootstrap(&self.http, &mut jar).await {
            Ok(t) => t,
            Err(_) => {
                let (j, t) = Self::from_profile(&self.http).await?;
                jar = j;
                t
            }
        };
        let mut st = self.state.lock().await;
        if st.generation != seen {
            return Ok(());
        }
        st.jar = jar;
        st.csrf = tokens.0;
        st.sid = tokens.1;
        st.generation += 1;
        st.disk = st.jar.save()?;
        Ok(())
    }

    async fn snapshot(&self) -> (String, String, String, u64) {
        let st = self.state.lock().await;
        (st.jar.header_for(API_HOST), st.csrf.clone(), st.sid.clone(), st.generation)
    }

    /// Call one RPC. Return the decoded payload. Return `Value::Null` if the RPC returns no payload.
    pub async fn call(&self, rpc_id: &str, params: &Value, source_path: &str) -> Result<Value> {
        for attempt in 0..2 {
            let (cookie, csrf, sid, generation) = self.snapshot().await;
            let f_req = json!([[[rpc_id, params.to_string(), null, "generic"]]]).to_string();
            let url = format!(
                "{HOST}/_/LabsTailwindUi/data/batchexecute?rpcids={rpc_id}&source-path={}&f.sid={}&hl=en&rt=c",
                urlenc(source_path),
                urlenc(&sid)
            );
            let resp = net(
                self.http
                    .post(url)
                    .header(COOKIE, cookie)
                    .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
                    .header("X-Same-Domain", "1")
                    .body(format!("f.req={}&at={}&", urlenc(&f_req), urlenc(&csrf)))
                    .send()
                    .await,
            )?;
            let status = resp.status();
            absorb(&mut self.state.lock().await.jar, API_HOST, &resp);
            let body = net(resp.text().await)?;
            if status.is_success() && body.starts_with(")]}'") {
                let r = rpc_result(&body, rpc_id);
                // An expired session: recover it in the same way as an HTTP auth failure.
                if !unauthenticated(&r) {
                    return r?.ok_or_else(|| anyhow!("RPC {rpc_id} returned no result (http {status})"));
                }
            }
            if attempt == 0 {
                self.reauth(generation).await?;
            } else {
                bail!("RPC {rpc_id} failed: http {status}; {}", sign_in_hint());
            }
        }
        unreachable!()
    }

    /// Call the streaming chat endpoint. Return the raw response body in chunks.
    pub async fn chat_raw(&self, notebook_id: &str, question: &str, source_ids: &[String]) -> Result<String> {
        for attempt in 0..2 {
            let (cookie, csrf, sid, generation) = self.snapshot().await;
            let sources: Vec<Value> = source_ids.iter().map(|id| json!([[id]])).collect();
            let params = json!([sources, question, null, [2, null, [1], [1]], null, null, null, notebook_id, 1]);
            let f_req = json!([null, params.to_string()]).to_string();
            let url = format!(
                "{HOST}/_/LabsTailwindUi/data/google.internal.labs.tailwind.orchestration.v1.LabsTailwindOrchestrationService/GenerateFreeFormStreamed?bl={}&hl=en&_reqid=100001&rt=c&f.sid={}",
                BUILD_LABEL,
                urlenc(&sid)
            );
            let resp = net(
                self.http
                    .post(url)
                    .timeout(Duration::from_secs(240))
                    .header(COOKIE, cookie)
                    .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
                    .header("X-Same-Domain", "1")
                    .body(format!("f.req={}&at={}&", urlenc(&f_req), urlenc(&csrf)))
                    .send()
                    .await,
            )?;
            let status = resp.status();
            absorb(&mut self.state.lock().await.jar, API_HOST, &resp);
            let body = net(resp.text().await)?;
            if status.is_success() && body.starts_with(")]}'") {
                return Ok(body);
            }
            if attempt == 0 {
                self.reauth(generation).await?;
            } else {
                bail!("chat failed: http {status}; {}", sign_in_hint());
            }
        }
        unreachable!()
    }

    /// Download a file. Follow the redirects in code, so that cookies go only to trusted Google hosts.
    pub async fn download(&self, url: &str) -> Result<Vec<u8>> {
        let http = net(reqwest::Client::builder()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(900))
            .redirect(reqwest::redirect::Policy::none())
            .build())?;
        let mut url = reqwest::Url::parse(url).map_err(|_| anyhow!("invalid download URL"))?;
        for _ in 0..10 {
            if url.scheme() != "https" {
                bail!("refusing to download over a non-https URL");
            }
            let host = url.host_str().unwrap_or("").to_string();
            let mut req = http.get(url.clone());
            if trusted_host(&host) {
                req = req.header(COOKIE, self.state.lock().await.jar.header_for(&host));
            }
            let resp = net(req.send().await)?;
            if resp.status().is_redirection() {
                let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow!("redirect without location"))?;
                url = url.join(loc).map_err(|_| anyhow!("invalid redirect target"))?;
                continue;
            }
            if !resp.status().is_success() {
                bail!("download failed: http {}", resp.status());
            }
            if resp.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
                bail!("the file is larger than the {} MB download limit", MAX_DOWNLOAD >> 20);
            }
            return Ok(net(resp.bytes().await)?.to_vec());
        }
        bail!("too many redirects")
    }

    /// Register a file source and upload its bytes with a resumable upload. Return the new source id.
    pub async fn upload_file(&self, notebook_id: &str, filename: &str, content_type: &str, bytes: Vec<u8>) -> Result<String> {
        let params = json!([[[filename]], notebook_id, [2, null, null, [1, null, null, null, null, null, null, null, null, null, [1]]]]);
        let reg = self.call("o4cbdc", &params, &format!("/notebook/{notebook_id}")).await?;
        let source_id = first_uuid(&reg).ok_or_else(|| anyhow!("file registration returned no source id"))?;
        let cookie = self.state.lock().await.jar.header_for(API_HOST);
        let start = net(
            self.http
                .post(format!("{HOST}/upload/_/?authuser=0"))
                .header(COOKIE, &cookie)
                .header("Accept", "*/*")
                .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
                .header("Origin", HOST)
                .header("Referer", format!("{HOST}/"))
                .header("x-goog-authuser", "0")
                .header("x-goog-upload-command", "start")
                .header("x-goog-upload-header-content-length", bytes.len().to_string())
                .header("x-goog-upload-header-content-type", content_type)
                .header("x-goog-upload-protocol", "resumable")
                .body(json!({"PROJECT_ID": notebook_id, "SOURCE_NAME": filename, "SOURCE_ID": source_id}).to_string())
                .send()
                .await,
        )?;
        if !start.status().is_success() {
            bail!("upload start failed: http {}", start.status());
        }
        let upload_url = start
            .headers()
            .get("x-goog-upload-url")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| anyhow!("upload start returned no upload url"))?;
        let target = trusted_url(&upload_url)?;
        let upload_cookie = self.state.lock().await.jar.header_for(target.host_str().unwrap_or(""));
        let done = net(
            self.http
                .post(target)
                .timeout(Duration::from_secs(900))
                .header(COOKIE, upload_cookie)
                .header("Accept", "*/*")
                .header("Content-Type", "application/x-www-form-urlencoded;charset=utf-8")
                .header("Origin", HOST)
                .header("Referer", format!("{HOST}/"))
                .header("x-goog-authuser", "0")
                .header("x-goog-upload-command", "upload, finalize")
                .header("x-goog-upload-offset", "0")
                .body(bytes)
                .send()
                .await,
        )?;
        if !done.status().is_success() {
            bail!("upload failed: http {}", done.status());
        }
        Ok(source_id)
    }
}

/// Return the first string in a JSON tree that has the form of a UUID.
fn first_uuid(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.len() == 36 && s.matches('-').count() == 4 => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(first_uuid),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_result_finds_the_payload_in_chunked_output() {
        let body = "57\n[[\"wrb.fr\",\"wXbhsf\",\"[[\\\"a\\\"]]\",null,null,null,\"generic\"]]\n25\n[[\"e\",4,null,null,57]]\n";
        assert_eq!(rpc_result(body, "wXbhsf").unwrap(), Some(json!([["a"]])));
        assert_eq!(rpc_result(body, "other").unwrap(), None);
    }

    #[test]
    fn rpc_result_distinguishes_empty_success_rejection_and_garbage() {
        let void = "[[\"wrb.fr\",\"WWINqb\",null,null,null,null,\"generic\"]]\n";
        assert_eq!(rpc_result(void, "WWINqb").unwrap(), Some(Value::Null));
        let rejected = "[[\"wrb.fr\",\"izAoDd\",null,null,null,[3],\"generic\"]]\n";
        assert!(rpc_result(rejected, "izAoDd").unwrap_err().to_string().contains("rejected"));
        let garbage = "[[\"wrb.fr\",\"izAoDd\",\"{not json\",null,null,null,\"generic\"]]\n";
        assert!(rpc_result(garbage, "izAoDd").unwrap_err().to_string().contains("unreadable"));
        assert!(!unauthenticated(&rpc_result(rejected, "izAoDd")));
        let expired = "[[\"wrb.fr\",\"wXbhsf\",null,null,null,[16],\"generic\"]]\n";
        assert!(unauthenticated(&rpc_result(expired, "wXbhsf")));
    }

    #[test]
    fn first_uuid_walks_nested_arrays() {
        let v = json!([[["x", [["0d912bb5-303f-4102-8b59-7afb356d9029"]]]]]);
        assert_eq!(first_uuid(&v).as_deref(), Some("0d912bb5-303f-4102-8b59-7afb356d9029"));
        assert_eq!(first_uuid(&json!(["short"])), None);
    }

    #[test]
    fn urlenc_escapes_reserved_characters() {
        assert_eq!(urlenc("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
    }

    #[test]
    fn trusted_url_checks_the_parsed_host() {
        assert!(trusted_url("https://contribution.usercontent.google.com/download?c=1").is_ok());
        assert!(trusted_url("https://lh3.googleusercontent.com/a").is_ok());
        assert!(trusted_url("https://attacker.invalid?x=.google.com").is_err());
        assert!(trusted_url("https://attacker.invalid/.google.com").is_err());
        assert!(trusted_url("https://evilgoogle.com/").is_err());
        assert!(trusted_url("https://google.com.evil.io/").is_err());
        assert!(trusted_url("https://user@www.google.com/").is_err());
        assert!(trusted_url("http://www.google.com/").is_err());
    }
}
