//! 同步 Microsoft Store 版 Codex 的隔离代理视图；不启动或结束 Codex。

#[cfg(target_os = "windows")]
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// 包内 worker 在收到放行文件前不能写入；取得句柄后由本次调用负责终止和回收。
#[cfg(target_os = "windows")]
struct Helper {
    outer: Child,
    worker: Option<OwnedHandle>,
}

#[cfg(target_os = "windows")]
impl Helper {
    fn stop(&mut self) -> Result<(), String> {
        use windows_sys::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
        if let Some(worker) = &self.worker {
            unsafe {
                let terminated = TerminateProcess(worker.as_raw_handle(), 1);
                let waited = WaitForSingleObject(worker.as_raw_handle(), 5000);
                if waited != 0 {
                    return Err(format!(
                        "Package helper cleanup failed: terminate={terminated}, wait={waited}"
                    ));
                }
            }
        }
        self.worker = None;
        let _ = self.outer.kill();
        self.outer.wait().map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(target_os = "windows")]
impl Drop for Helper {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            log::error!("{error}");
        }
    }
}

/// 系统 PAC 未变时限制包内检查频率；写入、恢复及退出仍立即同步。
#[cfg(target_os = "windows")]
#[derive(Default)]
struct LastSync {
    checked_at: Option<Instant>,
    pac_url: Option<String>,
    applied: bool,
}

#[cfg(target_os = "windows")]
static LAST_SYNC: OnceLock<Mutex<LastSync>> = OnceLock::new();

/// 在现有生命周期锁内执行一次短时包内同步，成功后才缓存当前地址。
#[cfg(target_os = "windows")]
pub(crate) fn sync(pac_url: Option<&str>, force: bool) -> Result<(), String> {
    let mut last = LAST_SYNC
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|error| error.to_string())?;
    if !force
        && last.pac_url.as_deref() == pac_url
        && last
            .checked_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
    {
        return Ok(());
    }
    last.applied = false;
    last.checked_at = None;
    // 每次使用独立临时目录；短时辅助进程结束后清理，不持久化凭据或配置副本。
    let temp = tempfile::Builder::new()
        .prefix("ccs-codex-package-proxy-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let script = temp.path().join("sync.ps1");
    let result = temp.path().join("result.json");
    std::fs::write(
        &script,
        format!("\u{feff}{}", include_str!("codex_package_proxy.ps1")),
    )
    .map_err(|error| error.to_string())?;
    let root = std::env::var_os("SystemRoot").ok_or("Missing SystemRoot")?;
    let powershell =
        std::path::PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(powershell);
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(&script)
        .arg("-ResultPath")
        .arg(&result)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    if let Some(url) = pac_url {
        command.arg("-PacUrl").arg(url);
    }
    // FILETIME 使用 1601 年纪元；用于拒绝 PID 重用指向的旧进程。
    let launched_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos()
        / 100
        + 116444736000000000;
    let mut helper = Helper {
        outer: command.spawn().map_err(|error| error.to_string())?,
        worker: None,
    };
    let started = Instant::now();
    loop {
        let pid_file = result.with_extension("json.pid");
        if helper.worker.is_none() && pid_file.exists() {
            use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};
            #[derive(serde::Deserialize)]
            struct WorkerId {
                pid: u32,
                created: u64,
            }
            let identity: WorkerId = serde_json::from_str(
                &std::fs::read_to_string(&pid_file).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            let raw = unsafe {
                OpenProcess(
                    PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION | 0x00100000,
                    0,
                    identity.pid,
                )
            };
            if raw.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
            let mut created = FILETIME::default();
            let mut exited = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if unsafe { GetProcessTimes(raw, &mut created, &mut exited, &mut kernel, &mut user) }
                == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let created_at =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            if u128::from(created_at) < launched_at || created_at != identity.created {
                return Err("Stale package helper process".into());
            }
            helper.worker = Some(handle);
            std::fs::write(result.with_extension("json.go"), b"ready")
                .map_err(|error| error.to_string())?;
        }
        if helper
            .outer
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            break;
        }
        if started.elapsed() >= Duration::from_secs(15) {
            return Err("Codex 包内代理同步超时 / Package proxy sync timed out".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let text = std::fs::read_to_string(&result)
        .map_err(|error| format!("无法读取包内代理同步结果 / Missing package result: {error}"))?;
    #[derive(serde::Deserialize)]
    struct ResultData {
        applied: bool,
        error: String,
    }
    let data: ResultData = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("包内代理同步结果无效 / Invalid package result: {error}"))?;
    if !data.error.is_empty() {
        return Err(format!(
            "Codex 包内代理同步失败 / Package proxy sync failed: {}",
            data.error
        ));
    }
    helper.stop()?;
    last.pac_url = pac_url.map(str::to_owned);
    last.applied = data.applied;
    last.checked_at = Some(Instant::now());
    Ok(())
}

/// 状态查询复用最近的包内结果，不为界面轮询创建辅助进程。
#[cfg(target_os = "windows")]
pub(crate) fn applied(pac_url: Option<&str>) -> bool {
    LAST_SYNC
        .get()
        .and_then(|state| state.lock().ok())
        .is_some_and(|last| {
            last.checked_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
                && last.pac_url.as_deref() == pac_url
                && last.applied
        })
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn sync(_: Option<&str>, _: bool) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn applied(_: Option<&str>) -> bool {
    true
}
