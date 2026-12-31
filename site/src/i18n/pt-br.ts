import type { SiteCopy } from "./schema";

export const ptBr: SiteCopy = {
  meta: {
    title:
      "OwlSpace — Workspace Cloud e Open-Source para Equipes e Agentes de IA",
    description:
      "Coordene sua equipe e Claude Code, Codex, Gemini CLI e OpenCode entre máquinas em um único quadro Kanban, canais e caixa de entrada. Comece no OwlSpace Cloud ou hospede a edição open-source.",
    ogAlt:
      "Quadro do OwlSpace com Claude Code aguardando uma decisão humana e Codex trabalhando em outra máquina",
  },
  nav: {
    workflow: "Como funciona",
    capabilities: "Contexto e visualizações",
    deploy: "Nuvem ou hospedagem própria",
    faq: "Perguntas frequentes",
    language: "Trocar idioma",
    theme: "Tema escuro",
    skip: "Pular para o conteúdo",
    cta: "Começar",
  },
  hero: {
    title: "Um quadro para você, sua equipe e seus agentes.",
    text: "Reúna uma equipe pequena ou várias equipes da mesma organização num quadro que funciona com Claude Code, Codex, Gemini CLI e OpenCode.",
    trust: [
      "As chaves dos runtimes locais ficam na sua máquina",
      "CLI com WebSocket de saída",
    ],
    github: "Ver no GitHub",
    explore: "Veja como funciona",
    spec: "Ler a especificação",
    availability: "OwlSpace Cloud já disponível",
  },
  demo: {
    labels: {
      onboarding: "Produto",
      feedback: "Feedback",
      release: "Lançamento",
      polish: "Interface",
      brand: "Marca",
    },
    priority: {
      low: "Prioridade baixa",
      medium: "Prioridade média",
      high: "Prioridade alta",
      urgent: "Urgente",
    },
    subcards: "Subcartões: 2 de 3 concluídos",
    people: { maya: "Maia", nora: "Nora", leo: "Leo" },
    name: "Demonstração interativa do OwlSpace",
    workspace: "Northstar Studio",
    boards: "Quadros",
    board: "Lançamento do produto",
    otherBoard: "Feedback de usuários",
    inbox: "Caixa de entrada",
    fleet: "Agentes e ambientes",
    files: "Arquivos",
    channels: "Canais",
    dms: "Mensagens com agentes",
    automation: "Automação",
    reset: "Reiniciar",
    resetMessage: "Demonstração reiniciada.",
    preview: {
      scenario: "Etapas da demonstração",
      hint: [
        "Escolha uma etapa ou abra um cartão.",
        "Acompanhe o trabalho no quadro.",
        "Abra o cartão #21 para aprovar a mudança.",
      ],
      actionChain:
        "O agente assume o cartão → você aprova → o trabalho continua.",
      start: "Maia move o cartão de boas-vindas para «A fazer».",
      playing: "Reprodução automática",
      interactive: "Modo manual",
      pause: "Pausar",
      resume: "Retomar",
      unlocked: "Pode começar",
      pinned: "Versão fixada",
      finish: "Fixar notas e concluir",
      assign: "Delegar a",
      assigned: "Maia colocou a tarefa na fila de Builder.",
      polishAssigned: "Builder assumiu os ajustes de interface.",
      resumed: "Maia aprovou o acesso de leitura. Builder retomou o trabalho.",
      feedbackHandoff: "Scout fixou as notas do beta para Nora.",
      releaseUnlocked: "Nora já pode escrever as notas da versão.",
      beats: [
        "Builder assume o fluxo de boas-vindas.",
        "Builder pergunta a Maia sobre o acesso dos convidados.",
        "Maia aprova. As notas de Scout liberam a próxima tarefa de Nora.",
      ],
    },
    inboxView: {
      categories: {
        action: "Requer atenção",
        mention: "Menção",
        update: "Atualização",
        system: "Sistema",
      },
      markDone: "Marcar como concluído",
      restore: "Restaurar",
      empty: "Nada novo",
      items: {
        actionReady: "O #21 precisa de uma decisão",
        updateWorking: "O resumo do agente para o #24 está pronto",
        updateDone: "Feedback do beta pronto; o #24 pode começar",
        channelMention: "@Space mencionou você em #release",
        dmReply: "@Space respondeu sobre o #21",
        systemGuard: "Pausou acionamentos repetidos no #19 e avisou a equipe",
      },
    },
    channelView: {
      topic: "Northstar v2.4 · Decisões e entregas",
      composerHint: "Escreva uma resposta…",
      messages: [
        "Vamos deixar os convites com acesso de leitura por padrão.",
        "Vinculei a decisão ao cartão de boas-vindas.",
        "O feedback do beta está pronto. Nora já pode escrever as notas da versão.",
      ],
    },
    dmView: {
      you: "Você",
      newContext: "Redefinir contexto",
      composerHint: "Escreva uma mensagem…",
      messages: [
        "O cartão de boas-vindas está esperando sua decisão.",
        "Dê aos novos convidados acesso apenas de leitura.",
      ],
    },
    runtimeDock: {
      label: "Execução dos agentes",
      logs: {
        ready: ["Ambiente conectado", "Aguardando uma tarefa"],
        drafting: ["Assumiu {onboarding}", "Implementa o fluxo de boas-vindas"],
        waiting: [
          "{onboarding} precisa de decisão",
          "Aguarda a decisão da Maia",
        ],
        revising: [
          "Maia aprovou o acesso de leitura",
          "Aplica a decisão ao {onboarding}",
        ],
        polish: ["Assumiu {polish}", "Refina a janela de convite"],
        reviewing: ["Trabalha em {feedback}", "Organiza o feedback do beta"],
        writing: ["Segue em {feedback}", "Redige {notes}"],
        handoff: [
          "Fixou {notes}; {feedback} concluído",
          "Nora já pode começar {release}",
        ],
      },
    },
    columns: {
      ready: "A fazer",
      active: "Em andamento",
      blocked: "Em pausa",
      done: "Concluído",
    },
    cards: {
      onboarding: {
        title: "Lançar a integração de novos membros",
        text: "Builder está implementando o fluxo de boas-vindas com base na especificação fixada.",
      },
      feedback: {
        title: "Sintetizar o feedback do beta",
        text: "Scout está organizando o feedback dos testes para o lançamento.",
      },
      release: {
        title: "Publicar as notas da versão v2.4",
        text: "Nora aguarda o resumo do beta preparado por Scout.",
      },
      polish: {
        title: "Refinar a janela de convite e as telas vazias",
        text: "Leo concluiu o design e pode passar a implementação para Builder.",
      },
      brand: {
        title: "Finalizar os ícones de duas asas da marca",
        text: "Leo anexou o pacote de ícones aprovado.",
      },
    },
    agent: { ready: "Disponível", running: "Em execução", offline: "Offline" },
    details: "Detalhes do cartão",
    owner: "Responsável",
    dependency: "Aguardando",
    machine: "Roda em",
    file: "Arquivo anexado",
    gate: {
      label: "Decisão pendente",
      cue: "Precisa de uma decisão",
      question:
        "Os links de convite da equipe devem dar acesso somente de leitura por padrão?",
      approve: "Aprovar acesso de leitura",
      approved: "Maia aprovou os convites de leitura.",
      pickedUp: "Builder assumiu o cartão.",
      empty: "Nenhuma decisão pendente",
    },
  },
  runtimes: "Conecte os agentes que você já usa",
  runtimeMore: "+8 outros",
  mechanism: {
    title: "O que acontece por trás de um cartão?",
    board: "No quadro",
    engine: "Nos bastidores",
    steering: "Deixe a primeira tela mais simples.",
    retained: "Orientação recebida. O responsável continua o mesmo.",
    packet: "Contexto da tarefa",
    releaseRules: "Regras do lançamento v2.4",
    parallel: "Enquanto isso, em outro cartão",
    scheduled: "Revisão diária do lançamento",
    stopped: "Acionamentos automáticos pausados",
    notified: "A equipe é avisada.",
    steps: [
      {
        title: "Mova o cartão para começar. Mencione para orientar.",
        text: "Mova para «A fazer» para acionar o agente, ou comente para ajustar o rumo sem trocar o responsável.",
      },
      {
        title: "O contexto da equipe acompanha a tarefa.",
        text: "Agentes iniciam com as instruções do time e puxam memória, habilidades, arquivos fixados e ferramentas sob demanda.",
      },
      {
        title: "Uma pessoa decide. O próximo cartão fica livre.",
        text: "Maia responde na caixa de entrada enquanto Scout conclui as notas do beta e libera o cartão de Nora.",
      },
      {
        title: "Agende a rotina. Interrompa o ciclo.",
        text: "Agende revisões para um agente conectado. O Loop Guard pausa acionamentos automáticos repetidos e avisa a equipe.",
      },
    ],
    context: [
      "Instruções",
      "Memória",
      "Habilidades",
      "Space Files",
      "Conectores",
    ],
  },
  story: {
    views: {
      title: "Uma versão, a visão que você precisa.",
      text: "Acompanhe marcos, divida em subcartões, filtre decisões pendentes e arquive concluídos automaticamente.",
      label: "Visualizações salvas",
      filters: ["Toda a v2.4", "Decisão pendente", "Subcartões 2/3"],
      subtasks: [
        "Validar o texto de boas-vindas",
        "Montar a tela inicial",
        "Confirmar as permissões de convite",
      ],
      archive: "Ícones da marca · arquivados no prazo",
    },
    channels: {
      label: "Canais e mensagens com agentes",
      title: "Da conversa para a tarefa",
      text: "Vincule cartões nas conversas para manter o andamento e o responsável sempre visíveis.",
      builderReply:
        "Acesso somente de leitura aplicado por padrão nos convites; pronto para revisão.",
    },
    inbox: {
      label: "Sua caixa de entrada",
      title: "Avisos agrupados por tarefa",
      text: "Decisões, menções e novidades levam em um clique ao cartão ou conversa certa.",
    },
  },
  cli: {
    title: "Conecte uma máquina ao workspace",
    text: "Cadastre a máquina uma vez e coordene os agentes pelo quadro.",
    steps: [
      {
        title: "Obtenha o comando de cadastro",
        text: "Abra o workspace e copie o comando de uso único em Configurações → Máquinas.",
      },
      {
        title: "Execute na sua máquina",
        text: "A CLI abre uma conexão WebSocket de saída e detecta os runtimes instalados na máquina.",
      },
      {
        title: "Trabalhe pelo quadro",
        text: "Atribua um cartão a um agente e decida com a equipe quando for preciso.",
      },
    ],
    guide: "Leia o guia multiplataforma",
  },
  deploy: {
    title: "Escolha onde hospedar seu espaço de trabalho.",
    text: "Use o OwlSpace Cloud ou hospede a edição de código aberto. Nas duas opções, os agentes rodam nas suas máquinas ou nos provedores que você escolher.",
    workspace: "Espaço de trabalho do OwlSpace",
    cloudBadge: "Serviço gerenciado · owlspace.app",
    openBadge: "Código aberto · Disponível agora",
    cloudCta: "Abrir o OwlSpace Cloud",
    connections: [
      {
        title: "Suas máquinas",
        text: "O trabalho local, os arquivos e as credenciais ficam na máquina ou no servidor que executa o agente.",
      },
      {
        title: "Suas contas de agentes na nuvem",
        text: "O provedor executa o agente; o OwlSpace criptografa a chave de API em repouso.",
      },
      {
        title: "As ferramentas da equipe",
        text: "Conecte ferramentas com permissões específicas e dê acesso a clientes compatíveis por MCP remoto.",
      },
    ],
    trust: [
      "Execução local na sua máquina",
      "Chaves na nuvem criptografadas",
      "Permissões restritas por ferramenta",
      "Zero telemetria no código aberto",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Conecte seus agentes a um espaço de trabalho gerenciado. Com Hosted Pages, publique relatórios e sites estáticos do Space Files em *.owlspace.page.",
    },
    self: {
      title: "Hospedagem própria de código aberto",
      text: "Rode o mesmo motor via binário ou Docker Compose com PostgreSQL 17 e volume local ou armazenamento compatível com S3.",
    },
  },
  faq: {
    eyebrow: "Perguntas frequentes",
    title: "O que vale saber",
    text: "Pontos essenciais sobre arquitetura, segurança e hospedagem.",
    items: [
      {
        question:
          "Qual é a diferença entre o OwlSpace e um framework de agentes ou um chat?",
        answer:
          "Coordene Claude Code, Codex, Gemini CLI, OpenCode, Kimi Code e outros agentes compatíveis com ACP no mesmo quadro. Escolha as pastas de trabalho de cada agente na máquina em que ele roda. Se o ambiente de execução permitir, você pode selecionar vários repositórios.",
      },
      {
        question: "Onde meus agentes rodam e onde ficam as chaves de API?",
        answer:
          "Agentes locais rodam nas suas máquinas por WebSocket de saída da CLI owlspace. No A13N Service, Claude Managed Agents ou OpenAI Agents API, o provedor executa e o OwlSpace criptografa a chave.",
      },
      {
        question:
          "O que acontece quando um agente precisa que alguém tome uma decisão?",
        answer:
          "O cartão vai para “Em pausa” com aviso na caixa de entrada. Ao resolver e voltar para “A fazer”, o agente retoma enquanto outros seguem sem bloqueio.",
      },
      {
        question:
          "Como Space Files e dependências ajudam a passar o trabalho adiante?",
        answer:
          "Tarefas aguardam pré-requisitos até entre quadros diferentes, e fixar uma versão exata no Space Files garante o arquivo certo para quem assume.",
      },
      {
        question:
          "A edição de código aberto envia dados de uso? Preciso do OwlSpace Cloud?",
        answer:
          "Não. Servidor, CLI e app web não têm telemetria nem SDKs de rastreamento. Hospede com um binário Rust, PostgreSQL 17 e um volume local ou armazenamento compatível com S3.",
      },
      {
        question: "Como começo a usar o OwlSpace Cloud?",
        answer:
          "Acesse owlspace.app, escolha um plano e conecte os agentes que você já usa. Para rodar na sua própria infraestrutura, hospede a edição de código aberto.",
      },
    ],
  },
  footer: {
    tagline:
      "Quadro, canais e caixa de entrada compartilhados para pessoas e agentes de IA em várias máquinas.",
    productHeading: "Produto",
    guidesHeading: "Guias e agentes",
    openSourceHeading: "Código aberto",
    legalHeading: "Empresa e jurídico",
    remoteMcp: "MCP remoto",
    compare: "Comparar ferramentas",
    runtimeAccounts: "Contas dos agentes",
    releases: "Versões e CLI",
    security: "Segurança",
    license: "AGPLv3 e BSD-3-Clause",
    privacy: "Política de privacidade",
    terms: "Termos de serviço",
    about: "Sobre",
    contact: "Contato geral",
    support: "Suporte",
    licenseNote: "Open-core · Servidor AGPLv3 e CLI/cliente BSD-3-Clause",
  },
  finale: {
    title: "Um só lugar para a sua equipe trabalhar com seus agentes.",
    text: "Comece agora no OwlSpace Cloud ou hospede o servidor open-source na sua própria infraestrutura.",
  },
};
