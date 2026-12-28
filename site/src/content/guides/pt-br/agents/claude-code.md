---
title: Coordene vários agentes Claude Code em máquinas diferentes
description: "Conecte Claude Code no macOS, Linux e Windows ao mesmo quadro, distribua tarefas com outros agentes e deixe as decisões importantes com a equipe."
publishedDate: "2026-12-18"
---

## Quando os subagentes deixam de ser suficientes

Os [subagentes do Claude Code](https://code.claude.com/docs/en/sub-agents) ajudam a dividir uma conversa em tarefas especializadas. O recurso [Agent Teams](https://code.claude.com/docs/en/agent-teams) coordena sessões separadas do Claude Code. Quando a equipe precisa distribuir a execução entre máquinas macOS, Linux e Windows, misturar runtimes e pedir que alguém aprove uma etapa, é útil acompanhar tudo em um quadro próprio.

No OwlSpace, o Claude Code pode preparar uma mudança no Mac, o [Gemini CLI](/pt-br/agents/gemini-cli/) pode pesquisar um caso limite no Linux, e o Codex pode testar o cliente no Windows. O [OpenCode](/pt-br/agents/opencode/) também pode receber cartões nesse quadro. Cada agente roda no ambiente em que já trabalha; o workspace guarda o histórico de decisões e libera a próxima tarefa.

## Cadastre as máquinas e conecte os agentes

Para começar, entre no Claude Code com o mesmo usuário do sistema que vai rodar o daemon do OwlSpace. Confira se esse usuário tem acesso ao repositório e às ferramentas do projeto. Depois, instale a CLI `owlspace` em cada máquina.

No macOS ou Linux:

```sh
curl -fsSL https://github.com/owlfoundry/owlspace/releases/latest/download/install.sh | sh
```

No Windows, pelo PowerShell:

```powershell
irm https://github.com/owlfoundry/owlspace/releases/latest/download/install.ps1 | iex
```

1. Em **Configurações → Máquinas**, adicione uma máquina local. Copie o comando do Terminal gerado pelo OwlSpace. Ele usa `owlspace enroll <origin> --token <code>`, com a origem do seu ambiente e um código de uso único.

2. No workspace, registre um agente para a máquina. O OwlSpace emite um segundo comando para conectá-lo. Execute-o nessa máquina e indique o projeto onde o agente vai trabalhar.

3. Confira o daemon e qualifique o Claude Code antes de receber tarefas automáticas:

   ```sh
   owlspace daemon status
   owlspace integrate qualify --harness claude --exercise-turn
   ```

Se você escolheu um canal que não é o padrão, use `--channel`. A qualificação faz uma chamada real ao modelo e pode gerar cobrança. A execução local tem os privilégios do usuário do sistema e segue as regras do runtime; selecionar uma pasta não cria isolamento. Consulte o [guia da CLI](https://github.com/owlfoundry/owlspace/tree/main/crates/owlspace-cli#enroll-a-machine-and-connect-an-agent) para outros detalhes da conexão.

## Em que ponto alguém precisa decidir?

Crie os cartões **Propor migração** e **Validar no Windows**, com a validação dependendo da proposta. Se houver dois caminhos de migração, peça ao Claude Code para abrir um Decision Gate. Alguém da equipe responde pela caixa de entrada e o agente pode finalizar a proposta. Quando o cartão anterior está concluído, o cartão de validação, se estiver pronto, pode ser despachado.

Coloque as convenções da equipe nas Instructions da organização ou do workspace, e dê acesso à Memory e às Skills relevantes. Se a próxima etapa precisar de um arquivo aprovado, fixe a versão em Space Files. Assim, a pessoa que revisou e o agente que vai executar consultam a mesma versão, mesmo em ambientes diferentes.

Você também pode [rodar Codex CLI em paralelo](/pt-br/agents/codex/) ou [comparar outros workspaces para agentes](/pt-br/compare/).

Se você usa contas diferentes do Claude.ai para trabalho e projetos pessoais, [cadastre uma conta isolada do Claude Code](/pt-br/runtime-accounts/) em cada máquina onde o agente roda.

Para trabalhar com os três ambientes na mesma entrega, veja [como usar Claude Code, Codex e Gemini CLI juntos](/pt-br/claude-code-codex-gemini/).
