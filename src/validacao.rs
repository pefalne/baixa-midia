//! Validação de URL para evitar SSRF (Server-Side Request Forgery).
//!
//! Só aceitamos `http`/`https`, sem usuário/senha na URL, e bloqueamos
//! hosts que apontam para a própria máquina ou para a rede interna.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use url::{Host, Url};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroUrl {
    Vazia,
    Malformada,
    EsquemaNaoPermitido(String),
    ComCredenciais,
    SemHost,
    HostBloqueado(String),
    NaoResolveu(String),
}

impl std::fmt::Display for ErroUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErroUrl::Vazia => write!(f, "Cole um link para continuar."),
            ErroUrl::Malformada => write!(f, "Esse link não parece válido."),
            ErroUrl::EsquemaNaoPermitido(e) => {
                write!(f, "Só links http:// ou https:// são aceitos (recebido: {e}://).")
            }
            ErroUrl::ComCredenciais => {
                write!(f, "Links com usuário ou senha embutidos não são aceitos.")
            }
            ErroUrl::SemHost => write!(f, "O link não tem um endereço de site."),
            ErroUrl::HostBloqueado(h) => write!(
                f,
                "Endereço bloqueado por segurança: {h} aponta para a rede local ou para este servidor."
            ),
            ErroUrl::NaoResolveu(h) => write!(f, "Não foi possível encontrar o site {h}."),
        }
    }
}

impl std::error::Error for ErroUrl {}

/// Tamanho máximo aceito para a URL.
const TAMANHO_MAXIMO_URL: usize = 2048;

/// Valida a URL sem consultar DNS. Retorna a URL normalizada.
pub fn validar_url(bruta: &str, permitir_rede_privada: bool) -> Result<Url, ErroUrl> {
    let bruta = bruta.trim();
    if bruta.is_empty() {
        return Err(ErroUrl::Vazia);
    }
    if bruta.len() > TAMANHO_MAXIMO_URL || bruta.chars().any(char::is_control) {
        return Err(ErroUrl::Malformada);
    }
    let url = Url::parse(bruta).map_err(|_| ErroUrl::Malformada)?;

    match url.scheme() {
        "http" | "https" => {}
        outro => return Err(ErroUrl::EsquemaNaoPermitido(outro.to_string())),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ErroUrl::ComCredenciais);
    }

    if permitir_rede_privada {
        return match url.host() {
            Some(_) => Ok(url),
            None => Err(ErroUrl::SemHost),
        };
    }

    match url.host() {
        None => return Err(ErroUrl::SemHost),
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            if d.is_empty() {
                return Err(ErroUrl::SemHost);
            }
            if host_de_nome_bloqueado(&d) {
                return Err(ErroUrl::HostBloqueado(d));
            }
        }
        Some(Host::Ipv4(ip)) => {
            if ip_bloqueado(IpAddr::V4(ip)) {
                return Err(ErroUrl::HostBloqueado(ip.to_string()));
            }
        }
        Some(Host::Ipv6(ip)) => {
            if ip_bloqueado(IpAddr::V6(ip)) {
                return Err(ErroUrl::HostBloqueado(ip.to_string()));
            }
        }
    }
    Ok(url)
}

/// Valida a URL e também resolve o DNS, conferindo se nenhum IP é interno.
pub async fn validar_url_com_dns(bruta: &str, permitir_rede_privada: bool) -> Result<Url, ErroUrl> {
    let url = validar_url(bruta, permitir_rede_privada)?;
    if permitir_rede_privada {
        return Ok(url);
    }
    if let Some(Host::Domain(d)) = url.host() {
        let porta = url.port_or_known_default().unwrap_or(443);
        let enderecos = tokio::net::lookup_host((d, porta))
            .await
            .map_err(|_| ErroUrl::NaoResolveu(d.to_string()))?;
        let mut algum = false;
        for end in enderecos {
            algum = true;
            if ip_bloqueado(end.ip()) {
                return Err(ErroUrl::HostBloqueado(d.to_string()));
            }
        }
        if !algum {
            return Err(ErroUrl::NaoResolveu(d.to_string()));
        }
    }
    Ok(url)
}

fn host_de_nome_bloqueado(d: &str) -> bool {
    const NOMES: [&str; 4] = [
        "localhost",
        "localhost.localdomain",
        "ip6-localhost",
        "ip6-loopback",
    ];
    const SUFIXOS: [&str; 5] = [".localhost", ".local", ".internal", ".lan", ".home.arpa"];
    NOMES.contains(&d) || SUFIXOS.iter().any(|s| d.ends_with(s)) || !d.contains('.')
}

