# Checks discord.ps1 against Discord's limits. Run: powershell -File .github/discord.test.ps1
$ErrorActionPreference = 'Stop'
function Assert($ok, $what) { if (-not $ok) { throw "FAILED: $what" } }
function Get-Post($version, $log, $pulls = @()) { & "$PSScriptRoot/discord.ps1" -Version $version -Log $log -Pulls $pulls | ConvertFrom-Json }
function Get-Texts($post) { @($post.components | Where-Object type -eq 10 | ForEach-Object content) }

$post = Get-Post '1.2.0' "### Neu`r`n- A (#19)`r`n- B`r`n`r`n### Fahrzeuge`r`n- C" 21, 22
$texts = Get-Texts $post
Assert ($post.flags -eq 32768 -and @($post.allowed_mentions.parse).Count -eq 0) 'flag set, nobody is pinged'
Assert ($texts[0] -match '^# EM4 Dispatch Hub 1\.2\.0\n') 'version in the title'
Assert ($texts[1] -match '^## <:elb_neu:\d+> Neu\n- A \(\[#19\]\(https://github\.com/elbmp/EM4DispatchHub/pull/19\)\)\n- B$') 'pull request in a point becomes a link'
Assert ($texts[2] -ceq "## Fahrzeuge`n- C") 'unknown section without icon'
Assert ($texts[3] -match '\[#21\]\(.*/pull/21\).*\[#22\]\(.*/pull/22\)$') 'pull requests of the release in the footer'
Assert (@(($post.components | Where-Object type -eq 1).components).Count -eq 3) 'three buttons'
Assert ((Get-Texts (Get-Post '1.0' 'Nur ein Satz.'))[1] -ceq 'Nur ein Satz.') 'text without a section'

$point = '- ' + 'x' * 300
$texts = Get-Texts (Get-Post '1.0' ("### Neu`n" + "$point`n" * 11 + "### Behoben`n" + "$point`n" * 9))
Assert ((($texts | Measure-Object Length -Sum).Sum) -le 4000) 'at most 4000 characters'
Assert ($texts[-2] -match '^-# Hier ist nicht alles') 'a cut post says so'
Assert (-not ($texts -match '^## [^\n]*$')) 'no heading without a point'
Assert (@(($texts -join "`n") -split "`n" | Where-Object { $_ -match '^- ' -and $_ -ne $point }).Count -eq 0) 'only whole points'

# Every section of the changelog fits without a cut.
$log = [IO.File]::ReadAllText("$PSScriptRoot/../CHANGELOG.md", [Text.Encoding]::UTF8)
foreach ($m in [regex]::Matches($log, '(?ms)^## (\S+)\r?\n(.*?)(?=^## |\z)')) {
  $post = Get-Post $m.Groups[1].Value $m.Groups[2].Value.Trim()
  Assert (-not ((Get-Texts $post) -match 'nicht alles') -and $post.components.Count -le 30) "changelog $($m.Groups[1].Value)"
}
'discord.ps1: all checks passed'
