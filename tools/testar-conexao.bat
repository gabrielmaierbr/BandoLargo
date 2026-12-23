@echo off
rem Testa se este computador consegue conversar pelo BandoLargo, e grava um log ao lado deste
rem arquivo. Nao instala nem muda nada. Abra com dois cliques.
setlocal
rem Em alguns computadores o PATH perdeu a pasta do Windows. Vale so para esta janela.
set "BANDO_PATH=%PATH%"
if not defined SystemRoot set "SystemRoot=C:\Windows"
set "PATHEXT=.COM;.EXE;.BAT;.CMD"
set "PATH=%SystemRoot%\System32;%SystemRoot%;%SystemRoot%\System32\Wbem;%SystemRoot%\System32\WindowsPowerShell\v1.0;%PATH%"
set "BANDO_PS=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if not exist "%BANDO_PS%" (
  echo O PowerShell nao foi encontrado em %BANDO_PS%
  echo Mande uma foto desta tela para quem for ajudar.
  pause
  exit /b 1
)
"%SystemRoot%\System32\chcp.com" 65001 >nul
title Teste de conexao do BandoLargo
set "BANDO_ARQUIVO=%~f0"
"%BANDO_PS%" -NoProfile -Command "$t=[IO.File]::ReadAllText($env:BANDO_ARQUIVO,[Text.Encoding]::UTF8); & ([scriptblock]::Create($t.Substring($t.IndexOf('#PS'+'#')+4)))"
if not defined BANDO_AUTO pause
exit /b
#PS#
$ErrorActionPreference = 'SilentlyContinue'
try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch {}
$log = New-Object Collections.Generic.List[string]
$resumo = New-Object Collections.Generic.List[string]
$auto = [bool]$env:BANDO_AUTO

function Diz([string]$texto, [string]$cor = 'Gray') { Write-Host $texto -ForegroundColor $cor; $log.Add($texto) }
function Titulo([string]$texto) { Diz ''; Diz "== $texto" 'White' }
function Conclui([string]$texto, [string]$cor) { $resumo.Add($texto); Diz "   -> $texto" $cor }
# O log pode ser mandado a outras pessoas: o endereço nunca vai inteiro.
function Esconde([string]$ip) {
    if ($ip -match '^(\d+)\.(\d+)\.') { return "$($matches[1]).$($matches[2]).x.x" }
    if ($ip -match ':') { return (($ip -split ':')[0..1] -join ':') + ':...' }
    $ip
}
function SemNome([string]$caminho) { $caminho -replace [regex]::Escape($env:USERPROFILE), '~' }
function Tipo([string]$ip) {
    if ($ip -match '^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.') { 'da operadora (CGNAT)' }
    elseif ($ip -match '^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)') { 'de rede local' }
    elseif ($ip -match '^169\.254\.') { 'sem rede' }
    else { 'público' }
}

# ---------- perguntas STUN: como a internet vê este computador
function Pergunta { $m = New-Object byte[] 12; (New-Object Random).NextBytes($m); [byte[]](0,1,0,0,0x21,0x12,0xA4,0x42) + $m }
function Resposta([byte[]]$d, [byte[]]$pedido) {
    if ($d.Length -lt 20 -or $d[0] -ne 1 -or $d[1] -ne 1) { return }
    for ($i = 4; $i -lt 20; $i++) { if ($d[$i] -ne $pedido[$i]) { return } }
    $em = 20
    while ($em + 4 -le $d.Length) {
        $tipo = $d[$em] * 256 + $d[$em + 1]; $tam = $d[$em + 2] * 256 + $d[$em + 3]
        if ($tipo -eq 0x20) {
            $porta = (($d[$em + 6] -bxor 0x21) * 256) + ($d[$em + 7] -bxor 0x12)
            $n = $tam - 4; $ip = New-Object byte[] $n
            for ($i = 0; $i -lt $n; $i++) { $ip[$i] = $d[$em + 8 + $i] -bxor $pedido[4 + $i] }
            return New-Object Net.IPEndPoint((New-Object Net.IPAddress(,$ip)), $porta)
        }
        $em += 4 + [Math]::Ceiling($tam / 4) * 4
    }
}
function Visto($udp, [Net.IPEndPoint]$servidor) {
    $pedido = Pergunta
    foreach ($vez in 1..4) {
        $null = $udp.Send($pedido, $pedido.Length, $servidor)
        $ate = (Get-Date).AddMilliseconds(500)
        while ((Get-Date) -lt $ate) {
            if ($udp.Available -gt 0) {
                $de = New-Object Net.IPEndPoint($servidor.Address, 0)
                $achado = Resposta $udp.Receive([ref]$de) $pedido
                if ($achado) { return $achado }
            } else { Start-Sleep -Milliseconds 5 }
        }
    }
}
function Endereco([string]$nome, [int]$porta, [string]$familia = 'InterNetwork') {
    $ip = [Net.Dns]::GetHostAddresses($nome) | Where-Object { $_.AddressFamily -eq $familia } | Select-Object -First 1
    if ($ip) { New-Object Net.IPEndPoint($ip, $porta) }
}
function NovoUdp([string]$local = '0.0.0.0', [int]$porta = 0) {
    $udp = New-Object Net.Sockets.UdpClient((New-Object Net.IPEndPoint([Net.IPAddress]::Parse($local), $porta)))
    # Sem isto, o aviso de que alguém não estava lá derruba a porta no Windows.
    $null = $udp.Client.IOControl(-1744830452, [byte[]](0,0,0,0), $null)
    $udp
}
$servidores = @(
    @('Cloudflare 1', 'stun.cloudflare.com', 3478),
    @('Cloudflare 2', 'turn.cloudflare.com', 3478),
    @('Google', 'stun.l.google.com', 19302))

