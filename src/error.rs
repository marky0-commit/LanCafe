use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Database error: {0}")]
    Db(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Network error: {0}")]
    Net(String),
    #[error("Crypto error: {0}")]
    Crypto(String),
    #[error("Authentication failed: {0}")]
    Auth(String),
    #[error("Billing error: {0}")]
    Billing(String),
    #[error("Policy error: {0}")]
    Policy(String),
    #[error("Configuration error: {0}")]
    Config(String),
}

pub type AppResult<T> = Result<T, AppError>;
