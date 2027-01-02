# Checks certum.ps1 without asking Certum. Run: powershell -File .github/certum.test.ps1
$ErrorActionPreference = 'Stop'
function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" } }
function Get-Failure([scriptblock]$run) { try { $null = & $run } catch { return "$_" } }
$exe = Join-Path ([IO.Path]::GetTempPath()) "certum-test-$PID.exe"
$seen = @{}
function Invoke-Certum($email, $seed, [scriptblock]$sign = { param($file) $seen.login = $env:CERTUM_LOGIN }) {
  $seen.login = $null
  $env:CERTUM_EMAIL, $env:CERTUM_SEED = $email, $seed
  & "$PSScriptRoot/certum.ps1" -File $exe -Sign $sign
}
$seed = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'
try {
  [IO.File]::WriteAllText($exe, 'not signed')
  Assert ((Get-Failure { Invoke-Certum '' $seed }) -match 'CERTUM_EMAIL is missing') 'no e-mail, no release'
  Assert ((Get-Failure { Invoke-Certum 'a@example.org' '' }) -match 'CERTUM_SEED is missing') 'no seed, no release'
  $link = Get-Failure { Invoke-Certum 'a@example.org' "otpauth://totp/Certum:a?secret=$seed" }
  Assert ($link -match 'not the whole otpauth link' -and $link -notmatch $seed -and -not $seen.login) 'the whole link is refused and not repeated'
  Assert ((Get-Failure { Invoke-Certum 'a@example.org' $seed }) -match 'does not accept') 'an exe without a signature stops the release'
  Assert ($seen.login -ceq "a@example.org|$seed" -and -not $env:CERTUM_LOGIN) 'jsign gets e-mail and seed, and only jsign'
  Assert ((Get-Failure { Invoke-Certum 'a@example.org' $seed { throw 'refused' } }) -ceq 'refused') 'a failed login stops the release'
  # Any program with a signature and a timestamp of its own.
  $signed = Invoke-Certum 'a@example.org' $seed { param($file) Copy-Item "$env:ProgramFiles/Git/cmd/git.exe" $file -Force }
  Assert ($signed -match '^Signed, .* \d{4}-\d\d-\d\d$') 'a signed exe passes'
} finally {
  Remove-Item $exe -ErrorAction SilentlyContinue
  $env:CERTUM_EMAIL, $env:CERTUM_SEED = $null, $null
}
'certum.ps1: all checks passed'
