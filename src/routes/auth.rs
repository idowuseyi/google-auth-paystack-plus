use crate::{db::DbPool, error::AppError, models::User, services::google::GoogleService};
use axum::{
    Json,
    extract::{Query, State},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub db: DbPool,
    pub google_service: Arc<GoogleService>,
    pub paystack_service: Arc<crate::services::paystack::PaystackService>,
}

pub async fn google_auth(State(state): State<AppState>) -> impl IntoResponse {
    let auth_url = state.google_service.get_auth_url();
    // Redirect::to(&auth_url) // Or return JSON as per spec option
    Json(json!({ "google_auth_url": auth_url }))
}

#[derive(Deserialize)]
pub struct AuthCallbackParams {
    code: String,
}

pub async fn google_auth_callback(
    Query(params): Query<AuthCallbackParams>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let token_response = state.google_service.exchange_code(&params.code).await?;
    let user_info = state
        .google_service
        .get_user_info(&token_response.access_token)
        .await?;

    // Upsert user
    let user = sqlx::query_as!(
        User,
        r#"
        INSERT INTO users (email, name, google_id)
        VALUES ($1, $2, $3)
        ON CONFLICT (email) DO UPDATE
        SET name = EXCLUDED.name, google_id = EXCLUDED.google_id, updated_at = NOW()
        RETURNING *
        "#,
        user_info.email,
        user_info.name,
        user_info.id
    )
    .fetch_one(&state.db)
    .await?;

    Ok(Json(json!({
        "user_id": user.id,
        "email": user.email,
        "name": user.name,
        "message": "Authentication successful"
    })))
}
