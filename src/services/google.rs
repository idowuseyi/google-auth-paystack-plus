use crate::config::Config;
use crate::error::AppError;
use reqwest::Client;
use serde::Deserialize;
use base64::{Engine as _, engine::general_purpose};

#[derive(Deserialize, Debug)]
pub struct GoogleTokenResponse {
    pub access_token: String,
    pub id_token: String,
    pub token_type: String,
    pub expires_in: i64,
}

#[derive(Deserialize, Debug)]
pub struct GoogleUserInfo {
    pub id: String,
    pub email: String,
    pub verified_email: bool,
    pub name: String,
    pub picture: String,
}

pub struct GoogleService {
    client: Client,
    config: Config,
    token_url: String,
    user_info_url: String,
}

impl GoogleService {
    pub fn new(config: Config) -> Self {
        Self {
            client: Client::new(),
            config,
            token_url: "https://oauth2.googleapis.com/token".to_string(),
            user_info_url: "https://www.googleapis.com/oauth2/v2/userinfo".to_string(),
        }
    }

    pub fn with_base_url(mut self, url: String) -> Self {
        self.token_url = format!("{}/token", url);
        self.user_info_url = format!("{}/oauth2/v2/userinfo", url);
        self
    }

    pub fn get_auth_url(&self) -> (String, String) {
        let state = self.generate_state();
        
        let auth_url = format!(
            "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope=openid%20email%20profile&state={}",
            &self.config.google_client_id,
            urlencoding::encode(&self.config.google_redirect_uri),
            urlencoding::encode(&state)
        );
        
        (auth_url, state)
    }

    fn generate_state(&self) -> String {
        // Generate 32 bytes (256 bits) of cryptographically secure random data
        use rand::RngCore;
        let mut random_bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut random_bytes);
        general_purpose::URL_SAFE_NO_PAD.encode(random_bytes)
    }

    pub async fn exchange_code(&self, code: &str) -> Result<GoogleTokenResponse, AppError> {
        let params = [
            ("client_id", self.config.google_client_id.as_str()),
            ("client_secret", self.config.google_client_secret.as_str()),
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", self.config.google_redirect_uri.as_str()),
        ];

        let response = self
            .client
            .post(&self.token_url)
            .form(&params)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            tracing::error!(
                "Google token exchange failed. Status: {}, Body: {}",
                status,
                error_text
            );
            return Err(AppError::AuthError(format!(
                "Failed to exchange code: {}",
                error_text
            )));
        }

        let token_data = response.json::<GoogleTokenResponse>().await?;
        Ok(token_data)
    }

    pub async fn get_user_info(&self, access_token: &str) -> Result<GoogleUserInfo, AppError> {
        let response = self
            .client
            .get(&self.user_info_url)
            .bearer_auth(access_token)
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            tracing::error!(
                "Google user info fetch failed. Status: {}, Body: {}",
                status,
                error_text
            );
            return Err(AppError::AuthError(format!(
                "Failed to fetch user info: Status {}, Body {}",
                status, error_text
            )));
        }

        let user_info = response.json::<GoogleUserInfo>().await?;
        Ok(user_info)
    }
}
