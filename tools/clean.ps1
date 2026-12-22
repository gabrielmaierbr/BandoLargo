# Apaga o que o Rust guarda em `target` e consegue refazer. O Rust nunca apaga versões antigas
# sozinho, e a pasta cresce a cada mudança.
# Uso: powershell -File tools/clean.ps1 [-WhatIf]
#
# Fica a compilação dos lançamentos, que é pequena e deixa o próximo rápido. A dos testes é
# refeita na próxima vez, em uns três minutos.
[CmdletBinding(SupportsShouldProcess)]
param([string]$Target, [string[]]$Keep = 'lancamento')
if (-not $Target) { $Target = Join-Path (Split-Path $PSScriptRoot) 'target' }
# Só uma pasta de compilação: o Rust marca a dele com este arquivo.
if (-not (Test-Path (Join-Path $Target 'CACHEDIR.TAG'))) { throw "$Target não é uma pasta de compilação do Rust." }
$total = 0
foreach ($item in Get-ChildItem $Target -Force | Where-Object { $_.Name -ne 'CACHEDIR.TAG' -and $_.Name -notin $Keep }) {
    $size = (Get-ChildItem $item.FullName -Recurse -File -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
    if ($PSCmdlet.ShouldProcess("$($item.Name) ($([math]::Round($size / 1GB, 2)) GB)", 'Apagar')) {
        Remove-Item -LiteralPath $item.FullName -Recurse -Force
    }
    $total += $size
}
"Total: $([math]::Round($total / 1GB, 1)) GB"
