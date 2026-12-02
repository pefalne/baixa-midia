//! Fila de tarefas: cria, executa o yt-dlp, acompanha o progresso e limpa.

use crate::config::Config;
use crate::ytdlp::{self, Formato, Limites};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NaFila,
    Baixando,
    Processando,
    Concluida,
    Erro,
}

impl Status {
    pub fn terminou(self) -> bool {
        matches!(self, Status::Concluida | Status::Erro)
    }
}

#[derive(Debug, Clone)]
pub struct Tarefa {
    pub id: Uuid,
    pub url: String,
    pub formato: Formato,
    pub status: Status,
    pub percentual: f64,
    pub baixado: u64,
    pub total: Option<u64>,
    pub velocidade: Option<f64>,
    pub eta: Option<u64>,
    pub mensagem: Option<String>,
    pub arquivo: Option<PathBuf>,
    pub tamanho_arquivo: Option<u64>,
    pub criada_em: SystemTime,
    pub terminou_em: Option<Instant>,
}

/// O que a API devolve sobre uma tarefa.
#[derive(Debug, Serialize)]
pub struct VisaoTarefa {
    pub id: Uuid,
    pub url: String,
    #[serde(flatten)]
    pub formato: Formato,
    pub status: Status,
    pub percentual: f64,
    pub baixado: u64,
    pub total: Option<u64>,
    pub velocidade: Option<f64>,
    pub eta: Option<u64>,
    pub mensagem: Option<String>,
    pub nome_arquivo: Option<String>,
    pub tamanho_arquivo: Option<u64>,
    pub url_arquivo: Option<String>,
    pub posicao_fila: Option<usize>,
    pub criada_em: u64,
    pub expira_em_seg: Option<u64>,
}

pub struct Estado {
    pub config: Config,
    tarefas: Mutex<HashMap<Uuid, Tarefa>>,
    semaforo: Arc<Semaphore>,
}

pub type EstadoCompartilhado = Arc<Estado>;

#[derive(Debug)]
pub enum ErroFila {
    Cheia,
    Pasta(std::io::Error),
}

impl Estado {
    pub fn novo(config: Config) -> EstadoCompartilhado {
        let semaforo = Arc::new(Semaphore::new(config.max_simultaneos));
        Arc::new(Self {
            config,
            tarefas: Mutex::new(HashMap::new()),
            semaforo,
        })
    }

    fn limites(&self) -> Limites {
        Limites {
            tamanho_maximo_mb: self.config.tamanho_maximo_mb,
            duracao_maxima_seg: self.config.duracao_maxima_seg,
        }
    }

    fn pasta_da_tarefa(&self, id: Uuid) -> PathBuf {
        self.config.pasta_downloads.join(id.to_string())
    }

    fn alterar(&self, id: Uuid, f: impl FnOnce(&mut Tarefa)) {
        if let Some(t) = self.tarefas.lock().expect("trava envenenada").get_mut(&id) {
            f(t);
        }
    }

    pub fn obter(&self, id: Uuid) -> Option<Tarefa> {
        self.tarefas
            .lock()
            .expect("trava envenenada")
            .get(&id)
            .cloned()
    }

    pub fn visao(&self, id: Uuid) -> Option<VisaoTarefa> {
        let mapa = self.tarefas.lock().expect("trava envenenada");
        let t = mapa.get(&id)?;
        let posicao_fila = (t.status == Status::NaFila).then(|| {
            mapa.values()
                .filter(|o| o.status == Status::NaFila && o.criada_em <= t.criada_em)
                .count()
        });
        let limpeza = self.config.tempo_limpeza();
        Some(VisaoTarefa {
            id: t.id,
            url: t.url.clone(),
            formato: t.formato,
            status: t.status,
            percentual: (t.percentual * 10.0).round() / 10.0,
            baixado: t.baixado,
            total: t.total,
            velocidade: t.velocidade,
            eta: t.eta,
            mensagem: t.mensagem.clone(),
            nome_arquivo: t
                .arquivo
                .as_ref()
                .and_then(|a| a.file_name())
                .map(|n| n.to_string_lossy().into_owned()),
            tamanho_arquivo: t.tamanho_arquivo,
            url_arquivo: (t.status == Status::Concluida)
                .then(|| format!("/api/tarefas/{}/arquivo", t.id)),
            posicao_fila,
            criada_em: t
                .criada_em
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            expira_em_seg: t
                .terminou_em
                .map(|fim| limpeza.saturating_sub(fim.elapsed()).as_secs()),
        })
    }

