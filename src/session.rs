//! Cookie jar and web session. Load cookies from the dedicated browser profile and save the rotated cookies.
use anyhow::{anyhow, Context, Result};
use rookie_cookies::direct_path::{extract_from_path, PathExtractRequest};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const HOST: &str = "https://notebook.google.com";
pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130 Safari/537.36";

#[derive(Clone, Serialize, Deserialize)]
struct Cookie {
    domain: String,
    name: String,
    value: String,
    /// Unix time after which the client does not send the cookie. It comes from `Max-Age`. `None` means no limit.
    #[serde(default)]
    expires: Option<u64>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Cookie {
    fn live(&self) -> bool {
        self.expires.is_none_or(|e| e > now())
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Jar(Vec<Cookie>);

/// Folder for the profile and the saved session. Windows: %USERPROFILE%\.local\share. macOS: ~/Library/Application
/// Support. Other systems: $XDG_DATA_HOME or ~/.local/share.
pub fn data_dir() -> PathBuf {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let base = if cfg!(windows) {
        // Not %LOCALAPPDATA%: a packaged (MSIX) host such as Claude desktop redirects writes there to its own folder,
        // so the path in the sign-in hint does not exist for the user.
        env("USERPROFILE").map(|h| PathBuf::from(h).join(r".local\share"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").map(PathBuf::from).or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("notebooklm-rs")
}

/// A supported Chromium browser. `NOTEBOOKLM_BROWSER` selects one by `id`.
pub struct Browser {
    /// Also the registry id of the cookie library and the prefix of the profile folder.
    pub id: &'static str,
    pub name: &'static str,
    /// Executable below `Program Files` or `%LOCALAPPDATA%`.
    windows_exe: &'static str,
    mac_app: &'static str,
    linux_command: &'static str,
}

/// The order of automatic detection. Brave is first, so that existing installations keep their profile.
const BROWSERS: [Browser; 4] = [
    Browser { id: "brave", name: "Brave", windows_exe: r"BraveSoftware\Brave-Browser\Application\brave.exe", mac_app: "Brave Browser", linux_command: "brave-browser" },
    Browser { id: "chrome", name: "Google Chrome", windows_exe: r"Google\Chrome\Application\chrome.exe", mac_app: "Google Chrome", linux_command: "google-chrome" },
    Browser { id: "edge", name: "Microsoft Edge", windows_exe: r"Microsoft\Edge\Application\msedge.exe", mac_app: "Microsoft Edge", linux_command: "microsoft-edge" },
    Browser { id: "chromium", name: "Chromium", windows_exe: r"Chromium\Application\chrome.exe", mac_app: "Chromium", linux_command: "chromium" },
];

/// The requested browser, or else the first installed one. With nothing installed, Brave: the sign-in hint names it.
fn pick_browser(requested: Option<&str>, installed: impl Fn(&Browser) -> bool) -> Result<&'static Browser> {
    match requested.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => BROWSERS
            .iter()
            .find(|b| b.id.eq_ignore_ascii_case(r))
            .ok_or_else(|| anyhow!("unknown NOTEBOOKLM_BROWSER '{r}'; use brave, chrome, edge or chromium")),
        None => Ok(BROWSERS.iter().find(|b| installed(b)).unwrap_or(&BROWSERS[0])),
    }
}

/// The browser of this process. An unknown `NOTEBOOKLM_BROWSER` stops the program: another profile would be a surprise.
pub fn browser() -> &'static Browser {
    static BROWSER: std::sync::OnceLock<&'static Browser> = std::sync::OnceLock::new();
    BROWSER.get_or_init(|| {
        pick_browser(std::env::var("NOTEBOOKLM_BROWSER").ok().as_deref(), |b| b.exe().is_some()).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2)
        })
    })
}

