use clap::Parser;
use rmcp::transport::stdio;
use rmcp::ServiceExt;
use tauri_app_verify::mcp::server::TauriVerifyServer;
use tauri_app_verify::mcp::transport;

#[derive(Parser, Debug)]
#[command(
    name = "tauri-app-verify",
    version,
    about = "MCP server for Tauri app verification"
)]
struct Args {
    #[arg(long, env = "TRANSPORT", default_value = "stdio")]
    transport: String,

    #[arg(long, env = "PORT", default_value_t = 3000)]
    port: u16,

    #[arg(long, env = "HOST")]
    host: Option<String>,

    #[arg(long, env = "ALLOW_REMOTE")]
    allow_remote: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let args = Args::parse();
    let host = args.host.unwrap_or_else(|| {
        if args.allow_remote {
            "0.0.0.0".to_string()
        } else {
            "127.0.0.1".to_string()
        }
    });

    match args.transport.as_str() {
        "stdio" => {
            tracing::info!("Starting stdio MCP server");
            let service = TauriVerifyServer::new().serve(stdio()).await?;
            service.waiting().await?;
        }
        "sse" => {
            tracing::info!("Starting SSE MCP server on {}:{}", host, args.port);
            transport::serve_sse(|| Ok(TauriVerifyServer::new()), &host, args.port).await?;
        }
        other => {
            anyhow::bail!("Unknown transport: {}. Use 'stdio' or 'sse'.", other);
        }
    }

    Ok(())
}
