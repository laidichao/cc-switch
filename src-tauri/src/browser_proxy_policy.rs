//! 检测并修复 Chromium 浏览器覆盖系统代理的 ProxyMode 策略。

const HELPER_FLAG: &str = "--ccs-browser-proxy-policy";

#[cfg(target_os = "windows")]
#[derive(Clone, Copy)]
struct PolicyLocation {
    browser: &'static str,
    current_user: bool,
    path: &'static str,
}

#[cfg(target_os = "windows")]
const POLICY_LOCATIONS: &[PolicyLocation] = &[
    PolicyLocation {
        browser: "Chrome",
        current_user: false,
        path: r"SOFTWARE\Policies\Google\Chrome",
    },
    PolicyLocation {
        browser: "Chrome",
        current_user: true,
        path: r"SOFTWARE\Policies\Google\Chrome",
    },
    PolicyLocation {
        browser: "Edge",
        current_user: false,
        path: r"SOFTWARE\Policies\Microsoft\Edge",
    },
    PolicyLocation {
        browser: "Edge",
        current_user: true,
        path: r"SOFTWARE\Policies\Microsoft\Edge",
    },
];

/// 返回设置了非 system ProxyMode 的浏览器名称，供状态页提示。
pub(crate) fn conflicts() -> Vec<String> {
    #[cfg(target_os = "windows")]
    {
        // 1. 逐个读取机器级和用户级策略，保留有覆盖设置的浏览器名称。
        let mut browsers = Vec::new();
        for location in POLICY_LOCATIONS {
            if !policy_overrides_system(location)
                || browsers
                    .iter()
                    .any(|browser: &String| browser == location.browser)
            {
                continue;
            }
            browsers.push(location.browser.to_owned());
        }
        browsers
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// 只在确有冲突时请求一次 UAC，并把受影响策略显式改为 system。
pub(crate) fn repair() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*, UI::Shell::*};

        if conflicts().is_empty() {
            return Ok(());
        }
        // 1. 当前用户策略不需要提权，避免 UAC 使用其他管理员账号时写错 HKCU。
        for location in POLICY_LOCATIONS {
            if !location.current_user {
                continue;
            }
            set_system_mode(location).map_err(|_| {
                "当前用户浏览器策略修复失败 / Current-user browser policy repair failed"
            })?;
        }
        if conflicts().is_empty() {
            return Ok(());
        }
        // 2. 剩余机器级策略通过一次提权辅助进程修复。
        let executable = std::env::current_exe()
            .map_err(|error| format!("定位 CCS 管理员辅助程序失败: {error}"))?;
        let mut file: Vec<u16> = executable.as_os_str().encode_wide().collect();
        file.push(0);
        let arguments = format!("{HELPER_FLAG} {}", std::process::id());
        let mut parameters: Vec<u16> = arguments.encode_utf16().collect();
        parameters.push(0);
        let verb: Vec<u16> = "runas\0".encode_utf16().collect();
        let mut info = SHELLEXECUTEINFOW::default();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = parameters.as_ptr();
        info.nShow = 0;
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            return Err(
                "未获得浏览器策略修复权限 / Browser policy repair permission was not granted"
                    .into(),
            );
        }
        if info.hProcess.is_null() {
            return Err("无法确认浏览器策略修复进程 / Cannot confirm policy repair helper".into());
        }
        let wait = unsafe { WaitForSingleObject(info.hProcess, u32::MAX) };
        let mut code = 1;
        let read = unsafe { GetExitCodeProcess(info.hProcess, &mut code) };
        unsafe { CloseHandle(info.hProcess) };
        if wait != 0 || read == 0 {
            return Err("无法确认浏览器策略修复结果 / Cannot confirm policy repair result".into());
        }
        if code != 0 {
            return Err(
                "浏览器代理策略修复失败，请检查管理员权限或系统策略 / Browser policy repair failed"
                    .into(),
            );
        }
        // 3. 提权进程结束后重新读取策略，确认没有组策略回写或新的覆盖。
        let remaining = conflicts();
        if !remaining.is_empty() {
            return Err(format!(
                "浏览器代理策略仍受管理 / Browser policy is still managed: {}",
                remaining.join(", ")
            ));
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("浏览器代理策略修复目前仅支持 Windows / Windows only".into())
    }
}

#[cfg(target_os = "windows")]
fn policy_overrides_system(location: &PolicyLocation) -> bool {
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ},
        RegKey,
    };

    let root = if location.current_user {
        RegKey::predef(HKEY_CURRENT_USER)
    } else {
        RegKey::predef(HKEY_LOCAL_MACHINE)
    };
    let Ok(key) = root.open_subkey_with_flags(location.path, KEY_READ) else {
        return false;
    };
    match key.get_value::<String, _>("ProxyMode") {
        Ok(mode) => !mode.eq_ignore_ascii_case("system"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

#[cfg(target_os = "windows")]
fn set_system_mode(location: &PolicyLocation) -> Result<(), ()> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE},
        RegKey,
    };

    let root = if location.current_user {
        RegKey::predef(HKEY_CURRENT_USER)
    } else {
        RegKey::predef(HKEY_LOCAL_MACHINE)
    };
    let key = match root.open_subkey_with_flags(location.path, KEY_READ | KEY_SET_VALUE) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(()),
    };
    match key.get_value::<String, _>("ProxyMode") {
        Ok(mode) if mode.eq_ignore_ascii_case("system") => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Ok(_) | Err(_) => {}
    }
    key.set_value("ProxyMode", &"system").map_err(|_| ())
}

/// 提权分支在初始化界面和用户配置之前执行，只允许修复固定浏览器策略。
pub(crate) fn helper_entry() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) != Some(HELPER_FLAG) {
        return;
    }
    if arguments.len() != 3 {
        std::process::exit(1);
    }
    let parent = match arguments[2].parse::<u32>() {
        Ok(value) if value != 0 => value,
        _ => std::process::exit(1),
    };
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, WAIT_TIMEOUT},
            System::Threading::*,
        };

        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, parent) };
        if process.is_null() || unsafe { WaitForSingleObject(process, 0) } != WAIT_TIMEOUT {
            if !process.is_null() {
                unsafe { CloseHandle(process) };
            }
            std::process::exit(1);
        }
        let mut result = Ok(());
        for location in POLICY_LOCATIONS {
            if location.current_user {
                continue;
            }
            result = set_system_mode(location);
            if result.is_err() {
                break;
            }
        }
        let parent_alive = unsafe { WaitForSingleObject(process, 0) } == WAIT_TIMEOUT;
        unsafe { CloseHandle(process) };
        if !parent_alive {
            std::process::exit(1);
        }
        std::process::exit(if result.is_ok() { 0 } else { 2 });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = parent;
        std::process::exit(1);
    }
}
