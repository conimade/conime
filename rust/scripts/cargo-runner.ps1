param(
    [Parameter(Mandatory = $true, Position = 0)][string]$ExePath,
    [Parameter(ValueFromRemainingArguments = $true)][string[]]$ExeArgs
)
$ErrorActionPreference = 'Stop'
$exeDir = Split-Path -Parent (Resolve-Path -LiteralPath $ExePath).Path
$targetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot '..\target' }
$prebuiltRoot = Join-Path $targetRoot 'sherpa-onnx-prebuilt'
$source = $null
if (Test-Path -LiteralPath $prebuiltRoot) {
    $candidate = Get-ChildItem -LiteralPath $prebuiltRoot -Recurse -Filter 'onnxruntime.dll' -File -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($candidate) { $source = $candidate.DirectoryName }
}
if ($source) {
    foreach ($name in @('sherpa-onnx-c-api.dll', 'onnxruntime.dll', 'onnxruntime_providers_shared.dll', 'sherpa-onnx-cxx-api.dll')) {
        $from = Join-Path $source $name
        if (-not (Test-Path -LiteralPath $from)) { continue }
        $to = Join-Path $exeDir $name
        $copy = $true
        if (Test-Path -LiteralPath $to) {
            $fromInfo = Get-Item -LiteralPath $from
            $toInfo = Get-Item -LiteralPath $to
            if ($fromInfo.Length -eq $toInfo.Length) { $copy = $false }
        }
        if ($copy) { Copy-Item -LiteralPath $from -Destination $to -Force }
    }
}
& $ExePath @ExeArgs
exit $LASTEXITCODE