    /// Cria a tarefa e coloca na fila. A URL já deve estar validada.
    pub async fn criar(self: &Arc<Self>, url: String, formato: Formato) -> Result<Uuid, ErroFila> {
        let id = Uuid::new_v4();
        {
            let mut mapa = self.tarefas.lock().expect("trava envenenada");
            let ativas = mapa.values().filter(|t| !t.status.terminou()).count();
            if ativas >= self.config.max_fila {
                return Err(ErroFila::Cheia);
            }
            mapa.insert(
                id,
                Tarefa {
                    id,
                    url: url.clone(),
                    formato,
                    status: Status::NaFila,
                    percentual: 0.0,
                    baixado: 0,
                    total: None,
                    velocidade: None,
                    eta: None,
                    mensagem: None,
                    arquivo: None,
                    tamanho_arquivo: None,
                    criada_em: SystemTime::now(),
                    terminou_em: None,
                },
            );
        }
        if let Err(e) = tokio::fs::create_dir_all(self.pasta_da_tarefa(id)).await {
            self.tarefas.lock().expect("trava envenenada").remove(&id);
            return Err(ErroFila::Pasta(e));
        }
        let estado = Arc::clone(self);
        tokio::spawn(async move { estado.executar(id).await });
        Ok(id)
    }

    async fn executar(self: Arc<Self>, id: Uuid) {
        let Ok(_vaga) = Arc::clone(&self.semaforo).acquire_owned().await else {
            return;
        };
        let Some(tarefa) = self.obter(id) else { return };
        self.alterar(id, |t| t.status = Status::Baixando);
        tracing::info!(%id, url = %tarefa.url, "iniciando download");

        let pasta = self.pasta_da_tarefa(id);
        let limites = self.limites();
        let resultado = tokio::time::timeout(
            Duration::from_secs(self.config.tempo_limite_seg),
            self.rodar_ytdlp(id, &tarefa.url, tarefa.formato, &pasta, limites),
        )
        .await;

        let fim = match resultado {
            Err(_) => Err("O download passou do tempo limite e foi cancelado.".to_string()),
            Ok(Err(e)) => Err(e),
            Ok(Ok(())) => encontrar_arquivo(&pasta, tarefa.formato.extensao()).await,
        };

        match fim {
            Ok((caminho, tamanho)) => {
                tracing::info!(%id, arquivo = %caminho.display(), tamanho, "download concluído");
                self.alterar(id, |t| {
                    t.status = Status::Concluida;
                    t.percentual = 100.0;
                    t.arquivo = Some(caminho);
                    t.tamanho_arquivo = Some(tamanho);
                    t.eta = None;
                    t.velocidade = None;
                    t.terminou_em = Some(Instant::now());
                });
            }
            Err(msg) => {
                tracing::warn!(%id, motivo = %msg, "download falhou");
                let _ = tokio::fs::remove_dir_all(&pasta).await;
                self.alterar(id, |t| {
                    t.status = Status::Erro;
                    t.mensagem = Some(msg);
                    t.terminou_em = Some(Instant::now());
                });
            }
        }
    }

