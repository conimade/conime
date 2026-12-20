param(
    [switch]$Clean,
    [switch]$Test,
    [ValidateSet('Release', 'Debug', 'RelWithDebInfo', 'MinSizeRel')]
    [string]$Config = 'Release'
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

if ($Test) {
    & (Join-Path $binDir 'engine_tests.exe') $binDir
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & (Join-Path $binDir 'com_smoke.exe') (Join-Path $binDir 'conime_tsf.dll')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host ''
Write-Host ('Built: ' + (Join-Path $binDir 'conime_tsf.dll'))
Write-Host ('Tests: ' + (Join-Path $binDir 'engine_tests.exe'))
