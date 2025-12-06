use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use google_auth_paystack_plus::{
    config::Config,
    db::init_db,
    models::{Transaction, User},
    routes::{AppState, create_router},
    services::{google::GoogleService, paystack::PaystackService},
};
use serde_json::json;
use std::sync::Arc;
use tower::util::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn spawn_app(mock_server_uri: String) -> (axum::Router, sqlx::PgPool) {
    dotenvy::dotenv().ok();
    let config = Config {
        database_url: std::env::var("DATABASE_URL").expect("DATABASE_URL must be set"),
        google_client_id: "test_client_id".to_string(),
        google_client_secret: "test_client_secret".to_string(),
        google_redirect_uri: "http://localhost:3000/auth/google/callback".to_string(),
        paystack_secret_key: "test_paystack_key".to_string(),
        port: 0,
    };

    let pool = init_db(&config.database_url)
        .await
        .expect("Failed to init DB");

    // Inject mock server URL
    let google_service =
        Arc::new(GoogleService::new(config.clone()).with_base_url(mock_server_uri.clone()));
    let paystack_service =
        Arc::new(PaystackService::new(config.clone()).with_base_url(mock_server_uri));

    let state = AppState {
        db: pool.clone(),
        google_service,
        paystack_service,
    };

    (create_router(state), pool)
}

#[tokio::test]
async fn test_google_auth_flow() {
    let mock_server = MockServer::start().await;
    let (app, pool) = spawn_app(mock_server.uri()).await;

    // 1. Test Auth URL
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/google")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 2. Test Callback
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "mock_access_token",
            "id_token": "mock_id_token",
            "token_type": "Bearer",
            "expires_in": 3600
        })))
        .mount(&mock_server)
        .await;

    Mock::given(method("GET"))
        .and(path("/oauth2/v2/userinfo"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "12345",
            "email": "test@example.com",
            "verified_email": true,
            "name": "Test User",
            "picture": "http://example.com/pic.jpg"
        })))
        .mount(&mock_server)
        .await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/auth/google/callback?code=123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);

    // Verify user in DB
    let user = sqlx::query_as!(User, "SELECT * FROM users WHERE email = 'test@example.com'")
        .fetch_one(&pool)
        .await
        .expect("User should exist");
    assert_eq!(user.name, "Test User");
}

#[tokio::test]
async fn test_paystack_payment_flow() {
    let mock_server = MockServer::start().await;
    let (app, pool) = spawn_app(mock_server.uri()).await;

    // Create a user first
    let unique_id = Uuid::new_v4();
    let email = format!("payer_{}@example.com", unique_id);
    let google_id = format!("google_{}", unique_id);

    let user = sqlx::query_as!(
        User,
        "INSERT INTO users (email, name, google_id) VALUES ($1, $2, $3) RETURNING *",
        email,
        "Payer",
        google_id
    )
    .fetch_one(&pool)
    .await
    .unwrap();

    // 1. Initiate Payment
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "Authorization URL created",
            "data": {
                "authorization_url": "https://checkout.paystack.com/access_code",
                "access_code": "access_code_123",
                "reference": "ref_123"
            }
        })))
        .mount(&mock_server)
        .await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/payments/paystack/initiate")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    json!({
                        "user_id": user.id,
                        "amount": 5000
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let reference = body["reference"].as_str().unwrap();

    // 2. Check Status (Pending)
    // We need to mock verify endpoint.
    // First call: pending (simulated by not changing anything or returning pending)
    // But our code calls verify if status is pending.

    Mock::given(method("GET"))
        .and(path(format!("/transaction/verify/{}", reference)))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "Verification successful",
            "data": {
                "status": "success", // Simulate it became success immediately for this test
                "reference": reference,
                "amount": 5000,
                "paid_at": "2023-01-01T00:00:00Z",
                "channel": "card",
                "currency": "NGN"
            }
        })))
        .mount(&mock_server)
        .await;

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/payments/{}/status", reference))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(body["status"], "success");

    // Verify DB update
    let tx = sqlx::query_as!(
        Transaction,
        "SELECT * FROM transactions WHERE reference = $1",
        reference
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(tx.status, "success");
}
