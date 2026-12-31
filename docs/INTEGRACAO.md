# Contrato com a família VIce

O que o VIceStation precisa saber para instalar e acompanhar o VIceTubeRadio. O VIceTubeRadio também funciona sozinho.

## Pacote

`VIceTubeRadio.zip`, na release mais recente, com `VIceTubeRadio.asi` e `VIceTubeRadio.exe`. Os dois vão para a pasta de mods do port, em geral `mods`. As somas SHA-256 estão em `SHA256SUMS.txt`.

- O `.asi` pode se atualizar sozinho. Quem controlar a versão por fora deve pôr `auto_update = off` no `VIceTubeRadio.toml`.
- Para desligar, mude a extensão do `.asi`, por exemplo para `.asi.off`.
- `vi_radio.asi` (GTA VI Spotify Radio) não pode estar ligado junto.

## Arquivos

| Onde | Arquivo | Quem escreve |
|---|---|---|
| ao lado do `.asi` | `VIceTubeRadio.toml` | o jogador ou o VIceStation |
| ao lado do `.asi` | `VIceTubeRadio.log` | o mod |
| ao lado do `.asi` | `VIceTubeRadio_volume.txt`, `VIceTubeRadio_devices.txt` | o mod; não apagar: guardam o volume a devolver |
| `%LOCALAPPDATA%\VIceTubeRadio` | `settings.ini` | o app |
| `%LOCALAPPDATA%\VIceTubeRadio` | `WebView2\` | o app; contém o login do YouTube: não copiar, não anexar |

## Log

Ao ficar pronto, o mod escreve no `VIceTubeRadio.log` uma linha que contém:

```
[VIceTubeRadio] v0.4.0 ready
```

## App

- `VIceTubeRadio.exe`: abre a janela, ou mostra a que já está aberta.
- `VIceTubeRadio.exe --game <pid>`: abre escondido e fecha quando esse processo terminar. É como o mod o abre.
- `VIceTubeRadio.exe icon <imagem> [saída]`: gera o `icon_rgba.bin`.

Atalho global: `Ctrl+Shift+Y`, que abre e fecha o painel. Com a roda do rádio segurada na estação (direcional para a esquerda, no carro), o painel abre sozinho. Ao soltar o direcional, a roda continua aberta e o painel recebe todos os botões até o `B` fechar; os gatilhos e o analógico esquerdo continuam no jogo. Para isso o mod filtra `IGameInputReading::GetGamepadState`, encadeado com quem já estiver lá. `hold_wheel = false` no `VIceTubeRadio.toml` desliga. O login também é feito ali, com um QR code: não é preciso abrir o `.exe` antes. O VIceMenu usa F4 (F2 no VIctory Bogdy) e `RB + ↓`, sem conflito.
