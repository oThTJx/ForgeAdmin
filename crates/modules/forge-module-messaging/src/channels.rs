//! Default log channel transports (SMTP lives in `forge-messaging-smtp`).

use forge_module_messaging_api::{ApiError, EmailTransport, MsgFuture, SmsTransport};

#[derive(Default)]
pub struct LogEmailTransport;

impl EmailTransport for LogEmailTransport {
    fn send<'a>(
        &'a self,
        to: &'a str,
        subject: &'a str,
        _body: &'a str,
    ) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(channel = "email", %to, %subject, "messaging deliver (log)");
            Ok::<(), ApiError>(())
        })
    }
}

#[derive(Default)]
pub struct LogSmsTransport;

impl SmsTransport for LogSmsTransport {
    fn send<'a>(&'a self, to: &'a str, _body: &'a str) -> MsgFuture<'a, ()> {
        Box::pin(async move {
            tracing::info!(channel = "sms", %to, "messaging deliver (log)");
            Ok::<(), ApiError>(())
        })
    }
}
