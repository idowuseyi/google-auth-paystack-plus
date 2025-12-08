use crate::{db::DbPool, error::AppError, models::User, services::google::GoogleService};
use axum::{
    Json,
    extract::{Query, State},
    response::{IntoResponse, Redirect},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use tower_cookies::{Cookie, Cookies};

#[derive(Clone)]
pub struct AppState {
    pub db: DbPool,
    pub google_service: Arc<GoogleService>,
    pub paystack_service: Arc<crate::services::paystack::PaystackService>,
    pub jwt_secret: String,
}

#[derive(Deserialize)]
pub struct GoogleAuthQuery {
    #[serde(default)]
    redirect: bool,
}

pub async fn google_auth(
    State(state): State<AppState>,
    Query(query): Query<GoogleAuthQuery>,
    cookies: Cookies,
) -> impl IntoResponse {
    let (auth_url, csrf_state) = state.google_service.get_auth_url();

    // Store state in secure, HTTP-only cookie for CSRF protection
    let mut cookie = Cookie::new("oauth_state", csrf_state);
    cookie.set_http_only(true);
    cookie.set_same_site(tower_cookies::cookie::SameSite::Lax);
    cookie.set_path("/auth");
    cookie.set_max_age(tower_cookies::cookie::time::Duration::minutes(10));
    // In production with HTTPS, uncomment this:
    // cookie.set_secure(true);

    cookies.add(cookie);

    // If redirect=true, redirect to Google, otherwise return JSON
    if query.redirect {
        Redirect::temporary(&auth_url).into_response()
    } else {
        Json(json!({ "google_auth_url": auth_url })).into_response()
    }
}

#[derive(Deserialize)]
pub struct AuthCallbackParams {
    code: Option<String>,
    state: String,
    error: Option<String>,
    error_description: Option<String>,
}

pub async fn google_auth_callback(
    Query(params): Query<AuthCallbackParams>,
    State(state): State<AppState>,
    cookies: Cookies,
) -> Result<impl IntoResponse, AppError> {
    // 1. Handle OAuth errors from Google
    if let Some(error) = params.error {
        let description = params
            .error_description
            .unwrap_or_else(|| "No description provided".to_string());
        return Err(AppError::AuthError(format!(
            "Google OAuth error: {} - {}",
            error, description
        )));
    }

    // 2. Validate state parameter (CSRF protection)
    let stored_state = cookies
        .get("oauth_state")
        .map(|c| c.value().to_string())
        .ok_or_else(|| {
            AppError::AuthError(
                "Missing state cookie. Please restart the authentication flow.".to_string(),
            )
        })?;

    if stored_state != params.state {
        return Err(AppError::AuthError(
            "State parameter mismatch - possible CSRF attack detected.".to_string(),
        ));
    }

    // Remove state cookie after validation (one-time use)
    cookies.remove(Cookie::from("oauth_state"));

    // 3. Ensure code is present
    let code = params.code.ok_or_else(|| {
        AppError::AuthError("Missing authorization code from Google.".to_string())
    })?;

    // 4. Exchange code for tokens
    let token_response = state.google_service.exchange_code(&code).await?;
    let user_info = state
        .google_service
        .get_user_info(&token_response.access_token)
        .await?;

    // 5. Verify email is confirmed by Google
    if !user_info.verified_email {
        return Err(AppError::AuthError(
            "Email address not verified by Google. Please verify your email and try again."
                .to_string(),
        ));
    }

    // 6. Create or update user in database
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

    // 7. Generate JWT token for our application
    let token = crate::utils::jwt::create_jwt(user.id, &state.jwt_secret)?;

    Ok(Json(json!({
        "user_id": user.id,
        "email": user.email,
        "name": user.name,
        "token": token,
        "message": "Authentication successful"
    })))
}
