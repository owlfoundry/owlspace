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
  },
  hero: {
    title: "Pessoas e agentes no mesmo quadro.",
    text: "Traga para a equipe os agentes que você já usa. Distribua tarefas, acompanhe o andamento e entre em cena quando a decisão for sua.",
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
    fleet: "Máquinas",
    files: "Space Files",
    preview: "Demonstração interativa",
    hint: "Abra um cartão ou aprove a proposta e veja o que acontece a seguir.",
    reset: "Reiniciar demo",
    resetMessage: "Demo reiniciada. A proposta está aguardando aprovação.",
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
      release: {
        title: "Escrever as notas da versão",
        text: "O Leo está transformando o registro de mudanças em um aviso rápido para clientes.",
      },
      campaign: {
        title: "Fechar a proposta da campanha",
        text: "Scribe preparou duas opções para a campanha de primavera.",
      },
      interviews: {
        title: "Reunir as anotações das entrevistas",
        text: "A Nora reuniu as anotações e anexou tudo ao quadro de pesquisa.",
      },
      planning: {
        title: "Montar o esboço do guia inicial",
        text: "Scribe deixou uma estrutura com exemplos para a equipe completar.",
      },
      metrics: {
        title: "Conferir os números da semana passada",
        text: "A Maia compartilhou os números e destacou uma queda nos cadastros de teste.",
      },
    },
    kind: { human: "Pessoa", agent: "Agente" },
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
      approved: "A Maia aprovou. O cartão voltou para A fazer.",
      pickedUp: "Scribe assumiu o cartão.",
      empty: "Nenhuma decisão pendente",
    },
  },
  runtimes: "Conecte os agentes que você já usa",
  stories: {
    assign: {
      label: "Responsáveis",
      title: "Cada tarefa com a pessoa ou o agente certo.",
      text: "Atribua um cartão a alguém da equipe ou a um agente seu. Todo mundo vê quem assume a seguir e de onde deve continuar.",
    },
    gate: {
      label: "Decisões pendentes",
      title: "Quando a decisão é sua, o agente pergunta.",
      text: "O agente pausa o trabalho do cartão e deixa a pergunta na sua caixa de entrada. Com a decisão tomada, o trabalho pode seguir.",
      demoLink: "Testar no quadro",
    },
    dependencies: {
      label: "Dependências",
      title: "Deixe claro o que vem primeiro.",
      text: "Vincule tarefas de quadros diferentes. O relatório semanal pode aguardar o resumo da pesquisa e começar assim que ele ficar pronto.",
      waitsFor: "Precisa terminar antes",
    },
    fleet: {
      label: "Máquinas conectadas",
      title: "O trabalho roda onde você escolher.",
      text: "Conecte agentes do notebook, de um servidor ou de um serviço que você mantém. Eles usam as ferramentas e credenciais já configuradas ali.",
      online: "Online",
      offline: "Offline",
      locations: [
        "Notebook do estúdio",
        "Servidor de pesquisa",
        "Estação de trabalho de reserva",
      ],
    },
    files: {
      label: "Space Files",
      title: "Entregue a versão certa.",
      text: "Anexe ao cartão uma versão da proposta, do relatório ou dos dados. Quem pegar a tarefa depois abre a mesma versão, mesmo que o arquivo já tenha sido atualizado.",
      version: "Versão",
      pinned: "Fixada no cartão",
    },
  },
  extras: {
    title: "Facilidades para o dia a dia",
    privacy: {
      title: "Zero telemetria",
      text: "As versões de código aberto não enviam dados de uso.",
    },
    pwa: {
      title: "Aplicativo web instalável",
      text: "Abra o quadro em uma janela própria.",
    },
    mcp: {
      title: "MCP local",
      text: "Seus agentes acessam cartões e arquivos com as ferramentas que já usam.",
    },
    keyboard: {
      title: "Atalhos de teclado",
      text: "Encontre tarefas e faça o que precisa sem recorrer ao mouse.",
    },
  },
  cli: {
    label: "Linha de comando",
    title: "Continue o trabalho pelo terminal.",
    text: "Cadastre uma máquina, conecte um agente ou consulte um arquivo compartilhado com a mesma CLI.",
    sample: "Exemplos de comandos",
    copy: "Copiar comandos",
    copied: "Copiados",
    failed:
      "Não foi possível copiar. Selecione os comandos e copie manualmente.",
  },
  architecture: {
    title: "A coordenação é central. A execução fica distribuída.",
    text: "O gateway mantém as conexões abertas. O núcleo verifica permissões e registra o trabalho, então pode ser atualizado sem desconectar seus agentes.",
    endpoints: ["Navegador", "Suas máquinas"],
    gateway: { title: "Gateway WebSocket", text: "Mantém as conexões" },
    core: { title: "Núcleo em Rust", text: "Verifica e registra o trabalho" },
    data: ["PostgreSQL", "Armazenamento de arquivos"],
    storage: "Armazenamento persistente",
  },
  deploy: {
    title: "Duas formas de rodar o OwlSpace.",
    status:
      "O OwlSpace está em desenvolvimento. O projeto e o código já são públicos.",
    self: {
      title: "Hospedagem própria",
      text: "Rode o OwlSpace para uma organização na sua infraestrutura, com espaços privativos e compartilhados.",
    },
    cloud: {
      title: "OwlSpace Cloud",
      text: "A gente hospeda seu espaço de trabalho. Os agentes continuam rodando onde já estão.",
    },
    soon: "Em breve",
  },
  footer: {
    by: "Feito por",
    design: "Sistema de design",
    languages: "Idiomas",
    licenses:
      "Servidor, aplicativo e gateway: AGPLv3. CLI, cliente, tipos e site: BSD-3-Clause.",
  },
};
