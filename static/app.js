"use strict";

const QUALIDADES = {
  mp4: [
    { valor: "360", rotulo: "360p" },
    { valor: "720", rotulo: "720p", padrao: true },
    { valor: "1080", rotulo: "1080p" },
    { valor: "melhor", rotulo: "Melhor" },
  ],
  mp3: [
    { valor: "128", rotulo: "128 kbps" },
    { valor: "192", rotulo: "192 kbps", padrao: true },
    { valor: "320", rotulo: "320 kbps" },
  ],
};

const ROTULOS = {
  na_fila: "Na fila",
  baixando: "Baixando",
  processando: "Convertendo",
  concluida: "Pronto",
  erro: "Não deu certo",
};

const $ = (id) => document.getElementById(id);
const el = {
  form: $("formulario"),
  url: $("url"),
  analisar: $("analisar"),
  qualidades: $("lista-qualidades"),
  previa: $("previa"),
  previaImg: $("previa-img"),
  previaDuracao: $("previa-duracao"),
  previaSite: $("previa-site"),
  previaTitulo: $("previa-titulo"),
  previaAutor: $("previa-autor"),
  previaAlerta: $("previa-alerta"),
  erro: $("erro"),
  baixar: $("baixar"),
  limites: $("limites"),
  progresso: $("progresso"),
  estadoRotulo: $("estado-rotulo"),
  estadoDetalhe: $("estado-detalhe"),
  percentual: $("percentual"),
  trilho: $("trilho"),
  enchimento: $("enchimento"),
  nBaixado: $("n-baixado"),
  nVelocidade: $("n-velocidade"),
  nEta: $("n-eta"),
  pronto: $("pronto"),
  salvar: $("salvar"),
  nomeArquivo: $("nome-arquivo"),
  novo: $("novo"),
};

let urlAnalisada = "";
let consulta = null;

function formatoAtual() {
  return document.querySelector('input[name="formato"]:checked').value;
}

function desenharQualidades() {
  const formato = formatoAtual();
  el.qualidades.replaceChildren(
    ...QUALIDADES[formato].map((q) => {
      const label = document.createElement("label");
      const input = document.createElement("input");
      input.type = "radio";
      input.name = "qualidade";
      input.value = q.valor;
      input.checked = Boolean(q.padrao);
      const span = document.createElement("span");
      span.textContent = q.rotulo;
      label.append(input, span);
      return label;
    })
  );
}

function bytes(n) {
  if (n == null || !isFinite(n)) return "—";
  const u = ["B", "KB", "MB", "GB"];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
  return `${n.toLocaleString("pt-BR", { maximumFractionDigits: i ? 1 : 0 })} ${u[i]}`;
}

function tempo(seg) {
  if (seg == null || !isFinite(seg)) return "—";
  seg = Math.round(seg);
  const h = Math.floor(seg / 3600), m = Math.floor((seg % 3600) / 60), s = seg % 60;
  const dd = (x) => String(x).padStart(2, "0");
  return h ? `${h}:${dd(m)}:${dd(s)}` : `${m}:${dd(s)}`;
}

function mostrarErro(msg) {
  el.erro.textContent = msg;
  el.erro.hidden = !msg;
}

async function api(caminho, opcoes) {
  let resp;
  try {
    resp = await fetch(caminho, opcoes);
  } catch {
    throw new Error("Sem conexão com o servidor.");
  }
  let dados = null;
  try { dados = await resp.json(); } catch { /* resposta sem JSON */ }
  if (!resp.ok) throw new Error((dados && dados.erro) || `Erro ${resp.status}.`);
  return dados;
}

async function analisar() {
  const url = el.url.value.trim();
  if (!url) { mostrarErro("Cole um link para continuar."); el.url.focus(); return; }
  if (url === urlAnalisada) return;
  mostrarErro("");
  el.analisar.setAttribute("aria-busy", "true");
  el.analisar.textContent = "Lendo…";
  consulta?.abort();
  consulta = new AbortController();
  try {
    const info = await api(`/api/info?url=${encodeURIComponent(url)}`, { signal: consulta.signal });
    urlAnalisada = url;
    el.previaImg.src = info.miniatura || "";
    el.previaDuracao.textContent = info.duracao ? tempo(info.duracao) : "";
    el.previaSite.textContent = info.site || "";
    el.previaTitulo.textContent = info.titulo || "Sem título";
    el.previaAutor.textContent = info.autor || "";
    el.previaAlerta.hidden = !info.passa_do_limite_de_duracao;
    el.previaAlerta.textContent = info.passa_do_limite_de_duracao
      ? "Essa mídia passa da duração máxima permitida neste servidor."
      : "";
    el.previa.hidden = false;
  } catch (e) {
    if (e.name !== "AbortError") { el.previa.hidden = true; mostrarErro(e.message); }
  } finally {
    el.analisar.removeAttribute("aria-busy");
    el.analisar.textContent = "Analisar";
  }
}

