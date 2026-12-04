use clap::Parser;

fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("WPRUST_LOG").unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,sqlx=warn,hyper=warn"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).init();
    let cli = wprust_core::cli::Cli::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    if let Err(e) = rt.block_on(wprust_core::cli::run(cli)) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}
