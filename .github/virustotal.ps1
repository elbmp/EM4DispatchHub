# Waits for VirusTotal and returns which scanners report the exe. Clean is Microsoft's word alone:
# its Defender deletes the hub on players' machines. A scan without a word from Microsoft is not clean.
# ASCII only: Windows PowerShell reads a script without BOM as ANSI.
param(
  # What crazy-max/ghaction-virustotal puts out: <file>=<report link>
  [string]$Links,
  [int]$Tries = 60,
  [int]$Wait = 30,
  [scriptblock]$Get = { param($id) Invoke-RestMethod "https://www.virustotal.com/api/v3/analyses/$id" -Headers @{ 'x-apikey' = $env:VT_API_KEY } -TimeoutSec 60 }
)
if ($Links -notmatch 'file-analysis/([^/,]+)') { throw "No VirusTotal analysis in '$Links'" }
$id = $Matches[1]
$last = 'nothing'
for ($i = 0; $i -lt $Tries; $i++) {
  if ($i) { Start-Sleep -Seconds $Wait }
  try { $scan = (& $Get $id).data.attributes } catch { $last = "$_"; continue }
  $last = $scan.status
  if ($last -ne 'completed') { continue }
  $found = @($scan.results.PSObject.Properties | Where-Object { $_.Value.category -in 'malicious', 'suspicious' } |
    ForEach-Object { "$($_.Name) ($($_.Value.result))" })
  $microsoft = "$($scan.results.Microsoft.category)"
  return [pscustomobject]@{ Clean = $microsoft -in 'undetected', 'harmless'; Microsoft = $microsoft; Found = $found }
}
throw "No result from VirusTotal, the last answer was: $last"
