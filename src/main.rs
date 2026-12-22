mod rpc;
mod session;
mod tools;

use rmcp::ServiceExt;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    session::browser(); // fail early on an unknown NOTEBOOKLM_BROWSER
    let client = rpc::Client::connect().await;
    match args.get(1).map(String::as_str) {
        // Debug command: notebooklm-rs raw <rpc_id> '<params json>' [source_path] [max_chars]
        Some("raw") => {
            let params: serde_json::Value = serde_json::from_str(&args[3])?;
            let path = args.get(4).map(String::as_str).unwrap_or("/");
            let s = serde_json::to_string(&client.call(&args[2], &params, path).await?)?;
            println!("{}", s.chars().take(args.get(5).and_then(|n| n.parse().ok()).unwrap_or(1500)).collect::<String>());
        }
        Some("chat-raw") => {
            let ids: Vec<String> = args[4..].to_vec();
            println!("{}", client.chat_raw(&args[2], &args[3], &ids).await?);
        }
        Some("refresh") => {
            client.refresh().await?;
            println!("signed in");
        }
        _ => {
            client.spawn_keepalive();
            let service = tools::Server::new(client).serve(rmcp::transport::stdio()).await?;
            service.waiting().await?;
        }
    }
    Ok(())
}
