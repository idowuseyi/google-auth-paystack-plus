use crate::error::AppError;
use hmac::{Hmac, Mac};
use sha2::Sha512;

type HmacSha512 = Hmac<Sha512>;

/// Verify Paystack webhook signature using HMAC-SHA512
pub fn verify_paystack_signature(
    payload: &str,
    signature: &str,
    secret: &str,
) -> Result<(), AppError> {
    let mut mac = HmacSha512::new_from_slice(secret.as_bytes())
        .map_err(|e| AppError::Internal(format!("HMAC initialization error: {}", e)))?;

    mac.update(payload.as_bytes());

    let expected_signature = hex::encode(mac.finalize().into_bytes());

    if expected_signature != signature {
        return Err(AppError::AuthError(
            "Invalid webhook signature - possible forgery detected".to_string(),
        ));
    }

    Ok(())
}
