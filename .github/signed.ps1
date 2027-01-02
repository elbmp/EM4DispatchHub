# Checks an exe that was signed elsewhere: it must be the build's exe plus a signature Windows accepts.
# So the attestation still tells the truth about an exe that came back from someone's PC.
# ASCII only: Windows PowerShell reads a script without BOM as ANSI.
param([Parameter(Mandatory)][string]$File, [Parameter(Mandatory)][string]$Built)
$ErrorActionPreference = 'Stop'
$signed, $plain = [IO.File]::ReadAllBytes((Convert-Path $File)), [IO.File]::ReadAllBytes((Convert-Path $Built))
# Signing fills the file to a multiple of 8, appends the signature and changes two fields of the header:
# the checksum and where the signature lies.
$header = [BitConverter]::ToInt32($plain, 0x3C) + 24
$checksum = $header + 64
$entry = $header + 128 + $(if ([BitConverter]::ToUInt16($plain, $header) -eq 0x20B) { 16 } else { 0 })
$end = $plain.Length + (8 - $plain.Length % 8) % 8
$same = $signed.Length -gt $end -and [BitConverter]::ToUInt32($signed, $entry) -eq $end -and
  $end + [BitConverter]::ToUInt32($signed, $entry + 4) -eq $signed.Length
if ($same) {
  [Array]::Resize([ref]$plain, $end)
  [Array]::Resize([ref]$signed, $end)
  $hashes = foreach ($bytes in $signed, $plain) {
    [Array]::Clear($bytes, $checksum, 4)
    [Array]::Clear($bytes, $entry, 8)
    [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes))
  }
  $same = $hashes[0] -eq $hashes[1]
}
if (-not $same) { throw 'This is not the exe of the build plus a signature' }
$signature = Get-AuthenticodeSignature (Convert-Path $File)
if ($signature.Status -ne 'Valid') { throw "Windows does not accept the signature: $($signature.Status)" }
# Without it the signature ends with the certificate.
if (-not $signature.TimeStamperCertificate) { throw 'The signature has no timestamp' }
"Signed, the certificate is valid until $($signature.SignerCertificate.NotAfter.ToString('yyyy-MM-dd'))"
