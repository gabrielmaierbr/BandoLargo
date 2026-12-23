# Testa as salas passando só pelo ponto de encontro, com ele rodando neste computador.
# Uso: powershell -File tools/meeting-test.ps1 [-Rounds 3] [-App]
# Com -App, também dois programas completos, com o microfone deste computador.
param([int]$Rounds = 1, [switch]$App)
$root = Split-Path $PSScriptRoot
$state = Join-Path $env:TEMP "bando-encontro-$PID"
$wrangler = Join-Path $root 'meeting-point\node_modules\wrangler\bin\wrangler.js'
$env:WRANGLER_SEND_METRICS = 'false'
$server = Start-Process node -ArgumentList "`"$wrangler`"", 'dev', '--port', '8787', '--persist-to', "`"$state`"" `
    -WorkingDirectory (Join-Path $root 'meeting-point') -PassThru -WindowStyle Hidden `
    -RedirectStandardOutput "$state.log" -RedirectStandardError "$state.err"
$failed = $false
try {
    foreach ($try in 1..80) {
        try { $null = Invoke-WebRequest 'http://127.0.0.1:8787/' -UseBasicParsing -TimeoutSec 1; break }
        catch { Start-Sleep -Milliseconds 250 }
    }
    $env:BANDO_MEETING = '127.0.0.1:8787'
    foreach ($round in 1..$Rounds) {
        cargo test -q -p bandolargo-network --no-fail-fast --test meeting --test room --test friends -- --include-ignored
        if ($LASTEXITCODE -ne 0) { $failed = $true }
    }
    if ($App) {
        cargo test -q -p bandolargo reopens -- --ignored
        if ($LASTEXITCODE -ne 0) { $failed = $true }
    }
} finally {
    # O servidor abre outros processos, que não fecham com ele.
    taskkill /PID $server.Id /T /F | Out-Null
    Start-Sleep -Milliseconds 500
    Remove-Item $state, "$state.log", "$state.err" -Recurse -Force -ErrorAction SilentlyContinue
}
exit [int]$failed
