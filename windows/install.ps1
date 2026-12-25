[CmdletBinding()]
param(
    [switch]$NoBuild,
    [switch]$SkipTrayStart,
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'Conime')
)

$ErrorActionPreference = 'Stop'

function Test-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if (-not (Test-Administrator)) {
    Write-Host 'Conime 需要管理员权限才能注册 TSF 输入法，正在请求提权...'
    $argLine = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '" -SkipTrayStart'
    if ($NoBuild) { $argLine += ' -NoBuild' }
    $defaultDir = Join-Path $env:ProgramFiles 'Conime'
    if ($InstallDir -ne $defaultDir) {
        $argLine += ' -InstallDir "' + $InstallDir + '"'
    }
    try {
        $elevated = Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $argLine -Wait -PassThru
    } catch {
        throw '提权被取消或失败。请右键以管理员身份运行 PowerShell 后重试。'
    }
    if ($elevated.ExitCode -eq 0) {
        # Start the tray helper from the normal-integrity parent process after
        # the elevated installer has exited, so the elevated -Wait does not
        # keep waiting for the long-lived tray process.
        $trayExe = Join-Path $InstallDir 'conime_tray.exe'
        if (Test-Path -LiteralPath $trayExe) {
            try {
                Start-Process -FilePath $trayExe -WorkingDirectory $InstallDir | Out-Null
            } catch {
                Write-Warning ('未能启动托盘程序: ' + $_.Exception.Message)
            }
        }
    }
    exit $elevated.ExitCode
}

$builder = Join-Path $PSScriptRoot 'build.ps1'
$sourceDir = Join-Path $PSScriptRoot 'build\bin'
$required = @('conime_tsf.dll', 'conime_tsf_impl.dll', 'conime_core.bin', 'symbols.txt', 'conime_settings.exe', 'conime_tray.exe')

$missing = @($required | Where-Object { -not (Test-Path (Join-Path $sourceDir $_)) })
if ($missing.Count -gt 0) {
    if ($NoBuild) {
        throw ('缺少构建产物: ' + ($missing -join ', ') + '。请先运行 windows\build.ps1。')
    }
    Write-Host '未找到 Release 构建产物，先执行构建...'
    & $builder
    if ($LASTEXITCODE -ne 0) { throw '构建失败。' }
    $missing = @($required | Where-Object { -not (Test-Path (Join-Path $sourceDir $_)) })
    if ($missing.Count -gt 0) { throw ('构建后仍缺少: ' + ($missing -join ', ')) }
}

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
Get-Process -Name 'conime_tray' -ErrorAction SilentlyContinue |
    Stop-Process -Force -ErrorAction SilentlyContinue
Get-ChildItem -LiteralPath $InstallDir -Filter '*.old-*' -ErrorAction SilentlyContinue |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
$implHash = (Get-FileHash -LiteralPath (Join-Path $sourceDir 'conime_tsf_impl.dll') -Algorithm SHA256).Hash.ToLowerInvariant()
$implFileName = 'conime_tsf_impl_' + $implHash.Substring(0, 12) + '.dll'
foreach ($file in $required) {
    $src = Join-Path $sourceDir $file
    if ($file -eq 'conime_tsf_impl.dll') {
        $dst = Join-Path $InstallDir $implFileName
    } else {
        $dst = Join-Path $InstallDir $file
    }
    if (Test-Path -LiteralPath $dst) {
        $srcHash = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
        $dstHash = (Get-FileHash -LiteralPath $dst -Algorithm SHA256).Hash
        if ($srcHash -eq $dstHash) {
            continue
        }
    }
    $backup = $null
    if (Test-Path -LiteralPath $dst) {
        # Loaded DLLs/EXEs and mmapped data files cannot be overwritten but can
        # be renamed on NTFS. Move the old file aside so running TSF hosts can
        # keep using it while new processes load the updated file.
        $backup = $dst + '.old-' + [guid]::NewGuid().ToString('N').Substring(0, 8)
        try {
            Move-Item -LiteralPath $dst -Destination $backup -Force -ErrorAction Stop
        } catch {
            $backup = $null
        }
    }
    try {
        Copy-Item -LiteralPath $src -Destination $dst -Force -ErrorAction Stop
    } catch {
        if ($backup -and (Test-Path -LiteralPath $backup) -and -not (Test-Path -LiteralPath $dst)) {
            Move-Item -LiteralPath $backup -Destination $dst -Force -ErrorAction SilentlyContinue
        }
        throw ('复制 ' + $file + ' 失败，可能有正在使用旧版程序或数据文件的程序。请关闭使用中的程序（或重启）后重试。原始错误: ' + $_.Exception.Message)
    }
    if ($backup) {
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    }
}