function atualizarProgresso(t) {
  el.progresso.dataset.status = t.status;
  el.estadoRotulo.textContent = ROTULOS[t.status] || t.status;
  const indefinido = t.status === "baixando" && !t.total;
  el.progresso.toggleAttribute("data-indefinido", indefinido);

  const pc = t.status === "concluida" ? 100 : Math.floor(t.percentual || 0);
  el.percentual.textContent = t.status === "erro" ? "—" : pc;
  el.enchimento.style.width = `${pc}%`;
  el.trilho.setAttribute("aria-valuenow", String(pc));

  el.nBaixado.textContent = t.total ? `${bytes(t.baixado)} de ${bytes(t.total)}` : bytes(t.baixado || null);
  el.nVelocidade.textContent = t.velocidade ? `${bytes(t.velocidade)}/s` : "—";
  el.nEta.textContent = t.eta != null ? tempo(t.eta) : "—";

  const detalhes = {
    na_fila: t.posicao_fila ? `Posição ${t.posicao_fila} na fila. Aguardando uma vaga…` : "Aguardando uma vaga…",
    baixando: "Recebendo os dados do site…",
    processando: "O ffmpeg está montando o arquivo final…",
    concluida: `Arquivo de ${bytes(t.tamanho_arquivo)} pronto.${t.expira_em_seg != null ? ` Fica disponível por mais ${Math.ceil(t.expira_em_seg / 60)} min.` : ""}`,
    erro: t.mensagem || "Algo deu errado.",
  };
  el.estadoDetalhe.textContent = detalhes[t.status] || "";

  if (t.status === "concluida") {
    el.salvar.href = t.url_arquivo;
    el.salvar.setAttribute("download", t.nome_arquivo || "");
    el.nomeArquivo.textContent = t.nome_arquivo || "";
    el.pronto.hidden = false;
  }
  el.novo.hidden = !(t.status === "concluida" || t.status === "erro");
}

async function acompanhar(id) {
  let falhas = 0;
  for (;;) {
    try {
      const t = await api(`/api/tarefas/${id}`);
      falhas = 0;
      atualizarProgresso(t);
      if (t.status === "concluida" || t.status === "erro") break;
    } catch (e) {
      if (++falhas >= 5) {
        atualizarProgresso({ status: "erro", mensagem: e.message });
        break;
      }
    }
    await new Promise((r) => setTimeout(r, 800));
  }
  el.baixar.disabled = false;
}

async function iniciar(evento) {
  evento.preventDefault();
  const url = el.url.value.trim();
  if (!url) { mostrarErro("Cole um link para continuar."); el.url.focus(); return; }
  mostrarErro("");
  el.baixar.disabled = true;
  const qualidade = document.querySelector('input[name="qualidade"]:checked')?.value;
  try {
    const r = await api("/api/tarefas", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ url, formato: formatoAtual(), qualidade }),
    });
    el.pronto.hidden = true;
    el.novo.hidden = true;
    el.progresso.hidden = false;
    atualizarProgresso({ status: "na_fila", percentual: 0 });
    el.progresso.scrollIntoView({ behavior: "smooth", block: "nearest" });
    acompanhar(r.id);
  } catch (e) {
    mostrarErro(e.message);
    el.baixar.disabled = false;
  }
}

function reiniciar() {
  el.progresso.hidden = true;
  el.previa.hidden = true;
  el.url.value = "";
  urlAnalisada = "";
  mostrarErro("");
  el.url.focus();
}

async function carregarLimites() {
  try {
    const c = await api("/api/config");
    const dur = c.duracao_maxima_seg >= 3600
      ? `${(c.duracao_maxima_seg / 3600).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} h`
      : `${Math.round(c.duracao_maxima_seg / 60)} min`;
    el.limites.textContent = `Limites deste servidor: até ${c.tamanho_maximo_mb} MB e ${dur} por arquivo.`;
    document.querySelectorAll("[data-limpeza]").forEach((n) => { n.textContent = `${c.limpeza_minutos} min`; });
  } catch { /* limites são só informativos */ }
}

document.querySelectorAll('input[name="formato"]').forEach((r) => r.addEventListener("change", desenharQualidades));
el.analisar.addEventListener("click", analisar);
el.url.addEventListener("paste", () => setTimeout(analisar, 0));
el.url.addEventListener("input", () => { if (el.url.value.trim() !== urlAnalisada) el.previa.hidden = true; });
el.form.addEventListener("submit", iniciar);
el.novo.addEventListener("click", reiniciar);

desenharQualidades();
carregarLimites();
