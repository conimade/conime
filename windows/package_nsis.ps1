[CmdletBinding()]
param(
    [switch]$NoBuild,
    [switch]$Test,
    [ValidateSet('Release', 'Debug', 'RelWithDebInfo', 'MinSizeRel')]
    [string]$Config = 'Release',
    [string]$Version = '',
    [string]$OutputDir = '',
    [string]$Proxy = ''
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12

$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$sourceDir = Join-Path $here 'build\bin'
$required = @(
    'conime_tsf.dll',
    'conime_tsf_impl.dll',
    'conime_core.bin',
    'symbols.txt',
    'conime_settings.exe',
    'conime_tray.exe',
    'sherpa-onnx-c-api.dll',
    'onnxruntime.dll',
    'onnxruntime_providers_shared.dll',
    'sherpa-onnx-cxx-api.dll',
    'sherpa\encoder.int8.onnx',
    'sherpa\decoder.int8.onnx',
    'sherpa\joiner.int8.onnx',
    'sherpa\tokens.txt',
    'sherpa\silero_vad.onnx',
    'sherpa\sensevoice\model.int8.onnx',
    'sherpa\sensevoice\tokens.txt'
)

# negrutiu-NSIS 3.13 原生 amd64 编译器（带 amd64-unicode stubs / plugins）。
$nsisVersion = '3.13.7507.353'
$nsisDownloadUrl = 'https://github.com/negrutiu/nsis/releases/download/v3.13.7507.353/nsis-3.13.7507.353-negrutiu-amd64.exe'
$nsisExpectedSha256 = '22DA08F172A757C7E3BCE05273250D535876487DA2D96C4BB0767672A003FD75'

function Test-NsisAmd64Dir {
    param([string]$Dir)
    if (-not $Dir) { return $false }
    if (-not (Test-Path -LiteralPath (Join-Path $Dir 'makensis.exe'))) { return $false }
    $stubs = Join-Path $Dir 'Stubs'
    if (-not ((Test-Path -LiteralPath (Join-Path $stubs 'lzma-amd64-unicode')) -or
              (Test-Path -LiteralPath (Join-Path $stubs 'zlib-amd64-unicode')))) {
        return $false
    }
    return $true
}

function Find-NsisAmd64Dir {
    param([string]$PreferredDir = '')
    $candidates = @()
    if ($PreferredDir) { $candidates += $PreferredDir }
    if ($env:CONIME_NSIS_DIR) { $candidates += $env:CONIME_NSIS_DIR }
    if ($env:NSIS_MAKENSIS) { $candidates += (Split-Path -Parent $env:NSIS_MAKENSIS) }
    $candidates += (Join-Path $here 'build\tools\nsis')
    $cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($cmd -and $cmd.Source) { $candidates += (Split-Path -Parent $cmd.Source) }
    $candidates += 'C:\Program Files (x86)\NSIS'
    $candidates += 'C:\Program Files\NSIS'
    $candidates += 'D:\soft\NSIS'
    foreach ($candidate in ($candidates | Where-Object { $_ } | Select-Object -Unique)) {
        if (Test-NsisAmd64Dir -Dir $candidate) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }
    return $null
}

function Install-NsisAmd64 {
    $targetDir = Join-Path $here 'build\tools\nsis'
    New-Item -ItemType Directory -Path $targetDir -Force | Out-Null
    $installer = Join-Path $env:TEMP ('nsis-' + $nsisVersion + '-negrutiu-amd64-' + [guid]::NewGuid().ToString('N') + '.exe')
    Write-Host ('正在下载 NSIS ' + $nsisVersion + '（amd64 编译器，negrutiu 构建）...')
    try {
        if ($Proxy) {
            Invoke-WebRequest -Uri $nsisDownloadUrl -OutFile $installer -UseBasicParsing -Proxy $Proxy -TimeoutSec 300
        } else {
            Invoke-WebRequest -Uri $nsisDownloadUrl -OutFile $installer -UseBasicParsing -TimeoutSec 300
        }
        $actualSha256 = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($actualSha256 -ne $nsisExpectedSha256) {
            throw ('NSIS 下载校验失败: ' + $actualSha256)
        }
        # NSIS 安装器支持 /S 静默安装与 /D= 指定目标目录（/D 必须是最后一个参数）。
        $process = Start-Process -FilePath $installer -ArgumentList @('/S', ('/D=' + $targetDir)) -Wait -PassThru
        if ($process.ExitCode -ne 0) {
            throw ('NSIS 静默安装失败，退出码 ' + $process.ExitCode)
        }
    } finally {
        Remove-Item -LiteralPath $installer -Force -ErrorAction SilentlyContinue
    }
    $installed = Find-NsisAmd64Dir -PreferredDir $targetDir
    if (-not $installed) {
        throw 'NSIS 安装完成后未找到支持 amd64-unicode 的 makensis.exe（缺少 Stubs\*-amd64-unicode）。'
    }
    return $installed
}

if (-not $NoBuild) {
    $buildArgs = @{ Config = $Config }
    if ($Test) { $buildArgs.Test = $true }
    & (Join-Path $here 'build.ps1') @buildArgs
    if ($LASTEXITCODE -ne 0) { throw '构建失败。' }
}

$missing = @($required | Where-Object { -not (Test-Path -LiteralPath (Join-Path $sourceDir $_)) })
if ($missing.Count -gt 0) {
    throw ('缺少构建产物: ' + ($missing -join ', ') + '。请先运行 windows\build.ps1，或去掉 -NoBuild。')
}

if (-not $Version) {
    $tagVersion = $null
    try {
        $tag = & git -C $here describe --tags --abbrev=0 2>$null
        if ($LASTEXITCODE -eq 0 -and $tag) {
            $tagVersion = ($tag.Trim() -replace '^v', '')
        }
    } catch {
        $tagVersion = $null
    }
    if ($tagVersion -and $tagVersion -match '^\d+\.\d+\.\d+$') {
        $Version = $tagVersion
    } else {
        $Version = '1.2.5'
    }
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw ('版本号必须是 x.y.z 形式，当前为: ' + $Version)
}

$nsisDir = Find-NsisAmd64Dir
if (-not $nsisDir) {
    $nsisDir = Install-NsisAmd64
}
$makensis = Join-Path $nsisDir 'makensis.exe'
$nsisVersionText = (& $makensis /VERSION 2>$null | Select-Object -First 1)
Write-Host ('使用 NSIS: ' + $makensis + ' (' + $nsisVersionText + ')')

if (-not $OutputDir) { $OutputDir = Join-Path $here 'build\dist' }
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

$scriptPath = Join-Path $here 'installer.nsi'
$license = Join-Path $here 'installer\License.rtf'
$implSource = Join-Path $sourceDir 'conime_tsf_impl.dll'
$implHash = (Get-FileHash -LiteralPath $implSource -Algorithm SHA256).Hash.ToLowerInvariant()
$implFileName = 'conime_tsf_impl_' + $implHash.Substring(0, 12) + '.dll'
$setupPath = Join-Path $OutputDir ('Conime-' + $Version + '-x64-setup.exe')

$makensisArgs = @(
    '/V3',
    '/NOCD',
    '/INPUTCHARSET', 'UTF8',
    ('/DVERSION=' + $Version),
    ('/DSOURCE_DIR=' + $sourceDir),
    ('/DIMPL_FILE=' + $implFileName),
    ('/DOUTFILE=' + $setupPath),
    ('/DLICENSE_FILE=' + $license),
    $scriptPath
)
& $makensis @makensisArgs
if ($LASTEXITCODE -ne 0) { throw 'makensis.exe 编译 NSIS 安装包失败。' }
if (-not (Test-Path -LiteralPath $setupPath)) { throw ('未生成安装包: ' + $setupPath) }

Write-Host ''
Write-Host ('Installer: ' + $setupPath)
Write-Host ('Version: ' + $Version)
Write-Host ('ImplDll: ' + $implFileName)
