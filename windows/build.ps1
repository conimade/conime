param(
    [switch]$Clean,
    [switch]$Test,
    [ValidateSet('Release', 'Debug', 'RelWithDebInfo', 'MinSizeRel')]
    [string]$Config = 'Release'
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$buildDir = Join-Path $here 'build'

if ($Clean -and (Test-Path $buildDir)) {
    Remove-Item -Recurse -Force $buildDir
}

function Find-VsDevCmd {
    $candidates = @()
    if ($env:CONIME_VSDEVCMD) { $candidates += $env:CONIME_VSDEVCMD }

    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $installations = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        foreach ($install in $installations) {
            if ($install) {
                $candidates += (Join-Path $install 'Common7\Tools\VsDevCmd.bat')
            }
        }
    }
    $candidates += 'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\Common7\Tools\VsDevCmd.bat'
    $candidates += 'C:\Program Files\Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat'
    $candidates += 'C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\Tools\VsDevCmd.bat'
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path $candidate)) { return $candidate }
    }
    return $null
}

$vsDevCmd = Find-VsDevCmd
if (-not $vsDevCmd) {
    throw 'Visual Studio Build Tools with the C++ x64 toolchain were not found. Set CONIME_VSDEVCMD to VsDevCmd.bat.'
}

# Import the MSVC/x64 environment into this PowerShell process.
$cmdline = 'call "' + $vsDevCmd + '" -arch=x64 -host_arch=x64 -no_logo >nul && set'
$envLines = & cmd.exe /d /s /c $cmdline
if ($LASTEXITCODE -ne 0) { throw 'VsDevCmd.bat failed.' }
foreach ($line in $envLines) {
    if ($line -match '^([^=]+)=(.*)$') {
        Set-Item -Path ('Env:' + $matches[1]) -Value $matches[2]
    }
}

& cmake -S $here -B $buildDir -G Ninja "-DCMAKE_BUILD_TYPE=$Config"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& cmake --build $buildDir --config $Config
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if ($Test) {
    & ctest --test-dir $buildDir --output-on-failure -C $Config
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host ''
Write-Host ('Built: ' + (Join-Path $buildDir 'bin\conime_tsf.dll'))
Write-Host ('Tests: ' + (Join-Path $buildDir 'bin\engine_tests.exe'))
