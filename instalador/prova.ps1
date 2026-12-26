# Prova o instalador em um Windows limpo, o do GitHub: instala e tira dos dois jeitos, abre, e troca a
# versão de quem instalou para todos. Não rodar no próprio computador.
# Uso: instalador\prova.ps1 <Nekoyobu_Setup.exe> <versão> <pasta com update.json, update.json.sig e package.zip>
param([string]$Setup, [string]$Version, [string]$News)
$ErrorActionPreference = 'Stop'
$id = '{7E3C5B0A-52B1-4C8F-9B57-9D0B7C6E4A21}_is1'
function Assert-True($yes, $what) { if (-not $yes) { throw "FALHOU: $what" }; "certo: $what" }
function Invoke-Wait($file, $words) { $p = Start-Process $file -ArgumentList $words -PassThru -Wait; $p.ExitCode }
foreach ($way in 'CURRENTUSER', 'ALLUSERS') {
    "== $way"
    $all = $way -eq 'ALLUSERS'
    $root = if ($all) { 'HKLM:' } else { 'HKCU:' }
    $key = "$root\Software\Microsoft\Windows\CurrentVersion\Uninstall\$id"
    $folder = if ($all) { "$env:ProgramFiles\Nekoyobu" } else { "$env:LOCALAPPDATA\Programs\Nekoyobu" }
    $menu = [Environment]::GetFolderPath($(if ($all) { 'CommonPrograms' } else { 'Programs' }))
    $desk = [Environment]::GetFolderPath($(if ($all) { 'CommonDesktopDirectory' } else { 'Desktop' }))
    Assert-True ((Invoke-Wait $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /$way /TASKS=desktopicon /LOG=$env:RUNNER_TEMP\$way.txt") -eq 0) 'instala'
    Assert-True (Test-Path "$folder\Nekoyobu.exe") 'programa no lugar'
    Assert-True (Test-Path "$folder\LICENSE") 'licença no lugar'
    Assert-True (Test-Path "$menu\Nekoyobu.lnk") 'menu Iniciar'
    Assert-True (Test-Path "$desk\Nekoyobu.lnk") 'área de trabalho'
    $note = Get-ItemProperty $key
    Assert-True ($note.DisplayVersion -eq $Version) "Aplicativos instalados mostra $Version"
    $rule = [bool](netsh advfirewall firewall show rule name=Nekoyobu 2>$null | Select-String 'Nekoyobu')
    Assert-True ($rule -eq $all) 'firewall só em para todos'
    $app = Start-Process "$folder\Nekoyobu.exe" -ArgumentList '--escondido' -PassThru
    Start-Sleep 10
    Assert-True (-not $app.HasExited) 'abre e fica aberto'
    if ($all) {
        $before = (Get-FileHash "$folder\Nekoyobu.exe").Hash
        Assert-True ((Invoke-Wait "$folder\Nekoyobu.exe" "--trocar-para-todos `"$env:RUNNER_TEMP\nada`"") -ne 0) 'sem versão assinada, não troca'
        Assert-True ((Invoke-Wait "$folder\Nekoyobu.exe" "--trocar-para-todos `"$News`"") -eq 0) 'troca com ele aberto'
        Assert-True ((Get-FileHash "$folder\Nekoyobu.exe").Hash -ne $before) 'o programa é outro'
        Assert-True ((Get-ItemProperty $key).DisplayVersion -eq '9.9.9') 'Aplicativos instalados acompanha'
    }
    Assert-True ((Invoke-Wait $Setup "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /$way") -ne 0) 'com ele aberto, não instala por cima'
    Stop-Process -Id $app.Id -Force; Get-Process Nekoyobu -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
    Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' Nekoyobu "`"$folder\Nekoyobu.exe`" --escondido"
    Assert-True ((Invoke-Wait "$folder\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART') -eq 0) 'desinstala'
    Start-Sleep 3
    Assert-True (-not (Test-Path "$folder\Nekoyobu.exe")) 'programa saiu'
    Assert-True (-not (Test-Path $key)) 'saiu de Aplicativos instalados'
    Assert-True (-not (Test-Path "$menu\Nekoyobu.lnk")) 'atalho saiu'
    Assert-True (-not (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').Nekoyobu) 'não abre mais com o computador'
    Assert-True (-not (netsh advfirewall firewall show rule name=Nekoyobu | Select-String 'Nekoyobu\s*$')) 'firewall limpo'
    Assert-True (Test-Path "$env:APPDATA\Nekoyobu\Data\Settings") 'a conta ficou'
}
# O último comando do sistema acaba com erro quando não acha a regra, que é o que se queria.
exit 0
