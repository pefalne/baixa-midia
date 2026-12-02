//! Configuração lida das variáveis de ambiente.

use std::env;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Config {
    /// Endereço em que o servidor escuta (ex.: `0.0.0.0`).
    pub host: String,
    /// Porta HTTP.
    pub porta: u16,
    /// Pasta onde os arquivos baixados ficam até a limpeza.
    pub pasta_downloads: PathBuf,
    /// Caminho (ou nome no PATH) do executável do yt-dlp.
    pub ytdlp_bin: String,
    /// Quantos downloads rodam ao mesmo tempo.
    pub max_simultaneos: usize,
    /// Quantas tarefas podem existir ao mesmo tempo (na fila + baixando).
    pub max_fila: usize,
    /// Tamanho máximo do arquivo, em MB.
    pub tamanho_maximo_mb: u64,
    /// Duração máxima da mídia, em segundos.
    pub duracao_maxima_seg: u64,
    /// Depois de quantos minutos o arquivo pronto é apagado.
    pub limpeza_minutos: u64,
    /// Tempo máximo de um download antes de ser cancelado.
    pub tempo_limite_seg: u64,
    /// Libera URLs de rede local (localhost, 192.168.x.x...). Use só em uso pessoal.
    pub permitir_rede_privada: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: "0.0.0.0".into(),
            porta: 8080,
            pasta_downloads: PathBuf::from("downloads"),
            ytdlp_bin: "yt-dlp".into(),
            max_simultaneos: 2,
            max_fila: 20,
            tamanho_maximo_mb: 500,
            duracao_maxima_seg: 3600,
            limpeza_minutos: 30,
            tempo_limite_seg: 1800,
            permitir_rede_privada: false,
        }
    }
}

fn ler<T: std::str::FromStr>(nome: &str, padrao: T) -> T {
    match env::var(nome) {
        Ok(v) if !v.trim().is_empty() => v.trim().parse().unwrap_or_else(|_| {
            tracing::warn!("Valor inválido em {nome}={v}; usando o padrão.");
            padrao
        }),
        _ => padrao,
    }
}

fn ler_bool(nome: &str, padrao: bool) -> bool {
    match env::var(nome) {
        Ok(v) => matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "sim" | "yes"
        ),
        Err(_) => padrao,
    }
}

impl Config {
    pub fn do_ambiente() -> Self {
        let p = Self::default();
        Self {
            host: ler("HOST", p.host),
            // `PORT` é a variável usada por Render, Railway, Fly etc.
            porta: ler("PORTA", ler("PORT", p.porta)),
            pasta_downloads: PathBuf::from(ler(
                "PASTA_DOWNLOADS",
                p.pasta_downloads.display().to_string(),
            )),
            ytdlp_bin: ler("YTDLP_BIN", p.ytdlp_bin),
            max_simultaneos: ler("MAX_SIMULTANEOS", p.max_simultaneos).max(1),
            max_fila: ler("MAX_FILA", p.max_fila).max(1),
            tamanho_maximo_mb: ler("TAMANHO_MAXIMO_MB", p.tamanho_maximo_mb).max(1),
            duracao_maxima_seg: ler("DURACAO_MAXIMA_SEG", p.duracao_maxima_seg).max(1),
            limpeza_minutos: ler("LIMPEZA_MINUTOS", p.limpeza_minutos).max(1),
            tempo_limite_seg: ler("TEMPO_LIMITE_SEG", p.tempo_limite_seg).max(10),
            permitir_rede_privada: ler_bool("PERMITIR_REDE_PRIVADA", p.permitir_rede_privada),
        }
    }

    pub fn tempo_limpeza(&self) -> Duration {
        Duration::from_secs(self.limpeza_minutos * 60)
    }
}
