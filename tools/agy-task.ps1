# Preview by default. Only -Run launches an interactive Antigravity session.
[CmdletBinding(DefaultParameterSetName = 'Select')]
param(
    [Parameter(ParameterSetName = 'List', Mandatory = $true)]
    [switch]$List,
    [Parameter(ParameterSetName = 'Select')]
    [ValidatePattern('^[A-Za-z][0-9]{2}$')]
    [string]$Task,
    [Parameter(ParameterSetName = 'Select')]
    [switch]$Run
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$roadmap = Join-Path $root 'docs\ROADMAP.md'
$byId = @{}
$tasks = @(
    foreach ($line in Get-Content -LiteralPath $roadmap -Encoding UTF8) {
        if ($line -notmatch '^- \[') { continue }
        if ($line -cnotmatch '^- \[([ ~!x])\] ([A-Z]\d{2}) \| (-|[A-Z]\d{2}(?:,[A-Z]\d{2})*) \| (.+)$') {
            throw "Invalid task line: $line"
        }
        $item = [pscustomobject]@{
            Status = $Matches[1]
            Id = $Matches[2]
            Requires = $Matches[3]
            Title = $Matches[4]
            Waiting = ''
        }
        if ($byId.ContainsKey($item.Id)) { throw "Duplicate task: $($item.Id)" }
        $byId[$item.Id] = $item
        $item
    }
)
if (!$tasks.Count) { throw 'No task rows found in docs/ROADMAP.md.' }

foreach ($item in $tasks) {
    if ($item.Requires -eq '-') { continue }
    $missing = foreach ($id in ($item.Requires -split ',')) {
        if (!$byId.ContainsKey($id)) { throw "Unknown prerequisite $id for $($item.Id)" }
        if ($byId[$id].Status -ne 'x') { $id }
    }
    $item.Waiting = $missing -join ','
}

if ($List) {
    $tasks | Format-Table Id, Status, Waiting, Title -AutoSize -Wrap
    return
}

if ($Task) {
    $selected = $byId[$Task]
    if (!$selected) { throw "Unknown task: $Task. Use -List." }
    if ($selected.Status -eq 'x') { throw "$Task is already complete." }
    if ($selected.Waiting) { throw "$Task requires: $($selected.Waiting)" }
} else {
    $ready = @($tasks | Where-Object { !$_.Waiting -and $_.Status -in '~',' ' })
    if (!$ready.Count) {
        if (@($tasks | Where-Object { $_.Status -ne 'x' }).Count) {
            throw 'No ready tasks. Check blocked items or circular dependencies with -List.'
        }
        Write-Output 'All tasks complete.'
        return
    }
    $selected = $ready[0]
    foreach ($item in $ready) {
        if ($item.Status -eq '~') {
            $selected = $item
            break
        }
    }
}

$id = $selected.Id
$prompt = "Work in this AIGO-RS repository. Reply in Simplified Chinese. Read AGENTS.md and the execution rules in docs/ANTIGRAVITY.md, inspect git status, then read sections 1, 8, 9 and only task $id in docs/ROADMAP.md. Implement only $id and its tests. Follow its safety and verification requirements. Use Mock HID only, no live device access or external publishing. Preserve existing user edits. Update the task marker and handoff evidence honestly. Stop after this one task. No git commit or push."
if ($id.StartsWith('U')) { $prompt += ' Read docs/UPDATE_CHECK.md before editing. Use offline fake services.' }
Write-Output "[$($selected.Status)] $id $($selected.Title)"
if (!$Run) {
    Write-Output $prompt
    Write-Output "Preview only. To launch: powershell -ExecutionPolicy Bypass -File .\tools\agy-task.ps1 -Task $id -Run"
    return
}

$cli = Get-Command agy.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1
Push-Location -LiteralPath $root
try {
    & $cli.Source --prompt-interactive $prompt
    $code = $LASTEXITCODE
} finally {
    Pop-Location
}
exit $code
