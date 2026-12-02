//! Sample registered job so the queue has at least one executable handler.

use forge_jobs::{JobFuture, JobHandler, JobInvokeContext};

pub struct EchoJob;

impl JobHandler for EchoJob {
    fn invoke<'a>(&'a self, ctx: JobInvokeContext<'a>) -> JobFuture<'a> {
        Box::pin(async move {
            tracing::info!(job_id = %ctx.job.job_id, attempt = ctx.job.attempt, "demo.echo ran");
            Ok(serde_json::json!({ "echo": ctx.payload }))
        })
    }
}
