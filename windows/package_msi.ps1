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

function Find-WixDir {
    $candidates = @()
    if ($env:CONIME_WIX_DIR) { $candidates += $env:CONIME_WIX_DIR }
    $candidates += (Join-Path $here 'build\tools\wix314')
    $candidates += 'C:\Program Files (x86)\WiX Toolset v3.14\bin'
    $candidates += 'C:\Program Files (x86)\WiX Toolset v3.11\bin'
    foreach ($candidate in $candidates) {
        if ($candidate -and
            (Test-Path -LiteralPath (Join-Path $candidate 'candle.exe')) -and
            (Test-Path -LiteralPath (Join-Path $candidate 'light.exe'))) {
            return $candidate
        }
    }
    return $null
}

$wixDir = Find-WixDir
if (-not $wixDir) {
    $wixDir = Join-Path $here 'build\tools\wix314'
    New-Item -ItemType Directory -Path $wixDir -Force | Out-Null
    $zip = Join-Path $env:TEMP ('wix314-binaries-' + [guid]::NewGuid().ToString('N') + '.zip')
    $url = 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip'
    $expectedSha256 = '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31'
    Write-Host '正在下载 WiX Toolset 3.14.1...'
    try {
        if ($Proxy) {
            Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing -Proxy $Proxy
        } else {
            Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
        }
        $actualSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($expectedSha256 -and ($actualSha256 -ne $expectedSha256)) {
            throw ('WiX 下载校验失败: ' + $actualSha256)
        }
        Expand-Archive -LiteralPath $zip -DestinationPath $wixDir -Force
    } finally {
        Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue
    }
    $wixDir = Find-WixDir
    if (-not $wixDir) { throw 'WiX Toolset 解压后未找到 candle.exe / light.exe。' }
}

if (-not $OutputDir) { $OutputDir = Join-Path $here 'build\dist' }
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$objDir = Join-Path $here 'build\msi'
New-Item -ItemType Directory -Path $objDir -Force | Out-Null

$wxs = Join-Path $here 'installer\Conime.wxs'
$license = Join-Path $here 'installer\License.rtf'
$localization = Join-Path $here 'installer\Conime.zh-cn.wxl'
$implSource = Join-Path $sourceDir 'conime_tsf_impl.dll'
$implHash = (Get-FileHash -LiteralPath $implSource -Algorithm SHA256).Hash.ToLowerInvariant()
$implFileName = 'conime_tsf_impl_' + $implHash.Substring(0, 12) + '.dll'

$wixobj = Join-Path $objDir 'Conime.wixobj'
$msiPath = Join-Path $OutputDir ('Conime-' + $Version + '-x64.msi')
$candle = Join-Path $wixDir 'candle.exe'
$light = Join-Path $wixDir 'light.exe'
$uiExtension = Join-Path $wixDir 'WixUIExtension.dll'

& $candle -nologo -arch x64 "-dSourceDir=$sourceDir" "-dProductVersion=$Version" "-dLicenseRtf=$license" "-dImplFileName=$implFileName" -out $wixobj $wxs
if ($LASTEXITCODE -ne 0) { throw 'candle.exe 编译 WiX 源失败。' }

& $light -nologo -ext $uiExtension -loc $localization -sw1076 -out $msiPath $wixobj
if ($LASTEXITCODE -ne 0) { throw 'light.exe 链接 MSI 失败。' }

Write-Host ''
Write-Host ('MSI: ' + $msiPath)
Write-Host ('Version: ' + $Version)
