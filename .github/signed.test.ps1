# Checks signed.ps1. Run: powershell -File .github/signed.test.ps1
$ErrorActionPreference = 'Stop'
function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" } }
$dir = Join-Path ([IO.Path]::GetTempPath()) "signed-test-$PID"
$null = New-Item -ItemType Directory $dir
function Get-Result($signed, $built) {
  [IO.File]::WriteAllBytes("$dir/signed.exe", $signed)
  [IO.File]::WriteAllBytes("$dir/built.exe", $built)
  try { & "$PSScriptRoot/signed.ps1" -File "$dir/signed.exe" -Built "$dir/built.exe" } catch { "$_" }
}
try {
  # Any 64-bit program with a signature and a timestamp of its own. Without them it is what a build leaves.
  $signed = [IO.File]::ReadAllBytes("$env:ProgramFiles/Git/cmd/git.exe")
  $header = [BitConverter]::ToInt32($signed, 0x3C) + 24
  $built = [byte[]]$signed[0..([BitConverter]::ToInt32($signed, $header + 144) - 1)]
  [Array]::Clear($built, $header + 64, 4)
  [Array]::Clear($built, $header + 144, 8)
  Assert ((Get-Result $signed $built) -match '^Signed, .* \d{4}-\d\d-\d\d$') 'the build plus a signature passes'
  $other = [byte[]]$built.Clone()
  $other[$other.Length - 100] = $other[$other.Length - 100] -bxor 1
  Assert ((Get-Result $signed $other) -match 'not the exe of the build') 'a validly signed other program is refused'
  Assert ((Get-Result $built $built) -match 'not the exe of the build') 'an exe without a signature is refused'
  Assert ((Get-Result ([byte[]]($signed + 0)) $built) -match 'not the exe of the build') 'nothing may hang on behind the signature'
  $broken = [byte[]]$signed.Clone()
  $broken[$other.Length - 100] = $other[$other.Length - 100]
  Assert ((Get-Result $broken $other) -match 'does not accept') 'a signature for another program is refused'
} finally {
  Remove-Item $dir -Recurse -Force
}
'signed.ps1: all checks passed'
