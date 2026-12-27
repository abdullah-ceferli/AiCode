[CmdletBinding(DefaultParameterSetName='Live')]
param(
    [Parameter(Position=0)]
    [string]$Plan,
    [Parameter(ParameterSetName='Live')]
    [switch]$Run,
    [Parameter(ParameterSetName='Demo')]
    [switch]$Demo,
    [ValidateSet('nemotron','kimi')]
    [string]$Only
)

$ErrorActionPreference = 'Stop'
if (-not $Plan) { $Plan = Join-Path $PSScriptRoot 'team\rolling.json' }
$coordinator = Join-Path $PSScriptRoot 'team\coordinator.py'
$dataRoot = if ($env:CFA_DATA_DIR) { $env:CFA_DATA_DIR } else { Join-Path $env:LOCALAPPDATA 'ClaudeFreeAI' }
$settings = Join-Path $dataRoot 'runtime\runtime.json'
$options = @('-I', '-B', '-X', 'utf8', $coordinator, (Resolve-Path -LiteralPath $Plan).Path)
if ($Only) { $options += @('--only', $Only.ToLowerInvariant()) }
if ($Demo) { $options += '--demo' }
if ($Run) {
    if (-not (Test-Path -LiteralPath $settings -PathType Leaf)) {
        throw 'Launcher settings unavailable. Run from the same Windows profile as Claude + Free AI API.'
    }
    $runtime = Get-Content -LiteralPath $settings -Raw -Encoding UTF8 | ConvertFrom-Json
    $interpreter = $runtime.python
    $options += @('--run', '--launcher', $runtime.appRoot)
} else {
    $interpreter = (Get-Command python.exe -ErrorAction SilentlyContinue).Source
    if (-not $interpreter -and (Test-Path -LiteralPath $settings -PathType Leaf)) {
        $interpreter = (Get-Content -LiteralPath $settings -Raw -Encoding UTF8 | ConvertFrom-Json).python
    }
}
if (-not $interpreter -or -not (Test-Path -LiteralPath $interpreter -PathType Leaf)) {
    throw 'Python is missing. Check the Claude + Free AI API installation.'
}
& $interpreter @options
exit $LASTEXITCODE
