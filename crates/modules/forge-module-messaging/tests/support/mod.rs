//! Shared test drivers: configured transports that never touch the network.
#![allow(dead_code)]

use forge_module_messaging_api::{
    DeliveryReceipt, EmailMessage, EmailTransport, SendFuture, SenderInfo, SmsMessage,
    SmsTransport,
};

pub struct TestEmailTransport;

impl EmailTransport for TestEmailTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("test")
    }

    fn send<'a>(&'a self, _message: &'a EmailMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async { Ok(DeliveryReceipt::accepted(Some("test-email".into()))) })
    }
}

pub struct TestSmsTransport;

impl SmsTransport for TestSmsTransport {
    fn sender(&self) -> SenderInfo {
        SenderInfo::configured("test")
    }

    fn send_message<'a>(&'a self, _message: &'a SmsMessage) -> SendFuture<'a, DeliveryReceipt> {
        Box::pin(async { Ok(DeliveryReceipt::accepted(Some("test-sms".into()))) })
    }
}