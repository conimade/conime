param(
    [switch]$Clean,
    [switch]$Test,
    [switch]$Package,
    [ValidateSet('Release', 'Debug', 'RelWithDebInfo', 'MinSizeRel')]
    [string]$Config = 'Release',
    [string]$Proxy = ''
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $here
$rustDir = Join-Path $repoRoot 'rust'
$buildDir = Join-Path $here 'build'
$binDir = Join-Path $buildDir 'bin'

if ($Clean -and (Test-Path $buildDir)) {
    Remove-Item -Recurse -Force $buildDir
}
New-Item -ItemType Directory -Path $binDir -Force | Out-Null

$ensureModelsScript = Join-Path $repoRoot 'tools\ensure_sherpa_models.ps1'
if (-not (Test-Path -LiteralPath $ensureModelsScript)) {
    throw ('Missing model preparation script: ' + $ensureModelsScript)
}
& powershell -NoProfile -ExecutionPolicy Bypass -File $ensureModelsScript -Root $repoRoot
if ($LASTEXITCODE -ne 0) {
    throw 'Failed to prepare sherpa model assets.'
}

$optimizeModelsScript = Join-Path $repoRoot 'tools\optimize_models.ps1'
if (-not (Test-Path -LiteralPath $optimizeModelsScript)) {
    throw ('Missing model optimization script: ' + $optimizeModelsScript)
}
& powershell -NoProfile -ExecutionPolicy Bypass -File $optimizeModelsScript -Root $repoRoot -Target windows
if ($LASTEXITCODE -ne 0) {
    Write-Host '[WARN] Offline model optimization failed; continuing with existing optimized/raw models.'
}

$cargo = $null
$cargoCommand = Get-Command cargo -ErrorAction SilentlyContinue
if ($cargoCommand) {
    $cargo = $cargoCommand.Source
} else {
    $cargoCandidate = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $cargoCandidate) {
        $cargo = $cargoCandidate
    }
}
if (-not $cargo) {
    throw 'Rust toolchain (cargo) was not found. Install Rust and the x86_64-pc-windows-msvc target.'
}

$buildArgs = @('build', '--manifest-path', (Join-Path $rustDir 'Cargo.toml'), '--target', 'x86_64-pc-windows-msvc')
$profileDir = 'release'
switch ($Config) {
    'Debug' {
        $profileDir = 'debug'
    }
    'Release' {
        $buildArgs += '--release'
        $profileDir = 'release'
    }
    'RelWithDebInfo' {
        $buildArgs += @('--profile', 'relwithdebinfo')
        $profileDir = 'relwithdebinfo'
    }
    'MinSizeRel' {
        $buildArgs += @('--profile', 'minsizerel')
        $profileDir = 'minsizerel'
    }
}
$buildArgs += @('-p', 'conime-tsf', '-p', 'conime-tsf-impl', '-p', 'conime-settings', '-p', 'conime-tray', '-p', 'conime-win-tests')

$buildExit = 0
Push-Location -LiteralPath $rustDir
try {
    & $cargo @buildArgs
    $buildExit = $LASTEXITCODE
} finally {
    Pop-Location
}
if ($buildExit -ne 0) { exit $buildExit }

