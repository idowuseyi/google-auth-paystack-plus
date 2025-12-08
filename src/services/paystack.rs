use crate::config::Config;
use crate::error::AppError;
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Debug)]
pub struct InitializeTransactionRequest {
    pub email: String,
    pub amount: String, // Paystack expects amount in kobo as string or number, but string is safer for serialization
    pub reference: String,
    pub callback_url: Option<String>,
}

#[derive(Deserialize, Debug)]
pub struct InitializeTransactionResponse {
    pub status: bool,
    pub message: String,
    pub data: InitializeTransactionData,
}

#[derive(Deserialize, Debug)]
pub struct InitializeTransactionData {
    pub authorization_url: String,
    pub access_code: String,
    pub reference: String,
}

#[derive(Deserialize, Debug)]
pub struct VerifyTransactionResponse {
    pub status: bool,
    pub message: String,
    pub data: VerifyTransactionData,
}

#[derive(Deserialize, Debug)]
pub struct VerifyTransactionData {
    pub status: String,
    pub reference: String,
    pub amount: i64,
    pub paid_at: Option<String>,
    pub channel: Option<String>,
    pub currency: Option<String>,
}

pub struct PaystackService {
    client: Client,
    config: Config,
    base_url: String,
}

impl PaystackService {
    pub fn new(config: Config) -> Self {
        Self {
            client: Client::new(),
            config,
            base_url: "https://api.paystack.co".to_string(),
        }
    }

    pub fn with_base_url(mut self, url: String) -> Self {
        self.base_url = url;
        self
    }

    pub async fn initiate_transaction(
        &self,
        email: &str,
        amount: i64,
        reference: &str,
    ) -> Result<InitializeTransactionData, AppError> {
        let request = InitializeTransactionRequest {
            email: email.to_string(),
            amount: amount.to_string(),
            reference: reference.to_string(),
            callback_url: None, // Can be set if needed
        };

        let response = self
            .client
            .post(format!("{}/transaction/initialize", self.base_url))
            .bearer_auth(&self.config.paystack_secret_key)
            .json(&request)
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response.text().await?;
            return Err(AppError::PaymentError(format!(
                "Paystack initialization failed: {}",
                error_text
            )));
        }

        let response_body = response.json::<InitializeTransactionResponse>().await?;
        if !response_body.status {
            return Err(AppError::PaymentError(response_body.message));
        }

        Ok(response_body.data)
    }

    pub async fn verify_transaction(
        &self,
        reference: &str,
    ) -> Result<VerifyTransactionData, AppError> {
        let response = self
            .client
            .get(&format!(
                "{}/transaction/verify/{}",
                self.base_url, reference
            ))
            .bearer_auth(&self.config.paystack_secret_key)
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response.text().await?;
            return Err(AppError::PaymentError(format!(
                "Paystack verification failed: {}",
                error_text
            )));
        }

        let response_body = response.json::<VerifyTransactionResponse>().await?;
        if !response_body.status {
            return Err(AppError::PaymentError(response_body.message));
        }

        Ok(response_body.data)
    }

    /// Get the Paystack secret key for webhook signature validation
    pub fn secret_key(&self) -> &str {
        &self.config.paystack_secret_key
    }
}