impl Browser {
    /// Path of the installed program, or `None`.
    fn exe(&self) -> Option<PathBuf> {
        let candidates: Vec<PathBuf> = if cfg!(windows) {
            ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
                .iter()
                .filter_map(std::env::var_os)
                .map(|b| PathBuf::from(b).join(self.windows_exe))
                .collect()
        } else if cfg!(target_os = "macos") {
            let app = format!("{}.app", self.mac_app);
            [Some(PathBuf::from("/Applications")), std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"))]
                .into_iter()
                .flatten()
                .map(|d| d.join(&app))
                .collect()
        } else {
            std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).map(|d| d.join(self.linux_command)).collect())
                .unwrap_or_default()
        };
        candidates.into_iter().find(|p| p.exists())
    }
}

/// Command that opens the dedicated profile for the one-time Google sign-in.
pub fn sign_in_command() -> String {
    let b = browser();
    let dir = profile_dir();
    let dir = dir.display();
    if cfg!(windows) {
        // PowerShell syntax. The full path, because browsers are usually not on PATH.
        let exe = b.exe().map_or_else(|| b.id.to_string(), |p| p.display().to_string());
        format!("Start-Process '{exe}' '--user-data-dir=\"{dir}\"',{HOST}/")
    } else if cfg!(target_os = "macos") {
        format!("open -na \"{}\" --args --user-data-dir=\"{dir}\" {HOST}/", b.mac_app)
    } else {
        format!("{} --user-data-dir=\"{dir}\" {HOST}/", b.linux_command)
    }
}

/// Request for the cookie file of the dedicated profile.
#[cfg(windows)]
fn profile_request(base: &std::path::Path) -> PathExtractRequest {
    PathExtractRequest::windows_local_state(base.join(r"Default\Network\Cookies"), base.join("Local State"))
}

/// Request for the cookie file of the dedicated profile. The key comes from the system keychain.
#[cfg(unix)]
fn profile_request(base: &std::path::Path) -> PathExtractRequest {
    let network = base.join("Default/Network/Cookies");
    PathExtractRequest::unix_identity(if network.exists() { network } else { base.join("Default/Cookies") }, browser().id)
}

pub fn profile_dir() -> PathBuf {
    data_dir().join(format!("{}-profile", browser().id))
}

fn jar_path() -> PathBuf {
    data_dir().join("session.json")
}

/// Hold this lock while the profile is read or refreshed. Two processes must not start Brave on one profile.
pub fn profile_lock() -> Result<std::fs::File> {
    std::fs::create_dir_all(data_dir())?;
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(data_dir().join("browser.lock"))?;
    f.lock()?;
    Ok(f)
}

