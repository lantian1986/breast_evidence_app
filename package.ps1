$ErrorActionPreference='Stop'
Set-Location $PSScriptRoot
$dest=Join-Path $PSScriptRoot 'dist/v0.1.10'
New-Item -ItemType Directory -Path $dest -Force | Out-Null
$crt=Get-ChildItem 'C:/Program Files (x86)/Microsoft Visual Studio/2022/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT/vcruntime140.dll' | Sort-Object FullName -Descending | Select-Object -First 1
if(!$crt){throw 'Visual C++ x64 redistributable not found'}
$files=[ordered]@{
 'BreastEvidence.exe'='target/release/breast-evidence.exe'
 'vcruntime140.dll'=$crt.FullName
 'vcruntime140_1.dll'=(Join-Path $crt.DirectoryName 'vcruntime140_1.dll')
 'guide-example.json'='docs/guide-example.json'
 'AI.md'='docs/AI.md'
 'GUIDES.md'='docs/GUIDES.md'
 'import-example.json'='docs/import-example.json'
 'IMPORT.md'='docs/IMPORT.md'
 '使用说明.txt'='docs/PORTABLE.txt'
 'GPUI-LICENSE.txt'='docs/GPUI-LICENSE.txt'
}
$zip=Join-Path $PSScriptRoot 'dist/BreastEvidence-0.1.10-Windows-x64.zip'
$paths=foreach($name in $files.Keys){
 $path=Join-Path $dest $name
 Copy-Item -LiteralPath $files[$name] -Destination $path -Force
 $path
}
Compress-Archive -LiteralPath $paths -DestinationPath $zip -Force
$hash=(Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash
Set-Content -Encoding ascii -Path "$zip.sha256" -Value "$hash  $([IO.Path]::GetFileName($zip))"
Get-Item $zip | Select-Object FullName,Length
