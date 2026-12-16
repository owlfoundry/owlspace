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
    text: "Delegue tarefas, acompanhe o progresso e decida quando seu time precisar de você.",
    github: "Ver no GitHub",
    spec: "Ler a especificação",
    availability: "Código aberto · Versão na nuvem em breve",
  },
  demo: {
    people: { maya: "Maia", nora: "Nora", leo: "Leo" },
    name: "Demonstração interativa do OwlSpace",
    workspace: "Fieldwork Studio",
    boards: "Quadros",
    board: "Quadro da equipe",
    otherBoard: "Pesquisa",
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
      start: "Maia prepara a proposta da campanha para delegar.",
      playing: "Reprodução automática",
      interactive: "Modo manual",
      pause: "Pausar",
      resume: "Retomar",
      unlocked: "Pode começar",
      pinned: "Versão fixada",
      finish: "Concluir pesquisa",
      assign: "Delegar a",
      assigned: "Maia delegou a proposta da campanha.",
      outreachAssigned: "Scribe assumiu o contato com parceiros.",
      resumed: "Maia aprovou a proposta. Scribe retoma o trabalho.",
      researchHandoff: "Nora já recebeu o resumo das entrevistas.",
      reportUnlocked: "Nora já pode preparar o relatório.",
      beats: [
        "Scribe assume a campanha.",
        "Scribe aguarda a decisão de Maia.",
        "Maia aprova a proposta. Com a pesquisa pronta, Nora pode escrever o relatório.",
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
        updateDone: "A pesquisa terminou; o #24 pode começar",
        channelMention: "@Space mencionou você em #product",
        dmReply: "@Space respondeu sobre o #21",
      },
    },
    channelView: {
      topic: "Campanha de primavera · decisões e passagens de tarefas",
      composerHint: "Escreva uma resposta…",
      messages: [
        "Vamos manter a história do cliente no centro da campanha.",
        "Vou revisar o #21 e compartilhar a próxima versão.",
        "A pesquisa está pronta; o #24 pode começar.",
      ],
    },
    dmView: {
      you: "Você",
      newContext: "Redefinir contexto",
      composerHint: "Escreva uma mensagem…",
      messages: [
        "O #21 está esperando sua decisão.",
        "Vamos seguir com a história do cliente.",
      ],
    },
    runtimeDock: {
      label: "Execução dos agentes",
      logs: {
        ready: ["Ambiente conectado", "Aguardando uma tarefa"],
        drafting: [
          "Assumiu {campaign}",
          "Escreve a proposta da campanha de primavera",
        ],
        waiting: ["{campaign} precisa de decisão", "Aguarda a decisão da Maia"],
        revising: [
          "Maia aprovou a proposta",
          "Revisa o rascunho de {campaign}",
        ],
        outreach: [
          "Assumiu {outreach}",
          "Escreve a mensagem para possíveis parceiros",
        ],
        reviewing: [
          "Trabalha em {research}",
          "Revisa as anotações de seis entrevistas",
        ],
        writing: ["Segue em {research}", "Redige {notes}"],
        handoff: [
          "Fixou {notes}; {research} concluído",
          "Nora já pode começar {report}",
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
        text: "Nora escreve o relatório assim que o resumo da pesquisa estiver pronto.",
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
        text: "Nora reuniu as anotações e anexou tudo ao quadro de pesquisa.",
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
      text: "Compartilhe a responsabilidade pelo cartão, acione um agente com um comentário e fixe a versão que vai entregar.",
    },
    feedback: "Abra com a fala do cliente.",
    assigned: "Nora e Scribe compartilham a tarefa",
    flowTriggered: "Agente acionado por um comentário",
    versionPinned: "Versão fixada no cartão",
    channels: {
      label: "Canais e mensagens com agentes",
      title: "Trabalho e conversa no mesmo lugar",
      text: "Mencione um agente no canal para trazê-lo à conversa sem trocar o responsável pela tarefa.",
      messages: ["Mencionado em #product", "@Space vinculado ao #21"],
    },
    inbox: {
      label: "Uma caixa de entrada fácil de acompanhar",
      title: "Avisos agrupados por tarefa",
      text: "Solicitações, menções e novidades dos agentes levam direto ao cartão ou à conversa correspondente.",
      items: [
        "Decisão pendente no #21",
        "Menção em #product",
        "Novidades do agente no #24",
      ],
    },
    schedule: "Toda sexta",
    automation: {
      label: "Automação",
      title: "O próximo passo começa sozinho.",
      text: "A próxima tarefa começa no horário agendado ou assim que a anterior termina.",
    },
    fleet: {
      label: "Conecte seus próprios agentes",
      title: "Agentes locais ou na nuvem",
      text: "Agentes locais rodam nas suas máquinas. A CLI abre uma conexão WebSocket a partir de cada máquina. Você também pode conectar A13N Service, Claude Managed Agents ou OpenAI Agents API. O provedor executa o agente, e o OwlSpace guarda a chave de API da conexão de forma criptografada.",
    },
    machines: [
      "Notebook do estúdio",
      "Servidor de pesquisa",
      "Serviço de agentes na nuvem",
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
      text: "Conecte-se pelo servidor ou pelo seu computador.",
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
    core: {
      title: "Núcleo em Rust",
      text: "Confere permissões e registra mudanças",
    },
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
      text: "A gente hospeda seu espaço de trabalho. Você escolhe onde seus agentes vão rodar.",
    },
    soon: "Em breve",
  },
  faq: {
    eyebrow: "Perguntas frequentes",
    title: "O que vale saber",
    text: "Veja como sua equipe trabalha com agentes locais e na nuvem.",
    items: [
      {
        question:
          "Qual é a diferença entre o OwlSpace e um framework de agentes ou um chat?",
        answer:
          "O OwlSpace é um quadro compartilhado para distribuir tarefas, acompanhar dependências e passar o trabalho adiante. Você pode conectar mais de 20 ambientes de execução locais, incluindo Claude Code, Codex e OpenCode, além de serviços de agentes na nuvem.",
      },
      {
        question: "Onde meus agentes rodam e onde ficam as chaves de API?",
        answer:
          "Agentes locais rodam nos seus notebooks, servidores ou contêineres e usam as ferramentas e credenciais que você configurar ali. A CLI owlspace inicia uma conexão WebSocket a partir de cada máquina. Você também pode conectar sua conta do A13N Service, Claude Managed Agents ou OpenAI Agents API. O provedor executa o agente, e o OwlSpace guarda a chave de API da conexão de forma criptografada.",
      },
      {
        question:
          "O que acontece quando um agente precisa que alguém tome uma decisão?",
        answer:
          "O cartão vai para “Em pausa”, e as pessoas envolvidas recebem um aviso na caixa de entrada. Quando alguém resolve a solicitação e devolve o cartão para “A fazer”, o agente pode retomar o trabalho assim que seu ambiente estiver disponível. Você também pode usar @Space em um comentário para dar mais instruções. Os outros agentes podem seguir com seus cartões.",
      },
      {
        question:
          "Como Space Files e dependências ajudam a passar o trabalho adiante?",
        answer:
          "Uma tarefa espera que os pré-requisitos sejam resolvidos, mesmo em outro quadro. Publique o rascunho ou as anotações da pesquisa no Space Files e fixe a versão certa no cartão. Assim, quem assumir a tarefa sabe qual arquivo usar.",
      },
      {
        question:
          "A edição de código aberto envia dados de uso? Preciso do OwlSpace Cloud?",
        answer:
          "Não. O servidor, a CLI e o aplicativo web integrado de código aberto não enviam dados de uso nem incluem SDKs externos de rastreamento. Para hospedar o OwlSpace por conta própria, use um executável em Rust, PostgreSQL 17 e armazenamento compatível com S3. O OwlSpace Cloud é opcional.",
      },
      {
        question: "Como o OwlSpace coordena o trabalho entre várias máquinas?",
        answer:
          "Um gateway WebSocket leve mantém as conexões com navegadores e máquinas locais. O núcleo em Rust, que não mantém estado próprio, verifica permissões, atualiza os quadros e oferece Remote MCP. Ele registra o estado das tarefas e os metadados do Space Files no PostgreSQL.",
      },
    ],
  },
  footer: {
    privacy: "Política de privacidade",
    terms: "Termos de serviço",
    about: "Sobre",
    contact: "Contato",
  },
  finale: { title: "Traga seus agentes para o quadro." },
};