/// Diz se o IP pertence a uma faixa que não deve ser acessada pelo servidor.
pub fn ip_bloqueado(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => ipv4_bloqueado(v4),
        IpAddr::V6(v6) => ipv6_bloqueado(v6),
    }
}

fn ipv4_bloqueado(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0 // 0.0.0.0/8
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // 100.64.0.0/10 (CGNAT)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] & 0xFE) == 18) // 198.18.0.0/15 (testes)
        || o[0] >= 240 // 240.0.0.0/4 (reservado)
}

fn ipv6_bloqueado(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return ipv4_bloqueado(v4);
    }
    let s = ip.segments();
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // fc00::/7 (rede local única)
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10 (link-local)
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10 (site-local, obsoleto)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // 2001:db8::/32 (documentação)
        || (s[0] == 0x0064 && s[1] == 0xff9b) // 64:ff9b::/96 (NAT64)
        || (s[0..6] == [0, 0, 0, 0, 0, 0]) // ::a.b.c.d (compatível IPv4, obsoleto)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn bloqueada(u: &str) -> bool {
        matches!(validar_url(u, false), Err(ErroUrl::HostBloqueado(_)))
    }

    #[test]
    fn aceita_http_e_https_publicos() {
        assert!(validar_url("https://archive.org/details/BigBuckBunny_124", false).is_ok());
        assert!(validar_url("http://exemplo.com.br/video", false).is_ok());
        assert!(validar_url("  https://8.8.8.8/x  ", false).is_ok());
        assert!(validar_url("https://[2606:4700:4700::1111]/", false).is_ok());
    }

    #[test]
    fn recusa_esquemas_nao_http() {
        for u in [
            "file:///etc/passwd",
            "ftp://exemplo.com/a.mp4",
            "javascript:alert(1)",
            "data:text/plain,oi",
            "gopher://exemplo.com",
        ] {
            assert!(
                matches!(validar_url(u, false), Err(ErroUrl::EsquemaNaoPermitido(_))),
                "deveria recusar {u}"
            );
        }
    }

    #[test]
    fn recusa_vazia_e_malformada() {
        assert_eq!(validar_url("   ", false), Err(ErroUrl::Vazia));
        assert_eq!(
            validar_url("isso não é link", false),
            Err(ErroUrl::Malformada)
        );
        assert_eq!(
            validar_url("https://a.com/\nx", false),
            Err(ErroUrl::Malformada)
        );
        let enorme = format!("https://a.com/{}", "a".repeat(3000));
        assert_eq!(validar_url(&enorme, false), Err(ErroUrl::Malformada));
    }

    #[test]
    fn recusa_credenciais_na_url() {
        assert_eq!(
            validar_url("https://user:senha@exemplo.com/", false),
            Err(ErroUrl::ComCredenciais)
        );
    }

    #[test]
    fn bloqueia_localhost_e_nomes_internos() {
        assert!(bloqueada("http://localhost:8080/"));
        assert!(bloqueada("http://LOCALHOST./"));
        assert!(bloqueada("http://api.localhost/"));
        assert!(bloqueada("http://impressora.local/"));
        assert!(bloqueada("http://metadata.google.internal/"));
        assert!(bloqueada("http://intranet/"));
    }

    #[test]
    fn bloqueia_ipv4_privado_e_especial() {
        for u in [
            "http://127.0.0.1/",
            "http://127.1.2.3:9000/",
            "http://0.0.0.0/",
            "http://10.0.0.5/",
            "http://172.16.0.1/",
            "http://172.31.255.255/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.0.1/",
            "http://224.0.0.1/",
            "http://255.255.255.255/",
            // Formas "disfarçadas" de 127.0.0.1 que o parser normaliza.
            "http://2130706433/",
            "http://0x7f000001/",
            "http://127.1/",
        ] {
            assert!(bloqueada(u), "deveria bloquear {u}");
        }
        assert!(!bloqueada("http://172.32.0.1/"));
    }

    #[test]
    fn bloqueia_ipv6_interno() {
        for u in [
            "http://[::1]/",
            "http://[::]/",
            "http://[fe80::1]/",
            "http://[fd00::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:192.168.0.1]/",
        ] {
            assert!(bloqueada(u), "deveria bloquear {u}");
        }
    }

    #[test]
    fn rede_privada_liberada_quando_configurado() {
        assert!(validar_url("http://localhost:8000/v.mp4", true).is_ok());
        assert!(validar_url("http://192.168.0.10/v.mp4", true).is_ok());
        // Mesmo liberado, o esquema continua restrito.
        assert!(validar_url("file:///etc/passwd", true).is_err());
    }
}
