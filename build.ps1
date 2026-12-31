param(
    [ValidateSet('dev','test','check','release','clean')]
    [string]$Task = 'dev'
)
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot/scripts/build.ps1" -Task $Task -Build Both
