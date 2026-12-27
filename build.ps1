param([switch]$Test)

$ErrorActionPreference = "Stop"
$originalPath = $env:Path
Push-Location -LiteralPath $PSScriptRoot
try {
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
    $env:Path = "$(Join-Path $cargoHome 'bin');$env:Path"
    $options = @()
    if (Get-Command rustup -ErrorAction SilentlyContinue) {
        $gnu = "stable-x86_64-pc-windows-gnu"
        if (rustup toolchain list | Select-String -SimpleMatch $gnu) {
            $options = @("+$gnu")
        }
    }
    if ($Test) {
        & cargo @options test --locked
        if ($LASTEXITCODE -ne 0) { throw "Tests failed." }
    }
    & cargo @options build --locked --release --target-dir target
    if ($LASTEXITCODE -ne 0) { throw "Build failed." }
    Copy-Item -LiteralPath ".\target\release\aicode.exe" -Destination ".\aicode.exe" -Force
    Write-Output "Ready. Run .\aicode.exe help"
}
finally {
    Pop-Location
    $env:Path = $originalPath
}
