use crate::{error::AppError, models::Transaction, routes::AppState};
use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct InitiatePaymentRequest {
    pub user_id: Uuid,
    pub amount: i64, // Amount in Kobo
}

pub async fn initiate_payment(
    State(state): State<AppState>,
    Json(payload): Json<InitiatePaymentRequest>,
) -> Result<impl IntoResponse, AppError> {
    // 1. Validate user exists
    let user = sqlx::query!("SELECT email FROM users WHERE id = $1", payload.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("User not found".to_string()))?;

    // 2. Generate unique reference
    let reference = Uuid::new_v4().to_string();

    // 3. Call Paystack
    let paystack_data = state
        .paystack_service
        .initiate_transaction(&user.email, payload.amount, &reference)
        .await?;

    // 4. Save transaction
    let transaction = sqlx::query_as!(
        Transaction,
        r#"
        INSERT INTO transactions (user_id, reference, amount, status, paystack_id)
        VALUES ($1, $2, $3, 'pending', $4)
        RETURNING *
        "#,
        payload.user_id,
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

    // 2. If pending, verify with Paystack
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
    // In a real app, we should verify the signature here using a custom extractor or middleware
    Json(payload): Json<PaystackWebhookPayload>,
) -> Result<impl IntoResponse, AppError> {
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
