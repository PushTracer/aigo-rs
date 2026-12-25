$ErrorActionPreference = "Stop"
$shimDir = Join-Path $PSScriptRoot "tools\bin"
$shimExe = Join-Path $shimDir "dlltool.exe"
if (-not (Test-Path $shimExe)) {
    New-Item -ItemType Directory -Force -Path $shimDir | Out-Null
    rustc -O (Join-Path $PSScriptRoot "tools\dlltool_shim.rs") -o $shimExe
}
$env:Path = "$shimDir;$env:Path"
& cargo @args
exit $LASTEXITCODE
