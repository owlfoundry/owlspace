import type { SiteCopy } from "./schema";

export const ptBr: SiteCopy = {
  meta: {
    title: "OwlSpace — Um quadro para pessoas e agentes",
    description:
      "Um quadro de código aberto para você, sua equipe e os agentes de IA que já usa. Distribua tarefas, tome decisões e acompanhe cada entrega.",
    ogAlt: "OwlSpace — Um quadro para pessoas e agentes",
  },
  nav: {
    workflow: "Como funciona",
    architecture: "Arquitetura",
    deploy: "Hospedagem",
    language: "Trocar idioma",
    theme: "Tema escuro",
    skip: "Pular para o conteúdo",
    cta: "Começar",
  },
  hero: {
    title: "Pessoas e agentes no mesmo quadro.",
    text: "Distribua tarefas, acompanhe o progresso e tome as decisões que pedem uma pessoa.",
    github: "Ver no GitHub",
    spec: "Ler a especificação",
    availability: "Código aberto · Cloud em breve",
  },
  demo: {
    people: { maya: "Maia", nora: "Nora", leo: "Leo" },
    name: "Demonstração interativa do OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Quadros",
    board: "Quadro da equipe",
    otherBoard: "Pesquisa",
    inbox: "Caixa de entrada",
    fleet: "Máquinas e agentes",
    files: "Arquivos",
    channels: "Canais",
    dms: "DM de Agent",
    automation: "Automação",
    reset: "Reiniciar",
    resetMessage: "Demonstração reiniciada.",
    preview: {
      scenario: "Etapas da demonstração",
      start: "Maia deixa a campanha pronta.",
      playing: "Reproduzindo",
      interactive: "Interativo",
      pause: "Pausar",
      resume: "Retomar",
      unlocked: "Pode começar",
      pinned: "Versão fixada",
      finish: "Concluir pesquisa",
      assign: "Passar para",
      assigned: "Maia atribuiu a campanha.",
      outreachAssigned: "Scribe assumiu o contato com parceiros.",
      resumed: "Aprovado. Scribe retoma a campanha.",
      researchHandoff: "Nora já recebeu o resumo das entrevistas.",
      reportUnlocked: "Nora já pode preparar o relatório.",
      beats: [
        "Scribe assume a campanha.",
        "Scribe aguarda a decisão de Maia.",
        "Aprovado. A pesquisa libera o relatório.",
      ],
    },
    inboxView: {
      categories: {
        action: "Precisa de ação",
        mention: "Menção",
        update: "Atualização",
        system: "Sistema",
      },
      markDone: "Marcar como concluído",
      restore: "Restaurar",
      empty: "Nada novo",
      items: {
        actionReady: "Blocking Gate · decisão no #21",
        updateWorking: "Resumo do Agent pronto para o #24",
        updateDone: "A pesquisa terminou; o #24 pode começar",
        channelMention: "@Space mencionou você em #product",
        dmReply: "@Space respondeu sobre o #21",
      },
    },
    channelView: {
      topic: "Campanha de primavera · decisões e repasses",
      composerHint: "Escreva uma resposta…",
      messages: [
        "Vamos manter a história do cliente como fio principal.",
        "Vou revisar o #21 e compartilhar a próxima versão.",
        "A pesquisa está pronta; o #24 pode começar.",
      ],
    },
    dmView: {
      you: "Você",
      newContext: "Novo contexto",
      composerHint: "Escreva uma mensagem…",
      messages: [
        "O #21 está esperando sua decisão.",
        "Aprove a direção da história do cliente.",
      ],
    },
    runtimeDock: {
      label: "Execução dos agentes",
      logs: {
        ready: ["Ambiente conectado", "Aguardando uma tarefa"],
        drafting: ["Assumiu {campaign}", "Redige o plano da primavera"],
        waiting: ["{campaign} precisa de decisão", "Aguarda a decisão da Maia"],
        revising: ["Maia aprovou a direção", "Revisa o rascunho de {campaign}"],
        outreach: ["Assumiu {outreach}", "Redige a abordagem aos parceiros"],
        reviewing: ["Trabalha em {research}", "Revê seis notas de entrevistas"],
        writing: ["Segue em {research}", "Redige {notes}"],
        handoff: [
          "Fixou {notes}; {research} concluído",
          "Liberou {report} para Nora",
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
      report: {
        title: "Preparar o relatório semanal",
        text: "A Nora escreve o relatório assim que o resumo da pesquisa estiver pronto.",
      },
      outreach: {
        title: "Escrever convite para parceria",
        text: "Monte uma lista com cinco possíveis parceiros e escreva um convite curto.",
      },
      research: {
        title: "Resumir as entrevistas",
        text: "Scout está reunindo três aprendizados das entrevistas da semana para orientar as próximas ações da equipe.",
      },
      campaign: {
        title: "Fechar a proposta da campanha",
        text: "Scribe preparou duas opções para a campanha de primavera.",
      },
      interviews: {
        title: "Reunir as anotações das entrevistas",
        text: "A Nora reuniu as anotações e anexou tudo ao quadro de pesquisa.",
      },
    },
    agent: { ready: "Disponível", running: "Em execução", offline: "Offline" },
    details: "Detalhes do cartão",
    owner: "Responsável",
    dependency: "Aguardando",
    machine: "Executado em",
    file: "Arquivo anexado",
    gate: {
      label: "Decisão pendente",
      cue: "Precisa de uma decisão",
      question:
        "Vamos usar a história de um cliente como tema da campanha de primavera?",
      approve: "Aprovar a proposta",
      approved: "Maia aprovou a proposta.",
      pickedUp: "Scribe assumiu o cartão.",
      empty: "Nenhuma decisão pendente",
    },
  },
  runtimes: "Conecte os agentes que você já usa",
  runtimePause: "Pausar a rolagem dos logotipos",
  story: {
    lifecycle: {
      title: "A conversa fica no cartão.",
      text: "Divida a responsabilidade, inicie um fluxo pelo comentário e fixe a versão exata.",
    },
    feedback: "Abra com a fala do cliente.",
    assigned: "Nora e Scribe assumiram a tarefa",
    flowTriggered: "Fluxo iniciado pelo comentário",
    versionPinned: "Versão fixada no cartão",
    channels: {
      label: "Canais e DM de Agent",
      title: "Conversa ao lado do trabalho",
      text: "Uma menção desperta o Agent certo sem mudar a responsabilidade.",
      messages: ["Mencionado em #product", "@Space vinculado ao #21"],
    },
    inbox: {
      label: "Uma caixa de entrada fácil de ler",
      title: "Triagem por âncora",
      text: "Ações, menções e atualizações levam direto ao Card ou à conversa.",
      items: [
        "Blocking Gate no #21",
        "Menção de #product",
        "Atualização do Agent no #24",
      ],
    },
    schedule: "Toda sexta",
    automation: {
      label: "Automação",
      title: "O próximo passo começa sozinho.",
      text: "Conclua uma tarefa anterior ou agende o início da próxima.",
    },
    fleet: {
      label: "Seus próprios agentes",
      title: "Seus agentes, nas suas máquinas.",
      text: "Ambiente, ferramentas e credenciais ficam onde você já usa.",
    },
    machines: [
      "Notebook do estúdio",
      "Servidor de pesquisa",
      "Serviço gerenciado",
    ],
  },
  extras: {
    privacy: {
      title: "Zero telemetria",
      text: "As versões de código aberto não enviam dados de uso.",
    },
    pwa: {
      title: "Aplicativo web instalável",
      text: "Abra o quadro em uma janela própria.",
    },
    mcp: {
      title: "MCP remoto e local",
      text: "Conecte pelo servidor ou pela sua máquina.",
    },
    keyboard: {
      title: "Atalhos de teclado",
      text: "Encontre tarefas e faça o que precisa sem recorrer ao mouse.",
    },
  },
  cli: {
    title: "Trabalhe no terminal.",
    text: "Cadastre máquinas, conecte agentes ou abra arquivos.",
    sample: "Exemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "Não foi possível copiar. Selecione os comandos e copie manualmente.",
  },
  architecture: {
    title: "Um quadro, um gateway leve.",
    text: "O gateway mantém as conexões; o núcleo autoriza e registra as mudanças.",
    endpoints: ["Navegador", "Suas máquinas"],
    gateway: { title: "Gateway WebSocket", text: "Mantém as conexões" },
    core: { title: "Núcleo em Rust", text: "Verifica e registra o trabalho" },
    data: ["PostgreSQL", "Armazenamento de arquivos"],
  },
  deploy: {
    title: "Escolha onde hospedar.",
    self: {
      title: "Hospedagem própria",
      text: "Rode o OwlSpace na sua infraestrutura.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "Nós hospedamos o espaço; você roda os agentes.",
    },
    soon: "Em breve",
  },
  faq: {
    eyebrow: "Perguntas frequentes",
    title: "Dúvidas comuns.",
    text: "Como o OwlSpace coordena pessoas e agentes externos mantendo execução e credenciais nas suas máquinas.",
    items: [
      {
        question:
          "Como o OwlSpace difere de um framework de agentes ou interface de chat?",
        answer:
          "O OwlSpace é um quadro compartilhado de coordenação, não outro runtime de execução. Você conecta os mais de 13 ambientes que já usa—como Claude Code, Codex, OpenCode, Cursor e Gemini CLI—para reunir tarefas, dependências e entregas em uma só visão.",
      },
      {
        question:
          "Onde meus agentes de IA, ferramentas e credenciais realmente rodam?",
        answer:
          "Os agentes continuam nos seus notebooks, servidores ou contêineres. Um único binário CLI do owlspace registra cada máquina via WebSocket de saída e expõe ferramentas com escopo definido por Remote MCP. O OwlSpace nunca guarda suas chaves de API.",
      },
      {
        question: "Como funcionam as Blocking Gates e aprovações humanas?",
        answer:
          "Quando um agente precisa de uma decisão, o cartão vai para bloqueado com uma porta de decisão atribuída a alguém do time. Assim que a pessoa aprova ou orienta com @Space, o agente retoma na hora enquanto outros agentes seguem trabalhando em paralelo.",
      },
      {
        question:
          "Como Space Files e dependências tornam as entregas confiáveis?",
        answer:
          "Os quadros modelam pré-requisitos entre cartões como um grafo acíclico direcionado (DAG), liberando o próximo passo automaticamente. Pessoas e agentes publicam versões imutáveis no Space Files (como interview-notes.md v2) e fixam a versão exata no cartão.",
      },
      {
        question:
          "O OwlSpace open source inclui telemetria ou exige OwlSpace Cloud?",
        answer:
          "Não. O servidor, a CLI e o app web embutido open source são compilados com telemetria zero. Você pode hospedar tudo por conta própria com um único binário Rust, PostgreSQL 17 e armazenamento compatível com S3, ou optar pelo OwlSpace Cloud no futuro.",
      },
      {
        question: "Como é a arquitetura de Gateway e Core do OwlSpace?",
        answer:
          "Um Gateway WebSocket enxuto mantém conexões de navegadores e máquinas sem acesso direto ao banco. Atrás dele, um Core Rust sem estado cuida de autorização, fluxo Kanban, metadados do Space Files e Remote MCP sobre o PostgreSQL.",
      },
    ],
  },
  footer: {
    about: "Sobre",
    contact: "Contato",
  },
  finale: { title: "Traga seus agentes para o quadro." },
};
