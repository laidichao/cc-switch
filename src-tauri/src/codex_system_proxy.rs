//! Windows 当前用户的系统 PAC 配置；不安装服务，不修改 VPN 网卡或路由。

use serde::{Deserialize, Serialize};

/// 只备份与代理相关的选项，关闭时按所有权比较后恢复。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SystemProxy {
    pub flags: u32,
    pub pac_url: Option<String>,
    pub server: Option<String>,
    pub bypass: Option<String>,
}

const PROXY_TYPE_DIRECT: u32 = 1;
const PROXY_TYPE_PROXY: u32 = 2;
const PROXY_TYPE_AUTO_PROXY_URL: u32 = 4;
const PROXY_TYPE_AUTO_DETECT: u32 = 8;

impl SystemProxy {
    /// WinHTTP 直接读取 AutoConfigURL；关闭 PAC 时不能把缓存地址继续发布给它。
    fn active_pac_url(&self) -> Option<&str> {
        if self.flags & PROXY_TYPE_AUTO_PROXY_URL == 0 {
            None
        } else {
            self.pac_url.as_deref()
        }
    }

    /// 手动代理、自动发现和其他程序的有效 PAC 均优先于本功能。
    fn has_external_proxy(&self) -> bool {
        self.flags & (PROXY_TYPE_PROXY | PROXY_TYPE_AUTO_DETECT) != 0
            || self
                .active_pac_url()
                .is_some_and(|url| !is_codex_pac_url(url))
    }

    /// 清除本功能拥有的 PAC 地址，同时保留外部代理写入的其他标志。
    pub(crate) fn without_auto_proxy_url(&self) -> Self {
        let flags = self.flags & !PROXY_TYPE_AUTO_PROXY_URL;
        Self {
            flags: if flags == 0 { PROXY_TYPE_DIRECT } else { flags },
            pac_url: None,
            server: self.server.clone(),
            bypass: self.bypass.clone(),
        }
    }
}

/// WinHTTP 的当前用户代理字段独立于 WinINET 的连接设置，必须单独检查所有权。
#[cfg(target_os = "windows")]
struct RegistryProxy {
    enabled: bool,
    pac_url: Option<String>,
}

#[cfg(target_os = "windows")]
impl RegistryProxy {
    fn has_external_proxy(&self) -> bool {
        self.enabled
            || self
                .pac_url
                .as_deref()
                .is_some_and(|url| !is_codex_pac_url(url))
    }

    fn matches(&self, settings: &SystemProxy) -> bool {
        self.enabled == (settings.flags & PROXY_TYPE_PROXY != 0)
            && self.pac_url.as_deref() == settings.active_pac_url()
    }
}

/// 检查两种系统代理视图，避免本地监听正常但 WinHTTP 仍使用已失效的旧 PAC。
#[cfg(target_os = "windows")]
pub(crate) fn applied(installed: &SystemProxy) -> Result<bool, String> {
    let current = read()?;
    Ok(current.flags == installed.flags
        && current.pac_url == installed.pac_url
        && read_registry()?.matches(installed)
        && crate::codex_package_proxy::applied(installed.active_pac_url()))
}

/// 启用前同时检查 WinINET 与 WinHTTP，不能覆盖只写入注册表的外部代理。
#[cfg(target_os = "windows")]
pub(crate) fn has_active_proxy() -> Result<bool, String> {
    let current = read()?;
    let registry = read_registry()?;
    Ok(
        current.flags & (PROXY_TYPE_PROXY | PROXY_TYPE_AUTO_PROXY_URL) != 0
            || registry.enabled
            || registry.pac_url.is_some(),
    )
}

/// 外部代理运行时只清理自己的 PAC；外部代理关闭后恢复仍启用的当前监听地址。
#[cfg(target_os = "windows")]
pub(crate) fn reconcile(installed: &SystemProxy) -> Result<(), String> {
    let current = read()?;
    let registry = read_registry()?;
    if current.has_external_proxy() || registry.has_external_proxy() {
        if clear_owned_pac(&current, &registry)? {
            log::warn!("[CodexDesktopProxy] external proxy active; removed owned PAC");
        }
        crate::codex_package_proxy::sync(None, false)?;
    } else if current.flags != installed.flags
        || current.pac_url != installed.pac_url
        || !registry.matches(installed)
    {
        write(installed)?;
        log::info!("[CodexDesktopProxy] synchronized system PAC with current listener");
    } else {
        crate::codex_package_proxy::sync(installed.active_pac_url(), false)?;
    }
    Ok(())
}

