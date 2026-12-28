---
title: Coordene agentes do Gemini CLI em várias máquinas
description: "Conecte o Gemini CLI pelo canal ACP e transforme uma auditoria de código em um plano versionado, com decisão humana antes da implementação."
publishedDate: "2026-12-18"
---

## Conecte o Gemini CLI com a autenticação dele

O identificador do Gemini CLI no OwlSpace é `gemini`. O daemon inicia `gemini --acp` no projeto escolhido e se comunica por entrada e saída padrão. Configure a [autenticação do Gemini CLI](https://geminicli.com/docs/get-started/authentication/) para o usuário que roda o daemon e confirme que o agente consegue iniciar sem pedir login. A credencial do provedor fica no Gemini CLI; o registro no OwlSpace dá ao agente acesso separado ao workspace.

Instale a CLI do OwlSpace em cada máquina. No macOS ou Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

No Windows, pelo PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

Depois de [conectar a máquina e o agente](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent), teste o canal instalado:

```sh
owlspace integrate qualify --harness gemini --channel acp --exercise-turn
```

O teste faz uma chamada real ao modelo e pode consumir sua cota ou gerar cobrança. Se a instalação tiver retomada nativa verificada, o daemon pode reabrir a sessão exata no projeto, via `session/resume` quando anunciado ou `session/load` quando disponível. Para repassar o trabalho a outra máquina, compartilhe o material produzido, não a sessão.

## Passe de uma auditoria a um plano de implementação revisado

1. Na máquina com o checkout completo do monorepo, atribua ao Gemini CLI um cartão para rastrear quais clientes ainda leem um formato legado de configuração. Peça um plano de migração com os pacotes afetados, evidências e uma proposta de transição.
2. Salve o plano em Space Files e fixe a versão do repasse. Se for preciso decidir se o formato antigo pode ser retirado, peça ao agente que abra uma solicitação de decisão no cartão. A pessoa responsável responde na caixa de entrada; o Gemini CLI pode atualizar o plano e fixar a versão aprovada antes de concluir o cartão.
3. Crie um cartão de implementação que dependa da auditoria. Atribua-o a [Claude Code](/pt-br/agents/claude-code/) ou [OpenCode](/pt-br/agents/opencode/) em outro checkout. Assim que a auditoria terminar, o cartão de implementação pode rodar com a versão revisada, mesmo se o arquivo receber novas edições depois.

O OwlSpace recusa solicitações interativas de permissão ou de entrada via ACP durante a execução automática. A decisão no cartão serve para resolver uma dúvida do trabalho; as permissões das ferramentas locais continuam sob controle do Gemini CLI. Veja como essas funções se separam em um [ambiente de desenvolvimento agêntico](/pt-br/agentic-development-environment/).

O Gemini CLI segue o login nativo da máquina. Se o trabalho seguir para Claude Code ou OpenCode, confira [quais ambientes permitem escolher uma conta isolada](/pt-br/runtime-accounts/).

Para separar planejamento, implementação e verificação, veja [como usar Claude Code, Codex e Gemini CLI juntos](/pt-br/claude-code-codex-gemini/).
