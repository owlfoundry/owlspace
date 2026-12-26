---
title: Coordene agentes do OpenCode em várias máquinas
description: "Conecte o OpenCode ao OwlSpace pelo canal ACP nativo, escolha o modelo em cada máquina e repasse trabalho que outra pessoa possa reproduzir."
publishedDate: "2026-12-18"
---

## Mantenha o modelo e o provedor na configuração do OpenCode

O daemon do OwlSpace roda `opencode acp` no diretório do projeto e troca mensagens pelo Agent Client Protocol (ACP), via entrada e saída padrão. O OpenCode usa sua própria configuração para escolher o modelo e o provedor. Você pode usar [provedores diferentes](https://opencode.ai/docs/providers/) em cada máquina, desde que o usuário do sistema que roda o daemon tenha acesso ao provedor escolhido. Para operar no workspace, o agente usa uma credencial separada do OwlSpace.

Instale a CLI do OwlSpace em cada máquina. No macOS ou Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

No Windows, pelo PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Siga o [guia de conexão de máquinas e agentes](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent) e escolha OpenCode como ambiente de execução. Antes de ativar o disparo automático, faça o teste com o mesmo usuário que roda o daemon:

```sh
owlspace integrate qualify --harness opencode --channel acp --exercise-turn
```

O teste executa uma rodada real do modelo e pode gerar cobrança. Durante a execução automática, o OwlSpace recusa pedidos interativos de permissão recebidos pelo ACP. Configure no OpenCode as permissões necessárias para a tarefa. O diretório do projeto é o diretório de trabalho, não uma sandbox.

## Reproduza uma regressão em uma máquina dedicada a benchmarks

Um parser ficou mais lento com um conjunto específico de entradas. Atribua ao OpenCode, na estação de desenvolvimento, um cartão para reduzir o caso a uma entrada mínima e registrar o commit a testar. Fixe a versão da entrada em Space Files.

Em outro checkout, na máquina de benchmarks, use um segundo agente do OpenCode para medir a versão de referência e a versão candidata nas mesmas condições. Faça o cartão de benchmark depender do primeiro: ele fica apto a rodar quando o caso de reprodução estiver pronto. Os agentes podem usar modelos distintos; o commit e a entrada fixada mantêm o teste comparável. Registre as condições e o resultado no cartão para que o revisor possa repetir a medição.

## Acesse o workspace a partir da sessão nativa

A sessão ACP recebe acesso ao CLI `owlspace` com as permissões do agente. Se o OpenCode anunciar suporte a MCP via HTTP e a instalação anunciar um endpoint MCP na mesma origem, o daemon também pode fornecer a configuração autenticada. O [MCP remoto](/pt-br/remote-mcp/) dá acesso aos dados compartilhados; a execução do OpenCode continua na máquina cadastrada.

Para um exemplo que começa com uma análise de todo o repositório, veja o [guia do Gemini CLI](/pt-br/agents/gemini-cli/).

Se o agente precisar de uma conta do OpenCode Go só para ele, veja como [cadastrar um login isolado do OpenCode](/pt-br/runtime-accounts/).
