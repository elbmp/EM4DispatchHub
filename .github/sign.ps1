# Signs a release's exe on this PC, for as long as GitHub has no Certum secrets: takes the exe of the tag's
# build, signs it and puts it into the draft, where the waiting workflow picks it up.
# Before: connect SimplySign Desktop with a code from the phone. Run: powershell -File .github/sign.ps1 2.16.12
# ASCII only: Windows PowerShell reads a script without BOM as ANSI.
param(
  [Parameter(Mandatory)][string]$Version,
  # Signs a copy of this exe instead and uploads nothing, to try it out.
  [string]$Try
)
$ErrorActionPreference = 'Stop'
$repo, $tag, $name = 'elbmp/EM4DispatchHub', "v$Version", 'EM4DispatchHub.exe'
function Check($what) { if ($LASTEXITCODE) { throw $what } }

$cert = @(Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Issuer -match 'Certum' -and $_.NotAfter -gt (Get-Date) })
if ($cert.Count -ne 1) { throw "Found $($cert.Count) Certum certificates instead of one. Is SimplySign Desktop connected?" }
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" | Select-Object -Last 1
if (-not $signtool) { throw 'signtool.exe is missing, it comes with the Windows SDK' }

$dir = Join-Path ([IO.Path]::GetTempPath()) "hub-sign-$PID"
$null = New-Item -ItemType Directory "$dir\signed"
try {
  if ($Try) { $built = Convert-Path $Try }
  else {
    $run = gh run list -R $repo -w Release -b $tag -L 1 --json databaseId --jq '.[0].databaseId'
    Check 'GitHub does not answer'
    if (-not $run) { throw "No release run for $tag" }
    gh run download $run -R $repo -n unsigned -D "$dir\built"
    Check 'The build is not finished yet'
    $built = "$dir\built\$name"
  }
  $exe = "$dir\signed\$name"
  Copy-Item $built $exe
  & $signtool.FullName sign /sha1 $cert[0].Thumbprint /fd sha256 /tr http://time.certum.pl /td sha256 /d 'EM4 Dispatch Hub' $exe
  Check 'Not signed. Is SimplySign Desktop connected?'
  & "$PSScriptRoot/signed.ps1" -File $exe -Built $built
  if ($Try) { Copy-Item $exe "$built.signed.exe" -Force; "Look at $built.signed.exe"; return }

  $draft = gh release list -R $repo -L 100 --json tagName,isDraft --jq ".[] | select(.tagName == `"$tag`") | .isDraft"
  Check 'GitHub does not answer'
  # Players must not get another file under the same version.
  if ($draft -eq 'false') { throw "$tag is already published" }
  if (-not $draft) {
    gh release create $tag -R $repo --draft --verify-tag --title $tag --notes 'Waits for the checks.'
    Check 'No draft created'
  }
  gh release upload $tag $exe -R $repo --clobber
  Check 'Not uploaded'
  "Now approve the signing: https://github.com/$repo/actions/runs/$run"
} finally {
  Remove-Item $dir -Recurse -Force -ErrorAction SilentlyContinue
}
