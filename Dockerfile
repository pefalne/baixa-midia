# syntax=docker/dockerfile:1

# ---------- Etapa 1: compila o binário Rust ----------
FROM rust:1-slim-trixie AS build
WORKDIR /app

# Baixa e compila as dependências primeiro (camada em cache).
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo "fn main() {}" > src/main.rs \
    && cargo build --release \
    && rm -rf src target/release/deps/baixa_midia* target/release/baixa-midia*

COPY src ./src
COPY static ./static
# touch: garante que o cargo recompile o código real, não o main vazio do cache.
RUN touch src/main.rs && cargo build --release

# ---------- Etapa 2: imagem final enxuta ----------
FROM debian:trixie-slim

# ffmpeg para juntar/converter; python3 para rodar o yt-dlp oficial (zipapp).
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg python3 ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

# yt-dlp: binário oficial da última versão publicada no GitHub.
RUN curl -fsSL https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp -o /usr/local/bin/yt-dlp \
    && chmod 0755 /usr/local/bin/yt-dlp \
    && yt-dlp --version

RUN useradd --create-home --uid 10001 baixa \
    && mkdir -p /dados/downloads \
    && chown -R baixa:baixa /dados

COPY --from=build /app/target/release/baixa-midia /usr/local/bin/baixa-midia

USER baixa
WORKDIR /dados
# A porta vem de PORTA, ou de PORT (Render define), ou 8080.
ENV HOST=0.0.0.0 \
    PASTA_DOWNLOADS=/dados/downloads \
    RUST_LOG=baixa_midia=info
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS "http://127.0.0.1:${PORTA:-${PORT:-8080}}/api/saude" || exit 1

CMD ["baixa-midia"]