# Keep old implementation copies only while an old process still has them
# mapped. New processes follow the HKLM pointer to the freshly installed file.
Get-ChildItem -LiteralPath $InstallDir -Filter 'conime_tsf_impl*.dll' -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -ne $implFileName } |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
$implKey = 'HKLM:\Software\Conime\IME'
New-Item -Path $implKey -Force | Out-Null
Set-ItemProperty -Path $implKey -Name 'ImplementationDll' -Value $implFileName -Type String -Force

$regsvr = if ([Environment]::Is64BitOperatingSystem -and -not [Environment]::Is64BitProcess) {
    Join-Path $env:SystemRoot 'Sysnative\regsvr32.exe'
} else {
    Join-Path $env:SystemRoot 'System32\regsvr32.exe'
}
$dllPath = Join-Path $InstallDir 'conime_tsf.dll'
$reg = Start-Process -FilePath $regsvr -ArgumentList @('/s', ('"' + $dllPath + '"')) -Wait -PassThru
if ($reg.ExitCode -ne 0) {
    throw ('regsvr32 注册失败，退出码 ' + $reg.ExitCode + '。')
}
$regUser = Start-Process -FilePath $regsvr -ArgumentList @('/n', '/i:user', '/s', ('"' + $dllPath + '"')) -Wait -PassThru
if ($regUser.ExitCode -ne 0) {
    Write-Warning ('regsvr32 用户配置注册返回退出码 ' + $regUser.ExitCode + '。')
}

$settingsExe = Join-Path $InstallDir 'conime_settings.exe'
$startMenu = [Environment]::GetFolderPath('Programs')
if ($startMenu -and (Test-Path -LiteralPath $settingsExe)) {
    $shortcutPath = Join-Path $startMenu 'Conime 设置.lnk'
    try {
        $shell = New-Object -ComObject WScript.Shell
        $shortcut = $shell.CreateShortcut($shortcutPath)
        $shortcut.TargetPath = $settingsExe
        $shortcut.WorkingDirectory = $InstallDir
        $shortcut.Description = 'Conime 注音输入法设置'
        $shortcut.Save()
    } catch {
        Write-Warning ('未能创建开始菜单快捷方式: ' + $_.Exception.Message)
    }
}

$trayExe = Join-Path $InstallDir 'conime_tray.exe'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -Path $runKey -Name 'ConimeTray' -Value ('"' + $trayExe + '" --autostart')
if (-not $SkipTrayStart -and (Test-Path -LiteralPath $trayExe)) {
    try {
        Start-Process -FilePath $trayExe -ArgumentList '--autostart' -WorkingDirectory $InstallDir | Out-Null
    } catch {
        Write-Warning ('未能启动托盘程序: ' + $_.Exception.Message)
    }
}

Write-Host ''
Write-Host 'Conime 注音输入法已安装并注册。'
Write-Host ('  DLL: ' + $dllPath)
Write-Host ('  设置: ' + $settingsExe + '（开始菜单“Conime 设置”）')
Write-Host ('  托盘: ' + $trayExe + '（右键托盘图标可打开设置）')
Write-Host '  已注册语言配置: 中文(简体，中国)（简繁输出在“Conime 设置”中切换）'
Write-Host ''
Write-Host '启用方式:'
Write-Host '  1. 打开 设置 > 时间和语言 > 语言和区域，添加/选择 中文(简体，中国)。'
Write-Host '  2. 在语言选项的“键盘”中添加 Conime 注音输入法。'
Write-Host '  3. 在任务栏语言栏或按 Win+Space 切换到 Conime。'
try {
    $settingsMessage = 0
    if (-not ('ConimeBroadcast' -as [type])) {
        Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class ConimeBroadcast { [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern uint RegisterWindowMessage(string s); [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l); }'
    }
    $settingsMessage = [ConimeBroadcast]::RegisterWindowMessage('ConimeSettingsChangedMessage')
    [void][ConimeBroadcast]::PostMessage([IntPtr]0xFFFF, $settingsMessage, [IntPtr]::Zero, [IntPtr]::Zero)
} catch {}
Write-Host ''
Write-Host '默认输出繁体中文；打开“Conime 设置”或右键托盘图标/候选窗可切换简体/繁体/繁简/简繁并调整候选字大小，也可使用 windows\set-script-mode.ps1。'
