//! Baixa Mídia — servidor HTTP (Axum) que baixa vídeo em MP4 ou áudio em MP3
//! usando o yt-dlp e o ffmpeg instalados na máquina.

mod config;
mod tarefas;
mod validacao;
mod ytdlp;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::process::Stdio;
use std::time::Duration;
use tarefas::{ErroFila, Estado, EstadoCompartilhado, Status};
use tokio::process::Command;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

const INDEX_HTML: &str = include_str!("../static/index.html");
const ESTILO_CSS: &str = include_str!("../static/estilo.css");
const APP_JS: &str = include_str!("../static/app.js");
const ICONE_SVG: &str = include_str!("../static/icone.svg");

/// Erro padrão da API: `{ "erro": "mensagem" }`.
struct ErroApi(StatusCode, String);

impl IntoResponse for ErroApi {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "erro": self.1 }))).into_response()
    }
}

type Resultado<T> = Result<T, ErroApi>;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "baixa_midia=info".into()),
        )
        .init();

    let config = config::Config::do_ambiente();
    if let Err(e) = tokio::fs::create_dir_all(&config.pasta_downloads).await {
        eprintln!(
            "Não consegui criar a pasta de downloads {}: {e}",
            config.pasta_downloads.display()
        );
        std::process::exit(1);
    }
    let endereco = format!("{}:{}", config.host, config.porta);
    let estado = Estado::novo(config);
    estado.limpar_sobras().await;

    // Limpeza automática dos arquivos expirados.
    let estado_limpeza = estado.clone();
    tokio::spawn(async move {
        let mut intervalo = tokio::time::interval(Duration::from_secs(60));
        loop {
            intervalo.tick().await;
            estado_limpeza.limpar_expiradas().await;
        }
    });

    let app = rotas(estado.clone());
    let ouvinte = match tokio::net::TcpListener::bind(&endereco).await {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Não consegui abrir {endereco}: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!(
        "Baixa Mídia rodando em http://{endereco} (até {} downloads simultâneos)",
        estado.config.max_simultaneos
    );
    axum::serve(ouvinte, app)
        .with_graceful_shutdown(sinal_de_parada())
        .await
        .expect("servidor parou com erro");
}

async fn sinal_de_parada() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let termino = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let termino = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = termino => {} }
    tracing::info!("encerrando...");
}

fn rotas(estado: EstadoCompartilhado) -> Router {
    Router::new()
        .route("/", get(pagina))
        .route("/estilo.css", get(estilo))
        .route("/app.js", get(script))
        .route("/icone.svg", get(icone))
        .route("/api/saude", get(saude))
        .route("/api/config", get(ver_config))
        .route("/api/info", get(info))
        .route("/api/tarefas", post(criar_tarefa))
        .route("/api/tarefas/{id}", get(ver_tarefa))
        .route("/api/tarefas/{id}/arquivo", get(baixar_arquivo))
        .with_state(estado)
}

fn estatico(tipo: &'static str, corpo: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, tipo),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        corpo,
    )
        .into_response()
}

async fn pagina() -> Response {
    estatico("text/html; charset=utf-8", INDEX_HTML)
}
async fn estilo() -> Response {
    estatico("text/css; charset=utf-8", ESTILO_CSS)
}
async fn script() -> Response {
    estatico("text/javascript; charset=utf-8", APP_JS)
}
async fn icone() -> Response {
    estatico("image/svg+xml", ICONE_SVG)
}

async fn saude() -> Json<serde_json::Value> {
    Json(json!({ "ok": true, "versao": env!("CARGO_PKG_VERSION") }))
}

async fn ver_config(State(e): State<EstadoCompartilhado>) -> Json<serde_json::Value> {
    let c = &e.config;
    Json(json!({
        "tamanho_maximo_mb": c.tamanho_maximo_mb,
        "duracao_maxima_seg": c.duracao_maxima_seg,
        "limpeza_minutos": c.limpeza_minutos,
        "max_simultaneos": c.max_simultaneos,
    }))
}

#[derive(Deserialize)]
struct ConsultaInfo {
    url: String,
}

#[derive(Serialize)]
struct Info {
    titulo: Option<String>,
    duracao: Option<f64>,
    miniatura: Option<String>,
    autor: Option<String>,
    site: Option<String>,
    url: String,
    passa_do_limite_de_duracao: bool,
}

