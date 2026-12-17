[CmdletBinding()]
param(
    [switch]$NoBuild,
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
    $argLine = '-NoProfile -ExecutionPolicy Bypass -File "' + $PSCommandPath + '"'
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
    exit $elevated.ExitCode
}

$builder = Join-Path $PSScriptRoot 'build.ps1'
$sourceDir = Join-Path $PSScriptRoot 'build\bin'
$required = @('conime_tsf.dll', 'conime_core.bin', 'symbols.txt')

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
Get-ChildItem -LiteralPath $InstallDir -Filter 'conime_tsf.dll.old-*' -ErrorAction SilentlyContinue |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue }
foreach ($file in $required) {
    $src = Join-Path $sourceDir $file
    $dst = Join-Path $InstallDir $file
    $backup = $null
    if ($file -eq 'conime_tsf.dll' -and (Test-Path -LiteralPath $dst)) {
        # A loaded DLL cannot be overwritten but can be renamed on NTFS. Move
        # the old image aside so explorer or other TSF hosts can keep running
        # while new processes load the updated DLL.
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
        throw ('复制 ' + $file + ' 失败，可能有正在使用旧版 DLL 的程序。请关闭使用中的程序（或重启）后重试。原始错误: ' + $_.Exception.Message)
    }
    if ($backup) {
        Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
    }
}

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

Write-Host ''
Write-Host 'Conime 注音输入法已安装并注册。'
Write-Host ('  DLL: ' + $dllPath)
Write-Host '  已注册语言配置: 中文(繁体，台湾) 与 中文(简体，中国)'
Write-Host ''
Write-Host '启用方式:'
Write-Host '  1. 打开 设置 > 时间和语言 > 语言和区域，添加/选择 中文(繁体，台湾) 或 中文(简体，中国)。'
Write-Host '  2. 在语言选项的“键盘”中添加 Conime 注音輸入法。'
Write-Host '  3. 在任务栏语言栏或按 Win+Space 切换到 Conime。'
Write-Host ''
Write-Host '默认输出繁体中文；可用 windows\set-script-mode.ps1 切换四简繁模式。'
