# Checks virustotal.ps1 without asking VirusTotal. Run: powershell -File .github/virustotal.test.ps1
$ErrorActionPreference = 'Stop'
function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" } }
$link = 'target\release\EM4DispatchHub.exe=https://www.virustotal.com/gui/file-analysis/MTRhNWZk==/detection'
$feed = @{}
# Each text is one answer: the status, then engine=category=result.
function Get-Scan([string[]]$answers, $links = $link) {
  $feed.asked = @()
  $feed.left = $answers
  & "$PSScriptRoot/virustotal.ps1" -Links $links -Tries 3 -Wait 0 -Get {
    param($id)
    $feed.asked += $id
    $status, $engines = $feed.left[0] -split ' '
    $feed.left = @($feed.left | Select-Object -Skip 1)
    if ($status -eq 'error') { throw 'offline' }
    $results = @{}
    foreach ($e in $engines) { $name, $category, $result = $e -split '='; $results[$name] = @{ category = $category; result = $result } }
    @{ data = @{ attributes = @{ status = $status; results = $results } } } | ConvertTo-Json -Depth 6 | ConvertFrom-Json
  }
}
function Get-Failure([scriptblock]$run) { try { $null = & $run } catch { return "$_" } }

$scan = Get-Scan 'queued', 'error', 'completed Microsoft=undetected Avast=undetected'
Assert ($scan.Clean -and $scan.Found.Count -eq 0) 'clean after waiting and one failed request'
Assert ($feed.asked.Count -eq 3 -and $feed.asked[0] -ceq 'MTRhNWZk==') 'asks for the analysis from the link'
$scan = Get-Scan 'completed Microsoft=malicious=Trojan:Win32/Wacatac.B!ml Avast=undetected'
Assert (-not $scan.Clean -and "$($scan.Found)" -ceq 'Microsoft (Trojan:Win32/Wacatac.B!ml)') 'Microsoft stops the release'
$scan = Get-Scan 'completed Microsoft=undetected Bkav=suspicious=W32.AI'
Assert ($scan.Clean -and "$($scan.Found)" -ceq 'Bkav (W32.AI)') 'another scanner is named but does not stop it'
Assert (-not (Get-Scan 'completed Microsoft=timeout').Clean) 'Microsoft without a verdict is not clean'
Assert (-not (Get-Scan 'completed Avast=undetected').Clean) 'a scan without Microsoft is not clean'
Assert ((Get-Failure { Get-Scan 'queued', 'queued', 'in-progress' }) -match 'in-progress$') 'gives up in the end'
Assert ((Get-Failure { Get-Scan 'completed' '' }) -match 'No VirusTotal analysis') 'no link, no release'
'virustotal.ps1: all checks passed'
