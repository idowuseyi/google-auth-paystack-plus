use google_auth_paystack_plus::{
    config::Config,
    db, routes,
    services::{google::GoogleService, paystack::PaystackService},
};
use std::net::SocketAddr;
use std::sync::Arc;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Initialize tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    // Load config
    let config = Config::from_env().expect("Failed to load configuration");

    // Initialize DB
    let pool = db::init_db(&config.database_url)
        .await
        .expect("Failed to initialize database");

    // Initialize Services
    let google_service = Arc::new(GoogleService::new(config.clone()));
    let paystack_service = Arc::new(PaystackService::new(config.clone()));

    // Create App State
    let state = routes::AppState {
        db: pool,
        google_service,
        paystack_service,
        jwt_secret: config.jwt_secret,
    };

    // Build Router
    let app = routes::create_router(state);

    // Start Server
    let addr = SocketAddr::from(([0, 0, 0, 0], config.port));
    tracing::info!("listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
