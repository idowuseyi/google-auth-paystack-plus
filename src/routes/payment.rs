use crate::{error::AppError, middleware::auth::AuthUser, models::Transaction, routes::AppState};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::HeaderMap,
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::json;

// Minimum payment amount in kobo (100 Naira = 10,000 kobo)
const MIN_AMOUNT_KOBO: i64 = 10_000;

#[derive(Deserialize)]
pub struct InitiatePaymentRequest {
    #[serde(deserialize_with = "deserialize_amount")]
    pub amount: i64,
}

/// Custom deserializer that accepts both integers and floats
/// Converts floats to integers (kobo) and validates minimum amount
fn deserialize_amount<'de, D>(deserializer: D) -> Result<i64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::{self, Visitor};
    use std::fmt;

    struct AmountVisitor;

    impl<'de> Visitor<'de> for AmountVisitor {
        type Value = i64;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("an integer or floating point number representing amount in kobo")
        }

        fn visit_i64<E>(self, value: i64) -> Result<i64, E>
        where
            E: de::Error,
        {
            if value < MIN_AMOUNT_KOBO {
                return Err(E::custom(format!(
                    "Amount must be at least {} kobo (100 Naira). Received: {} kobo ({:.2} Naira)",
                    MIN_AMOUNT_KOBO,
                    value,
                    value as f64 / 100.0
                )));
            }
            Ok(value)
        }

        fn visit_u64<E>(self, value: u64) -> Result<i64, E>
        where
            E: de::Error,
        {
            let value_i64 = value as i64;
            if value_i64 < MIN_AMOUNT_KOBO {
                return Err(E::custom(format!(
                    "Amount must be at least {} kobo (100 Naira). Received: {} kobo ({:.2} Naira)",
                    MIN_AMOUNT_KOBO,
                    value_i64,
                    value_i64 as f64 / 100.0
                )));
            }
            Ok(value_i64)
        }

        fn visit_f64<E>(self, value: f64) -> Result<i64, E>
        where
            E: de::Error,
        {
            // Convert to integer (round to nearest)
            let value_i64 = value.round() as i64;

            if value_i64 < MIN_AMOUNT_KOBO {
                return Err(E::custom(format!(
                    "Amount must be at least {} kobo (100 Naira). Received: {:.2} kobo ({:.2} Naira)",
                    MIN_AMOUNT_KOBO,
                    value,
                    value / 100.0
                )));
            }

            // Warn if there was a decimal part
            if (value - value_i64 as f64).abs() > 0.01 {
                return Err(E::custom(format!(
                    "Amount should be a whole number in kobo. Received: {:.2}. Did you mean {} kobo ({:.2} Naira)?",
                    value,
                    value_i64,
                    value_i64 as f64 / 100.0
                )));
            }

            Ok(value_i64)
        }
    }

    deserializer.deserialize_any(AmountVisitor)
}

