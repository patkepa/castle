#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    castle_server::run_cli().await
}
