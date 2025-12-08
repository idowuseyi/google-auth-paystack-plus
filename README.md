# Google Auth & Paystack Payment Integration (Rust)

This project is a robust backend service implemented in Rust, demonstrating integration with **Google OAuth 2.0** for authentication and **Paystack** for payment processing. It uses **Axum** as the web framework and **SQLx** for asynchronous PostgreSQL database interactions.

## Features

-   **Google Authentication**:
    -   Secure OAuth 2.0 flow.
    -   User profile retrieval (Email, Name, Picture).
    -   Automatic user account creation/update in the database.
    -   JWT token generation for authenticated sessions.
-   **Paystack Payment**:
    -   Initiate transactions with unique references.
    -   JWT-based authentication for payment endpoints.
    -   Secure webhook handling for transaction updates.
    -   On-demand transaction status verification.
-   **Database**:
    -   PostgreSQL persistence for Users and Transactions.
    -   Async database operations with connection pooling.
-   **Architecture**:
    -   Modular design (Routes, Services, Models, Config).
    -   Comprehensive error handling.
    -   Integration tests with mocked external services.

## Prerequisites

-   **Rust**: Latest stable version (install via [rustup](https://rustup.rs/)).
-   **PostgreSQL**: Running instance (local or remote).
-   **Google Cloud Console Project**: Credentials for OAuth 2.0.
-   **Paystack Account**: Secret Key for API access.

## Setup

1.  **Clone the repository**:
    ```bash
    git clone <repository-url>
    cd google-auth-paystack-plus
    ```

2.  **Environment Variables**:
    Create a `.env` file in the root directory based on the template below:

    ```env
    DATABASE_URL=postgres://user:password@localhost:5432/google_auth_paystack
    GOOGLE_CLIENT_ID=your_google_client_id
    GOOGLE_CLIENT_SECRET=your_google_client_secret
    GOOGLE_REDIRECT_URI=http://localhost:3000/auth/google/callback
    PAYSTACK_SECRET_KEY=your_paystack_secret_key
    JWT_SECRET=your-very-secure-random-secret-key-here
    PORT=3000
    RUST_LOG=info
    ```

    > **Important**: Generate a strong, random secret for `JWT_SECRET` in production. This is used to sign and verify authentication tokens.

3.  **Database Setup**:
    The application includes a migration runner. You can run migrations using the dedicated binary:

    ```bash
    # Run the migration tool
    cargo run --bin migrate
    ```

    Alternatively, if you have `sqlx-cli` installed:
    ```bash
    sqlx migrate run
    ```

## Running the Application

Start the server:

```bash
cargo run
```

The server will start listening on `http://0.0.0.0:3000` (or the port specified in `.env`).

## API Endpoints

### Authentication

-   **GET /auth/google**
    -   Returns the Google OAuth consent URL.
    -   Redirect the user to this URL to start the login flow.

-   **GET /auth/google/callback**
    -   Callback URL for Google.
    -   Exchanges the authorization code for an access token.
    -   Creates or updates the user in the database.
    -   Returns user details and a JWT token on success.
    -   **Response**:
        ```json
        {
          "user_id": "uuid",
          "email": "user@example.com",
          "name": "User Name",
          "token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
          "message": "Authentication successful"
        }
        ```

### Payments

-   **POST /payments/paystack/initiate**
    -   Initiates a payment transaction.
    -   **Requires Authentication**: Include JWT token in Authorization header.
    -   **Headers**:
        ```
        Authorization: Bearer <jwt-token>
        ```
    -   **Body**:
        ```json
        {
          "amount": 5000 // Amount in Kobo (e.g., 50.00 NGN)
        }
        ```
    -   **Response**:
        ```json
        {
          "reference": "unique-transaction-ref",
          "authorization_url": "https://checkout.paystack.com/..."
        }
        ```

-   **GET /payments/{reference}/status**
    -   Checks the status of a transaction.
    -   If the status is "pending" locally, it verifies with Paystack and updates the database.

-   **POST /payments/paystack/webhook**
    -   Endpoint for Paystack webhooks (e.g., `charge.success`).
    -   Updates transaction status based on events.

## Testing

The project includes integration tests that mock external APIs (Google and Paystack) to ensure reliability without making real network requests.

To run tests:

```bash
cargo test
```

## Project Structure

-   `src/bin/migrate.rs`: Database migration utility.
-   `src/config.rs`: Environment configuration loading.
-   `src/db.rs`: Database connection initialization.
-   `src/error.rs`: Centralized error handling.
-   `src/models.rs`: Database structs (User, Transaction).
-   `src/routes/`: API route handlers.
-   `src/services/`: External API integrations (Google, Paystack).
-   `src/middleware/`: Authentication middleware (JWT validation).
-   `src/utils/`: Utility functions (JWT creation/verification).
-   `tests/`: Integration tests.

## License

This project is open source and available under the [MIT License](LICENSE).
