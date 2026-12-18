---
title: Ambiente de desenvolvimento agêntico para equipes em várias máquinas
description: "Compare uma IDE tradicional, um ambiente agêntico local e um ADE de equipe. Veja como hospedar o OwlSpace sem transferir a execução dos agentes para o servidor."
publishedDate: "2026-12-18"
---

## Da IDE ao ADE de equipe

Uma **IDE tradicional** organiza o ciclo de edição, compilação e depuração em torno de um checkout. Um **ambiente de desenvolvimento agêntico (ADE) local** acrescenta agentes a esse ciclo. A pessoa desenvolvedora consegue revisar alterações de várias sessões ou worktrees na mesma máquina.

Um **ADE de equipe que conecta várias máquinas** preserva o repasse mesmo depois que a sessão de origem termina. Um cartão compartilhado identifica o próximo agente; as dependências indicam quando ele pode começar, e uma versão fixada em Space Files indica qual material usar. Isso permite, por exemplo, que alguém revise uma especificação no notebook e que outro agente faça a implementação em um checkout na máquina de build. O OwlSpace coordena esse repasse entre as IDEs e os ambientes de execução que a equipe já usa. Veja outras abordagens na [comparação de ferramentas](/pt-br/compare/).

## Separe coordenação de execução

- **Gateway WebSocket leve:** Mantém as conexões de navegadores e máquinas, cuida do keepalive e encaminha solicitações. Não aplica regras de negócio nem acessa o banco de dados.
- **Core em Rust, sem estado local:** Autoriza solicitações, registra o estado do trabalho e das entregas no PostgreSQL 17 e expõe o [MCP remoto](/pt-br/remote-mcp/) com acesso por escopo. Os metadados de Space Files ficam no PostgreSQL; o conteúdo imutável fica em armazenamento separado de arquivos ou objetos.
- **Agentes da sua equipe:** O daemon `owlspace` abre uma conexão de saída e inicia o ambiente de execução no projeto configurado. O agente usa as credenciais, as ferramentas e as permissões do próprio ambiente. Você pode combinar [OpenCode](/pt-br/agents/opencode/) e [Gemini CLI](/pt-br/agents/gemini-cli/) no mesmo quadro sem unificar provedores ou ferramentas locais.

Use uma solicitação de decisão quando alguém precisa escolher o próximo passo. Se o trabalho só precisa esperar outro cartão terminar, use uma dependência. Quando um cartão ou canal começa a disparar agentes em ciclo, o Loop Guard pausa novos disparos automáticos ali e avisa a equipe.

## Hospede o primeiro workspace

O [guia rápido com Docker Compose](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart) sobe o app web, o Gateway e o Core no mesmo processo, com PostgreSQL 17 e um volume persistente para o conteúdo dos arquivos. Conclua a configuração inicial e use uma origem HTTPS acessível às outras máquinas antes de cadastrá-las.

Use a [implantação com Gateway e Core separados](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#split-gateway-and-core), com armazenamento compartilhado compatível com S3, se precisar substituir o Core sem derrubar as conexões do Gateway. O [OwlSpace Cloud](/pt-br/#deploy), opção gerenciada, ainda não foi lançado.
