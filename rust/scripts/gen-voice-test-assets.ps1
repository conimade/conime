param(
    [string]$AssetsDir = ''
)

$ErrorActionPreference = 'Stop'
if (-not $AssetsDir) {
    $AssetsDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'conime-voice\tests\assets'
}
New-Item -ItemType Directory -Path $AssetsDir -Force | Out-Null

Add-Type -AssemblyName System.Speech
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(
    16000,
    [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
    [System.Speech.AudioFormat.AudioChannel]::Mono
)
$fixtures = @(
    @{
        Name = 'zh_filler.wav'
        Voice = 'Microsoft Huihui Desktop'
        Base64 = '5ZWK77yM5oiR6KeJ5b6X5piO5aSp5Y+v5Lul5Y675YWs5Zut44CC'
    },
    @{
        Name = 'en_think.wav'
        Voice = 'Microsoft Zira Desktop'
        Base64 = 'SSB0aGluayB0b21vcnJvdyBpcyBmaW5lLg=='
    },
    @{
        Name = 'mixed_ok.wav'
        Voice = 'Microsoft Huihui Desktop'
        Base64 = '6L+Z5LiqIFdpRmkg5L+h5Y+35b6I5aW9'
    }
)

$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
    $installed = @($synth.GetInstalledVoices() | ForEach-Object { $_.VoiceInfo.Name })
    foreach ($fixture in $fixtures) {
        $path = Join-Path $AssetsDir $fixture.Name
        if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path).Length -gt 0)) {
            continue
        }
        if ($installed -contains $fixture.Voice) {
            $synth.SelectVoice($fixture.Voice)
        }
        $text = [System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String($fixture.Base64))
        $synth.SetOutputToWaveFile($path, $format)
        $synth.Speak($text)
        $synth.SetOutputToNull()
        Write-Host ('[fixtures] generated ' + $path)
    }
} finally {
    $synth.Dispose()
}
exit 0