pub async fn initiate_payment(
    State(state): State<AppState>,
    auth_user: AuthUser,
    Json(payload): Json<InitiatePaymentRequest>,
) -> Result<impl IntoResponse, AppError> {
    // 1. Validate user exists
    let user = sqlx::query!("SELECT email FROM users WHERE id = $1", auth_user.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    // 2. Check for existing transaction (idempotency)
    // Look for pending or successful transactions with same user_id and amount in last 10 minutes
    let existing_transaction = sqlx::query_as!(
        Transaction,
        r#"
        SELECT * FROM transactions 
        WHERE user_id = $1 
        AND amount = $2 
        AND status IN ('pending', 'success')
        AND created_at > NOW() - INTERVAL '10 minutes'
        ORDER BY created_at DESC
        LIMIT 1
        "#,
        auth_user.user_id,
        payload.amount
    )
    .fetch_optional(&state.db)
    .await?;

    // If duplicate found, return existing transaction
    if let Some(transaction) = existing_transaction {
        // Re-fetch authorization URL (Paystack URLs can expire)
        let paystack_data = state
            .paystack_service
            .initiate_transaction(&user.email, payload.amount, &transaction.reference)
            .await?;

        return Ok(Json(json!({
            "reference": transaction.reference,
            "authorization_url": paystack_data.authorization_url,
            "duplicate": true
        })));
    }

    // 3. Generate unique reference
    let reference = uuid::Uuid::new_v4().to_string();

    // 4. Call Paystack
    let paystack_data = state
        .paystack_service
        .initiate_transaction(&user.email, payload.amount, &reference)
        .await?;

    // 5. Save transaction
    let transaction = sqlx::query_as!(
        Transaction,
        r#"
        INSERT INTO transactions (user_id, reference, amount, status, paystack_id)
        VALUES ($1, $2, $3, 'pending', $4)
        RETURNING *
        "#,
        auth_user.user_id,
        reference,
        payload.amount,
        paystack_data.access_code // Storing access_code as paystack_id for now, or could be reference
    )
    .fetch_one(&state.db)
    .await?;

    Ok(Json(json!({
        "reference": transaction.reference,
        "authorization_url": paystack_data.authorization_url
    })))
}

pub async fn get_transaction_status(
    Path(reference): Path<String>,
    State(state): State<AppState>,
    auth_user: AuthUser, // Required authentication
) -> Result<impl IntoResponse, AppError> {
    // 1. Get transaction from DB
    let transaction = sqlx::query_as!(
        Transaction,
        "SELECT * FROM transactions WHERE reference = $1",
        reference
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("Transaction not found".to_string()))?;

    // 2. Verify ownership (authorization check)
    if transaction.user_id != auth_user.user_id {
        return Err(AppError::AuthError(
            "You do not have permission to view this transaction".to_string(),
        ));
    }

    // 3. If pending, verify with Paystack
    if transaction.status == "pending" {
        let verify_data = state
            .paystack_service
            .verify_transaction(&reference)
            .await?;

        if verify_data.status != "pending" {
            // Update DB
            let updated_transaction = sqlx::query_as!(
                Transaction,
                "UPDATE transactions SET status = $1, updated_at = NOW() WHERE id = $2 RETURNING *",
                verify_data.status,
                transaction.id
            )
            .fetch_one(&state.db)
            .await?;

            return Ok(Json(json!({
                "reference": updated_transaction.reference,
                "status": updated_transaction.status,
                "amount": updated_transaction.amount,
                "paid_at": verify_data.paid_at
            })));
        }
    }

    Ok(Json(json!({
        "reference": transaction.reference,
        "status": transaction.status,
        "amount": transaction.amount,
        "paid_at": null // Or fetch from DB if we stored it
    })))
}

#[derive(Deserialize)]
pub struct PaystackWebhookPayload {
    event: String,
    data: serde_json::Value,
}

pub async fn paystack_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes, // Get raw bytes for signature verification
) -> Result<impl IntoResponse, AppError> {
    // 1. Extract signature from headers
    let signature = headers
        .get("x-paystack-signature")
        .and_then(|h| h.to_str().ok())
        .ok_or_else(|| AppError::AuthError("Missing x-paystack-signature header".to_string()))?;

    // 2. Convert body to string for signature verification
    let payload_str = std::str::from_utf8(&body)
        .map_err(|_| AppError::InvalidInput("Invalid UTF-8 in webhook payload".to_string()))?;

    // 3. Verify signature
    crate::utils::webhook::verify_paystack_signature(
        payload_str,
        signature,
        state.paystack_service.secret_key(),
    )?;

    // 4. Parse payload after verification
    let payload: PaystackWebhookPayload = serde_json::from_slice(&body)
        .map_err(|e| AppError::InvalidInput(format!("Invalid webhook payload: {}", e)))?;

    // 5. Process webhook event
    if payload.event == "charge.success" {
        if let Some(reference) = payload.data.get("reference").and_then(|v| v.as_str()) {
            sqlx::query!(
                "UPDATE transactions SET status = 'success', updated_at = NOW() WHERE reference = $1",
                reference
            )
            .execute(&state.db)
            .await?;
        }
    }

    Ok(Json(json!({ "status": true })))
}
