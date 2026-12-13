# Run with PowerShell 7 in a checkout with a populated .tools/cargo cache.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$original = @{}
foreach ($key in 'CARGO_HOME', 'CARGO_TARGET_DIR', 'CARGO_NET_OFFLINE', 'TEMP', 'TMP') {
    $original[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location -LiteralPath $root
try {
    foreach ($name in '.tools', '.tools/cargo', '.tools/rustup', 'target', 'target/tmp') {
        $dir = Join-Path $root $name
        if ((Test-Path -LiteralPath $dir) -and
            ((Get-Item -Force -LiteralPath $dir).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing linked build directory $name"
        }
    }
    $env:CARGO_HOME = Join-Path $root '.tools/cargo'
    $env:CARGO_TARGET_DIR = Join-Path $root 'target'
    $env:CARGO_NET_OFFLINE = 'true'
    $env:TEMP = Join-Path $env:CARGO_TARGET_DIR 'tmp'
    $env:TMP = $env:TEMP
    [void][IO.Directory]::CreateDirectory($env:TEMP)

    function Invoke-CheckedCargo {
        & cargo @args
        if ($LASTEXITCODE -ne 0) { throw "cargo $args failed ($LASTEXITCODE)" }
    }
    Invoke-CheckedCargo fmt --all --check
    Invoke-CheckedCargo clippy --workspace --offline --locked --all-targets -- -D warnings
    Invoke-CheckedCargo test --workspace --offline --locked
    Invoke-CheckedCargo build --workspace --offline --locked --release
} finally {
    foreach ($key in $original.Keys) {
        [Environment]::SetEnvironmentVariable($key, $original[$key])
    }
    Pop-Location
}
