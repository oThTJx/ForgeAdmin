//! OpenAPI route docs for host product surfaces.

use forge_web_axum::OpenApiBuilder;
use http::Method;

use crate::openapi::common::protected;

/// Task plugin queue + schedule routes.
pub fn document_task_routes(builder: OpenApiBuilder) -> OpenApiBuilder {
    builder
        .operation(
            Method::GET,
            "/admin/jobs",
            protected("listJobs", "List jobs / dead letters", "ops", "task.access")
                .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs",
            protected(
                "enqueueJob",
                "Enqueue a registered job",
                "ops",
                "task.enqueue",
            )
            .json_request("JobEnqueueRequest")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/jobs/runs",
            protected("listJobRuns", "List durable job runs", "ops", "task.access")
                .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/jobs/runs/{id}",
            protected(
                "getJobRun",
                "Read one durable job run",
                "ops",
                "task.access",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs/dead/{id}/requeue",
            protected(
                "requeueDeadJob",
                "Requeue a dead letter",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/jobs/dead/{id}",
            protected(
                "discardDeadJob",
                "Discard a dead letter",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/jobs/dead/purge",
            protected(
                "purgeDeadJobs",
                "Purge dead letters older than retention",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::GET,
            "/admin/job-schedules",
            protected(
                "listJobSchedules",
                "List job schedules",
                "ops",
                "task.access",
            )
            .json_response("200", "ListEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules",
            protected(
                "createJobSchedule",
                "Create job schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/preview",
            protected(
                "previewJobSchedule",
                "Preview next cron firings for a schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::PUT,
            "/admin/job-schedules/{id}",
            protected(
                "updateJobSchedule",
                "Update job schedule",
                "ops",
                "task.schedule",
            )
            .json_request("JobSchedule")
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::DELETE,
            "/admin/job-schedules/{id}",
            protected(
                "deleteJobSchedule",
                "Delete job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "OkEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/pause",
            protected(
                "pauseJobSchedule",
                "Pause a job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/resume",
            protected(
                "resumeJobSchedule",
                "Resume a paused job schedule",
                "ops",
                "task.schedule",
            )
            .json_response("200", "RecordEnvelope"),
        )
        .operation(
            Method::POST,
            "/admin/job-schedules/{id}/run-now",
            protected(
                "runJobScheduleNow",
                "Enqueue a schedule's job immediately",
                "ops",
                "task.enqueue",
            )
            .json_response("200", "RecordEnvelope"),
        )
}
