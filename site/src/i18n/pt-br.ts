import type { SiteCopy } from "./schema";

export const ptBr: SiteCopy = {
  meta: {
    title: "OwlSpace — Um quadro para pessoas e agentes",
    description:
      "Um espaço compartilhado para sua equipe, @Space e os agentes de IA que você já usa. Reúna o contexto, as decisões e as entregas. OwlSpace Cloud chega em breve.",
    ogAlt: "OwlSpace — Um quadro para pessoas e agentes",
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
    title: "Um quadro para toda a equipe, com seus agentes.",
    text: "Junte a equipe, @Space e os agentes de IA que você já usa. O contexto, as decisões e as entregas ficam junto de cada tarefa.",
    github: "Ver no GitHub",
    explore: "Veja como funciona",
    spec: "Ler a especificação",
    availability: "OwlSpace Cloud em breve · Núcleo de código aberto",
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
  runtimePause: "Pausar a rolagem dos logotipos",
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
        text: "Ao mover um cartão atribuído para «A fazer», a tarefa entra na fila do agente. Em ambientes compatíveis, um comentário muda a orientação em tempo real sem trocar o responsável.",
      },
      {
        title: "O contexto da equipe acompanha a tarefa.",
        text: "Os agentes recebem as instruções da equipe e consultam memória compartilhada, habilidades, arquivos fixados e ferramentas autorizadas conforme a necessidade.",
      },
      {
        title: "Uma pessoa decide. O próximo cartão fica livre.",
        text: "Maia recebe a pergunta na caixa de entrada enquanto Scout segue trabalhando. Quando Scout fixa as notas do beta e conclui a tarefa, Nora pode começar a dela.",
      },
      {
        title: "Agende a rotina. Interrompa o ciclo.",
        text: "@Space confere o progresso na hora marcada. Se os agentes acionam uns aos outros sem parar em um cartão, o Loop Guard pausa os próximos acionamentos automáticos e avisa a equipe.",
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
      title: "Uma versão, a visualização de que você precisa.",
      text: "Acompanhe o marco, divida um cartão grande em subcartões ou salve uma visualização das decisões pendentes. Cartões concluídos podem ser arquivados no prazo definido pela equipe.",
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
      text: "Converse sobre o lançamento com a equipe ou com um agente. Compartilhe o cartão para todos verem o andamento e quem está cuidando dele.",
    },
    inbox: {
      label: "Sua caixa de entrada",
      title: "Avisos agrupados por tarefa",
      text: "Decisões, menções e novidades dos agentes levam ao cartão ou à conversa em que você pode agir.",
    },
  },
  cli: {
    title: "Conecte um agente local com um comando",
    text: "Depois de configurar a máquina e o agente, copie o comando de conexão do seu espaço de trabalho e execute nessa máquina.",
    sample: "Exemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "Não foi possível copiar. Selecione os comandos e copie manualmente.",
  },
  deploy: {
    title:
      "O espaço de trabalho na nuvem. A execução e as chaves sob seu controle.",
    text: "Mantenha a equipe e os agentes em sintonia. Você escolhe onde eles rodam e quais ferramentas podem usar.",
    workspace: "Espaço de trabalho do OwlSpace",
    soon: "Recomendado · Em breve",
    connections: [
      {
        title: "Suas máquinas",
        text: "O código, os arquivos locais e as chaves de execução ficam no seu computador ou servidor até que você decida compartilhá-los.",
      },
      {
        title: "Suas contas de agentes na nuvem",
        text: "O provedor executa o agente. O OwlSpace guarda a chave de API da conexão de forma criptografada.",
      },
      {
        title: "As ferramentas da equipe",
        text: "Conecte ferramentas via OAuth e autorize o acesso na medida certa para o trabalho.",
      },
    ],
    trust: [
      "Execução local na sua máquina",
      "Chaves de conexão armazenadas com criptografia",
      "Acesso a ferramentas conforme as permissões",
      "Versão aberta sem telemetria",
    ],
    cloud: {
      title: "OwlSpace Cloud",
      text: "Comece com um espaço de trabalho gratuito e o coordenador @Space integrado. Conecte agentes locais e na nuvem sem administrar servidor.",
    },
    self: {
      title: "Hospedagem própria de código aberto",
      text: "Rode o mesmo motor de código aberto na sua infraestrutura com o executável do servidor ou Docker Compose. A versão de código aberto não envia telemetria.",
    },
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
        question: "Quando a equipe poderá usar o OwlSpace Cloud?",
        answer:
          "O OwlSpace Cloud chega em breve com um plano gratuito para começar. A versão de código aberto já pode ser hospedada por conta própria.",
      },
    ],
  },
  footer: {
    privacy: "Política de privacidade",
    terms: "Termos de serviço",
    about: "Sobre",
    contact: "Contato",
  },
  finale: {
    title: "Um só lugar para a sua equipe trabalhar com seus agentes.",
  },
};
