param([string]$Name = "comparison", [string]$Output = "local.json")
$ErrorActionPreference = "Stop"
if ($Name -notmatch '^[a-zA-Z0-9_-]+$' -or $Output -notmatch '^[a-zA-Z0-9_-]+\.json$') { throw "Expected a folder name and JSON file name." }
$oldTarget = $env:CARGO_TARGET_DIR
Push-Location (Join-Path $PSScriptRoot "..\..")
try {
    $path = "target/$Name"
    if (Test-Path $path) { throw "Choose a new folder name." }
    foreach ($task in "positive","squares","dot") {
        & .\aicode.exe export "examples/$task.ai" "$path/$task"
        if ($LASTEXITCODE) { throw "Export failed." }
    }
    Copy-Item "$PSScriptRoot/driver.rs" "$path/positive/src/main.rs" -Force
    Add-Content -LiteralPath "$path/positive/Cargo.toml" -Value @('','[lib]','name="aicode"','path="../../../src/lib.rs"') -Encoding ASCII
    if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = (Resolve-Path target).Path }
    $toolchain = @()
    if ((Get-Command rustup -ErrorAction SilentlyContinue) -and (rustup toolchain list | Select-String -SimpleMatch "stable-x86_64-pc-windows-gnu")) {
        $toolchain = @("+stable-x86_64-pc-windows-gnu")
    }
    & cargo @toolchain build --release --locked --offline --manifest-path "$path/positive/Cargo.toml"
    if ($LASTEXITCODE) { throw "Benchmark build failed." }
    Copy-Item "$env:CARGO_TARGET_DIR/release/aicode-native.exe" "$path/compare.exe"
    & "$path/compare.exe" | Set-Content "$PSScriptRoot/$Output" -Encoding ASCII
    if ($LASTEXITCODE) { throw "Benchmark failed." }
} finally {
    Pop-Location
    $env:CARGO_TARGET_DIR = $oldTarget
}
