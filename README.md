# Baixa Mídia

[![CI](https://img.shields.io/github/actions/workflow/status/pefalne/baixa-midia/ci.yml?branch=main&label=CI)](https://github.com/pefalne/baixa-midia/actions/workflows/ci.yml) [![CodeQL](https://img.shields.io/github/actions/workflow/status/pefalne/baixa-midia/codeql.yml?branch=main&label=CodeQL)](https://github.com/pefalne/baixa-midia/actions/workflows/codeql.yml)

**No ar:** https://baixa-midia.onrender.com (Render free: a primeira abertura depois de um tempo parado pode levar uns 50 s).

App web self-hosted para baixar vídeo em **MP4** ou extrair o áudio em **MP3** a partir de um link. Roda no seu computador ou num servidor com Docker. Por baixo usa o [yt-dlp](https://github.com/yt-dlp/yt-dlp) e o [ffmpeg](https://ffmpeg.org/); o servidor é escrito em Rust (Axum + Tokio).

- Vídeo MP4 em 360p, 720p, 1080p ou na melhor qualidade disponível.
- Áudio MP3 em 128, 192 ou 320 kbps.
- Prévia com título, duração e miniatura antes de baixar.
- Barra de progresso em tempo real, fila com limite de downloads simultâneos.
- Limites de tamanho e duração, e limpeza automática dos arquivos.
- Proteção contra SSRF: só aceita `http`/`https` e bloqueia localhost e IPs de rede interna.
- Interface em uma página só, sem framework, embutida no binário.

## Aviso legal

Use o Baixa Mídia **apenas para conteúdo que você tem direito de baixar**: material seu, em domínio público ou com licença livre (Creative Commons, por exemplo). Respeite os termos de uso de cada site. O projeto **não contorna DRM** nem qualquer outra proteção contra cópia, e não deve ser usado para violar direitos autorais. A responsabilidade pelo uso é de quem roda o servidor.

## Por que não roda na Vercel (nem em outro serverless)

Funções serverless (Vercel, Netlify Functions, Cloudflare Workers) foram feitas para respostas rápidas. Este app precisa de:

- **Processo longo:** um download com conversão pode levar minutos. Funções serverless são cortadas em segundos.
- **Binários nativos:** yt-dlp (Python) e ffmpeg precisam estar instalados no sistema.
- **Disco e banda:** o arquivo é gravado em disco, convertido e depois enviado. Isso passa dos limites de tamanho de resposta e de armazenamento dessas plataformas.
- **Estado entre requisições:** a fila e o progresso ficam na memória do servidor.

Por isso o app é distribuído como um servidor comum em contêiner Docker.

## Como rodar

### Com Docker (recomendado)

Precisa só do Docker.

```bash
cp .env.example .env        # opcional: ajuste os limites
docker compose up -d --build
```

Abra <http://localhost:8080>. Para parar: `docker compose down`.

Por padrão o `docker-compose.yml` publica a porta só em `127.0.0.1`, ou seja, apenas na sua máquina. Para usar em outros aparelhos da rede, troque a linha de `ports` para `"8080:8080"`.

### Sem Docker

Precisa de Rust 1.85+, `yt-dlp` e `ffmpeg` no PATH.

```bash
# macOS
brew install yt-dlp ffmpeg
# Debian/Ubuntu
sudo apt install ffmpeg python3 && pipx install yt-dlp

cargo run --release
```

Abra <http://localhost:8080>.

## Publicar de graça (Render, plano free)

Para quem quer uma URL pública sem pagar nada, o repositório traz um `render.yaml` para o plano **free** do [Render](https://render.com), que roda contêineres Docker como serviço web.

1. Faça um fork ou envie o projeto para o seu GitHub.
2. No Render: **New > Blueprint** e escolha o repositório. O Render lê o `render.yaml`, constrói o `Dockerfile` e publica em `https://baixa-midia-xxxx.onrender.com`.
3. Não precisa configurar nada: os limites já vêm no blueprint.

Limitações do plano free (e por que os limites lá são menores):

| Limitação do free | Configuração no `render.yaml` |
|---|---|
| ~512 MB de RAM e CPU fracionada | `MAX_SIMULTANEOS=1`, `MAX_FILA=5` |
| Disco efêmero (apagado a cada reinício ou deploy) | `LIMPEZA_MINUTOS=10`, arquivos em `/tmp/downloads` |
| Banda mensal limitada | `TAMANHO_MAXIMO_MB=100`, `DURACAO_MAXIMA_SEG=900` (15 min) |
| Dorme após 15 min sem acesso | o primeiro acesso depois disso leva cerca de 1 minuto |

Outros pontos: alguns sites bloqueiam IPs de data center, então um link que funciona em casa pode falhar no Render. E uma URL pública pode ser usada por qualquer pessoa; mantenha `PERMITIR_REDE_PRIVADA=false`.

Para uso pessoal, rodar localmente (Docker ou `cargo run`) continua sendo o melhor caminho: sem limites apertados, sem espera para acordar e sem expor o serviço na internet.

## Variáveis de ambiente

Todas são opcionais. Veja `.env.example`.

| Variável | Padrão | O que faz |
|---|---|---|
| `HOST` | `0.0.0.0` | Endereço em que o servidor escuta. |
| `PORTA` | `8080` | Porta HTTP. Se não existir, usa `PORT` (Render, Railway etc.). |
| `PASTA_DOWNLOADS` | `downloads` | Pasta dos arquivos temporários. |
| `YTDLP_BIN` | `yt-dlp` | Caminho do executável do yt-dlp. |
| `MAX_SIMULTANEOS` | `2` | Downloads rodando ao mesmo tempo. Os demais esperam na fila. |
| `MAX_FILA` | `20` | Tarefas ativas (fila + rodando). Acima disso a API responde 429. |
| `TAMANHO_MAXIMO_MB` | `500` | Tamanho máximo do arquivo (`--max-filesize`). |
| `DURACAO_MAXIMA_SEG` | `3600` | Duração máxima da mídia (`--match-filter`). |
| `LIMPEZA_MINUTOS` | `30` | Tempo até o arquivo pronto ser apagado. |
| `TEMPO_LIMITE_SEG` | `1800` | Tempo máximo de um download antes de ser cancelado. |
| `PERMITIR_REDE_PRIVADA` | `false` | Libera links de localhost e rede interna. Só para uso pessoal. |
| `RUST_LOG` | `baixa_midia=info` | Nível de log. `baixa_midia=debug` mostra a saída do yt-dlp. |

## API

| Método e rota | Descrição |
|---|---|
| `GET /api/info?url=...` | Título, duração, miniatura, autor e site (via `yt-dlp -J`). |
| `POST /api/tarefas` | Cria um download. Corpo: `{"url": "...", "formato": "mp4", "qualidade": "720"}`. Responde `202` com o `id`. |
| `GET /api/tarefas/{id}` | Status (`na_fila`, `baixando`, `processando`, `concluida`, `erro`), percentual, bytes, velocidade, tempo restante. |
| `GET /api/tarefas/{id}/arquivo` | Baixa o arquivo pronto. |
| `GET /api/config` | Limites configurados (usado pela interface). |
| `GET /api/saude` | Verificação de saúde. |

Qualidades aceitas: `mp4` com `360`, `720`, `1080` ou `melhor`; `mp3` com `128`, `192` ou `320`.

Exemplo com curl:

```bash
curl -s -X POST localhost:8080/api/tarefas \
  -H 'Content-Type: application/json' \
  -d '{"url":"https://archive.org/details/...","formato":"mp3","qualidade":"192"}'
# {"id":"8b1c...","url_status":"/api/tarefas/8b1c..."}

curl -s localhost:8080/api/tarefas/8b1c...
curl -OJ localhost:8080/api/tarefas/8b1c.../arquivo
```

## Arquitetura

```
src/
  main.rs       rotas Axum, /api/info, envio do arquivo, interface embutida
  tarefas.rs    fila (semáforo), execução do yt-dlp, progresso, limpeza
  ytdlp.rs      formatos, montagem dos argumentos e leitura do progresso
  validacao.rs  validação de URL e bloqueio de IPs internos (SSRF)
  config.rs     variáveis de ambiente
static/         index.html, estilo.css, app.js, icone.svg (embutidos com include_str!)
```

Fluxo de um download:

1. `POST /api/tarefas` valida a URL (esquema, credenciais, host, IP e DNS resolvido) e o formato.
2. A tarefa entra na fila. Um semáforo do Tokio limita quantas rodam juntas.
3. O yt-dlp é chamado com `tokio::process::Command` e os argumentos em vetor. Nada passa por shell e a URL vai depois de `--`.
4. Com `--newline --progress-template`, cada linha de progresso chega com os bytes baixados e o total; o servidor calcula o percentual. Linhas do `[Merger]` e do `[ExtractAudio]` marcam a etapa do ffmpeg.
5. Ao terminar, o arquivo fica disponível em `/api/tarefas/{id}/arquivo` até a limpeza automática (verificada a cada minuto).

Sobre SSRF: a validação cobre a URL informada e os IPs que o DNS devolve naquele momento. O yt-dlp ainda pode seguir redirecionamentos do site de destino. Se for expor o serviço para terceiros, rode o contêiner numa rede sem acesso à sua rede interna.

## Testes

```bash
cargo test                      # validação de URL, argumentos do yt-dlp, parse do progresso
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## Licença

[MIT](LICENSE) © Pedro Alves
