$ErrorActionPreference="Stop"
Set-Location $PSScriptRoot
if(Test-Path .build/cargo/bin/cargo.exe){
 $env:RUSTUP_HOME="$pwd\.build\rustup"
 $env:CARGO_HOME="$pwd\.build\cargo"
 $env:Path="$env:CARGO_HOME\bin;$env:Path"
}
$fxc=Get-ChildItem 'C:/Program Files (x86)/Windows Kits/10/bin/*/x64/fxc.exe' | Sort-Object FullName -Descending | Select-Object -First 1
if($fxc){ $env:GPUI_FXC_PATH=$fxc.FullName }
cargo test --locked -j 4
if($LASTEXITCODE){exit $LASTEXITCODE}
cargo build --release --locked -j 4
if($LASTEXITCODE){exit $LASTEXITCODE}
./package.ps1
