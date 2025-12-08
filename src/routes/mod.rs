pub mod auth;
pub mod payment;

pub use crate::routes::auth::AppState;
use axum::{
    Router,
    routing::{get, post},
};

pub fn create_router(state: AppState) -> Router {
    Router::new()
        .route("/auth/google", get(auth::google_auth))
        .route("/auth/google/callback", get(auth::google_auth_callback))
        .route(
            "/payments/paystack/initiate",
            post(payment::initiate_payment),
        )
        .route(
            "/payments/paystack/webhook",
            post(payment::paystack_webhook),
        )
        .route(
            "/payments/:reference/status",
            get(payment::get_transaction_status),
        )
        .layer(tower_cookies::CookieManagerLayer::new())
        .with_state(state)
}