    async fn rodar_ytdlp(
        &self,
        id: Uuid,
        url: &str,
        formato: Formato,
        pasta: &Path,
        limites: Limites,
    ) -> Result<(), String> {
        let args = ytdlp::montar_argumentos(url, formato, pasta, limites);
        let mut filho = Command::new(&self.config.ytdlp_bin)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                format!(
                    "Não foi possível iniciar o yt-dlp ({}): {e}",
                    self.config.ytdlp_bin
                )
            })?;

        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        if let Some(out) = filho.stdout.take() {
            ler_linhas(out, tx.clone());
        }
        if let Some(err) = filho.stderr.take() {
            ler_linhas(err, tx.clone());
        }
        drop(tx);

        // Guarda as últimas linhas para explicar um eventual erro.
        let mut ultimas: Vec<String> = Vec::new();
        while let Some(linha) = rx.recv().await {
            if let Some(p) = ytdlp::parse_linha_progresso(&linha) {
                self.alterar(id, |t| {
                    if t.status == Status::Processando {
                        return;
                    }
                    if let Some(pc) = p.percentual {
                        t.percentual = pc;
                    }
                    t.baixado = p.baixado;
                    t.total = p.total;
                    t.velocidade = p.velocidade;
                    t.eta = p.eta;
                });
            } else if ytdlp::linha_indica_processamento(&linha) {
                self.alterar(id, |t| {
                    t.status = Status::Processando;
                    t.eta = None;
                    t.velocidade = None;
                });
            } else if !linha.trim().is_empty() {
                tracing::debug!(%id, "{linha}");
                ultimas.push(linha);
                if ultimas.len() > 40 {
                    ultimas.remove(0);
                }
            }
        }

        let status = filho
            .wait()
            .await
            .map_err(|e| format!("Falha ao aguardar o yt-dlp: {e}"))?;
        let motivo = ytdlp::traduzir_motivo(&ultimas, limites);
        if status.success() {
            // O yt-dlp sai com sucesso quando pula a mídia por limite; o motivo fica no log.
            match motivo {
                Some(m) if !arquivo_existe(pasta, formato.extensao()).await => Err(m),
                _ => Ok(()),
            }
        } else {
            Err(motivo.unwrap_or_else(|| {
                format!("O yt-dlp terminou com erro (código {:?}).", status.code())
            }))
        }
    }

    /// Remove tarefas terminadas há mais tempo que o configurado.
    pub async fn limpar_expiradas(&self) -> usize {
        let limite = self.config.tempo_limpeza();
        let expiradas: Vec<Uuid> = {
            let mapa = self.tarefas.lock().expect("trava envenenada");
            mapa.values()
                .filter(|t| t.terminou_em.is_some_and(|f| f.elapsed() >= limite))
                .map(|t| t.id)
                .collect()
        };
        for id in &expiradas {
            let _ = tokio::fs::remove_dir_all(self.pasta_da_tarefa(*id)).await;
            self.tarefas.lock().expect("trava envenenada").remove(id);
        }
        if !expiradas.is_empty() {
            tracing::info!(quantidade = expiradas.len(), "tarefas expiradas removidas");
        }
        expiradas.len()
    }

    /// Apaga sobras de execuções anteriores (pastas de tarefas que não existem mais).
    pub async fn limpar_sobras(&self) {
        let Ok(mut dir) = tokio::fs::read_dir(&self.config.pasta_downloads).await else {
            return;
        };
        while let Ok(Some(entrada)) = dir.next_entry().await {
            let nome = entrada.file_name();
            let e_tarefa = nome
                .to_str()
                .and_then(|n| Uuid::parse_str(n).ok())
                .is_some();
            if e_tarefa {
                let _ = tokio::fs::remove_dir_all(entrada.path()).await;
            }
        }
    }
}

fn ler_linhas<R: AsyncRead + Unpin + Send + 'static>(fonte: R, tx: mpsc::UnboundedSender<String>) {
    tokio::spawn(async move {
        let mut linhas = BufReader::new(fonte).lines();
        while let Ok(Some(l)) = linhas.next_line().await {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
}

async fn arquivo_existe(pasta: &Path, ext: &str) -> bool {
    encontrar_arquivo(pasta, ext).await.is_ok()
}

/// Procura o arquivo final (com a extensão esperada) dentro da pasta da tarefa.
async fn encontrar_arquivo(pasta: &Path, ext: &str) -> Result<(PathBuf, u64), String> {
    let mut dir = tokio::fs::read_dir(pasta)
        .await
        .map_err(|e| format!("Pasta da tarefa sumiu: {e}"))?;
    let mut melhor: Option<(PathBuf, u64)> = None;
    while let Ok(Some(entrada)) = dir.next_entry().await {
        let caminho = entrada.path();
        let bate = caminho
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(ext));
        if !bate {
            continue;
        }
        let tamanho = entrada.metadata().await.map(|m| m.len()).unwrap_or(0);
        if tamanho > 0 && melhor.as_ref().is_none_or(|(_, t)| tamanho > *t) {
            melhor = Some((caminho, tamanho));
        }
    }
    melhor.ok_or_else(|| {
        "O download terminou, mas nenhum arquivo foi gerado. Talvez o site não ofereça essa mídia."
            .to_string()
    })
}