/// 按两处各自的所有权恢复，外部程序接管的一侧保留其新配置。
#[cfg(target_os = "windows")]
pub(crate) fn restore(installed: &SystemProxy, previous: &SystemProxy) -> Result<(), String> {
    let current = read()?;
    let registry = read_registry()?;
    if current.flags == installed.flags
        && current.pac_url == installed.pac_url
        && !registry.has_external_proxy()
    {
        return write(previous);
    }
    clear_owned_pac(&current, &registry)?;
    crate::codex_package_proxy::sync(None, true)?;
    Ok(())
}

/// 恢复记录缺失时，仅清理形如本功能生成的环回 PAC，不触碰其他代理。
#[cfg(target_os = "windows")]
pub(crate) fn clear_orphaned_codex_pac() -> Result<bool, String> {
    let current = read()?;
    let changed = clear_owned_pac(&current, &read_registry()?)?;
    crate::codex_package_proxy::sync(None, true)?;
    Ok(changed)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn applied(_: &SystemProxy) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn has_active_proxy() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn reconcile(_: &SystemProxy) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn restore(_: &SystemProxy, _: &SystemProxy) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn clear_orphaned_codex_pac() -> Result<bool, String> {
    Ok(false)
}

fn is_codex_pac_url(value: &str) -> bool {
    let Ok(parsed) = url::Url::parse(value) else {
        return false;
    };
    if parsed.scheme() != "http"
        || parsed.host_str() != Some("127.0.0.1")
        || parsed.port().is_none()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }
    let Some(name) = parsed.path().strip_prefix("/codex-") else {
        return false;
    };
    let Some(id) = name.strip_suffix(".pac") else {
        return false;
    };
    uuid::Uuid::parse_str(id).is_ok()
}

#[cfg(target_os = "windows")]
pub(crate) fn read() -> Result<SystemProxy, String> {
    use std::{mem::size_of, ptr};
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Networking::WinInet::*;

    // 1. 读取 WinINET 的 LAN 连接配置；WinHTTP 的注册表视图由 read_registry 独立核对。
    let mut options = [INTERNET_PER_CONN_OPTIONW::default(); 4];
    for (option, kind) in options.iter_mut().zip([
        INTERNET_PER_CONN_FLAGS,
        INTERNET_PER_CONN_AUTOCONFIG_URL,
        INTERNET_PER_CONN_PROXY_SERVER,
        INTERNET_PER_CONN_PROXY_BYPASS,
    ]) {
        option.dwOption = kind;
    }
    let mut list = INTERNET_PER_CONN_OPTION_LISTW::default();
    list.dwSize = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    list.dwOptionCount = options.len() as u32;
    list.pOptions = options.as_mut_ptr();
    let mut length = list.dwSize;
    // 指针仅在同步 API 调用期间有效；返回的字符串按 WinINET 契约由 GlobalFree 释放。
    let success = unsafe {
        InternetQueryOptionW(
            ptr::null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            &mut list as *mut _ as *mut _,
            &mut length,
        )
    };
    let failure = std::io::Error::last_os_error();
    let flags = unsafe { options[0].Value.dwValue };
    let mut strings = Vec::new();
    for option in &options[1..] {
        let pointer = unsafe { option.Value.pszValue };
        let value = if pointer.is_null() {
            None
        } else {
            let mut length = 0;
            unsafe {
                while *pointer.add(length) != 0 {
                    length += 1;
                }
                let value = String::from_utf16_lossy(std::slice::from_raw_parts(pointer, length));
                GlobalFree(pointer as *mut _);
                if value.is_empty() {
                    None
                } else {
                    Some(value)
                }
            }
        };
        strings.push(value);
    }
    if success == 0 {
        return Err(format!(
            "读取 Windows 系统代理失败 / Cannot read system proxy: {failure}"
        ));
    }
    Ok(SystemProxy {
        flags,
        pac_url: strings.remove(0),
        server: strings.remove(0),
        bypass: strings.remove(0),
    })
}

#[cfg(target_os = "windows")]
pub(crate) fn write(settings: &SystemProxy) -> Result<(), String> {
    // 两处都写完再广播刷新，避免新请求读到旧的 AutoConfigURL。
    write_native(settings)?;
    write_registry(settings)?;
    notify_change()?;
    crate::codex_package_proxy::sync(settings.active_pac_url(), true)
}

