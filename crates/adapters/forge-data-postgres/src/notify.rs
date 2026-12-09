//! Dedicated `LISTEN` helper for Postgres NOTIFY channels.

use sqlx::postgres::PgListener;
use sqlx::PgPool;

/// Long-lived listener for a single channel (one connection from the pool).
pub struct ChannelNotify {
    listener: PgListener,
}

impl ChannelNotify {
    /// Connect and `LISTEN` on `channel`. Payload strings are the NOTIFY payload.
    pub async fn connect(pool: &PgPool, channel: &str) -> Result<Self, sqlx::Error> {
        let mut listener = PgListener::connect_with(pool).await?;
        listener.listen(channel).await?;
        Ok(Self { listener })
    }

    /// Block until the next notification (or connection error).
    pub async fn recv(&mut self) -> Result<String, sqlx::Error> {
        let notification = self.listener.recv().await?;
        Ok(notification.payload().to_string())
    }
}