$targetOut = Join-Path $rustDir ("target\x86_64-pc-windows-msvc\" + $profileDir)
$artifacts = @(
    'conime_tsf.dll',
    'conime_tsf_impl.dll',
    'conime_settings.exe',
    'conime_tray.exe',
    'engine_tests.exe',
    'com_smoke.exe'
)
foreach ($artifact in $artifacts) {
    $source = Join-Path $targetOut $artifact
    if (-not (Test-Path -LiteralPath $source)) {
        throw ('Missing Cargo build artifact: ' + $source)
    }
    Copy-Item -LiteralPath $source -Destination (Join-Path $binDir $artifact) -Force
}

Copy-Item -LiteralPath (Join-Path $repoRoot 'app\src\main\assets\conime_core.bin') -Destination (Join-Path $binDir 'conime_core.bin') -Force
Copy-Item -LiteralPath (Join-Path $here 'assets\symbols.txt') -Destination (Join-Path $binDir 'symbols.txt') -Force

$sherpaSourceDir = Join-Path $repoRoot 'dist\models\sherpa'
$modelRelativePaths = @(
    'encoder.int8.onnx',
    'decoder.int8.onnx',
    'joiner.int8.onnx',
    'tokens.txt',
    'silero_vad.onnx',
    'sensevoice\model.int8.onnx',
    'sensevoice\tokens.txt'
)
$sherpaTargetDir = Join-Path $binDir 'sherpa'
New-Item -ItemType Directory -Path $sherpaTargetDir -Force | Out-Null
foreach ($relativePath in $modelRelativePaths) {
    $source = Join-Path $sherpaSourceDir $relativePath
    if (-not (Test-Path -LiteralPath $source)) {
        throw ('Missing sherpa model asset: ' + $source)
    }
    $destination = Join-Path $sherpaTargetDir $relativePath
    New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
    Copy-Item -LiteralPath $source -Destination $destination -Force
}

$runtimeDlls = @(
    'sherpa-onnx-c-api.dll',
    'onnxruntime.dll',
    'onnxruntime_providers_shared.dll',
    'sherpa-onnx-cxx-api.dll'
)
$requiredRuntimeDlls = @('sherpa-onnx-c-api.dll', 'onnxruntime.dll')
$runtimeDllSource = $null
if ((Test-Path -LiteralPath (Join-Path $targetOut 'sherpa-onnx-c-api.dll')) -and
    (Test-Path -LiteralPath (Join-Path $targetOut 'onnxruntime.dll'))) {
    $runtimeDllSource = $targetOut
} else {
    $prebuiltRoot = Join-Path $rustDir 'target\sherpa-onnx-prebuilt'
    if (Test-Path -LiteralPath $prebuiltRoot) {
        $found = Get-ChildItem -LiteralPath $prebuiltRoot -Recurse -File -Filter 'sherpa-onnx-c-api.dll' -ErrorAction SilentlyContinue |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.DirectoryName 'onnxruntime.dll') } |
            Select-Object -First 1
        if ($found) {
            $runtimeDllSource = $found.DirectoryName
        }
    }
}
if (-not $runtimeDllSource) {
    throw 'Missing sherpa-onnx Windows x64 runtime DLLs (sherpa-onnx-c-api.dll, onnxruntime.dll).'
}
foreach ($dllName in $runtimeDlls) {
    $source = Join-Path $runtimeDllSource $dllName
    if (-not (Test-Path -LiteralPath $source)) {
        if ($requiredRuntimeDlls -contains $dllName) {
            throw ('Missing required runtime DLL: ' + $source)
        }
        continue
    }
    Copy-Item -LiteralPath $source -Destination (Join-Path $binDir $dllName) -Force
}

if ($Test) {
    Push-Location -LiteralPath $rustDir
    try {
        & $cargo test --workspace --target x86_64-pc-windows-msvc
        $testExit = $LASTEXITCODE
    } finally {
        Pop-Location
    }
    if ($testExit -ne 0) { exit $testExit }
    & (Join-Path $binDir 'engine_tests.exe') $binDir
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & (Join-Path $binDir 'com_smoke.exe') (Join-Path $binDir 'conime_tsf.dll')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host ''
Write-Host ('Built: ' + (Join-Path $binDir 'conime_tsf.dll'))
Write-Host ('Tests: ' + (Join-Path $binDir 'engine_tests.exe'))

if ($Package) {
    # 打包脚本会自动检测支持 amd64-unicode 的 NSIS，并在缺失时下载安装到 windows\build\tools\nsis。
    $packageArgs = @('-NoBuild', '-Config', $Config)
    if ($Proxy) { $packageArgs += @('-Proxy', $Proxy) }
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $here 'package_nsis.ps1') @packageArgs
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
