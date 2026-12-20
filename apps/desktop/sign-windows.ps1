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
function Add-OWSSignature([string]$Path) {
    Invoke-CheckedTool signtool.exe @('sign','/sha1',$Thumbprint,'/fd','SHA256','/tr',$TimestampUrl,'/td','SHA256',$Path)
    Invoke-CheckedTool signtool.exe @('verify','/pa','/v',$Path)
}
New-Item -ItemType Directory -Path $Output -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath $Executable -Destination (Join-Path $Output 'OWS.exe')
Push-Location $Output
try {
    Add-OWSSignature 'OWS.exe'
    Invoke-CheckedTool candle.exe @('-arch','x64','-out','OWS.wixobj',"$PSScriptRoot\windows.wxs")
    Invoke-CheckedTool light.exe @('-out','OWS-Windows-x64.msi','OWS.wixobj')
    Add-OWSSignature 'OWS-Windows-x64.msi'
} finally { Pop-Location }
