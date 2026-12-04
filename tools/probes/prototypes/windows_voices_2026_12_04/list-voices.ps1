# Read-only: lists the text-to-speech voices a Windows PC has, for
# docs/findings/2026-12-04-windows-voices.md. Changes nothing, plays nothing.
# Run: powershell -NoProfile -File list-voices.ps1
foreach ($k in "HKLM:\SOFTWARE\Microsoft\Speech\Voices\Tokens",
               "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Speech\Voices\Tokens",
               "HKLM:\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens",
               "HKCU:\SOFTWARE\Microsoft\Speech\Voices\Tokens",
               "HKCU:\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens") {
    "== $k"
    if (Test-Path $k) {
        Get-ChildItem $k | ForEach-Object { $_.PSChildName + " | " + (Get-ItemProperty $_.PSPath).'(default)' }
    }
}
$os = Get-CimInstance Win32_OperatingSystem
"== OS: $($os.Caption) build $($os.BuildNumber)"
"== CPU: " + (Get-CimInstance Win32_Processor).Name
"== RAM GB: " + [math]::Round($os.TotalVisibleMemorySize / 1MB, 1)
"== Appx packages that look like voices"
Get-AppxPackage | Where-Object { $_.Name -match "Speech|Voice|TTS|Narrator" } |
    ForEach-Object { $_.Name + " " + $_.Version }
"== WinRT Windows.Media.SpeechSynthesis voices (what Read aloud lists)"
[void][Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media, ContentType = WindowsRuntime]
[Windows.Media.SpeechSynthesis.SpeechSynthesizer]::AllVoices |
    ForEach-Object { $_.DisplayName + " | " + $_.Language + " | " + $_.Id }
"== SAPI 5 SpVoice voices"
$v = New-Object -ComObject SAPI.SpVoice
foreach ($t in $v.GetVoices()) { $t.GetDescription() + " | " + $t.Id }
