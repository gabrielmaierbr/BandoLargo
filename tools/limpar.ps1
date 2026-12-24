# Apaga os restos de compilação quando passam da conta. O compilador guarda uma cópia de cada
# versão e nunca joga nenhuma fora. Tudo o que sai daqui é refeito sozinho na próxima compilação.
# Os vídeos e as fotos dos testes ficam.
param([int]$MaxGB = 20, [switch]$Agora)
$ErrorActionPreference = 'Stop'
$target = Join-Path (Split-Path $PSScriptRoot) 'target'
$debug = Join-Path $target 'debug'
if (-not (Test-Path $debug)) { return }
$size = (Get-ChildItem -LiteralPath $debug -Recurse -File -Force -ErrorAction SilentlyContinue |
    Measure-Object Length -Sum).Sum / 1GB
'compilação de testes: {0:N1} GB' -f $size
if ($Agora -or $size -gt $MaxGB) {
    Remove-Item -LiteralPath $debug -Recurse -Force -Confirm:$false
    'apagada'
}
