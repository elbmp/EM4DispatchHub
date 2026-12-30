# Builds the news channel's message for a release as JSON (Discord Components V2).
# ASCII only: Windows PowerShell reads a script without BOM as ANSI.
param(
  [Parameter(Mandatory)][string]$Version,
  [Parameter(Mandatory)][string]$Log,
  [int[]]$Pulls = @()
)
$repo = 'https://github.com/elbmp/EM4DispatchHub'
$news = "https://elbmp.de/neuigkeiten#hub-$Version"
# Emoji of the Elbstadt server; a webhook on another server shows only their names.
$icons = @{ Neu = '<:elb_neu:1587743115140276396>'; Verbessert = '<:elb_verbessert:1587743122971033639>'; Behoben = '<:elb_behoben:1587743128352333835>' }

$head = "# EM4 Dispatch Hub $Version`n-# Neue Version des Hubs"
$foot = "-# [Release auf GitHub]($repo/releases/tag/v$Version)"
foreach ($n in $Pulls) { $foot += " $([char]0xB7) [#$n]($repo/pull/$n)" }
$more = "-# Hier ist nicht alles, der Rest steht in den [Neuigkeiten]($news)."

# Discord takes 4000 characters over all texts. What does not fit is left out line by line.
$room = 4000 - $head.Length - $foot.Length - $more.Length
$texts = @()
$cut = $false
foreach ($line in ($Log -split '\r?\n')) {
  if (-not $line.Trim()) { continue }
  $heading = $line -match '^#+ +(.+?)\s*$'
  if ($heading) { $line = "## $(("$($icons[$Matches[1]]) $($Matches[1])").Trim())" }
  else { $line = $line -replace '(?<![\w/&\[])#(\d+)\b', "[#`$1]($repo/pull/`$1)" }
  if ($line.Length + 1 -gt $room) { $cut = $true; break }
  $room -= $line.Length + 1
  if ($heading -or -not $texts) { $texts += $line } else { $texts[-1] += "`n$line" }
}
if ($cut) {
  # A heading whose first point did not fit.
  if ($texts -and $texts[-1] -match '^## [^\n]*$') { $texts = @($texts | Select-Object -SkipLast 1) }
  $texts += $more
}

function Text($content) { @{ type = 10; content = $content } }
function Button($label, $url) { @{ type = 2; style = 5; label = $label; url = $url } }
$components = @(
  @{ type = 12; items = @(@{ media = @{ url = "https://raw.githubusercontent.com/elbmp/EM4DispatchHub/v$Version/.github/discord-banner.jpg" } }) }
  Text $head
  $texts | ForEach-Object { Text $_ }
  @{ type = 1; components = @(
      Button 'Hub laden' "$repo/releases/latest/download/EM4DispatchHub.exe"
      Button 'Handbuch' 'https://elbmp.de/handbuch/'
      Button 'Neuigkeiten' $news
    ) }
  Text $foot
)
@{
  username = 'EM4 Dispatch Hub'
  avatar_url = 'https://raw.githubusercontent.com/elbmp/EM4DispatchHub/main/assets/logo.png'
  flags = 32768 # IS_COMPONENTS_V2
  allowed_mentions = @{ parse = @() }
  components = $components
} | ConvertTo-Json -Depth 8