/// Google binds the session to the browser (Device Bound Session Credentials): `__Secure-1PSIDRTS` lives 10 minutes,
/// and only the browser can renew it (seen with Brave). `RotateCookies` from this server answers 200 but changes nothing, so a copied session
/// ends after about 3 hours. Open NotebookLM in the headless browser on the dedicated profile, so that it renews the
/// cookies. Then close it cleanly, so that it writes the new cookies to disk.
#[cfg(windows)]
pub fn refresh_profile() -> Result<()> {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};
    let dir = profile_dir();
    let lockfile = dir.join("lockfile");
    // Brave keeps `lockfile` open while it runs. If the user has the profile open, do not touch that window.
    let free = || !lockfile.exists() || std::fs::remove_file(&lockfile).is_ok();
    if !free() {
        anyhow::bail!("the Automation profile is open in {}. Close that window", browser().name);
    }
    let port_file = dir.join("DevToolsActivePort");
    let _ = std::fs::remove_file(&port_file);
    let mut child = std::process::Command::new(browser().exe().with_context(|| format!("{} is not installed", browser().name))?)
        .arg("--headless=new")
        .arg(format!("--user-data-dir={}", dir.display()))
        .args(["--remote-debugging-port=0", "--no-first-run", "--no-default-browser-check"])
        .arg(format!("{HOST}/"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("cannot start the browser")?;
    let closed = (|| -> Result<()> {
        let start = Instant::now();
        let ports = loop {
            if let Ok(s) = std::fs::read_to_string(&port_file)
                && s.lines().count() >= 2
            {
                break s;
            }
            if start.elapsed() > Duration::from_secs(20) {
                anyhow::bail!("the browser did not open its DevTools port");
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        let mut lines = ports.lines();
        let (port, path) = (lines.next().unwrap_or_default(), lines.next().unwrap_or_default());
        // ponytail: fixed wait for the page and its RotateCookiesPage frame (15 s worked in a live test); poll the
        // cookies over DevTools if this proves too short.
        std::thread::sleep(Duration::from_secs(15));
        let mut ws = std::net::TcpStream::connect(format!("127.0.0.1:{port}"))?;
        ws.set_read_timeout(Some(Duration::from_secs(5)))?;
        write!(ws, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n")?;
        let mut buf = [0u8; 512];
        let n = ws.read(&mut buf)?;
        if !buf[..n].starts_with(b"HTTP/1.1 101") {
            anyhow::bail!("DevTools refused the WebSocket");
        }
        // One masked text frame. The mask is zero, so the payload stays as it is.
        let msg = br#"{"id":1,"method":"Browser.close"}"#;
        let mut frame = vec![0x81, 0x80 | msg.len() as u8, 0, 0, 0, 0];
        frame.extend_from_slice(msg);
        ws.write_all(&frame)?;
        Ok(())
    })();
    let start = Instant::now();
    while !free() {
        if start.elapsed() > Duration::from_secs(20) {
            // A forced stop can lose cookies that Brave did not write yet.
            eprintln!("refresh: the browser did not close, stopping it");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = child.try_wait();
    closed
}

/// Only Windows browsers bind the session to the device, so other systems need no refresh.
#[cfg(not(windows))]
pub fn refresh_profile() -> Result<()> {
    Ok(())
}

/// Claude Desktop can start more than one server process. Only the process that holds this lock rotates the
/// cookies; two rotations of one session give two different cookie chains. The OS releases the lock when the
/// process stops, and then another process takes it on its next keepalive tick.
pub fn try_rotator_lock() -> Option<std::fs::File> {
    std::fs::create_dir_all(data_dir()).ok()?;
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(data_dir().join("rotator.lock")).ok()?;
    f.try_lock().ok()?;
    Some(f)
}

impl Jar {
    /// Read the cookies of the dedicated "Automation" profile. No browser must run on that folder.
    pub fn from_profile() -> Result<Jar> {
        let base = profile_dir();
        let req = profile_request(&base).domains(Some(vec!["google.com".to_string()]));
        let cookies = extract_from_path(req).map_err(|e| anyhow!("cannot read the Automation profile: {e}"))?;
        Ok(Jar(cookies
            .into_iter()
            .map(|c| Cookie { domain: c.domain.to_string(), name: c.name.to_string(), value: c.value.to_string(), expires: None })
            .collect()))
    }

    pub fn load_saved() -> Option<Jar> {
        Self::parse(&Self::read_saved()?)
    }

    pub fn read_saved() -> Option<Vec<u8>> {
        std::fs::read(jar_path()).ok()
    }

    pub fn parse(bytes: &[u8]) -> Option<Jar> {
        serde_json::from_slice(bytes).ok()
    }

    /// Save the jar and return the bytes. Do not write an empty jar: a process that started signed out must not
    /// erase the session of another server process. Write to a temporary file first, so that a reader never sees
    /// a partly written file.
    pub fn save(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(self)?;
        if self.0.is_empty() {
            return Ok(bytes);
        }
        std::fs::create_dir_all(data_dir())?;
        let tmp = jar_path().with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, &bytes).context("cannot save session.json")?;
        std::fs::rename(&tmp, jar_path()).context("cannot save session.json")?;
        Ok(bytes)
    }

    pub fn header(&self) -> String {
        self.0.iter().filter(|c| c.live()).map(|c| format!("{}={}", c.name, c.value)).collect::<Vec<_>>().join("; ")
    }

    /// Build a cookie header with only the cookies that a browser sends to `host`.
    pub fn header_for(&self, host: &str) -> String {
        self.0
            .iter()
            .filter(|c| c.live())
            .filter(|c| match c.domain.strip_prefix('.') {
                Some(d) => host == d || host.ends_with(&format!(".{d}")),
                None => host == c.domain,
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Copy every cookie of `other` into this jar. A cookie with the same domain and name replaces the old one.
    pub fn merge_from(&mut self, other: &Jar) {
        for c in &other.0 {
            self.0.retain(|x| !(x.name == c.name && x.domain == c.domain));
            self.0.push(c.clone());
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|c| c.name == name)
    }

    /// Apply one `Set-Cookie` header that `host` sent.
    pub fn apply(&mut self, host: &str, set_cookie: &str) {
        let mut parts = set_cookie.split(';').map(str::trim);
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
        let mut domain = host.to_string();
        let mut delete = value.is_empty();
        let mut expires = None;
        for attr in parts {
            let lower = attr.to_ascii_lowercase();
            if let Some(d) = lower.strip_prefix("domain=") {
                domain = if d.starts_with('.') { d.to_string() } else { format!(".{d}") };
            } else if lower == "max-age=0" || lower.starts_with("max-age=-") || lower.contains("1970") {
                delete = true;
            } else if let Some(n) = lower.strip_prefix("max-age=").and_then(|n| n.parse::<u64>().ok()) {
                expires = Some(now() + n);
            }
        }
        self.0.retain(|c| !(c.name == name && c.domain == domain));
        if !delete {
            self.0.push(Cookie { domain, name: name.to_string(), value: value.to_string(), expires });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live: starts the headless browser on the Automation profile. Run with `cargo test -- --ignored live_refresh`.
    #[test]
    #[ignore]
    fn live_refresh_profile_closes_browser_and_keeps_cookies() {
        let _lock = profile_lock().unwrap();
        refresh_profile().unwrap();
        assert!(!profile_dir().join("lockfile").exists(), "the browser did not close cleanly");
        assert!(Jar::from_profile().unwrap().has("__Secure-1PSIDTS"));
    }

    #[test]
    fn browser_choice_follows_the_variable_then_the_detection_order() {
        let has = |ids: &'static [&str]| move |b: &Browser| ids.contains(&b.id);
        let pick = |r, ids| pick_browser(r, has(ids)).map(|b| b.id);
        assert_eq!(pick(None, &["edge", "chrome"]).unwrap(), "chrome");
        assert_eq!(pick(None, &[]).unwrap(), "brave");
        assert_eq!(pick(Some(" Edge "), &["brave"]).unwrap(), "edge");
        assert_eq!(pick(Some(""), &["edge"]).unwrap(), "edge");
        assert!(pick(Some("safari"), &[]).is_err());
    }

    #[test]
    fn apply_sets_replaces_and_deletes() {
        let mut jar = Jar::default();
        jar.apply("accounts.google.com", "A=1; Domain=google.com; Path=/; Secure");
        jar.apply("notebook.google.com", "B=2; Path=/");
        assert_eq!(jar.header(), "A=1; B=2");
        jar.apply("accounts.google.com", "A=3; Domain=.google.com");
        assert_eq!(jar.header(), "B=2; A=3");
        jar.apply("accounts.google.com", "A=; Domain=.google.com; Max-Age=0");
        assert_eq!(jar.header(), "B=2");
    }

    #[test]
    fn max_age_expires_a_cookie() {
        let mut jar = Jar::default();
        jar.apply("notebook.google.com", "A=1; Max-Age=3600");
        assert_eq!(jar.header(), "A=1");
        jar.0[0].expires = Some(1);
        assert_eq!(jar.header(), "");
    }

    #[test]
    fn merge_replaces_same_name_and_domain() {
        let mut a = Jar::default();
        a.apply("notebook.google.com", "A=old");
        a.apply("notebook.google.com", "B=keep");
        let mut b = Jar::default();
        b.apply("notebook.google.com", "A=new");
        a.merge_from(&b);
        assert_eq!(a.header(), "B=keep; A=new");
    }

    #[test]
    fn header_for_matches_host_like_a_browser() {
        let mut jar = Jar::default();
        jar.apply("accounts.google.com", "wide=1; Domain=.google.com");
        jar.apply("accounts.google.com", "only=2");
        assert_eq!(jar.header_for("notebook.google.com"), "wide=1");
        assert_eq!(jar.header_for("accounts.google.com"), "wide=1; only=2");
        assert_eq!(jar.header_for("evil.example.com"), "");
    }
}
