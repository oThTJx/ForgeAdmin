//! Demo job shipped with the task module (replaces host-local EchoJob).

use forge_jobs::{JobFuture, JobHandler, JobInvokeContext};

pub struct EchoJob;

impl JobHandler for EchoJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move { Ok(serde_json::json!({ "echo": ctx.payload })) })
    }
}
