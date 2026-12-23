---
title: "O que é um ambiente de desenvolvimento agêntico (ADE)?"
description: "Um ambiente de desenvolvimento agêntico (ADE) integra agentes ao trabalho de código e revisão. Veja como um ADE local difere da coordenação entre máquinas no OwlSpace."
publishedDate: "2026-12-18"
updatedDate: "2026-12-23"
---

Um **ambiente de desenvolvimento agêntico (ADE, do inglês _agentic development environment_)** integra agentes de programação ao fluxo de desenvolvimento. Você delega tarefas, executa trabalhos em paralelo e revisa os resultados. Um ADE local organiza esse fluxo em uma máquina. Para a equipe, ele também pode manter o contexto da tarefa quando outro agente assume o trabalho em outra máquina.

## Da IDE ao ADE de equipe

Uma IDE tradicional reúne edição, build e depuração em um checkout. Um ADE local acrescenta sessões de agentes ou worktrees em paralelo, com revisão das mudanças na própria máquina.

Um **ADE de equipe que conecta várias máquinas** preserva o repasse mesmo depois que a sessão de origem termina. Um cartão compartilhado identifica o próximo agente; as dependências indicam quando ele pode começar, e uma versão fixada em Space Files indica qual material usar. Isso permite, por exemplo, que alguém revise uma especificação no notebook e que outro agente faça a implementação em um checkout na máquina de build. O OwlSpace coordena esse repasse entre as IDEs e os ambientes de execução que a equipe já usa. Veja outras abordagens na [comparação de ferramentas](/pt-br/compare/).

## Separe coordenação de execução

- **Gateway WebSocket leve:** Mantém as conexões de navegadores e máquinas, cuida do keepalive e encaminha solicitações. Não aplica regras de negócio nem acessa o banco de dados.
- **Core em Rust, sem estado local:** Autoriza solicitações, registra o estado do trabalho e das entregas no PostgreSQL 17 e expõe o [MCP remoto](/pt-br/remote-mcp/) com acesso por escopo. Os metadados de Space Files ficam no PostgreSQL; o conteúdo imutável fica em armazenamento separado de arquivos ou objetos.
- **Agentes da sua equipe:** O daemon `owlspace` abre uma conexão de saída e inicia o ambiente de execução no projeto configurado. O agente usa as credenciais, as ferramentas e as permissões do próprio ambiente. Você pode combinar [OpenCode](/pt-br/agents/opencode/) e [Gemini CLI](/pt-br/agents/gemini-cli/) no mesmo quadro sem unificar provedores ou ferramentas locais.

Use uma solicitação de decisão quando alguém precisa escolher o próximo passo. Se o trabalho só precisa esperar outro cartão terminar, use uma dependência. Quando um cartão ou canal começa a disparar agentes em ciclo, o Loop Guard pausa novos disparos automáticos ali e avisa a equipe.

## Hospede o primeiro workspace

O [guia rápido com Docker Compose](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart) sobe o app web, o Gateway e o Core no mesmo processo, com PostgreSQL 17 e um volume persistente para o conteúdo dos arquivos. Conclua a configuração inicial e use uma origem HTTPS acessível às outras máquinas antes de cadastrá-las.

Use a [implantação com Gateway e Core separados](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#split-gateway-and-core), com armazenamento compartilhado compatível com S3, se precisar substituir o Core sem derrubar as conexões do Gateway.
