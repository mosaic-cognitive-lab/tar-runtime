param(
    [string]$Out = "crates/tar-edge-c3/firmware/tar-edge-c3-merged.bin"
)

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..\..\..")
Push-Location $root
try {
    $elf = "target/riscv32imc-unknown-none-elf/release/tar-edge-c3"
    $dir = Split-Path -Parent $Out
    if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
    cargo build --release -p tar-edge-c3 --bin tar-edge-c3 --features firmware --target riscv32imc-unknown-none-elf
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    espflash save-image --merge --chip esp32c3 --flash-size 4mb $elf $Out
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Get-Item $Out | Select-Object FullName, Length
} finally {
    Pop-Location
}