#[cfg(target_os = "windows")]
fn write_native(settings: &SystemProxy) -> Result<(), String> {
    use std::{mem::size_of, ptr};
    use windows_sys::Win32::Networking::WinInet::*;

    // 1. 保持静态代理地址和绕过列表；仅切换 flags 与 PAC URL。
    let mut pac: Vec<u16> = settings
        .pac_url
        .as_deref()
        .unwrap_or("")
        .encode_utf16()
        .collect();
    pac.push(0);
    let mut options = [INTERNET_PER_CONN_OPTIONW::default(); 2];
    options[0].dwOption = INTERNET_PER_CONN_FLAGS;
    options[0].Value.dwValue = settings.flags;
    options[1].dwOption = INTERNET_PER_CONN_AUTOCONFIG_URL;
    options[1].Value.pszValue = pac.as_mut_ptr();
    let mut list = INTERNET_PER_CONN_OPTION_LISTW::default();
    list.dwSize = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    list.dwOptionCount = options.len() as u32;
    list.pOptions = options.as_mut_ptr();
    let success = unsafe {
        InternetSetOptionW(
            ptr::null(),
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            &list as *const _ as *const _,
            list.dwSize,
        )
    };
    if success == 0 {
        return Err(format!(
            "设置 Windows 系统代理失败 / Cannot set system proxy: {}",
            std::io::Error::last_os_error()
        ));
    }

    Ok(())
}

/// 只同步 PAC 和手动代理开关，保留其他程序维护的代理地址及绕过列表。
#[cfg(target_os = "windows")]
fn write_registry(settings: &SystemProxy) -> Result<(), String> {
    use winreg::enums::KEY_SET_VALUE;

    let key = registry_key(KEY_SET_VALUE)?;
    let enabled = u32::from(settings.flags & PROXY_TYPE_PROXY != 0);
    key.set_value("ProxyEnable", &enabled)
        .map_err(|error| format!("同步系统代理开关失败 / Cannot sync proxy flag: {error}"))?;
    match settings.active_pac_url() {
        Some(url) => key
            .set_value("AutoConfigURL", &url)
            .map_err(|error| format!("同步系统 PAC 失败 / Cannot sync PAC: {error}")),
        None => delete_registry_pac(&key),
    }
}

#[cfg(target_os = "windows")]
fn read_registry() -> Result<RegistryProxy, String> {
    use winreg::enums::KEY_READ;

    let key = registry_key(KEY_READ)?;
    let enabled = match key.get_value::<u32, _>("ProxyEnable") {
        Ok(value) => value != 0,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            return Err(format!(
                "读取系统代理开关失败 / Cannot read proxy flag: {error}"
            ))
        }
    };
    let pac_url = match key.get_value::<String, _>("AutoConfigURL") {
        Ok(value) if value.is_empty() => None,
        Ok(value) => Some(value),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("读取系统 PAC 失败 / Cannot read PAC: {error}")),
    };
    Ok(RegistryProxy { enabled, pac_url })
}

#[cfg(target_os = "windows")]
fn registry_key(access: u32) -> Result<winreg::RegKey, String> {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            access,
        )
        .map_err(|error| format!("打开系统代理设置失败 / Cannot open proxy settings: {error}"))
}

#[cfg(target_os = "windows")]
fn delete_registry_pac(key: &winreg::RegKey) -> Result<(), String> {
    match key.delete_value("AutoConfigURL") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("清除系统 PAC 失败 / Cannot clear PAC: {error}")),
    }
}

/// 逐处清除可识别的本功能地址，不把另一处的外部代理配置覆盖回去。
#[cfg(target_os = "windows")]
fn clear_owned_pac(current: &SystemProxy, registry: &RegistryProxy) -> Result<bool, String> {
    let native_owned = current.pac_url.as_deref().is_some_and(is_codex_pac_url);
    let registry_owned = registry.pac_url.as_deref().is_some_and(is_codex_pac_url);
    if native_owned {
        write_native(&current.without_auto_proxy_url())?;
    }
    if registry_owned {
        delete_registry_pac(&registry_key(winreg::enums::KEY_SET_VALUE)?)?;
    }
    if native_owned || registry_owned {
        notify_change()?;
    }
    Ok(native_owned || registry_owned)
}

#[cfg(target_os = "windows")]
fn notify_change() -> Result<(), String> {
    use std::ptr;
    use windows_sys::Win32::Networking::WinInet::*;

    // 通知使用系统代理的应用刷新配置；不结束或重启 Codex。
    for option in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
        let notified = unsafe { InternetSetOptionW(ptr::null(), option, ptr::null(), 0) };
        if notified == 0 {
            return Err(format!(
                "刷新 Windows 系统代理失败 / Cannot refresh system proxy: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn read() -> Result<SystemProxy, String> {
    Err("Codex 桌面域名代理目前仅支持 Windows / Windows only".into())
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn write(_: &SystemProxy) -> Result<(), String> {
    Err("Codex 桌面域名代理目前仅支持 Windows / Windows only".into())
}
