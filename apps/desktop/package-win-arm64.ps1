param(
    [Parameter(Mandatory = $true)]
    [string]$OutDir
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
Set-Location $RepoRoot

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

$Meta = cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json
$Version = ($Meta.packages | Where-Object { $_.name -eq "nsh-app-rikka" }).version
if (-not $Version) {
    throw "Could not determine nsh-app-rikka version"
}

$StageRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("rikka-win-arm64-" + [guid]::NewGuid().ToString("N"))
$Stage = Join-Path $StageRoot "Rikka"
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

try {
    $Features = @()
    if ($env:RIKKA_UPDATE_URL -or $env:RIKKA_UPDATE_REPO -or $env:RIKKA_UPDATE_PUBLIC_KEY) {
        cargo xtask package-updates $Version $Stage
        $Features = @("--features", "release-updates")
    }

    cargo build @Features --locked --release --target aarch64-pc-windows-msvc -p nsh-app-rikka --bin nsh-app-rikka
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed for aarch64-pc-windows-msvc"
    }

    $BinPath = Join-Path $RepoRoot "target\aarch64-pc-windows-msvc\release\nsh-app-rikka.exe"
    Copy-Item $BinPath (Join-Path $Stage "Rikka.exe")
    Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $Stage "LICENSE")
    Copy-Item (Join-Path $RepoRoot "apps\desktop\README.md") (Join-Path $Stage "README.md")

    $ZipName = "Rikka-$Version-windows-aarch64.zip"
    $ZipPath = Join-Path $OutDir $ZipName
    if (Test-Path $ZipPath) {
        Remove-Item -Force $ZipPath
    }
    Compress-Archive -Path $Stage -DestinationPath $ZipPath -CompressionLevel Optimal
    Write-Host "Packaged $ZipPath"
}
finally {
    if (Test-Path $StageRoot) {
        Remove-Item -Recurse -Force $StageRoot
    }
}
