//! Tudo que conversa com o yt-dlp: formatos, argumentos e leitura do progresso.
//!
//! Os argumentos são sempre montados como vetor e passados direto ao processo,
//! sem shell no meio. Nada que vem do usuário vira comando.

use serde::Serialize;
use std::path::Path;

/// Prefixo das linhas de progresso que pedimos ao yt-dlp.
pub const PREFIXO_PROGRESSO: &str = "BMPROG";

/// Modelo de progresso: campos separados por `|`, valores crus (números ou `NA`).
pub const MODELO_PROGRESSO: &str = "download:BMPROG|%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QualidadeVideo {
    #[serde(rename = "360")]
    P360,
    #[serde(rename = "720")]
    P720,
    #[serde(rename = "1080")]
    P1080,
    Melhor,
}

impl QualidadeVideo {
    pub fn altura(self) -> Option<u32> {
        match self {
            Self::P360 => Some(360),
            Self::P720 => Some(720),
            Self::P1080 => Some(1080),
            Self::Melhor => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BitrateAudio {
    #[serde(rename = "128")]
    K128,
    #[serde(rename = "192")]
    K192,
    #[serde(rename = "320")]
    K320,
}

impl BitrateAudio {
    pub fn kbps(self) -> u32 {
        match self {
            Self::K128 => 128,
            Self::K192 => 192,
            Self::K320 => 320,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "formato", content = "qualidade", rename_all = "lowercase")]
pub enum Formato {
    Mp4(QualidadeVideo),
    Mp3(BitrateAudio),
}

impl Formato {
    /// Interpreta o par formato/qualidade vindo da API.
    /// Qualidade vazia usa o padrão (720 para vídeo, 192 kbps para áudio).
    pub fn de_texto(formato: &str, qualidade: Option<&str>) -> Result<Self, String> {
        let q = qualidade.map(str::trim).filter(|q| !q.is_empty());
        match formato.trim().to_ascii_lowercase().as_str() {
            "mp4" => {
                let qv = match q.map(|s| s.to_ascii_lowercase()).as_deref() {
                    None | Some("720") | Some("720p") => QualidadeVideo::P720,
                    Some("360") | Some("360p") => QualidadeVideo::P360,
                    Some("1080") | Some("1080p") => QualidadeVideo::P1080,
                    Some("melhor") | Some("best") => QualidadeVideo::Melhor,
                    Some(outra) => {
                        return Err(format!(
                            "Qualidade de vídeo inválida: {outra}. Use 360, 720, 1080 ou melhor."
                        ))
                    }
                };
                Ok(Self::Mp4(qv))
            }
            "mp3" => {
                let b = match q.map(|s| s.to_ascii_lowercase()).as_deref() {
                    None | Some("192") | Some("192k") => BitrateAudio::K192,
                    Some("128") | Some("128k") => BitrateAudio::K128,
                    Some("320") | Some("320k") => BitrateAudio::K320,
                    Some(outra) => {
                        return Err(format!(
                            "Qualidade de áudio inválida: {outra}. Use 128, 192 ou 320."
                        ))
                    }
                };
                Ok(Self::Mp3(b))
            }
            outro => Err(format!("Formato inválido: {outro}. Use mp4 ou mp3.")),
        }
    }

    pub fn extensao(self) -> &'static str {
        match self {
            Self::Mp4(_) => "mp4",
            Self::Mp3(_) => "mp3",
        }
    }

    pub fn tipo_mime(self) -> &'static str {
        match self {
            Self::Mp4(_) => "video/mp4",
            Self::Mp3(_) => "audio/mpeg",
        }
    }
}

/// Limites aplicados a cada download.
#[derive(Debug, Clone, Copy)]
pub struct Limites {
    pub tamanho_maximo_mb: u64,
    pub duracao_maxima_seg: u64,
}

/// Monta os argumentos do yt-dlp para baixar `url` em `pasta` no formato pedido.
pub fn montar_argumentos(
    url: &str,
    formato: Formato,
    pasta: &Path,
    limites: Limites,
) -> Vec<String> {
    let modelo_saida = pasta.join("%(title).80B [%(id)s].%(ext)s");
    let mut a: Vec<String> = [
        "--newline",
        "--no-colors",
        "--progress",
        "--progress-template",
        MODELO_PROGRESSO,
        "--no-playlist",
        "--no-mtime",
        "--no-overwrites",
        "--no-cache-dir",
        "--restrict-filenames",
        "--windows-filenames",
        "--max-filesize",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push(format!("{}M", limites.tamanho_maximo_mb));
    a.push("--match-filter".into());
    a.push(format!("duration <=? {}", limites.duracao_maxima_seg));
    a.push("-o".into());
    a.push(modelo_saida.to_string_lossy().into_owned());

    match formato {
        Formato::Mp4(q) => {
            let ordem = match q.altura() {
                Some(h) => format!("res:{h},vcodec:h264,acodec:aac,ext:mp4:m4a"),
                None => "res,vcodec:h264,acodec:aac,ext:mp4:m4a".to_string(),
            };
            a.extend(
                [
                    "-f",
                    "bv*+ba/b",
                    "-S",
                    &ordem,
                    "--merge-output-format",
                    "mp4",
                    "--remux-video",
                    "mp4",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
        Formato::Mp3(b) => {
            a.extend(
                [
                    "-f",
                    "ba/b",
                    "-x",
                    "--audio-format",
                    "mp3",
                    "--audio-quality",
                    &format!("{}K", b.kbps()),
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        }
    }
    // `--` garante que a URL nunca seja lida como opção.
    a.push("--".into());
    a.push(url.to_string());
    a
}

/// Argumentos para buscar só as informações (título, duração, miniatura).
pub fn argumentos_info(url: &str) -> Vec<String> {
    [
        "-J",
        "--no-playlist",
        "--skip-download",
        "--no-warnings",
        "--no-cache-dir",
        "--",
        url,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Uma linha de progresso já interpretada.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Progresso {
    pub status: String,
    pub baixado: u64,
    pub total: Option<u64>,
    pub percentual: Option<f64>,
    pub velocidade: Option<f64>,
    pub eta: Option<u64>,
}

fn numero(campo: &str) -> Option<f64> {
    let c = campo.trim();
    if c.is_empty() || c.eq_ignore_ascii_case("na") || c.eq_ignore_ascii_case("none") {
        return None;
    }
    c.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

/// Lê uma linha impressa pelo `--progress-template`. Linhas de outro tipo retornam `None`.
pub fn parse_linha_progresso(linha: &str) -> Option<Progresso> {
    let resto = linha
        .trim()
        .strip_prefix(PREFIXO_PROGRESSO)?
        .strip_prefix('|')?;
    let campos: Vec<&str> = resto.split('|').collect();
    if campos.len() != 6 {
        return None;
    }
    let status = campos[0].trim().to_string();
    let baixado = numero(campos[1]).unwrap_or(0.0) as u64;
    let total = numero(campos[2])
        .or_else(|| numero(campos[3]))
        .map(|v| v as u64)
        .filter(|v| *v > 0);
    let percentual = match (status.as_str(), total) {
        ("finished", _) => Some(100.0),
        (_, Some(t)) => Some(((baixado as f64 / t as f64) * 100.0).clamp(0.0, 100.0)),
        _ => None,
    };
    Some(Progresso {
        status,
        baixado,
        total,
        percentual,
        velocidade: numero(campos[4]),
        eta: numero(campos[5]).map(|v| v as u64),
    })
}

/// Diz se a linha indica que o yt-dlp passou para a etapa do ffmpeg.
pub fn linha_indica_processamento(linha: &str) -> bool {
    let l = linha.trim_start();
    [
        "[Merger]",
        "[ExtractAudio]",
        "[VideoRemuxer]",
        "[FixupM3u8]",
        "[FixupM4a]",
        "[VideoConvertor]",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// Traduz mensagens conhecidas do yt-dlp para algo útil na interface.
pub fn traduzir_motivo(linhas: &[String], limites: Limites) -> Option<String> {
    for l in linhas.iter().rev() {
        if l.contains("larger than max-filesize") {
            return Some(format!(
                "O arquivo passa do limite de {} MB configurado neste servidor.",
                limites.tamanho_maximo_mb
            ));
        }
        if l.contains("does not pass filter") {
            return Some(format!(
                "A mídia passa da duração máxima de {} configurada neste servidor.",
                formatar_duracao(limites.duracao_maxima_seg)
            ));
        }
        if !l.starts_with("ERROR:") {
            continue;
        }
        if l.contains("DRM") {
            return Some("Esse conteúdo é protegido por DRM e não pode ser baixado.".into());
        }
        if l.contains("Unsupported URL") {
            return Some("Esse site ou link não é suportado.".into());
        }
        if l.contains("Video unavailable") || l.contains("HTTP Error 404") {
            return Some("A mídia não está disponível nesse link.".into());
        }
        if l.contains("Sign in") || l.contains("login") || l.contains("Private video") {
            return Some("Essa mídia exige login ou é privada.".into());
        }
    }
    linhas
        .iter()
        .rev()
        .find(|l| l.starts_with("ERROR:"))
        .map(|l| {
            l.trim_start_matches("ERROR:")
                .trim()
                .chars()
                .take(300)
                .collect()
        })
}

pub fn formatar_duracao(seg: u64) -> String {
    let (h, m, s) = (seg / 3600, (seg % 3600) / 60, seg % 60);
    if h > 0 {
        format!("{h}h{m:02}min")
    } else if s == 0 {
        format!("{m} min")
    } else {
        format!("{m}min{s:02}s")
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::path::PathBuf;

    const LIM: Limites = Limites {
        tamanho_maximo_mb: 500,
        duracao_maxima_seg: 3600,
    };

    fn valor_depois<'a>(args: &'a [String], chave: &str) -> &'a str {
        let i = args.iter().position(|a| a == chave).expect(chave);
        &args[i + 1]
    }

    #[test]
    fn interpreta_formatos() {
        assert_eq!(
            Formato::de_texto("mp4", None),
            Ok(Formato::Mp4(QualidadeVideo::P720))
        );
        assert_eq!(
            Formato::de_texto("MP4", Some("1080p")),
            Ok(Formato::Mp4(QualidadeVideo::P1080))
        );
        assert_eq!(
            Formato::de_texto("mp4", Some("melhor")),
            Ok(Formato::Mp4(QualidadeVideo::Melhor))
        );
        assert_eq!(
            Formato::de_texto("mp3", Some("")),
            Ok(Formato::Mp3(BitrateAudio::K192))
        );
        assert_eq!(
            Formato::de_texto("mp3", Some("320")),
            Ok(Formato::Mp3(BitrateAudio::K320))
        );
        assert!(Formato::de_texto("mp4", Some("4k")).is_err());
        assert!(Formato::de_texto("mp3", Some("999")).is_err());
        assert!(Formato::de_texto("exe", None).is_err());
    }

    #[test]
    fn argumentos_mp4_por_qualidade() {
        let pasta = PathBuf::from("/tmp/tarefa");
        for (q, esperado) in [
            (QualidadeVideo::P360, "res:360,"),
            (QualidadeVideo::P720, "res:720,"),
            (QualidadeVideo::P1080, "res:1080,"),
        ] {
            let a = montar_argumentos("https://exemplo.com/v", Formato::Mp4(q), &pasta, LIM);
            assert!(valor_depois(&a, "-S").starts_with(esperado));
            assert_eq!(valor_depois(&a, "--merge-output-format"), "mp4");
            assert_eq!(valor_depois(&a, "-f"), "bv*+ba/b");
            assert!(!a.contains(&"-x".to_string()));
        }
        let a = montar_argumentos(
            "https://exemplo.com/v",
            Formato::Mp4(QualidadeVideo::Melhor),
            &pasta,
            LIM,
        );
        assert!(valor_depois(&a, "-S").starts_with("res,"));
    }

    #[test]
    fn argumentos_mp3_por_bitrate() {
        let pasta = PathBuf::from("/tmp/tarefa");
        for (b, esperado) in [
            (BitrateAudio::K128, "128K"),
            (BitrateAudio::K192, "192K"),
            (BitrateAudio::K320, "320K"),
        ] {
            let a = montar_argumentos("https://exemplo.com/v", Formato::Mp3(b), &pasta, LIM);
            assert!(a.contains(&"-x".to_string()));
            assert_eq!(valor_depois(&a, "--audio-format"), "mp3");
            assert_eq!(valor_depois(&a, "--audio-quality"), esperado);
            assert!(!a.contains(&"--merge-output-format".to_string()));
        }
    }

    #[test]
    fn argumentos_comuns_e_seguranca() {
        let pasta = PathBuf::from("/dados/abc");
        let url = "https://exemplo.com/v?a=1&b=$(rm -rf /)";
        let a = montar_argumentos(url, Formato::Mp3(BitrateAudio::K128), &pasta, LIM);
        // URL vai inteira, como um único argumento, depois de `--`.
        assert_eq!(a[a.len() - 1], url);
        assert_eq!(a[a.len() - 2], "--");
        assert_eq!(valor_depois(&a, "--max-filesize"), "500M");
        assert_eq!(valor_depois(&a, "--match-filter"), "duration <=? 3600");
        // Compara com o PathBuf para funcionar com a barra do Windows também.
        let saida = valor_depois(&a, "-o");
        assert!(saida.starts_with(pasta.to_str().unwrap()));
        assert!(saida.ends_with(".%(ext)s"));
        assert_eq!(valor_depois(&a, "--progress-template"), MODELO_PROGRESSO);
        assert!(a.contains(&"--no-playlist".to_string()));
        assert!(a.contains(&"--newline".to_string()));
    }

    #[test]
    fn argumentos_de_info() {
        let a = argumentos_info("https://exemplo.com/v");
        assert_eq!(a[0], "-J");
        assert_eq!(a.last().unwrap(), "https://exemplo.com/v");
        assert_eq!(a[a.len() - 2], "--");
    }

    #[test]
    fn parse_progresso_com_total() {
        let p =
            parse_linha_progresso("BMPROG|downloading|5242880|10485760|NA|1048576.5|5").unwrap();
        assert_eq!(p.status, "downloading");
        assert_eq!(p.baixado, 5_242_880);
        assert_eq!(p.total, Some(10_485_760));
        assert_eq!(p.percentual, Some(50.0));
        assert_eq!(p.velocidade, Some(1_048_576.5));
        assert_eq!(p.eta, Some(5));
    }

    #[test]
    fn parse_progresso_com_estimativa() {
        let p = parse_linha_progresso("BMPROG|downloading|250|NA|1000.0|NA|NA").unwrap();
        assert_eq!(p.total, Some(1000));
        assert_eq!(p.percentual, Some(25.0));
        assert_eq!(p.velocidade, None);
        assert_eq!(p.eta, None);
    }

    #[test]
    fn parse_progresso_sem_total_e_finalizado() {
        let p = parse_linha_progresso("BMPROG|downloading|1234|NA|NA|NA|NA").unwrap();
        assert_eq!(p.percentual, None);
        let p = parse_linha_progresso("  BMPROG|finished|999|NA|NA|NA|NA\n").unwrap();
        assert_eq!(p.percentual, Some(100.0));
    }

    #[test]
    fn parse_progresso_ignora_outras_linhas() {
        assert!(parse_linha_progresso("[download] Destination: x.mp4").is_none());
        assert!(parse_linha_progresso("BMPROG|downloading|1|2").is_none());
        assert!(parse_linha_progresso("BMPROGx|downloading|1|2|3|4|5").is_none());
        assert!(parse_linha_progresso("").is_none());
    }

    #[test]
    fn parse_progresso_nao_passa_de_100() {
        let p = parse_linha_progresso("BMPROG|downloading|2000|1000|NA|NA|NA").unwrap();
        assert_eq!(p.percentual, Some(100.0));
    }

    #[test]
    fn detecta_etapa_do_ffmpeg() {
        assert!(linha_indica_processamento(
            "[Merger] Merging formats into \"a.mp4\""
        ));
        assert!(linha_indica_processamento(
            "[ExtractAudio] Destination: a.mp3"
        ));
        assert!(!linha_indica_processamento("[download] 100%"));
    }

    #[test]
    fn traduz_motivos_conhecidos() {
        let l = vec![
            "[download] File is larger than max-filesize (1 bytes > 2 bytes). Aborting."
                .to_string(),
        ];
        assert!(traduzir_motivo(&l, LIM).unwrap().contains("500 MB"));
        let l = vec![
            "[info] abc: Video does not pass filter (duration <=? 3600), skipping ..".to_string(),
        ];
        assert!(traduzir_motivo(&l, LIM).unwrap().contains("1h00min"));
        let l = vec!["ERROR: algo estranho".to_string()];
        assert_eq!(traduzir_motivo(&l, LIM).unwrap(), "algo estranho");
        assert_eq!(traduzir_motivo(&[], LIM), None);
    }
}
