param(
    [string]$PacUrl = '',
    [Parameter(Mandatory = $true)][string]$ResultPath,
    [switch]$InsidePackage,
    [long]$DeadlineTicks = 0
)

$ErrorActionPreference = 'Stop'
function Test-OwnedPac([string]$Value) {
    if ($Value -notmatch '^http://127\.0\.0\.1:([0-9]{1,5})/codex-([0-9a-fA-F-]{36})\.pac$') { return $false }
    $id = [Guid]::Empty
    return ([int]$Matches[1] -gt 0 -and [int]$Matches[1] -le 65535 -and [Guid]::TryParseExact($Matches[2], 'D', [ref]$id))
}
function Write-Result([bool]$Applied, [string]$Failure = '') {
    $pending = $ResultPath + '.' + $PID + '.tmp'
    @{ applied = $Applied; error = $Failure } | ConvertTo-Json -Compress |
        Set-Content -LiteralPath $pending -Encoding UTF8
    [IO.File]::Move($pending, $ResultPath)
}

try {
    if ($InsidePackage) {
        # 先登记本次短时进程，超时时启动方可准确终止它，防止退出后迟到写入。
        @{ pid = $PID; created = [Diagnostics.Process]::GetCurrentProcess().StartTime.ToUniversalTime().ToFileTimeUtc() } |
            ConvertTo-Json -Compress | Set-Content -LiteralPath ($ResultPath + '.pid.tmp') -Encoding ASCII
        [IO.File]::Move(($ResultPath + '.pid.tmp'), ($ResultPath + '.pid'))
        # Rust 先取得此进程的句柄，再放行；任何返回路径都会终止并等待此进程。
        while (-not (Test-Path -LiteralPath ($ResultPath + '.go'))) {
            if ([DateTime]::UtcNow.Ticks -ge $DeadlineTicks) { throw 'Codex package proxy request expired' }
            Start-Sleep -Milliseconds 25
        }
        if ($DeadlineTicks -le 0 -or [DateTime]::UtcNow.Ticks -ge $DeadlineTicks) {
            throw 'Codex package proxy request expired'
        }
    }
    # 只接受本功能生成的本地 PAC；不会传入上游地址、认证或其他 Codex 配置。
    if ($PacUrl -and -not (Test-OwnedPac $PacUrl)) { throw 'Invalid CC Switch PAC URL' }
    if (-not $InsidePackage) {
        $package = Get-AppxPackage -Name 'OpenAI.Codex' | Select-Object -First 1
        if (-not $package) {
            Write-Result $true
            exit 0
        }
        # 由 Windows 创建包内进程，访问与商店版 Codex 相同的隔离注册表。
        $expires = [DateTime]::UtcNow.AddSeconds(8).Ticks
        $arguments = '-NoProfile -NonInteractive -WindowStyle Hidden -File "{0}" -InsidePackage -ResultPath "{1}" -DeadlineTicks {2}' -f $PSCommandPath, $ResultPath, $expires
        if ($PacUrl) { $arguments += ' -PacUrl "{0}"' -f $PacUrl }
        # cmdlet 直接启动控制台程序会先闪窗，再执行 Hidden；由无控制台的宿主在创建时隐藏子进程。
        $launcher = Join-Path (Split-Path -Parent $ResultPath) 'launch.vbs'
        $hiddenCommand = '"{0}" {1}' -f "$PSHOME\powershell.exe", $arguments
        $launcherCode = 'WScript.Quit CreateObject("WScript.Shell").Run("{0}", 0, True)' -f $hiddenCommand.Replace('"', '""')
        Set-Content -LiteralPath $launcher -Value $launcherCode -Encoding Unicode
        Invoke-CommandInDesktopPackage -PackageFamilyName $package.PackageFamilyName -AppId 'App' `
            -Command "$env:SystemRoot\System32\wscript.exe" -Args ('//B //Nologo "{0}"' -f $launcher) -PreventBreakaway
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        while (-not (Test-Path -LiteralPath $ResultPath)) {
            if ([DateTime]::UtcNow -gt $deadline) { throw 'Codex package proxy synchronization timed out' }
            Start-Sleep -Milliseconds 50
        }
        exit 0
    }

    $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings'
    $current = Get-ItemProperty -LiteralPath $key
    if ([DateTime]::UtcNow.Ticks -ge $DeadlineTicks) { throw 'Codex package proxy request expired' }
    $owned = Test-OwnedPac ([string]$current.AutoConfigURL)
    $changed = $false
    if (-not $PacUrl) {
        # 清理仅删除本功能的 PAC，保留外部代理的手动开关和地址。
        if ($owned) {
            Remove-ItemProperty -LiteralPath $key -Name 'AutoConfigURL'
            $changed = $true
        }
    } elseif ($current.ProxyEnable -or ($current.AutoConfigURL -and -not $owned)) {
        Write-Result $false
        exit 0
    } elseif ($current.AutoConfigURL -ne $PacUrl) {
        New-ItemProperty -LiteralPath $key -Name 'AutoConfigURL' -Value $PacUrl -PropertyType String -Force | Out-Null
        $changed = $true
    }
    if ($changed) {
        # 包内通知刷新；不改变共享的 WinINET 连接配置，不重启 Codex。
        Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class CcsPackageProxy { [DllImport("wininet.dll", SetLastError=true)] public static extern bool InternetSetOption(IntPtr h, uint option, IntPtr value, uint length); }'
        foreach ($option in @(39, 37)) {
            if (-not [CcsPackageProxy]::InternetSetOption([IntPtr]::Zero, $option, [IntPtr]::Zero, 0)) {
                throw 'Cannot refresh Codex package proxy settings'
            }
        }
    }
    $actual = (Get-ItemProperty -LiteralPath $key).AutoConfigURL
    Write-Result ([string]$actual -eq $PacUrl)
} catch {
    if (-not (Test-Path -LiteralPath $ResultPath)) { Write-Result $false $_.Exception.Message }
    exit 1
}