Diz 'TESTE DE CONEXÃO DO BANDOLARGO' 'Magenta'
Diz "Feito em $(Get-Date -Format 'dd/MM/yyyy HH:mm:ss'). Os endereços aparecem pela metade."

# ---------- 1
Titulo '1. Computador e programa'
$so = Get-CimInstance Win32_OperatingSystem
Diz "Windows: $($so.Caption) $($so.Version)"
$sistema = [Environment]::SystemDirectory
$caminhos = @("$env:BANDO_PATH" -split ';' | ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).Trim().Trim('"').TrimEnd('\') })
if ($caminhos -notcontains $sistema) { Conclui 'O PATH deste Windows perdeu a pasta System32. Vários programas podem falhar por isso, e vale consertar.' 'Yellow' }
$abertos = @(Get-Process BandoLargo)
foreach ($p in $abertos) {
    $soma = (Get-FileHash $p.Path).Hash
    Diz "BandoLargo aberto: $(SemNome $p.Path)  (arquivo $("$soma".Substring(0, 12)))"
}
if (-not $abertos) { Diz 'BandoLargo: não está aberto. Abra-o antes de testar, para conferir o firewall dele.' }

# ---------- 2
Titulo '2. Firewall e antivírus'
$politica = New-Object -ComObject HNetCfg.FwPolicy2
$perfis = $politica.CurrentProfileTypes
$nomes = @{ 1 = 'domínio'; 2 = 'rede particular'; 4 = 'rede pública' }
$barra = $false
foreach ($k in 1, 2, 4) {
    if ($perfis -band $k) {
        $ligado = $politica.FirewallEnabled($k); $tudo = $politica.BlockAllInboundTraffic($k)
        Diz "Perfil em uso: $($nomes[$k]); firewall ligado: $ligado; bloqueia tudo o que chega: $tudo"
        if ($ligado -and $tudo) { $barra = $true }
    }
}
if ($barra) { Conclui 'O firewall do Windows está bloqueando tudo o que chega, mesmo o que foi permitido.' 'Red' }
$regras = @($politica.Rules | Where-Object { $_.ApplicationName -like '*\bandolargo.exe' -and $_.Direction -eq 1 -and $_.Enabled })
foreach ($r in $regras) {
    $acao = if ($r.Action -eq 1) { 'permite' } else { 'BLOQUEIA' }
    $rede = @(foreach ($k in 1, 2, 4) { if ($r.Profiles -band $k) { $nomes[$k] } }) -join ', '
    $prot = switch ($r.Protocol) { 17 { 'UDP' } 6 { 'TCP' } 256 { 'tudo' } default { $r.Protocol } }
    Diz "Regra: $acao $prot em $rede para $(SemNome $r.ApplicationName)"
}
foreach ($p in $abertos) {
    $dele = @($regras | Where-Object { $_.ApplicationName -eq $p.Path -and ($_.Profiles -band $perfis) -and $_.Protocol -in 17, 256 })
    if ($dele | Where-Object { $_.Action -ne 1 }) { Conclui 'Há uma regra do firewall que BLOQUEIA o BandoLargo aberto. Ela vale mais que a que permite.' 'Red' }
    elseif ($dele) { Conclui 'O firewall do Windows permite o BandoLargo aberto.' 'Green' }
    else { Conclui 'O firewall do Windows não tem regra para o BandoLargo aberto, nesta pasta. Costuma funcionar, mas permitir ajuda.' 'Yellow' }
}
foreach ($classe in 'AntiVirusProduct', 'FirewallProduct') {
    foreach ($a in Get-CimInstance -Namespace root/SecurityCenter2 -ClassName $classe) {
        Diz "${classe}: $($a.displayName)"
        if ($classe -eq 'FirewallProduct') { Conclui "O firewall de $($a.displayName) também decide o que passa. Se nada mais resolver, permita o BandoLargo nele." 'Yellow' }
    }
}

# ---------- 3
Titulo '3. Placas de rede'
$suspeitas = 'TAP|TUN|WireGuard|VPN|Radmin|Hamachi|ZeroTier|Tailscale|ExitLag|NoPing|GearUP|WARP|Cloudflare|NordLynx|OpenVPN'
$rota = Get-NetRoute -DestinationPrefix '0.0.0.0/0' | Sort-Object { $_.RouteMetric + $_.InterfaceMetric } | Select-Object -First 1
$locais = @()
foreach ($placa in Get-NetAdapter | Where-Object Status -eq 'Up') {
    $ips = @(Get-NetIPAddress -InterfaceIndex $placa.ifIndex -AddressFamily IPv4 | ForEach-Object IPAddress)
    $marca = if ($placa.ifIndex -eq $rota.ifIndex) { ' [principal]' } else { '' }
    Diz "$($placa.InterfaceDescription)$marca - $(@($ips | ForEach-Object { "$(Esconde $_) $(Tipo $_)" }) -join '; ') - $($placa.LinkSpeed)"
    foreach ($ip in $ips) { if ((Tipo $ip) -ne 'sem rede') { $locais += ,@($ip, $placa.InterfaceDescription, [bool]$marca) } }
    if ("$($placa.InterfaceDescription) $($placa.Name)" -match $suspeitas) {
        $grau = if ($marca) { 'Toda a internet está passando por ela. Desligue e teste de novo.' } else { 'Se a chamada falhar, desligue e teste de novo.' }
        Conclui "Há uma VPN ou acelerador ligado: $($placa.InterfaceDescription). $grau" 'Yellow'
    }
}
$mexem = 'ExitLag|NoPing|GearUP|WTFast|Mudfish|warp-svc|Radmin|hamachi|openvpn|wireguard|nordvpn|protonvpn|surfshark'
$abertosQueMexem = @(Get-Process | ForEach-Object { if ($_.Name -match $mexem) { $matches[0] } } | Select-Object -Unique)
if ($abertosQueMexem) { Conclui "Programa que mexe na rede aberto: $($abertosQueMexem -join ', '). Se a chamada falhar, feche e teste de novo." 'Yellow' }

# ---------- 4
Titulo '4. Caminho até a operadora'
$saltos = @(& "$([Environment]::SystemDirectory)\tracert.exe" -d -w 500 -h 5 1.1.1.1 | ForEach-Object { if ($_ -match '^\s*\d+\s.*?(\d+\.\d+\.\d+\.\d+)\s*$') { $matches[1] } elseif ($_ -match '^\s*\d+\s+\*') { '*' } })
$n = 0
foreach ($s in $saltos) { $n++; if ($s -eq '*') { Diz "Salto ${n}: não responde" } else { Diz "Salto ${n}: $(Esconde $s) ($(Tipo $s))" } }
# Só conta o que vem antes do primeiro endereço público: depois dele já é a rede da operadora.
$antes = @(); foreach ($s in $saltos) { if ($s -ne '*' -and (Tipo $s) -eq 'público') { break }; $antes += $s }
$cgnat = @($antes | Where-Object { (Tipo $_) -eq 'da operadora (CGNAT)' }).Count -gt 0
$privados = @($antes | Where-Object { (Tipo $_) -eq 'de rede local' }).Count
if ($cgnat) { Conclui 'A operadora usa CGNAT: várias casas dividem o mesmo endereço.' 'Yellow' }
elseif ($privados -ge 2) { Conclui 'Há dois roteadores em sequência, ou a operadora usa CGNAT.' 'Yellow' }

# ---------- 5
Titulo '5. Como a internet vê este computador (NAT)'
$principal = NovoUdp
$minhaPorta = $principal.Client.LocalEndPoint.Port
$vistos = @()
foreach ($volta in 1, 2) {
    foreach ($s in $servidores) {
        $alvo = Endereco $s[1] $s[2]
        $v = if ($alvo) { Visto $principal $alvo }
        if ($v) { $vistos += $v; Diz "$($s[0]): visto como $(Esconde $v.Address) porta $($v.Port) (daqui saiu da $minhaPorta)" }
        else { Diz "$($s[0]): não respondeu" 'Yellow' }
    }
    if ($volta -eq 1) { Start-Sleep -Seconds 2 }
}
$portas = @($vistos | ForEach-Object Port | Select-Object -Unique); $enderecos = @($vistos | ForEach-Object { "$($_.Address)" } | Select-Object -Unique)
if (-not $vistos) { Conclui 'NAT: BLOQUEADO. Nenhuma resposta em UDP. A rede, o antivírus ou uma VPN está barrando chamadas.' 'Red' }
elseif ($enderecos.Count -gt 1) { Conclui 'NAT: RESTRITO. A operadora troca até o endereço conforme o destino.' 'Red' }
elseif ($portas.Count -gt 1) { Conclui 'NAT: RESTRITO. A porta muda conforme o destino. Precisa que o outro lado não seja assim também.' 'Yellow' }
elseif ($vistos.Count -lt 3) { Conclui 'NAT: inconclusivo. Só parte dos servidores respondeu.' 'Yellow' }
else { Conclui 'NAT: MODERADO. A porta foi a mesma para todos, o que costuma bastar.' 'Green' }
foreach ($l in $locais | Where-Object { -not $_[2] }) {
    $udp = NovoUdp $l[0]
    if ($udp) { $v = Visto $udp (Endereco 'stun.cloudflare.com' 3478); $udp.Close() }
    if ($v) { Diz "Também dá para sair por: $($l[1])" }
}

# ---------- 6
Titulo '6. IPv6'
$v6 = Get-NetIPAddress -AddressFamily IPv6 | Where-Object { $_.IPAddress -match '^[23]' -and $_.AddressState -eq 'Preferred' } | Select-Object -First 1
if (-not $v6) { Diz 'Não há endereço IPv6 da internet. Não é um problema.' }
else {
    $udp = NovoUdp '::'; $alvo = Endereco 'stun.cloudflare.com' 3478 'InterNetworkV6'
    $v = if ($alvo) { Visto $udp $alvo }; $udp.Close()
    if ($v) { Conclui 'IPv6: funciona. Se o outro também tiver, a ligação fica bem mais fácil.' 'Green' }
    else { Conclui 'IPv6: há endereço, mas ele não chega à internet.' 'Yellow' }
}

# ---------- 7
Titulo '7. Servidores do BandoLargo'
[Net.ServicePointManager]::SecurityProtocol = 'Tls12'
foreach ($h in 'bandolargo-servidor.gmaier.com.br', 'bandolargo-reserva.gmaier.com.br') {
    $r = try { (Invoke-WebRequest "https://$h/" -UseBasicParsing -TimeoutSec 8).Content } catch { $_.Exception.Message }
    if ("$r" -like 'Ponto de encontro*') { Diz "${h}: responde" 'Green' } else { Conclui "$h não respondeu: $r" 'Red' }
}
$grupo = if ($auto) { '' } else { Read-Host "`nEndereço do servidor do grupo, se houver (Enter pula)" }
if ($grupo) {
    $parte = $grupo.Trim() -split ':'; $porta = if ($parte[1]) { [int]$parte[1] } else { 47800 }
    $tcp = New-Object Net.Sockets.TcpClient
    if ($tcp.ConnectAsync($parte[0], $porta).Wait(5000) -and $tcp.Connected) { Conclui "Servidor do grupo: responde na porta $porta." 'Green' }
    else { Conclui "Servidor do grupo: não respondeu na porta $porta (TCP)." 'Red' }
    $tcp.Close()
}

# ---------- 8
Titulo '8. Qualidade'
$ping = New-Object Net.NetworkInformation.Ping
$tempos = @(foreach ($i in 1..20) { $r = $ping.Send('1.1.1.1', 1000); if ($r.Status -eq 'Success') { $r.RoundtripTime }; Start-Sleep -Milliseconds 50 })
$m = $tempos | Measure-Object -Average -Maximum
Diz ("Ping: média {0:N0} ms, pior {1:N0} ms, perda {2}%" -f $m.Average, $m.Maximum, (100 - 5 * $tempos.Count))
if ($m.Average -gt 80) { Conclui ("O ping está alto: {0:N0} ms até a Cloudflare, quando o comum é menos de 40." -f $m.Average) 'Yellow' }
if ($tempos.Count -lt 19) { Conclui 'Há perda de pacotes nesta internet. A voz pode falhar.' 'Yellow' }

# ---------- 9
Titulo '9. Teste em dupla'
function Codigo([Net.IPEndPoint]$e) {
    $b = $e.Address.GetAddressBytes() + [byte]($e.Port -shr 8) + [byte]($e.Port -band 255)
    (($b | ForEach-Object { '{0:X2}' -f $_ }) -join '') -replace '(.{4})(.{4})(.{4})', '$1-$2-$3'
}
function LeCodigo([string]$c) {
    $c = $c -replace '[^0-9A-Fa-f]', ''
    if ($c.Length -ne 12) { return }
    $b = [byte[]](0..5 | ForEach-Object { [Convert]::ToByte($c.Substring(2 * $_, 2), 16) })
    New-Object Net.IPEndPoint((New-Object Net.IPAddress(,[byte[]]$b[0..3])), ($b[4] * 256 + $b[5]))
}
# Lê o que a pessoa digita sem deixar o roteador fechar a porta.
function Digita([string]$frase, $udp, $servidor) {
    Write-Host $frase -NoNewline; $texto = ''; $ultima = Get-Date
    while ($true) {
        while ([Console]::KeyAvailable) {
            $k = [Console]::ReadKey($true)
            if ($k.Key -eq 'Enter') { Write-Host ''; return $texto }
            if ($k.Key -eq 'Backspace') { if ($texto) { $texto = $texto.Substring(0, $texto.Length - 1); Write-Host "`b `b" -NoNewline } }
            elseif ($k.KeyChar -ge ' ') { $texto += $k.KeyChar; Write-Host $k.KeyChar -NoNewline }
        }
        if (((Get-Date) - $ultima).TotalSeconds -gt 8) { $ultima = Get-Date; $p = Pergunta; $null = $udp.Send($p, $p.Length, $servidor) }
        Start-Sleep -Milliseconds 20
    }
}
$outro = $null
if ($env:BANDO_DUPLA) {
    $principal.Close(); $principal = NovoUdp '127.0.0.1' ([int]$env:BANDO_PORTA)
    $a = $env:BANDO_DUPLA -split ':'; $outro = New-Object Net.IPEndPoint([Net.IPAddress]::Parse($a[0]), [int]$a[1])
} elseif (-not $auto -and $vistos) {
    Write-Host 'Prova se dois computadores se alcançam. Seu amigo precisa abrir este mesmo arquivo e chegar até aqui.'
    Write-Host 'O código abaixo leva o seu endereço de internet: mande só a ele. Ele não vai para o log.' -ForegroundColor Yellow
    $alvo = Endereco 'stun.cloudflare.com' 3478
    $eu = Visto $principal $alvo
    Write-Host "`n   Seu código:  $(Codigo $eu)`n" -ForegroundColor Cyan
    $c = Digita 'Código do amigo (Enter pula): ' $principal $alvo
    $outro = LeCodigo $c
    if ($c -and -not $outro) { Diz 'O código não está completo.' 'Red' }
    if ($outro) { $null = Digita 'Quando os dois tiverem digitado, apertem Enter juntos.' $principal $alvo }
}
if (-not $outro) { Diz 'Não foi feito.' }
else {
    if ($eu -and "$($eu.Address)" -eq "$($outro.Address)") { Conclui 'Os dois saem pelo mesmo endereço de internet: a mesma casa, ou a mesma CGNAT.' 'Yellow' }
    $marca = 'bando-teste:'; $ouvi = $false; $meOuve = $false; $primeiro = $null
    function Ouve($udp) {
        while ($udp.Available -gt 0) {
            $de = New-Object Net.IPEndPoint([Net.IPAddress]::Any, 0)
            $t = [Text.Encoding]::ASCII.GetString($udp.Receive([ref]$de))
            if ($t.StartsWith($marca)) { return @($de, $t.EndsWith('1')) }
        }
    }
    function Bate($udp, $alvo, $flag) { $b = [Text.Encoding]::ASCII.GetBytes("$marca$([int]$flag)"); $null = $udp.Send($b, $b.Length, $alvo) }
    Diz 'Procurando o amigo pelo caminho comum, por até 25 segundos...'
    $inicio = Get-Date; $fim = $inicio.AddSeconds($(if ($auto) { 6 } else { 25 })); $com = $principal
    while ((Get-Date) -lt $fim) {
        Bate $com $outro $ouvi; Start-Sleep -Milliseconds 100
        $r = Ouve $com
        if ($r) {
            if (-not $ouvi) { $ouvi = $true; $primeiro = ((Get-Date) - $inicio).TotalSeconds; if ($r[0].Port -ne $outro.Port) { Diz "O amigo chegou pela porta $($r[0].Port), e não pela $($outro.Port) do código: a rede dele troca a porta." 'Yellow'; $outro = $r[0] } }
            if ($r[1] -and -not $meOuve) { $meOuve = $true; $fim = (Get-Date).AddSeconds(3) }
        }
    }
    if ($ouvi -and $meOuve) { Conclui ("EM DUPLA: FUNCIONA. Os dois se alcançaram em {0:N1} s. Se a chamada falha mesmo assim, o problema está no programa ou no firewall dele." -f $primeiro) 'Green' }
    elseif ($ouvi) { Conclui 'EM DUPLA: só um sentido. Eu recebo do amigo, mas ele não me recebe. Vejam o firewall e o antivírus dele.' 'Yellow' }
    else {
        Diz 'Nada chegou. Procurando por outras portas, por até 40 segundos...' 'Yellow'
        $furos = @(foreach ($i in 1..256) { $u = NovoUdp $(if ($env:BANDO_DUPLA) { '127.0.0.1' } else { '0.0.0.0' }); if ($u) { $u } })
        $sorte = New-Object Random; $inicio = Get-Date; $fim = $inicio.AddSeconds(40); $ultima = [datetime]::MinValue; $tentadas = 0; $achou = $null
        while ((Get-Date) -lt $fim) {
            if (((Get-Date) - $ultima).TotalSeconds -gt 3) { $ultima = Get-Date; foreach ($u in $furos) { Bate $u $outro $false } }
            if ($tentadas -lt 3000) { foreach ($i in 1..12) { $tentadas++; Bate $principal (New-Object Net.IPEndPoint($outro.Address, $sorte.Next(1024, 65536))) $false } }
            foreach ($u in @($principal) + $furos) {
                $r = Ouve $u
                if ($r) {
                    foreach ($i in 1..3) { Bate $u $r[0] $true }
                    if (-not $achou) { $achou = $r[0]; $primeiro = ((Get-Date) - $inicio).TotalSeconds; $fim = (Get-Date).AddSeconds(8) }
                    if ($r[1]) { $meOuve = $true }
                }
            }
            Start-Sleep -Milliseconds 60
        }
        $furos | ForEach-Object { $_.Close() }
        if ($achou) { Conclui ("EM DUPLA: FUNCIONA por outra porta, em {0:N0} s ({1} para {2}). Uma das redes troca a porta. Precisa da versão nova do programa dos dois lados." -f $primeiro, $outro.Port, $achou.Port) 'Green' }
        else { Conclui 'EM DUPLA: NÃO FUNCIONA direto, nem por outras portas. Conversem por um servidor de grupo, que liga os dois mesmo assim.' 'Red' }
    }
}
$principal.Close()

Titulo '10. O que o programa registrou'
$registros = @("$env:APPDATA\BandoLargo\Data\conexao.log") + @($abertos | ForEach-Object { Join-Path (Split-Path $_.Path) 'Data\conexao.log' }) | Where-Object { Test-Path $_ } | Select-Object -Unique
if (-not $registros) { Diz 'Nada ainda. Só a partir da 0.13.1, e depois de tentar uma chamada.' }
foreach ($r in $registros) { Diz (SemNome $r); foreach ($l in Get-Content $r -Encoding UTF8 -Tail 150) { $log.Add("   $l") } }

Titulo 'RESUMO'
foreach ($r in $resumo) { Diz "- $r" 'Cyan' }
$pasta = Split-Path $env:BANDO_ARQUIVO
$nome = "conexao-$(Get-Date -Format 'yyyy-MM-dd-HHmmss')-$PID.txt"
$destino = Join-Path $pasta $nome
try { [IO.File]::WriteAllLines($destino, $log, (New-Object Text.UTF8Encoding($true))) }
catch { $destino = Join-Path ([Environment]::GetFolderPath('Desktop')) $nome; [IO.File]::WriteAllLines($destino, $log, (New-Object Text.UTF8Encoding($true))) }
Write-Host "`nLog gravado em $destino" -ForegroundColor Magenta
Write-Host 'Mande esse arquivo para quem for ajudar.'
