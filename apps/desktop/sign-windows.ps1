# Run from a Windows SDK / WiX 3 developer shell. Inputs are copied before signing.
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Thumbprint,
    [Parameter(Mandatory)][string]$TimestampUrl,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
function Invoke-CheckedTool([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Tool failed ($LASTEXITCODE)" }
}
function Add-RikkaSignature([string]$Path) {
    Invoke-CheckedTool signtool.exe @('sign','/sha1',$Thumbprint,'/fd','SHA256','/tr',$TimestampUrl,'/td','SHA256',$Path)
    Invoke-CheckedTool signtool.exe @('verify','/pa','/v',$Path)
}
New-Item -ItemType Directory -Path $Output -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath $Executable -Destination (Join-Path $Output 'Rikka.exe')
Copy-Item -LiteralPath "$PSScriptRoot\..\..\LICENSE" -Destination $Output
Push-Location $Output
try {
    Add-RikkaSignature 'Rikka.exe'
    $Info = Get-Content -Raw "$PSScriptRoot\nsh.json" | ConvertFrom-Json
    $Version = [version]($Info.version.Split('-')[0])
    $MsiVersion = "$($Version.Major).$($Version.Minor).$($Info.build)"
    Invoke-CheckedTool candle.exe @("-dProductVersion=$MsiVersion",'-arch','x64','-out','Rikka.wixobj',"$PSScriptRoot\windows.wxs")
    Invoke-CheckedTool light.exe @('-out','Rikka-Windows-x64.msi','Rikka.wixobj')
    Add-RikkaSignature 'Rikka-Windows-x64.msi'
} finally { Pop-Location }
