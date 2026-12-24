# Prepara um lançamento. Em dist\release, o que a pessoa baixa:
#   BandoLargo-<versão>-windows-x64.zip   a pasta BandoLargo, com o programa e as licenças
#   BandoLargo-<versão>-linux-x64.zip     o mesmo, com o AppImage
#   BandoLargo-Servidor-<versão>-…         o servidor de grupo, para Windows, para Linux e para Docker
# Em dist\atualizacoes, update.json e update.json.sig: a descrição assinada, que os programas leem
# de um ramo do repositório. Ver tools\announce.py.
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
$other = [regex]::Match((Get-Content apps\server\Cargo.toml -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value
if ($other -ne $version) { throw "O servidor está na $other, e o programa, na $version." }
if (git tag --list "v$version") { throw "A versão $version já foi lançada. Aumente em apps\desktop\Cargo.toml." }
Remove-Item Env:BANDO_TEST_RELEASES, Env:BANDO_TEST_VERSION, Env:BANDO_TEST_KEY -ErrorAction SilentlyContinue
function Invoke-Step { & $args[0] @($args[1..($args.Count - 1)]); if ($LASTEXITCODE -ne 0) { throw "Falhou: $args" } }
$env:PYTHONUTF8 = '1'
Invoke-Step python tools\licenses.py --check
# O do Linux é compilado e provado pelo GitHub, a partir deste mesmo commit.
$appimage = Join-Path $root 'target\lancamento\BandoLargo.AppImage'
Invoke-Step python tools\linux_artifact.py $appimage
$linuxServer = Join-Path $root 'target\lancamento\linux\bandolargo-servidor'
Invoke-Step python tools\linux_artifact.py $linuxServer servidor
Invoke-Step cargo test --workspace --quiet
# Sem isto, os caminhos deste computador, com o nome de quem compila, vão dentro do programa.
# A pasta é outra para não refazer as compilações do dia a dia.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$env:CARGO_TARGET_DIR = Join-Path $root 'target\lancamento'
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=", "--remap-path-prefix=$cargo=cargo",
    "--remap-path-prefix=$root=bandolargo", '-Clink-arg=/PDBALTPATH:%_PDB%') -join [char]0x1f
# Alguns componentes em C são compilados pelo caminho abreviado do Windows.
$short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($cargo).ShortPath
$env:CL = "/d1trimfile:$cargo\ /d1trimfile:$short\ /d1trimfile:$root\"
# Os nomes e as linhas do código ficam em um arquivo à parte, que só serve aqui: com ele,
# tools\decifrar.py traduz o registro de falha que alguém mandar. Guardar o de cada versão.
$env:CARGO_PROFILE_RELEASE_DEBUG = 'line-tables-only'
Invoke-Step cargo build --release --locked -p bandolargo -p bandolargo-server
Remove-Item Env:CARGO_PROFILE_RELEASE_DEBUG
$symbols = Join-Path $root "dist\simbolos\$version"
New-Item -ItemType Directory -Force $symbols | Out-Null
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\BandoLargo.pdb') $symbols -Force
$program = Join-Path $env:CARGO_TARGET_DIR 'release\BandoLargo.exe'
$server = Join-Path $env:CARGO_TARGET_DIR 'release\bandolargo-servidor.exe'
$text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($program) + [IO.File]::ReadAllBytes($server))
foreach ($private in @($env:USERPROFILE, $env:USERPROFILE.Replace('\', '/'), $root)) {
    $at = $text.IndexOf($private, [StringComparison]::OrdinalIgnoreCase)
    if ($at -ge 0) { throw "O programa ainda leva um caminho deste computador: $($text.Substring($at, 90))" }
}
Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:CL
$out = Join-Path $root 'dist\release'
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory $out | Out-Null
Invoke-Step cargo run --quiet --release -p bandolargo-updater --example release -- sign $Key $version $out $program $appimage $server $linuxServer LICENSE THIRD-PARTY-LICENSES.txt
$kit = 'apps\server\docker'
Invoke-Step cargo run --quiet --release -p bandolargo-updater --example release -- docker (Join-Path $out "BandoLargo-Servidor-$version-docker.zip") $kit\compose.yml $kit\LEIA-ME.txt $kit\atualizar.sh $kit\atualizar.bat LICENSE THIRD-PARTY-LICENSES.txt
$news = Join-Path $root 'dist\atualizacoes'
New-Item -ItemType Directory -Force $news | Out-Null
Move-Item (Join-Path $out 'update.json*') $news -Force
Write-Host "`nVersão $version pronta em $out"
Write-Host "No GitHub, crie o lançamento com a etiqueta v$version e anexe os cinco zips, depois de publicar a imagem do Docker."
Write-Host "Depois, avise os programas: python tools\announce.py"
