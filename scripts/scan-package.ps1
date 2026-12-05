param([Parameter(Mandatory=$true)][string]$Path,[Parameter(Mandatory=$true)][string]$Report)
$ErrorActionPreference='Stop'
$target=(Resolve-Path -LiteralPath $Path).Path
$before=(Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash
$start=Get-Date
"Target: $target`nSHA256: $before" | Set-Content -LiteralPath $Report
$status=Get-MpComputerStatus
$status | Select-Object AMServiceEnabled,AntivirusEnabled,AntivirusSignatureVersion,AntivirusSignatureLastUpdated,RealTimeProtectionEnabled | Format-List | Out-String | Add-Content -LiteralPath $Report
if (!$status.AMServiceEnabled -or !$status.AntivirusEnabled) { throw 'Defender unavailable; refusing publication' }
$prefs=Get-MpPreference
if ($prefs.DisableArchiveScanning -and $target.EndsWith('.zip',[StringComparison]::OrdinalIgnoreCase)) { throw 'Archive scanning unavailable; refusing publication' }
$platform=Join-Path $env:ProgramData 'Microsoft\Windows Defender\Platform'
$scanner=Get-ChildItem -LiteralPath $platform -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'MpCmdRun.exe' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (!$scanner) { $scanner=Join-Path $env:ProgramFiles 'Windows Defender\MpCmdRun.exe' }
if (!(Test-Path -LiteralPath $scanner)) { throw 'No Defender command-line scanner' }
if ((Get-AuthenticodeSignature -LiteralPath $scanner).Status -ne 'Valid') { throw 'Invalid scanner signature' }
& $scanner -SignatureUpdate 2>&1 | Tee-Object -FilePath $Report -Append
if ($LASTEXITCODE -ne 0) { throw 'Defender signature update failed' }
& $scanner -Scan -ScanType 3 -File $target 2>&1 | Tee-Object -FilePath $Report -Append
$scanCode=$LASTEXITCODE
"Scan exit: $scanCode" | Add-Content -LiteralPath $Report
if ($scanCode -ne 0) { throw 'Defender found threat or scan failed' }
if (!(Test-Path -LiteralPath $target) -or (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash -ne $before) { throw 'Artifact removed or changed during scan' }
# Exit 0 may also mean successful remediation; check detection history since scan started.
$detections=@(Get-MpThreatDetection | Where-Object { $_.InitialDetectionTime -ge $start })
if ($detections.Count -gt 0) {
    $detections | Select-Object ThreatID,InitialDetectionTime,Resources | Format-List | Out-String | Add-Content -LiteralPath $Report
    throw 'New Defender detection during validation; manual review required'
}
"Scan completed, no new detection reported; SHA256 unchanged." | Add-Content -LiteralPath $Report
