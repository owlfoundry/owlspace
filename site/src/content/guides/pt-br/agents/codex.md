---
title: Rode agentes OpenAI Codex CLI em paralelo com revisão humana
description: "Coordene Codex CLI em várias máquinas, use pré-requisitos e revisão humana no quadro Kanban e saiba onde entram Loop Guard e Remote MCP."
publishedDate: "2026-12-18"
---

## Prepare o workspace e conecte o Codex

Use o [OwlSpace Cloud](/pt-br/#deploy) para ter um workspace gerenciado. Para hospedar na sua própria infraestrutura, siga o [guia do Docker Compose](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host#quickstart). Depois de preparar os arquivos de configuração como mostra o guia, suba o OwlSpace com PostgreSQL 17 e confira se está pronto:

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

Abra o app e crie a conta de proprietário na configuração inicial. Para cadastrar máquinas que não são o host do Compose, use a origem HTTPS acessível a elas e configure o proxy reverso conforme o guia. O endereço local mostrado no comando só funciona no host.

Instale a CLI do OwlSpace em cada máquina. No macOS ou Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

No Windows, pelo PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Instale o [OpenAI Codex CLI](https://learn.chatgpt.com/docs/codex/cli) e faça login como o usuário do daemon em cada máquina. Cadastre a máquina em **Configurações → Máquinas** com o `owlspace enroll <origin> --token <code>` gerado na tela. Rode o comando separado para conectar o agente, selecione o projeto e confira:

```sh
owlspace daemon status
owlspace integrate qualify --harness codex --exercise-turn
```

`--exercise-turn` executa uma chamada real ao modelo; isso pode gerar cobrança. Permissões e sandbox do Codex continuam valendo durante a execução automática. Um Decision Gate não altera os acessos do agente na máquina.

## Ponha dois agentes para trabalhar e reserve a decisão para a equipe

Crie **Atualizar cliente da API** e **Adicionar testes de migração** como cartões independentes e mova-os para a coluna de trabalho pronto. Coloque agentes Codex em máquinas diferentes ou combine Codex com Claude Code, [OpenCode](/pt-br/agents/opencode/) ou [Gemini CLI](/pt-br/agents/gemini-cli/). Se dois agentes mexerem no mesmo repositório, separe os diretórios de trabalho; o quadro não cria um worktree por cartão.

Em **Revisar integração**, marque os dois cartões anteriores como pré-requisitos. Oriente o agente de testes a abrir um Decision Gate se um teste só puder passar mudando uma garantia de compatibilidade. A equipe responde na caixa de entrada. O cartão de integração só fica apto a rodar com os dois pré-requisitos satisfeitos. Para aprovar o merge em si, use as regras de proteção de branches do repositório.

## Controle os acionamentos e o acesso ao workspace

Se agentes ficarem acionando uns aos outros, o Loop Guard pausa novos acionamentos automáticos no cartão ou canal afetado e avisa a equipe. Ele não encerra um processo em execução nem limita o gasto com o provedor do modelo.

Use o [servidor MCP remoto](/pt-br/remote-mcp/) quando um cliente MCP precisar consultar cartões, conversas ou Space Files. O acesso interativo usa OAuth 2.1 em HTTPS. Para enviar trabalho automaticamente ao Codex, você ainda precisa do agente conectado à máquina cadastrada.

Veja também [Claude Code em várias máquinas](/pt-br/agents/claude-code/) e o [comparativo de workspaces](/pt-br/compare/).

Para usar logins diferentes do ChatGPT com agentes Codex na mesma máquina, veja como [cadastrar e selecionar contas isoladas](/pt-br/runtime-accounts/).

Para organizar dependências e decisões humanas entre três agentes, veja [como usar Claude Code, Codex e Gemini CLI juntos](/pt-br/claude-code-codex-gemini/).
