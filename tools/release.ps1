# Prepara os arquivos de um lançamento, assinados, em dist\release.
# Uso: powershell -ExecutionPolicy Bypass -File tools\release.ps1
#
# A versão vem de apps\desktop\Cargo.toml. A chave fica fora do projeto: quem a tiver pode
# atualizar o programa de todo mundo, e sem ela ninguém mais recebe atualizações.
param([string]$Key = "$env:USERPROFILE\.bandolargo\release.key")
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
if (-not (Test-Path $Key)) { throw "Chave de assinatura não encontrada em $Key" }
if (git status --porcelain) { throw 'Há mudanças sem commit. O lançamento precisa corresponder a um commit.' }
$version = [regex]::Match((Get-Content apps\desktop\Cargo.toml -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value
if (git tag --list "v$version") { throw "A versão $version já foi lançada. Aumente em apps\desktop\Cargo.toml." }
Remove-Item Env:BANDO_TEST_RELEASES, Env:BANDO_TEST_VERSION -ErrorAction SilentlyContinue
function Invoke-Step { & $args[0] @($args[1..($args.Count - 1)]); if ($LASTEXITCODE -ne 0) { throw "Falhou: $args" } }
$env:PYTHONUTF8 = '1'
Invoke-Step python tools\licenses.py --check
Invoke-Step cargo test --workspace --quiet
Invoke-Step cargo build --release --locked -p bandolargo
$out = Join-Path $root 'dist\release'
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory $out | Out-Null
Invoke-Step cargo run --quiet --release -p bandolargo-updater --example release -- sign $Key $version target\release\BandoLargo.exe $out
Copy-Item THIRD-PARTY-LICENSES.txt, LICENSE $out
Write-Host "`nVersão $version pronta em $out"
Write-Host "No GitHub, crie o lançamento com a etiqueta v$version e anexe todos os arquivos dessa pasta."
