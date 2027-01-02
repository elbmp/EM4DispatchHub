# Gives the exe Windows' signature, with the Certum certificate in SimplySign's cloud. jsign asks the
# cloud itself, so SimplySign Desktop isn't needed. Throws unless Windows accepts the result.
# CERTUM_EMAIL is the SimplySign login, CERTUM_SEED the "secret" in the otpauth link of its QR code.
# ASCII only: Windows PowerShell reads a script without BOM as ANSI.
param(
  [Parameter(Mandatory)][string]$File,
  [scriptblock]$Sign = {
    param($file)
    $jar = Join-Path ([IO.Path]::GetTempPath()) 'jsign-7.7.jar'
    Invoke-WebRequest 'https://github.com/ebourg/jsign/releases/download/7.7/jsign-7.7.jar' -OutFile $jar -UseBasicParsing
    # It gets the login, so a swapped file must not run.
    if ((Get-FileHash $jar -Algorithm SHA256).Hash -ne '61045bff112a523422fc0a8aa90b45c3606666608ad07b180809adc25dea4db1') { throw 'jsign has another checksum than expected' }
    java -jar $jar --storetype CERTUMCLOUD --storepass env:CERTUM_LOGIN --alg SHA-256 --tsaurl http://time.certum.pl --tsmode RFC3161 --name 'EM4 Dispatch Hub' --url https://github.com/elbmp/EM4DispatchHub $file | Out-Host
    if ($LASTEXITCODE) { throw "jsign failed with exit code $LASTEXITCODE" }
  }
)
$ErrorActionPreference = 'Stop'
foreach ($name in 'CERTUM_EMAIL', 'CERTUM_SEED') {
  if (-not [Environment]::GetEnvironmentVariable($name)) { throw "The secret $name is missing in the environment 'signing'" }
}
$seed = $env:CERTUM_SEED -replace '\s'
if ($seed -notmatch '^[A-Za-z2-7]{16,}=*$') { throw 'CERTUM_SEED must be the value of "secret" alone, not the whole otpauth link' }
$env:CERTUM_LOGIN = "$($env:CERTUM_EMAIL.Trim())|$seed"
try { & $Sign $File } finally { $env:CERTUM_LOGIN = $null }
$signature = Get-AuthenticodeSignature $File
if ($signature.Status -ne 'Valid') { throw "Windows does not accept the signature: $($signature.Status)" }
# Without it the signature ends with the certificate.
if (-not $signature.TimeStamperCertificate) { throw 'The signature has no timestamp' }
"Signed, the certificate is valid until $($signature.SignerCertificate.NotAfter.ToString('yyyy-MM-dd'))"
