//! Host/process telemetry for the server monitoring page.
//!
//! A single [`System`] is kept behind a mutex so CPU usage is measured between
//! polls (first snapshot after boot reports 0%, later ones are real).

use serde::Serialize;
use std::sync::{Mutex, OnceLock};
use sysinfo::{Disks, Pid, ProcessesToUpdate, System};

static SYS: OnceLock<Mutex<System>> = OnceLock::new();

#[derive(Serialize)]
pub struct HostInfo {
    pub name: Option<String>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub arch: String,
    pub uptime_secs: u64,
}

#[derive(Serialize)]
pub struct CpuInfo {
    pub cores: usize,
    pub brand: Option<String>,
    /// Whole-machine usage in percent (0–100).
    pub usage_percent: f32,
}

#[derive(Serialize)]
pub struct MemoryInfo {
    /// Bytes.
    pub total: u64,
    /// Bytes.
    pub used: u64,
    /// Bytes.
    pub available: u64,
}

#[derive(Serialize)]
pub struct DiskInfo {
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub total: u64,
    pub available: u64,
}

#[derive(Serialize)]
pub struct ProcessInfo {
    pub rss_bytes: u64,
    pub cpu_percent: f32,
    pub threads: usize,
}

#[derive(Serialize)]
pub struct MonitorSnapshot {
    pub host: HostInfo,
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub disks: Vec<DiskInfo>,
    pub process: ProcessInfo,
}

pub fn snapshot() -> MonitorSnapshot {
    let mut sys = SYS
        .get_or_init(|| Mutex::new(System::new_all()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let pid = sysinfo::get_current_pid().ok();
    let ids: Vec<Pid> = pid.into_iter().collect();
    if !ids.is_empty() {
        sys.refresh_processes(ProcessesToUpdate::Some(&ids), false);
    }

    let total = sys.total_memory();
    let available = sys.available_memory();
    let cpus = sys.cpus();
    let first = cpus.first();

    let process = pid
        .and_then(|pid| sys.process(pid))
        .map(|p| ProcessInfo {
            rss_bytes: p.memory(),
            cpu_percent: p.cpu_usage(),
            threads: p.tasks().map(|t| t.len()).unwrap_or(0),
        })
        .unwrap_or(ProcessInfo {
            rss_bytes: 0,
            cpu_percent: 0.0,
            threads: 0,
        });

    let disks = Disks::new_with_refreshed_list()
        .list()
        .iter()
        .map(|d| DiskInfo {
            name: d.name().to_string_lossy().into_owned(),
            mount: d.mount_point().to_string_lossy().into_owned(),
            file_system: d.file_system().to_string_lossy().into_owned(),
            total: d.total_space(),
            available: d.available_space(),
        })
        .collect();

    MonitorSnapshot {
        host: HostInfo {
            name: System::host_name(),
            os: System::name()
                .zip(System::os_version())
                .map(|(n, v)| format!("{n} {v}")),
            kernel: System::kernel_version(),
            arch: System::cpu_arch(),
            uptime_secs: System::uptime(),
        },
        cpu: CpuInfo {
            cores: cpus.len(),
            brand: first.map(|c| c.brand().trim().to_string()),
            usage_percent: sys.global_cpu_usage(),
        },
        memory: MemoryInfo {
            total,
            used: total.saturating_sub(available),
            available,
        },
        disks,
        process,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reports_host_metrics() {
        let snap = snapshot();
        assert!(snap.cpu.cores >= 1);
        assert!(snap.memory.total > 0);
        assert!(snap.memory.used <= snap.memory.total);
        assert!(!snap.host.arch.is_empty());
        let value = serde_json::to_value(&snap).expect("serializable");
        assert!(value.get("host").is_some());
        assert!(value.get("disks").is_some());
    }
}
