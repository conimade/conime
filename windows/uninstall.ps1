[CmdletBinding()]
param(
    [switch]$PurgeData,
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'Conime')
)

$ErrorActionPreference = 'Stop'

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-Administrator)) {
    Write-Host '卸载 Conime 需要管理员权限，正在请求提权...'
    $argLine = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '"'
    if ($PurgeData) { $argLine += ' -PurgeData' }
    $defaultDir = Join-Path $env:ProgramFiles 'Conime'
    if ($InstallDir -ne $defaultDir) {
        $argLine += ' -InstallDir "' + $InstallDir + '"'
    }
    try {
        $elevated = Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $argLine -Wait -PassThru
    } catch {
        throw '提权被取消或失败。请右键以管理员身份运行 PowerShell 后重试。'
    }
    exit $elevated.ExitCode
}

$regsvr = if ([Environment]::Is64BitOperatingSystem -and -not [Environment]::Is64BitProcess) {
    Join-Path $env:SystemRoot 'Sysnative\regsvr32.exe'
} else {
    Join-Path $env:SystemRoot 'System32\regsvr32.exe'
}
$dllPath = Join-Path $InstallDir 'conime_tsf.dll'
if (Test-Path -LiteralPath $dllPath) {
    $regUser = Start-Process -FilePath $regsvr -ArgumentList @('/u', '/n', '/i:user', '/s', ('"' + $dllPath + '"')) -Wait -PassThru
    if ($regUser.ExitCode -ne 0) {
        Write-Warning ('regsvr32 用户配置反注册返回退出码 ' + $regUser.ExitCode + '，继续清理安装文件。')
    }
    $reg = Start-Process -FilePath $regsvr -ArgumentList @('/s', '/u', ('"' + $dllPath + '"')) -Wait -PassThru
    if ($reg.ExitCode -ne 0) {
        Write-Warning ('regsvr32 /u 返回退出码 ' + $reg.ExitCode + '，继续清理安装文件。')
    }
}

Get-Process -Name 'conime_tray' -ErrorAction SilentlyContinue |
    Stop-Process -Force -ErrorAction SilentlyContinue
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
if (Test-Path -LiteralPath $runKey) {
    Remove-ItemProperty -Path $runKey -Name 'ConimeTray' -ErrorAction SilentlyContinue
}
$implKey = 'HKLM:\Software\Conime\IME'
if (Test-Path -LiteralPath $implKey) {
    Remove-ItemProperty -Path $implKey -Name 'ImplementationDll' -ErrorAction SilentlyContinue
}
foreach ($file in @('conime_tsf.dll', 'conime_core.bin', 'symbols.txt', 'conime_settings.exe', 'conime_tray.exe')) {
    $path = Join-Path $InstallDir $file
    if (Test-Path -LiteralPath $path) {
        try {
            Remove-Item -LiteralPath $path -Force
        } catch {
            Write-Warning ('未能删除 ' + $path + '（可能仍被程序占用，重启后再删除）。')
        }
    }
}
if (Test-Path -LiteralPath $InstallDir) {
    Get-ChildItem -LiteralPath $InstallDir -Filter '*.old-*' -ErrorAction SilentlyContinue |
        ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
    Get-ChildItem -LiteralPath $InstallDir -Filter 'conime_tsf_impl*.dll' -ErrorAction SilentlyContinue |
        ForEach-Object {
            try { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction Stop }
            catch { Write-Warning ('Could not remove ' + $_.FullName + '; it may still be in use.') }
        }
}
$startMenu = [Environment]::GetFolderPath('Programs')
if ($startMenu) {
    $shortcutPath = Join-Path $startMenu 'Conime 设置.lnk'
    if (Test-Path -LiteralPath $shortcutPath) {
        Remove-Item -LiteralPath $shortcutPath -Force -ErrorAction SilentlyContinue
    }
}
if (Test-Path -LiteralPath $InstallDir) {
    $remaining = @(Get-ChildItem -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue)
    if ($remaining.Count -eq 0) {
        Remove-Item -LiteralPath $InstallDir -Force -ErrorAction SilentlyContinue
    }
}

if ($PurgeData) {
    $appData = Join-Path $env:APPDATA 'Conime'
    if (Test-Path -LiteralPath $appData) {
        Remove-Item -LiteralPath $appData -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (Test-Path 'HKCU:\Software\Conime') {
        Remove-Item 'HKCU:\Software\Conime' -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Host 'Conime 注音输入法已卸载。请重启正在运行的应用程序或注销 Windows 以完成清理。'
if (-not $PurgeData) {
    Write-Host '已保留用户学习数据（%APPDATA%\Conime）。如需删除，请使用 -PurgeData 重新运行卸载脚本。'
}