async fn info(
    State(e): State<EstadoCompartilhado>,
    Query(q): Query<ConsultaInfo>,
) -> Resultado<Json<Info>> {
    let url = validacao::validar_url_com_dns(&q.url, e.config.permitir_rede_privada)
        .await
        .map_err(|err| ErroApi(StatusCode::BAD_REQUEST, err.to_string()))?;

    let filho = Command::new(&e.config.ytdlp_bin)
        .args(ytdlp::argumentos_info(url.as_str()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let saida = tokio::time::timeout(Duration::from_secs(60), filho)
        .await
        .map_err(|_| {
            ErroApi(
                StatusCode::GATEWAY_TIMEOUT,
                "O site demorou demais para responder.".into(),
            )
        })?
        .map_err(|err| {
            ErroApi(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Não foi possível iniciar o yt-dlp: {err}"),
            )
        })?;

    if !saida.status.success() {
        let linhas: Vec<String> = String::from_utf8_lossy(&saida.stderr)
            .lines()
            .map(str::to_string)
            .collect();
        let limites = ytdlp::Limites {
            tamanho_maximo_mb: e.config.tamanho_maximo_mb,
            duracao_maxima_seg: e.config.duracao_maxima_seg,
        };
        let msg = ytdlp::traduzir_motivo(&linhas, limites)
            .unwrap_or_else(|| "Não foi possível ler informações desse link.".into());
        return Err(ErroApi(StatusCode::UNPROCESSABLE_ENTITY, msg));
    }

    let v: serde_json::Value = serde_json::from_slice(&saida.stdout).map_err(|_| {
        ErroApi(
            StatusCode::BAD_GATEWAY,
            "Resposta inesperada do yt-dlp.".into(),
        )
    })?;
    let texto = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let duracao = v.get("duration").and_then(|d| d.as_f64());
    Ok(Json(Info {
        titulo: texto("title"),
        duracao,
        miniatura: texto("thumbnail").filter(|t| t.starts_with("http")),
        autor: texto("uploader").or_else(|| texto("channel")),
        site: texto("extractor_key"),
        url: texto("webpage_url").unwrap_or_else(|| url.to_string()),
        passa_do_limite_de_duracao: duracao.is_some_and(|d| d > e.config.duracao_maxima_seg as f64),
    }))
}

#[derive(Deserialize)]
struct PedidoTarefa {
    url: String,
    formato: String,
    qualidade: Option<String>,
}

async fn criar_tarefa(
    State(e): State<EstadoCompartilhado>,
    Json(p): Json<PedidoTarefa>,
) -> Resultado<(StatusCode, Json<serde_json::Value>)> {
    let formato = ytdlp::Formato::de_texto(&p.formato, p.qualidade.as_deref())
        .map_err(|m| ErroApi(StatusCode::BAD_REQUEST, m))?;
    let url = validacao::validar_url_com_dns(&p.url, e.config.permitir_rede_privada)
        .await
        .map_err(|err| ErroApi(StatusCode::BAD_REQUEST, err.to_string()))?;
    let id = e
        .criar(url.to_string(), formato)
        .await
        .map_err(|err| match err {
            ErroFila::Cheia => ErroApi(
                StatusCode::TOO_MANY_REQUESTS,
                "A fila está cheia. Tente de novo em alguns minutos.".into(),
            ),
            ErroFila::Pasta(io) => ErroApi(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Não consegui preparar a pasta do download: {io}"),
            ),
        })?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "id": id, "url_status": format!("/api/tarefas/{id}") })),
    ))
}

fn ler_id(texto: &str) -> Resultado<Uuid> {
    Uuid::parse_str(texto)
        .map_err(|_| ErroApi(StatusCode::BAD_REQUEST, "Identificador inválido.".into()))
}

fn nao_encontrada() -> ErroApi {
    ErroApi(
        StatusCode::NOT_FOUND,
        "Tarefa não encontrada (pode ter expirado).".into(),
    )
}

async fn ver_tarefa(
    State(e): State<EstadoCompartilhado>,
    Path(id): Path<String>,
) -> Resultado<Json<tarefas::VisaoTarefa>> {
    let id = ler_id(&id)?;
    e.visao(id).map(Json).ok_or_else(nao_encontrada)
}

async fn baixar_arquivo(
    State(e): State<EstadoCompartilhado>,
    Path(id): Path<String>,
) -> Resultado<Response> {
    let id = ler_id(&id)?;
    let t = e.obter(id).ok_or_else(nao_encontrada)?;
    if t.status != Status::Concluida {
        return Err(ErroApi(
            StatusCode::CONFLICT,
            "O arquivo ainda não está pronto.".into(),
        ));
    }
    let caminho = t.arquivo.ok_or_else(nao_encontrada)?;
    let arquivo = tokio::fs::File::open(&caminho)
        .await
        .map_err(|_| nao_encontrada())?;
    let tamanho = arquivo.metadata().await.map(|m| m.len()).ok();
    let nome = caminho
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| format!("baixa-midia.{}", t.formato.extensao()));

    let mut resp = Response::new(Body::from_stream(ReaderStream::new(arquivo)));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(t.formato.tipo_mime()),
    );
    if let Some(n) = tamanho {
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(n));
    }
    if let Ok(v) = HeaderValue::from_str(&content_disposition(&nome)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(resp)
}

/// Monta o cabeçalho `Content-Disposition` com nome ASCII e versão UTF-8 (RFC 6266).
fn content_disposition(nome: &str) -> String {
    let ascii: String = nome
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut codificado = String::new();
    for b in nome.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            codificado.push(b as char);
        } else {
            codificado.push_str(&format!("%{b:02X}"));
        }
    }
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{codificado}")
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn content_disposition_seguro() {
        let v = content_disposition("Vídeo \"teste\".mp4");
        assert!(v.starts_with("attachment; filename=\"V_deo _teste_.mp4\""));
        assert!(v.contains("filename*=UTF-8''V%C3%ADdeo%20%22teste%22.mp4"));
        assert!(HeaderValue::from_str(&v).is_ok());
    }
}
